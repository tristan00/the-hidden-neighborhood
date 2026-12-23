import numpy as np
from scipy.interpolate import PchipInterpolator
from scipy.spatial import cKDTree
from scipy.spatial.transform import Rotation

from wild_mammals import Part, Rig, ROOT, carve, install, tracks, rgb, unit


BIRDS = ['carrion_crow','feral_pigeon','house_sparrow']
SIDES = [(-1,'_l'),(1,'_r')]


def mix(a,b,t):
    return a+(b-a)*np.clip(t,0,1)


class Bird(Rig):
    def fibers(self):
        field=super().fibers()
        y,x=np.mgrid[:768,:384]
        u=x/24+field[:,:384]*.46
        v=y/32
        plumage=np.zeros_like(u)
        for j in reversed(range(18)):
            a=(v+.5*(j%2)+.08*np.sin(j*5+v*np.pi/3))%1-.5
            edge=j+1-u-a*a*1.55
            grain=.032*np.cos(5*j+np.floor(v+.5*(j%2))*2.4)
            shade=grain+.035-.16*np.exp(-abs(edge)*5)+.07*np.exp(-abs(edge-.11)*15)
            plumage=np.where(edge>=0,shade,plumage)
        field[:,:384]=field[:,:384]*.78+1.52*plumage
        return field


