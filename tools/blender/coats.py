import numpy as np


def rgb(code):
    return (np.array(list(bytes.fromhex(code)))/255.)**2.2


def unit(v):
    return v/np.maximum(np.linalg.norm(v,axis=-1,keepdims=True),1e-9)


def ramp(x,a,b):
    t=np.clip((x-a)/(b-a),0,1)
    return t*t*(3-2*t)


def mix(a,b,t):
    t=np.asarray(t)[...,None]
    return a+(b-a)*np.clip(t,0,1)


def grain(p,size,seed=0.):
    q=p/size
    w=np.array([[1.,.31,.52],[-.42,1.1,.38],[.27,-.63,1.2],[.9,.8,-.5]])
    out=np.zeros(len(p))
    for i,row in enumerate(w):
        out+=np.sin(q@row*6.283+seed*1.7+i*2.1+1.3*np.sin(q@np.roll(row,1)*3.7+i))
    return out/4


def segment(p,a,b):
    a,b=np.array(a,float),np.array(b,float)
    q=np.column_stack([p[:,:2],np.abs(p[:,2:])])[:,:len(a)]
    t=np.clip(((q-a)@(b-a))/((b-a)@(b-a)),0,1)
    return np.linalg.norm(q-a-t[:,None]*(b-a),axis=1),t


def place(s,body,p):
    torso=body.parts[0]
    import sculpt_math as sm
    top,bottom=sm.curve(torso.x,torso.top,p[:,0]),sm.curve(torso.x,torso.bottom,p[:,0])
    v=(p[:,1]-bottom)/(top-bottom)
    path=np.array(s['tail'],float)
    lengths=np.concatenate([[0],np.cumsum(np.linalg.norm(np.diff(path[:,:3],axis=0),axis=1))])
    best=np.full(len(p),1e9)
    u=np.zeros(len(p))
    tangent=np.zeros((len(p),3))
    centre=np.zeros((len(p),3))
    for i in range(len(path)-1):
        a,b=path[i,:3],path[i+1,:3]
        t=np.clip(((p-a)@(b-a))/((b-a)@(b-a)),0,1)
        on=a+t[:,None]*(b-a)
        d=np.linalg.norm(p-on,axis=1)
        near=d<best
        best[near]=d[near]
        u[near]=((lengths[i]+t*(lengths[i+1]-lengths[i]))/lengths[-1])[near]
        tangent[near]=unit(b-a)
        centre[near]=on[near]
    return dict(v=v,tail=u,tangent=tangent,centre=centre,dx=p[:,0]-s['head_at'][0],dy=p[:,1]-s['head_at'][1],az=np.abs(p[:,2]))


def eye_gap(s,p):
    e=np.array(s['eye']['at'],float)
    q=np.stack([p[:,0],p[:,1],np.abs(p[:,2])],1)-e
    return np.linalg.norm(q/np.array([1.12,1.,1.]),axis=1)/s['eye']['r']


def part(share,*tags):
    return sum((share.get(t,0) for t in tags),np.zeros(len(next(iter(share.values())))))


REGIONS={'torso':(-1.,-.14,0.),'neck':(-.86,-.42,0.),'shoulder':(-.62,-.72,0.),'haunch':(-.62,-.70,0.),
         'fore':(-.30,-1.,0.),'fore_low':(-.06,-1.,0.),'hind':(-.42,-1.,0.),'hind_low':(-.05,-1.,0.),
         'paw':(.8,-.5,0.),'head':(-1.,-.10,0.),'tail':(0.,0.,0.)}


