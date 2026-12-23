import json
import sys
from pathlib import Path

import bpy
import numpy as np
import openvdb

sys.path.insert(0, str(Path(__file__).resolve().parent))
import coats
import plumes
from sculpt_math import curve


def unit(v):
    return v/np.maximum(np.linalg.norm(v,axis=-1,keepdims=True),1e-9)


def ramp(x,a,b):
    t=np.clip((x-a)/(b-a),0,1)
    return t*t*(3-2*t)


class Loft:
    def __init__(self,rows,tag,bones,k=20,power=2.1,mid=.5):
        rows=np.array(sorted(rows),float)
        self.x,self.top,self.bottom,self.half=rows.T
        self.tag,self.bones,self.k,self.power,self.mid=tag,bones,k,power,mid

    def dist(self,p):
        x,y,z=p[:,0],p[:,1],np.abs(p[:,2])
        top,bottom,half=[curve(self.x,v,x) for v in (self.top,self.bottom,self.half)]
        cy=bottom+(top-bottom)*self.mid
        ry=np.where(y>cy,top-cy,cy-bottom)
        e=((np.abs(y-cy)/ry)**self.power+(z/half)**self.power)**(1/self.power)
        d=(e-1)*np.minimum(ry,half)
        beyond=np.maximum(np.maximum(self.x[0]-x,x-self.x[-1]),0)
        return np.where(beyond>0,np.hypot(np.maximum(d,0),beyond)+np.minimum(d,0)*0,d)


class Cone:
    def __init__(self,a,b,ra,rb,tag,bones,k=14,flat=1.,paired=True):
        self.paired=paired
        self.a,self.b=np.array(a,float),np.array(b,float)
        self.ra,self.rb,self.tag,self.bones,self.k,self.flat=ra,rb,tag,bones,k,flat

    def dist(self,p):
        q=p.copy()
        if self.paired:
            q[:,2]=np.abs(q[:,2])
        s=np.array([1,1,1/self.flat])
        a,b=self.a*s,self.b*s
        q=q*s
        ab=b-a
        t=np.clip(((q-a)@ab)/max(ab@ab,1e-9),0,1)
        r=self.ra+(self.rb-self.ra)*(t*t*(3-2*t)*.35+t*.65)
        return np.linalg.norm(q-a-t[:,None]*ab,axis=1)-r


class Blob:
    def __init__(self,c,r,tag,bones,k=14,tilt=0.):
        self.c,self.r=np.array(c,float),np.array(r,float)
        self.tag,self.bones,self.k,self.tilt=tag,bones,k,np.deg2rad(tilt)

    def dist(self,p):
        q=p.copy()
        q[:,2]=np.abs(q[:,2])
        q=q-self.c
        c,s=np.cos(self.tilt),np.sin(self.tilt)
        q=np.stack([c*q[:,0]+s*q[:,1],-s*q[:,0]+c*q[:,1],q[:,2]],1)
        n=np.linalg.norm(q/self.r,axis=1)
        g=np.linalg.norm(q/self.r**2,axis=1)
        return n*(n-1)/np.maximum(g,1e-6)


def soft_min(a,b,k):
    h=np.clip(.5+.5*(b-a)/k,0,1)
    return b+(a-b)*h-k*h*(1-h)