def body(m):
    i=m.i
    h=m.h
    x,y,r=[(269,482,97),(309,608,96),(303,512,119)][i]
    m.eye=np.array([x+24,y+8,r*.94])
    m.joint('root',None,[0,h,0])
    m.joint('neck','root',[142,h+40,0])
    m.joint('head','neck',[x-56,y-35,0])
    m.joint('mouth','head',[481,y-36,0])
    m.joint('jaw','head',[x+43,y-28,0])
    m.joint('tail_a','root',[-185,h-28,0])
    rows=[
        [-303,h-65,-297,h-78,10],[-244,h+25,-181,h-114,81],
        [-147,h+87,-51,h-153,129],[-55,h+128,89,h-181,162],
        [27,h+143,233,h-142,166],[91,h+144,299,h-48,143],
        [x-r-[48,92,112][i],y-79,x+48,y-112,[110,127,120][i]],[x-r-9,y-14,x+r-6,y-57,r*.98],
        [x-r,y+28,x+r+5,y+11,r],[x-r*.64,y+r*.79,x+r*.72,y+r*.7,r*.7],
        [x-7,y+r,x+12,y+r,10]]
    prof=PchipInterpolator(np.arange(len(rows)),rows)(np.linspace(0,10,81))
    def section(j,c,s,t):
        a,b,d,e,w=prof[j]
        X,Y,Z=mix(np.array([a,b]),np.array([d,e]),.5-.5*c).tolist()+[s*w]
        q=j/8
        neck=np.clip((q-4)/2,0,1)
        head=np.clip((q-5.75)/1.55,0,1)
        if i==0:
            color=mix(rgb('22212a'),rgb('393d4b'),.48+.52*c)
            color=mix(color,rgb('181a20'),(q-5)*.36)
        elif i==1:
            color=mix(rgb('aca9ae'),rgb('697388'),.4+.45*c)
            color=mix(color,rgb('624667'),(q-3.9)*.85)
            color=mix(color,rgb('21605f'),(q-5.2)*1.7+.34*s*s)
            color=mix(color,rgb('52596a'),(q-6.12)*1.4)
        else:
            color=mix(rgb('d5c6ae'),rgb('764631'),(c+.12)*4)
            if q>5:
                color=mix(color,rgb('eedfca'),(q-5)*2)
                color=mix(color,rgb('231d1c'),min((X-266)/32,(y+22-Y)/18,(.65-abs(s)+.12*np.sin(3*q))/.18))
                color=mix(color,rgb('833f25'),min((Y-y+26+.36*(x-X))/18,(x-X+8)/23))
                color=mix(color,rgb('2a2020'),min((X-x+23)/24,(29-abs(Y-y-8))/10))
                color=mix(color,rgb('928a81'),min((Y-y-27)/19,(73-abs(Z))/12))
        return [X,Y,Z],color,dict(root=1-neck,neck=neck-head,head=head),[.01+j/168,t]
    pattern=Part()
    pattern.rings(56,len(prof),section)
    spots,tones=np.array(pattern.p),np.array(pattern.c)
    lookup=cKDTree(spots)
    size=[15,19,23][i]
    line=prof[::4]
    m.spec=dict(kind=m.kind,bird='body',eye=m.eye.tolist(),ring=size*1.25,beak=[x+41+size*.4,float(y-18)],feather=[62.,60.,74.][i],
                rows=[[float(a+d)*.5,float(b+e)*.5,float(np.hypot(a-d,b-e))*.5,float(w)] for a,b,d,e,w in line],
                bounds=[[-360,h-260,-230],[480,y+r+70,230]],step=13.5,keep=.42,cards=[2500,2700,2100][i])
    m.dress=(lookup,tones)
    horn=rgb(['22242a','433a40','362925'][i])
    for lower in (False,True):
        def bill(j,c,s,t):
            u=j/18
            width=[59,45,68][i]*(1-u)**.69+1
            depth=([59,42,81][i]*(1-u)**.82+1.6)*(.58 if lower else 1)
            top=(c+1)*.5*depth
            p=[mix(x+41,490 if lower else 500,u),y-18-10*u-[20,14,3][i]*u**5+(-top+1 if lower else top),width*s]
            return p,horn*(.52+.65*c*c+.23*(not lower)),'jaw' if lower else 'head',[u,t]
        m.leather.rings(20,19,bill,reverse=lower)
    for side,suffix in SIDES:
        center=m.eye*[1,1,side]
        size=[15,19,23][i]
        for rad,offset,depth,col in [(1.25,-5,.57,['434048','d1ada1','392d29'][i]),(1,0,.54,['302c31','d56823','443326'][i]),(.71,4,.45,'090910')]:
            m.gloss.oval(center+[0,0,offset*side],size*np.array([rad,rad,depth]),rgb(col),'head',20,12)
        lid='lid'+suffix
        m.joint(lid,'head',center)
        def cap(j,c,s,t):
            theta=1.5*j/10
            p=size*np.array([np.sin(theta)*c,np.sin(theta)*s,.76*np.cos(theta)])
            return center+p,rgb(['272835','766878','533932'][i]),lid,[.4+t*.05,j*.004]
        m.fur.rings(18,11,cap,reverse=True,cap=False)
        m.gloss.oval(center+[5,6,side*size*.62],[2,2,1.6],rgb('d8e1eb'),'head')
        if i==1:
            m.leather.oval([411,y+2,side*15],[33,18,19],rgb('d8d1c8'),'head')
        m.leather.oval([[391,431,436][i],y-4,side*[38,28,37][i]],[13,5,3],rgb('141318'),'head')


def legs(m):
    skin=rgb(['393639','c36769','ba805e'][m.i])
    for side,suffix in SIDES:
        z=side*63
        a,b,c=[n+suffix for n in ('thigh','shank','foot')]
        knee=np.array([30,m.h-78,z])
        ankle=np.array([-69,138,z])
        foot=np.array([29,18,z])
        for bone,parent,p in [(a,'root',knee),(b,a,ankle),(c,b,foot)]:
            m.joint(bone,parent,p)
        m.fur.tube([knee,mix(knee,ankle,.58),ankle],[59,42,15],rgb(['292731','92919c','bfb29c'][m.i]),a,14)
        m.leather.oval(ankle,[16,16,15],skin,b)
        m.leather.tube(np.linspace(ankle,foot,19),[13-2*np.sin(j*np.pi/18)+1.2*(j%2) for j in range(19)],lambda j:skin*(.8+.24*(j%2)),b,10)
        m.leather.oval(foot,[18,13,15],skin,c)
        for dx,dz in [(77,-42),(104,0),(73,42),(-59,-6)]:
            tip=foot+[dx,-8,dz]
            m.leather.tube([foot,mix(foot,tip,.36)-[0,5,0],mix(foot,tip,.78)-[0,5,0],tip],[10,8,6,8],skin,c,8)
            m.leather.tube([tip,tip+[dx*.12,0,dz*.12],tip+[dx*.23,-9,dz*.23]],[6,4,1],rgb('342a27'),c)