def fur(s,body,p,n,share):
    look=LAY[s['kind']]
    where=place(s,body,p)
    length,lift=np.zeros(len(p)),np.zeros(len(p))
    flow=np.zeros((len(p),3))
    for tag,w in share.items():
        long_,up=look['coat'][tag]
        length+=w*long_
        lift+=w*up
        flow+=w[:,None]*np.array(REGIONS[tag])
    tail=share.get('tail',0)
    outward=unit(p-where['centre'])
    flow+=tail[:,None]*(where['tangent']+.42*outward)
    taper=look.get('brush')
    if taper:
        length*=1+tail*(np.interp(where['tail'],taper[0],taper[1])-1)
    if s['kind']=='eurasian_badger':
        mantle=part(share,'torso','haunch','shoulder')
        ridge=mantle*ramp(where['v'],.53,.94)
        guard=np.interp(p[:,0],[-485,-355,-212,-72,67,172],[.73,1.07,1.18,.94,.69,.53])
        grain_lay=grain(p,104)
        shoulder=ramp(p[:,0],-130,35)
        length*=1+mantle*(guard-1+.23*grain_lay+.24*shoulder*grain(p,48))
        lift+=ridge*(.084+.08*grain_lay)
        flow[:,1]-=.44*mantle*ramp(where['az'],32,143)
        flow[:,2]+=ridge*np.tanh(p[:,2]/30)*.34
    under=ramp(-n[:,1],.2,.9)*part(share,'torso','neck')
    length*=1+look.get('belly',.25)*under
    head=share.get('head',np.zeros(len(p)))
    dx,dy=where['dx'],where['dy']
    snout=s['nose'][0]-s['head_at'][0]
    face=np.interp(dx/snout,[-1.2,-.5,-.1,.25,.55,1.],look['face'])
    cheek=ramp(-dx,-30,30)*ramp(-dy,-s['brow']*.3,s['brow']*.35)
    length=length*(1-head)+head*(face*(1+look.get('ruff',1.)*cheek))
    flow[:,1]-=head*.55*cheek
    flow[:,2]+=head*np.sign(p[:,2])*.22*ramp(dx,-60,20)
    gap=eye_gap(s,p)
    density=np.ones(len(p))*np.where(gap<1.75,0,1)*ramp(gap,1.6,2.4)*(1+tail*(look.get('fill',1.)-1))
    nose=np.linalg.norm(p-np.array(s['nose'][:3]),axis=1)
    density*=ramp(nose,s['nose'][3]*1.5,s['nose'][3]*2.6)
    density*=np.where((share.get('paw',0)>.5)&((p[:,1]<s['ankle']*.22)|(n[:,1]<-.3)),0,1)
    density*=1-.55*share.get('paw',0)
    line=np.interp(p[:,0],*np.array(sorted(s['mouth']['line']),float).T)
    front=ramp(dx/snout,.35,.6)
    density*=1-front*np.exp(-((p[:,1]-line)/4.5)**2)
    ear=np.array(s['ear']['at'],float)
    near=np.linalg.norm((np.stack([p[:,0],p[:,1],np.abs(p[:,2])],1)-ear)/np.array([1.,1.,1.]),axis=1)
    density*=ramp(near,s['ear']['w']*.35,s['ear']['w']*.8)
    if look.get('bare_tail'):
        density*=1-tail*ramp(where['tail'],.10,.24)
    if s.get('spines'):
        density*=1-spiny(s,p,n,share,where)
    length=np.maximum(length,3.)
    width=np.clip(length*look.get('width',.40),look.get('narrow',4.),look.get('wide',22.))
    return dict(length=length,width=width,lift=lift,flow=unit(flow),density=density,droop=look.get('droop',1.))


def spiny(s,p,n,share,where):
    trunk=part(share,'torso','neck','shoulder','haunch')+.8*share.get('head',0)
    side=ramp(where['v']+.10*np.sin(p[:,0]*.05),.34,.42)
    crown=ramp(-where['dx'],20,34)*ramp(where['dy'],-6,14)+ramp(s['head_at'][0]-90-p[:,0],0,20)
    return np.clip(trunk,0,1)*side*np.clip(crown,0,1)*ramp(p[:,0],-486,-470)


def paint(s,body,p,n,share):
    where=place(s,body,p)
    colour=PAINT[s['kind']](s,body,p,n,share,where)
    gap=eye_gap(s,p)
    rim=rgb(s['eye'].get('rim','17120f'))
    colour=mix(colour,rim,1-ramp(gap,1.16,1.36))
    line=np.interp(p[:,0],*np.array(sorted(s['mouth']['line']),float).T)
    mx=min(q[0] for q in s['mouth']['line'])
    lips=np.exp(-((p[:,1]-line)/2.6)**2)*ramp(p[:,0],mx-2,mx+10)*(share.get('head',0)>.5)
    return mix(colour,rgb('1b1311'),.93*lips)


