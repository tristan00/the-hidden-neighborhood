import math


def head_rows(hx,hy,k,rows):
    return [[hx+x*k,hy+t*k,hy+b*k,h*k] for x,t,b,h in rows]


def red_fox():
    k=1.17
    hx,hy=326,604
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return dict(
        kind='red_fox',hip=488,head_at=[hx,hy],brow=92*k,skull=68*k,head_scale=k,
        torso=[[-488,500,430,18],[-462,532,388,50],[-400,550,352,76],[-310,553,338,88],[-205,548,338,86],
               [-100,543,322,92],[0,540,300,100],[90,546,288,102],[160,552,304,90],[215,556,350,68]],
        torso_mid=.50,spine_knots=[-302,-56,120,196,hx-60],
        neck=[[150,455,98],[208,510,86],[272,570,74]],neck_knots=[125,195,285],neck_flat=.90,
        head=head_rows(hx,hy,k,[[-100,24,-44,30],[-78,44,-58,52],[-40,55,-72,67],[0,54,-76,70],[28,44,-72,62],[50,26,-66,45],
                   [70,9,-61,32],[98,-2,-57,25],[126,-9,-53,20],[146,-16,-47,14]]),
        head_mid=.42,head_power=2.1,head_k=26,head_knots=[hx-105*k,hx-52*k],
        head_blobs=[[at(-16,-28,48),[44*k,34*k,24*k],16],[at(40,22,25),[24*k,11*k,16*k],10],[at(112,-37,12),[26*k,13*k,13*k],9],
                    [at(88,-62),[52*k,13*k,17*k],10]],
        fore=dict(shoulder=[140,405,64],elbow=[82,262,70],wrist=[108,94,68],foot=[114,33,68],
                  scapula=[118,455,60],scapula_r=[56,92,34],r=[50,32,18,16]),
        hind=dict(hip=[-338,446,58],knee=[-258,298,74],hock=[-425,169,68],foot=[-382,33,68],
                  haunch=[-344,412,56],haunch_r=[88,108,44],r=[68,45,22,15]),
        paw=[27,44,18],toes_fore=4,toes_hind=4,
        tail=[[-462,512,0,32],[-552,474,4,43],[-672,380,12,61],[-820,272,30,71],[-975,212,62,63],[-1095,192,96,39],[-1168,188,118,12]],
        tail_bones=['tail_a','tail_b','tail_c'],
        eye=dict(at=at(46,8,38.5),r=14.2,axis=[.76,.14,.78],rim='1c130f',tilt=18,lid=[.10,.035,.012]),
        nose=[*at(146,-25)[:2],0,15],nose_size=[15,12,13],
        mouth=dict(line=[at(141,-42)[:2],at(118,-47)[:2],at(92,-49)[:2],at(68,-46)[:2],at(52,-40)[:2]],depth=3.6),
        ear=dict(at=at(-34,40,44),h=132,w=80,out=40,back=16,shape='point',turn=.62),
        head_split=hx-100*k,head_low=hy-170,head_high=hy+110,head_wide=118,ankle=78,
        bounds=[[-1220,-10,-160],[330,660,180]],step=[8,4.,3.6],keep=[.15,.26,.34],
        whiskers=[.62,.80],muzzle=147*k)