def frame(axis,normal):
    a=unit(np.array(axis))
    b=unit(np.cross(normal,a))
    return np.stack([a,b,np.cross(a,b)],axis=-1)


def vane(m,key,base,basis,length,width,col,arch,primary=False,bar=False):
    def section(j,c,s,t):
        u=j/12
        taper=np.sqrt(1-u**(5 if primary else 3))*.98+.02
        if primary and m.i==0:
            taper*=1-.29*np.clip((u-.64)*5,0,1)
        v=width*c*taper
        d=arch*np.sin(u*np.pi)+taper*(s*(3+2*(1-u))-5*c*c)
        color=col*(.68+.34*u+.19*abs(c)**6+.13*(abs(c)<.01))
        if m.i==0:
            edge=abs(c)**5
            color=mix(color,rgb('5a6c82'),(.24+.36*u)*edge)
            color=mix(color,rgb('788393'),.30*np.exp(-((c-.12)/.095)**2)*np.sin(u*np.pi))
        if bar:
            if m.i==1:
                color=mix(color,rgb('34343e'),min((u-.59)*13,(.94-u)*18))
            elif m.i==2:
                color=mix(color,rgb('ebdcc4'),(u-.79)*9)
        if m.i==2:
            color=mix(color,rgb('cfa16e'),abs(c)**6*.61)
        return base+basis@[length*u,v,d],color,key,[.51+u*length/1270,v/500+.5]
    m.fur.rings(12,13,section)


def wings(m):
    i=m.i
    m.flight={}
    for side,suffix in SIDES:
        for j in range(6):
            base=np.array([-174,m.h-14-j*3,side*(j+.5)*8])
            axis=[-332+j*j*.86,-132-j*4,side*(j+.5)*10]
            vane(m,'tail_a',base,frame(axis,[0,1,0]),np.linalg.norm(axis),24,rgb(['282936','45475a','624336'][i]),8)
        anchors=[]
        m.joint('shoulder'+suffix,'root',[104,m.h+100,side*104])
        for j in range(20):
            f=j/19
            u=min(j/10,1)
            v=max((j-10)/9,0)
            base=np.array([7+121*np.sin(f*2.4),m.h+105-158*f,side*(68+95*np.sin(f*2.1))])
            tip=np.array([-258-82*u-58*np.sin(v*np.pi)+44*v*v,m.h-22-91*f,side*(54+50*f)])
            basis=frame(tip-base,[0,.89-1.16*f,side*(.38+f)])
            key='wing'+suffix if j==0 else 'wingtip'+suffix if j==10 else f'quill{j}'+suffix
            m.joint(key,'shoulder'+suffix,base)
            length=np.linalg.norm(tip-base)
            anchors.append((base,basis,key))
            tone=m.rng.uniform(.89,1.12)
            dark=rgb(['303240','4a4b59','543324'][i])*tone
            pale=rgb(['393c49','a8aaba','653825'][i])*tone
            if i==0:
                dark=mix(rgb('292a39'),rgb('383f53'),1-f)*tone
                pale=mix(rgb('3b4051'),rgb('414e61'),np.sin(f*np.pi))*tone
            vane(m,key,base,basis,length,54 if j<12 else [45,62,56][i],dark,10,j>=10)
            vane(m,key,base+12*basis[:,2],basis,length*.71,44,dark if i==2 else pale,15,bar=i==1)
            for k in range(2):
                sub=base+(19+6*k)*basis[:,2]
                extent=.51-.21*k
                if i==0:
                    extent+=.035*np.cos(j*1.5+k)+.06*np.sin(f*np.pi)
                vane(m,key,sub,basis,length*extent,38,pale*m.rng.uniform(.82,1.12),15,bar=k==0 and i!=0)
            m.flight[key]=(side,u,v,basis)
        def edge(j,c,s,t):
            p,b,key=anchors[j]
            return p+b@[23-51*c,0,6+32*s],rgb(['333542','93929f','81412a'][i]),key,[j/24,t]
        m.fur.rings(20,20,edge,reverse=side<0)