class Body:
    def __init__(self,spec):
        self.s=spec
        self.parts=[]
        self.cuts=[]
        self.relief=[]
        (hatch if 'bird' in spec else build)(self,spec)

    def field(self,p):
        out=None
        for part in self.parts:
            d=part.dist(p)
            out=d if out is None else soft_min(out,d,part.k)
        for part in self.cuts:
            d=-part.dist(p)
            h=np.clip(.5-.5*(out-d)/part.k,0,1)
            out=out+(d-out)*h+part.k*h*(1-h)
        for bump in self.relief:
            out=out+bump(p)
        return out

    def normal(self,p,e=1.5):
        g=np.stack([self.field(p+o)-self.field(p-o) for o in np.eye(3)*e],1)
        return unit(g)

    def shares(self,p):
        tags={}
        for part in self.parts:
            tags[part.tag]=tags.get(part.tag,0)+np.exp(-np.maximum(part.dist(p),-20)/11)
        total=sum(tags.values())+1e-12
        return {k:v/total for k,v in tags.items()}

    def weights(self,p,names):
        w=np.zeros((len(p),len(names)))
        limb=np.clip(sum((v for k,v in self.shares(p).items() if k in ('fore','fore_low','hind','hind_low','paw')),np.zeros(len(p)))*1.6,0,1) if 'hip' in self.s else 0
        right=p[:,2]>=0
        for part in self.parts:
            heat=np.exp(-np.maximum(part.dist(p),-22)/13)
            for bone,share in part.bones(p).items():
                for side,mask in (('_l',~right),('_r',right)):
                    if bone.endswith('*'):
                        w[:,names.index(bone[:-1]+side)]+=heat*share*mask
                    elif side=='_l':
                        w[:,names.index(bone)]+=heat*share
        if 'hip' in self.s:
            hold=1-limb*(1-ramp(p[:,1],.52*self.s['hip'],.86*self.s['hip']))
            for bone in ('root','spine','chest'):
                w[:,names.index(bone)]*=hold
        order=np.argsort(-w,axis=1)[:,:4]
        v=np.take_along_axis(w,order,1)
        v[v<.02*v[:,:1]]=0
        v/=v.sum(1,keepdims=True)
        return order,v


def chain(names,knots):
    def at(p):
        u=np.interp(p[:,0],knots,np.arange(len(names)))
        i=np.minimum(u.astype(int),len(names)-2)
        f=u-i
        f=f*f*(3-2*f)
        out={}
        for j,n in enumerate(names):
            out[n]=np.where(i==j,1-f,0)+np.where(i==j-1,f,0)
        return out
    return at


def only(*names):
    return lambda p:{n:np.ones(len(p))/len(names) for n in names}


def along(a,b,first,second,start=.8,stop=1.,paired=True):
    a,b=np.array(a,float),np.array(b,float)
    def at(p):
        q=p.copy()
        if paired:
            q[:,2]=np.abs(q[:,2])
        t=np.clip(((q-a)@(b-a))/((b-a)@(b-a)),0,1)
        s=.5*ramp(t,start,stop)
        return {first:1-s,second:s}
    return at


def paw(body,centre,bone,s,fore):
    x,y,z=centre
    w,l,h=s['paw']
    toes=s['toes_fore' if fore else 'toes_hind']
    body.parts.append(Blob([x+l*.22,h*.98,z],[l*.62,h*1.02,w*.92],'paw',only(bone),9))
    for i in range(toes):
        u=i-(toes-1)/2
        reach=l*(s.get('toe_reach',1.)-.055*u*u)
        body.parts.append(Blob([x+reach*.80,h*.62,z+u*w*(1.62/toes)],[l*.36,h*.62,w*1.02/toes],'paw',only(bone),3.2))


