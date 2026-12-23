import argparse
import json
import os
import subprocess
import tempfile
from io import BytesIO
from pathlib import Path
import tomllib

import numpy as np
import trimesh
from PIL import Image
from scipy.interpolate import PchipInterpolator, CubicSpline
from scipy.ndimage import gaussian_filter, map_coordinates
from scipy.spatial.transform import Rotation

from packed_glb import PackedGlb
from refine_figures import unit
from anatomy import SPECS


ROOT = Path(__file__).resolve().parents[1]
SPECIES = tomllib.loads((ROOT/'defs/sim/species.toml').read_text())['kind']
BRUSH = 'brushtail_possum'
RING = 'ringtail_possum'
SKUNK = 'striped_skunk'
MARTEN = 'stone_marten'
HEDGE = 'european_hedgehog'
GREY = 'grey_squirrel'
FOX = 'fox_squirrel'
RED = 'red_squirrel'
SQUIRRELS = (GREY,FOX,RED)
RAT = 'brown_rat'
OPOSSUM = 'virginia_opossum'
BARE_TAIL = (RAT,OPOSSUM)
VULPES = 'red_fox'
RACCOON = 'raccoon'
BADGER = 'eurasian_badger'
CAT = 'cat'
DOG = 'dog'
PETS = (CAT,DOG)
WOODLAND = (VULPES,RACCOON,BADGER,CAT,DOG)
COILED = WOODLAND+(SKUNK,MARTEN)
PROFILES = {
    BRUSH: (177,182,117,165,92,379,65,169,24, '80766a','d5c3a5','393335','bd7769'),
    RING: (148,154,103,160,83,367,52,107,21, '846452','eee1c6','bb6938','bf7870'),
    SKUNK: (158,163,105,149,77,312,54,58,16, '29282c','2c2726','231f20','33272a'),
    MARTEN: (124,127,95,144,73,307,59,96,16, '624638','c4a778','38272a','925a54'),
    HEDGE: (202,207,139,155,98,245,81,62,19, '947559','c9ae89','583f36','2d2225'),
    GREY: (175,184,139,135,125,379,79,108,26, '82786b','eee8d8','a18466','75524a'),
    FOX: (183,191,140,136,125,373,82,102,25, '866343','e49951','c37335','694137'),
    RED: (154,170,125,129,120,396,75,126,26, 'a64a23','f3dec2','943c1c','5e342b'),
    RAT: (148,151,115,163,98,281,69,95,20, '725c47','b8a892','d9a292','bd726b'),
    OPOSSUM: (181,173,131,211,113,327,83,117,20, '81786e','bdb5a9','242024','d48580'),
    VULPES: (133,151,112,162,106,555,73,151,16, 'b35421','f2e5cb','241d1b','171517'),
    RACCOON: (188,190,143,151,119,398,95,101,19, '776957','c4b7a0','302822','181416'),
    BADGER: (208,196,117,190,103,334,79,65,14, '7a7976','232123','201e21','241e1f'),
    CAT: (132,146,122,104,112,668,70,116,26, 'c9b89c','e9dfcd','b9a98f','b9736a'),
    DOG: (152,172,114,186,99,772,76,158,18, 'e3b679','f3e4c6','dcb27a','1b1817'),
}


BACK = {VULPES:.21,CAT:.21,DOG:.23,RACCOON:.10,BADGER:.07}


def rgb(code):
    return (np.array(list(bytes.fromhex(code)))/255.)**2.2


def blend(a,b,s):
    return a+(b-a)*np.clip(s,0.,1.)


def weights(joints, nodes, x):
    u = np.interp(x,nodes,np.arange(len(joints)))
    i = min(int(u),len(joints)-2)
    return {joints[i]:1-(u-i),joints[i+1]:u-i}


