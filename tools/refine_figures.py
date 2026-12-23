import argparse
from pathlib import Path

import numpy as np
from scipy.spatial.transform import Rotation


if __package__:
    from .packed_glb import PackedGlb
else:
    from packed_glb import PackedGlb


class Figure(PackedGlb):
    def __init__(self, path):
        super().__init__(path)
        skin = self.doc['skins'][0]
        self.names = [self.nodes[i]['name'] for i in skin['joints']]
        inverse = self.array(skin['inverseBindMatrices']).reshape(-1, 4, 4).transpose(0, 2, 1)
        self.bind = np.linalg.inv(inverse)


def unit(v):
    return v / np.maximum(1e-9, np.linalg.norm(v, axis=-1, keepdims=True))


def gait(f, clip):

    channels = {}
    for channel in clip['channels']:
        target = channel['target']
        sampler = clip['samplers'][channel['sampler']]
        channels[f.nodes[target['node']]['name'],target['path']] = sampler['output']

    name = clip['name']
    running = name == 'run'
    low = name == 'crouch'
    duty = .465 if running else .62 if low else .60
    rest = dict(zip(f.names, f.bind[:,:3,3]))
    basis = dict(zip(f.names, Rotation.from_matrix(f.bind[:,:3,:3])))
    root = f.array(channels['root','translation'])
    t = np.linspace(0,1,len(root))
    legs = []
    for fore in (True,False):
        for right in (False,True):
            names = ('fore_upper','fore_lower','fore_paw') if fore else ('hind_thigh','hind_shin','hind_foot')
            a,b,c = [n+('_r' if right else '_l') for n in names]
            u,v = (rest[b]-rest[a])[:2], (rest[c]-rest[b])[:2]
            phase = (0 if fore else .50)+.14*right if running else .25*fore+.50*right
            legs.append((a,b,c,u,v,fore,(t+phase)%1))
    length = min(np.linalg.norm(u)+np.linalg.norm(v) for _,_,_,u,v,_,_ in legs)
    half = length*(.51 if running else .225 if low else .245)
    beat = np.cos(4*np.pi*(t-(.32 if running else .05)))
    bob = length*((-.245 if running else -.22 if low else -.11)+(.045 if running else .013)*beat)
    root[:,1] = rest['root'][1] + bob

    def rotate(joint,parent,angle):
        q = (basis[parent].inv()*Rotation.from_euler('z',angle[:,None])*basis[joint]).as_quat()
        q[1:] *= np.cumprod(np.where((q[1:]*q[:-1]).sum(1)<0,-1,1))[:,None]
        f.array(channels[joint,'rotation'])[:] = q

    for a,b,c,u,v,fore,p in legs:
        l1,l2 = np.linalg.norm(u),np.linalg.norm(v)
        swing = np.clip((p-duty)/(1-duty),0,1)
        roll = np.sin(np.pi*swing)
        progress = np.clip((swing-.09)/.82,0,1)
        progress = progress**3*(10-15*progress+6*progress**2)
        ceiling = .985*(l1+l2)
        y = np.clip(u[1]+v[1]-bob,-.91*(l1+l2),-.34*(l1+l2))
        margin = max(0,np.sqrt(ceiling**2-np.min(y)**2)-half*1.18)
        x = np.clip(u[0]+v[0],-margin,margin)+half*(1-2*(p-progress)/duty)
        y += length*(.29 if running else .15 if low else .21)*roll**1.45
        r = np.clip(np.hypot(x,y),abs(l1-l2)+.00001,ceiling)
        angle = np.arctan2(y,x)
        flex = np.arccos(np.clip((l1*l1+r*r-l2*l2)/(2*l1*r),-1,1))
        upper = angle + (-flex if fore else flex)
        lower = np.arctan2(r*np.sin(angle)-l1*np.sin(upper),r*np.cos(angle)-l1*np.cos(upper))
        du = upper-np.arctan2(u[1],u[0])
        dv = lower-np.arctan2(v[1],v[0])
        rotate(a,'chest' if fore else 'root',du)
        rotate(b,a,dv-du)
        rotate(c,b,-dv-.18*roll**2*np.cos(np.pi*swing))


def plant(f, clip):
    from scipy.ndimage import gaussian_filter1d

    values = {}
    for channel in clip['channels']:
        target = channel['target']
        values[target['node'], target['path']] = f.array(clip['samplers'][channel['sampler']]['output'])
    parents = {c:i for i,n in enumerate(f.nodes) for c in n.get('children',[])}
    joints = f.doc['skins'][0]['joints']
    world = {}
    for j in joints:
        translation = values[j,'translation']
        mat = np.tile(np.eye(4),(len(translation),1,1))
        mat[:,:3,:3] = Rotation.from_quat(values[j,'rotation']).as_matrix()
        mat[:,:3,3] = translation
        world[j] = world.get(parents[j],np.eye(4)) @ mat
    matrices = np.stack(list(world.values()),axis=1) @ np.linalg.inv(f.bind)
    attr = f.doc['meshes'][0]['primitives'][0]['attributes']
    p, w, j = [f.array(attr[k]) for k in ('POSITION','WEIGHTS_0','JOINTS_0')]
    support = np.array([n.startswith(('hind_', 'fore_')) for n in f.names])[j[:,0]]
    points = np.c_[p[support],np.ones(support.sum())]
    local = np.zeros((len(joints),4,len(points)))
    for k in range(4):
        local[j[support,k],:,np.arange(len(points))] += points*w[support,k,None]
    heights = matrices[:,:,1,:].reshape(len(matrices),-1) @ local.reshape(-1,len(points))
    floor = heights.min(axis=1)
    smooth = gaussian_filter1d(floor[:-1],max(.55,len(floor)*.012),mode='wrap')
    limit = .008 * np.ptp(p[:,1])
    smooth = np.minimum(smooth, smooth.min()+limit)
    values[joints[0],'translation'][:,1] += .0005 - np.r_[smooth,smooth[0]]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output',type=Path)
    parser.add_argument('--source',type=Path,default=Path('assets/models/figures'))
    args = parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=True)
    for path in sorted(args.source.glob('*.glb')):
        f = Figure(path)
        if 'blink' in f.names or 'upper_lid_l' in f.names or 'fore_paw_l' not in f.names:
            continue
        for clip in f.doc['animations']:
            if clip['name'] in ('walk','run','crouch'):
                gait(f,clip)
                plant(f,clip)
        f.save(args.output/path.name)


if __name__ == '__main__':
    main()