def build(b,s):
    spine=chain(['root','spine','chest','neck','head'],s['spine_knots'])
    b.parts.append(Loft(s['torso'],'torso',spine,30,2.15,s.get('torso_mid',.5)))
    neck=s['neck']
    neck_bones=chain(['chest','neck','head'],s['neck_knots'])
    for (x0,y0,r0),(x1,y1,r1) in zip(neck,neck[1:]):
        b.parts.append(Cone([x0,y0,0],[x1,y1,0],r0,r1,'neck',neck_bones,s.get('neck_k',34),s.get('neck_flat',.88)))
    f=s['fore']
    shoulder,elbow,wrist,toe=[np.array(f[k],float) for k in ('shoulder','elbow','wrist','foot')]
    r=f['r']
    sx,sy,sz=f['scapula']
    b.parts.append(Blob([sx,sy,sz],f['scapula_r'],'shoulder',only('chest','chest','fore_upper*'),30,f.get('scapula_tilt',-22)))
    b.parts.append(Cone(shoulder,elbow,r[0],r[1],'fore',along(shoulder,elbow,'fore_upper*','fore_lower*',.72,1.),24))
    b.parts.append(Cone(elbow,wrist,r[1]*.92,r[2],'fore_low',along(elbow,wrist,'fore_lower*','fore_paw*',.80,1.),12))
    b.parts.append(Cone(wrist,toe,r[2],r[3],'fore_low',along(wrist,toe,'fore_lower*','fore_paw*',.2,.9),8))
    paw(b,toe,'fore_paw*',s,True)
    h=s['hind']
    hip,knee,hock,toe=[np.array(h[k],float) for k in ('hip','knee','hock','foot')]
    r=h['r']
    b.parts.append(Blob(h['haunch'],h['haunch_r'],'haunch',only('root','hind_thigh*'),32,h.get('haunch_tilt',18)))
    b.parts.append(Cone(hip,knee,r[0],r[1],'hind',along(hip,knee,'hind_thigh*','hind_shin*',.74,1.),26))
    calf=knee+(hock-knee)*.30
    b.parts.append(Cone(knee,calf,r[1]*.92,r[1]*.80,'hind',only('hind_shin*'),16))
    b.parts.append(Cone(calf,hock,r[1]*.80,r[2],'hind_low',only('hind_shin*'),12))
    b.parts.append(Cone(hock,toe,r[2]*1.02,r[3],'hind_low',along(hock,toe,'hind_shin*','hind_foot*',.62,1.),7))
    paw(b,toe,'hind_foot*',s,False)
    path=np.array(s['tail'],float)
    bones=s['tail_bones']
    for i in range(len(path)-1):
        u=i/(len(path)-1)*len(bones)
        name=bones[min(int(u),len(bones)-1)]
        after=bones[min(int(u)+1,len(bones)-1)]
        first=only('root',name) if i==0 else along(path[i,:3],path[i+1,:3],name,after,.5,1.,False) if name!=after else only(name)
        b.parts.append(Cone(path[i,:3],path[i+1,:3],path[i,3],path[i+1,3],'tail',first,26 if i==0 else 14,paired=False))
    head=chain(['neck','head'],s['head_knots'])
    b.parts.append(Loft(s['head'],'head',head,s.get('head_k',22),s.get('head_power',2.25),s.get('head_mid',.46)))
    for blob in s.get('head_blobs',[]):
        b.parts.append(Blob(blob[0],blob[1],'head',head,blob[2],blob[3] if len(blob)>3 else 0))
    for blob in s.get('body_blobs',[]):
        b.parts.append(Blob(blob[0],blob[1],'torso',spine,blob[2],blob[3] if len(blob)>3 else 0))
    e=s['eye']
    cx,cy,cz=e['at']
    b.cuts.append(Blob([cx+e['r']*.30,cy,cz+e['r']*.46],[e['r']*1.36,e['r']*1.10,e['r']*1.0],'cut',only('head'),7,e.get('tilt',12)))
    m=s['mouth']
    mx,my=np.array(m['line'],float).T
    order=np.argsort(mx)
    mx,my=mx[order],my[order]
    def lips(p):
        line=curve(mx,my,p[:,0])
        across=np.exp(-((p[:,1]-line)/m.get('soft',2.3))**2)
        within=ramp(p[:,0],mx[0]-3,mx[0]+14)*(1-ramp(p[:,0],mx[-1]-3,mx[-1]+6))
        return m.get('depth',4.2)*across*within
    b.relief.append(lips)
    def philtrum(p):
        front=ramp(p[:,0],mx[-1]-22,mx[-1]-4)
        return 1.8*front*np.exp(-(p[:,2]/2.1)**2)*(p[:,1]>curve(mx,my,p[:,0]))
    b.relief.append(philtrum)
    b.mouth=(mx,my)


