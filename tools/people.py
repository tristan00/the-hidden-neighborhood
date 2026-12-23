from copy import deepcopy
from pathlib import Path

import numpy as np
import trimesh

from packed_glb import PackedGlb
from refine_bipeds import ELBOW, Figure, Surface, elbow_fold, head_profile, laces, outsole, patch, path_weights, sleeve_weights, tailored, temples


class Wardrobe(PackedGlb):
    def __init__(self, figure):
        self.parts = {}
        self.buf = b''
        self.source = figure
        self.nodes = deepcopy(figure.nodes)
        self.doc = dict(asset={'version':'2.0'}, buffers=[{}], nodes=self.nodes,
                        accessors=[], bufferViews=[], materials=[], meshes=[], scenes=[], scene=0)
        skin = deepcopy(figure.doc['skins'][0])
        skin['inverseBindMatrices'] = self.data(figure.array(skin['inverseBindMatrices']),'MAT4')
        self.doc['skins'] = [skin]
        body = next(i for i,n in enumerate(self.nodes) if 'mesh' in n)
        self.nodes[body] = dict(name='body')
        for n in self.nodes:
            if body in n.get('children',[]):
                n['children'].remove(body)

    def data(self, array, kind, target=None, bounds=False):
        dtype = {'f': '<f4', 'u': '<u2', 'i': '<u2'}[array.dtype.kind]
        values = np.ascontiguousarray(array,dtype=dtype)
        index = len(self.doc['bufferViews'])
        view = dict(buffer=0,byteLength=values.nbytes)
        if target:
            view['target'] = target
        self.parts[index] = values.tobytes()
        self.doc['bufferViews'].append(view)
        accessor = dict(bufferView=index,componentType=5126 if dtype=='<f4' else 5123,
                        count=len(values),type=kind)
        if bounds:
            accessor.update(min=values.min(axis=0).tolist(),max=values.max(axis=0).tolist())
        self.doc['accessors'].append(accessor)
        return index

    def add(self, name, slot, vertices, faces, uv, colours, joints, weights, normals=None):
        if normals is None:
            normals = trimesh.Trimesh(vertices,faces,process=False).vertex_normals
        if (len(vertices)>65535 or not np.isfinite(vertices).all() or not np.allclose(weights.sum(axis=1),1)
                or np.max(joints)>=len(self.source.names) or np.min(uv)<0 or np.max(uv)>1):
            raise ValueError(name)
        attrs = {key:self.data(value,kind,34962,key=='POSITION') for key,value,kind in [
            ('POSITION',vertices,'VEC3'),('NORMAL',normals,'VEC3'),
            ('TEXCOORD_0',uv,'VEC2'),('COLOR_0',colours,'VEC3'),
            ('JOINTS_0',joints,'VEC4'),('WEIGHTS_0',weights,'VEC4')]}
        material = len(self.doc['materials'])
        self.doc['materials'].append(dict(name=slot))
        primitive = dict(attributes=attrs,indices=self.data(faces.reshape(-1,1),'SCALAR',34963),material=material)
        self.nodes.append(dict(name=name,mesh=len(self.doc['meshes']),skin=0))
        self.doc['meshes'].append(dict(name=name,primitives=[primitive]))
        self.doc['scenes'].append(dict(name=name,nodes=[*self.source.doc['scenes'][0]['nodes'],len(self.nodes)-1]))
        print(name,len(faces))

    def surface(self, name, slot, mesh):
        j = np.zeros((len(mesh.points),4),np.uint16)
        w = np.zeros_like(j,dtype=float)
        for i,weights in enumerate(mesh.weights):
            for k,(joint,weight) in enumerate(sorted(weights.items(),key=lambda a:-a[1])[:4]):
                j[i,k] = self.source.names.index(joint)
                w[i,k] = weight
        faces,ids,uv,normals = mesh.geometry(slot in ('clothing_top','clothing_bottom','shoes'))
        self.add(name,slot,np.array(mesh.points)[ids]*.001,faces,uv,
                 np.clip(mesh.rgb,0,1)[ids],j[ids],(w/w.sum(axis=1)[:,None])[ids],normals)

    def source_part(self, slot):
        for p in self.source.doc['meshes'][0]['primitives']:
            if self.source.doc['materials'][p['material']]['name']==slot:
                attr = p['attributes']
                return (self.source.array(attr['POSITION']).astype(float),
                        self.source.array(p['indices']).reshape(-1,3),
                        *(self.source.array(attr[k]).copy() for k in ('TEXCOORD_0','COLOR_0','JOINTS_0','WEIGHTS_0')))
        raise ValueError(slot)