def eurasian_badger():
    k=1.12
    hx,hy=292,322
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return dict(
        kind='eurasian_badger',hip=318,head_at=[hx,hy],brow=88*k,skull=74*k,head_scale=k,loft=40,
        torso=[[-496,330,250,32],[-470,374,196,98],[-405,416,152,150],[-310,436,132,174],[-200,436,124,180],
               [-90,420,120,176],[10,398,122,164],[90,378,130,146],[155,366,146,124],[205,360,170,98]],
        torso_mid=.44,spine_knots=[-302,-56,105,185,hx-60],
        neck=[[140,268,108],[205,296,92],[258,314,78]],neck_knots=[115,185,262],neck_flat=1.,
        head=head_rows(hx,hy,k,[[-100,30,-52,46],[-76,42,-62,64],[-40,47,-68,74],[0,45,-70,72],[34,36,-66,60],[64,22,-60,46],
                   [96,8,-56,36],[132,-4,-53,30],[164,-11,-50,25],[184,-17,-45,17]]),
        head_mid=.45,head_power=2.2,head_k=28,head_knots=[hx-105*k,hx-52*k],
        head_blobs=[[at(-10,-26,52),[46*k,34*k,24*k],16],[at(44,18,30),[26*k,10*k,14*k],10],[at(148,-34,16),[28*k,14*k,14*k],9],
                    [at(98,-53),[68*k,13*k,28*k],14]],
        fore=dict(shoulder=[128,244,104],elbow=[78,160,116],wrist=[104,68,112],foot=[112,28,112],
                  scapula=[104,286,96],scapula_r=[62,82,40],r=[56,42,30,28]),
        hind=dict(hip=[-330,268,104],knee=[-262,180,122],hock=[-366,92,116],foot=[-344,28,116],
                  haunch=[-334,252,100],haunch_r=[92,96,56],r=[70,50,30,27]),
        paw=[41,60,19],toes_fore=5,toes_hind=5,claw_fore=34.,claw_hind=16.,claw='b8a888',
        tail=[[-470,342,0,44],[-540,300,0,42],[-600,232,4,32],[-640,190,6,10]],
        tail_bones=['tail_a','tail_b','tail_c'],
        eye=dict(at=at(66,8,42),r=10.8,axis=[.62,.18,.80],rim='15151b',tilt=10,lid=[.021,.018,.018]),
        nose=[*at(184,-26)[:2],0,17],nose_size=[22,15,15],
        mouth=dict(line=[at(171,-43)[:2],at(150,-47)[:2],at(120,-49)[:2],at(92,-48)[:2],at(74,-45)[:2]],depth=2.4),
        ear=dict(at=at(-34,22,60),h=44,w=58,out=10,back=8,shape='round',turn=.75,cup=.5,colours=('2a2523','4a3f3a','f0ebe0')),
        head_split=hx-100*k,head_low=hy-160,head_high=hy+90,head_wide=122,ankle=58,
        bounds=[[-690,-10,-210],[300,500,230]],step=[9,4.2,3.8],keep=[.16,.28,.34],
        whiskers=[.70,.86],muzzle=184*k)


def raccoon():
    k=1.14
    hx,hy=332,414
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return dict(
        kind='raccoon',hip=372,head_at=[hx,hy],brow=90*k,skull=78*k,head_scale=k,loft=34,
        torso=[[-492,352,276,24],[-466,402,222,76],[-402,452,188,116],[-310,478,172,136],[-210,478,162,140],
               [-105,456,154,132],[0,426,152,120],[85,408,162,108],[150,406,182,94],[205,414,214,78]],
        torso_mid=.45,spine_knots=[-302,-56,105,190,hx-60],
        neck=[[145,318,98],[215,356,86],[282,398,76]],neck_knots=[115,190,288],neck_flat=.96,
        head=head_rows(hx,hy,k,[[-96,26,-46,42],[-74,46,-58,66],[-36,56,-68,80],[4,54,-70,78],[34,43,-66,62],[56,25,-60,42],
                   [76,9,-56,31],[102,-3,-53,26],[128,-10,-50,21],[145,-16,-45,14]]),
        head_mid=.43,head_power=2.15,head_k=26,head_knots=[hx-100*k,hx-52*k],
        head_blobs=[[at(-12,-24,58),[42*k,34*k,24*k],16],[at(38,22,28),[22*k,11*k,15*k],10],[at(112,-35,12),[24*k,13*k,13*k],9],
                    [at(88,-58),[48*k,13*k,18*k],10]],
        fore=dict(shoulder=[132,290,82],elbow=[82,186,92],wrist=[108,72,86],foot=[116,25,86],
                  scapula=[108,342,76],scapula_r=[56,84,36],r=[48,33,20,17]),
        hind=dict(hip=[-330,320,82],knee=[-254,212,102],hock=[-376,112,94],foot=[-350,25,94],
                  haunch=[-338,300,80],haunch_r=[92,106,50],r=[70,46,24,18]),
        paw=[33,64,15],toes_fore=5,toes_hind=5,toe_reach=1.08,claw_fore=11.,claw_hind=10.,claw='4a4038',
        tail=[[-466,374,0,46],[-550,330,4,50],[-665,240,18,52],[-790,178,50,48],[-890,162,90,38],[-955,162,122,12]],
        tail_bones=['tail_a','tail_b','tail_c'],
        eye=dict(at=at(46,8,42),r=13.4,axis=[.78,.14,.74],rim='0d0a0a',tilt=8,lid=[.010,.008,.008]),
        nose=[*at(145,-25)[:2],0,15],nose_size=[17,13,13],
        mouth=dict(line=[at(140,-41)[:2],at(116,-46)[:2],at(92,-48)[:2],at(70,-45)[:2],at(56,-39)[:2]],depth=3.4),
        ear=dict(at=at(-34,38,56),h=78,w=74,out=24,back=10,shape='round',turn=.62,cup=.6,colours=('3a332e','5c5048','ece6da')),
        head_split=hx-98*k,head_low=hy-150,head_high=hy+108,head_wide=130,ankle=56,
        bounds=[[-1010,-10,-200],[310,540,210]],step=[8.5,4.1,3.4],keep=[.16,.27,.34],
        whiskers=[.62,.82],muzzle=145*k)