def red_fox(s,body,p,n,share,w):
    orange,deep,sand,ivory,black=map(rgb,('bd5a1e','86401c','d98c48','efe7d8','1d1817'))
    mottle=grain(p,58)
    col=mix(sand,orange,ramp(w['v'],.12,.55)+.10*mottle)
    col=mix(col,deep,.62*ramp(w['v']+.05*mottle,.70,1.02)*ramp(p[:,0],-520,-300))
    trunk=part(share,'torso','neck','shoulder','haunch')
    belly=ramp(-n[:,1]-.35*np.abs(n[:,2]),.10,.55)*trunk*ramp(p[:,0],-430,-330)
    bib=ramp(.75*n[:,0]-.75*n[:,1]-.25*np.abs(n[:,2]),.18,.62)*ramp(p[:,0],95,165)*part(share,'torso','neck','head')
    col=mix(col,ivory,np.maximum(belly,bib))
    hip=s['hip']
    fore=part(share,'fore','fore_low','paw')*(p[:,0]>-60)
    hind=part(share,'hind','hind_low','paw')*(p[:,0]<=-60)
    col=mix(col,black,fore*ramp(hip*(.60+.05*mottle)-p[:,1]+34*n[:,0],0,hip*.17))
    col=mix(col,black,hind*ramp(hip*(.33+.04*mottle)-p[:,1]+44*n[:,0],0,hip*.15))
    tail=share.get('tail',0)
    dusk=mix(orange,rgb('4a3022'),.50*ramp(n[:,1],-.3,.8)+.18*mottle)
    dusk=mix(dusk,rgb('f4ecdf'),ramp(w['tail']+.04*mottle,.74,.84))
    col=mix(col,dusk,tail)
    dx,dy=w['dx'],w['dy']
    k=s.get('head_scale',1.)
    dx,dy=dx/k,dy/k
    line=np.interp(dx,[-90,-40,10,48,90,150],[-34,-30,-26,-13,-15,-19])
    pale=ramp(line-dy+3*mottle,-5,9)
    face=mix(mix(orange,sand,.28*ramp(dx,20,60)),rgb('9a4a1c'),.45*ramp(dy,25,60))
    face=mix(face,sand,.8*np.exp(-((dx-34)/20)**2-((dy-30)/9)**2))
    face=mix(face,ivory,pale)
    d,t=segment(np.stack([dx,dy,w['az']],1)[:,:2],(56,3),(112,-21))
    face=mix(face,rgb('2a1c16'),.86*np.exp(-(d/(4+7*t))**2))
    face=mix(face,rgb('5a3420'),.6*ramp(dx,100,146)*ramp(dy,-24,-12))
    head=ramp(share.get('head',0),.35,.75)
    return mix(col,face,head*(1-bib*.9*(dx<-40)))


def eurasian_badger(s,body,p,n,share,w):
    silver,smoke,black,ivory=map(rgb,('a5a7a6','575656','23232a','f0ebdf'))
    mottle=grain(p,44)
    col=mix(smoke,silver,ramp(w['v']+.09*mottle,.42,.95))
    col=mix(black,col,ramp(w['v']+.05*mottle,.24,.44))
    saddle=np.exp(-((p[:,0]+120)/255)**2-(w['az']/72)**2)
    col=mix(col,rgb('535860'),saddle*ramp(w['v'],.71,.98)*(.55+.18*mottle))
    legs=part(share,'fore','fore_low','hind','hind_low','paw','shoulder')
    col=mix(col,black,np.maximum(part(share,'fore','fore_low','hind_low','paw'),legs*ramp(s['hip']*.95-p[:,1],0,60)))
    chest=ramp(p[:,0],70,170)*ramp(s['hip']*1.02-p[:,1],0,55)*part(share,'torso','neck')
    col=mix(col,black,chest)
    col=mix(col,mix(smoke,ivory,.62),share.get('tail',0))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    centre=np.interp(dx,[-110,-60,-10,66,120,170],[22,20,16,7,-10,-20])
    half=np.interp(dx,[-110,-60,-10,66,120,160,176],[24,24,21,16,12,6,1])
    stripe=1-ramp(np.abs(dy-centre)+2*mottle,half-4,half+4)
    stripe*=ramp(w['az'],15*k*np.interp(dx,[-60,100,170],[1.,.72,.55]),24*k*np.interp(dx,[-60,100,170],[1.,.72,.55]))
    face=mix(ivory,rgb('d8cdbb'),.4*ramp(dx,110,170))
    face=mix(face,black,stripe)
    face=mix(face,black,ramp(-dy,50,62)*ramp(-dx,-60,-10))
    face=mix(face,rgb('6a5a50'),.7*ramp(dx,150,178)*ramp(dy,-26,-12))
    return mix(col,face,ramp(share.get('head',0),.30,.70))