def faces(w):
    for name, width, chin, nose, lips, cheek, age in [
        ('oval',-.075,-4,-3,.93,1,0),('square',.15,5,4,1.07,-2,0),
        ('round',.105,-8,-5,1.13,4,0),('long',-.04,8,5,.96,-3,0),
        ('mature',.055,4,3,1.05,-3,1)]:
        for slot in ('skin','eye'):
            vertices,tri,uv,rgb,joints,weights = w.source_part(slot)
            x,y,z = (vertices.T*1000)
            def patch_at(h,a,r,b):
                return np.exp(-((y-h)/a)**2-((abs(z)-r)/b)**2)
            front = np.clip((x-20)/42,0,1)
            jaw = np.clip((1605-y)/54,0,1)*np.clip((y-1490)/25,0,1)
            lower = np.clip((1613-y)/30,0,1)*np.clip((y-1490)/30,0,1)
            vertices[:,2] *= 1+width*jaw+front*(lips-1-width)*patch_at(1558,11,15,22)
            vertices[:,1] -= .001*chin*jaw*np.clip((1563-y)/32,0,1)
            vertices[:,0] += .001*front*lower*(nose*patch_at(1595,18,0,14)+cheek*patch_at(1584,26,44,22))
            if age:
                folds = patch_at(1611,3,33,15)+patch_at(1570,16,25,5)+patch_at(1547,5,15,21)
                if slot=='skin':
                    rgb *= (1-.18*front*folds)[:,None]
                vertices[:,1] -= .003*front*patch_at(1570,28,50,21)
            w.add(name,slot,vertices,tri,uv,rgb,joints,weights)