def cat():
    k=1.25
    hx,hy=384,556
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return dict(
        kind='cat',hip=470,head_at=[hx,hy],brow=96*k,skull=78*k,head_scale=k,
        torso=[[-490,476,416,22],[-464,521,358,71],[-402,539,308,104],[-310,541,284,114],[-205,530,282,108],
               [-100,512,274,102],[0,502,264,106],[90,504,268,102],[160,512,292,88],[215,520,340,70]],
        torso_mid=.48,spine_knots=[-302,-56,120,200,hx-70],
        neck=[[160,418,94],[225,462,86],[292,512,80]],neck_knots=[125,195,295],neck_flat=.94,
        head=head_rows(hx,hy,k,[[-92,14,-42,42],[-74,38,-56,64],[-40,56,-64,79],[-6,58,-68,81],[24,46,-67,71],[40,30,-62,56],
                   [52,14,-55,45],[66,3,-52,39],[79,-4,-48,32],[87,-10,-42,21]]),
        head_mid=.44,head_power=2.1,head_k=26,head_knots=[hx-100*k,hx-52*k],
        head_blobs=[[at(2,-32,54),[34*k,27*k,23*k],14],[at(67,-31,17),[18*k,15*k,18*k],8],[at(59,-50),[21*k,9*k,18*k],8],[at(34,24,30),[20*k,8*k,15*k],9]],
        fore=dict(shoulder=[140,384,66],elbow=[84,252,72],wrist=[108,90,66],foot=[114,32,66],
                  scapula=[118,430,62],scapula_r=[54,90,34],r=[50,34,21,19]),
        hind=dict(hip=[-338,420,62],knee=[-252,290,82],hock=[-404,164,70],foot=[-378,32,70],
                  haunch=[-339,382,66],haunch_r=[106,122,62],r=[80,55,24,20]),
        paw=[34,48,20],toes_fore=4,toes_hind=4,claw_fore=1.,claw_hind=1.,
        tail=[[-466,492,0,36],[-586,434,4,35],[-706,372,18,34],[-844,324,46,33],[-987,302,84,31],[-1116,296,112,19]],
        tail_bones=['tail_a','tail_b','tail_c'],
        eye=dict(at=at(37,7,37.5),r=17.,axis=[.88,.08,.60],rim='2a1e17',tilt=16,lid=[.10,.070,.044]),
        nose=[*at(85,-21)[:2],0,12],nose_size=[12,10,10],
        mouth=dict(line=[at(83,-34)[:2],at(72,-41)[:2],at(59,-44)[:2],at(46,-41)[:2]],depth=3.2,soft=2.1),
        ear=dict(at=at(-26,42,46),h=104,w=98,out=30,back=10,shape='point',turn=.60,colours=('6a5a49','c49a86','ddd0ba')),
        head_split=hx-94*k,head_low=hy-160,head_high=hy+112,head_wide=132,ankle=74,
        bounds=[[-1140,-10,-170],[330,620,180]],step=[8.2,4.1,3.6],keep=[.16,.27,.34],
        whiskers=[.66,.86],muzzle=87*k)