def raccoon(s,body,p,n,share,w):
    grey,dark,brown,ivory,black=map(rgb,('958a7b','40372f','7a6a58','eae4d6','181413'))
    mottle=grain(p,40)
    col=mix(brown,grey,ramp(w['v']+.10*mottle,.18,.60))
    col=mix(col,dark,.72*ramp(w['v']+.08*mottle,.66,1.0))
    belly=ramp(-n[:,1],.25,.8)*part(share,'torso','neck')
    col=mix(col,rgb('b5a893'),.75*belly)
    col=mix(col,black,.92*part(share,'fore_low','hind_low','paw'))
    col=mix(col,dark,.65*part(share,'fore','hind'))
    band=np.cos(2*np.pi*(w['tail']*5.6+.05+.015*mottle))
    rings=mix(rgb('b3a48d'),black,ramp(band,-.15,.25))
    rings=mix(rings,black,ramp(w['tail'],.90,.94))
    col=mix(col,rings,ramp(share.get('tail',0),.3,.7))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    az=w['az']/k
    face=mix(rgb('8b8071'),rgb('5b5046'),.6*ramp(dy,30,56))
    lower=np.interp(dx,[-90,-30,20,60,110,145],[-22,-32,-26,-18,-22,-24])
    face=mix(face,ivory,ramp(lower-dy+2*mottle,-4,7))
    line=np.interp(dx,[-70,-20,46,80],[-12,-6,4,-6])
    half=np.interp(dx,[-78,-40,10,46,74,92],[3,17,19,17,11,3])
    mask=1-ramp(np.abs(dy-line)+1.6*mottle,half-4,half+4)
    mask*=ramp(dx,-86,-66)*(1-ramp(dx,84,96))
    brow=np.exp(-((dy-line-half-9)/7.5)**2)*ramp(dx,-58,-30)*(1-ramp(dx,54,72))*ramp(az,9,18)
    face=mix(face,ivory,.95*brow)
    face=mix(face,black,mask)
    ridge=(1-ramp(az,6,11))*ramp(dx,24,46)*ramp(dy,-20,-8)
    face=mix(face,rgb('2a221e'),.9*ridge)
    face=mix(face,ivory,ramp(dx,92,106)*(1-ridge)*ramp(-dy,2,8))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def cat(s,body,p,n,share,w):
    base,shade,stripe,ivory=map(rgb,('b9a68a','8c7760','382c23','f3ebdd'))
    mottle=grain(p,30)
    col=mix(base,shade,.55*ramp(w['v'],.45,1.))
    trunk=part(share,'torso','neck','shoulder','haunch')
    wave=p[:,0]*.088+.60*np.sin(w['v']*4.2+p[:,0]*.013)+.32*mottle
    bars=ramp(np.sin(wave)+.30*np.sin(wave*.5+1),-.08,.24)*ramp(w['v'],.12,.34)
    spine=1-ramp(w['az'],9,20)
    col=mix(col,stripe,trunk*np.maximum(.88*bars,.92*spine*ramp(n[:,1],.4,.8)))
    legs=part(share,'fore','fore_low','hind','hind_low')
    ring=ramp(np.sin(p[:,1]*.115+.5*mottle+p[:,0]*.02),.15,.60)
    col=mix(col,mix(base,shade,.2),legs*.8)
    col=mix(col,stripe,.82*legs*ring*ramp(p[:,1],s['ankle']*.9,s['ankle']*1.5))
    col=mix(col,mix(base,ivory,.55),share.get('paw',0))
    belly=ramp(-n[:,1],.25,.8)*trunk
    col=mix(col,mix(base,ivory,.75),belly)
    bib=ramp(.8*n[:,0]-.6*n[:,1],.45,.85)*ramp(p[:,0],130,190)*part(share,'torso','neck')
    col=mix(col,ivory,.80*bib)
    rings=mix(mix(base,shade,.35),stripe,.9*ramp(np.cos(2*np.pi*(w['tail']*7.2)+.4*mottle),-.05,.45))
    rings=mix(rings,stripe,ramp(w['tail'],.88,.93))
    col=mix(col,rings,ramp(share.get('tail',0),.35,.75))
    k=s['head_scale']
    dx,dy,az=w['dx']/k,w['dy']/k,w['az']/k
    face=mix(base,shade,.45*ramp(dy,10,58))
    crown=ramp(np.cos(az*.42),.10,.60)*ramp(dy,26,38)*ramp(-dx,-34,-14)
    m_=np.exp(-((dy-31-.35*np.abs(az-20))/3.2)**2)*ramp(dx,2,20)*(az<38)
    cheek=ramp(np.sin((dy+.42*dx)*.34),.25,.70)*ramp(-dx,-26,-2)*ramp(az,34,48)*ramp(26-dy,0,14)
    line=np.exp(-((dy-6-.10*(42-dx))/2.6)**2)*ramp(-dx,-26,-18)*ramp(dx,-62,-46)*ramp(az,30,42)
    face=mix(face,stripe,.90*np.clip(np.maximum(np.maximum(crown,m_),np.maximum(cheek,line)),0,1))
    gap=eye_gap(s,p)
    face=mix(face,ivory,.55*(1-ramp(np.abs(gap-1.55),.06,.34)))
    pad=ramp(dx,56,72)*ramp(-dy,8,20)
    face=mix(face,ivory,np.maximum(pad,ramp(-dy,42,56)))
    face=mix(face,rgb('9a7a60'),.6*ramp(dx,52,84)*ramp(dy,-14,-2)*(1-ramp(az,8,15)))
    dots=ramp(np.sin(dx*.62)*np.sin(dy*.72),.55,.85)*ramp(dx,66,74)*ramp(az,12,18)*pad
    face=mix(face,stripe,.45*dots)
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def dog(s,body,p,n,share,w):
    tan,rust,black,cream=map(rgb,('c08548','8f5526','1d1715','e0c092'))
    mottle=grain(p,64)
    col=mix(tan,rust,.45*ramp(w['v'],.3,.8)+.10*mottle)
    trunk=part(share,'torso','neck','shoulder','haunch')
    saddle=ramp(w['v']+.07*mottle,.36,.52)*ramp(p[:,0],-500,-440)*(1-.75*ramp(p[:,0],200,290))
    col=mix(col,black,.94*saddle*trunk)
    belly=ramp(-n[:,1],.3,.85)*trunk
    col=mix(col,cream,.7*belly)
    bib=ramp(.8*n[:,0]-.5*n[:,1],.45,.85)*ramp(p[:,0],130,190)*part(share,'torso','neck')
    col=mix(col,cream,.55*bib)
    col=mix(col,mix(tan,cream,.35),.7*part(share,'fore_low','hind_low','paw'))
    tail=mix(tan,black,ramp(-n[:,0]*.5+n[:,1]*.2+.35*w['tail']+.1*mottle,.05,.45))
    col=mix(col,tail,ramp(share.get('tail',0),.35,.75))
    k=s['head_scale']
    dx,dy,az=w['dx']/k,w['dy']/k,w['az']/k
    face=mix(tan,rust,.35*ramp(dy,8,40))
    face=mix(face,rgb('33261e'),.80*ramp(dy,20,44)*ramp(-dx,-44,0))
    face=mix(face,cream,.6*ramp(-dy,24,46)*ramp(-dx,-70,-30))
    mask=ramp(dx+.75*dy+3*mottle,46,78)
    face=mix(face,black,.90*mask)
    face=mix(face,mix(tan,black,.35),.6*ramp(dx,44,80)*(1-mask))
    gap=eye_gap(s,p)
    face=mix(face,black,.65*(1-ramp(gap,1.4,2.1)))
    spot=np.exp(-((dx-30)/9)**2-((dy-29)/6)**2-((az-22)/9)**2)
    face=mix(face,cream,.8*spot)
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def simple(s,p,n,share,w,back,flank,belly,feet,mottle,low=.30):
    col=mix(flank,back,ramp(w['v']+.10*mottle,.40,.95))
    trunk=part(share,'torso','neck','shoulder','haunch')
    under=ramp(low-w['v']+.05*mottle,-.05,.12)*trunk
    under=np.maximum(under,ramp(-n[:,1],.25,.75)*trunk)
    under=np.maximum(under,ramp(.7*n[:,0]-.7*n[:,1],.45,.85)*ramp(p[:,0],130,190)*part(share,'torso','neck'))
    col=mix(col,belly,under)
    legs=part(share,'fore','hind')
    col=mix(col,mix(flank,feet,.35),.8*legs)
    return mix(col,feet,part(share,'fore_low','hind_low','paw'))


