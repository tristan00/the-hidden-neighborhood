from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, zoom

WORLD = Path(__file__).resolve().parents[1]/'assets'/'textures'/'world'


def load(name):
    return np.array(Image.open(WORLD/name).convert('RGB'),float)/255.


def save(name,image):
    Image.fromarray(np.uint8(np.clip(image,0,1)*255+.5)).save(WORLD/name)


def soft(image,sigma):
    return np.stack([gaussian_filter(image[:,:,i],sigma,mode='wrap') for i in range(3)],axis=2)


def concrete():
    rng=np.random.default_rng(4107)
    source=load('concrete_albedo.png')
    grain=load('asphalt_albedo.png')
    mean=source.mean((0,1))
    broad=soft(source,70)
    broad=mean+(broad-broad.mean((0,1)))*.85
    fine=grain-soft(grain,9)
    fine=fine.mean(2,keepdims=True)/fine.std()
    h,w=source.shape[:2]
    broom=gaussian_filter(rng.normal(size=(h,w)),(.7,46),mode='wrap')
    broom/=broom.std()
    stain=gaussian_filter(rng.normal(size=(h,w)),(26,26),mode='wrap')
    stain/=stain.std()
    tone=1+.052*fine+.020*broom[:,:,None]+.030*stain[:,:,None]
    pits=gaussian_filter((rng.random((h,w))>.99965).astype(float),1.5,mode='wrap')
    pits/=pits.max()
    save('concrete_albedo.png',broad*tone*(1-.42*pits[:,:,None]))
    height=1.05*broom+.55*gaussian_filter(rng.normal(size=(h,w)),1.1,mode='wrap')/.25-7*pits
    dy,dx=[(np.roll(height,-1,i)-np.roll(height,1,i))*.5 for i in (0,1)]
    base=load('asphalt_normal.png')*2-1
    normal=np.stack([base[:,:,0]*.9-dx*.045,base[:,:,1]*.9+dy*.045,base[:,:,2]],axis=2)
    normal/=np.linalg.norm(normal,axis=2,keepdims=True)
    save('concrete_normal.png',normal*.5+.5)


def worn_grass():
    rng = np.random.default_rng(8051)
    soil = load('soil_albedo.png')
    h, w = soil.shape[:2]
    wear = np.zeros((h, w), dtype=np.float32)
    for rows, cols, gain in ((13, 7, .74), (29, 19, .54), (59, 47, .32), (192, 110, .24), (551, 471, .17), (225, 974, .18)):
        noise = rng.standard_normal((rows, cols), dtype=np.float32)
        wear += gain * zoom(noise, (h/rows, w/cols), mode='grid-wrap', grid_mode=True, order=3)
    bare = wear > np.quantile(wear, .82)
    margin = gaussian_filter(bare.astype(np.float32), 5, mode='wrap')
    soil *= (.69 + .26 * margin[:, :, None]) * [1.14, .93, .79]
    leaf = np.zeros_like(wear)
    dy, dx = np.mgrid[-52:53, -52:53]
    for _ in range(180):
        y, x = rng.integers((h, w))
        if wear[y, x] < .25:
            continue
        angle = rng.uniform(0, np.pi * 2)
        length = rng.uniform(42, 95)
        u = (dx*np.cos(angle) + dy*np.sin(angle)) / length + .5
        v = (dy*np.cos(angle) - dx*np.sin(angle)) / (length*rng.uniform(.12, .29))
        fold = np.abs(v + .23*np.sin(u*4))
        shape = np.sin(np.pi * np.clip(u, 0, 1)**.78) * (.91 + .09*np.sin(u*33))
        inside = fold < shape
        index = ((dy[inside]+y) % h, (dx[inside]+x) % w)
        vein = np.exp(-180*fold[inside]**2)
        leaf[index] = .45 + .75*fold[inside] + .26*vein
        tint = rng.choice([[.45,.33,.18], [.36,.34,.18], [.51,.40,.24]])
        tone = .76 + .23*u[inside] + .22*vein + .20*soil[index][:, 0]
        soil[index] = tint * tone[:, None]
    mask = bare | (leaf > 0)
    for channel in ('albedo', 'normal', 'orm'):
        name = f'grass_{channel}.png'
        grass = load(name)
        source = soil if channel == 'albedo' else load(f'soil_{channel}.png')
        if channel == 'normal':
            relief = gaussian_filter(leaf, 1.0, mode='wrap')
            normal = source * 2 - 1
            for axis in (0, 1):
                slope = np.roll(relief, -1, axis) - np.roll(relief, 1, axis)
                normal[:, :, 1-axis] += (.48 if axis == 0 else -.48) * slope
            source = normal / np.linalg.norm(normal, axis=2, keepdims=True) * .5 + .5
        if channel == 'orm':
            source[:, :, 0] *= .77 + .23 * margin
            source[leaf > 0] = [.90, .79, 0]
        grass[mask] = source[mask]
        save(name, grass)


if __name__=='__main__':
    concrete()
    worn_grass()
