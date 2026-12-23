import argparse
from io import BytesIO
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter
from scipy.spatial.transform import Rotation

from refine_figures import Figure, unit


class Rig:
    def __init__(self, f, anchors):
        self.f = f
        self.anchors = anchors
        self.parent = {f.nodes[c]['name']: n['name'] for n in f.nodes for c in n.get('children', [])}
        self.basis = dict(zip(f.names, Rotation.from_matrix(f.bind[:, :3, :3])))
        self.basis[self.parent['root']] = Rotation.identity()
        self.translation = {}
        joints = f.doc['skins'][0]['joints']
        for i, (node, name) in enumerate(zip(joints, f.names)):
            par = self.parent[name]
            old = np.array(f.nodes[node]['translation'])
            delta = np.subtract(anchors[name], anchors.get(par, [0, 0, 0])) / 1000
            local = self.basis[par].inv().apply(delta)
            f.nodes[node]['translation'] = local.tolist()
            self.translation[name] = local - old
            f.bind[i, :3, 3] = np.array(anchors[name]) / 1000
        f.replace(f.doc['skins'][0]['inverseBindMatrices'], np.linalg.inv(f.bind).transpose(0, 2, 1).reshape(-1, 16))

    def animate(self, fn):
        seen = set()
        for clip in self.f.doc['animations']:
            tracks = {}
            for channel in clip['channels']:
                target = channel['target']
                node = self.f.nodes[target['node']]['name']
                sampler = clip['samplers'][channel['sampler']]
                index = sampler['output']
                if index in seen:
                    doc = self.f.doc
                    accessor = doc['accessors'][index].copy()
                    view = doc['bufferViews'][accessor['bufferView']].copy()
                    accessor['bufferView'] = len(doc['bufferViews'])
                    self.f.parts[accessor['bufferView']] = bytearray(self.f.array(index))
                    doc['bufferViews'].append(view)
                    sampler['output'] = len(doc['accessors'])
                    doc['accessors'].append(accessor)
                seen.add(index)
                data = self.f.array(sampler['output'])
                if target['path'] == 'translation':
                    data[:] += self.translation[node]
                tracks[node, target['path']] = data
            self.tracks = tracks
            self.root = tracks['root', 'translation']
            self.t = np.linspace(0, 1, len(self.root))
            fn(self, clip['name'])
            if clip['name'] in ('idle','perch','sit','sleep','eat','warn','attack','hit','greet','chat','look','phone','water','rake'):
                self.ground()

    def ground(self):
        world = {}
        for name in self.f.names:
            mat = np.tile(np.eye(4), (len(self.t),1,1))
            rotation = Rotation.from_quat(self.tracks[name,'rotation']).as_matrix()
            mat[:,:3,:3] = rotation*self.tracks[name,'scale'][:,None,:]
            mat[:,:3,3] = self.tracks[name,'translation']
            world[name] = world.get(self.parent[name],np.eye(4)) @ mat
        matrices = np.stack(list(world.values()),axis=1) @ np.linalg.inv(self.f.bind)
        heights = matrices[:,:,1,:].reshape(len(self.t),-1)
        floor = np.full(len(self.t),np.inf)
        for primitive in self.f.doc['meshes'][0]['primitives']:
            attrs = primitive['attributes']
            p,w,j = [self.f.array(attrs[k]) for k in ('POSITION','WEIGHTS_0','JOINTS_0')]
            points = np.c_[p,np.ones(len(p))]
            local = np.zeros((len(world),4,len(p)))
            for k in range(4):
                local[j[:,k],:,np.arange(len(p))] += points*w[:,k,None]
            y = heights @ local.reshape(-1,len(p))
            floor = np.minimum(floor,y.min(axis=1))
        self.root[:,1] += .0005-floor

    def pose(self, name, pitch=0, yaw=0, roll=0):
        angles = np.stack(np.broadcast_arrays(roll, yaw, pitch, self.t)[:3], axis=1)
        motion = Rotation.from_euler('xyz', angles, degrees=True)
        q = (self.basis[self.parent[name]].inv() * motion * self.basis[name]).as_quat()
        q[1:] *= np.cumprod(np.where((q[1:] * q[:-1]).sum(1) < 0, -1, 1))[:, None]
        self.tracks[name, 'rotation'][:] = q

    def leg(self, names, x, y, toe, bend):
        a, b, c = names
        u, v = np.diff([self.anchors[n][:2] for n in names], axis=0)
        l, m = np.linalg.norm(u), np.linalg.norm(v)
        d = np.clip(np.hypot(x, y), abs(l-m)+.001, l+m-.001)
        direction = np.arctan2(y, x)
        flex = np.arccos(np.clip((l*l+d*d-m*m)/(2*l*d), -1, 1))
        hip = direction + bend*flex
        knee = np.arctan2(d*np.sin(direction)-l*np.sin(hip), d*np.cos(direction)-l*np.cos(hip))
        du = np.rad2deg(hip-np.arctan2(u[1], u[0]))
        dv = np.rad2deg(knee-np.arctan2(v[1], v[0]))
        self.pose(a, du)
        self.pose(b, dv-du)
        self.pose(c, toe-dv)


def path_weights(names, heights, y):
    w = np.eye(len(names))
    return {n: np.interp(y, heights, row) for n, row in zip(names, w)}


class Surface:
    def __init__(self, f, index):
        self.f = f
        self.index = index
        self.points = []
        self.faces = []
        self.uv = []
        self.rgb = []
        self.weights = []
        self.seams = []

    def section(self, rows, bones, color=1, count=16, sculpt=None, weave=0, angles=None):
        base = len(self.points)
        for j, (y, x, z, rx, rz, *shade) in enumerate(rows):
            for k in range(count):
                a = 2*np.pi*k/count if angles is None else angles[k]
                c, s = np.cos(a), np.sin(a)
                fold = np.sin(7*a + .016*y) * np.sin(3*a - .022*y)
                p = np.array([x+(rx+weave*fold)*c, y, z+(rz+weave*fold)*s])
                tint = np.broadcast_to(np.array(color, float), (3,)).copy() * (shade[0] if shade else 1)
                tint *= 1 + .025*weave*fold
                if sculpt:
                    sculpt(p, tint, c, s)
                self.points.append(p)
                self.rgb.append(tint)
                self.weights.append(bones(y) if callable(bones) else bones)
                self.uv.append([k/count, (y-rows[0][0])/(rows[-1][0]-rows[0][0])])
                if j:
                    u = base + (j-1)*count + k
                    v = base + (j-1)*count + (k+1)%count
                    if k == count-1:
                        self.seams.append((len(self.faces),v,v+count))
                    self.faces.extend([(u, u+count, v), (v, u+count, v+count)])
        end = base + (len(rows)-1)*count
        for k in range(1, count-1):
            self.faces.extend([(base, base+k, base+k+1), (end, end+k+1, end+k)])

    def oval(self, centre, radii, bones, color=1, count=10, steps=6, sculpt=None):
        x,y,z = centre
        rx,ry,rz = radii
        rows = [(y+ry*np.sin(a),x,z,rx*np.cos(a),rz*np.cos(a)) for a in np.linspace(-1.52,1.52,steps)]
        self.section(rows,bones,color,count,sculpt)

    def geometry(self, unwrap):
        import trimesh
        mesh = trimesh.Trimesh(self.points, self.faces, process=False)
        faces = mesh.faces.copy()
        split = {}
        if unwrap:
            for i,a,b in self.seams:
                for index in (a,b):
                    split.setdefault(index,len(self.points)+len(split))
                faces[i,2] = faces[i+1,0] = split[a]
                faces[i+1,2] = split[b]
        ids = np.array([*range(len(self.points)),*split])
        uv = np.array(self.uv,dtype=float)[ids]
        uv[len(self.points):,0] = 1
        return faces,ids,uv,mesh.vertex_normals[ids]

    def export(self):
        faces,ids,uv,normals = self.geometry(self.index in (1,2,3) and 'jaw' in self.f.names)
        attr = self.f.doc['meshes'][0]['primitives'][self.index]
        indices = attr['attributes']
        if 'COLOR_0' not in indices:
            indices['COLOR_0'] = len(self.f.doc['accessors'])
            self.f.doc['accessors'].append(dict(bufferView=len(self.f.doc['bufferViews']), componentType=5126, count=0, type='VEC3'))
            self.f.doc['bufferViews'].append(dict(buffer=0, target=34962, byteLength=0))
        joints = np.zeros((len(self.points),4), int)
        weights = np.zeros_like(joints, float)
        for i, entry in enumerate(self.weights):
            for j, (name, weight) in enumerate(sorted(entry.items(), key=lambda kv: -kv[1])[:4]):
                joints[i,j] = self.f.names.index(name)
                weights[i,j] = weight
        for key, values in [('POSITION', np.array(self.points)[ids]*.001), ('NORMAL',normals),
                            ('TEXCOORD_0',uv), ('COLOR_0',np.clip(self.rgb,0,1)[ids]),
                            ('JOINTS_0',joints[ids]), ('WEIGHTS_0',(weights/weights.sum(1)[:,None])[ids])]:
            self.f.replace(indices[key], values)
        self.f.replace(attr['indices'], faces.reshape(-1,1))