def squirrel_face(s,p,share,w,flank,back,belly,cheek):
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    face=mix(flank,back,.7*ramp(dy,16,50))
    face=mix(face,cheek,.7*np.exp(-((dx-62)/34)**2-((dy+14)/16)**2))
    face=mix(face,belly,ramp(np.interp(dx,[-80,0,60,106],[-40,-44,-40,-36])-dy,-4,8))
    gap=eye_gap(s,p)
    return mix(face,mix(belly,cheek,.15),.72*(1-ramp(np.abs(gap-1.52),.08,.30)))


def grey_squirrel(s,body,p,n,share,w):
    back,flank,belly,feet,rust=map(rgb,('6b655c','8f887d','f1ece1','9a8468','a8794e'))
    m=grain(p,34)
    col=simple(s,p,n,share,w,back,mix(flank,rust,.18+.10*m),belly,feet,m)
    tail=mix(rgb('5c564e'),rgb('b9b2a6'),.5+.5*np.sin(w['tail']*40+3*m))
    col=mix(col,tail,ramp(share.get('tail',0),.3,.7))
    return mix(col,squirrel_face(s,p,share,w,flank,back,belly,rust),ramp(share.get('head',0),.35,.72))


def fox_squirrel(s,body,p,n,share,w):
    back,flank,belly,feet=map(rgb,('6d5a45','9a7a52','cf8a45','b8743a'))
    m=grain(p,34)
    col=simple(s,p,n,share,w,back,flank,belly,feet,m)
    tail=mix(rgb('4c3826'),rgb('c98544'),.5+.5*np.sin(w['tail']*36+3*m))
    col=mix(col,tail,ramp(share.get('tail',0),.3,.7))
    return mix(col,squirrel_face(s,p,share,w,flank,back,belly,rgb('c07a3c')),ramp(share.get('head',0),.35,.72))