def animate(m,name,duration):
    t,joint,pulse,_,_=tracks(m,name,duration)
    a=t*2*np.pi
    i=m.i
    fly=name=='fly'
    gait=name in ('walk','run','climb','climb_down','crouch')
    hop=gait and i==2
    running=name=='run'
    lift=np.maximum(0,-np.cos(a))**1.4 if hop else 0
    peck=pulse(.31,.12)+pulse(.68,.1) if name=='eat' else pulse(.48,.15) if name=='attack' else 0
    rest=name in ('sleep','sit')
    scan=0 if fly or rest or gait else 38*pulse(.26,.10)-29*pulse(.72,.09)
    recovery=np.maximum(-np.sin(a),0)**2
    bob=2*np.sin(a)
    if fly:
        bob=-28*np.cos(a-.62)
    elif gait:
        bob=lift*(108 if running else 58)-13 if hop else -12-11*np.cos(2*a)
    elif rest:
        bob-=118
    elif name=='hit':
        bob-=62*pulse(.29,.13)
    if name=='crouch':
        bob-=54
    pitch=(-22 if i!=1 else -31)+3*np.sin(a) if fly else -28*peck+1.2*np.sin(a)
    shift=np.stack(np.broadcast_arrays(0,bob-[39,119,72][i]*peck,9*np.sin(a) if gait and not hop else 0),axis=1)
    joint('root',pitch,shift=shift)
    thrust=(12 if i==1 else 5)*np.sin(2*a+.3) if gait else 0
    joint('neck',-thrust-27*peck-14*fly,scan*.33)
    joint('head',-4+thrust-6*peck+37*fly-31*rest+3*np.sin(2*a),scan*.67+64*rest)
    joint('jaw',-9*(peck if name!='warn' else pulse(.36,.14)+pulse(.68,.11)))
    joint('tail_a',(7 if fly else 0)+5*np.sin(a-.7)+10*pulse(.83,.061)*(not fly)-.1*scan)
    for side,suffix in SIDES:
        blink=1 if name=='sleep' else pulse(.43,.022)+pulse(.86,.019) if name in ('idle','perch','sit') else 0
        joint('lid'+suffix,roll=-90*side*(1-blink),shift=np.stack(np.broadcast_arrays(0,0,-side*31*(1-blink)+0*t),axis=1))
        thigh,shank,foot=[s+suffix for s in ('thigh','shank','foot')]
        if fly or name=='jump':
            joint(thigh,-67,absolute=True)
            joint(shank,-135,absolute=True)
            joint(foot,-186,absolute=True)
            continue
        u,v=m.bind[shank]-m.bind[thigh],m.bind[foot]-m.bind[shank]
        l,r=np.linalg.norm(u),np.linalg.norm(v)
        p=(t+(.5 if side>0 and not hop else 0)+(.25 if hop else 0))%1
        duty=.5 if hop or running else .64
        swing=np.clip((p-duty)/(1-duty),0,1)
        roll=np.sin(swing*np.pi) if gait else np.zeros_like(a)
        advance=swing**3*(10-15*swing+6*swing*swing)
        step=(99 if running else 63)*(1-2*(p-advance)/duty) if gait else 0
        delta=m.bind[foot]-m.bind['root']-shift-Rotation.from_euler('z',pitch[:,None],degrees=True).apply(m.bind[thigh]-m.bind['root'])
        X=delta[:,0]+step
        Y=delta[:,1]+(89 if running else 59)*roll**1.5+lift*(108 if running else 58)
        d=np.clip(np.hypot(X,Y),abs(l-r)+1,l+r-.01)
        alpha=np.arctan2(Y,X)-np.arccos(np.clip((l*l+d*d-r*r)/(2*l*d),-1,1))
        beta=np.arctan2(Y-l*np.sin(alpha),X-l*np.cos(alpha))
        joint(thigh,np.degrees(alpha-np.arctan2(u[1],u[0])),absolute=True)
        joint(shank,np.degrees(beta-np.arctan2(v[1],v[0])),absolute=True)
        joint(foot,-23*roll*np.cos(np.pi*swing),absolute=True)
    if fly:
        for sign,suffix in SIDES:
            joint('shoulder'+suffix,roll=-sign*66)
        for key,(side,u,v,basis) in m.flight.items():
            shoulder=np.array([104,m.h+100,side*104])
            flap=Rotation.from_euler('x',-side*(10+[47,54,42][i]*np.cos(a))[:,None],degrees=True)
            wrist=Rotation.from_euler('x',-side*(4+[61,67,54][i]*np.cos(a-.47)-22*recovery)[:,None],degrees=True)
            span=[370,426,302][i]
            offset=flap.apply([8*u-61*np.sin(u*np.pi),0,side*span*u])+wrist.apply([37*v,0,side*135*v])
            twist=Rotation.from_euler('z',-pitch[:,None],degrees=True)
            unfold=Rotation.from_euler('x',side*66,degrees=True)
            target=shoulder+unfold.apply(twist.apply(offset))
            angle=np.radians(3+17*u+[71,68,69][i]*v-17*recovery*(.2+v))
            axis=np.stack([-np.cos(angle),np.zeros_like(a),side*np.sin(angle)],axis=1)
            surface=frame(axis,[0,1,0])
            curl=Rotation.from_euler('x',-side*(7+57*np.cos(a-.22-.35*v)-21*recovery*u)[:,None],degrees=True)
            incidence=Rotation.from_euler('z',(8-14*np.sin(a-.34)*(.4+v))[:,None],degrees=True)
            rotation=unfold*twist*curl*incidence*Rotation.from_matrix(surface@basis.T)
            joint(key,shift=target-m.bind[key],rotvec=rotation.as_rotvec())