def dog():
    k=1.42
    hx,hy=258,712
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return dict(
        kind='dog',hip=590,head_at=[hx,hy],brow=92*k,skull=66*k,head_scale=k,
        torso=[[-488,596,512,24],[-462,632,450,62],[-400,652,406,92],[-310,654,382,104],[-205,646,374,112],
               [-100,640,354,124],[0,642,312,134],[90,654,280,136],[155,672,302,122],[205,686,374,98]],
        torso_mid=.50,spine_knots=[-302,-56,115,180,hx-60],
        neck=[[135,536,134],[180,608,122],[215,668,106]],neck_knots=[112,165,222],neck_flat=.90,
        head=head_rows(hx,hy,k,[[-98,20,-44,40],[-76,40,-58,56],[-38,50,-68,65],[2,49,-71,66],[32,40,-69,57],[52,24,-65,44],
                   [74,9,-62,35],[106,1,-60,31],[142,-3,-57,28],[162,-8,-51,21],[172,-14,-46,14]]),
        head_mid=.42,head_power=2.25,head_k=30,head_knots=[hx-100*k,hx-52*k],
        head_blobs=[[at(-14,-26,42),[42*k,32*k,22*k],15],[at(40,20,24),[24*k,10*k,15*k],10],[at(134,-38,15),[32*k,16*k,14*k],9],
                    [at(108,-62),[58*k,13*k,20*k],10]],
        fore=dict(shoulder=[144,480,80],elbow=[86,312,84],wrist=[108,112,78],foot=[116,38,78],
                  scapula=[122,540,72],scapula_r=[62,112,38],r=[72,48,31,26]),
        hind=dict(hip=[-338,536,68],knee=[-248,364,88],hock=[-414,210,78],foot=[-382,38,78],
                  haunch=[-344,494,68],haunch_r=[110,142,60],r=[94,60,31,26]),
        paw=[45,60,27],toes_fore=4,toes_hind=4,claw_fore=12.,claw_hind=12.,claw='2a2421',
        tail=[[-462,600,0,44],[-542,548,2,47],[-619,478,10,45],[-699,407,23,39],[-790,362,43,26],[-888,353,60,8]],
        tail_bones=['tail_a','tail_b','tail_c'],
        eye=dict(at=at(43,8,36),r=14.5,axis=[.80,.14,.70],rim='1a1210',tilt=12,lid=[.07,.042,.024]),
        nose=[*at(171,-21)[:2],0,20],nose_size=[21,17,17],
        mouth=dict(line=[at(164,-44)[:2],at(140,-51)[:2],at(108,-55)[:2],at(76,-50)[:2],at(56,-42)[:2]],depth=3.8,soft=2.8),
        ear=dict(at=at(-36,40,40),h=112,w=92,out=24,back=6,shape='point',turn=.41,colours=('33251c','9a745a','c9a37a')),
        head_split=hx-94*k,head_low=hy-200,head_high=hy+120,head_wide=132,ankle=88,
        bounds=[[-930,-10,-190],[320,870,210]],step=[8.6,4.6,4.2],keep=[.15,.26,.34],
        whiskers=[.66,.84],muzzle=172*k)