def red_squirrel(s,body,p,n,share,w):
    back,flank,belly,feet=map(rgb,('8a3a1a','b0552a','f4ecdd','a24a22'))
    m=grain(p,34)
    col=simple(s,p,n,share,w,back,flank,belly,feet,m)
    tail=mix(rgb('7c2f15'),rgb('b45a2c'),.5+.4*m)
    col=mix(col,tail,ramp(share.get('tail',0),.3,.7))
    return mix(col,squirrel_face(s,p,share,w,flank,back,belly,rgb('c06a38')),ramp(share.get('head',0),.35,.72))


def striped_skunk(s,body,p,n,share,w):
    black,white=map(rgb,('181516','f1ece0'))
    m=grain(p,40)
    col=np.repeat(black[None],len(p),0)
    centre=np.interp(p[:,0],[-470,-300,-60,130,230],[74,86,62,26,0])
    half=np.interp(p[:,0],[-470,-300,-60,130,230],[30,36,32,28,26])
    stripe=(1-ramp(np.abs(w['az']-centre)+5*m,half-7,half+7))*ramp(n[:,1],.12,.40)
    col=mix(col,white,stripe*part(share,'torso','neck','haunch','shoulder'))
    streak=ramp(np.abs(n[:,2])+.25*m,.35,.75)
    tail=mix(black,white,np.maximum(.85*streak,ramp(w['tail'],.80,.92)))
    col=mix(col,tail,ramp(share.get('tail',0),.3,.7))
    k=s['head_scale']
    dx,dy,az=w['dx']/k,w['dy']/k,w['az']/k
    face=np.repeat(black[None],len(p),0)
    nape=ramp(-dx,18,40)*ramp(dy,6,20)*(1-ramp(az,22,32))
    blaze=(1-ramp(az,3.5,7))*ramp(dy,-14,0)*(1-ramp(dx,96,112))
    face=mix(face,white,np.maximum(nape,blaze))
    face=mix(face,rgb('4a3d3a'),.5*ramp(dx,120,160))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def stone_marten(s,body,p,n,share,w):
    back,flank,belly,feet,cream=map(rgb,('5d412c','8a6446','a58a6c','37261c','f3e9d4'))
    m=grain(p,36)
    col=simple(s,p,n,share,w,back,flank,belly,feet,m,.16)
    bib=ramp(.8*n[:,0]-.75*n[:,1]+.16*m,.30,.55)*ramp(p[:,0],70,150)*part(share,'torso','neck','shoulder')
    col=mix(col,cream,bib)
    col=mix(col,mix(back,feet,ramp(w['tail'],.1,.8)),ramp(share.get('tail',0),.3,.7))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    face=mix(rgb('8d6b4e'),back,.6*ramp(dy,10,44))
    face=mix(face,cream,ramp(np.interp(dx,[-80,20,80,136],[-30,-42,-42,-38])-dy,-3,7))
    face=mix(face,rgb('5a4130'),.6*np.exp(-((dx-72)/26)**2-((dy-4)/12)**2))
    return mix(col,face,ramp(share.get('head',0),.35,.72)*(1-bib*(dx<-50)))