def hatch(b,s):
    rows=s['rows']
    count=len(rows)-1
    def tie(p):
        centres=np.array([row[:2] for row in rows])
        order=np.linspace(0,10,len(rows))
        near=np.exp(-((p[:,None,:2]-centres[None])**2).sum(2)/(2*46.**2))+1e-12
        q=(near@order)/near.sum(1)
        neck=np.clip((q-4)/2,0,1)
        head=np.clip((q-5.75)/1.55,0,1)
        return {'root':1-neck,'neck':neck-head,'head':head}
    for i in range(count):
        x0,y0,r0,w0=rows[i]
        x1,y1,r1,w1=rows[i+1]
        q=10*(i+.5)/count
        tag='torso' if q<4.1 else 'neck' if q<6 else 'head'
        b.parts.append(Cone([x0,y0,0],[x1,y1,0],max(r0-6,3),max(r1-6,3),tag,tie,26 if tag=='torso' else 9,np.clip((w0+w1)/max(r0+r1,1),.55,1.5)))


def surface(body,lo,hi,step,keep):
    axes=[np.arange(l,h+step,step) for l,h in zip(lo,hi)]
    shape=[len(a) for a in axes]
    out=np.zeros(shape,np.float32)
    yz=np.stack(np.meshgrid(axes[1],axes[2],indexing='ij'),-1).reshape(-1,2)
    for i in range(0,shape[0],12):
        xs=axes[0][i:i+12]
        p=np.concatenate([np.column_stack([np.full(len(yz),x),yz]) for x in xs])
        out[i:i+12]=body.field(p).reshape(len(xs),shape[1],shape[2])
    grid=openvdb.FloatGrid(1e3)
    grid.copyFromArray(np.clip(out,-4*step,4*step),tolerance=0)
    points,quads=grid.convertToQuads(0.)
    points=points*step+np.array(lo,float)
    centre=points[quads].mean(1)
    quads=quads[keep(centre)]
    used,back=np.unique(quads,return_inverse=True)
    return points[used],back.reshape(-1,4)


def reduce(points,quads,ratio,name):
    mesh=bpy.data.meshes.new(name)
    mesh.from_pydata(points.tolist(),[],quads.tolist())
    mesh.update()
    obj=bpy.data.objects.new(name,mesh)
    bpy.context.collection.objects.link(obj)
    bpy.context.view_layer.objects.active=obj
    relax=obj.modifiers.new('relax','LAPLACIANSMOOTH')
    relax.iterations=1
    relax.lambda_factor=.12
    relax.use_volume_preserve=True
    slim=obj.modifiers.new('slim','DECIMATE')
    slim.ratio=ratio
    slim.use_symmetry=True
    slim.symmetry_axis='Z'
    done=obj.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    done.calc_loop_triangles()
    p=np.array([v.co[:] for v in done.vertices])
    f=np.array([t.vertices[:] for t in done.loop_triangles])
    return p,f


def settle(body,p,rounds=3):
    for _ in range(rounds):
        p=p-body.normal(p)*np.clip(body.field(p),-6,6)[:,None]*.9
    return p


def outward(p,f,n):
    a,b,c=p[f].transpose(1,0,2)
    flip=(np.cross(b-a,c-a)*n[f].mean(1)).sum(1)<0
    f[flip]=f[flip][:,::-1]
    return f


def openness(body,p,n):
    shade=np.zeros(len(p))
    for reach,share in ((10,.25),(28,.35),(70,.40)):
        q=p+n*reach
        shade+=share*np.clip(body.field(q)/reach,0,1)
    return np.clip(shade,0,1)*np.where(n[:,1]<0,1+.25*n[:,1],1)