def squirrel(kind,hip,tail_step,ear,bulk,k=1.):
    k*=1.16
    hx,hy=378,hip+82
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    h=hip/400
    b=bulk
    x,y=-440,hip+10
    path=[[x,y,0,30]]
    for angle,r in zip((150,122,98,78,52,20,-6),(38,44,48,50,48,42,18)):
        x+=tail_step*math.cos(math.radians(angle))
        y+=tail_step*math.sin(math.radians(angle))
        path.append([x,y,0,r])
    return dict(
        kind=kind,hip=hip,head_at=[hx,hy],brow=92*k,skull=70*k,head_scale=k,loft=22,
        torso=[[-488,388*h,300*h,30*b],[-458,444*h,236*h,82*b],[-392,496*h,182*h,126*b],[-300,540*h,158*h,150*b],[-205,552*h,158*h,146*b],
               [-105,536*h,170*h,132*b],[0,500*h,190*h,116*b],[90,462*h,218*h,104*b],[160,458*h,252*h,90*b],[215,466*h,296*h,76*b]],
        torso_mid=.45,spine_knots=[-302,-56,120,200,hx-80],
        neck=[[150,hip*.92,94*b],[225,hip*1.02,86*b],[300,hy-18,82*b]],neck_knots=[120,195,300],neck_flat=.94,
        head=head_rows(hx,hy,k,[[-92,20,-46,46],[-74,42,-60,66],[-38,57,-70,78],[-2,58,-74,78],[32,47,-74,69],[58,31,-70,56],
                   [80,14,-64,43],[96,1,-58,32],[106,-8,-51,21]]),
        head_mid=.44,head_power=2.1,head_k=28,head_knots=[hx-100*k,hx-52*k],
        head_blobs=[[at(12,-34,46),[40*k,30*k,24*k],14],[at(84,-36,16),[20*k,16*k,16*k],8]],
        fore=dict(shoulder=[142,270*h,74*b],elbow=[92,170*h,84*b],wrist=[116,68*h,74*b],foot=[126,20,72*b],
                  scapula=[116,330*h,70*b],scapula_r=[56,84*h,34],r=[42,30,18,15]),
        hind=dict(hip=[-310,300*h,84*b],knee=[-212,186*h,114*b],hock=[-352,98*h,96*b],foot=[-316,20,96*b],
                  haunch=[-306,282*h,86*b],haunch_r=[112,116*h,56],r=[88,56,24,17]),
        paw=[27,68,13],toes_fore=4,toes_hind=5,toe_reach=1.05,claw_fore=15.,claw_hind=14.,claw='3a2a22',
        tail=path,tail_bones=['tail_'+c for c in 'abcdefg'],
        eye=dict(at=at(38,9,55),r=17.5,axis=[.44,.14,.90],rim='20150f',tilt=8,lid=[.45,.36,.26]),
        nose=[*at(106,-26)[:2],0,11],nose_size=[11,10,9],
        mouth=dict(line=[at(100,-43)[:2],at(84,-50)[:2],at(66,-52)[:2],at(52,-48)[:2]],depth=2.8,soft=2.4),
        ear=ear(at),
        head_split=hx-94*k,head_low=hy-150,head_high=hy+106,head_wide=130,ankle=46,
        bounds=[[-960,-10,-200],[330,1120,210]],step=[8.5,4.3,3.4],keep=[.16,.28,.36],
        whiskers=[.62,.86],muzzle=106*k)


def grey_squirrel():
    return squirrel('grey_squirrel',392,136,lambda at:dict(at=at(-34,42,46),h=70,w=62,out=18,back=16,shape='round',turn=.5,colours=('6f675c','a88a76','e4dccd')),1.)


def fox_squirrel():
    return squirrel('fox_squirrel',392,140,lambda at:dict(at=at(-34,42,46),h=68,w=66,out=18,back=16,shape='round',turn=.5,colours=('8a5a34','b88055','e0a868')),1.06)


def red_squirrel():
    return squirrel('red_squirrel',398,144,lambda at:dict(at=at(-34,42,44),h=86,w=54,out=16,back=16,shape='point',turn=.5,colours=('6e2c14','a05c3a','b4532a')),.92)


def slink(kind,hip,k,hx,hy,b,**over):
    h=hip
    spec=dict(
        kind=kind,hip=hip,head_at=[hx,hy],brow=88*k,skull=70*k,head_scale=k,loft=26,
        spine_knots=[-302,-56,115,195,hx-60*k],torso_mid=.47,
        neck_knots=[120,195,hx-70*k],neck_flat=.96,
        head_mid=.45,head_power=2.15,head_k=26,head_knots=[hx-100*k,hx-52*k],
        fore=dict(shoulder=[138,h*.80,74*b],elbow=[88,h*.50,82*b],wrist=[112,h*.20,78*b],foot=[120,22,78*b],
                  scapula=[112,h*.93,68*b],scapula_r=[54,h*.24,34*b],r=[44*b,31*b,20*b,17*b]),
        hind=dict(hip=[-326,h*.86,76*b],knee=[-250,h*.57,94*b],hock=[-370,h*.28,86*b],foot=[-342,22,86*b],
                  haunch=[-332,h*.80,74*b],haunch_r=[92,h*.32,48*b],r=[68*b,44*b,23*b,18*b]),
        toes_fore=5,toes_hind=5,claw_fore=14.,claw_hind=12.,claw='3a3029',
        tail_bones=['tail_a','tail_b','tail_c'],
        head_split=hx-94*k,head_low=hy-130,head_high=hy+100,head_wide=124,ankle=h*.17,
        step=[8.5,4.1,3.5],keep=[.16,.28,.36],whiskers=[.62,.84])
    spec.update(over)
    return spec