def haircuts(w):
    head = {'head':.94,'neck':.06}
    profile = head_profile()
    points,tri,uv,rgb,joints,weights = w.source_part('hair')
    for style in ['crop','bun','wave','bob','receding']:
        mesh = Surface(w,0)
        brow = np.flatnonzero((points[:,0]>.05)&(points[:,1]<1.638))
        brow_faces = tri[np.all(np.isin(tri,brow),axis=1)]
        used = np.unique(brow_faces)
        mesh.points.extend(points[used]*1000)
        mesh.faces.extend(np.searchsorted(used,brow_faces))
        mesh.rgb.extend(rgb[used])
        mesh.uv.extend(uv[used])
        mesh.weights.extend({w.source.names[j]:v for j,v in zip(joints[i],weights[i]) if v>0} for i in used)
        def shape(p,tint,c,s):
            t = p[1]/10
            edge = 1665-32*(1-c)-52*max(0,-c)-16*abs(s)**3
            texture = np.sin(17*s+7*t)+.55*np.cos(23*c-9*t)
            lift = 4
            if style=='crop':
                edge += 9*c+2.2*texture
                lift += 2*texture
            if style=='bun':
                edge += 12*c+2*texture
                lift += 7*(1-c)+1.9*texture
            if style=='wave':
                edge += 9*s-7*max(0,c)+3.5*texture
                lift += 6+4*texture+6*c*c
            if style=='bob':
                edge += 8*c+6*s+3*texture
                lift += 7+2*texture
            if style=='receding':
                edge += 43*c*c*(c>0)+18*abs(s)+2*texture
                lift += 1.2*texture
            edge += temples(c)+.94*np.sin(39*s+2*c)
            lift = lift*(.3+.7*min(1,8*t))+1.2*np.exp(-((c-.34)/.095)**2)
            y = edge+(1733-edge)*t
            x,rx,rz = profile(y)
            swell = np.sin(t*np.pi)
            lift = max(lift,2.1+3*swell)
            p[0] = x+(rx+lift)*c-(6*swell if style=='bun' else 0)
            p[1] = y+(6 if style in ('crop','receding') else 14)*t
            sweep = -10*swell*c*c if style=='wave' else 0
            p[2] = (rz+lift*.84)*s+sweep
            tint *= .74+.08*texture+.12*np.sin(41*s+8*t)
            if style=='crop':
                tint *= .77+.26*t
        mesh.section([(y,0,0,1,1) for y in (0,.45,1.8,3.6,5.5,7,8.4,9.5,10)],
                     head,count=40,sculpt=shape)
        for i in range(40):
            a,b = mesh.points[len(used)+i],mesh.points[len(used)+(i+1)%40]
            if a[0]<8:
                continue
            tip = .32*a+.68*b+np.array([.9,-(.85+(i*13)%4*.65),.8*np.sign(a[2])])
            f = len(mesh.points)
            mesh.points.append(tip)
            mesh.uv.append([(i+.6)/40,0])
            mesh.rgb.append(np.array([.54,.48,.41]))
            mesh.weights.append(head)
            mesh.faces.append((f,len(used)+i+40,len(used)+(i+1)%40))
        if style=='bun':
            def knot(p,tint,c,s):
                p[0] += 3*np.cos(7*s+.02*p[1])
                tint *= .81+.14*np.sin(26*s+.08*p[1])
            mesh.oval([-98,1670,0],[52,52,48],head,.94,16,8,knot)
            mesh.oval([-87,1658,0],[21,49,45],head,.5,12,5)
        if style=='bob':
            def curls(u,v):
                a = 1.07+(2*np.pi-2.14)*u
                c,s = np.cos(a),np.sin(a)
                h = 1473+11*c+10*np.sin(9*a)
                y = h+(1695-h)*v
                r = 89+10*np.sin(v*3)-13*v**5+4*np.sin(13*a+3*v)
                pos = [2+(r+17)*c+8*(1-v),y,r*s*(1-.16*(1-v)**2)]
                shade = .74+.15*np.cos(a*19+v*3)
                return pos,shade,{'head':.71+.23*v,'neck':.29-.23*v},[u,v]
            def inner(u,v):
                p,shade,weights,uv = curls(u,v)
                return [p[0]*.81,p[1]+3,p[2]*.78],shade*.61,weights,uv
            start = len(mesh.points)
            patch(mesh,19,6,curls)
            inside = len(mesh.points)
            patch(mesh,19,6,inner,True)
            for line in [list(range(19)),list(range(0,114,19))[::-1],list(range(18,114,19))]:
                for a,b in zip(line,line[1:]):
                    mesh.faces.extend([(start+a,start+b,inside+a),(inside+a,start+b,inside+b)])
        w.surface(style,'hair',mesh)