def brushtail_possum(s,body,p,n,share,w):
    back,flank,belly,feet,black=map(rgb,('6a655c','97907f','d9ccb0','4a4038','211c1a'))
    m=grain(p,40)
    col=simple(s,p,n,share,w,back,flank,belly,feet,m)
    col=mix(col,mix(flank,black,ramp(w['tail']+.05*m,.08,.30)),ramp(share.get('tail',0),.3,.7))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    face=mix(flank,back,.6*ramp(dy,10,46))
    face=mix(face,belly,ramp(np.interp(dx,[-80,20,80,136],[-28,-36,-34,-32])-dy,-4,8))
    face=mix(face,rgb('4a4038'),.55*np.exp(-((dx-66)/22)**2-((dy+2)/11)**2))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def ringtail_possum(s,body,p,n,share,w):
    back,flank,belly,feet,white=map(rgb,('5a4a40','96694a','eadfca','8c6850','f4eddf'))
    m=grain(p,40)
    col=simple(s,p,n,share,w,back,flank,belly,feet,m)
    col=mix(col,mix(rgb('4c3a32'),white,ramp(w['tail']+.02*m,.58,.66)),ramp(share.get('tail',0),.3,.7))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    face=mix(flank,back,.7*ramp(dy,8,44))
    face=mix(face,belly,ramp(np.interp(dx,[-80,20,80,136],[-26,-32,-32,-30])-dy,-4,8))
    gap=eye_gap(s,p)
    face=mix(face,white,.45*(1-ramp(np.abs(gap-1.55),.08,.34)))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def virginia_opossum(s,body,p,n,share,w):
    grey,dark,belly,black,white=map(rgb,('a49d92','57504b','cfc7ba','211c1d','f3eee4'))
    m=grain(p,36)
    col=simple(s,p,n,share,w,dark,grey,belly,black,m)
    col=mix(col,black,.75*part(share,'fore','hind'))
    foot=np.where(p[:,0]>0,s['fore']['foot'][0],s['hind']['foot'][0])
    col=mix(col,rgb('d9a79a'),share.get('paw',0)*ramp(p[:,0]-foot,6,26))
    bare=mix(black,rgb('dcb3a6'),ramp(w['tail'],.22,.30))
    bare=bare*(1-.16*ramp(np.sin(w['tail']*300),0,.6))[:,None]
    col=mix(col,bare,ramp(share.get('tail',0),.3,.7))
    k=s['head_scale']
    dx,dy,az=w['dx']/k,w['dy']/k,w['az']/k
    face=mix(white,rgb('d8cfc2'),.4*ramp(dy,10,44)*ramp(-dx,-10,50))
    gap=eye_gap(s,p)
    face=mix(face,black,.85*(1-ramp(gap,1.5,2.2)))
    face=mix(face,dark,.6*(1-ramp(az,7,15))*ramp(dy,22,34)*ramp(-dx,-30,30))
    face=mix(face,rgb('e3b1a4'),.7*ramp(dx,142,162))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def brown_rat(s,body,p,n,share,w):
    back,flank,belly,feet=map(rgb,('5e4a38','8d7257','c0b29d','dba898'))
    m=grain(p,30)
    col=simple(s,p,n,share,w,back,flank,belly,mix(flank,back,.3),m,.22)
    col=mix(col,feet,share.get('paw',0))
    bare=mix(rgb('8f6a5e'),rgb('d3a090'),ramp(-n[:,1],-.3,.6))*(1-.14*ramp(np.sin(w['tail']*420),0,.6))[:,None]
    col=mix(col,bare,ramp(share.get('tail',0),.3,.7)*ramp(w['tail'],.02,.07))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    face=mix(flank,back,.7*ramp(dy,6,42))
    face=mix(face,belly,ramp(np.interp(dx,[-80,20,80,148],[-32,-40,-40,-34])-dy,-4,8))
    face=mix(face,feet,.5*ramp(dx,132,147))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


def european_hedgehog(s,body,p,n,share,w):
    skin,coat_,belly,feet,dark=map(rgb,('4c3a2e','8f745a','b09678','3f3028','30231c'))
    m=grain(p,26)
    col=mix(coat_,belly,ramp(-n[:,1],.1,.7))
    col=mix(col,skin,ramp(w['v'],.36,.50)*part(share,'torso','neck','shoulder','haunch'))
    col=mix(col,feet,part(share,'fore_low','hind_low','paw','tail'))
    k=s['head_scale']
    dx,dy=w['dx']/k,w['dy']/k
    face=mix(rgb('a88b6d'),dark,.85*ramp(dx+.4*dy+4*m,34,82))
    face=mix(face,rgb('c0a586'),.6*ramp(-dx,-30,30)*ramp(-dy,0,30))
    gap=eye_gap(s,p)
    face=mix(face,dark,.6*(1-ramp(gap,1.4,2.2)))
    return mix(col,face,ramp(share.get('head',0),.35,.72))


PAINT={f.__name__:f for f in (red_fox,eurasian_badger,raccoon,cat,dog,grey_squirrel,fox_squirrel,red_squirrel,striped_skunk,
                              stone_marten,brushtail_possum,ringtail_possum,virginia_opossum,brown_rat,european_hedgehog)}


def coat(size,tail,tuft,**over):
    look=dict(cards=8600,wide=11.,width=.30,vary=(.78,1.16),agouti=.28,ticked=.40,tick=rgb('dccfb8').tolist(),tip=1.12,belly=.3,ruff=.9,
        coat=dict(torso=(size,.24),neck=(size*1.05,.27),shoulder=(size*.85,.21),haunch=(size,.23),fore=(size*.55,.17),fore_low=(size*.30,.13),
                  hind=(size*.72,.20),hind_low=(size*.30,.13),paw=(size*.20,.10),head=(size*.42,.17),tail=(tail,tuft)),
        face=(size*.72,size*.48,size*.34,size*.25,size*.17,4.5))
    look.update(over)
    return look