def striped_skunk():
    k,hx,hy=1.02,330,300
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return slink('striped_skunk',306,k,hx,hy,1.05,
        torso=[[-492,300,226,26],[-464,350,172,82],[-396,392,134,122],[-300,408,116,138],[-200,402,112,138],[-100,376,110,128],
               [0,344,114,114],[90,322,126,102],[155,314,144,90],[205,316,168,76]],
        neck=[[145,240,88],[215,268,76],[275,288,70]],
        head=head_rows(hx,hy,k,[[-94,22,-46,42],[-74,42,-58,62],[-36,51,-66,72],[4,48,-68,70],[36,38,-65,58],[62,22,-60,44],
                   [92,4,-56,34],[126,-8,-52,28],[152,-14,-47,22],[166,-19,-42,14]]),
        head_blobs=[[at(-8,-26,48),[40*k,32*k,22*k],15],[at(132,-34,14),[26*k,14*k,14*k],9],[at(100,-56),[50*k,12*k,20*k],9]],
        paw=[30,46,15],claw_fore=24.,claw_hind=12.,claw='8d8068',
        tail=[[-470,322,0,32],[-556,404,8,42],[-604,540,16,62],[-596,680,30,71],[-528,792,44,57],[-431,836,58,20]],
        eye=dict(at=at(52,9,46),r=12.,axis=[.62,.16,.78],rim='0d0b0b',tilt=8,lid=[.012,.010,.010]),
        nose=[*at(166,-27)[:2],0,14],nose_size=[16,12,13],
        mouth=dict(line=[at(160,-42)[:2],at(134,-47)[:2],at(104,-49)[:2],at(80,-45)[:2]],depth=3.),
        ear=dict(at=at(-34,26,58),h=36,w=50,out=10,back=6,shape='round',turn=.7,colours=('171415','332a28','2a2425')),
        bounds=[[-690,-10,-190],[320,900,200]],muzzle=166*k)


def stone_marten():
    k,hx,hy=1.06,356,344
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return slink('stone_marten',300,k,hx,hy,.88,
        torso=[[-492,310,250,20],[-464,344,212,58],[-398,372,182,84],[-300,382,170,94],[-200,374,166,92],[-100,356,162,90],
               [0,340,158,92],[90,336,162,92],[155,342,178,82],[210,356,212,68]],
        neck=[[150,266,78],[228,300,68],[298,328,64]],
        head=head_rows(hx,hy,k,[[-94,24,-42,42],[-74,42,-54,62],[-36,50,-62,70],[4,47,-64,67],[36,36,-61,54],[58,20,-56,40],
                   [82,5,-52,31],[106,-5,-49,26],[126,-12,-44,20],[136,-17,-39,13]]),
        head_blobs=[[at(-6,-24,46),[38*k,30*k,20*k],14],[at(108,-33,13),[22*k,12*k,13*k],8],[at(82,-54),[42*k,11*k,17*k],8]],
        paw=[29,46,14],
        tail=[[-468,326,0,28],[-560,296,6,32],[-700,216,24,34],[-850,156,52,34],[-985,142,88,28],[-1050,150,110,10]],
        eye=dict(at=at(46,9,43),r=13.4,axis=[.68,.15,.72],rim='120d0b',tilt=10,lid=[.06,.036,.024]),
        nose=[*at(136,-25)[:2],0,13],nose_size=[14,11,11],
        mouth=dict(line=[at(130,-39)[:2],at(108,-44)[:2],at(84,-46)[:2],at(64,-42)[:2]],depth=3.),
        ear=dict(at=at(-34,30,54),h=62,w=74,out=20,back=8,shape='round',turn=.62,colours=('5a4030','9a7a62','e2d3ba')),
        bounds=[[-1090,-10,-160],[330,460,180]],muzzle=136*k)