def garments(w):
    def torso(y):
        return path_weights(['root','spine','chest','neck'],[917,1120,1340,1540],y)
    for style in ['crew','bomber','coat','stripe']:
        mesh = Surface(w,0)
        coat = style=='coat'
        jacket = style=='bomber'
        ease = 15 if coat else 9 if jacket else 0
        def tailoring(p,tint,c,s):
            if style=='stripe' and 1150<=p[1]<1250:
                tint *= .32
            if coat and p[1]<960:
                p[2] *= 1.11
                p[0] += 28*c
            if jacket and p[1]<960:
                p[2] *= 1.05
            if jacket and 986<p[1]<1120:
                p[0] += 12*c
            if coat and c>0:
                p[0] += 6*np.exp(-((p[2]-18)/6)**2)
        hem = 822 if coat else 908 if jacket else 878
        body = [(hem,8,137,177,.68),(hem+9,7,138,178,1),(935,5,130,169,.9),
                (962,7,129,166,.75),(971,7,136,168,1),(993,9,139,168,1),
                (1060,4,128,158,1),(1095,3,125,154,.93),(1150,1,123,158,1),
                (1153,1,124,159,1),(1248,0,131,176,1),(1250,0,131,177,1),
                (1330,-2,122,188,1),(1382,-4,108,192,1),(1417,-3,92,164,.96),
                (1435,-1,81,126,.94),(1442,0,69,77,.78)]
        mesh.section([(y,x,0,r+ease,b+ease,k) for y,x,r,b,k in body],torso,
                     count=19,weave=2.5,sculpt=tailoring)
        if coat:
            for i,(x,y,z) in enumerate(mesh.points):
                if y<910:
                    right = np.clip(.5+z/110,0,1)
                    share = .50*np.clip((x+45)/124,0,1)
                    mesh.weights[i] = {'root':1-share,'thigh_l':share*(1-right),'thigh_r':share*right}
        if coat or jacket:
            collar = 1500 if coat else 1470
            def fold(p,tint,c,s):
                rise = np.clip((p[1]-1415)/(collar-1415),0,1)
                p[1] -= max(0,c)**4*(55 if coat else 30)*rise
                tint *= .89+.08*s
            mesh.section([(1438,-6,0,81,84,.46),(1470,-5,0,77,76,.56),
                          (1486,-4,0,74,71,.55),(1489,-4,0,68,67,.33)],
                         torso,[.48,.61,.85],count=18,weave=1.4)
            mesh.section([(1415,-3,0,99,108,.64),(1435,0,0,92,102),
                          (collar-23,0,0,94,101,.7),(collar-18,0,0,101,107),
                          (collar-7,0,0,97,100),(collar,0,0,91,94,.76),
                          (collar+1,0,0,75,74,.52)],torso,count=18,sculpt=fold)
            def seam(y):
                return (28 if coat and y<960 else 12 if jacket and 986<y<1120 else 0)
            mesh.section([(y,x+r+ease+seam(y)+4,0,5,5) for y,x,r,_,_ in body[:-1]],torso,.31,6)
            if coat:
                for y in [870,990,1110,1230,1350]:
                    x = np.interp(y,[a[0] for a in body],[a[1]+a[2]+ease for a in body])
                    mesh.oval([x+seam(y)+2,y,27],[7,11,11],torso,.27,8,4)
            else:
                mesh.oval([119,1408,0],[8,22,9],torso,.30,8,4)
        else:
            mesh.section([(1418,3,0,92,108,.7),(1440,1,0,85,94,.85),
                          (1456,2,0,78,79,.82),(1457,2,0,70,70,.47)],torso,count=18)
        for side,sign in [('_l',-1),('_r',1)]:
            def arm(y):
                return sleeve_weights(y,side)
            def sleeve(p,tint,c,s):
                if style=='stripe' and 1150<=p[1]<1250:
                    tint *= .32
                if coat or jacket:
                    p[2] += sign*3
                elbow_fold(p,tint,c,s)
            rows = [(821,28,239,37,.78),(830,27,238,40,.98),(881,23,236,41,.9),
                    (887,22,236,54,.73),(900,21,235,56,1),(965,10,232,53,.95),
                    *ELBOW,
                    (1150,-6,221,61,1),(1154,-6,221,61,1),(1248,-3,209,68,1),(1250,-3,209,68,1),
                    (1340,-4,194,77,1),(1384,-5,183,72,1),(1414,-4,164,59,1),(1430,-3,151,38,.95)]
            mesh.section([(y,x,z*sign,r+ease*.55,(r+ease*.55)*.92,v) for y,x,z,r,v in tailored(rows)],arm,
                         count=15,weave=2,sculpt=sleeve)
            if jacket or coat:
                def pocket(u,v):
                    z = sign*(59+54*u+10*v)
                    y = 973+u*100+14*v
                    front = np.interp(y,[a[0] for a in body],[a[2] for a in body])
                    width = np.interp(y,[a[0] for a in body],[a[3] for a in body])
                    x = (front+ease)*np.sqrt(1-(z/(width+ease))**2)+(24 if jacket else 12)
                    return [x,y,z],.54+.2*v,torso(y),[u,v]
                patch(mesh,6,2,pocket,sign<0)
        if coat:
            for i,(x,y,z) in enumerate(mesh.points):
                if y<910 and x>135 and abs(z)<44:
                    mesh.weights[i] = {'root':.5,'thigh_l':.25,'thigh_r':.25}
        w.surface(style,'clothing_top',mesh)