def complexion(x,y,noise,rng):
    z = (x/512-.5)*198
    h = 1700-y/512*224
    def area(cy,cz,ry,rz):
        return np.exp(-((h-cy)/ry)**2-((abs(z)-cz)/rz)**2)
    pores = .017*noise + .040*gaussian_filter(noise,1.3)
    variations = gaussian_filter(rng.standard_normal(x.shape),7)
    flush = .075*area(1595,44,17,21)+.045*area(1594,0,11,14)
    flush += .027*area(1559,4,16,26)+variations*.25
    eye = area(1611,32,5,18)+.8*area(1627,31,7,21)
    crease = area(1611+((abs(z)-32)/10)**2,32,1.1,17)
    smile = area(1575,21+.54*(1575-h),16,1.9)
    lip = area(1557,0,6,25)
    beard = np.clip((1578-h+.17*abs(z))/24,0,1)*area(1537,36,38,53)
    beard *= .82+.18*np.cos(z*.23)
    freckles = gaussian_filter((rng.random(x.shape)<.013).astype(float),.84)
    spots = freckles*(.52*area(1600,34,17,35)+.08)
    shade = .97+pores-.095*eye-.045*crease-.046*smile-.063*beard-spots
    shade -= .18*area(1582,6,3,14)+.11*area(1548,0,3,15)+.07*area(1573,0,6,3)
    shade -= .11*area(1588,17,5,2)+.13*area(1558,24,2,3)
    shade -= .09*area(1626-.016*(abs(z)-32)**2,31,1.25,15)
    shade += .055*area(1593,0,4,6)+.044*area(1573,5,6,2)
    shade += .034*area(1613,0,19,6)+.026*area(1604,44,7,18)
    return np.stack((shade-.03*beard,shade-flush-.13*lip,shade-.85*flush-.07*lip),axis=-1)


def textile(x,y,noise,top):
    warp = np.cos(x*np.pi/2)*np.sin(y*np.pi/2)
    grain = .026*noise+.042*warp+.034*np.sin((x+y)*np.pi/3)
    grain += .19*gaussian_filter(noise,(2,7),mode='wrap')
    d = np.abs(x%256-128)
    seam = np.exp(-(d/1.5)**2)+.37*np.exp(-((d-4)/.9)**2)
    grain -= .17*seam
    grain += .09*np.exp(-((d-3)/.8)**2)*np.cos(y*np.pi/3.5)
    cuff = 34 if top else 21
    grain -= .15*np.exp(-((y-cuff)/2.3)**2)+.07*np.exp(-((y-cuff-6)/1.2)**2)
    grain += (y<cuff)*(.055*np.cos(x*np.pi/2.5)-.068)
    folds = [(54,56,.35,55),(115,99,-.26,42),(98,155,.44,33),(70,290,-.28,40),
             (100,387,-.62,29),(98,412,-.35,27)] if top else [
             (106,38,.32,51),(75,71,-.27,36),(51,207,.44,50),(101,246,-.2,42),
             (95,266,.35,48),(118,411,-.36,46)]
    for i,(cx,cy,slope,r) in enumerate(folds):
        dx = (x%256-cx) if i%2 else (256-x%256-cx)
        dy = y-cy-slope*dx-.0025*dx**2-8*np.sin(x*.021+i)
        depth = np.exp(-(dx/r)**2)
        grain += depth*(.065*np.exp(-((dy-6)/6)**2)-.14*np.exp(-(dy/4.5)**2))
    return grain


