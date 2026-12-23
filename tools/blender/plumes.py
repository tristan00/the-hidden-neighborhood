import numpy as np

from coats import ramp, unit


SIZE={'torso':1.,'neck':.62,'head':.36}
LAY=dict(vary=(.86,1.13),agouti=0.,ticked=0.,tick=[1.,1.,1.],tip=1.10)


def fur(s,p,share):
    length=np.zeros(len(p))
    for tag,w in share.items():
        length+=w*SIZE[tag]*s['feather']
    centres=np.array([row[:2] for row in s['rows']])
    back=unit(centres[:-1]-centres[1:])
    mids=(centres[:-1]+centres[1:])*.5
    near=np.exp(-((p[:,None,:2]-mids[None])**2).sum(2)/(2*52.**2))+1e-12
    flow=np.concatenate([(near@back)/near.sum(1,keepdims=True),np.zeros((len(p),1))],1)
    flow[:,1]-=.12
    x,y,z=s['eye']
    gap=np.linalg.norm(np.stack([p[:,0]-x,p[:,1]-y,np.abs(p[:,2])-z],1),axis=1)
    density=ramp(gap,s['ring']*1.25,s['ring']*1.8)
    beak=s['beak']
    density=density*(1-ramp(p[:,0],beak[0]-16,beak[0]+6)*np.exp(-((p[:,1]-beak[1])/38)**4))
    return dict(length=length,width=length*.70,lift=np.full(len(p),.07),flow=unit(flow),density=density,droop=np.zeros(len(p)))