def possum(kind,k,hip,b,tail,ear,eye_r):
    hx,hy=346,hip+50
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    h=hip/360
    return slink(kind,hip,k,hx,hy,b*1.04,
        torso=[[-490,346*h,266*h,26*b],[-460,398*h,210*h,82*b],[-394,444*h,168*h,122*b],[-300,466*h,150*h,138*b],[-200,464*h,144*h,138*b],
               [-100,440*h,144*h,128*b],[0,410*h,154*h,114*b],[90,394*h,174*h,102*b],[155,392*h,200*h,90*b],[205,400*h,236*h,78*b]],
        neck=[[148,hip*.86,92*b],[218,hip*.98,84*b],[280,hy-14,78*b]],
        head=head_rows(hx,hy,k,[[-94,22,-44,44],[-74,44,-58,64],[-36,55,-66,75],[4,53,-69,73],[36,42,-67,61],[60,25,-62,46],
                   [84,8,-57,35],[108,-4,-52,27],[126,-12,-46,20],[136,-18,-40,13]]),
        head_blobs=[[at(-4,-26,50),[40*k,32*k,22*k],15],[at(108,-33,13),[22*k,13*k,13*k],8],[at(82,-56),[42*k,11*k,18*k],8]],
        paw=[30,54,14],toe_reach=1.05,claw='4a3c30',
        tail=tail,
        eye=dict(at=at(48,10,47),r=eye_r,axis=[.60,.15,.80],rim='17100d',tilt=8,lid=[.10,.075,.055]),
        nose=[*at(136,-26)[:2],0,13],nose_size=[14,12,11],
        mouth=dict(line=[at(130,-40)[:2],at(108,-46)[:2],at(84,-48)[:2],at(64,-44)[:2]],depth=3.),
        ear=ear(at),
        bounds=[[min(r[0] for r in tail)-40,-10,-190],[330,570,200]],muzzle=136*k)


def brushtail_possum():
    return possum('brushtail_possum',1.08,362,1.,
        [[-464,364,0,36],[-560,328,6,40],[-720,250,20,44],[-900,196,46,44],[-1060,182,84,38],[-1150,196,112,14]],
        lambda at:dict(at=at(-36,36,48),h=126,w=78,out=34,back=14,shape='round',turn=.55,colours=('6c6256','c08c7e','d8cbb8')),18.5)


def ringtail_possum():
    return possum('ringtail_possum',1.04,360,.88,
        [[-462,366,0,30],[-600,300,4,28],[-800,190,-6,23],[-990,140,-24,18],[-1110,196,-44,14],[-1090,272,-56,10],[-1010,262,-58,5]],
        lambda at:dict(at=at(-36,38,50),h=66,w=66,out=22,back=10,shape='round',turn=.55,colours=('5f4a3c','b98d7c','efe6d6')),19.5)


def virginia_opossum():
    k,hx,hy=1.10,318,352
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return slink('virginia_opossum',344,k,hx,hy,1.02,
        torso=[[-490,330,256,26],[-460,382,202,82],[-394,426,162,120],[-300,444,142,134],[-200,440,136,134],[-100,418,136,126],
               [0,392,144,114],[90,378,160,104],[155,374,184,92],[205,380,218,80]],
        neck=[[145,292,92],[210,322,82],[262,340,74]],
        head=head_rows(hx,hy,k,[[-98,20,-44,42],[-78,40,-56,58],[-40,50,-65,67],[0,49,-68,66],[34,39,-66,55],[60,26,-62,44],
                   [94,10,-57,34],[126,-3,-52,26],[150,-12,-46,19],[166,-18,-40,12]]),
        head_blobs=[[at(-8,-26,44),[40*k,30*k,22*k],15],[at(132,-34,12),[28*k,13*k,12*k],8],[at(104,-56),[52*k,11*k,17*k],8]],
        paw=[30,54,14],toe_reach=1.05,claw='c9b8a0',
        tail=[[-460,338,0,36],[-560,328,0,30],[-700,318,0,24],[-860,308,0,19],[-1040,300,0,14],[-1200,296,0,10],[-1330,294,0,4]],
        tail_bones=['tail_'+c for c in 'abcdefgh'],
        eye=dict(at=at(50,9,42),r=14.,axis=[.62,.15,.78],rim='0e0b0b',tilt=8,lid=[.03,.024,.022]),
        nose=[*at(166,-26)[:2],0,14],nose_size=[14,12,12],
        mouth=dict(line=[at(160,-40)[:2],at(134,-46)[:2],at(102,-50)[:2],at(74,-47)[:2],at(56,-42)[:2]],depth=3.),
        ear=dict(at=at(-38,30,48),h=76,w=72,out=24,back=10,shape='round',turn=.55,colours=('1b1719','2b2324','c9b0a4')),
        bounds=[[-1360,-10,-190],[320,540,200]],muzzle=166*k)