def fabric(f):
    y,x = np.mgrid[:512,:512]
    for i, image in enumerate(f.doc['images']):
        name, channel = image['name'].rsplit('_',1)
        rng = np.random.default_rng(320 + i//3)
        noise = rng.standard_normal(x.shape)
        if 'plumage' in name:
            arc = np.sin(x*np.pi/16)
            grain = .038*noise+.095*np.cos((y+arc*5)*np.pi/11)
            grain += .25*gaussian_filter(noise,(3,.55),mode='wrap')
        elif name.startswith('clothing'):
            grain = textile(x,y,noise,name=='clothing_top')
        elif name == 'shoes' and 'jaw' in f.names:
            front = np.minimum(x,512-x)
            seam = y-186+front*.75
            panel = np.exp(-(seam/5)**2)+.52*np.exp(-((seam-12)/3)**2)
            grain = .028*noise-.27*panel-.12*np.exp(-((y-104)/7)**2)
            grain -= .26*(y<65)+.15*np.exp(-((front-122)/8)**2)
        elif name == 'hair':
            from scipy.ndimage import map_coordinates
            streaks = gaussian_filter(noise,(18,.59),mode='wrap')
            bend = 24*np.sin(y*.006+x*.012)+3*np.sin(y*.019+x*.038)
            grain = 1.65*map_coordinates(streaks,[y,x+bend],order=1,mode='wrap')+.035*noise
        else:
            grain = .017*noise
        if name == 'skin' and channel == 'albedo' and 'jaw' in f.names:
            tex = complexion(x,y,noise,rng)
        elif name == 'eye' and 'jaw' in f.names:
            u,v = (x-256)/512*29,(y-256)/512*29
            r = np.hypot(u,v)
            angle = np.arctan2(v,u)
            streak = .07*np.sin(47*angle+np.sin(angle*12))+.045*np.cos(69*angle-r)
            iris = np.array([.32,.235,.17])*(1+streak[:,:,None])
            iris *= (.65+.35*np.clip((5.8-r)/1.2,0,1))[:,:,None]
            white = np.array([.73,.70,.66])*(1-.24*np.clip((r-6)/8,0,1))[:,:,None]
            tex = np.where((r<5.95)[:,:,None],iris,white)
            tex[r<2.55] = [.075,.065,.06]
            tex += np.exp(-((u-1.6)**2+(v+2.3)**2)/.83)[:,:,None]
        elif channel == 'normal':
            dy,dx = np.gradient(grain)
            tex = .5+.5*unit(np.stack((-dx,dy,np.ones_like(x)),axis=-1))
        else:
            value = .83-.45*grain if channel=='rough' else .955+grain
            tex = np.repeat(value[:,:,None],3,axis=2)
        buf = BytesIO()
        Image.fromarray(np.uint8(np.clip(tex*255,0,255))).save(buf,format='PNG')
        f.parts[image['bufferView']] = buf.getvalue()


def controls(f, anchors):
    skin = f.doc['skins'][0]
    for name, parent, origin in [('eyelids','head',(96,1620,0)),('jaw','head',(18,1596,0)),
                                 ('grip_l','hand_l',(39,738,-234)),('grip_r','hand_r',(39,738,234)),
                                 ('brow_l','head',(99,1633,-31)),('brow_r','head',(99,1633,31)),
                                 ('corner_l','head',(105,1558,-23)),('corner_r','head',(105,1558,23)),
                                 ('iris_l','eyelids',(96,1620,-31)),('iris_r','eyelids',(96,1620,31)),
                                 ('lips','head',(110,1558,0)),
                                 ('finger_l','grip_l',(42,699,-222)),('finger_r','grip_r',(42,699,222))]:
        anchors[name] = origin
        if name in f.names:
            continue
        index = len(f.nodes)
        par = skin['joints'][f.names.index(parent)]
        q = Rotation.from_matrix(f.bind[f.names.index(parent),:3,:3]).inv().as_quat()
        f.nodes[par].setdefault('children',[]).append(index)
        f.nodes.append(dict(name=name,rotation=q.tolist(),translation=[0,0,0],scale=[1,1,1]))
        f.names.append(name)
        f.bind = np.concatenate((f.bind,np.eye(4)[None]))
        skin['joints'].append(index)
        for clip in f.doc['animations']:
            ts = clip['samplers'][0]['input']
            count = len(f.array(ts))
            for path, value in [('translation',[0,0,0]),('rotation',q),('scale',[1,1,1])]:
                out = len(f.doc['accessors'])
                view = len(f.doc['bufferViews'])
                f.doc['accessors'].append(dict(bufferView=view,componentType=5126,count=count,type='VEC'+str(len(value))))
                data = bytearray(np.tile(np.array(value,dtype='<f4'),(count,1)))
                f.parts[view] = data
                f.doc['bufferViews'].append(dict(buffer=0,byteLength=len(data)))
                clip['channels'].append(dict(sampler=len(clip['samplers']),target=dict(node=index,path=path)))
                clip['samplers'].append(dict(input=ts,interpolation='LINEAR',output=out))


def facial_motion(rig, clip):
    t = rig.t
    def pulse(at, width):
        return np.exp(-((t-at)/width)**2)*np.minimum(1,30*np.minimum(t,1-t))
    def hold(start, end, rise, fall):
        def ease(v):
            v = np.clip(v,0,1)
            return v*v*(3-2*v)
        return ease((t-start)/rise)*ease((end-t)/fall)
    def move(name, x, y, z):
        delta = np.column_stack(np.broadcast_arrays(x,y,z,t)[:3])
        local = rig.basis[rig.parent[name]].inv().apply(delta*.001)
        rig.tracks[name,'translation'][:] = rig.f.nodes[rig.f.doc['skins'][0]['joints'][rig.f.names.index(name)]]['translation']+local
    smile = raise_brow = knit = glance = round_lip = spread = asymmetry = 0*t
    if clip=='greet':
        smile = hold(.015,.94,.20,.30)*(.90+.1*np.sin(t*9))
        raise_brow = .84*pulse(.17,.105)+.28*pulse(.48,.16)
        asymmetry = .22*pulse(.31,.13)
        glance = -.55*pulse(.13,.068)
    elif clip=='chat':
        smile = .44*hold(.42,.97,.18,.20)
        raise_brow = .76*pulse(.13,.09)+.45*pulse(.45,.07)+.36*pulse(.68,.08)
        asymmetry = .33*pulse(.58,.12)-.18*pulse(.20,.09)
        knit = .45*pulse(.31,.085)
        round_lip = pulse(.14,.026)+.85*pulse(.29,.032)+pulse(.52,.04)+.70*pulse(.67,.03)
        spread = pulse(.22,.045)+.88*pulse(.46,.04)+.92*pulse(.60,.04)
        glance = 1.16*hold(.31,.48,.026,.044)-.78*hold(.71,.92,.034,.05)
    elif clip=='look':
        glance = -2.10*hold(.015,.36,.032,.078)+1.94*hold(.355,.81,.039,.060)
        knit = .54*hold(.06,.95,.18,.20)
        asymmetry = .65*pulse(.54,.14)
    elif clip in ('attack','warn','hit'):
        knit = hold(.01,.98,.13,.22)
        smile = -.43*knit
        spread = .56*knit
    elif clip=='eat':
        round_lip = .58*pulse(.48,.20)
    elif clip=='run':
        knit = .21+.05*np.cos(t*4*np.pi)
    elif clip=='walk':
        glance = 1.22*hold(.51,.89,.065,.14)
        knit = .12+.18*hold(.56,.96,.14,.17)
    for name,side in [('_l',-1),('_r',1)]:
        lift = 4.7*raise_brow+side*3.6*asymmetry-2.9*knit
        move('brow'+name,.12*lift,lift,-side*1.8*knit)
        move('corner'+name,-1.4*smile+2*round_lip,5.7*smile+side*asymmetry,side*(4.6*smile+2.2*spread-3.6*round_lip))
        move('iris'+name,-.52*side*glance,0,glance)
    move('lips',3.1*round_lip-.7*spread,.55*round_lip,0)
    return 1-.16*np.maximum(smile,0)-.13*knit+.08*raise_brow


def expression(rig, clip):
    aperture = facial_motion(rig,clip)
    t = rig.t
    a = 2*np.pi*t
    blink = np.zeros_like(t)
    if clip == 'sleep':
        blink[:] = 1
    elif clip in ('idle','sit','eat','hit','warn'):
        centre = .24 if clip=='hit' else .69 if clip=='idle' else .42
        dt = (t-centre)*len(t)
        blink = np.exp(-np.square(dt/np.where(dt<0,1.45,2.35)))
        blink /= blink.max()
    rig.tracks['eyelids','scale'][:,1] = aperture*(1-.985*blink)
    opening = dict(eat=3.5, warn=6.2, attack=4.8, run=1.3, hit=3.8).get(clip,.2)
    pulse = .55-.45*np.cos(a*(3 if clip in ('eat','warn') else 1))
    if clip=='warn':
        pulse = .04+.82*np.sin(a)**2*(.78+.22*np.cos(a))+.36*np.sin(2.5*a)**4
    rig.pose('jaw',-opening*pulse)
    for side,sign in [('_l',-1),('_r',1)]:
        curl = dict(run=32,climb=44,climb_down=44,attack=48,eat=31,hit=22,crouch=13).get(clip,9)
        rig.pose('grip'+side,roll=sign*curl*(.88+.12*np.cos(a*2+sign)))


def sleeve_weights(y,side):
    joints = ['hand'+side,'forearm'+side,'upperarm'+side,'chest']
    phase = np.interp(y,[775,835,895,1015,1045,1082,1101,1150,1280,1380,1460],
                      [0,.5,.94,1.02,1.14,1.5,1.72,1.96,2.03,2.38,3])
    return path_weights(joints,[0,1,2,3],phase)


def hand(skin, side, sign, arm):
    palm = {'hand'+side:.96,'forearm'+side:.04}
    def wrist(y):
        return arm(y) if y>775 else palm
    skin.section([(723,41,sign*233,31,11,.78),(736,39,sign*234,40,16,.94),
                  (751,37,sign*235,44,18),(768,35,sign*237,43,21),(790,32,sign*238,36,19),
                  (810,29,sign*239,30,20,.89),(839,28,sign*239,35,25)],wrist,count=14)
    for k, length in enumerate([58,65,68,63]):
        x = 11+18.7*k
        spread = (k-1.5)*.8
        bend = [45,52,54,48][k]
        radius = [7.9,8.7,9.2,9][k]
        def joint(y):
            grip = np.clip((744-y)/20,.04,.98)
            distal = grip*np.clip((712-y)/24,0,1)
            return {'hand'+side:1-grip,'grip'+side:grip-distal,'finger'+side:distal}
        skin.section([(738-t*length,x+t*spread+3*t*t,sign*(235-bend*t**2.45),
                       r*radius,r*radius*1.05,shade) for t,r,shade in [
            (1,.35,.78),(.96,.75,.94),(.85,.82,1),(.69,.79,.91),(.58,.91,1),(.44,.89,.95),
            (.38,1,.98),(.25,.97,1),(0,1.1,.92)]],joint,count=8)
    skin.section([(715,74,sign*185,6,6,.82),(724,80,sign*189,10,10),(738,87,sign*204,11,12),
                  (749,84,sign*216,13,13),(764,73,sign*222,15,15),(789,57,sign*230,15,17)],
                 palm,count=10)


def patch(mesh, cols, rows, sample, reverse=False):
    start = len(mesh.points)
    for j in range(rows):
        for i in range(cols):
            u,v = i/(cols-1),j/(rows-1)
            p,tint,weights,uv = sample(u,v)
            mesh.points.append(p)
            mesh.rgb.append(np.broadcast_to(tint,(3,)))
            mesh.uv.append(uv)
            mesh.weights.append(weights)
            if i and j:
                d = start+j*cols+i
                a,b,c = d-cols-1,d-cols,d-1
                mesh.faces.extend([(a,b,c),(c,b,d)] if reverse else [(a,c,b),(c,d,b)])


def head_profile():
    from scipy.interpolate import PchipInterpolator
    profile = np.array([
        [1509,77,16,17],[1516,57,46,33],[1528,33,73,49],[1540,18,86,57],
        [1553,12,96,62],[1565,9,100,65],[1578,7,102,68],[1592,6,102,71],
        [1604,6,101,74],[1621,6,99,76],[1636,6,101,77],[1653,6,100,79],
        [1675,5,98,78],[1695,3,90,73],[1714,2,72,61],[1728,3,43,38],[1733,3,11,10]])
    return PchipInterpolator(profile[:,0],profile[:,1:])


def temples(c):
    return -17*np.exp(-((c-.34)/.095)**2)+5.5*np.exp(-((c-.61)/.125)**2)-3.8*np.exp(-((c-.87)/.09)**2)


def portrait(skin,hair,eyes):
    curve = head_profile()
    head = {'head':.94,'neck':.06}
    def mouth_weight(z, lower):
        corner = min(1,abs(z)/24)**1.7
        center = 1-corner
        return {'corner_l' if z<0 else 'corner_r':.91*corner,
                'lips':(.18 if lower else .42)*center,
                'jaw':.72*center if lower else 0,
                'head':.09*corner+(.10 if lower else .58)*center}
    def shape(y,z):
        def g(h,w,a,b):
            return np.exp(-((y-h)/a)**2-((abs(z)-w)/b)**2)
        socket = g(1620,31,10,18)
        cheek = g(1594,42,23,24)
        ridge = g(1633,29,9,24)
        tip = g(1592,0,9.4,10.3)
        wing = g(1587,12,5.7,6.2)
        bridge = g(1609,0,20,9.2)
        mouth = g(1559,0,14,29)
        philtrum = g(1573,0,7,3)
        delta = 3.8*ridge-6.0*socket+3.6*cheek+11.4*bridge+15.4*tip+8.3*wing
        delta += 3.0*g(1600,5,12,7)+3.0*g(1584,0,5,4)-1.3*philtrum+3.3*mouth
        delta += 3.4*g(1527,0,11,21)-1.2*g(1545,0,5,20)-1.7*g(1560,23,5,5)
        delta += 1.8*g(1617,0,18,14)-2.0*g(1577,17+.38*(1583-y),17,5)
        delta += 3.6*g(1617,48,26,19)+2.2*g(1550,43,22,16)
        shade = 1-.24*socket-.16*g(1582,3,4,15)-.08*g(1546,0,5,17)-.07*g(1611,33,6,17)
        tint = shade*np.array([1,.99-.052*cheek-.065*tip,.98-.055*cheek-.084*tip])
        return delta,tint
    def front(y,z):
        x,rx,rz = curve(y)
        return x+rx*np.sqrt(max(0,1-(z/rz)**2))+shape(y,z)[0]
    def sculpt(p,tint,c,s):
        if c>0:
            delta,colour = shape(p[1],p[2])
            p[0] += delta
            tint *= colour
        back = np.clip((.68-c)/1.45,0,1)
        p[1] += 22*back*np.exp(-((p[1]-1545)/37)**2)
        tint *= 1-.23*np.exp(-((p[1]-1510)/11)**2)
    def weight(y):
        share = .78*np.clip((1564-y)/16,0,1)
        return {'head':.94-share,'neck':.06,'jaw':share}
    heights = [1509,1515,1521,1528,1536,1544,1550,1556,1562,1568,1574,1580,1583,1587,
               1591,1595,1600,1606,1611,1616,1621,1626,1631,1636,1643,1652,1664,1676,1691,1706,1718,1728,1733]
    face_start = len(skin.points)
    phi = np.array([0,.056,.112,.17,.23,.30,.38,.46,.54,.62,.71,.81,.93,1.08,1.25,1.44,
                    1.64,1.85,2.08,2.33,2.6,2.87,np.pi])
    angles = np.r_[phi,2*np.pi-phi[-2:0:-1]]
    skin.section([(y,x,0,rx,rz) for y,(x,rx,rz) in zip(heights,curve(heights))],weight,
                 count=len(angles),sculpt=sculpt,angles=angles)
    for i in range(face_start,len(skin.points)):
        x,y,z = skin.points[i]
        if x<35:
            continue
        side = '_l' if z<0 else '_r'
        lift = np.exp(-((y-1634)/9)**2-((abs(z)-30)/22)**2)
        corner = np.exp(-((y-1559)/13)**2-((abs(z)-24)/16)**2)
        cheek = np.exp(-((y-1587)/18)**2-((abs(z)-42)/20)**2)
        w = skin.weights[i]
        if lift>.02:
            w['brow'+side] = .44*lift
            w['head'] -= .44*lift
        elif corner+cheek>.01:
            v = min(.80,.78*corner+.33*cheek)
            skin.weights[i] = {k:q*(1-v) for k,q in w.items()}
            skin.weights[i]['corner'+side] = v
    for side in (-1,1):
        suffix = '_l' if side<0 else '_r'
        def ear(p,tint,c,s):
            t = (p[1]-1603)/30
            p[0] -= 5*t
            p[0] += 2*t*c
            p[2] += side*(3*t-1.7*c+1.7)
            if s*side>0:
                bowl = np.exp(-((p[0]-8)/8.8)**2-((p[1]-1604)/15)**2)
                p[2] -= side*8*bowl
                tint *= 1-.74*bowl
        skin.oval([7,1603,side*74],[15,30,13],head,[.98,.78,.72],14,9,ear)
        skin.oval([15,1599,side*84],[4,7,3],head,[.94,.73,.68],7,5,ear)
        def helix(u,v):
            a = .14+4.28*u
            r = .58+.38*v
            x = 7+14*r*np.cos(a)-4*r*np.sin(a)
            y = 1603+29*r*np.sin(a)
            z = side*(75+12*np.sqrt(1-r*r)+3*np.sin(a)+3*np.sin(np.pi*v))
            tint = np.array([.96,.75,.67])*(.65+.35*np.sin(np.pi*v))
            return [x,y,z],tint,head,[u,v]
        patch(skin,13,3,helix,side<0)
        def nostril(p,tint,c,s):
            p[0] = front(p[1],p[2])+.5+1.4*c
            p[1] += .27*(abs(p[2])-8)
        skin.oval([0,1584,side*8],[1.2,1.65,3.8],head,[.17,.065,.048],8,5,nostril)
        def orbit(u):
            a = 2*u-1
            z = side*(31+14.1*a)
            arch = (1-a*a)**.72
            mid = 1619.7+1.1*a-.65*a*a
            return z,mid-3.5*arch,mid+3.75*arch,arch
        def globe(u,v):
            z,lo,hi,arch = orbit(u)
            y = lo+(hi-lo)*v
            x = front(1621,z)+1.55+3.15*arch-.038*(y-1621)**2
            focus = .94*min(1,(1-abs(2*u-1))*1.8)
            lid = {'eyelids':.94-focus,'iris'+suffix:focus,'neck':.06}
            return [x,y,z],(.92-.37*v**3)*(.56+.44*arch),lid,[u,.5-(y-1620.75)/29]
        patch(eyes,15,5,globe,side<0)
        for upper in [False,True]:
            def eyelid(u,v):
                z,lo,hi,arch = orbit(u)
                rim = hi if upper else lo
                offset = (12 if upper else -10)*v*(.52+.48*arch)
                y = rim+offset
                x0 = globe(u,int(upper))[0][0]+.68
                x = x0*(1-v)+v*(front(y,z)-1.35)+1.6*np.sin(np.pi*v)-.95*np.exp(-((v-.55)/.17)**2)
                shade = ([.067,.80,.54,.91,1] if upper else [.39,.94,.83,.93,1])[int(v*4)]
                mix = .94*(1-v)**1.8
                return [x,y,z],np.array([shade,.88*shade,.82*shade]),{'head':.94-mix,'eyelids':mix,'neck':.06},[u,v]
            patch(skin,15,5,eyelid,(side<0)==upper)
        def brow(u,v):
            z = side*(13+41*u)
            y = 1632+3.6*np.sin(3.2*u)-1.5*u+side*.47+(v-.5)*(5.1-3.4*u)*(.1+.9*min(1,u*6))
            amount = .94*(1-.32*u)
            weights = {'brow'+suffix:amount,'head':.94-amount,'neck':.06}
            return [front(y,z)+1.75,y,z],(.42+.13*np.sin(u*47)+.28*v),weights,[u,v]
        patch(hair,15,3,brow,side<0)
    for upper in [False,True]:
        def lip(u,v):
            t = 2*u-1
            z = 25*t
            arch = 1-t*t
            line = 1558+.85*t*t-.54*np.cos(2*np.pi*t)
            depth = (4.2+1.4*np.exp(-((abs(t)-.26)/.18)**2) if upper else -5.7)*arch
            y = line+v*depth
            x = front(y,z)+(1.65+3.1*np.sin(np.pi*v)+(.85 if upper else 0))*arch-1.2*v**4
            tint = np.array([.81,.44,.42]) if upper else np.array([.98,.63,.58])
            return [x,y,z],tint*(.32+.68*min(1,v*4)),mouth_weight(z,not upper),[u,v]
        patch(skin,19,5,lip,not upper)
    def inner_mouth(u,v):
        t = 2*u-1
        z = 22*t
        y = 1557.2+.75*t*t+1.5*v-.54*np.cos(2*np.pi*t)
        x = front(y,z)+.85*(1-t*t)
        low,high = mouth_weight(z,True),mouth_weight(z,False)
        weights = {k:low[k]*(1-v)+high[k]*v for k in low}
        return [x,y,z],[.16,.046,.035],weights,[u,v]
    patch(skin,15,3,inner_mouth)
    def incisors(u,v):
        t = (2*u-1)*.71
        a = abs(t)
        p,_,weights,_ = inner_mouth(.5+.5*t,.64+.21*v+.08*a)
        p[0] += .63*(1-t*t)
        shade = (.67+.13*(1-v)-.29*a)*(.8 if round(u*16)%2==0 else 1)
        return p,shade,weights,[.18,.5]
    patch(eyes,17,2,incisors)
    for i,(x,y,z) in enumerate(skin.points):
        if i>=face_start and x>18 and abs(z)<82:
            skin.uv[i] = [.5+z/198,(1700-min(y,1699))/224]
        else:
            u,v = skin.uv[i]
            skin.uv[i] = [.03+.12*u,.03+.19*v]
    def hairline(p,tint,c,s):
        t = p[1]/10
        edge = 1663-32*(1-c)-53*max(0,-c)-15*abs(s)**3
        edge += temples(c)+4.7*np.sin(s*5+.2)+2.6*np.sin(s*24)+1.7*np.cos(s*61)
        y = edge+(1733-edge)*t
        x,rx,rz = curve(y)
        swell = np.sin(t*np.pi)
        lift = 2.6+7*swell+2.5*np.sin(s*19+5*t)+1.5*np.cos(c*47-5*t)
        lift = lift*(.5+.5*min(1,9*t))+1.4*np.exp(-((c-.34)/.095)**2)
        p[1] = y+12*t+6*s*swell
        lift = max(lift,2.1+2.7*swell)
        p[0] = x+(rx+lift)*c+3*swell
        p[2] = (rz+lift*.86)*s-3.5*t
        tint *= .78+.12*np.sin(s*37+t*4)+.09*np.sin(c*55+t*9)-.19*(1-t)**5
    start = len(hair.points)
    hair.section([(y,0,0,1,1) for y in [0,.35,1.3,3,5,6.8,8.1,9.2,9.8,10]],
                 head,count=47,sculpt=hairline)


    for j in range(47):
        if (j*19)%7>=4:
            continue
        i = start+j
        a,b = hair.points[i], hair.points[start+(j+1)%47]
        tip = a*.75+b*.25+np.array([0,-1.4-(j*3)%4,1.0])
        index = len(hair.points)
        hair.points.append(tip)
        hair.uv.append([j/47,0])
        hair.rgb.append(np.array([.54,.53,.5]))
        hair.weights.append(head)
        hair.faces.extend([(index,i,i+94),(index,i+94,start+(j+1)%47)])

def sample_run(f):
    from scipy.spatial.transform import Slerp
    run = next(clip for clip in f.doc['animations'] if clip['name']=='run')
    times = run['samplers'][0]['input']
    old = f.array(times).ravel().astype(float)
    count = round((old[-1]-old[0])*60)+1
    if count<=len(old):
        return
    new = np.linspace(old[0],old[-1],count)
    def write(index,data):
        f.replace(index,data)
        view = f.doc['accessors'][index]['bufferView']
        f.parts[view] = bytearray(f.parts[view])
    for sampler in run['samplers']:
        index = sampler['output']
        keys = f.array(index)
        if keys.shape[1]==4:
            values = Slerp(old,Rotation.from_quat(keys))(new).as_quat()
        else:
            values = np.stack([np.interp(new,old,v) for v in keys.T],axis=1)
        write(index,values)
    write(times,new[:,None])


def social_clips(f):
    from copy import deepcopy
    clips = f.doc['animations']
    idle = next(a for a in clips if a['name']=='idle')
    def track(index,values):
        attr = deepcopy(f.doc['accessors'][index])
        attr['count'] = len(values)
        if 'min' in attr:
            attr['min'] = values.min(axis=0).tolist()
            attr['max'] = values.max(axis=0).tolist()
        view = len(f.doc['bufferViews'])
        data = bytearray(np.asarray(values,dtype='<f4'))
        f.parts[view] = data
        f.doc['bufferViews'].append(dict(buffer=0,byteLength=len(data)))
        attr['bufferView'] = view
        f.doc['accessors'].append(attr)
        return len(f.doc['accessors'])-1
    for name,duration in [('greet',2.6),('chat',3.8),('look',3.2),('phone',4.4),('water',4.8),('rake',2.1)]:
        if any(c['name']==name for c in clips):
            continue
        clip = deepcopy(idle)
        clip['name'] = name
        count = round(duration*30)+1
        times = track(idle['samplers'][0]['input'],np.linspace(0,duration,count)[:,None])
        for sampler in clip['samplers']:
            sampler['input'] = times
            index = sampler['output']
            sampler['output'] = track(index,np.tile(f.array(index)[0],(count,1)))
        clips.append(clip)


ELBOW = [(1014,-4,229,59,1),(1033,-7,228,65,1),(1045,-10,228,55,.69),
         (1060,-13,227,65,1),(1075,-14,226,62,.91),(1087,-14,226,66,1),
         (1101,-11,225,53,.61),(1120,-8,224,63,1)]
ELBOW_RADII = {y:r for y,_,_,r,_ in ELBOW}


def elbow_fold(p,tint,c,s):
    if p[1] not in ELBOW_RADII:
        return
    tilt = (p[1]-1068)*.038
    outer = s*np.sign(p[2])
    crease = np.clip(.63+.43*c+.33*outer*np.sin(tilt),.04,1)
    smooth = (61-ELBOW_RADII[p[1]])*(1-crease)
    p[0] += c*smooth
    p[2] += s*smooth
    p[1] += outer*(7+12*np.sin(tilt))+8*c*np.cos(tilt)
    tint[:] = .96+crease*(tint-1)


def tailored(rows):
    fitted = []
    for y,x,z,r,v in rows:
        k = np.interp(y,[820,1040,1250,1340,1390,1434],[.94,.88,.86,.79,.75,.72])
        fitted.append((y,x,z-r*(1-k)*np.interp(y,[1150,1340],[0,.55]),r*k,v))
    return fitted


def outsole(mesh, sign, foot):
    for i,(x,width) in enumerate([(-56,22),(-31,36),(-5,44),(68,48),(94,46),(120,40),(146,32),(172,18)]):
        def tread(p,tint,c,s):
            p[0] += (1 if i<3 else -1)*abs(p[2]-sign*98)*.24
        mesh.section([(y,x,sign*98,r,width,k) for y,r,k in [(1,8,.26),(5,10,.34),(11,10,.21)]],
                     foot,count=8,sculpt=tread)


def laces(mesh, sign, foot, shade):
    def wrap(p,tint,c,s):
        p[1] -= .010*(p[2]-sign*98)**2
    for i in range(4):
        mesh.oval([125-15*i,77+6*i,sign*98],[5,4,35],foot,shade,8,4,wrap)


def pedestrian(f):
    anchors = dict(root=(0,938,0), spine=(0,1070,0), chest=(0,1250,0),
                   neck=(0,1442,0), head=(20,1530,0))
    skin, top, jeans, shoes, hair, eyes = [Surface(f,i) for i in range(6)]
    def trunk(y):
        return path_weights(['root','spine','chest','neck'], [917,1120,1340,1540], y)

    top.section([(876,-6,0,131,167,.69),(895,-6,0,135,170),(932,-4,0,133,167),
                 (941,0,0,134,168,.76),(959,3,0,137,168),(988,0,0,129,161),
                 (1023,2,0,134,162),(1080,5,0,126,158),(1150,4,0,124,161),
                 (1250,2,0,134,178),(1320,0,0,127,187),(1387,-5,0,108,192),
                 (1420,-4,0,92,164),(1452,-2,0,76,96,.8)], trunk, count=24, weave=4)
    top.section([(1260,-94,0,45,55,.64),(1310,-103,0,60,104),
                 (1390,-87,0,75,143),(1440,-58,0,86,121),
                 (1468,-37,0,70,102),(1475,-33,0,50,95,.59)],trunk,count=18,weave=3)
    top.section([(1416,0,0,101,116,.56),(1440,0,0,98,107),(1459,1,0,94,98),
                 (1464,1,0,86,90,.75),(1466,1,0,73,77,.4)],trunk,count=18,weave=2.2)
    top.section([(y,x,0,4,3) for y,x in [(882,128),(945,140),(985,135),(1030,138),
                 (1080,133),(1150,131),(1250,140),(1320,135),(1390,110),(1440,103),(1462,94)]],
                 trunk,.46,6)
    top.oval([105,1425,0],[5,15,5],trunk,.22,8)
    jeans.section([(789,0,0,75,119,.53),(832,-9,0,111,151),(892,-8,0,116,157),
                   (934,-6,0,109,149)],{'root':1},count=20)
    for side, sign in [('_l',-1),('_r',1)]:
        anchors.update({'thigh'+side:(0,935,sign*90),'shin'+side:(14,493,sign*94),
                        'foot'+side:(0,79,sign*98),'upperarm'+side:(-6,1380,sign*186),
                        'forearm'+side:(-14,1082,sign*226),'hand'+side:(28,835,sign*238)})
        def leg(y):
            return path_weights(['foot'+side,'shin'+side,'thigh'+side,'root'],[34,294,694,1040],y)
        def arm(y):
            return sleeve_weights(y,side)
        jeans.section([(y,x,z*sign,r,w,v) for y,x,z,r,w,v in [
            (99,0,99,62,56,.6),(111,0,99,64,59,1),(132,0,99,65,59,.9),
            (145,3,99,59,54,.7),(167,-1,99,66,56,1),(213,1,99,60,54,1),
            (314,-7,96,69,61,.96),(394,-5,95,69,63,1),(451,10,94,65,62,.86),
            (478,17,94,70,61,1),(503,16,94,67,63,.85),(526,12,93,72,66,1),
            (580,11,92,79,69,1),(699,7,91,96,79,1),(803,0,87,107,86,1),
            (899,-4,85,106,83,.82)]],leg,count=16,weave=2.8)
        foot = {'foot'+side:1}
        outsole(shoes,sign,foot)
        shoes.section([(y,x,sign*98,r,w,v) for y,x,r,w,v in [
            (6,56,122,47,.18),(10,58,133,56,.26),(18,58,134,57,.38),
            (22,58,134,57,.91),(28,58,132,56,.31),(32,58,130,55,.95),(57,53,123,54,1),
            (70,37,105,53,1),(92,11,79,52,.86),(134,0,61,51,.7)]],
            foot,count=16)
        laces(shoes,sign,foot,.34)
        top.section([(y,x,z*sign,r,r*.91,v) for y,x,z,r,v in tailored([
            (826,29,239,39,.72),(865,25,237,41,1),(870,25,237,50,.63),
            (892,22,236,55,1),(941,11,235,51,.88),*ELBOW,
            (1140,-6,222,63,1),(1260,-3,209,71,1),(1340,-6,191,81,1),
            (1390,-6,177,73,1),(1422,-5,164,52,.96),(1434,-6,151,29,.94)])],arm,count=16,weave=2.3,sculpt=elbow_fold)
        hand(skin,side,sign,arm)
    neck = lambda y: path_weights(['chest','neck','head'],[1400,1494,1570],y)
    def throat(p,tint,c,s):
        h = p[1]
        p[0] += 3.2*np.exp(-((h-1493)/13)**2)*max(0,c)**7
        tendon = np.exp(-((abs(s)-.55-.004*(h-1470))/.13)**2)*max(0,c)
        p[0] += 4.0*tendon
        tint *= (.93+.08*tendon-.16*np.exp(-((h-1527)/16)**2)*max(c,0))
    skin.section([(1415,-8,0,78,89),(1450,-6,0,66,68),(1476,-7,0,63,57),
                  (1495,-8,0,63,53),(1514,-7,0,66,52),(1526,-4,0,75,54),
                  (1544,-2,0,78,55),(1568,-4,0,75,58)],neck,count=14,sculpt=throat)
    controls(f,anchors)
    sample_run(f)
    social_clips(f)
    portrait(skin,hair,eyes)
    for mesh in (skin,top,jeans,shoes,hair,eyes):
        mesh.export()
    fabric(f)
    Rig(f,anchors).animate(human_motion)


def reach(rig, side, target, palm, twist=0, follow_hand=False):
    names = ['upperarm'+side,'forearm'+side,'hand'+side]
    parent = rig.parent[names[0]]
    def world(name):
        if name not in rig.anchors:
            return Rotation.identity(), np.zeros(3)
        rot,pos = world(rig.parent[name])
        return rot*Rotation.from_quat(rig.tracks[name,'rotation']),pos+rot.apply(rig.tracks[name,'translation']*1000)
    rotation,origin = world(parent)
    start = origin+rotation.apply(rig.tracks[names[0],'translation']*1000)
    u,v = np.diff([rig.anchors[n] for n in names],axis=0)
    l,m = np.linalg.norm(u),np.linalg.norm(v)
    axis = unit(target-start)
    d = np.clip(np.linalg.norm(target-start,axis=1),abs(l-m)+1,l+m-1)
    pole = np.array([-.38,-1,.62 if side=='_r' else -.62])
    bend = unit(pole-(axis@pole)[:,None]*axis)
    along = (d*d+l*l-m*m)/(2*d)
    first = axis*along[:,None]+bend*np.sqrt(np.maximum(0,l*l-along**2))[:,None]
    second = axis*d[:,None]-first
    def turn(a,b):
        a,b = unit(a),unit(b)
        cross = np.cross(a,b)
        angle = np.arctan2(np.linalg.norm(cross,axis=1),b@a)
        return Rotation.from_rotvec(unit(cross)*angle[:,None])
    upper = turn(u,first)
    lower = Rotation.from_rotvec(unit(second)*np.radians(twist))*turn(v,second) if twist else turn(v,second)
    if follow_hand:
        forearm = unit(second)
        toward = upper.apply(unit(v))
        normal = np.cross(toward,forearm)
        angle = np.arctan2(np.linalg.norm(normal,axis=1),np.sum(toward*forearm,axis=1))
        swing = Rotation.from_rotvec(unit(normal)*angle[:,None])*upper
        relative = (palm*swing.inv()).as_quat()
        twist_angle = np.unwrap(2*np.arctan2(np.sum(relative[:,:3]*forearm,axis=1),relative[:,3]))
        twist_angle -= np.round(twist_angle[0]/(2*np.pi))*2*np.pi
        lower = Rotation.from_rotvec(forearm*(.65*twist_angle)[:,None])*swing
    for name,rot in zip(names,[upper,lower,palm]):
        desired = rot*rig.basis[name]
        q = (rotation.inv()*desired).as_quat()
        q[1:] *= np.cumprod(np.where((q[1:]*q[:-1]).sum(1)<0,-1,1))[:,None]
        rig.tracks[name,'rotation'][:] = q
        rotation = desired


def gestures(rig,clip):
    t = rig.t
    a = 2*np.pi*t
    pulse = .5-.5*np.cos(a)
    if clip=='jump':
        tuck = np.sin(np.pi*t)**1.45
        rig.root[:] = np.column_stack([0*t,902-34*tuck,8*np.sin(a)])*.001
        rig.pose('root')
        rig.pose('spine',-7-6*tuck)
        rig.pose('chest',-5*tuck)
        rig.pose('neck',4+5*tuck)
        rig.pose('head',3+2*tuck)
        for side,sign in [('_l',-1),('_r',1)]:
            x = sign*(48+153*tuck)
            y = -820+(145+55*sign)*tuck
            rig.leg([n+side for n in ('thigh','shin','foot')],x,y,-14*tuck,1)
            rig.pose('upperarm'+side,-12+(47-28*sign)*tuck,0,-sign*(8+12*tuck))
            rig.pose('forearm'+side,29+38*tuck)
            rig.pose('hand'+side,-6)
        return
    if clip=='sit':
        for side,sign in [('_l',-1),('_r',1)]:
            wrist = np.column_stack([296+14*sign+2*np.sin(a),rig.root[:,1]*1000+100,sign*(126+2*np.cos(a))])
            palm = Rotation.from_euler('zx',[85,-sign*83],degrees=True)
            reach(rig,side,wrist,palm,-sign*42)
        return
    if clip=='eat':
        f = np.clip((pulse-.06)/.82,0,1)
        f = f*f*(3-2*f)
        rig.pose('spine',-2-3*f)
        rig.pose('chest',-2-2*f)
        rig.pose('neck',-5*f, -4*f)
        rig.pose('head',-4-4*f+1.5*np.sin(3*a),3*f)
        wrist = np.column_stack([345-129*f+14*np.sin(a),1080+296*f,235-169*f])
        palm = Rotation.from_euler('xyz',np.column_stack([12+118*f,-8*f,49-37*f]),degrees=True)
        reach(rig,'_r',wrist,palm)
    elif clip=='warn':
        level = .72+.28*pulse
        wave = np.sin(2*a)
        rig.pose('neck',3,4*np.sin(a))
        rig.pose('head',-3+2*np.sin(a),5*np.sin(a))
        wrist = np.column_stack([325-68*level,1240+322*level,284+65*wave])
        palm = Rotation.from_euler('xyz',np.column_stack([15*wave,-76+4*wave,122+41*level]),degrees=True)
        reach(rig,'_r',wrist,palm)



def hand_task(rig,clip):
    t = rig.t
    a = t*2*np.pi
    def grasp(side,point,palm,curl):
        sign = 1 if side=='_r' else -1
        grip = [43,721,207] if clip=='phone' else [42,725,sign*205]
        wrist = point+palm.apply(np.subtract(rig.anchors['hand'+side],grip))
        reach(rig,side,wrist,palm,follow_hand=True)
        rig.pose('grip'+side,roll=sign*min(curl,21))
        rig.pose('finger'+side,roll=sign*max(0,curl-21)*2.1)
    if clip=='phone':
        tap = sum(np.exp(-((t-k)/.037)**2) for k in [.21,.31,.64])
        rig.pose('spine',-4)
        rig.pose('chest',-4-1.4*np.cos(a))
        rig.pose('neck',-12+2*np.cos(a))
        rig.pose('head',-17-2*tap,-2,2*np.sin(a))
        centre = np.column_stack([425+8*np.sin(a),1252+14*np.cos(a),37+9*np.sin(a)])
        y = unit(np.array([-.61,-.79,0]))
        x = unit(np.cross(y,[.79,-.61,.38]))
        palm = Rotation.from_matrix(np.column_stack([x,y,np.cross(x,y)]))
        palm = Rotation.from_euler('z',2*np.sin(a[:,None]),degrees=True)*palm
        grasp('_r',centre,palm,12)
        point = centre+palm.apply(np.column_stack([-16+6*np.sin(2*a),-10+15*np.sin(a),-44+24*tap]))
        left = Rotation.from_euler('xyz',np.column_stack([-5+0*t,-24+3*np.sin(a),114+2*tap]),degrees=True)
        wrist = point-left.apply([44,-155,34])
        reach(rig,'_l',wrist,left,follow_hand=True)
        rig.pose('grip_l',roll=-4)
    elif clip=='water':
        pour = (.5-.5*np.cos(a))**.72
        rig.pose('spine',-3-4*pour,-3)
        rig.pose('chest',-3-4*pour,-5+4*np.sin(a))
        rig.pose('neck',-8,-6)
        rig.pose('head',-12-4*pour,-9+6*np.sin(a))
        rig.pose('upperarm_l',-18-5*pour,0,9)
        rig.pose('forearm_l',24+6*pour)
        centre = np.column_stack([274+163*pour,949+114*pour,328+67*np.sin(a)])
        palm = Rotation.from_euler('yz',np.column_stack([6+12*np.sin(a),-4-53*pour]),degrees=True)
        grasp('_r',centre,palm,52)
    elif clip=='rake':
        draw = .5-.5*np.cos(a)
        lift = np.maximum(-np.sin(a),0)**2
        rig.pose('spine',-11+6*draw,4-8*draw)
        rig.pose('chest',-10+6*draw,8-16*draw)
        rig.pose('neck',-7)
        rig.pose('head',-11,-6+9*draw)
        axis = unit(np.column_stack([-.425+.17*draw,.89+.04*draw,-.34+.013*np.sin(a)]))
        rail = unit(np.column_stack([axis[:,2],np.zeros_like(t),-axis[:,0]]))
        palm = Rotation.from_matrix(np.stack([axis,np.cross(rail,axis),rail],axis=2))
        toe = np.column_stack([765-183*draw+8*lift,6+110*lift,414+21*np.sin(a)])
        point = toe-palm.apply([-1044,74,0])
        grasp('_r',point,palm,56)
        grasp('_l',point+axis*328,palm*Rotation.from_euler('x',-22,degrees=True),54)


def social_motion(rig, clip):
    t = rig.t
    a = 2*np.pi*t
    def smooth(v):
        v = np.clip(v,0,1)
        return v*v*(3-2*v)
    def sustained(start,end,up,down):
        return smooth((t-start)/up)*smooth((end-t)/down)
    if clip in ('phone','water','rake'):
        hand_task(rig,clip)
    elif clip=='greet':
        raised = sustained(.025,.79,.23,.26)
        wave = np.sin(2*np.pi*(t-.24)*6)*sustained(.19,.60,.07,.09)
        rig.pose('chest',-1-2*raised,6*raised)
        rig.pose('neck',-3*raised,-3*raised)
        rig.pose('head',3*raised-6*np.sin(np.pi*sustained(.06,.38,.16,.16)/2),-3*raised,3*raised)
        rig.pose('grip_r',roll=8-12*raised)
        wrist = np.column_stack([48+96*raised+139*np.sin(raised*np.pi),838+690*raised,260+222*raised+44*wave])
        palm = Rotation.from_euler('zyx',np.column_stack([165*raised,-70*raised,22*wave]),degrees=True)
        reach(rig,'_r',wrist,palm,follow_hand=True)
    elif clip=='chat':
        explain = sustained(.03,.69,.18,.20)
        reply = sustained(.52,.98,.16,.18)
        beat = explain*(.5-.5*np.cos(5*a))
        rig.pose('chest',-1.6-1.8*beat,5*explain-4*reply)
        rig.pose('neck',-.7,-2*explain+2*reply)
        rig.pose('head',1.2-3.8*beat-5.8*reply*np.sin(4*a)**2,-3*explain+3*reply,3*np.sin(a))
        rig.pose('upperarm_r',-6+15*explain+7*beat,0,-3-10*explain)
        rig.pose('forearm_r',14+60*explain+11*beat,4+12*explain,-28*explain)
        rig.pose('hand_r',-6+8*beat,4, -21*explain)
        rig.pose('upperarm_l',-6+12*reply,0,3+6*reply)
        rig.pose('forearm_l',14+61*reply,-6-13*reply,17*reply)
        syllable = sum(v*np.exp(-((t-q)/w)**2) for q,w,v in [
            (.09,.026,2.3),(.14,.018,3.4),(.22,.03,4.1),(.29,.021,2.9),(.34,.017,1.8),
            (.46,.025,3.7),(.52,.018,2.6),(.60,.03,3.9),(.67,.023,2.5)])
        rig.pose('jaw',-.15-syllable)
    elif clip=='look':
        attend = sustained(.03,.94,.19,.25)
        scan = 14*sustained(.04,.50,.16,.12)-12*sustained(.34,.94,.14,.23)
        rig.pose('spine',-1-6*attend,scan*.22)
        rig.pose('chest',-1-4*attend,scan*.26)
        rig.pose('neck',-7*attend,scan*.25)
        rig.pose('head',1-10*attend,scan*.43,-4*attend)


def walking_step(p, drop):
    swing = np.clip((p-.60)/.31,0,1)
    x = 280+990*(swing*swing*(3-2*swing)-p)
    pitch = np.interp(p,[0,.10,.50,.535,.567,.60,.67,.73,.80,.87,.93,1],
                       [7,0,0,-1,-8,-19,-35,-32,-17,4,13,7])
    radians = np.deg2rad(pitch)
    sole = 78*(np.cos(radians)-1)+np.maximum(65*np.sin(radians),-180*np.sin(radians))
    lift = np.interp(p,[0,.60,.67,.73,.80,.833,.867,.90,.933,.967,1],
                      [0,0,27,54,74,96,109,64,23,3,0])
    return x,-856+drop+sole+lift,pitch


def human_motion(rig, clip):
    expression(rig,clip)
    if clip in ('eat','warn','jump','sit'):
        gestures(rig,clip)
        return
    if clip not in ('walk','run','crouch','idle','greet','chat','look','phone','water','rake'):
        return
    t = rig.t
    a = 2*np.pi*t
    run, low, idle = clip == 'run', clip == 'crouch', clip in ('idle','greet','chat','look','phone','water','rake')
    if clip=='walk':
        drop = 41+20*np.cos(2*a-.065)
    elif idle:
        drop = np.full_like(t,7)
    else:
        duty = .39 if run else .66
        half = 382 if run else 222
        cycle = np.cos(2*(a-np.pi*duty))
        drop = 119+21*cycle if run else 246+13*cycle
    shift = -24 if clip=='walk' else 0 if idle else 10 if run else 28
    rig.root[:] = np.column_stack([0*t,938-drop,shift*np.sin(a-.23)])*.001
    rig.pose('root')
    twist = (7 if run else 1.6 if idle else 4)*np.cos(a)
    lean = 15 if run else 23 if low else 2
    rig.pose('spine',-lean*.64,twist*.49,1.0*np.sin(a-.23) if idle else 0)
    load = 1.8+1.35*np.sin(a-.48)+.65*np.cos(2*a-.9) if clip=='walk' else 0
    glance = (.5+.5*np.cos(a-4.63))**5 if clip=='walk' else 0
    rig.pose('chest',-lean*.36+1.2*np.sin(a),twist*.51,load)
    rig.pose('neck',lean*.46,-twist*.55,-load*.62)
    rig.pose('head',lean*.4-1.2*np.sin(a)-4*glance,-twist*.45+(1.1*np.sin(a) if idle else -5*glance),-load*.38)
    if clip=='walk':
        traction = np.sin(a-.5)**2
        shoulder = np.subtract(rig.anchors['upperarm_r'],rig.anchors['chest'])
        offset = np.column_stack([9*np.cos(a-.65),-6-12*traction,4+5*traction])
        rig.tracks['upperarm_r','translation'][:] = rig.basis['chest'].inv().apply((shoulder+offset)*.001)
    for side, offset, sign in [('_l',0,-1),('_r',.5,1)]:
        p = (t+offset)%1
        if clip=='walk':
            x,y,toe = walking_step(p,drop)
        elif idle:
            x = np.full_like(t,sign*41)
            y = -856+drop
            toe = np.zeros_like(t)
        else:
            swing = np.clip((p-duty)/(1-duty),0,1)
            swing_lift = np.sin(np.pi*swing)
            coast = .065 if run else .1
            u = np.clip((swing-coast)/(1-2*coast),0,1)
            progress = u*u*u*(10-15*u+6*u*u)
            x = half*(1-2*(p-progress)/duty)
            y = -856+drop+(258 if run else 78)*swing_lift**(1.08 if run else 1.5)
            toe = -swing_lift**2*(54 if run else 26)*np.cos(2.3*swing)
        rig.leg([n+side for n in ('thigh','shin','foot')],x,y,toe,1)
        if idle:
            foot = 'foot'+side
            turn_out = rig.basis[foot].inv()*Rotation.from_euler('y',-sign*7,degrees=True)*rig.basis[foot]
            rig.tracks[foot,'rotation'][:] = (Rotation.from_quat(rig.tracks[foot,'rotation'])*turn_out).as_quat()
        swing_arm = np.cos(2*np.pi*(p-.055))*(36 if run else 1.6 if idle else 21)
        spread = 2.1 if idle else 5.0 if run else 3.3
        turn = sign*(8 if run else 4.5)*np.sin(2*np.pi*p)
        rig.pose('upperarm'+side,-swing_arm-(32 if run else 8)+lean,turn,-sign*spread)
        rig.pose('forearm'+side,(76 if run else 13 if idle else 24)-swing_arm*.24,sign*(9 if run else 5))
        rig.pose('hand'+side,-6+(1.8 if idle else 4)*np.sin(2*np.pi*p+.64),sign*4)
    if idle:
        social_motion(rig,clip)


def shaft(mesh, points, radii, colors, weights, count=8, across=(0,0,1)):
    base = len(mesh.points)
    rows = [(i,0,0,r,w) for i,(r,w) in enumerate(radii)]
    mesh.section(rows,lambda i: weights[i],count=count)
    for i, p in enumerate(points):
        axis = unit(np.subtract(points[min(i+1,len(rows)-1)],points[max(0,i-1)]))
        u = unit(np.cross(axis,across))
        v = np.cross(u,axis)
        for k in range(count):
            ix = base+i*count+k
            a,_,b = mesh.points[ix]
            mesh.points[ix] = p+a*u+b*v
            mesh.rgb[ix] = np.asarray(colors[i])*(.88+.12*np.cos(2*np.pi*k/count))


def bird(f, species):
    crow = species == 'carrion_crow'
    sparrow = species == 'house_sparrow'
    scale = 1.36 if crow else .45 if sparrow else 1
    body, eyes, wings = [Surface(f,i) for i in range(3)]
    head_y = 167 if crow else 174 if sparrow else 214
    head_x = 85 if crow else 105
    head_r = 35 if crow else 41 if sparrow else 31
    anchors = dict(root=(0,116,0),neck=(52,143,0),head=(head_x-14,head_y-9,0),
                   mouth=(159,head_y-13,0),tail_a=(-60,109,0))
    ink = np.array([.025,.031,.044])
    ash = np.array([.23,.26,.30])
    umber = np.array([.24,.106,.041])
    crown = np.array([.104,.13,.15])
    foot = np.array([.53,.092,.087]) if not (crow or sparrow) else ink if crow else np.array([.51,.25,.14])
    base = ink if crow else umber if sparrow else ash
    chest = base if crow else np.array([.55,.45,.32]) if sparrow else np.array([.24,.23,.26])
    cover = ink*1.55 if crow else umber if sparrow else ash*1.35
    face = {'head':.92,'neck':.08}
    def torso(y):
        return path_weights(['root','neck','head'],[104,head_y-26,head_y+7],y)
    def marking(p,tint,c,s):
        x,y,z = p
        tint[:] = chest if c>-.45 else base
        if crow:
            tint *= .72+.64*(y/200)
        if sparrow and y>143 and c>.78:
            tint[:] = ink
        if not (crow or sparrow) and y>145:
            purple = np.array([.135,.061,.116])
            green = np.array([.039,.151,.137])
            h = y+14*c+6*np.sin(z*.16)
            collar = purple+(green-purple)*np.clip((h-161)/24,0,1)
            collar += (crown-collar)*np.clip((h-188)/18,0,1)
            tint[:] += (collar-tint)*np.clip((y-143)/20,0,1)
        tint *= .89+.085*np.cos(.35*z+.12*y)
    profile = [(48,-5,0,29,19),(57,-3,0,58,36),(70,-8,0,83,48),
               (89,-8,0,98,56),(109,-5,0,107,59),(128,4,0,100,57),
               (143,24,0,85,52)]
    if crow:
        profile += [(154,48,0,66,46),(165,66,0,49,37),(177,77,0,32,26),(185,79,0,23,19)]
    elif sparrow:
        profile += [(158,48,0,68,49),(173,72,0,49,40),(185,88,0,34,32)]
    else:
        profile += [(155,45,0,68,48),(165,61,0,52,43),(177,75,0,42,37),
                    (192,87,0,34,31),(202,95,0,29,27),(217,100,0,23,21)]
    body.section(profile,torso,count=26,sculpt=marking)
    def crown_pattern(p,tint,c,s):
        x,y,z = p
        if sparrow:
            if y>head_y+19:
                tint[:] = [.255,.211,.166] if abs(z)<22 else umber
            elif (y>head_y+1 and x>head_x-3) or (x>head_x+21 and y<head_y):
                tint[:] = ink
            elif x>head_x-12:
                tint[:] = [.59,.53,.44]
        tint *= 1+.12*s
    body.oval([head_x,head_y,0],[head_r*1.13,head_r,head_r*.94],face,
              ink if crow else umber if sparrow else crown,24,12,crown_pattern)
    bill = ink if crow else [.145,.09,.047] if sparrow else [.13,.108,.099]
    for lower in (False,True):
        w = 12 if sparrow else 10 if crow else 7
        h = 9 if lower else 14
        x = head_x+head_r*.71
        points = [(x,head_y-6-10*lower,0),(x+14,head_y-5-9*lower,0),
                  (153,head_y-10-5*lower,0),(164-3*lower,head_y-15,0)]
        shaft(body,points,[(h,w),(h*.66,w*.85),(h*.35,w*.5),(.8,1.1)],
              [bill]*4,[face,face,{'head':.62,'mouth':.38},{'mouth':.79,'head':.21}] if lower else [face]*4)
    if not (crow or sparrow):
        body.oval([137,head_y+2,0],[10,6,7],face,[.75,.72,.7])
    for side, sign in [('_l',-1),('_r',1)]:
        eye = [head_x+9,head_y+5,sign*head_r*.9]
        iris = [.84,.29,.05] if not (crow or sparrow) else [.102,.065,.03]
        eyes.oval(eye,[6.4,6.4,3],face,iris,12)
        eyes.oval(np.add(eye,[.8,0,sign*2]),[4.3,4.6,2.1],face,[.004,.004,.006])
        eyes.oval(np.add(eye,[2.4,1.6,sign*3.9]),[.85,.85,.5],face,.92,6,4)
        a,b,c = 'thigh'+side,'shank'+side,'foot'+side
        z = sign*23
        anchors.update({a:(0,95,z),b:(-25,46,z),c:(5,8,z),
                        'wing'+side:(49,132,sign*42),'wingtip'+side:(-45,120,sign*53)})
        hip = {a:.74,'root':.26}
        ankle = {c:.89,b:.11}
        shaft(body,[anchors[a],(-14,64,z),anchors[b],(-13,31,z),anchors[c]],
              [(21,17),(17,14),(6,6),(4,4),(4,4)],
              [base,base,foot,foot,foot],[hip,hip,{a:.48,b:.52},{a:.12,b:.88},ankle])
        for dx,dz in [(37,0),(28,-15),(28,15),(-21,0)]:
            tip = [dx+5,4,z+dz]
            shaft(body,[anchors[c],(5+dx*.53,4,z+dz*.5),tip,(5+1.16*dx,1,z+dz*1.15)],
                  [(3.7,3.6),(3.1,3.2),(2.1,2.5),(.34,.39)],[foot,foot,foot,ink],[ankle]*4,6)
        def wing(x):
            u = np.clip((4-x)/97,.08,.94)
            return {'wing'+side:1-u,'wingtip'+side:u}
        def feather(start,end,width,depth,hue):
            points = np.linspace(start,end,6)
            points[:,2] += sign*np.sin(np.linspace(0,np.pi,6))*4
            shades = [1,1.12,.92,.83,.69,.84]
            if not (crow or sparrow) and end[0] < -91:
                shades = [1,.83,.36,.8,.29,.58]
            shaft(wings,points,[(width*w,depth*w) for w in [.45,.95,1,.89,.65,.15]],
                  [hue*v for v in shades],[wing(x) for x in points[:,0]],7)
        shaft(wings,[(66,123,sign*39),(43,121,sign*48),(10,121,sign*52),
                     (-35,118,sign*51),(-78,111,sign*40),(-116,103,sign*24)],
              [(19,8),(34,13),(43,14),(39,12),(26,8),(10,4)],
              [cover,cover,cover,cover*.79,cover*.72,cover*.42],
              [wing(x) for x in (66,43,10,-35,-78,-116)],16)
        for i in range(10):
            q = i/9
            flight = ink*1.6 if crow else umber*.46 if sparrow else ash*.45
            reach = 94+68*np.sin(q*1.95)
            if crow:
                reach += 12*np.sin(q*2.25)
            feather((-24,91+q*55,sign*(56+5*np.sin(q*np.pi))),
                    (-reach,71+q*64,sign*(33-17*q)),6.8,2,flight)
        for row in range(2):
            for i in range(8):
                q = i/7
                tone = cover*(.76+.25*q+.09*np.sin(i*3.4))
                if sparrow and row==1 and i in (3,4):
                    tone = np.array([.47,.36,.21])
                edge = 27*abs(q-.45) + 5*np.sin(i*2.3)
                feather((22+27*row,95+q*52,sign*(58+6*np.sin(q*np.pi))),
                        (-94+46*row+edge,79+q*62,sign*(49+11*row+8*np.sin(q*np.pi))),
                        10.5,3,tone)
    for i in range(-5,6):
        z = i*5
        tail = {'tail_a':.92,'root':.08}
        shaft(body,[(-51,110,z*.62),(-104,96,z*.91),(-155,89,z*1.24),(-172+abs(i)*2,88,z*1.27)],
              [(5,6),(4,7),(3,7),(1,4)],[base,base*.85,base*.48,base*.65],
              [{'tail_a':.43,'root':.57},tail,tail,tail],7,across=(0,1,0))
    for mesh in (body,eyes,wings):
        mesh.points = np.asarray(mesh.points)*scale
        mesh.export()
    fabric(f)
    fly = next(a for a in f.doc['animations'] if a['name']=='fly')
    duration = .32 if crow else .125 if sparrow else .21
    for i in {s['input'] for s in fly['samplers']}:
        f.replace(i, np.linspace(0,duration,len(f.array(i)))[:,None])
    rig = Rig(f,{n:np.array(p)*scale for n,p in anchors.items()})
    rig.animate(lambda r,clip: bird_motion(r,clip,scale,sparrow,crow))


def bird_motion(rig, clip, scale, sparrow, crow):
    t = rig.t
    a = 2*np.pi*t
    flying = clip == 'fly'
    for side, sign in [('_l',-1),('_r',1)]:
        w = 'wing'+side
        tip = 'wingtip'+side
        if flying:
            flap = 48*np.cos(a)+8
            yaw = sign*(82+8*np.sin(a))
            sweep = Rotation.from_euler('y',yaw[:,None],degrees=True)
            twist = Rotation.from_euler('x',np.full((len(t),1),-sign*90),degrees=True)
            lift = Rotation.from_euler('x',(-sign*flap)[:,None],degrees=True)
            q = rig.basis['root'].inv()*lift*sweep*twist*rig.basis[w]
            rig.tracks[w,'rotation'][:] = q.as_quat()
            rig.tracks[w,'scale'][:] = [1,1.31,1.24]
            rig.pose(tip,19*np.sin(a-.25),-sign*(9+7*np.sin(a)),0)
        else:
            rig.pose(w,1.5*np.cos(a) if clip=='idle' else 0)
            rig.tracks[w,'scale'][:] = 1
            rig.pose(tip)
    if clip not in ('walk','run','crouch','idle','fly','perch','eat','sleep','sit'):
        return
    rig.root[:] = np.array(rig.anchors['root'])*.001
    if flying:
        rig.root[:,1] -= .009*scale*np.cos(a-.45)
        rig.pose('root',-10)
        rig.pose('neck',-11 if crow else -19)
        rig.pose('head',22 if crow else 29)
        rig.pose('tail_a',-12+5*np.sin(a))
        for side in ('_l','_r'):
            rig.pose('thigh'+side,-46)
            rig.pose('shank'+side,-87)
            rig.pose('foot'+side,-17)
        return
    rig.pose('root')
    if clip == 'eat':
        peck = (.5-.5*np.cos(2*a))**2
        lean = -9-21*peck
        rig.pose('root',lean)
        rig.pose('neck',-10-(48 if crow or sparrow else 50)*peck)
        rig.pose('head',-15+22*peck,5*np.sin(a))
        rig.pose('mouth',-7*peck)
        rig.pose('tail_a',-5*peck)
        rig.root[:,1] -= scale*.001*(21*(1-np.cos(np.deg2rad(lean)))+6*peck)
        for side in ('_l','_r'):
            rig.pose('thigh'+side,-lean-5*peck)
            rig.pose('shank'+side,11*peck)
            rig.pose('foot'+side,-6*peck)
        return
    if clip in ('sleep','sit'):
        asleep = clip == 'sleep'
        rig.pose('neck', (27 if asleep else 4)+2*np.sin(a), 26 if asleep else 0)
        rig.pose('head',-43 if asleep else -6, 87 if asleep else 11*np.sin(a))
        rig.pose('mouth')
        rig.pose('tail_a',-2)
        for side in ('_l','_r'):
            rig.leg([n+side for n in ('thigh','shank','foot')],scale*(12+0*t),
                    scale*((-40 if asleep else -53)+1.2*np.sin(a)),0,-1)
        return
    if clip in ('idle','perch'):
        turn = 17*np.tanh(3*np.sin(a)) + 7*np.sin(2*a)
        rig.pose('neck',2*np.cos(a),turn*.36)
        rig.pose('head',4*np.sin(2*a),turn*.64,4*np.sin(a))
        rig.pose('tail_a',2*np.sin(a-.32))
        for side in ('_l','_r'):
            for bone in ('thigh','shank','foot'):
                rig.pose(bone+side)
        return
    run = clip=='run'
    low = clip=='crouch'
    hop = sparrow and run
    duty = .46 if run else .65 if low else .6
    half = 43 if run else 25 if low else 32
    phase = a if hop else 2*a
    bob = -21 if low else -10 if run else -5
    bob += 23*np.maximum(0,-np.sin(a))**2 if hop else (4 if run else 2)*np.cos(phase)
    rig.root[:,1] += bob*scale*.001
    nod = 6*np.sin(phase)+2*np.sin(2*phase)
    rig.pose('neck',nod-7*low)
    rig.pose('head',-nod*.88)
    rig.pose('tail_a',3*np.sin(phase-.6))
    for side,offset in [('_l',0),('_r',0 if hop else .5)]:
        p = (t+offset)%1
        swing = np.clip((p-duty)/(1-duty),0,1)
        coast = .065 if run else .1
        u = np.clip((swing-coast)/(1-2*coast),0,1)
        progress = u**3*(10-15*u+6*u*u)
        x = half*(1-2*(p-progress)/duty)
        arc = np.sin(np.pi*swing)**1.55
        y = -87-bob+(32 if run else 19)*arc
        rig.leg([n+side for n in ('thigh','shank','foot')],x*scale,y*scale,-17*arc,-1)



def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output',type=Path)
    parser.add_argument('--source',type=Path,default=Path('assets/models/figures'))
    parser.add_argument('--kind',nargs='*',default=['person', 'feral_pigeon', 'house_sparrow', 'carrion_crow'])
    args = parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=True)
    for kind in args.kind:
        figure = Figure(args.source/(kind+'.glb'))
        if kind == "person":
            pedestrian(figure)
        else:
            bird(figure, kind)
        figure.save(args.output/(kind+'.glb'))


if __name__ == '__main__':
    main()