BRUSHY=((0,.12,.35,.75,1.),(.45,.85,1.05,1.05,.8))
SMALL=dict(
    grey_squirrel=coat(40,128,.44,cards=10800,wide=15.,width=.20,fill=2.6,brush=BRUSHY,tick=rgb('f0eadf').tolist(),ticked=.55),
    fox_squirrel=coat(42,128,.44,cards=10800,wide=15.,width=.20,fill=2.6,brush=BRUSHY,tick=rgb('e8b070').tolist(),ticked=.45),
    red_squirrel=coat(40,128,.44,cards=10800,wide=15.,width=.20,fill=2.6,brush=BRUSHY,tick=rgb('d98a52').tolist(),ticked=.35),
    striped_skunk=coat(58,140,.74,cards=10000,wide=13.,fill=3.2,brush=((0,.17,.53,.8,1.),(.48,.83,1.14,1.05,.66)),agouti=.05,ticked=.2,vary=(.82,1.12)),
    stone_marten=coat(42,62,.40,brush=((0,.2,.6,1.),(.6,1.,1.05,.7)),tick=rgb('c0a27e').tolist()),
    brushtail_possum=coat(46,66,.42,brush=((0,.2,.6,1.),(.6,1.,1.05,.8))),
    ringtail_possum=coat(38,14,.16,tick=rgb('d9b48c').tolist()),
    virginia_opossum=coat(64,30,.2,cards=8200,wide=9.,width=.17,brush=((0,.16,.26,.32,1.),(1.,.7,.2,.1,.1)),bare_tail=True,agouti=.42,ticked=.75,tick=rgb('f0ebe0').tolist(),belly=.0),
    brown_rat=coat(32,8,.1,wide=8.,brush=((0,.04,.08,1.),(1.,.5,.2,.2)),bare_tail=True),
    european_hedgehog=coat(40,10,.1,cards=4600,wide=9.,width=.24),
)

LAY={
    'red_fox':dict(cards=10500,wide=13.,width=.27,vary=(.84,1.14),agouti=.16,ticked=.28,tick=rgb('e8c79b').tolist(),tip=1.16,belly=.30,ruff=2.1,
        coat=dict(torso=(56,.26),neck=(66,.32),shoulder=(48,.24),haunch=(52,.25),fore=(30,.20),fore_low=(13,.16),
                  hind=(34,.24),hind_low=(14,.16),paw=(9,.14),head=(16,.20),tail=(78,.34)),
        face=(46,28,16,11,7,5),fill=1.8,brush=((0,.12,.45,.8,1.),(.5,.82,1.22,1.12,.75))),
    'eurasian_badger':dict(cards=10400,wide=11.,width=.22,vary=(.65,1.17),agouti=.32,ticked=.48,tick=rgb('dce2e4').tolist(),tip=1.14,belly=.1,ruff=1.2,
        coat=dict(torso=(84,.24),neck=(66,.26),shoulder=(56,.22),haunch=(76,.23),fore=(34,.20),fore_low=(20,.16),
                  hind=(44,.22),hind_low=(22,.16),paw=(12,.12),head=(16,.18),tail=(74,.30)),
        face=(38,20,13,9,7,5)),
    'raccoon':dict(cards=10400,wide=13.,width=.25,vary=(.74,1.18),agouti=.30,ticked=.50,tick=rgb('d9cfbd').tolist(),tip=1.16,belly=.25,ruff=1.5,
        coat=dict(torso=(72,.28),neck=(62,.32),shoulder=(52,.25),haunch=(66,.27),fore=(32,.20),fore_low=(13,.14),
                  hind=(40,.22),hind_low=(14,.14),paw=(7,.10),head=(16,.20),tail=(60,.36)),
        face=(46,26,15,10,7,5),brush=((0,.15,.6,1.),(.7,1.,1.05,.7))),
    'cat':dict(cards=9800,wide=9.5,width=.34,vary=(.84,1.14),agouti=.10,ticked=.22,tick=rgb('efe0c4').tolist(),tip=1.10,belly=.6,ruff=.9,
        coat=dict(torso=(29,.18),neck=(33,.22),shoulder=(26,.17),haunch=(30,.18),fore=(19,.15),fore_low=(12,.12),
                  hind=(24,.17),hind_low=(12,.12),paw=(8,.10),head=(13,.16),tail=(32,.24)),
        face=(24,17,12,9,6.5,4.5)),
    'dog':dict(cards=10600,wide=12.,width=.29,vary=(.82,1.14),agouti=.18,ticked=.26,tick=rgb('e8caa0').tolist(),tip=1.12,belly=.35,ruff=1.1,
        coat=dict(torso=(52,.23),neck=(72,.30),shoulder=(46,.21),haunch=(56,.23),fore=(26,.17),fore_low=(13,.12),
                  hind=(36,.20),hind_low=(13,.12),paw=(8,.10),head=(14,.17),tail=(84,.36)),
        face=(40,22,13,10,7,5),brush=((0,.15,.6,1.),(.6,1.,1.05,.7))),
}
LAY.update(SMALL)