def feathered(m):
    data=carve(m)
    lookup,tones=m.dress
    for tag in ('skin_','card_'):
        p=data[tag+'p']
        near,index=lookup.query(p,k=4)
        share=1/np.maximum(near,1.)**2
        tone=(tones[index]*share[:,:,None]).sum(1)/share.sum(1,keepdims=True)
        if m.i==2 and tag=='card_':
            root=np.repeat(p.reshape(-1,6,3).mean(1),6,0)
            back=np.clip((root[:,1]-m.h-40)/60,0,1)*np.clip((210-root[:,0])/60,0,1)
            tone*=(1-.55*back*(np.sin(root[:,2]*.075)>.25))[:,None]
        data[tag+'c']=np.clip(tone*data[tag+'c']*(1. if tag=='skin_' else 1.12),0,1)
    install(m,m.fur,data,'skin_')
    install(m,m.strands,data,'card_')


def build(kind):
    m=Bird(kind)
    m.i=BIRDS.index(kind)
    m.h=m.cfg['hip_m']/m.scale
    body(m)
    legs(m)
    wings(m)
    feathered(m)
    m.bind_skin()
    m.finish('plumage')
    clips=dict(idle=3.4,walk=.49,run=.31,crouch=.61,climb=.45,climb_down=.46,eat=1.45,sit=3.2,
               sleep=3.8,jump=.46,swim=.61,warn=1.12,attack=.53,hit=.43,perch=2.8,fly=[.34,.235,.16][m.i])
    for name,duration in clips.items():
        animate(m,name,duration)
    path=ROOT/'assets/models/figures'/(kind+'.glb')
    temp=path.with_suffix('.glb.tmp')
    m.save(temp)
    temp.replace(path)


if __name__=='__main__':
    import sys
    for bird in sys.argv[1:] or BIRDS:
        build(bird)