def trousers(w):
    for style in ['straight','tapered']:
        mesh = Surface(w,0)
        trim = style=='tapered'
        mesh.section([(793,0,0,75,116,.59),(839,-9,0,108,149),(882,-7,0,113,154),
                      (933,-4,0,103,145,.79)],{'root':1},count=18)
        for side,sign in [('_l',-1),('_r',1)]:
            def leg(y):
                return path_weights(['foot'+side,'shin'+side,'thigh'+side,'root'],[34,294,694,1040],y)
            def creases(p,tint,c,s):
                tint *= 1-.26*abs(s)**75
                if p[1]<168 and trim:
                    tint *= .68
                if not trim and p[1]>170:
                    p[0] += (c**25)*4
            rows = [(102,4,99,65,55,.56),(114,3,99,67,59,1),(135,1,99,69,62,.89),
                    (155,0,99,68,62,1),(163,-2,99,68,63,.78),(175,1,99,70,64,1),
                    (262,-7,98,74,67,.94),(389,-4,96,73,69,1),(465,10,94,71,67,.87),
                    (493,15,94,74,67,1),(526,12,93,75,69,.86),(583,8,92,81,74,1),
                    (672,-2,91,91,78,1),(762,-1,87,101,86,1),(803,1,87,107,88,.86),
                    (899,-4,85,106,82,.73)]
            def narrow(y):
                return 1-.18*np.clip((694-y)/452,0,1) if trim else 1
            mesh.section([(y,x,sign*z,r*narrow(y),b*narrow(y),shade) for y,x,z,r,b,shade in rows],
                         leg,count=16,weave=1.8 if trim else 3.3,sculpt=creases)
        w.surface(style,'clothing_bottom',mesh)


def footwear(w):
    for style in ['boot','trainer']:
        mesh = Surface(w,0)
        for side,sign in [('_l',-1),('_r',1)]:
            foot = {'foot'+side:1}
            boot = style=='boot'
            outsole(mesh,sign,foot)
            rows = [(6,55,120,44,.19),(10,57,133,54,.23),(18,57,135,57,.34),
                    (24,58,134,57,.87),(28,58,130,55,.36),(32,59,131,54,1),
                    (55,55,126,54,.89),(68,40,110,52,1),(84,15,79,51,.99),
                    (112,3,64,49,.91),(121,0,57,46,.75)]
            if boot:
                rows = rows[:-1]+[(156,-4,65,55,1),(165,-4,66,56,.63),(178,-6,69,59,.85)]
            def finish(p,tint,c,s):
                if 18<p[1]<25 and not boot:
                    tint[:] = .95
                if p[0]>135 and p[1]>30:
                    tint *= .65
                if not boot and p[1]>30:
                    tint *= np.array([.44,.55,.76])*(.65+.35*abs(c))
            mesh.section([(y,x,sign*98,r,b,k) for y,x,r,b,k in rows],foot,count=12,sculpt=finish)
            laces(mesh,sign,foot,.35 if boot else .99)
        w.surface(style,'shoes',mesh)