def cards(body,p,f,n,s,rng,names):
    bird='bird' in s
    lay=dict(plumes.LAY,cards=s['cards']) if bird else coats.LAY[s['kind']]
    grow=(lambda q,m,h:plumes.fur(s,q,h)) if bird else (lambda q,m,h:coats.fur(s,body,q,m,h))
    hue=(lambda q,m,h:np.ones((len(q),3))) if bird else (lambda q,m,h:coats.paint(s,body,q,m,h))
    a,b,c=p[f].transpose(1,0,2)
    area=np.linalg.norm(np.cross(b-a,c-a),axis=1)*.5
    mid=(a+b+c)/3
    share=body.shares(mid)
    info=grow(mid,n[f].mean(1),share)
    want=area*info['density']/np.maximum(info['length']*info['width'],1)
    want*=lay['cards']/want.sum()
    count=np.floor(want+rng.random(len(want))).astype(int)
    pick=np.repeat(np.arange(len(f)),count)
    u,v=rng.random((2,len(pick)))
    swap=u+v>1
    u[swap],v[swap]=1-u[swap],1-v[swap]
    tri=f[pick]
    root=p[tri[:,0]]*(1-u-v)[:,None]+p[tri[:,1]]*u[:,None]+p[tri[:,2]]*v[:,None]
    normal=unit(n[tri[:,0]]*(1-u-v)[:,None]+n[tri[:,1]]*u[:,None]+n[tri[:,2]]*v[:,None])
    share=body.shares(root)
    info=grow(root,normal,share)
    flow=info['flow']+rng.normal(0,.07 if bird else .16,root.shape)
    flow=unit(flow-normal*(flow*normal).sum(1,keepdims=True))
    side=unit(np.cross(flow,normal))
    length=info['length']*rng.uniform(.72,1.25,len(root))
    width=info['width']*rng.uniform(.8,1.2,len(root))
    lift=info['lift']*rng.uniform(.7,1.35,len(root))
    root=root-normal*(1.2+.03*length)[:,None]
    rows=[]
    for t in (0.,.45,1.):
        along_=flow*(length*(t-.16*lift*t*t))[:,None]
        rise=normal*(length*lift*(t*(1.25-.55*t)))[:,None]
        drop=np.array([0,-1.,0])*(length*.10*t*t*info['droop'])[:,None]
        rows.append(root+along_+rise+drop)
    spread=np.array([1.,1.,1.]) if bird else np.array([.92,1.,.62])
    if s['kind'] in ('eurasian_badger','striped_skunk','red_fox'):
        spread=np.array([.95,1.,.35])
    pts=np.stack([r+sgn*side*(width*spread[i]*.5)[:,None] for i,r in enumerate(rows) for sgn in (-1,1)],1).reshape(-1,3)
    count=len(root)
    vary=rng.uniform(lay['vary'][0],lay['vary'][1],(count,1))
    tint=hue(root,normal,share)*vary
    reached=[root+flow*(length*t)[:,None] for t in (.42,.86)]
    middle,far=[hue(q,normal,body.shares(q))*vary for q in reached]
    agouti=rng.random(count)<lay['agouti']
    tip=np.where(agouti[:,None],far*(1-lay['ticked'])+np.array(lay['tick'])*lay['ticked'],far*lay['tip'])
    if s['kind']=='eurasian_badger':
        tip=coats.mix(far*lay['tip'],tip,ramp(tint.mean(1),.012,.15))
        middle*=np.where(agouti,.62,1.)[:,None]
    deep=.72 if bird else .62
    colour=np.stack([tint*deep,tint*deep,middle*.95,middle*.95,tip,tip],1).reshape(-1,3)
    shade=np.repeat(.55+.45*openness(body,root+normal*3,normal),6)[:,None]
    column=rng.integers(0,4,count)
    u0,u1=column/4+.004,(column+1)/4-.004
    mirror=rng.random(count)<.5
    u0,u1=np.where(mirror,u1,u0),np.where(mirror,u0,u1)
    uv=np.stack([np.stack([u,np.full(count,1-t*.985-.005)],1) for t in (0.,.45,1.) for u in (u0,u1)],1).reshape(-1,2)
    soft=unit(normal-.18*flow)
    normals=np.repeat(soft,6,axis=0)
    base=np.arange(count)[:,None]*6
    quad=np.array([[0,1,2],[1,3,2],[2,3,4],[3,5,4]])
    faces=(base[:,:,None]+quad[None]).reshape(-1,3)
    joints,weights=body.weights(root,names)
    return dict(p=pts,f=faces,n=normals,c=np.clip(colour*shade,0,1),uv=uv,j=np.repeat(joints,6,0),w=np.repeat(weights,6,0))