def brown_rat():
    k,hx,hy=1.06,336,286
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return slink('brown_rat',272,k,hx,hy,.92,
        torso=[[-490,256,190,24],[-462,304,146,78],[-398,350,112,114],[-300,374,96,130],[-200,374,92,128],[-100,350,96,116],
               [0,320,106,102],[90,304,122,92],[155,300,144,82],[205,304,172,70]],
        neck=[[150,226,82],[218,256,74],[272,276,68]],
        head=head_rows(hx,hy,k,[[-94,20,-44,40],[-74,38,-56,58],[-36,47,-64,66],[4,45,-67,64],[36,36,-65,55],[62,24,-61,45],
                   [92,9,-56,34],[118,-3,-50,25],[138,-12,-44,17],[148,-17,-39,11]]),
        head_blobs=[[at(-4,-28,42),[38*k,30*k,20*k],14],[at(116,-33,12),[24*k,14*k,13*k],8],[at(92,-55),[44*k,10*k,16*k],8]],
        paw=[23,48,11],toe_reach=1.1,claw_fore=9.,claw_hind=10.,claw='d8c0a8',
        tail=[[-462,250,0,26],[-560,236,0,19],[-700,224,0,16],[-880,214,0,13],[-1080,206,0,10],[-1260,202,0,7],[-1410,200,0,3]],
        tail_bones=['tail_'+c for c in 'abcdefgh'],
        eye=dict(at=at(50,12,44),r=15.5,axis=[.50,.20,.84],rim='100b0a',tilt=6,lid=[.10,.07,.05]),
        nose=[*at(148,-24)[:2],0,11],nose_size=[11,10,10],
        mouth=dict(line=[at(142,-38)[:2],at(118,-44)[:2],at(92,-47)[:2],at(72,-43)[:2]],depth=2.8),
        ear=dict(at=at(-34,28,46),h=78,w=74,out=30,back=16,shape='round',turn=.62,thick=2.4,colours=('b08a7a','cf9c8c','c4a08e')),
        bounds=[[-1440,-10,-180],[320,460,190]],muzzle=148*k)


def european_hedgehog():
    k,hx,hy=1.16,330,236
    def at(x,y,z=0):
        return [hx+x*k,hy+y*k,z*k]
    return slink('european_hedgehog',262,k,hx,hy,1.12,
        torso=[[-486,236,140,40],[-456,316,96,112],[-388,378,74,156],[-290,408,64,178],[-190,412,62,184],[-90,398,64,180],
               [10,372,72,164],[100,344,84,140],[165,326,104,116],[215,316,130,92]],
        neck=[[150,206,96],[220,224,84],[268,232,74]],
        head=head_rows(hx,hy,k,[[-94,30,-44,48],[-72,44,-56,62],[-36,48,-64,68],[4,42,-66,62],[36,30,-62,50],[62,14,-56,37],
                   [90,0,-50,26],[114,-10,-45,19],[132,-16,-40,14],[142,-20,-36,9]]),
        head_blobs=[[at(-6,-24,44),[38*k,30*k,20*k],14],[at(86,-48),[44*k,10*k,14*k],8]],
        paw=[26,40,12],claw_fore=16.,claw_hind=14.,claw='8a7560',
        tail=[[-466,150,0,16],[-492,130,0,12],[-514,112,0,9],[-530,98,0,4]],
        eye=dict(at=at(42,8,43),r=13.5,axis=[.60,.16,.78],rim='0e0a09',tilt=6,lid=[.05,.034,.026]),
        nose=[*at(143,-26)[:2],0,12],nose_size=[13,12,13],
        mouth=dict(line=[at(134,-37)[:2],at(112,-42)[:2],at(86,-44)[:2],at(66,-40)[:2]],depth=2.8),
        ear=dict(at=at(-34,20,56),h=46,w=56,out=16,back=4,shape='round',turn=.7,colours=('6a5140','8f6d5a','a58a72')),
        head_low=hy-120,spines=1500,
        bounds=[[-560,-10,-230],[320,500,240]],muzzle=143*k)


SPECS={f.__name__:f for f in (red_fox,eurasian_badger,raccoon,cat,dog,grey_squirrel,fox_squirrel,red_squirrel,striped_skunk,
                              stone_marten,brushtail_possum,ringtail_possum,virginia_opossum,brown_rat,european_hedgehog)}