class Part:
    def __init__(self):
        self.seams=[]
        self.given=[]
        self.groom=[]
        self.p,self.f,self.uv,self.c,self.w = [],[],[],[],[]

    def add(self, p, col, bone, uv):
        self.p.append(np.array(p,float))
        self.c.append(np.broadcast_to(col,(3,)).copy())
        self.w.append({bone:1} if isinstance(bone,str) else bone)
        self.uv.append(uv)

    def rings(self, count, rows, point, reverse=False, cap=True):
        first=len(self.f)
        start=len(self.p)
        def face(a,b,c):
            self.f.append((a,c,b) if reverse else (a,b,c))
        for i in range(rows):
            for j in range(count):
                a = j*2*np.pi/count
                self.add(*point(i,np.cos(a),np.sin(a),j/count))
                if i:
                    l = start+(i-1)*count+j
                    r = start+(i-1)*count+(j+1)%count
                    face(l,r,l+count)
                    face(r,r+count,l+count)
        period=round((self.uv[start+count-1][1]-self.uv[start][1])*count/(count-1))
        if period:
            split=len(self.p)
            for i in range(rows):
                k=start+i*count
                u,v=self.uv[k]
                self.seams.append((k,split+i))
                self.add(self.p[k],self.c[k],self.w[k],[u,v+period])
                if i:
                    for j in (first+2*i*count-2,first+2*i*count-1):
                        self.f[j]=tuple(split+(a-start)//count if (a-start)%count==0 else a for a in self.f[j])
        if cap:
            end=start+(rows-1)*count
            for j in range(1,count-1):
                face(start,start+j+1,start+j)
                face(end,end+j,end+j+1)
        return start

    def oval(self, p, r, col, bone, sides=12, rows=7, basis=None):
        def point(i,c,s,t):
            a = (i/(rows-1)-.5)*3.04
            v = np.array([np.sin(a),np.cos(a)*c,np.cos(a)*s])*r
            if basis is not None:
                v = basis@v
            return p+v,col,bone,[.35+.05*i/rows,t*.06]
        self.rings(sides,rows,point)

    def tube(self, line, radii, col, bone, count=6):
        path=np.array(line,float)
        tangent=unit(np.gradient(path,axis=0))
        ref=np.eye(3)[np.argmin(abs(tangent[0]))]
        u=unit(np.cross(tangent,ref))
        v=np.cross(tangent,u)
        def point(i,c,s,t):
            color=col(i) if callable(col) else col
            return path[i]+radii[i]*(c*u[i]+s*v[i]),color,bone(i) if callable(bone) else bone,[i*.1,t*.1]
        self.rings(count,len(line),point)


def strand_sheet(rng,size=512):
    image=np.zeros((size,size,4))
    image[:,:,:3]=.80
    v=np.linspace(1,0,size)[:,None]
    u=np.arange(size)[None,:]
    lane=size//4
    for column in range(4):
        left=column*lane
        for k in range(17):
            home=left+lane*(.09+.82*(k+rng.uniform(.1,.9))/17)
            sway=rng.normal(0,lane*.085)
            reach=rng.uniform(.62,1.) if k%5 else 1.
            bend=home+sway*v**1.6+rng.normal(0,2.)*np.sin(v*rng.uniform(2,5))
            thick=lane*.050*np.clip(1-v/reach,0,1)**.55*rng.uniform(.7,1.2)+.15
            cover=np.clip(1.15-np.abs(u-bend)/np.maximum(thick,.2),0,1)*(v<reach)
            cover*=(u>left+2)&(u<left+lane-2)
            shade=rng.uniform(.68,1.02)
            image[:,:,:3]=np.where((cover>image[:,:,3])[:,:,None],shade,image[:,:,:3])
            image[:,:,3]=np.maximum(image[:,:,3],cover)
    return image


def feather_sheet(size=512):
    v=np.linspace(1,0,size)[:,None]*np.ones((1,size//4))
    u=np.linspace(-1,1,size//4)[None,:]*np.ones((size,1))
    lanes=[]
    for lane in range(4):
        lean=(-.09,.05,-.03,.10)[lane]
        half=.92*np.clip(v/.10,0,1)**.5*np.sqrt(np.clip(1-np.clip((v-.50)/.48,0,1)**2.3,0,1))
        edge=np.abs(u-lean*v*v)
        nick=(.035*np.sin(v*61+lane)+.025*np.sin(v*113+2*lane))*(v>.35)
        cover=np.clip((half+nick-edge)*14,0,1)
        barb=.040*np.sin((v*1.3+edge*.55)*170)
        quill=.10*np.exp(-((u-lean*v*v)/.045)**2)*(v<.93)
        rim=np.clip((edge/np.maximum(half,.05)-.70)/.30,0,1)
        shade=.84+barb+quill-.24*rim+.07*v-.16*np.clip((v-.86)/.12,0,1)
        lanes.append(np.dstack([shade,shade,shade,cover]))
    return np.concatenate(lanes,axis=1)


class Rig(PackedGlb):
    def __init__(self, kind):
        self.kind=kind
        self.rng=np.random.default_rng(723+sum(map(ord,kind)))
        self.cfg=SPECIES[kind]
        self.scale=self.cfg['length_m']*.001
        self.fur=Part()
        self.gloss=Part()
        self.leather=Part()
        self.strands=Part()
        self.parts={}
        self.buf=b''
        self.doc=dict(asset=dict(version='2.0'),scene=0,scenes=[dict(nodes=[0])],
                      nodes=[],meshes=[dict(primitives=[])],buffers=[{}],bufferViews=[],accessors=[],
                      skins=[],animations=[],materials=[],textures=[],images=[])
        self.nodes=self.doc['nodes']
        self.bind={}
        self.parents={}

    def bind_skin(self):
        self.names=list(self.bind)
        inv=np.tile(np.eye(4),(len(self.bind),1,1))
        inv[:,:3,3]=-np.array(list(self.bind.values()))*self.scale
        self.doc['skins'].append(dict(joints=list(range(len(self.bind))),skeleton=0,inverseBindMatrices=self.data(inv.transpose(0,2,1).reshape(-1,16),'MAT4')))
        self.doc['scenes'][0]['nodes'].append(len(self.nodes))
        self.nodes.append(dict(name=self.kind,mesh=0,skin=0))

    def joint(self,name,parent,p):
        self.bind[name]=np.array(p,float)
        self.parents[name]=parent
        if parent:
            self.nodes[list(self.bind).index(parent)].setdefault('children',[]).append(len(self.nodes))
        self.nodes.append(dict(name=name,translation=((self.bind[name]-self.bind.get(parent,0))*self.scale).tolist(),rotation=[0,0,0,1],scale=[1,1,1]))

    def data(self,a,kind,integer=False,bounds=False):
        a=np.ascontiguousarray(a,dtype='<u2' if integer else '<f4')
        if not np.isfinite(a).all():
            raise ValueError(kind)
        view=len(self.parts)
        self.parts[view]=a.tobytes()
        self.doc['bufferViews'].append(dict(buffer=0,byteLength=a.nbytes))
        spec=dict(bufferView=view,componentType=5123 if integer else 5126,count=len(a),type=kind)
        if bounds:
            spec.update(min=a.min(axis=0).tolist(),max=a.max(axis=0).tolist())
        self.doc['accessors'].append(spec)
        return len(self.doc['accessors'])-1

    def texture(self,name,tex):
        buf=BytesIO()
        Image.fromarray(np.uint8(np.clip(tex*255,0,255))).save(buf,format='PNG')
        view=len(self.parts)
        self.parts[view]=buf.getvalue()
        self.doc['bufferViews'].append(dict(buffer=0,byteLength=len(self.parts[view])))
        self.doc['images'].append(dict(name=self.kind+'_'+name,mimeType='image/png',bufferView=view))
        self.doc['textures'].append(dict(source=len(self.doc['images'])-1))
        return len(self.doc['textures'])-1

    def fibers(self):
        y,x=np.mgrid[:768,:768]
        def field(sigma):
            layer=gaussian_filter(self.rng.normal(size=x.shape),sigma,mode='wrap')
            return layer/layer.std()
        drift=4.4*field((21,39))+.84*field((5,13))
        strands=.075*field((.42,11))+.042*field((.34,3))+.038*field((2,23))
        return map_coordinates(strands,[y+drift,x],order=1,mode='grid-wrap')

    def finish(self,coat="fur"):
        fibers=self.fibers()
        dy,dx=[(np.roll(fibers,-1,i)-np.roll(fibers,1,i))*.5 for i in (0,1)]
        albedo=self.texture(coat+'_albedo',np.repeat((.884+fibers)[:,:,None],3,axis=2))
        bump=self.texture(coat+'_normal',unit(np.stack([-dx*1.8,-dy*2.45,np.ones_like(dx)],axis=2))*.5+.5)
        strands='card_'+coat
        sheet=self.texture('strands',feather_sheet() if coat=='plumage' else strand_sheet(self.rng)) if self.strands.p else None
        for mesh,slot in [(self.fur,coat),(self.gloss,'eye'),(self.leather,'nose'),(self.strands,strands)]:
            if not mesh.p:
                continue
            geom=trimesh.Trimesh(mesh.p,mesh.f,process=False)
            normals=geom.vertex_normals.copy()
            if mesh.seams:
                left,right=np.asarray(mesh.seams).T
                normals[left]=normals[right]=unit(normals[left]+normals[right])
            for start,first,n in mesh.groom:
                normals[start:start+len(n)]=n
                faces=geom.faces[first:first+len(n)//5*3]
                a,b,c=geom.vertices[faces].transpose(1,0,2)
                if np.any((np.cross(b-a,c-a)*normals[faces[:,0]]).sum(axis=1)<=0):
                    raise ValueError((self.kind,'inverted coat'))
            for start,n in mesh.given:
                normals[start:start+len(n)]=n
            weights=np.zeros((len(mesh.p),4))
            joints=np.zeros_like(weights)
            for i,w in enumerate(mesh.w):
                for j,(bone,v) in enumerate(w.items()):
                    joints[i,j]=self.names.index(bone)
                    weights[i,j]=v
            if not np.allclose(weights.sum(1),1) or len(geom.vertices)>65535:
                raise ValueError(self.kind)
            attrs={key:self.data(value,typ,key=='JOINTS_0',key=='POSITION') for key,value,typ in [
                ('POSITION',geom.vertices*self.scale,'VEC3'),('NORMAL',normals,'VEC3'),
                ('TEXCOORD_0',mesh.uv,'VEC2'),('COLOR_0',np.clip(mesh.c,0,1),'VEC3'),
                ('JOINTS_0',joints,'VEC4'),('WEIGHTS_0',weights,'VEC4')]}
            pbr=dict(metallicFactor=0,roughnessFactor=.86 if slot==coat else .38 if slot=='nose' else .18)
            material=dict(name=self.kind+'_'+slot,pbrMetallicRoughness=pbr)
            if slot==coat:
                pbr['baseColorTexture']=dict(index=albedo)
                material['normalTexture']=dict(index=bump,scale=.72)
            if slot==strands:
                pbr['roughnessFactor']=.86
                pbr['baseColorTexture']=dict(index=sheet)
                material.update(alphaMode='MASK',alphaCutoff=.42,doubleSided=True)
            self.doc['materials'].append(material)
            self.doc['meshes'][0]['primitives'].append(dict(attributes=attrs,indices=self.data(geom.faces.reshape(-1,1),'SCALAR',True),material=len(self.doc['materials'])-1))


class Mammal(Rig):
    def anatomy(self,s):
        self.spec=s
        self.hip=s['hip']
        self.hx,self.hy=s['head_at']
        self.brow,self.skull=s['brow'],s['skull']
        self.eye=s['eye']['r']
        rows=np.array(s['torso'],float)
        self.depth=float((rows[:,1]-rows[:,2]).max()*.5)+s.get('loft',14)
        self.width=float(rows[:,3].max())+s.get('loft',14)
        knots=s['spine_knots']
        self.joint('root',None,[-270,self.hip,0])
        self.joint('spine','root',[-56,self.hip*.98,0])
        self.joint('chest','spine',[knots[2]+20,self.hip*.94,0])
        neck=s.get('neck_at') or [s['neck'][0][0]-10,s['neck'][0][1]-6]
        self.joint('neck','chest',[*neck,0])
        self.joint('head','neck',[self.hx-62*s.get('head_scale',1.),self.hy-6,0])
        mx,my=min(s['mouth']['line'])
        self.joint('mouth','head',[mx-8,my+4,0])
        for sign,side in [(-1,'_l'),(1,'_r')]:
            x,y,z=s['ear']['at']
            self.joint('ear'+side,'head',[x,y,sign*z])
            for fore in [False,True]:
                part=s['fore' if fore else 'hind']
                joints=limb(fore,side)
                points=[part[k] for k in (('shoulder','elbow','foot') if fore else ('hip','knee','foot'))]
                parent='chest' if fore else 'root'
                for name,(x,y,z) in zip(joints,points):
                    self.joint(name,parent,[x,y,sign*z])
                    parent=name
        path=np.array(s['tail'],float)
        stations=np.concatenate([[0],np.cumsum(np.linalg.norm(np.diff(path[:,:3],axis=0),axis=1))])
        self.tail_bones=s['tail_bones']
        self.tail_step=7
        count=len(self.tail_bones)*7+2
        u=np.linspace(0,stations[-1],count)
        self.tail_path=np.column_stack([np.interp(u,stations,path[:,i]) for i in range(4)])
        for i,name in enumerate(self.tail_bones):
            self.joint(name,self.tail_bones[i-1] if i else 'root',self.tail_path[i*7,:3])
        self.joint('nose','head',[s['nose'][0]-4,s['nose'][1],0])
        for sign,side in [(-1,'_l'),(1,'_r')]:
            self.joint('whiskers'+side,'head',[self.hx+s['muzzle']*.7,s['nose'][1]-16,sign*self.skull*.3])
        self.lids={}

    def __init__(self, kind):
        super().__init__(kind)
        self.hip=self.cfg['hip_m']/self.scale*({SKUNK:.68,RAT:.81,OPOSSUM:.76,VULPES:.83,RACCOON:.69,BADGER:.79}.get(kind,.84 if kind in SQUIRRELS else 1))
        self.width,self.depth,self.skull,self.snout,self.brow,self.hy,self.ears,self.ear_h,self.eye,*col=PROFILES[kind]
        self.coat,self.belly,self.feet,self.nose=map(rgb,col)
        self.hx=500-self.snout
        if kind in WOODLAND and kind not in PETS:
            self.pelt=(np.array(Image.open(ROOT/'tools/assets/coats'/(kind+'.png')),float)/255.)**2.2
        if kind in SPECS:
            self.anatomy(SPECS[kind]())
            return
        self.joint('root',None,[-270,self.hip,0])
        self.joint('spine','root',[-56,self.hip*.98,0])
        self.joint('chest','spine',[153,self.hip*.94,0])
        neck={VULPES:[119,438,0],CAT:[128,505,0],DOG:[122,575,0]}[kind] if kind in (VULPES,CAT,DOG) else [171 if kind in WOODLAND else 205,(self.hip+self.hy)*.48,0]
        self.joint('neck','chest',neck)
        self.joint('head','neck',[self.hx-62,self.hy,0])
        self.joint('mouth','head',[self.hx+18 if kind in WOODLAND else 472,self.hy-self.brow*.56,0])
        for sign,side in [(-1,'_l'),(1,'_r')]:
            self.joint('ear'+side,'head',[self.hx-52,self.hy+self.brow*.60,sign*self.ears])
            for fore in [False,True]:
                x=155 if fore else -273
                if kind in WOODLAND:
                    x=104 if fore else -302
                y=self.hip*(.87 if fore else .91)
                z=self.width*sign*(.56 if fore else .62)
                step = .038*self.hip
                joints = limb(fore,side)
                self.joint(joints[0],'chest' if fore else 'root',[x,y,z])
                bend=(-.27 if fore else .34)
                if kind in WOODLAND:
                    bend=(-.085 if kind in (VULPES,CAT,DOG) else -.19) if fore else {CAT:.235,DOG:.205}.get(kind,.286)
                self.joint(joints[1],joints[0],[x+bend*y,y*.54,z+sign*step])
                heel=y*(.094 if kind in WOODLAND else .135)
                self.joint(joints[2],joints[1],[x-(6 if fore else 22+self.hip*BACK.get(kind,0)),heel,z+sign*step])
        self.tail_path=tail_path(self)
        self.tail_bones=['tail_'+c for c in ('abcdefgh' if kind in BARE_TAIL else 'abcdefg' if kind in SQUIRRELS else 'abc')]
        for i,name in enumerate(self.tail_bones):
            self.joint(name,self.tail_bones[i-1] if i else 'root',self.tail_path[i*(4 if kind in SQUIRRELS else 7),:3])
        self.joint('nose','head',[488,self.hy-self.brow*.35,0])
        for sign,side in [(-1,'_l'),(1,'_r')]:
            self.joint('whiskers'+side,'head',[self.hx+self.snout*.66,self.hy-self.brow*.41,sign*self.skull*.4])
        self.lids={}

def install(m,mesh,data,tag):
    start=len(mesh.p)
    p,f,n,c,uv,j,w=[data[tag+k] for k in 'pfnc']+[data[tag+k] for k in ('uv','j','w')]
    mesh.given.append((start,n))
    mesh.p.extend(p)
    mesh.c.extend(c)
    mesh.uv.extend(uv)
    mesh.f.extend(map(tuple,f+start))
    names=list(m.bind)
    for ids,share in zip(j,w):
        tie={}
        for i,v in zip(ids,share):
            if v>0:
                tie[names[i]]=tie.get(names[i],0)+v
        mesh.w.append(tie)


def blender():
    return os.environ.get('BLENDER','C:/Program Files/Blender Foundation/Blender 5.3/blender.exe')


def carve(m):
    with tempfile.TemporaryDirectory() as work:
        job,out=Path(work)/'job.json',Path(work)/'mesh.npz'
        job.write_text(json.dumps(dict(spec=m.spec,names=list(m.bind))))
        done=subprocess.run([blender(),'-b','--python-exit-code','3','--python',str(ROOT/'tools/blender/sculpt.py'),'--',str(job),str(out)],capture_output=True,text=True,errors='replace')
        if done.returncode or not out.exists():
            raise RuntimeError(done.stdout[-3000:]+done.stderr[-3000:])
        print(*[line for line in done.stdout.splitlines() if line.startswith(m.kind)],sep='\n')
        return dict(np.load(out))


def pet_skin(m):
    if m.kind==CAT:
        for side,sign in [('_l',-1),('_r',1)]:
            x,y,z=m.spec['hind']['hock']
            m.joint('hock'+side,'hind_shin'+side,[x,y,sign*z])
    bends=[-m.bind[k][0] for k in m.tail_bones]+[-m.tail_path[-1,0]]
    centres=(np.array(bends[1:])+bends[:-1])*.5
    for mesh in (m.fur,m.strands):
        for (x,y,z),tie in zip(mesh.p,mesh.w):
            side='_l' if z<0 else '_r'
            shin='hind_shin'+side
            if m.kind==CAT and shin in tie and y<196:
                amount=np.clip((196-y)/61,0,1)
                if amount>0 and (amount==1 or len(tie)<4):
                    value=tie.pop(shin)
                    tie['hock'+side]=value*amount
                    if amount<1:
                        tie[shin]=value*(1-amount)
            if x<-493 and any(bone in tie for bone in m.tail_bones):
                share=np.clip((-x-493)/67,0,1)
                for bone in list(tie):
                    tie[bone]*=1-share
                for bone,v in weights(m.tail_bones,centres,-x).items():
                    tie[bone]=tie.get(bone,0)+v*share
                for bone in list(tie):
                    if tie[bone]==0:
                        del tie[bone]


def sculpted(m):
    data=carve(m)
    install(m,m.fur,data,'skin_')
    install(m,m.strands,data,'card_')
    if m.kind in PETS:
        pet_skin(m)
    s=m.spec
    e=s['eye']
    for sign,side in [(-1,'_l'),(1,'_r')]:
        x,y,z=e['at']
        fx,fy,fz=e['axis']
        eye_socket(m,np.array([x,y,sign*z]),unit(np.array([fx,fy,sign*fz])),side,sign,np.array(e.get('lid',rgb(e['rim'])*1.4)))
        pinna_shell(m,s['ear'],side,sign)
        near,far=s['whiskers']
        for j in range(10):
            fraction=j/9
            u=near+(far-near)*((j*3)%10)/9
            at=np.array([s['head_at'][0]+s['muzzle']*u,s['nose'][1]-12-13*fraction,sign*s['skull']*.25])
            tip=at+[66-166*fraction,79*fraction-49,sign*(105+37*np.sin(3*fraction))]
            vibrissa(m,side,at,tip,rgb('d8d0c2') if j%3 else rgb('2a2320'),j)
    x,y,_,_=s['nose']
    rhinarium(m,x,y,*s['nose_size'])
    claws(m,s)


def pinna_shell(m,ear,side,sign):
    base=np.array([ear['at'][0],ear['at'][1],sign*ear['at'][2]],float)
    back,inner,edge=[np.array(rgb(c)) for c in ear.get('colours',('1c1716','a08468','d9c6ad'))]
    pointed=ear['shape']=='point'
    rows=15
    def outline(a):
        if pointed:
            return (1-a**1.55)**.92*(.80+.52*np.sin(min(a*3.0,np.pi)*1.))
        return np.sqrt(max(0,1-a**2.6))*(.72+.40*np.sin(a*2.9))
    turn=ear.get('turn',.42)
    def shell(i,c,s,t):
        a=i/(rows-1)
        half=ear['w']*.5*max(.02,outline(a))
        cup=ear.get('cup',.62)*half*(1-s*s)*np.sin(min(1,a*1.25+.10)*np.pi*.62)
        thick=ear.get('thick',3.4)*(1-.55*a)
        facing=c>0
        depth=-cup+(thick if facing else -thick)*(1-abs(s)**3)
        across=s*half
        fx,fz=np.cos(turn),np.sin(turn)
        out=np.array([depth*fx-across*fz*1.,0.,sign*(depth*fz+across*fx)])
        p=base+out+np.array([-ear['back']*a**1.4,ear['h']*(a-.10),sign*ear['out']*a])
        fold=max(0,a-ear.get('fold',2.))*ear['h']
        p=p+[fold*1.15,-fold*1.6,sign*fold*.35]
        rim=np.clip((abs(s)-.72)*4,0,1)
        col=blend(back,edge,rim*.35)
        if facing:
            col=blend(blend(inner,edge,rim),inner*.45,(1-rim)*np.sin(a*np.pi)**.7*.8)
        return p,col,weights(['head','ear'+side],[0,.42],a),[a*.045,t*.05]
    m.fur.rings(26,rows,shell,reverse=sign>0)


def claws(m,s):
    tint=np.array(rgb(s.get('claw','3a3029')))
    for fore,key in ((True,'fore'),(False,'hind')):
        x,y,z=s[key]['foot']
        w,l,h=s['paw']
        toes=s['toes_'+key]
        size=s.get('claw_'+key,9.)
        for side,sign in (('_l',-1),('_r',1)):
            bone=('fore_paw' if fore else 'hind_foot')+side
            for i in range(toes):
                u=i-(toes-1)/2
                reach=l*(s.get('toe_reach',1.)-.055*u*u)
                a=np.array([x+reach*1.08,h*.62,sign*(z+u*w*(1.62/toes))])
                m.fur.tube([a,a+[size*.6,1.,0],a+[size,-h*.42,0]],[size*.24+.8,size*.17+.5,.3],tint,bone,6)


def limb(fore,side):
    return [n+side for n in (('fore_upper','fore_lower','fore_paw') if fore else ('hind_thigh','hind_shin','hind_foot'))]


def tail_path(m):
    if m.kind in BARE_TAIL:
        t=np.linspace(0,1,57)
        rat=m.kind==RAT
        r=np.interp(t,[0,.08,.19,.8,.98,1],[37,23,18,10,6,2] if rat else [55,42,27,14,9,3])
        return np.column_stack([-417-(952 if rat else 880)*t,np.full_like(t,m.hip-18),t*0,r])
    if m.kind in SQUIRRELS:
        angles=np.deg2rad([160,131,101,73,43,14,-10])
        length={GREY:137,FOX:143,RED:149}[m.kind]
        offsets=length*np.column_stack([np.cos(angles),np.sin(angles),np.zeros(7)])
        stations=np.vstack([[-387,m.hip+58,0],offsets]).cumsum(axis=0)
        t=np.linspace(0,7,29)
        width=PchipInterpolator(np.arange(8),[43,62,96,123,138,130,95,13])(t)
        path=np.column_stack([CubicSpline(np.arange(8),stations)(t),width])
        path[:,3]*={GREY:1.,FOX:1.08,RED:.91}[m.kind]
        return path
    rows={
        VULPES:[(-412,10,0,52),(-550,-69,7,79),(-703,-194,21,96),(-882,-306,64,89),(-1069,-338,107,66),(-1164,-337,152,9)],
        RACCOON:[(-409,7,0,56),(-515,-39,4,78),(-624,-146,22,94),(-750,-229,62,86),(-903,-249,117,67),(-977,-242,158,14)],
        BADGER:[(-428,8,0,53),(-505,-23,0,62),(-565,-76,8,56),(-604,-117,12,38),(-634,-130,15,9)],
        CAT:[(-404,14,0,37),(-540,-18,4,39),(-690,-104,18,38),(-850,-196,44,36),(-1005,-216,84,32),(-1110,-184,118,11)],
        DOG:[(-406,20,0,44),(-505,52,0,52),(-606,118,0,60),(-676,212,0,58),(-694,316,0,44),(-662,392,0,9)],
        BRUSH:[(-399,12,3,43),(-530,-28,6,70),(-720,-118,-20,83),(-916,-164,-86,78),(-1113,-159,-124,65),(-1215,-135,-145,7)],
        RING:[(-408,12,0,38),(-639,-102,2,39),(-927,-208,-26,28),(-1166,-140,-52,24),(-1177,37,-64,20),(-1035,62,-60,16),(-1020,-26,-52,5)],
        MARTEN:[(-400,12,0,41),(-560,-25,13,65),(-751,-132,44,64),(-934,-174,92,50),(-1040,-161,135,7)],
        SKUNK:[(-417,4,0,43),(-560,136,8,83),(-594,351,17,118),(-532,490,38,132),(-415,546,52,108),(-304,498,73,12)],
        HEDGE:[(-413,0,0,23),(-493,-36,0,12),(-516,-64,0,2)],
    }[m.kind]
    path=CubicSpline(np.linspace(0,1,len(rows)),rows)(np.linspace(0,1,23))
    path[:,1]+=m.hip
    return path


def flank_colour(m,x,c):
    if m.kind in PETS:
        return pet_colour(m,x,c,.5)
    u=np.clip((x+407)/610,.058,.93)
    v=np.clip(.51-.415*c,.115,.84)
    return m.pelt[round(v*71),round(u*143)]


def pet_colour(m,x,c,s):
    if m.kind==CAT:
        warp=x+34*np.sin(2.1*c+.004*x)+9*np.sin(.061*x)
        bars=np.clip((np.sin(warp*.068)-.05)*2.4,0,1)*np.clip((c+.62)*2.6,0,1)
        col=blend(m.coat,rgb('a08c72'),.55*max(c,0))
        col=blend(col,rgb('54463a'),.80*bars)
        col=blend(col,rgb('4a3d33'),np.exp(-(s/.20)**2)*max(c,0))
        return blend(col,m.belly,np.clip((-c-.52)*2.7,0,1))
    saddle=np.clip((c-.04+.13*np.sin(.021*x))*2.7,0,1)*np.clip((x+470)/90,0,1)*np.clip((205-x)/110,0,1)
    col=blend(m.coat,rgb('3d2d24'),.88*saddle)
    col=blend(col,rgb('d8b483'),np.clip((x-120)/130,0,.6)*np.clip(.35-c,0,1))
    return blend(col,m.belly,np.clip((-c-.45)*2.2,0,1))


def body_colour(m,x,c,s):
    if m.kind in PETS:
        return pet_colour(m,x,c,s)
    if m.kind==VULPES:
        col=blend(m.coat,rgb('d9823d'),.5-.35*c)
        saddle=np.exp(-((x+166)/213)**2)*max(c,0)**2
        col=blend(col,rgb('583f2f'),.75*saddle)
        bib=np.clip((x-53)/117,0,1)*np.clip((.13-c)*2.9,0,1)
        return blend(col,m.belly,max(bib,np.clip((-c-.67)*2.8,0,1)))
    if m.kind==BADGER:
        col=blend(rgb('69676a'),rgb('aca8a0'),max(c,0)**.82)
        col=blend(col,m.feet,np.clip((.02-c)*2.36,0,1))
        return blend(col,rgb('dad2bf'),np.clip((x-124)/127,0,1)*np.clip(c+.52,0,1))
    col=blend(rgb('847969'),rgb('4b4138'),max(c,0)**1.65)
    col=blend(col,rgb('5d5044'),.62*np.exp(-((x-94)/85)**2))
    col=blend(col,m.belly,np.clip((-c-.48)*2.5,0,1))
    return blend(col,rgb('c8bcab'),np.clip((x-135)/114,0,.76)*np.clip(.57-c,0,1))


def pelage(m,samples,count,length):
    rng=m.rng
    mesh=m.fur
    chosen=rng.integers(0,len(samples),count)
    p,n,along=[np.array([samples[i][j] for i in chosen]) for j in (0,1,4)]
    side=unit(np.cross(along,n))
    sweep=unit(np.cross(n,side)+side*rng.normal(0,.14,(count,1)))
    side=unit(np.cross(sweep,n))
    root=p+side*rng.uniform(-8,8,(count,1))+sweep*rng.uniform(-7,7,(count,1))-n*2.2
    reach=length*rng.uniform(.53,1.18,(count,1))
    rise=reach*rng.uniform(.14,.35,(count,1))
    mid=root+sweep*reach*.48+n*rise*.78
    tip=root+sweep*reach+n*rise+side*rng.normal(0,1.3,(count,1))
    width=side*rng.uniform(.56,1.96,(count,1))
    points=np.stack((root-width,root+width,mid-width*.64,mid+width*.64,tip),axis=1)
    mesh.groom.append((len(mesh.p),len(mesh.f),unit(n-.13*sweep).repeat(5,axis=0)))
    for i,idx in enumerate(chosen):
        col,wt=samples[idx][2:4]
        hue=col*rng.uniform(.56,1.32)
        if m.kind in SQUIRRELS:
            fringe=rgb({GREY:'d6c7b0',FOX:'dcac66',RED:'d88847'}[m.kind])
            hue=blend(hue,fringe,rng.uniform(.16,.50)) if rng.random()<.33 else hue*rng.uniform(.35,1.04)
        elif m.kind!=VULPES and rng.random()<.24:
            hue=blend(hue,rgb('d3cdc0'),rng.uniform(.04,.22))
        a=len(mesh.p)
        u,v=rng.random(2)
        for q,shade,du,dv in zip(points[i],(.72,.76,.97,1.,1.16),(0,0,.11,.11,.23),(0,.012,.002,.01,.006)):
            mesh.add(q,hue*shade,wt,[u+du,v+dv])
        mesh.f.extend([(a,a+1,a+2),(a+1,a+3,a+2),(a+2,a+3,a+4)])


def squirrel_body(m):
    from skimage.measure import marching_cubes
    h=m.hip
    width=m.width
    depth=m.depth
    step=11
    origin=np.array([-550,-40,-256])
    grid=np.mgrid[-550:410:step,-40:660:step,-256:257:step].astype(float)
    parts=[]
    def mass(center,radii,bone):
        parts.append((np.asarray(center),np.asarray(center),np.asarray(radii),1.,bone))
    def tendon(a,b,radius,ratio,bone):
        parts.append((a,b,np.array([radius]*3),ratio,bone))
    mass([-283,h*1.068,0],[192,depth*1.02,width*.75],'root')
    mass([-94,h*1.018,0],[239,depth*.86,width*.76],'spine')
    mass([107,h*.957,0],[157,depth*.77,width*.69],'chest')
    mass([225,h*1.012,0],[130,depth*.60,width*.58],'neck')
    for sign,side in [(-1,'_l'),(1,'_r')]:
        for fore in (False,True):
            upper,lower,foot=limb(fore,side)
            hip,knee,paw=[m.bind[k] for k in (upper,lower,foot)]
            if fore:
                mass(hip+[-6,16,sign*5],[69,111,53],upper)
                tendon(hip,knee,51,.70,upper)
                tendon(knee,paw,35,.59,lower)
            else:
                mass(hip+[-9,27,sign*4],[142,170,79],upper)
                tendon(hip,knee,89,.69,upper)
                hock=blend(knee,paw,.65)-[37,0,0]
                tendon(knee,hock,54,.60,lower)
                tendon(hock,paw,36,.70,lower)
            mass(paw+[1,5,0],[26,22,21],foot)
    def fields(coords):
        x,y,z=coords
        for a,b,r,taper,bone in parts:
            dx,dy,dz=x-a[0],y-a[1],z-a[2]
            vec=b-a
            if np.any(vec):
                f=np.clip((vec[0]*dx+vec[1]*dy+vec[2]*dz)/np.dot(vec,vec),0,1)
                dx,dy,dz=dx-f*vec[0],dy-f*vec[1],dz-f*vec[2]
                scale=1-f*(1-taper)
            else:
                scale=1
            sdf=(np.sqrt((dx/r[0])**2+(dy/r[1])**2+(dz/r[2])**2)-scale)*min(r)
            yield bone,sdf
    volume=np.zeros(grid.shape[1:])
    for _,dist in fields(grid):
        volume+=np.exp(-dist/12)
    vertices,faces,normals,_=marching_cubes(volume,1.,spacing=(step,)*3,allow_degenerate=False)
    vertices=vertices.astype(float)+origin
    a,b,c=vertices[faces].transpose(1,0,2)
    normals=unit(normals)
    cross=np.cross(b-a,c-a)
    if np.sum(cross*normals[faces[:,0]])<0:
        faces=faces[:,::-1]
    mesh=m.fur
    start=len(mesh.p)
    names=list(m.bind)
    influence=np.zeros((len(vertices),len(names)))
    for name,dist in fields(vertices.T):
        influence[:,names.index(name)]+=np.exp(-dist/24)
    indices=np.argsort(-influence,axis=1)[:,:4]
    values=np.take_along_axis(influence,indices,axis=1)
    values/=values.sum(axis=1,keepdims=True)
    samples=[]
    for pos,n,ids,vals in zip(vertices,normals,indices,values):
        x,y,z=pos
        wt={names[i]:v for i,v in zip(ids,vals)}
        upper=sum(v for k,v in wt.items() if k.startswith(('fore_', 'hind_')))
        flank=np.exp(-((y-.93*h)/114)**2)
        coat=blend(m.coat,m.feet,flank*(.34+.26*upper))
        mantle=np.exp(-((x+170)/321)**2)*max(0,n[1])
        coat=blend(coat,rgb('352d29'),mantle*(.62 if m.kind==FOX else .39))
        coat=blend(coat,m.feet,(.79*h-y)/153)
        curve=.959*h+.10*x+12*np.sin(.009*x)+13*np.sin(.034*abs(z))
        belly=np.clip((curve-y)/57,0,1)*np.clip(1.35-2.1*upper,0,1)
        belly*=np.clip((x+382)/136,0,1)*np.clip((y-106)/45,0,1)
        col=blend(coat,m.belly,belly)
        col*=.79+.21*np.clip(y/235,0,1)
        mesh.add(pos,col*m.rng.uniform(.81,1.18),wt,[x/212,(y+.45*abs(z))/219])
        if y>h*.54 and abs(n[0])<.92:
            direction=unit(np.array([-1.,-.18-1.75*max(0,1.1-y/h),0.]))
            samples.append((pos,n,col,wt,direction))
    mesh.f.extend(tuple(int(i) for i in tri) for tri in faces+start)
    pelage(m,samples,4120,40)


def torso(m):
    w,d,h=m.width,m.depth,m.hip
    spine=['root','spine','chest','neck','head']
    profile=[
        [-493,h*.96,.13,.15],[-468,h,.62,.61],[-405,h*1.02,.92,.90],
        [-310,h*1.065,1.07,1.07],[-210,h*1.035,1.,1.06],[-82,h*.98,.91,.93],
        [40,h*.94,.87,.94],[135,h*.92,.85,.95],[196,h*.93,.68,.77],
        [235,(h*.92+m.hy)*.50,.55,.65],[m.hx-46,m.hy-13,.44,.45],[m.hx,m.hy,.18,.21]]
    if m.kind==VULPES:
        profile=[[-484,477,.15,.18],[-452,476,.60,.63],[-372,471,.94,.89],
                 [-300,465,1.,.98],[-205,479,.85,.89],[-113,475,.79,.90],
                 [-7,452,.94,1.1],[83,448,1.,1.19],[153,459,.94,1.15],
                 [208,489,.81,.93],[260,526,.71,.74],[310,552,.5,.49],[344,552,.17,.18]]
    if m.kind==RACCOON:
        profile=[[-495,356,.13,.15],[-461,376,.65,.72],[-399,402,.96,1.04],
                 [-305,417,1.03,1.15],[-201,410,1.01,1.18],[-96,388,1.,1.10],
                 [13,349,.91,1.02],[116,338,.84,.97],[185,344,.74,.89],
                 [241,371,.69,.77],[302,393,.56,.57],[358,394,.18,.21]]
    if m.kind==CAT:
        profile=[[-492,522,.15,.18],[-458,530,.62,.66],[-388,531,.93,.92],
                 [-300,524,1.02,.99],[-205,519,.91,.93],[-98,508,.87,.98],
                 [0,503,.91,1.05],[88,510,.93,1.04],[152,531,.84,.94],
                 [208,569,.71,.76],[262,610,.60,.61],[316,644,.50,.50],[368,658,.17,.18]]
    if m.kind==DOG:
        profile=[[-490,584,.15,.18],[-455,590,.58,.60],[-382,586,.88,.85],
                 [-296,577,.96,.92],[-200,578,.80,.79],[-100,565,.82,.94],
                 [8,548,.94,1.13],[98,550,.98,1.16],[160,586,.87,1.00],
                 [208,640,.70,.80],[250,693,.58,.65],[288,733,.49,.52],[322,752,.17,.18]]
    if m.kind==BADGER:
        profile=[[-495,301,.22,.28],[-462,319,.67,.70],[-389,337,.99,1.02],
                 [-305,342,1.06,1.11],[-191,346,1.02,1.10],[-72,337,1.,1.07],
                 [42,322,.97,1.05],[132,312,.92,1.02],[187,317,.76,.85],
                 [235,322,.63,.71],[275,330,.53,.55],[319,335,.18,.21]]
    if m.kind in BARE_TAIL:
        profile[1:9]=[[-467,h,.60,.64],[-403,h*1.04,.93,.96],[-308,h*1.05,1.04,1.10],
                      [-204,h*1.04,1.06,1.12],[-80,h*1.005,.97,1.06],[46,h*.964,.93,.96],
                      [136,h*.934,.83,.92],[191,h*.93,.73,.84]]
        if m.kind==OPOSSUM:
            profile[9]=[211,h*.95,.63,.68]
            profile[6]=[46,h*1.01,.99,1.05]
            profile[7]=[136,h*.99,.89,.99]
        else:
            profile[4]=[-204,h*1.102,1.06,1.19]
            profile[5]=[-80,h*1.062,.95,1.11]
            profile[6]=[46,h*.955,.88,.91]
    if m.kind==HEDGE:
        profile[8][2:]=[.71,.86]
        profile[9][2:]=[.61,.75]
    if m.kind==MARTEN:
        profile[5][2:]=[.83,.79]
        profile[8][2:]=[.71,.84]
    interp=PchipInterpolator(np.arange(len(profile)),profile)
    rows=interp(np.linspace(0,len(profile)-1,63 if m.kind in WOODLAND else 31))
    samples=[]
    def point(i,c,s,t):
        x,y,r,q=rows[i]
        y+=d*q*c
        z=w*r*s
        if m.kind==HEDGE:
            y+=34*max(c,0)
        tint=m.coat*(.91+.14*c+.084*np.cos(x*.012))
        underside=np.clip((-c-.41)*3,0,1)
        if m.kind in WOODLAND:
            tint=body_colour(m,x,c,s)
            weight=np.clip((x+475)/74,0,1)*np.clip((204-x)/114,0,1)*np.clip((c+.74)*4,0,1)
            tint=blend(tint,flank_colour(m,x,c),weight*(.74 if m.kind==BADGER else .53))
        elif m.kind in BARE_TAIL:
            tint=blend(tint,rgb('43392f') if m.kind==RAT else rgb('383437'),.56*max(c,0)**2)
            tint=blend(tint,m.belly,np.clip((-.24-c)*1.86,0,1))
            if m.kind==OPOSSUM:
                tint=blend(tint,rgb('c8bfb2'),np.clip((x-108)/125,0,.92))
        elif m.kind==SKUNK:
            stripe=np.exp(-((abs(s)-np.clip(.51-.0023*(x-100),0,.57))/.31)**4)
            tint=blend(tint,rgb('ede9d6'),stripe*np.clip(4*c,0,1))
        elif m.kind==MARTEN:
            bib=np.clip((x-45-34*np.sin(s*13))/66,0,1)*np.clip((-c+.17)*3,0,1)
            tint=blend(tint,rgb('efe9d5'),bib)
        elif m.kind==RING:
            tint=blend(tint,rgb('b06739'),.7*np.clip(1-abs(c)*1.5,0,1))
            tint=blend(tint,m.belly,underside)
            tint*=1-.29*np.exp(-(s/.135)**2)*max(c,0)
        else:
            tint=blend(tint,m.belly,underside)
        knots=[-302,-56,105,200,m.hx-31] if m.kind in WOODLAND else [-275,-56,144,240,m.hx]
        bone=weights(spine,knots,x)
        p=np.array([x,y,z])
        if -446<x<235:
            samples.append((p,np.array([0,c,s]),tint,bone,[-1.,-.29,0.]))
        return p,tint*m.rng.uniform(.87,1.16),bone,[x/226,t*3]
    m.fur.rings(52 if m.kind in WOODLAND else 36,len(rows),point)
    if m.kind==HEDGE:
        quills(m,interp)
    elif m.kind in WOODLAND:
        pelage(m,samples,*{VULPES:(5200,52),RACCOON:(5600,64),BADGER:(6200,78),CAT:(4600,25),DOG:(5200,40)}[m.kind])
    elif m.kind in BARE_TAIL:
        tufts(m,samples,5650 if m.kind==OPOSSUM else 2300,54 if m.kind==OPOSSUM else 27)
    else:
        tufts(m,samples,860,26 if m.kind!=SKUNK else 41)


def tufts(m,samples,count,length):
    rng=m.rng
    for i in rng.choice(len(samples),count):
        p,normal,col,bone,_=samples[i]
        sweep=np.array([-1.,-.20,0.])
        side=unit(np.cross(sweep,normal))
        base=p-normal*3+side*rng.uniform(-9,9)
        tip=base+(sweep+normal*rng.uniform(.22,.57))*rng.uniform(.48,1.45)*length
        if m.kind in BARE_TAIL:
            side*=.42
            tip+=side*rng.uniform(-13,13)
            tip[1]-=rng.uniform(0,13)
            col=blend(col,rgb('c7bfb3'),rng.uniform(.08,.52)) if rng.random()<(.52 if m.kind==OPOSSUM else .12) else col*.61
        a=len(m.fur.p)
        for q,uv in [(base-side*4,[0,0]),(base+side*4,[0,.05]),(tip,[.17,.025])]:
            m.fur.add(q,col*rng.uniform(.72,1.32),bone,uv)
        m.fur.f.append((a,a+1,a+2))


def quills(m,interp):
    for i in range(880):
        u=m.rng.uniform(.62,9.45)
        a=m.rng.uniform(-1.90,1.90)*min(1,(10.3-u)*.73)
        x,y,r,q=interp(u)
        c,s=np.cos(a),np.sin(a)
        p=np.array([x,y+(m.depth*q+34)*c,m.width*r*s])
        tilt=(u-4.8)*.145
        n=unit(np.array([tilt,c,s]))
        axis=unit(n+[-.48,0,m.rng.uniform(-.22,.22)])
        p-=n*7
        v=axis*m.rng.uniform(60,99)
        shade=m.rng.uniform(.55,1.15)
        cols=[rgb('635041'),rgb('ddbe8c'),rgb('493a2f'),rgb('e7d6b4')]
        wt=weights(['root','spine','chest','neck'],[-275,-56,144,240],x)
        m.fur.tube([p,p+.39*v,p+.78*v,p+v],[6.4,5.3,4.5,.35],lambda k:cols[k]*shade,wt,3)


def tail(m):
    path=m.tail_path
    if m.kind in BARE_TAIL:
        rat=m.kind==RAT
        def ring(i,c,s,t):
            d=i/3
            x,y,z,r=blend(path[int(d)],path[min(56,int(d)+1)],d%1)
            bare=rgb('aa7569') if rat else rgb('d8a69d')
            col=blend(m.coat if rat else m.feet,bare,np.clip((d-(2 if rat else 9))/4,0,1))
            col=blend(col,rgb('edb7ac'),.28*(1-c))
            if i%3==0:
                r*=.955
                col*=.72
            wt=weights(m.tail_bones,np.arange(8)*7,d)
            return [x,y+c*r,z-s*r],col*m.rng.uniform(.82,1.16),wt,[d/8,t]
        m.fur.rings(12,169,ring)
        return
    tangent=unit(np.gradient(path[:,:3],axis=0))
    u=unit(np.cross(tangent,[0,0,1]))
    v=np.cross(tangent,u)
    slope=np.gradient(path[:,3])/np.maximum(np.linalg.norm(np.gradient(path[:,:3],axis=0),axis=1),1.)
    brush=[]
    def point(i,c,s,t):
        axis=c*u[i]+s*v[i]
        p=path[i,:3]+axis*path[i,3]*(1+.042*np.cos(t*50+i*.5))
        wt=weights(['root','tail_a','tail_b','tail_c'],[-2,2,9,18],i)
        col=m.coat
        if m.kind in SQUIRRELS:
            wt=brush_weights(m,i)
            p-=s*v[i]*path[i,3]*.26
            col=blend(m.coat,rgb('382a24'),.42+.22*np.cos(t*12.56))
            col=blend(col,m.feet,.57*max(c,0))
        if m.kind==VULPES:
            col=blend(rgb('aa542b'),rgb('473123'),.24+.47*max(c,0))
            col=blend(col,rgb('f3e8d6'),(i-16.3)/2.5)
        if m.kind==RACCOON:
            band=np.cos(2*np.pi*(i/3.85+.054*s+.04*c))
            col=blend(rgb('262121'),rgb('b5a58d'),.46+.87*band)
            col=blend(col,rgb('241e1b'),(i-19)/1.4)
        if m.kind==CAT:
            col=blend(rgb('9c8b74'),rgb('362c26'),np.clip(np.cos(2*np.pi*i/3.3)*2.2,0,1)*(.45+.55*max(c+.4,0)))
            col=blend(col,rgb('2b2420'),(i-18.5)/1.8)
        if m.kind==DOG:
            col=blend(m.coat,rgb('3d2d24'),.72*np.clip(.25-c,0,1))
            col=blend(col,rgb('2e241e'),(i-17)/3)
        if m.kind==BADGER:
            col=blend(rgb('666461'),rgb('e2daca'),(i-9)/12)
        if m.kind in WOODLAND and i>1:
            brush.append((p,unit(axis-tangent[i]*slope[i]),col,wt,tangent[i]))
        if m.kind==BRUSH:
            col=blend(col,rgb('262327'),i/6)
        if m.kind==RING:
            col=blend(rgb('4a3731'),rgb('f4e9d2'),i-13)
        if m.kind==SKUNK:
            col=blend(col,rgb('eae5d5'),np.clip((abs(s)-.37)*5,0,1)*.9+max(i-18,0)*.18)
        if m.kind==MARTEN:

            col=blend(col,rgb('38272a'),i/16)
        return p,col*m.rng.uniform(.76,1.23),wt,[i/10,t*2]
    m.fur.rings(18,len(path),point)
    if m.kind in WOODLAND:
        pelage(m,brush,*{VULPES:(2600,66),RACCOON:(2300,50),BADGER:(800,46),CAT:(1100,20),DOG:(1900,54)}[m.kind])
    if m.kind in SQUIRRELS:
        plume(m,path,tangent,u,v)
    if m.kind not in (BRUSH,SKUNK,MARTEN):
        return
    for _ in range(360 if m.kind==SKUNK else 225):
        i=m.rng.integers(3,21)
        a=m.rng.random()
        p,col,wt,_=point(i,np.cos(a*6.283),np.sin(a*6.283),a)
        n=unit(p-path[i,:3])
        side=unit(np.cross(tangent[i],n))
        start=p-5*n
        tip=start+unit(tangent[i]+n*m.rng.uniform(.24,.87))*m.rng.uniform(20,81 if m.kind==SKUNK else 52)
        k=len(m.fur.p)
        for q,uv in [(start-side*6,[0,0]),(start+side*6,[0,.06]),(tip,[.18,.03])]:
            m.fur.add(q,col,wt,uv)
        m.fur.f.append((k,k+1,k+2))


def brush_weights(m,d):
    return weights(m.tail_bones,np.arange(7)*4+2,d)


def plume(m,path,tangent,u,v):
    rng=m.rng
    fringe=rgb({GREY:'ede4cd',FOX:'e7af65',RED:'d57942'}[m.kind])
    guard=rgb({GREY:'302a26',FOX:'452c1e',RED:'602a1b'}[m.kind])
    mesh=m.fur
    for _ in range(3750):
        d=rng.uniform(.45,27.85)
        i=int(d)
        a=rng.uniform(0,2*np.pi)
        radial=unit(blend(u[i],u[i+1],d-i))*np.cos(a)+v[i]*np.sin(a)*.74
        forward=unit(blend(tangent[i],tangent[i+1],d-i))
        side=unit(np.cross(forward,radial))
        x,y,z,r=blend(path[i],path[i+1],d-i)
        base=np.array([x,y,z])+radial*r*.86
        length=rng.uniform(57,139)*min(1,.22+d/8)
        spread=length*rng.uniform(.49,.94)*min(1,.36+(28-d)/7)
        reach=length*forward+side*rng.normal(0,11)
        tip=base+reach+radial*spread-[0,length*.12,0]
        mid=base+reach*.47+radial*spread*.76
        width=side*rng.uniform(1.55,4.9)
        wt=brush_weights(m,d)
        col=blend(m.coat,guard,rng.uniform(.07,.86))
        edge=blend(col,fringe,rng.uniform(.33,.94) if m.kind==GREY else rng.uniform(.13,.74))
        start=len(mesh.p)
        coords=[base-width,base+width,mid-width*.64,mid+width*.64,tip]
        for q,hue,du,dv in zip(coords,[col*.64,col*.64,col*.91,col,edge],[0,0,.21,.21,.44],[0,.023,.004,.019,.012]):
            mesh.add(q,hue,wt,[d/12+du,a/np.pi+dv])
        mesh.f.extend([(start,start+1,start+2),(start+1,start+3,start+2),(start+2,start+3,start+4)])


def squirrel_paw(m,paw,fore,joint):
    x,h,z=paw
    reach=72 if fore else 112
    m.fur.oval([x+reach*.34,h*.51,z],[reach*.56,h*.49,27 if fore else 33],m.feet,joint,16,8)
    count=4 if fore else 5
    pad=blend(m.feet,rgb('6d4234'),.39)
    for i in range(count):
        spread=i-(count-1)*.5
        tip=np.array([x+reach*(1.19-.075*spread**2),8,z+spread*(16 if fore else 18)])
        start=np.array([x+reach*.51,h*.58,z+spread*10])
        mid=blend(start,tip,.56)+[0,3.4,0]
        m.fur.tube([start,mid,tip],[8.7,7.1,4.8],pad,joint,7)
        m.fur.tube([tip,tip+[6,1,spread],tip+[12,-2,spread*2],tip+[14,-7.3,spread*2]],
                   [3.6,3.1,1.8,.35],rgb('492f23'),joint,6)


def legs(m):
    for side,sign in [('_l',-1),('_r',1)]:
        for fore in [False,True]:
            a,b,c=limb(fore,side)
            hip,knee,paw=[m.bind[n] for n in (a,b,c)]
            z=paw[2]
            if m.kind in SQUIRRELS:
                squirrel_paw(m,paw,fore,c)
                continue
            bulk=m.width*(.47 if fore else .67)
            if m.kind in WOODLAND:
                bulk=m.width*({VULPES:.51,RACCOON:.40,BADGER:.43,CAT:.47,DOG:.49}[m.kind] if fore else {CAT:.66,DOG:.60}.get(m.kind,.68))
            if m.kind in BARE_TAIL:
                bulk=m.width*(.36 if fore else .66)
            origin='chest' if fore else 'root'
            rows=[
                (hip+[0,bulk*.99,-sign*bulk*.42],bulk*.77,{origin:.82,a:.18}),
                (hip+[0,0,-sign*bulk*.22],bulk,{origin:.58,a:.42}),
                (blend(hip,knee,.32),bulk*.99,{origin:.2,a:.80}),
                (blend(hip,knee,.63),bulk*.85,{a:.93,b:.07}),
                (blend(hip,knee,.88),bulk*.68,{a:.77,b:.23}),
                (knee,bulk*.59,{a:.45,b:.55}),
                (blend(knee,paw,.21),bulk*.51,{a:.14,b:.86}),
                (blend(knee,paw,.50),bulk*.40,{b:1}),
                (blend(knee,paw,.79),bulk*.34,{b:.87,c:.13}),
                (paw,bulk*.32,{b:.27,c:.73}),
                (paw+[4,-9,0],bulk*.24,{c:1})]
            def leg(i,cos,sin,t):
                p,r,wt=rows[i]
                col=blend(m.coat,m.feet,(i-3)/5)
                if m.kind==VULPES:
                    col=blend(m.coat,m.feet,(i-3.8+.27*cos)/2.55)
                    if fore:
                        col=blend(col,m.belly,max(0,cos)*np.clip((4-i)*.23,0,1))
                    if not fore and i>=5:
                        r*=.90 if i==7 else .79
                elif m.kind==CAT:
                    ring=np.clip(np.sin(i*2.15+.4)*2,0,1)*np.clip((8.5-i)*.5,0,1)*np.clip(cos+.75,0,1)
                    col=blend(blend(m.coat,m.feet,(i-2)/5),rgb('40342b'),.72*ring)
                    if not fore and i>=5:
                        r*=.88
                elif m.kind==DOG:
                    if not fore and i>=5:
                        r*=.86
                elif m.kind in (BADGER,RACCOON):
                    col=blend(m.coat,m.feet,(i-1)/3.7)
                if m.kind in WOODLAND and i<5:
                    col=blend(col,flank_colour(m,p[0]+cos*r,-.46),(1-i/5)*.48)
                if m.kind==RAT:
                    col=blend(m.coat,m.feet,(i-6)/2.6)
                if m.kind==OPOSSUM:
                    col=blend(m.coat,m.feet,(i-1)/3.8)
                    col=blend(col,rgb('d7968b'),(i-8)/2)
                if m.kind==RING and i<5:
                    col=blend(col,rgb('b46b3c'),.72)
                if not fore and 5<i<9:
                    p=p+[-m.hip*[.046,.139,.077][i-6]*(.72 if m.kind in PETS else 1),0,0]
                if m.kind in WOODLAND and i in (1,2,3,4):
                    p=p+[0,0,-sign*bulk*[.19,.21,.17,.05][i-1]]
                if fore and m.kind==MARTEN and i<4:
                    col=blend(col,rgb('dfd6c0'),max(cos,0)*.85)
                return p+r*np.array([cos*(1.09+.37*np.clip((5-i)/3,0,1)),0,sin*.84]),col*(1+.1*cos),wt,[i*.12,t]
            m.fur.rings(14,len(rows),leg)
            x=paw[0]
            size=1 if fore else 1.12
            toe_len=51 if m.kind in (RING,BRUSH) else 41
            if m.kind in BARE_TAIL:
                toe_len=61 if fore else 87
            pad={RING:rgb('eaceac'),OPOSSUM:rgb('cc958b')}.get(m.kind,m.feet)
            if m.kind in WOODLAND:
                fox=m.kind in (VULPES,CAT,DOG)
                badger=m.kind==BADGER
                width=32 if fox else 40 if badger else 31
                m.fur.oval([x+13,paw[1]*.55,z],[44,paw[1]*.56,width],m.feet,c,18,8)
                for toe in range(4 if fox else 5):
                    spread=toe-(1.5 if fox else 2)
                    length=(48 if fox else 55 if badger else 79)-spread**2*3
                    center=np.array([x+length,paw[1]*.33,z+spread*width*.43])
                    if m.kind==RACCOON:
                        m.fur.tube([[x+12,paw[1]*.62,z+spread*9],center-[19,-2,0],center],
                                   [10,8,5],m.feet,c,7)
                    else:
                        m.fur.oval(center,[21,center[1]*.96,width*.28],m.feet,c,10,6)
                    if m.kind==CAT:
                        continue
                    reach=42 if badger and fore else 23 if badger or fox else 16
                    m.fur.tube([center,center+[reach*.68,0,0],center+[reach,1-center[1],0]],
                               [6,4.1,.44],rgb('baab8d') if badger else rgb('4b3f36'),c,6)
                continue
            m.fur.oval([x+15,paw[1]*.56,z],[size*42,paw[1]*.54,23],pad,c,14,7)
            digits=4 if fore and m.kind==RAT else 5
            for toe in range(digits):
                spread=toe-(digits-1)*.5
                length=(toe_len+12-3*spread**2)*size
                tip=np.array([x+length,7,z+spread*10])
                start=np.array([x+17,paw[1]*.46,z+spread*7])
                if toe==0 and not fore and m.kind in (BRUSH,RING):
                    tip=[x+12,7,z-sign*31]
                if m.kind in BARE_TAIL:
                    tip[2]=z+spread*(16 if fore else 19)
                    if m.kind==OPOSSUM and not fore and toe==(0 if sign>0 else 4):
                        tip=[x+6,8,z-sign*54]
                mid=blend(start,np.array(tip),.62)+[0,3,0]
                m.fur.tube([start,mid,tip],[7,6.6,4.4],pad,c,6)
                if m.kind==OPOSSUM and not fore and toe==(0 if sign>0 else 4):
                    continue
                m.fur.tube([tip,np.add(tip,[7,0,0]),np.add(tip,[12, -5,0])],[3.6,2.4,.45],rgb('b19c81'),c,5)



def vibrissa(m,side,start,end,colour,index):
    u=np.linspace(0,1,8)[:,None]
    fall=8+index*1.28
    curve=start+u*(end-start)+4*u*(1-u)*[3,fall,0]
    radius=(1.05 if m.kind==RAT else .80)*(1-.94*u[:,0])
    def attachment(i):
        return weights(['head','whiskers'+side],[0,4],i)
    m.fur.tube(curve,radius,colour,attachment,4)


def rhinarium(m,x,y,w,h,d):
    def point(i,c,s,t):
        angle=(i/29-.5)*3.10
        f=np.sin(angle)
        v=c*np.cos(angle)
        u=s*np.cos(angle)
        z=abs(u)
        groove=np.exp(-((z-.49)/.215)**2-((v-.03-.46*(z-.49))/.206)**2)
        split=np.exp(-(u/.088)**2)*np.clip(.48-v,0,1)
        cut=max(f,0)*(.51*groove+.115*split)
        p=[x+d*(f-cut),y+h*(v+.115*u*u),w*u*(1+.21*v)]
        col=blend(m.nose,rgb('090608'),(groove*1.75+.6*split)*max(f,0))
        return p,col*(.97+.17*v+.055*np.sin(63*t+i*7)),'nose',[i/29,t]
    m.leather.rings(52,30,point)


def eye_socket(m,centre,axis,side,sign,coat):
    right=unit(np.cross(axis,[0.,1.,0.]))
    up=unit(np.cross(right,axis))
    wild=m.kind in WOODLAND
    fox=m.kind==VULPES
    r=m.eye*(.84 if m.kind in SQUIRRELS else .93 if not wild else 1.)
    centre=centre-axis*r*(.41 if wild else .30)
    width=1.19 if wild else 1.055
    aperture=.34 if m.kind==CAT else .30 if fox else .57 if m.kind==DOG else .66
    iris=rgb('a45b23') if fox else rgb('9c9a3c') if m.kind==CAT else rgb('87512a') if m.kind==DOG else rgb('58331c') if wild else rgb('48291b')
    if m.kind==BADGER:
        iris=rgb('916142')
    ink=rgb('100d0d')
    def globe(u,a,depth):
        arc=np.sqrt(1-u*u)*(axis*np.cos(a)+up*np.sin(a))
        return centre+r*(right*u*width+arc*depth)
    def strip(mesh,i,j,stride,reverse):
        if i and j:
            k=len(mesh.p)-1
            for tri in [(k-stride-1,k-stride,k),(k-stride-1,k,k-1)]:
                mesh.f.append(tri[::-1] if reverse else tri)
    columns=np.sin(np.linspace(-1.56,1.56,27))
    for i,u in enumerate(columns):
        for j,a in enumerate(np.linspace(-1.12,1.12,23)):
            y=np.sin(a)*np.sqrt(1-u*u)
            radial=np.hypot(u*width,y)
            gaze=u+sign*.105 if m.kind in PETS else u
            pupil=np.hypot(gaze*width/aperture,y/(.65 if wild else .71))
            ray=.84+.16*np.cos(29*np.arctan2(y,u))
            col=blend(ink,iris*ray*(.95-.52*y),(pupil-.91)*6)
            col=blend(col,ink,(radial-.70)*6)
            if m.kind in PETS:
                glint=np.exp(-((gaze+.18*sign)/.14)**2-((y-.15)/.13)**2)
                col+=rgb('bbd0df')*(.74*glint+.09*np.exp(-((y-.28)/.25)**2)*max(0,1-radial**2))
            if m.kind==BADGER:
                glint=np.exp(-((u+.24*sign)/.19)**2-((y-.29)/.15)**2)
                col+=rgb('a5bfd0')*(.88*glint+.16*np.exp(-((y-.36)/.23)**2)*(1-radial**2).clip(0))
            m.gloss.add(globe(u,a,.97),col,'head',[u,a])
            strip(m.gloss,i,j,23,False)
    if m.kind in SQUIRRELS:
        coat=blend(coat,rgb('efe1cc'),.68)
    for lid,tag in [(1,'upper_lid'),(-1,'lower_lid')]:
        name=tag+side
        m.joint(name,'head',centre)
        angle=lid*((.76 if wild else 1.03) if lid>0 else (.62 if wild else .88))
        if m.kind in PETS:
            angle=(.47 if lid>0 else -.57) if m.kind==CAT else (.59 if lid>0 else -.57)
        if m.kind==BADGER and lid>0:
            angle=.59
        m.lids[name]=right*(-angle-.12-lid*.045)
        for i,u in enumerate(columns):
            for j,v in enumerate([0.,.055,.14,.30,.48,.69,1.]):
                tilt=-sign*u*(.25 if wild else .09)
                if m.kind in PETS:
                    tilt-=lid*.29*u*u*(1-v)
                a=angle+tilt+lid*v*(1.96-abs(angle))
                depth=1.035+.028*np.sin(v*np.pi)
                p=globe(u,a,depth)
                p+=r*v*(right*u*.38+up*lid*.29)
                influence=1-v**1.24
                col=blend(rgb('221817'),coat,(v-.055)*2.8)
                if m.kind==BADGER and lid>0:
                    col=blend(col,rgb('635755'),.72*np.exp(-((v-.14)/.11)**2))
                m.fur.add(p,col*(.83 if lid>0 else .96),{name:influence,'head':1-influence},[.18*u,.11*v])
                strip(m.fur,i,j,7,lid<0)


def predator_head(m):
    x,h,w,d=m.hx,m.hy,m.skull,m.brow
    fox=m.kind==VULPES
    mask=m.kind==RACCOON
    dark=rgb('201c1b')
    ivory=rgb('efe8d8')
    if fox:
        sections=[[-115,-9,.39,.49],[-81,0,.89,.88],[-32,6,1.05,1.05],[8,2,.94,1.01],
                  [41,-11,.76,.86],[63,-25,.54,.62],[87,-32,.45,.48],[123,-38,.36,.37],[155,-36,.22,.23]]
    elif mask:
        sections=[[-110,-17,.42,.54],[-79,-3,.88,.89],[-34,-1,1.05,1.07],[3,-4,1.,1.04],
                  [37,-12,.86,.89],[61,-23,.67,.69],[84,-31,.46,.51],[112,-38,.34,.43],[144,-37,.21,.23]]
    elif m.kind==CAT:
        sections=[[-112,-12,.42,.52],[-79,0,.88,.88],[-31,6,1.07,1.05],[8,4,1.04,1.03],
                  [37,-7,.88,.89],[57,-21,.68,.67],[75,-30,.57,.54],[98,-35,.45,.43],[114,-34,.27,.27]]
    elif m.kind==DOG:
        sections=[[-114,-9,.48,.56],[-78,2,.91,.90],[-31,8,1.03,1.04],[6,6,.97,1.01],
                  [41,-7,.76,.84],[68,-22,.58,.63],[103,-30,.49,.52],[148,-33,.43,.44],[182,-31,.29,.30]]
    else:
        sections=[[-110,-8,.61,.69],[-74,0,.95,.93],[-25,1,1.,1.02],[12,1,.99,1.],
                  [47,-8,.83,.86],[87,-19,.66,.69],[125,-25,.51,.54],[159,-29,.40,.45],[183,-32,.28,.29]]
    eye_x=44 if fox else 55 if mask else 43 if m.kind==CAT else 40 if m.kind==DOG else 52
    eye_y=9 if m.kind in PETS else 4
    profile=PchipInterpolator(np.array(sections)[:,0],np.array(sections)[:,1:])
    xx=np.linspace(sections[0][0],sections[-1][0],47)
    rings=profile(xx)
    samples=[]
    def point(i,c,s,t):
        offset=xx[i]
        a=offset/m.snout
        center,r,q=rings[i]
        y=center+q*d*c
        e=np.hypot(offset-eye_x,y-eye_y)/m.eye
        socket=np.exp(-(e/1.43)**2)
        brow=np.exp(-((offset-eye_x+4)/(1.64*m.eye))**2-((y-eye_y+.19*(offset-eye_x)-m.eye)/(.63*m.eye))**2)
        z=w*r*s*(1-.134*socket+.069*brow)
        if fox:
            col=blend(m.coat,rgb('db813e'),.25+.51*max(0,1-c))
            col=blend(col,ivory,(-.12-c+.2*np.sin(4*a))*4)
            col=blend(col,dark,np.exp(-((offset-75)/43)**2-((y+13)/15)**2)*.85*abs(s))
            col=blend(col,rgb('f8c281'),.77*np.exp(-((offset-33)/31)**2-((y-29)/13)**2))
            col=blend(col,rgb('38261d'),.87*np.exp(-((a-.83)/.22)**2)*max(c,0))
        elif mask:
            col=blend(rgb('9a8d76'),ivory,np.clip((.62-c)*1.34,0,1))
            band=np.clip((offset+60)/50,0,1)*np.clip((105-offset)/47,0,1)
            centre=6+.105*(offset-34)-12*np.cos(a*7.4)-24*max(0,-a)
            stripe=np.clip((.4-.065*np.cos(7*a)-abs((y-centre)/d))*6.5,0,1)*band
            col=blend(col,ivory,np.exp(-((y-centre-47)/28)**2)*band)
            col=blend(col,dark,max(stripe,np.exp(-(s/.24)**2)*max(c,0)*np.clip((a+.15)*3,0,1)))
            col=blend(col,ivory,(a-.61)*4)
        elif m.kind==CAT:
            col=blend(m.coat,rgb('a08c72'),.45*max(c,0))
            crown=np.clip(np.cos(s*15.5)*2.1-.5,0,1)*np.clip((c-.45)*4,0,1)*np.clip((46-offset)/40,0,1)
            cheek=np.clip(np.sin((y+.30*offset)*.135)*2.2-.4,0,1)*np.clip((30-offset)/34,0,1)*np.clip((abs(s)-.62)*5,0,1)
            col=blend(col,rgb('3a2f28'),.82*max(crown,cheek))
            col=blend(col,ivory,np.clip((a-.40)*3.4,0,.92)*np.clip(1.05-c*1.1,0,1))
            col=blend(col,ivory,np.clip((-c-.42)*3,0,1))
            col=blend(col,ivory,.75*np.exp(-((offset-eye_x+3)/27)**2-((abs(y-eye_y)-26)/9)**2))
        elif m.kind==DOG:
            col=blend(m.coat,rgb('7d5c42'),.45*max(c,0)*np.clip((20-offset)/70,0,1))
            col=blend(col,rgb('e2c497'),np.clip((-.02-c)*2.2,0,.8))
            col=blend(col,rgb('3b2b21'),np.clip((a-.34)*2.6,0,.86)*np.clip(c*1.4+.45,0,1))
            col=blend(col,rgb('e6cda3'),.7*np.exp(-((offset-eye_x+8)/15)**2-((y-eye_y-25)/8)**2))
        else:
            col=blend(ivory,rgb('a09282'),np.clip((a-.54)*1.49,0,.87))
            stripe=np.clip((.44-abs(c-(.18-.22*a)))*7,0,1)
            stripe*=np.clip((.87-a)*4.2,0,1)*np.clip((a+.56)*7,0,1)
            col=blend(col,dark,stripe)
            col=blend(col,m.feet,(-c-.52)*3.2)
            col=blend(col,rgb('50403a'),np.clip((a-.68)*4.6,0,1)*max(c,0))
        if fox:
            col=blend(col,dark,.7*np.exp(-((offset-34)/28)**2-((y-3)/11)**2))
        col=blend(col,dark,socket*(1-.39*brow)*(.62 if m.kind in PETS else 1))
        pos=np.array([x+offset,h+y,z])
        wt=weights(['neck','head'],[x-110,x-62],x+offset)
        if offset<26 and abs(s)>.52:
            samples.append((pos,np.array([0.,c,s]),col,wt,[-1.,-.42,0.]))
        return pos,col*m.rng.uniform(.86,1.09),wt,[offset/139,2*t]
    m.fur.rings(48,len(xx),point)
    pelage(m,samples,1100,{VULPES:46,RACCOON:52,CAT:24,DOG:30}.get(m.kind,30))
    cy,wr,yr=profile(eye_x)
    lateral=w*wr*np.sqrt(1-((eye_y-cy)/(yr*d))**2)
    for sign,side in [(-1,'_l'),(1,'_r')]:
        axis=unit(np.array([.98 if m.kind==CAT else .78 if fox or mask or m.kind==DOG else .52,.17,sign*.75]))
        cen=np.array([x+eye_x,h+eye_y,sign*lateral*.848])
        eye_socket(m,cen,axis,side,sign,m.coat if fox or m.kind in PETS else dark)
        base=m.bind['ear'+side]
        def pinna(i,c,s,t):
            a=i/12
            extent=(1-a**1.12)**.86 if fox or m.kind==CAT else (1-a**1.6)**.75 if m.kind==DOG else (1-a**3.2)**.53
            width=(67 if fox else 63 if mask else 66 if m.kind==CAT else 62 if m.kind==DOG else 45)*max(.025,extent)*(.82+.39*np.sin(a*3.77))
            concave=max(0,c)*np.sin(a*np.pi)
            offset=width*(.41*c-.48*concave)
            p=base+[offset-23*a-.33*s*width,m.ear_h*(a-.13),sign*(18*a+s*width*.91+offset*.29)]
            if m.kind==DOG and a>.60:
                fold=(a-.60)*m.ear_h
                p=p+[fold*1.15,-fold*1.55,sign*fold*.30]
            back=dark if m.kind not in PETS else rgb('5e4f42') if m.kind==CAT else rgb('4a3527')
            col=blend(back,rgb('936356') if fox or m.kind in PETS else rgb('67534b'),np.clip(c*1.3,0,.89))
            col=blend(col,ivory,np.clip((abs(s)-.79)*4,0,1)*(.61 if fox else .38 if m.kind in PETS else .94))
            if not fox and m.kind not in PETS:
                col=blend(col,ivory,np.clip((a-.79)*6,0,1))
            return p,col*(1-.6*concave),weights(['head','ear'+side],[0,.47],a),[a,t]
        m.fur.rings(22,13,pinna,reverse=sign>0)
        for j in range(10):
            fraction=j/9
            along=.62+.148*((j*3)%10)/9
            root=np.array([x+m.snout*along,h-40-13*fraction,sign*w*.244])
            tip=root+[66-166*fraction,79*fraction-49,sign*(115+37*np.sin(3*fraction))]
            vibrissa(m,side,root,tip,ivory*.42 if j%3 else dark,j)
    nose_y=h+sections[-1][1]+6
    nw=25 if fox else 31 if mask else 19 if m.kind==CAT else 33 if m.kind==DOG else 38
    rhinarium(m,488,nose_y,nw,12 if m.kind==CAT else 18 if m.kind==DOG else 16,12 if m.kind==CAT else 18)
    m.fur.oval([x+m.snout*.54,h-72,0],[m.snout*.40,20,w*.35],ivory if fox or mask or m.kind in PETS else dark,'mouth',22,11)
    m.fur.oval([x+m.snout*.60,h-60,0],[m.snout*.34,8,w*.32],rgb('502c2a'),'mouth',18,6)
    def lip(u):
        cy,rz,ry=profile(u*m.snout)
        return cy,rz*w,ry*d
    muzzle_line(m,lip,.39,.935,dark)


def muzzle_line(m,section,start,end,tint):
    arc=np.linspace(0,1,19)
    for sign in (-1,1):
        line=[]
        for t in arc:
            u=start+t*(end-start)
            cy,rz,ry=section(u)
            theta=.57+.115*np.sin(np.pi*t)+.39*t**4
            y=cy-ry*np.sin(theta)
            z=rz*np.cos(theta)
            if m.kind in WOODLAND:
                jaw=1-((u-.54)/.40)**2-((y+72)/20)**2
                span=.35*m.skull
            else:
                jaw=1-((u-.59)/.326)**2-((y+.67*m.brow)/(.20*m.brow))**2
                span=.427*m.skull
            z=max(z,span*np.sqrt(max(0,jaw)))
            line.append([m.hx+m.snout*u,m.hy+y,sign*(z+.25)])
        m.fur.tube(line,.32+1.73*np.sin(np.pi*arc)**.65,tint,'head',6)


def face(m):
    h,x,w,d=m.hy,m.hx,m.skull,m.brow
    color=rgb('a19485') if m.kind==BRUSH else m.coat
    if m.kind==OPOSSUM:
        color=rgb('e1d5c3')
    if m.kind==MARTEN:
        color=rgb('806757')
    if m.kind==HEDGE:
        color=rgb('927863')
    eye_x=x+.23*m.snout
    eye_y=h+5
    profile=[[-1.08,-.24,.20,.31],[-.84,-.02,.74,.82],[-.54,.03,.92,1.01],
             [-.22,.06,1.,1.09],[0,.04,1.,1.03],[.14,-.02,.96,.98],
             [.27,-.09,.88,.87],[.38,-.15,.76,.76],[.51,-.25,.61,.61],
             [.60,-.29,.55,.52],[.74,-.36,.43,.42],[.86,-.37,.33,.32],[.96,-.36,.16,.21]]
    if m.kind==MARTEN:
        profile[6:]=[[.27,-.07,.90,.83],[.38,-.14,.81,.67],[.51,-.25,.72,.54],
                     [.60,-.28,.66,.51],[.74,-.32,.56,.45],[.86,-.33,.43,.38],[.96,-.35,.25,.22]]
    elif m.kind==HEDGE:
        profile[7:]=[[.38,-.12,.68,.82],[.51,-.21,.51,.69],[.60,-.26,.41,.59],
                     [.74,-.33,.31,.45],[.86,-.36,.24,.34],[.96,-.35,.13,.18]]
    elif m.kind==SKUNK:
        profile[7:]=[[.38,-.12,.71,.74],[.51,-.22,.62,.63],[.60,-.26,.57,.56],
                     [.74,-.31,.50,.50],[.86,-.35,.41,.42],[.96,-.36,.27,.31]]
    if m.kind in SQUIRRELS:
        profile[6:]=[[.27,-.06,.91,.92],[.38,-.13,.83,.81],[.51,-.19,.73,.69],
                     [.60,-.21,.68,.61],[.74,-.28,.56,.52],[.86,-.32,.42,.41],[.96,-.34,.23,.26]]
    if m.kind in BARE_TAIL:
        profile[6:]=[[.27,-.06,.87,.9],[.38,-.13,.75,.78],[.51,-.21,.62,.66],
                     [.60,-.25,.54,.57],[.74,-.31,.41,.46],[.86,-.35,.32,.37],[.96,-.35,.23,.24]]
        if m.kind==RAT:
            profile[8:]=[[.51,-.17,.69,.67],[.60,-.22,.61,.60],[.74,-.26,.52,.52],
                         [.86,-.31,.43,.43],[.96,-.34,.26,.29]]
    curve=PchipInterpolator(np.arange(len(profile)),profile)
    def section(i):
        u,y,r,q=curve(i)
        return x+u*(w if u<0 else m.snout),h+y*d,r*w,q*d
    rows=[section(i) for i in np.linspace(0,len(profile)-1,31)]
    def point(i,c,s,t):
        a,b,r,q=rows[i]
        y=b+q*c
        z=r*s
        eye=np.hypot(a-eye_x,y-eye_y)
        socket=np.exp(-(eye/(m.eye*1.44))**2)
        z*=1-.12*socket
        u=(a-x)/m.snout
        col=blend(color,m.belly,np.clip((-c-.41)*2.7,0,1))
        if m.kind==SKUNK:
            col=blend(col,rgb('e6e2d6'),np.exp(-(s/.18)**2)*max(c,0)*np.clip((.83-u)*7,0,1))
        elif m.kind==OPOSSUM:
            col=blend(col,rgb('1d191b'),np.clip(1.32*np.exp(-((a-eye_x+7)/47)**2-((y-eye_y+.21*(a-eye_x))/30)**2),0,1))
            col=blend(col,rgb('5a4d45'),np.exp(-(s/.235)**2)*max(c,0)*np.clip((.31-u)*2,0,1))
            col=blend(col,rgb('e6b3a3'),np.clip((u-.63)*2.5,0,.75))
        elif m.kind==RAT:
            col=blend(col,m.belly,np.clip((u-.36)*1.85,0,.75)*(1-.65*c))
        elif m.kind==HEDGE:
            col=blend(col,rgb('342a26'),np.clip(1.95*u+.5*socket,0,.90))
        elif m.kind==MARTEN:
            col=blend(col,rgb('432c22'),.76*np.exp(-((a-eye_x+12)/56)**2-((y-eye_y)/28)**2))
            col=blend(col,rgb('d9be9e'),np.clip((u-.38)*2.1,0,1)*max(0,1-c))
        else:
            col=blend(col,rgb('e6d5b6'),np.clip((u-.32)*2.4,0,1)*max(0,1-c))
        rim=np.exp(-((eye/m.eye-1.23)/.36)**2)
        if m.kind in (BRUSH,RING):
            col*=1-.55*np.exp(-((a-eye_x)/58)**2-((y-eye_y)/39)**2)
            col=blend(col,rgb('44302b'),.62*np.exp(-(s/.23)**2)*max(c,0))
        if m.kind in SQUIRRELS:
            col=blend(col,m.feet,np.clip((-c+.34)*1.75,0,1))
            col=blend(col,m.belly,np.clip((-c-.39)*4,0,1))
            col=blend(col,rgb('efe1cc'),.64*rim)
        elif m.kind not in BARE_TAIL:
            col=blend(col,rgb('c5b19a'),rim*.52)
        col*=1-.68*socket
        return [a,y,z],col*m.rng.uniform(.92,1.09),weights(['neck','head'],[x-w*1.10,x-.51*w],a),[a/162,t*2]
    m.fur.rings(32,len(rows),point)
    for sign,side in [(-1,'_l'),(1,'_r')]:
        centre=np.array([eye_x,eye_y,sign*w*.761])
        normal=unit(np.array([.47,.13,sign*.88]))
        eye_socket(m,centre,normal,side,sign,color)
        base=m.bind['ear'+side]
        ear='ear'+side
        def shell(i,c,s,t):
            a=i/8
            outer=m.ear_h*(.39 if m.kind==BRUSH else .57)
            width=(.67+.47*np.sin(a*3.38))*(1-a**4)**.39 if a<1 else .07
            lateral=s*width*outer
            depth=c*width*outer*.33
            if c>0:
                depth-=outer*.34*np.sin(a*np.pi)*c**1.2
            p=base+[-a*24+depth-.36*lateral,a*m.ear_h-6,sign*(a*28+lateral+.35*depth)]
            if m.kind in SQUIRRELS:
                p=base+[-a*31+depth*.83-lateral*.56,a*m.ear_h-4,sign*(a*24+lateral*.83+depth*.56)]
            if m.kind in BARE_TAIL:
                angle=.89 if m.kind==RAT else .81
                ear_tip=1.03 if m.kind==RAT else .91
                p=base+[-a*29+depth*np.cos(angle)-lateral*np.sin(angle),a*m.ear_h*ear_tip-8,sign*(a*32+lateral*np.cos(angle)+depth*np.sin(angle))]
            rim=rgb('cead91') if m.kind in (MARTEN,RING) else color
            interior=rgb('b2736a') if m.kind in (BRUSH,RING) else rgb('6b4a3e')
            if m.kind==OPOSSUM:
                rim,interior=rgb('242023'),rgb('483535')
            if m.kind==RAT:
                rim,interior=rgb('ae8172'),rgb('d99183')
            tint=blend(rim,interior,np.clip((c-.19)*2,0,1)*np.sin(a*np.pi)**.4)
            tint*=1-.47*np.sin(a*np.pi)*max(c,0)
            return p,tint,weights(['head',ear],[0,.5],a),[a,t]
        m.fur.rings(16,9,shell,reverse=sign>0)
        if m.kind==RED:
            for _ in range(69):
                p=base+[m.rng.uniform(-34,-12),m.rng.uniform(82,107),sign*m.rng.uniform(-9,55)]
                tip=p+[m.rng.uniform(-69,-19),m.rng.uniform(43,103),sign*m.rng.uniform(-10,34)]
                m.fur.tube([p,blend(p,tip,.51)+[6,0,0],tip],[2.6,1.55,.10],rgb('732911')*m.rng.uniform(.5,1.5),ear,3)
        for j in range(8):
            u=j/7
            along=.60+.13*((j*3)%8)/7
            start=np.array([x+m.snout*along,h-d*(.28+.20*u),sign*w*.27])
            end=start+np.array([54-147*u,(-.5+u)*74,sign*(105+37*np.sin(3*u))])*(1.58 if m.kind==RAT else 1)
            vibrissa(m,side,start,end,rgb('c7b4a0') if j%3 else rgb('473932'),j)
    rhinarium(m,490,h-.35*d,w*(.29 if m.kind in (MARTEN,SKUNK) else .213),d*.155,15)
    m.fur.oval([x+.59*m.snout,h-.67*d,0],[.326*m.snout,.20*d,.427*w],m.belly,'mouth',16,7)
    cross_section=PchipInterpolator(np.array(rows)[:,0],np.array(rows)[:,1:])
    def lip(u):
        cy,rz,ry=cross_section(x+m.snout*u)
        return cy-h,rz,ry
    muzzle_line(m,lip,.54,.909,rgb('321e20'))


def tracks(m,name,duration):
    n=33 if name=="fly" else int(np.ceil(duration*(180 if name=="run" else 60)))+1
    t=np.linspace(0,1,n)
    rotation={}
    pos={}
    clip=dict(name=name,channels=[],samplers=[])
    m.doc['animations'].append(clip)
    time=m.data((t*duration)[:,None],'SCALAR',bounds=True)
    def track(joint,key,values):
        idx=m.names.index(joint)
        target=m.data(values,'VEC4' if key=='rotation' else 'VEC3')
        clip['channels'].append(dict(target=dict(node=idx,path=key),sampler=len(clip['samplers'])))
        clip['samplers'].append(dict(input=time,output=target,interpolation='LINEAR'))
    def joint(k,pitch=0,yaw=0,roll=0,shift=None,absolute=False,rotvec=None):
        parent=m.parents[k]
        rot=Rotation.from_rotvec(rotvec) if rotvec is not None else Rotation.from_euler('xyz',np.stack(np.broadcast_arrays(roll,yaw,pitch,t)[:3],axis=1),degrees=True)
        local=m.bind[k]-m.bind.get(parent,0)
        local=np.tile(local,(n,1))
        if shift is not None:
            local+=shift
            track(k,'translation',local*m.scale)
        par=rotation.get(parent,Rotation.identity())
        pos[k]=pos.get(parent,0)+par.apply(local)
        rotation[k]=rot if absolute else par*rot
        q=(par.inv()*rot if absolute else rot).as_quat()
        q[1:]*=np.cumprod(np.where((q[1:]*q[:-1]).sum(1)<0,-1,1))[:,None]
        track(k,'rotation',q)
    def pulse(phase,span):
        return np.exp(-((t-phase)/span)**2)*np.clip(np.minimum(t,1-t)*25,0,1)
    return t,joint,pulse,pos,rotation


WALK={VULPES:(1.22,1.0,2.4,.017),RACCOON:(.98,4.6,6.0,.026),BADGER:(.92,5.4,7.0,.022),CAT:(1.16,1.6,3.2,.012),
      DOG:(1.20,1.5,2.6,.024),SKUNK:(.96,4.2,7.5,.022),OPOSSUM:(.92,4.4,6.6,.020),HEDGE:(1.0,3.0,4.6,.015)}
SPRINT={VULPES:3.67,RACCOON:2.91,BADGER:2.55,CAT:3.55,DOG:3.75}
FLEX={VULPES:13,RACCOON:8,BADGER:4,CAT:15,DOG:10}


def coiled(m,t,joint,pos,rotation):
    a=2*np.pi*t
    breath=np.sin(2*a)
    small=m.kind in (BADGER,SKUNK,RACCOON)
    bend=np.array([24,44,40,52] if small else [28,52,46,60])
    roll=11 if m.kind==BADGER else 15
    curled=m.kind==RACCOON
    if curled:
        bend=np.array([-24,-44,-40,-52])
        roll=-6
    joint('root',0,46 if curled else -46,roll,shift=np.column_stack([0*t,-m.hip+m.depth*(1.10 if curled else 1.02)+1.4*breath,0*t]))
    joint('spine',1.6+.7*breath,bend[0])
    joint('chest',-3+.5*breath,bend[1])
    for fore in (True,False):
        for side,right in (('_r',1),('_l',0)):
            upper,lower,paw=limb(fore,side)
            u=m.bind[lower]-m.bind[upper]
            v=m.bind[paw]-m.bind[lower]
            l,r=np.linalg.norm(u[:2]),np.linalg.norm(v[:2])
            if curled:
                parent=m.parents[upper]
                base=pos[parent]+rotation[parent].apply(m.bind[upper]-m.bind[parent])
                yaw=Rotation.from_euler('y',-32 if fore else 43,degrees=True)
                bend_at=np.maximum(base[:,1]-l*.96,47 if fore else 113)
                bent=np.arcsin((base[:,1]-bend_at)/l)
                shin=np.arcsin((bend_at-m.bind[paw][1])/r)
                bent=bent-np.pi if fore else -bent
                shin=-shin if fore else shin-np.pi
                for bone,vec,angle in ((upper,u,bent),(lower,v,shin)):
                    joint(bone,rotvec=(yaw*Rotation.from_euler('z',(angle-np.arctan2(vec[1],vec[0]))[:,None])).as_rotvec(),absolute=True)
                joint(paw,yaw=-55 if fore else 20,absolute=True)
                continue
            clear=m.bind[upper][1]-m.hip+m.depth*(.90 if fore else .84)
            if fore:
                bent=np.arcsin(np.clip((clear-14)/l,.05,.95))-np.pi
                shin=-np.arcsin(np.clip((l*np.sin(-bent)-clear)/-r,.0,.6))-(.05 if right else .16)
            else:
                bent=-.10 if right else .06
                shin=np.arcsin(np.clip((clear+l*np.sin(bent))/r,.05,.97))-np.pi
            first=np.rad2deg(bent-np.arctan2(u[1],u[0]))
            second=np.rad2deg(shin-np.arctan2(v[1],v[0]))
            joint(upper,first)
            joint(lower,second-first)
            joint(paw,-second+(4 if fore else 8))
    return bend


def drape(m,joint,pos,rotation,i,swing):
    k=m.tail_bones[i]
    parent=m.parents[k]
    last=i+1==len(m.tail_bones)
    span=(m.tail_path[-1,:3] if last else m.bind[m.tail_bones[i+1]])-m.bind[k]
    radius=m.tail_path[-3 if last else 7*(i+1),3]
    base=pos[parent][0]+rotation[parent][0].apply(m.bind[k]-m.bind[parent])
    turned=rotation[parent][0]*Rotation.from_euler('y',swing,degrees=True)
    pitches=np.linspace(-150,150,601)
    heights=base[1]+turned.apply(Rotation.from_euler('z',pitches[:,None],degrees=True).apply(span))[:,1]
    support=(1.45,.95,.86)[i] if m.kind==RACCOON else .86
    reach=abs(heights-(m.sunk+radius*support))
    best=pitches[np.argmin(reach+.35*abs(pitches))]
    joint(k,rotvec=np.tile((Rotation.from_euler('y',swing,degrees=True)*Rotation.from_euler('z',best,degrees=True)).as_rotvec(),(len(pos[parent]),1)))


def body_floor(m,pos,rotation):
    names=[k for k in m.names if k in pos]
    chosen=[(p,w) for p,w in zip(m.fur.p,m.fur.w) if not any(k.startswith(('fore_','hind_','tail','whisk','upper_','lower_','ear')) for k in w)][::3]
    p=np.array([q for q,_ in chosen])
    low=np.zeros(len(p))
    for k in names:
        wt=np.array([w.get(k,0) for _,w in chosen])
        if wt.any():
            low+=wt*(rotation[k][0].apply(p-m.bind[k])+pos[k][0])[:,1]
    return np.percentile(low,1.2)


def animate(m,name,duration):
    t,joint,pulse,pos,rotation=tracks(m,name,duration)
    n=len(t)
    a=2*np.pi*t
    zeros=np.zeros(n)
    gait=name in ('walk','run','crouch','climb','climb_down')
    running=name=='run'
    climbing=name.startswith('climb')
    low=name=='crouch'
    h=m.hip
    curl=name=='curl'
    eat=name=='eat'
    inspect=name in ('sniff','drink','dig')
    scratch=name=='dig'
    rest=name=='sleep'
    jump=name=='jump'
    sit=name=='sit'
    swim=name=='swim'
    squirrel=m.kind in SQUIRRELS
    dead=name=="play_dead"
    upright=(squirrel or m.kind==RAT) and (sit or eat or name=="groom")
    pelvis=zeros.copy()
    move=name in ('warn','attack','hit','spray')
    warn=name=='warn'
    greet=name=='greet'
    coil=rest and m.kind in COILED
    settle=sit and m.kind in COILED
    prowl=m.kind==BADGER and name in ('walk','crouch')
    watch=m.kind==BADGER and name=='idle'
    seated_cat=m.kind==CAT and sit
    listening=m.kind==DOG and name=='idle'
    planted=prowl or watch or (m.kind==BADGER and sit) or seated_cat or listening
    pulse_action=np.sin(t*np.pi)**2
    lunge=np.exp(-((t-.42)/.10)**2)+.55*np.exp(-((t-.66)/.07)**2) if warn else zeros
    arched=m.kind in (CAT,RACCOON,VULPES,MARTEN)
    roll=zeros
    hip_turn=zeros
    shoulder_roll=zeros
    dy=zeros.copy()
    dx=zeros.copy()
    spine=chest=yaw=0
    if gait:
        dy=h*((-.155 if running else -.2 if low or climbing else -.075)+(.092 if running else .017)*np.cos(2*a-.4))
        spine=((2 if m.kind==HEDGE else 9) if running else 1.4)*np.sin(a)
        chest=(-7 if running else -.85)*np.sin(a)
        if running and m.kind==HEDGE:
            dy=.35*dy
        yaw=(2 if running else 4)*np.sin(a+.7)
        if name=='walk':
            stride_k,sway_roll,sway_yaw,bob=WALK.get(m.kind,(1.05,2.0,4.0,.017))
            dy=h*(-.062+bob*np.cos(2*a-.4))
            yaw=sway_yaw*np.sin(a+.7)
            roll=sway_roll*np.sin(a+.35)
            if m.kind==RACCOON:
                pelvis=pelvis-5
                spine=spine+8
                chest=chest-9
    elif inspect:
        dy=-h*(.12+.018*np.sin(2*a))
        spine=-4+1.4*np.sin(2*a)
        chest=-7
        if scratch:
            dx=13*np.sin(2*a)
    elif eat:
        dy=-h*(.14+.016*np.sin(3*a))
        spine=-4+1.3*np.sin(3*a)
        chest=-8
    elif rest or curl:
        dy=zeros-h+(m.depth*1.025 if rest else m.depth*1.11)
        spine=1 if rest else 12
        chest=-2 if rest else -51
        yaw=27 if rest else 0
    elif sit:
        dy=-.36*h+3*np.sin(a)
        spine=19
        chest=10
    elif jump:
        dy=-h*(.06+.085*(1-pulse_action))
        pelvis=7*np.cos(t*np.pi)
        spine=4*np.sin(a)
        chest=2*np.cos(t*np.pi)
    elif swim:
        dy=-h*.35+8*np.sin(2*a)
        spine=3
        yaw=4*np.sin(a)
    elif move:
        dy=-h*.13*pulse_action
        dx=(64 if name=='attack' else -38)*pulse_action
        spine=-4*pulse_action
        chest=(-6 if name=='attack' else 1)*pulse_action
        if warn:
            dx=-26+58*lunge
            if arched:
                dy=h*(-.045+.012*np.sin(3*a))
                pelvis=zeros+13+1.2*np.sin(2*a)
                spine=6-3*lunge
                chest=-29-5*lunge
            else:
                dy=-h*(.10+.05*lunge)
                pelvis=zeros-5-3*lunge
                spine=3-2*lunge
                chest=-4-3*lunge
            yaw=5*np.sin(a)
    else:
        dy=3.4*np.sin(2*a)-h*.036
        chest=.68*np.sin(2*a+.3)
        yaw=1.8*np.sin(a)
    if greet:
        dy=-h*(.045+.03*np.sin(np.pi*t)**2)+2.4*np.sin(4*a)
        spine=-2
        chest=-4*np.sin(np.pi*t)**2
        yaw=(5.5 if m.kind==DOG else 1.6)*np.sin((5 if m.kind==DOG else 1)*a)
    if upright:
        dy=-h*.33+3*np.sin(2*a)
        pelvis=44+1.8*np.sin(a)
        spine=14
        chest=-13 if not sit else -5
        yaw=0
    elif squirrel and running:
        dy=h*(-.042-.122*np.cos(2*a-1.17))
        spine=11*np.sin(a+.28)
        chest=-8*np.sin(a+.15)
    if m.kind in WOODLAND:
        if eat or inspect:
            dy-=h*({VULPES:.068,RACCOON:.024,BADGER:.006,CAT:.075,DOG:.120}[m.kind])
            spine-={VULPES:10,RACCOON:3,BADGER:0,CAT:9,DOG:13}[m.kind]
            chest-={VULPES:5,DOG:9,CAT:5}.get(m.kind,1)
        if name=='idle' and m.kind==VULPES:
            dy+=13
        if running:
            dy=h*(-.105-.097*np.cos(2*a-1.6))
            spine=FLEX[m.kind]*np.sin(a)
            chest=-.76*spine
    if settle:
        seat=m.depth*1.10
        lift=(.90*h-seat)/(m.bind['fore_upper_l'][0]-m.bind['root'][0])
        raised=np.clip(np.rad2deg(np.arcsin(np.clip(lift,0,.80))),25,52)
        dy=seat-h+1.6*np.sin(2*a)
        pelvis=zeros+raised
        spine=5+.8*np.sin(2*a)
        chest=-7
        yaw=1.6*np.sin(a)
        if m.kind==BADGER:
            dy=166-h+1.6*np.sin(2*a)
            pelvis=zeros+19
            spine=3+.6*np.sin(2*a)
    if seated_cat:
        dy=zeros+210-h
        pelvis=zeros+34
        spine=6+.55*np.sin(2*a)
        chest=-9
        yaw=.8*np.sin(a)
    if listening:
        lean=pulse(.34,.11)+.56*pulse(.76,.10)
        dx=23+16*lean
        dy=-19-5*lean+2.8*np.sin(2*a)
        spine=-2-1.8*lean
        chest=-1.2+.65*np.sin(2*a)
        shoulder_roll=-4-2*lean
        yaw=2.7*pulse(.28,.11)-2*pulse(.72,.11)
    if prowl:
        swing=.70 if low else 1.
        dy=h*((-.20 if low else -.092)+.017*np.cos(2*a-.40))
        hip_turn=3.8*swing*np.cos(a-.18)
        roll=4.6*swing*np.sin(a+1.21)
        yaw=-hip_turn+3.6*swing*np.cos(a+.66)
        shoulder_roll=-6.2*swing*np.cos(a-.35)
        spine=-1.4+1.3*np.sin(2*a+.35)
        chest=-1.8+1.1*np.sin(2*a-.45)
    if watch:
        hip_turn=2.8*(pulse(.35,.10)-pulse(.76,.10))
        yaw=4*(pulse(.29,.11)-pulse(.70,.11))-hip_turn
        shoulder_roll=3*(pulse(.27,.09)-pulse(.68,.09))
        spine=-1.8+1.4*pulse(.20,.13)
    if dead:
        dy=zeros+m.width-h
        spine=6
        chest=-5
        yaw=3
    if m.kind==RAT and not upright and not gait and not rest and not jump:
        yaw+=3.8*np.sin(3*a)
    if coil:
        bend=coiled(m,t,joint,pos,rotation)
    else:
        joint('root',pelvis,hip_turn,roll=-101 if dead else roll,shift=np.column_stack([dx,dy,zeros]))
        joint('spine',spine,yaw,-.45*roll,shift=[-82,23,0] if curl else None)
        chest_yaw=1.9*np.cos(a+1.18) if prowl else -.67*yaw
        joint('chest',chest,chest_yaw,shoulder_roll-(.55 if prowl else .75)*roll,shift=[-58,-18,0] if curl else None)
    for fore in [] if coil else [True,False]:
        for side,right in [('_r',1),('_l',0)]:
            upper,lower,paw=limb(fore,side)
            if dead:
                joint(upper,(-18 if fore else 27)+(10 if right else -7),roll=9 if right else -9)
                joint(lower,(51 if fore else -48)+(6 if right else -8))
                joint(paw,-42 if fore else 46)
                continue
            parent=m.parents[upper]
            start=pos[parent]+rotation[parent].apply(m.bind[upper]-m.bind[parent])
            u=m.bind[lower]-m.bind[upper]
            v=m.bind[paw]-m.bind[lower]
            l,r=np.linalg.norm(u[:2]),np.linalg.norm(v[:2])
            target=np.tile(m.bind[paw],(n,1))
            paw_angle=zeros.copy()
            if gait:
                duty=.285 if running else .68 if low or climbing else .61
                if running:
                    phase=(.52 if fore else 0)+right*(.028 if squirrel else .07 if m.kind==MARTEN else .14)
                else:
                    phase=(.24 if fore else 0)+right*.50
                if squirrel and running:
                    duty=.225
                p=((1-t if name=='climb_down' else t)+phase)%1
                swing=np.clip((p-duty)/(1-duty),0,1)
                f=np.clip((swing-.085)/.83,0,1)
                advance=f**3*(10-15*f+6*f*f)
                stride=h*((2.25 if m.kind==HEDGE else 3.05) if running else .69 if low or climbing else WALK.get(m.kind,(1.05,))[0])
                if squirrel and running:
                    stride=h*3.76
                if m.kind in WOODLAND and running:
                    stride=h*SPRINT[m.kind]
                target[:,0]+=stride*(.5*duty-p+advance)
                arc=np.sin(np.pi*swing)**1.55
                target[:,1]+=h*arc*(.37 if running else .205 if climbing else .16)
                paw_angle=-31*np.sin(2*np.pi*swing)*arc
            if jump:
                keys=[0,.19,.44,.68,.9,1]
                reach=[.12,.62,.88,.79,.57,.32] if fore else [-.27,-.94,-.89,-.61,-.21,.11]
                tuck=[.18,.44,.45,.22,.045,.018] if fore else [.03,.26,.35,.39,.34,.22]
                extension=PchipInterpolator(keys,reach)(t)
                target[:,0]=start[:,0]+h*(extension+.048*(2*right-1)*pulse_action)
                target[:,1]+=h*PchipInterpolator(keys,tuck)(t)
                paw_angle=PchipInterpolator(keys,[-32,-35,-20,-12,0,0] if fore else [-48,-87,-92,-62,-31,-10])(t)
            if swim:
                move_leg=np.sin(a+right*np.pi+fore*1.6)
                target[:,0]+=h*.33*move_leg
                target[:,1]+=h*(.17+.27*np.sin(a+right*np.pi)**2)
                paw_angle=26*move_leg
            if scratch and fore:
                cycle=a+right*np.pi
                target[:,0]+=h*(.21+.46*np.cos(cycle))
                target[:,1]+=h*.28*np.maximum(0,-np.sin(cycle))**1.6
                paw_angle=18*np.maximum(0,-np.sin(cycle))
            if upright:
                if fore:
                    nibble=np.sin(9*a)
                    if name=='groom':
                        swipe=.5+.5*np.sin(3*a+right*np.pi)
                        target[:,0]=start[:,0]+114+38*swipe
                        target[:,1]=start[:,1]-120+124*swipe
                        paw_angle=60+19*swipe
                    else:
                        target[:,0]=start[:,0]+(148+3*nibble if eat else 134)
                        target[:,1]=start[:,1]+(-87+4*nibble if eat else -151+6*np.sin(a))
                        if eat and hasattr(m,'spec'):
                            hang=rotation['chest']*Rotation.from_euler('z',-46,degrees=True)
                            face=hang*Rotation.from_euler('z',-33,degrees=True)
                            jaw=pos['chest']+rotation['chest'].apply(m.bind['neck']-m.bind['chest'])+hang.apply(m.bind['head']-m.bind['neck'])+face.apply(m.bind['mouth']-m.bind['head'])
                            target[:,0]=jaw[:,0]+20+3*nibble
                            target[:,1]=jaw[:,1]-26+4*nibble
                        paw_angle=53+6*nibble if eat else -38
                else:
                    target[:,0]+=132
            elif settle:
                if planted:
                    target[:,0]=151 if fore else -128
                elif fore:
                    target[:,0]=start[:,0]+h*.02
                else:
                    target[:,0]=start[:,0]+h*.42
            elif sit:
                if fore:
                    target[:,0]-=30
                    target[:,1]+=h*.18
                else:
                    target[:,0]+=75
            if rest or curl:
                target[:,0]+=(175 if fore else 14) if rest else (-85 if fore else 110)
                target[:,1]+=h*(.48 if curl else .04)
            if warn and arched:
                target[:,0]+=-.10*h if fore else .13*h
            if warn and fore and not arched and right:
                target[:,1]+=h*.10*np.maximum(0,np.sin(5*a))*(1-np.minimum(1,lunge))
            if name=='attack' and fore:
                target[:,0]+=165*pulse_action
                target[:,1]+=h*.21*pulse_action
            if listening:
                target[:,0]=(86 if right else 180) if fore else (-401 if right else -334)
            if seated_cat:
                if fore:
                    target[:,0]=106 if right else 90
                else:
                    v=m.bind['hock'+side]-m.bind[lower]
                    r=np.linalg.norm(v[:2])
                    target[:,0]=-307 if right else -289
                    target[:,1]=26
            delta=target-start
            xy=delta[:,:2]
            if planted:
                lateral=u[2]+v[2]
                flat=-np.sqrt(np.maximum(0,delta[:,1]**2+delta[:,2]**2-lateral**2))
                tilt=np.arctan2(flat*delta[:,2]-lateral*delta[:,1],flat*delta[:,1]+lateral*delta[:,2])
                plane=Rotation.from_euler('x',tilt[:,None])
                xy=np.column_stack([delta[:,0],flat])
            distance=np.clip(np.linalg.norm(xy,axis=1),abs(l-r)+.1,l+r-.1)
            phi=np.arctan2(xy[:,1],xy[:,0])
            flex=np.arccos(np.clip((l*l+distance**2-r*r)/(2*l*distance),-1,1))
            angle=phi+(-flex if fore else flex)
            knee=np.column_stack([np.cos(angle),np.sin(angle)])*l
            shin=unit(xy)*distance[:,None]-knee
            upper_angle=np.rad2deg(angle-np.arctan2(u[1],u[0]))
            lower_angle=np.rad2deg(np.arctan2(shin[:,1],shin[:,0])-np.arctan2(v[1],v[0]))
            if planted:
                for bone,theta in ((upper,upper_angle),(lower,lower_angle)):
                    joint(bone,rotvec=(plane*Rotation.from_euler('z',theta[:,None],degrees=True)).as_rotvec(),absolute=True)
                if seated_cat and not fore:
                    hock='hock'+side
                    metatarsal=m.bind[paw]-m.bind[hock]
                    angle=np.arcsin((m.bind[paw][1]-target[:,1])/np.linalg.norm(metatarsal[:2]))
                    joint(hock,np.rad2deg(angle-np.arctan2(metatarsal[1],metatarsal[0])),absolute=True)
                    offset=rotation[lower].inv().apply(rotation[hock].apply(metatarsal))-metatarsal
                    joint(paw,shift=offset,absolute=True)
                else:
                    joint(paw,paw_angle,absolute=True)
                continue
            joint(upper,upper_angle,absolute=True)
            inward=(1 if right else -1) if upright and fore else 0
            joint(lower,lower_angle,roll=inward*((30 if m.kind==RED else 34) if eat else 13),absolute=True)
            joint(paw,paw_angle,yaw=inward*20,absolute=True)
    if gait:
        neck=1.6*np.sin(a-.4)
        turn=1.9*np.sin(a+.25)
        pitch=(-6 if low else 0)+1.7*np.sin(a*2-.85)
        if prowl:
            neck=-10+1.4*np.sin(2*a+1.3)
            turn=6.4*np.cos(a+1.87)
            pitch=(-12 if low else -8)+1.7*np.sin(2*a+2.8)
    elif inspect:
        neck=-20
        turn=(19 if name=='sniff' else 4)*np.sin(a)
        pitch=-19+3*np.sin(5*a)
    elif eat:
        neck=-31+4*np.sin(3*a)
        turn=5*np.sin(a)
        pitch=-25+4*np.sin(6*a)
    elif rest or curl:
        neck=-8 if rest else -62
        turn=zeros+42 if rest else 0
        pitch=-5 if rest else -95
    elif settle:
        carried=pelvis+spine+chest
        neck=-.48*carried+3*pulse(.30,.10)
        pitch=-.52*carried-2+4*np.sin(a)-6*pulse(.74,.08)
        turn=24*pulse(.26,.13)-20*pulse(.68,.13)
    elif sit:
        neck=-16
        pitch=-12+4*np.sin(a)
        turn=16*np.sin(a)
    elif jump:
        neck=-pelvis*.73
        pitch=-5+6*np.cos(np.pi*t)
        turn=0
    elif swim:
        neck=7
        pitch=5*np.sin(a)
        turn=0
    elif warn:
        neck=(-4 if arched else 5 if m.kind==DOG else -9)+(15 if m.kind==DOG else 9)*lunge
        pitch=(12 if arched else 2)-(4 if m.kind==DOG else 7)*lunge+1.6*np.sin(7*a)
        turn=6*np.sin(a)
    elif move:
        neck=5*pulse_action
        pitch=-14*pulse_action
        turn=7*np.sin(a)
    elif greet:
        rise=np.sin(np.pi*t)**2
        neck=6-20*rise
        pitch=2+15*rise+2.2*np.sin(6*a)
        turn=9*np.sin(a)
    else:
        neck=2*np.sin(a)+4*pulse(.57,.10)
        turn=21*pulse(.23,.102)-16*pulse(.64,.12)
        pitch=-3+6*pulse(.20,.10)-11*pulse(.80,.065)+1.6*np.sin(a*3)
        if watch:
            neck-=7
            pitch-=4
    if seated_cat:
        neck=-13+1.5*pulse(.27,.14)
        pitch=-25+2*np.sin(a)-4*pulse(.73,.12)
        turn=15*pulse(.28,.17)-12*pulse(.69,.16)
    if listening:
        neck=-9-4*lean
        turn=-6+23*pulse(.22,.095)-10*pulse(.64,.085)
        pitch=6+2.8*lean-4*pulse(.60,.12)
    if dead:
        neck=-12
        pitch=-8
        turn=-17
    if upright:
        neck=-46 if eat else -34
        pitch=-33+3*np.sin(9*a) if eat else -17+6*np.sin(2*a)
        turn=3*np.sin(a) if eat else 26*np.sin(a)
        if name=='groom':
            neck=-43
            pitch=-31+7*np.sin(3*a)
            turn=12*np.sin(3*a)
    elif (eat or rest or inspect) and not (coil and m.kind==RACCOON):
        pivot=pos['chest']+rotation['chest'].apply(m.bind['neck']-m.bind['chest'])
        jaw=np.array([500,m.hy-m.brow*.54,0])-m.bind['head']
        target=m.brow*.26+3*np.sin(6*a) if eat else m.brow*.63
        if inspect:
            target=m.brow*.27+dict(sniff=21+12*np.sin(4*a),drink=3+3*np.sin(6*a),dig=47+13*np.sin(2*a))[name]
        if coil:
            turn=zeros+bend[2]+bend[3]
            pitch=-2+.6*np.sin(2*a)
        if m.kind in WOODLAND:
            target-=({VULPES:19,RACCOON:22,BADGER:9,CAT:10,DOG:10}[m.kind] if eat or inspect else 30)
            if m.kind in (VULPES,CAT,DOG) and not rest:
                pitch=(-13 if m.kind==DOG else 4)+3*np.sin(6*a)
        lo,hi=zeros-(49 if m.kind==VULPES else 68 if m.kind==DOG else 62),zeros+(34 if coil else 15)
        for _ in range(12):
            neck=(lo+hi)*.5
            axis=rotation['chest']*Rotation.from_euler('yz',np.column_stack([.38*turn,neck]),degrees=True)
            tip=pivot+axis.apply(m.bind['head']-m.bind['neck']+Rotation.from_euler('yz',np.column_stack([.62*turn,pitch+zeros]),degrees=True).apply(jaw))
            lo,hi=np.where(tip[:,1]<target,neck,lo),np.where(tip[:,1]<target,hi,neck)
    if coil and m.kind==RACCOON:
        for bone,bow,bearing in [('neck',-52,-60),('head',-9,-119)]:
            arc=Rotation.from_euler('y',bearing,degrees=True)*Rotation.from_euler('z',(bow+.5*np.sin(2*a))[:,None],degrees=True)
            joint(bone,rotvec=arc.as_rotvec(),absolute=True)
    else:
        joint('neck',neck,.38*turn,shift=[-15,-27,0] if curl else None)
        joint('head',pitch,.62*turn,-.18*turn)
    if coil:
        m.sunk=body_floor(m,pos,rotation)
    chew=(.5-.5*np.cos(a*5)) if eat else .9+1.5*np.minimum(1,lunge) if warn else pulse_action if move else 0
    if greet and m.kind==DOG:
        chew=1.1+.5*np.sin(8*a)
    if name=='drink':
        chew=.36-.36*np.cos(6*a)
    joint('mouth',-24 if dead else -9*chew)
    for side,sign in [('_l',-1),('_r',1)]:
        alert=name in ('idle','sit','sniff','eat','groom','greet')
        phase=.28+sign*.15
        twitch=pulse(phase,.083/duration)-.48*pulse(phase+.135/duration,.095/duration) if alert else zeros
        listen=sign*15*pulse(.58+sign*.14,.13) if alert else zeros
        fold=-37 if curl else -34-4*lunge if warn else -23*pulse_action if move else -18 if running else -11 if rest else 0
        sway=3.1*np.sin(a-.42) if running else 1.6*np.sin(2*a-.67) if gait else zeros
        if listening:
            cue=pulse(.13+.024*sign,.061)+.75*pulse(.55-.026*sign,.068)
            fold=-8-5*sign-6*cue
            listen=sign*(6+17*cue)
        joint('ear'+side,fold+sway-6*twitch,-.45*turn+sign*18*twitch+listen,sign*(6*twitch-.24*sway))
    sensing=name in ('sniff','idle','walk','dig','eat')
    cycles=max(1,round(duration*(7.2 if m.kind==RAT else 4.3)))
    envelope=.6+.4*np.cos(3*a)
    breath=np.sin(cycles*a+.45*np.sin(2*a))*envelope if sensing else zeros
    if m.kind not in BARE_TAIL+WOODLAND:
        breath*=.64
    forward=11 if name=='sniff' else -16 if running or rest or dead else 0
    joint('nose',shift=np.column_stack([breath*1.3,breath*2.8,zeros]))
    for sign,side in [(-1,'_l'),(1,'_r')]:
        sweep=forward+breath*(19 if m.kind==RAT else 7)
        joint('whiskers'+side,breath*2,sign*sweep,-sign*breath*3)
    closure=zeros
    if rest or curl:
        closure=zeros+1
    elif name in ('idle','sit','eat','groom','hit'):
        phase=dict(idle=.72,sit=.36,eat=.62,groom=.41,hit=.17)[name]
        delta=(t-phase)*duration
        closure=np.exp(-(np.maximum(abs(delta)-.025,0)/np.where(delta<0,.038,.074))**2)
        closure[[0,-1]]=0
    if seated_cat:
        closure=.24+.76*pulse(.36,.052)+.09*pulse(.74,.12)
    for lid,axis in m.lids.items():
        joint(lid,rotvec=closure[:,None]*axis)
    for i,k in enumerate(m.tail_bones):
        if seated_cat:
            parent=m.parents[k]
            base=pos[parent]+rotation[parent].apply(m.bind[k]-m.bind[parent])
            end=m.tail_path[-1,:3] if i==2 else m.bind[m.tail_bones[i+1]]
            span=end-m.bind[k]
            length=np.linalg.norm(span)
            drop=np.arcsin((base[:,1]-(43,39,25)[i])/length)
            bearing=np.deg2rad((73,167,195)[i]+(5*pulse(.68,.12) if i==2 else zeros))
            straighten=Rotation.from_euler('y',-np.arctan2(span[2],-span[0]))
            level=Rotation.from_euler('z',-np.arcsin(-span[1]/length))
            curve=Rotation.from_euler('zy',np.column_stack([drop,bearing]))
            joint(k,rotvec=(curve*level*straighten).as_rotvec(),absolute=True)
            continue
        if listening:
            focus=pulse(.33+.045*i,.11)+.55*pulse(.75+.04*i,.085)
            joint(k,(-12,-7,1)[i]-3*focus,(12,7,4)[i]+(2+2*i)*np.sin(a-i*.46))
            continue
        if m.kind in BARE_TAIL:
            parent=m.parents[k]
            base=pos[parent]+rotation[parent].apply(m.bind[k]-m.bind[parent])
            span=m.tail_path[i*7,0]-m.tail_path[(i+1)*7,0]
            floor=[39,30,26,22,20,17,15,11][i]
            if m.kind==RAT:
                floor*=.82
            sag=np.maximum(0,base[:,1]-floor)
            pitch=0. if swim else np.rad2deg(np.arcsin(np.clip(sag/span*[.235,.385,.555,.75,1,1,1,1][i],0,.77)))
            if jump:
                pitch=6+4*np.cos(a-i*.42)
            if climbing:
                pitch=7*np.sin(a-i*.46)
            sway=(13 if gait else 7)*np.sin(a-i*.68)
            if rest or dead:
                sway=0
            turn=([0,3,10,24,44,64,80,97] if rest or dead else [0,4,8,14,18,9,-11,-31])[i]
            joint(k,pitch,turn+sway,absolute=True)
            continue
        wave=a-i*.8
        tail_swing=4.8*np.sin(wave) if not rest else 0
        lift=(2.8 if running else 1.7)*np.sin(wave*2)
        if squirrel:
            step=getattr(m,'tail_step',4)
            delta=m.tail_path[step*i+step,:3]-m.tail_path[step*i,:3]
            bind_angle=np.rad2deg(np.arctan2(delta[1],delta[0]))
            phase=a-.42*i
            delay=i/6
            angle=[160,131,101,73,43,14,-10][i]
            wag=5*np.sin(phase)
            if running or climbing or swim:
                angle=[164,156,163,176,184,188,181][i]
                angle+=(4+5*delay)*np.sin(phase+.64)
                wag=4*np.sin(phase)
            elif jump:
                extension=np.maximum(np.sin(np.pi*t),0)**.8
                angle+=(np.array([171,160,154,158,168,177,192])[i]-angle)*extension
                angle+=13*np.cos(t*np.pi-.26*i)
                wag=6*np.sin(phase)
            elif rest:
                angle=[156,105,48,12,-5,-12,-23][i]
                wag=6+2*np.sin(a)
            elif upright:
                angle=[161,142,113,78,54,35,17][i]+3*np.sin(phase)
                wag=8*np.sin(a-.32*i)
            elif gait:
                angle=[157,136,121,101,76,50,22][i]+(3+4*delay)*np.sin(phase)
                wag=(6+6*delay)*np.sin(phase+.7)
            else:
                angle+=3*np.sin(phase)+delay*(23*pulse(.34+.025*i,.045)-14*pulse(.42+.025*i,.064))
                wag+=delay*21*pulse(.46+.025*i,.085)
            joint(k,angle-bind_angle,roll=wag,absolute=True)
            continue
        if m.kind in WOODLAND:
            lift*=.64
            if prowl:
                tail_swing=(4.6,2.8,1.5)[i]*np.cos(a-.97-.54*i)
                lift+=2.7*np.sin(2*a-1.24-.75*i)
            elif m.kind==BADGER and (sit or name=='idle'):
                tail_swing=(4.2,3.,1.5)[i]*(pulse(.34+.035*i,.10)-pulse(.76+.035*i,.09))
            if i==0 and not coil:
                lift-=pelvis
                if m.kind==BADGER and sit:
                    lift-=17
                elif not prowl:
                    lift-=np.rad2deg(np.arcsin(np.clip((-dy-12)/({VULPES:665,RACCOON:480,BADGER:218,CAT:690,DOG:980}[m.kind]),0,.75)))
                if jump:
                    lift-=14*pulse_action
            if sit and m.kind!=BADGER:
                lift+=(-4,5,4)[i]+0
                tail_swing=(26,38,46)[i]+4*np.sin(wave)
            if warn and m.kind!=BADGER:
                lift-=(({CAT:74,DOG:52}.get(m.kind,26)),-9,-6)[i]
                tail_swing=7*np.sin(2*wave)
            if greet:
                lift-={CAT:(68,-20,-14),DOG:(54,-14,-10)}.get(m.kind,(14,0,0))[i]
                tail_swing=({DOG:30,CAT:7}.get(m.kind,11))*np.sin((5 if m.kind==DOG else 2)*a-.7*i)
        if coil:
            sweep={RACCOON:(62,56,44),BADGER:(-30,-20,-12)}.get(m.kind,(-60,-54,-46))
            drape(m,joint,pos,rotation,i,sweep[i])
            continue
        if i==0 and m.kind in (BRUSH,RING,MARTEN):
            lift-=np.rad2deg(np.arcsin(np.clip((-dy-(5 if m.kind==MARTEN else 42))/520,0,.6)))
        if name=='spray':
            lift-=13*pulse_action
        if m.kind==HEDGE:
            lift=tail_swing=0
        joint(k,lift,tail_swing)
    ground(m,m.doc['animations'][-1],pos,rotation,name)


def ground(m,clip,pos,rot,name):
    if name in ('jump','swim'):
        return
    root=next(c for c in clip['channels'] if c['target']==dict(node=0,path='translation'))
    accessor=clip['samplers'][root['sampler']]['output']
    bottom=np.full(len(pos['root']),np.inf)
    if name=='sleep' and m.kind in COILED:
        bottom=np.full(len(pos['root']),m.sunk)
    for k in m.names:
        if name not in ('sleep','curl','play_dead') and not k.startswith(('fore_paw','hind_foot')):
            continue
        if name=='sleep' and m.kind in COILED:
            break
        if k.startswith('tail'):
            continue
        idx=[i for i,w in enumerate(m.fur.w) if w.get(k,0)>.85]
        if not idx:
            continue
        p=np.array(m.fur.p)[idx]-m.bind[k]
        height=rot[k].as_matrix()[:,1,:]@p.T+pos[k][:,1,None]
        bottom=np.minimum(bottom,height.min(axis=1))
    delta=np.frombuffer(m.parts[m.doc['accessors'][accessor]['bufferView']],dtype='<f4').reshape(-1,3).copy()
    if name=='run':
        bottom=np.minimum(bottom,0)
    delta[:,1]+=(.4-bottom)*m.scale
    m.replace(accessor,delta)


def build(kind,out):
    m=Mammal(kind)
    if kind in SPECS:
        sculpted(m)
    else:
        if kind in SQUIRRELS:
            squirrel_body(m)
        else:
            torso(m)
        legs(m)
        tail(m)
        if kind in WOODLAND:
            predator_head(m)
        else:
            face(m)
    m.bind_skin()
    m.finish()
    clips=dict(idle=4.6,walk=.65,run=.34,crouch=.84,climb=.67,climb_down=.75,eat=2.55,sit=4.1,
               sleep=5.2,jump=.77,swim=.76,warn=1.9,attack=.62,hit=.65,greet=2.4)
    clips.update(sniff=1.72,drink=1.64,dig=.49)
    if kind==OPOSSUM:
        clips['play_dead']=3.6
    if kind in SQUIRRELS or kind==RAT:
        clips['groom']=2.35
    if kind==SKUNK:
        clips['spray']=1.72
    if kind==HEDGE:
        clips['curl']=1.63
    for name,duration in clips.items():
        animate(m,name,duration)
    m.save(out/(kind+'.glb'))
    print(kind,len(m.fur.f)+len(m.gloss.f)+len(m.leather.f))


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('species',nargs='*')
    parser.add_argument('--out',type=Path,default=ROOT/'assets'/'models'/'figures')
    args=parser.parse_args()
    args.out.mkdir(exist_ok=True,parents=True)
    for species in args.species or PROFILES:
        build(species,args.out)