def spines(body,p,f,n,s,rng,names):
    a,b,c=p[f].transpose(1,0,2)
    area=np.linalg.norm(np.cross(b-a,c-a),axis=1)*.5
    mid=(a+b+c)/3
    share=body.shares(mid)
    flat=n[f].mean(1)
    odds=area*coats.spiny(s,mid,flat,share,coats.place(s,body,mid))
    pick=rng.choice(len(f),s['spines'],p=odds/odds.sum())
    root=mid[pick]+rng.normal(0,3.,(len(pick),3))
    normal=body.normal(root)
    root=root-normal*body.field(root)[:,None]-normal*5
    axis=unit(normal*.80+np.array([-.62,.10,0])+rng.normal(0,.16,root.shape))
    length=rng.uniform(58,84,len(pick))*np.interp(root[:,0],[-480,-420,120,260],[.7,1.,1.,.72])
    side=unit(np.cross(axis,[.3,.2,1.]))
    other=np.cross(axis,side)
    bands=[coats.rgb(q) for q in ('5b4636','d9bd90','453327','ead9b8')]
    pts,colours,uvs=[],[],[]
    vary=rng.uniform(.72,1.16,(len(pick),1))
    for t,r,tone in zip((0.,.38,.74,1.),(4.6,4.3,3.0,.35),bands):
        for q in range(4):
            turn=q*np.pi/2
            pts.append(root+axis*(length*t)[:,None]+r*(side*np.cos(turn)+other*np.sin(turn)))
            colours.append(np.clip(tone*vary,0,1))
            uvs.append(np.tile([t*.3,q*.05],(len(pick),1)))
    pts=np.stack(pts,1).reshape(-1,3)
    faces=[]
    for ring in range(3):
        for q in range(4):
            i,j=ring*4+q,ring*4+(q+1)%4
            faces+=[(i,i+4,j),(j,i+4,j+4)]
    faces=(np.arange(len(pick))[:,None,None]*16+np.array(faces)[None]).reshape(-1,3)
    joints,weights=body.weights(root,names)
    root,axis,normal=[np.repeat(q,16,0) for q in (root,axis,normal)]
    centre=root+axis*((pts-root)*axis).sum(1,keepdims=True)
    around=unit(pts-centre)
    faces=outward(pts,faces,around)
    return dict(p=pts,f=faces,n=unit(around*.55+normal*.6),c=np.stack(colours,1).reshape(-1,3),uv=np.stack(uvs,1).reshape(-1,2),j=np.repeat(joints,16,0),w=np.repeat(weights,16,0))


