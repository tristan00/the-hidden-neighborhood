from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates

WORLD = Path(__file__).resolve().parents[1]/'assets'/'textures'/'world'
SIZE = 2048


def save(name, image):
    Image.fromarray(np.uint8(np.clip(image, 0, 1)*255+.5)).save(WORLD/name)


def noise(rng, sigma, size=SIZE):
    field = gaussian_filter(rng.standard_normal((size, size)), sigma, mode='wrap')
    return field/field.std()


def normals(height, metres, depth):
    scale = depth*height.shape[0]/metres
    dx = (np.roll(height, -1, 1)-np.roll(height, 1, 1))*.5*scale
    dy = (np.roll(height, -1, 0)-np.roll(height, 1, 0))*.5*scale
    n = np.stack([-dx, dy, np.ones_like(dx)], 2)
    return n/np.linalg.norm(n, axis=2, keepdims=True)*.5+.5


def write(name, albedo, mean, height, metres, depth, rough, shade):
    lin = albedo*(np.array(mean)/255./albedo.mean((0, 1)))
    save(f'{name}_albedo.png', lin)
    save(f'{name}_normal.png', normals(height, metres, depth))
    save(f'{name}_orm.png', np.stack([shade, rough, np.zeros_like(rough)], 2))


def brick():
    rng = np.random.default_rng(1871)
    across, courses, metres = 8, 24, 1.8
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(float)
    wobble_x, wobble_y = noise(rng, 22), noise(rng, 26)
    edge = noise(rng, 3.2)
    px, py = x+wobble_x*1.1+edge*.5, y+wobble_y*1.0+edge*.5
    ch, cw = SIZE/courses, SIZE/across
    row = np.floor(py/ch).astype(int) % courses
    fy = (py/ch) % 1.
    sx = px/cw+.5*(row % 2)
    col = np.floor(sx).astype(int) % across
    fx = sx % 1.
    ident = row*across+col
    joint = .010/metres*SIZE*.5
    d = np.minimum(np.minimum(fx, 1-fx)*cw, np.minimum(fy, 1-fy)*ch)-joint
    face = np.clip(d/4.5, 0, 1)
    face = face*face*(3-2*face)
    n = across*courses
    tone = rng.normal(0, 1, n)[ident]
    warm = rng.normal(0, 1, n)[ident]
    burnt = (rng.random(n) < .07)[ident]
    tilt = rng.normal(0, 1, (2, n))
    grain, pores, mottled = noise(rng, .9), noise(rng, 2.4), noise(rng, 15)
    base = np.array([.655, .425, .300])*np.ones((SIZE, SIZE, 1))
    base = base*(1+.075*tone+.030*mottled+.028*grain-.050*np.clip(pores-1.3, 0, 2))[..., None]
    base = base*(1+warm[..., None]*np.array([.012, -.018, -.034]))
    base = np.where(burnt[..., None], base*np.array([.74, .71, .78]), base)
    mortar = np.array([.690, .650, .580])*(1+.035*grain+.05*noise(rng, 6))[..., None]
    albedo = mortar*(1-face[..., None])+base*face[..., None]
    albedo = albedo*(1-.10*np.exp(-(d/3.)**2))[..., None]
    lean = tilt[0][ident]*(fx-.5)+tilt[1][ident]*(fy-.5)
    height = face*(1+.10*lean+.020*mottled)+.016*grain*face-.05*np.clip(pores-1.4, 0, 2)*face+.03*(1-face)*grain
    write('brick', albedo, (172.67, 116.31, 83.03), gaussian_filter(height, .8, mode='wrap'), metres, .0034, .86+.06*(1-face)+.015*grain, .80+.20*face)


def paint():
    rng = np.random.default_rng(2207)
    stipple, soft, drift = noise(rng, 2.6), noise(rng, 7), noise(rng, 190)
    albedo = np.ones((SIZE, SIZE, 3))*(1+.006*stipple+.012*drift)[..., None]
    write('paint', albedo, (170.71, 162.93, 159.74), stipple*.6+soft*.4, 2.4, .00016, .90+.008*stipple, np.ones((SIZE, SIZE)))


if __name__ == '__main__':
    brick()
    paint()
