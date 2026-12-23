import argparse
from pathlib import Path

import numpy as np
from scipy.ndimage import gaussian_filter
from scipy.sparse import coo_matrix

if __package__:
    from .packed_glb import PackedGlb
    from .refine_vehicles import texture
else:
    from packed_glb import PackedGlb
    from refine_vehicles import texture


def unit(v):
    return v/np.maximum(np.linalg.norm(v, axis=1, keepdims=True), 1e-9)


def faired(points, normals, faces, crease=38., spread=.16, rounds=14):
    limit = np.cos(np.radians(crease))
    a, b, c = (points[faces[:, k]] for k in range(3))
    cross = np.cross(b-a, c-a)
    flat = unit(cross)
    outward = np.sign((flat*normals[faces].mean(1)).sum(1))
    outward[outward == 0] = 1
    flat = flat*outward[:, None]
    area = np.linalg.norm(cross, axis=1)
    _, weld = np.unique(np.round(points, 4), axis=0, return_inverse=True)
    weld = weld.ravel()
    corner_face = np.repeat(np.arange(len(faces)), 3)
    corner_vert = faces.ravel()
    order = np.argsort(weld[corner_vert], kind='stable')
    groups = np.split(order, np.flatnonzero(np.diff(weld[corner_vert][order]))+1)
    result = np.zeros((len(corner_vert), 3))
    for group in groups:
        near = flat[corner_face[group]]
        weight = area[corner_face[group]]
        same = near@near.T >= limit
        result[group] = (same*weight[None, :])@near
    result = unit(result)
    vertex = np.zeros_like(points)
    np.add.at(vertex, corner_vert, result)
    vertex = unit(vertex)
    i, j = faces[:, [0, 1, 2, 1, 2, 0]].ravel(), faces[:, [1, 2, 0, 0, 1, 2]].ravel()
    twins = np.argsort(weld, kind='stable')
    pair = weld[twins[1:]] == weld[twins[:-1]]
    i = np.concatenate([i, twins[1:][pair], twins[:-1][pair]])
    j = np.concatenate([j, twins[:-1][pair], twins[1:][pair]])
    length = np.linalg.norm(points[i]-points[j], axis=1)
    close = np.exp(-(length/spread)**2)
    for _ in range(rounds):
        agree = (vertex[i]*vertex[j]).sum(1)
        w = close*np.clip((agree-limit)/(1-limit), 0, 1)
        links = coo_matrix((w, (i, j)), shape=(len(points), len(points))).tocsr()
        vertex = unit(vertex+links@vertex)
    return vertex


def tyre_contact(model):
    doc = model.doc
    if not any(i.get('name') == 'tyre_alb' for i in doc['images']):
        return
    for mesh in doc['meshes']:
        for prim in mesh['primitives']:
            if doc['materials'][prim['material']]['name'] != 'tyre':
                continue
            attrs = prim['attributes']
            points = model.array(attrs['POSITION']).copy()
            normals = model.array(attrs['NORMAL']).copy()
            radius = points[:, 1].max()*.5
            patch = points[:, 1] < .038*radius
            points[patch, 1] = 0
            normals[patch, 2] = 0
            model.replace(attrs['POSITION'], points)
            model.replace(attrs['NORMAL'], unit(normals))
    n = 384
    y, x = np.mgrid[:n, :n]/n
    grain = np.random.default_rng(501).normal(size=x.shape)
    shoulder = abs(y-.5)
    groove = (abs(shoulder-.13)<.012) | (shoulder<.009)
    siping = (np.sin(2*np.pi*(x*54+shoulder*3.8))>.85) & (shoulder<.27)
    bead = (abs(shoulder-.455)<.009) | (abs(shoulder-.365)<.006)
    rubber = .165+.012*grain+.032*bead-.072*groove-.035*siping
    streak = gaussian_filter(grain, (2, 7), mode='wrap')
    dust = np.exp(-((shoulder-.30)/.077)**2)*np.clip(.50+4*streak+.20*grain, 0, 1)
    pigment = rubber[:, :, None]*[.97, .99, 1]+dust[:, :, None]*[.17, .105, .047]
    contact = np.clip((abs(x-.5)-.03)/.095, 0, 1)
    texture(model, 'tyre_alb', pigment*(.46+.54*contact[:, :, None]))


def fair(path):
    model = PackedGlb(path)
    tyre_contact(model)
    doc = model.doc
    for mesh in doc['meshes']:
        for prim in mesh['primitives']:
            if doc['materials'][prim['material']]['name'] != 'body_paint':
                continue
            points = model.array(prim['attributes']['POSITION']).astype(float)
            normals = model.array(prim['attributes']['NORMAL']).astype(float)
            faces = model.array(prim['indices']).astype(int).reshape(-1, 3)
            smooth = faired(points, normals, faces)
            before = unit(normals)
            smooth = np.where((smooth*before).sum(1, keepdims=True) < .5, before, smooth)
            model.replace(prim['attributes']['NORMAL'], smooth)
            turned = np.degrees(np.arccos(np.clip((smooth*before).sum(1), -1, 1)))
            print(path.stem, len(points), 'mean turn', turned.mean().round(1), 'most', turned.max().round(1))
    return model


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('vehicles', nargs='*', default=['saloon', 'suv', 'hatchback', 'pickup', 'van'])
    folder = Path(__file__).resolve().parents[1]/'assets'/'models'/'vehicles'
    for name in parser.parse_args().vehicles:
        path = folder/f'{name}.glb'
        fair(path).save(path)