def sculpt(s,names):
    rng=np.random.default_rng(sum(map(ord,s['kind']))*7)
    body=Body(s)
    split,ankle=s['head_split'],s['ankle']
    reach=s['bounds']
    whole=surface(body,reach[0],reach[1],s['step'][0],lambda c:((c[:,0]<split)|(c[:,1]<s['head_low']+10))&(c[:,1]>ankle))
    head=surface(body,[split-14,s['head_low'],-s['head_wide']],[512,s['head_high'],s['head_wide']],s['step'][1],lambda c:(c[:,0]>split-5)&(c[:,1]>s['head_low']+4))
    feet=surface(body,[reach[0][0],-12,reach[0][2]],[reach[1][0],ankle+12,reach[1][2]],s['step'][2],lambda c:c[:,1]<ankle+5)
    pieces=[]
    for (p,q),ratio,name in ((whole,s['keep'][0],'body'),(head,s['keep'][1],'head'),(feet,s['keep'][2],'feet')):
        p,f=reduce(p,q,ratio,name)
        p=settle(body,p)
        n=body.normal(p)
        pieces.append((p,outward(p,f,n),n))
    start=np.cumsum([0]+[len(p) for p,_,_ in pieces])
    p=np.concatenate([a for a,_,_ in pieces])
    n=np.concatenate([a for _,_,a in pieces])
    f=np.concatenate([a+o for (_,a,_),o in zip(pieces,start)])
    share=body.shares(p)
    colour=coats.paint(s,body,p,n,share)*(.50+.50*openness(body,p+n*2,n))[:,None]
    joints,weights=body.weights(p,names)
    jaw(body,p,joints,weights,names,s)
    bare=(p,f,n)
    uv=np.stack([p[:,0]/190,(p[:,1]+.62*np.abs(p[:,2]))/190],1)
    skin=dict(p=p,f=f,n=n,c=np.clip(colour,0,1),uv=uv,j=joints,w=weights)
    grown=cards(body,*bare,s,rng,names)
    if s.get('spines'):
        extra=spines(body,*bare,s,rng,names)
        extra['f']=extra['f']+len(p)
        skin={k:np.concatenate([skin[k],extra[k]]) for k in skin}
    jaw(body,grown['p'],grown['j'],grown['w'],names,s,True)
    print(s['kind'],'skin',len(f),'cards',len(grown['f'])//4,'verts',len(p),len(grown['p']))
    return skin,grown


def jaw(body,p,joints,weights,names,s,whole=False):
    mx,my=body.mouth
    at=p
    if whole:
        at=np.repeat(p[::6],6,0)
    below=at[:,1]<curve(mx,my,at[:,0])-.2
    share=ramp(at[:,0],mx[0]-10,mx[0]+22)*below
    chosen=share>.02
    head=names.index('head')
    mouth=names.index('mouth')
    joints[chosen]=np.array([mouth,head,head,head])
    weights[chosen]=np.stack([share[chosen],1-share[chosen],0*share[chosen],0*share[chosen]],1)


def hatched(s,names):
    rng=np.random.default_rng(sum(map(ord,s['kind']))*5)
    body=Body(s)
    p,q=surface(body,*s['bounds'],s['step'],lambda c:c[:,1]>-1e9)
    p,f=reduce(p,q,s['keep'],'body')
    p=settle(body,p)
    n=body.normal(p)
    f=outward(p,f,n)
    joints,weights=body.weights(p,names)
    shade=(.60+.40*openness(body,p+n*2,n))[:,None]
    uv=np.stack([.01+.48*np.clip((p[:,0]+320)/760,0,1),(p[:,1]+.6*np.abs(p[:,2]))/900],1)
    skin=dict(p=p,f=f,n=n,c=shade*np.ones((1,3)),uv=uv,j=joints,w=weights)
    x,y,z=s['eye']
    ray=np.column_stack([np.full(200,x),np.full(200,y),np.linspace(z*.4,z*1.6,200)])
    print(s['kind'],'socket',round(float(ray[np.argmin(np.abs(body.field(ray))),2]),1),'eye',round(z,1))
    grown=cards(body,p,f,n,s,rng,names)
    print(s['kind'],'skin',len(f),'cards',len(grown['f'])//4)
    return skin,grown


def main():
    source,target=[Path(a) for a in sys.argv[sys.argv.index('--')+1:]]
    job=json.loads(source.read_text())
    bpy.ops.wm.read_factory_settings(use_empty=True)
    skin,grown=(hatched if 'bird' in job['spec'] else sculpt)(job['spec'],job['names'])
    np.savez(target,**{'skin_'+k:v for k,v in skin.items()},**{'card_'+k:v for k,v in grown.items()})


main()