def fit_garment(w, slot, garment, profile):
    points,tri,uv,colours,joints,weights = garment
    shoulder,chest,waist,belly,hips,leg,arm,slope = profile
    x,y,z = (points.T*1000).astype(float)
    side = np.sign(z)
    def blend(a,b):
        t = np.clip((y-a)/(b-a),0,1)
        return t*t*(3-2*t)
    def band(centre,spread):
        return np.exp(-((y-centre)/spread)**2)
    if slot=='clothing_top':
        arm_bones = [i for i,n in enumerate(w.source.names) if n.startswith(('upperarm_', 'forearm_', 'hand_'))]
        sleeve = (weights*np.isin(joints,arm_bones)).sum(axis=1)>.001
        fit = 1-blend(1360,1450)
        width = np.interp(y,[900,1060,1140,1270,1380,1440],[hips,waist,waist,chest,shoulder,shoulder*.5])
        depth = np.interp(y,[900,1060,1140,1270,1380,1440],[hips*.65,waist*.6,waist*.6,chest*.8,shoulder*.5,0])
        front = np.clip(x/96,0,1)
        torso_x = x*(1+depth*fit)+belly*front*band(1055,137)
        torso_z = z*(1+width*(1-blend(1400,1450)))
        outer = np.clip((abs(z)-80)/120,0,1)
        drop = slope*outer*band(1400,68)
        centre_z = np.interp(y,[821,970,1080,1260,1340,1384,1430],[239,232,226,205,185,173,146])
        centre_x = np.interp(y,[821,970,1080,1260,1430],[29,10,-14,-3,-5])
        cuff = blend(850,1030)
        move = np.interp(y,[850,1040,1160,1270,1375,1430],
                         [0,waist*90,waist*105,chest*156,shoulder*176,shoulder*155])
        sleeve_x = x+(x-centre_x)*arm*cuff
        sleeve_z = z+side*move+(z-side*centre_z)*arm*cuff
        fitted = np.stack([np.where(sleeve,sleeve_x,torso_x), y-drop, np.where(sleeve,sleeve_z,torso_z)],axis=1)
    else:
        thigh = blend(130,550)*(1-blend(680,880))
        seat = blend(525,835)
        fitted = np.stack([x*(1+leg*thigh+.65*hips*seat), y,
                           z*(1+hips*seat)+(z-92*side)*leg*thigh],axis=1)
    fitted *= .001
    unique,lookup = np.unique(fitted,axis=0,return_inverse=True)
    lookup = lookup.ravel()
    normals = trimesh.Trimesh(unique,lookup[tri],process=False).vertex_normals[lookup]
    return fitted,tri,uv,colours,joints,weights,normals


def silhouettes(w):
    profiles = {
        'lean':(-.095,-.11,-.135,-5,-.073,-.14,-.11,13),
        'broad':(.082,.105,.03,1,.018,.085,.11,3),
        'full':(.028,.112,.192,31,.13,.145,.13,8),
        'curved':(-.078,-.048,-.102,4,.128,.065,-.058,15),
    }
    garments = [('base',slot,w.source_part(slot)) for slot in ('clothing_top','clothing_bottom')]
    for mesh in w.doc['meshes']:
        prim = mesh['primitives'][0]
        slot = w.doc['materials'][prim['material']]['name']
        if slot not in ('clothing_top','clothing_bottom'):
            continue
        attr = prim['attributes']
        data = (w.array(attr['POSITION']),w.array(prim['indices']).reshape(-1,3),
                *(w.array(attr[k]) for k in ('TEXCOORD_0','COLOR_0','JOINTS_0','WEIGHTS_0')))
        garments.append((mesh['name'],slot,data))
    for style,slot,garment in garments:
        for name,profile in profiles.items():
            w.add(style+'/'+name,slot,*fit_garment(w,slot,garment,profile))


def main():
    root = Path(__file__).resolve().parents[1]/'assets'/'models'
    w = Wardrobe(Figure(root/'figures'/'person.glb'))
    faces(w)
    haircuts(w)
    garments(w)
    trousers(w)
    footwear(w)
    silhouettes(w)
    target = root/'people'/'variants.glb'
    target.parent.mkdir(exist_ok=True)
    w.save(target)


if __name__=='__main__':
    main()
