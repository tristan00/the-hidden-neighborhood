from pathlib import Path

import bpy
import numpy as np
import openvdb

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT/'assets/models/props/den_burrow.glb'
STEP = .016
rng = np.random.default_rng(512)


def soft_min(a, b, k):
    h = np.clip(.5+.5*(b-a)/k, 0, 1)
    return b+(a-b)*h-k*h*(1-h)


def blob(p, c, r):
    q = (p-np.array(c))/np.array(r)
    n = np.linalg.norm(q, axis=-1)
    return n*(n-1)/np.maximum(np.linalg.norm(q/np.array(r), axis=-1), 1e-6)


def tunnel(p, grow=0.):
    a, b = np.array([-.018, .70, .188]), np.array([.03, -.40, .152])
    s = np.array([1., 1., 1.32])
    q, a, b = p*s, a*s, b*s
    t = np.clip(((q-a)@(b-a))/((b-a)@(b-a)), 0, 1)
    r = .224-.073*t+grow
    return np.linalg.norm(q-a-t[..., None]*(b-a), axis=-1)-r


WAVES = [(rng.normal(size=3), rng.uniform(0, 6.28), f) for f in (4., 6., 9., 13., 19., 27.) for _ in range(5)]


def lumps(p):
    out = 0
    for d, phase, f in WAVES:
        d = d/np.linalg.norm(d)
        out = out+np.sin(p@d*f+phase)/f
    return out*.030


def field(p):
    d = blob(p, (-.04, -.075, -.09), (.64, .565, .53))
    d = soft_min(d, blob(p, (-.34, .165, -.10), (.32, .43, .37)), .12)
    d = soft_min(d, blob(p, (.36, .12, -.10), (.34, .44, .35)), .12)
    d = soft_min(d, blob(p, (.03, .06, -.12), (.78, .80, .19)), .08)
    d = soft_min(d, blob(p, (.01, .68, -.13), (.55, .68, .18)), .08)
    d = soft_min(d, blob(p, (-.29, .59, -.05), (.20, .42, .16)), .07)
    d = soft_min(d, blob(p, (.29, .52, -.04), (.21, .38, .135)), .07)
    rough = lumps(p)
    d = -soft_min(rough-d, tunnel(p)+.25*rough, .055)
    x, y, z = np.moveaxis(p, -1, 0)
    track = np.hypot((x+.025*np.sin(7*y))/.30, (y-.40)/1.02)
    floor = .046-.033*track**2-.043*track**6+.18*rough
    return soft_min(d, z-floor, .028)


def normals(p, e=.006):
    g = np.stack([field(p+o)-field(p-o) for o in np.eye(3)*e], -1)
    return g/np.maximum(np.linalg.norm(g, axis=-1, keepdims=True), 1e-9)


def earth():
    lo, hi = np.array([-.86, -.80, -.06]), np.array([.88, 1.45, .56])
    axes = [np.arange(l, h, STEP) for l, h in zip(lo, hi)]
    grid = np.stack(np.meshgrid(*axes, indexing='ij'), -1)
    values = np.stack([field(plane) for plane in grid])
    volume = openvdb.FloatGrid(1e3)
    volume.copyFromArray(np.clip(values, -.08, .08).astype(np.float32))
    points, quads = volume.convertToQuads(0.)
    points = points*STEP+lo
    keep = points[quads][:, :, 2].min(1) > -.018
    return points, quads[keep]


def material(name, colour, rough, images=None):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    tree = mat.node_tree
    shade = tree.nodes['Principled BSDF']
    shade.inputs['Base Color'].default_value = (*colour, 1)
    shade.inputs['Roughness'].default_value = rough
    if images:
        for path, socket, data in images:
            image = bpy.data.images.load(str(path))
            image.scale(1024, 1024)
            image.pack()
            node = tree.nodes.new('ShaderNodeTexImage')
            node.image = image
            if data:
                image.colorspace_settings.name = 'Non-Color'
                bump = tree.nodes.new('ShaderNodeNormalMap')
                tree.links.new(node.outputs['Color'], bump.inputs['Color'])
                tree.links.new(bump.outputs['Normal'], shade.inputs['Normal'])
            else:
                tree.links.new(node.outputs['Color'], shade.inputs['Base Color'])
    return mat


def build(name, points, faces, uv, colour, mat):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(points.tolist(), [], faces.tolist())
    layer = mesh.uv_layers.new(name='UVMap')
    index = np.array([l.vertex_index for l in mesh.loops])
    layer.data.foreach_set('uv', uv[index].ravel())
    tint = mesh.color_attributes.new('Col', 'FLOAT_COLOR', 'POINT')
    tint.data.foreach_set('color', colour.ravel())
    mesh.materials.append(mat)
    for face in mesh.polygons:
        face.use_smooth = True
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    return obj


def tubes(paths, sides=6):
    points, faces, uv, colour = [], [], [], []
    for path, radii, tone in paths:
        path = np.array(path)
        t = np.gradient(path, axis=0)
        t /= np.linalg.norm(t, axis=1, keepdims=True)
        side = np.cross(t, [0, 0, 1.])+1e-6
        side /= np.linalg.norm(side, axis=1, keepdims=True)
        up = np.cross(side, t)
        base = len(points)
        for i, (c, r) in enumerate(zip(path, radii)):
            for k in range(sides):
                a = 6.283*k/sides
                points.append(c+r*(np.cos(a)*side[i]+np.sin(a)*up[i]))
                uv.append([k/sides, i*.3])
                shade = np.clip((tunnel(c[None])[0]+.10)/.10, .15, 1.)
                colour.append([*(np.array(tone)*shade), shade])
                if i:
                    p, q = base+(i-1)*sides+k, base+(i-1)*sides+(k+1) % sides
                    faces.append([p, p+sides, q+sides, q])
    return np.array(points), np.array(faces), np.array(uv), np.array(colour)


def drape(p):
    z = np.linspace(.56, -.04, 121)
    line = np.stack([np.full_like(z, p[0]), np.full_like(z, p[1]), z], -1)
    inside = np.nonzero(field(line) < 0)[0]
    return z[inside[0]] if len(inside) else 0.


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    points, quads = earth()
    mesh = bpy.data.meshes.new('raw')
    mesh.from_pydata(points.tolist(), [], quads.tolist())
    raw = bpy.data.objects.new('raw', mesh)
    bpy.context.collection.objects.link(raw)
    slim = raw.modifiers.new('slim', 'DECIMATE')
    slim.ratio = .168
    done = raw.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    done.calc_loop_triangles()
    p = np.array([v.co[:] for v in done.vertices])
    f = np.array([t.vertices[:] for t in done.loop_triangles])
    used, f = np.unique(f, return_inverse=True)
    p, f = p[used], f.reshape(-1, 3)
    n = normals(p)
    a, b, c = p[f].transpose(1, 0, 2)
    flip = (np.cross(b-a, c-a)*n[f].mean(1)).sum(1) < 0
    f[flip] = f[flip][:, ::-1]
    bpy.data.objects.remove(raw)
    x, y, z = p.T
    deep = np.clip((tunnel(p)-.01)/.075, 0, 1)
    along = np.clip((y+.012)/.56, 0, 1)
    light = deep+(1-deep)*(.018+.982*along**2.7)
    track = np.exp(-((x+.025*np.sin(7*y))/.155)**2)*np.clip((y-.28)/.42, 0, 1)
    dry, damp = np.array([.62, .52, .41]), np.array([.34, .27, .21])
    noise = lumps(p)
    tone = damp+(dry-damp)*np.clip(.56+11*noise+.22*track, 0, 1)[:, None]
    fringe = np.clip((.13-z+noise*2)/.14, 0, 1)*np.clip((abs(x)+.34*abs(y)-.32)/.23, 0, 1)
    tone *= 1-fringe[:, None]*np.array([.54, .14, .43])
    colour = np.column_stack([np.clip(tone*1.75*light[:, None], 0, 1), np.clip(.25+.75*light, 0, 1)])
    world = ROOT/'assets/textures/world'
    soil = material('soil', (1, 1, 1), .95, [(world/'soil_albedo.png', 'c', False), (world/'soil_normal.png', 'n', True)])
    uv = np.stack([p[:, 0]*.75+.31*p[:, 2], p[:, 1]*.75+.52*p[:, 2]], 1)
    build('earth', p, f, uv, colour, soil)
    paths = []
    for x0, x1, lift in ((-.46, -.24, .016), (.14, .30, .010), (.48, .37, .007)):
        t = np.linspace(0, 1, 15)
        line = []
        for u in t:
            q = [x0+(x1-x0)*u+.035*np.sin(9*u+x0*7), -.23+.86*u+.03*np.cos(7*u)]
            line.append([*q, drape(q)+lift*np.sin(np.pi*u)-.010])
        paths.append((line, np.interp(t, [0, .5, 1], [.029, .017, .004]), (.16, .10, .062)))
        for k, dx in ((6, .16*np.sign(x1)), (10, -.075*np.sign(x1))):
            fork = [line[k]]
            for u in (.28, .60, .85, 1.):
                q = [line[k][0]+dx*u, line[k][1]+.145*u+.015*np.sin(8*u)]
                fork.append([*q, drape(q)+.004-.012*u**3])
            paths.append((fork, [.009, .007, .005, .003, .001], (.19, .12, .071)))
    for x in (-.16, -.135, .11, .145):
        y = .208
        while y < .40 and drape([x, y+.01]) > .26:
            y += .01
        top = np.array([x, y, drape([x, y])-.012])
        drop = rng.uniform(.045, .086)
        paths.append(([top, top+[.01, .023, -drop*.4], top+[.016*np.sign(x), .03, -drop]], [.006, .004, .001], (.20, .125, .071)))
    build('roots', *tubes(paths), material('wood_bark', (1, 1, 1), .92))
    blades, faces, uvs, tints = [], [], [], []
    for blade in range(200):
        if blade % 4 == 0:
            a, reach = rng.uniform(0, 6.283), rng.uniform(.49, .77)
            centre = np.array([np.cos(a)*reach, np.sin(a)*reach])
            if abs(centre[0]) < .34 and centre[1] > .18:
                centre = np.array([rng.choice([-1, 1])*rng.uniform(.24, .47), rng.uniform(.54, 1.03)])
        q = centre+rng.normal(0, .012, 2)
        angle = a+rng.uniform(-1.1, 1.1)
        z = drape(q)
        way = np.array([np.cos(angle), np.sin(angle), 0.])
        across = np.array([-way[1], way[0], 0.])
        tall, wide, lean = rng.uniform(.055, .145), rng.uniform(.003, .007), rng.uniform(.2, .95)
        root = np.array([*q, max(z-.01, -.018)])
        base = len(blades)
        for u, w in ((0, 1.), (.55, .8), (1., 0.)):
            spot = root+np.array([0, 0, tall*(u-.25*lean*u*u)])+way*tall*lean*u*u
            for s in ((-1, 1) if w else (0,)):
                blades.append(spot+across*wide*w*s)
                uvs.append([.5+.5*s, u])
                tone = np.array([.086, .16, .046])*(.40+.78*u)*rng.uniform(.8, 1.15)
                tints.append([*tone, 1.])
        faces += [[base, base+1, base+3], [base, base+3, base+2], [base+2, base+3, base+4]]
    faces = np.array(faces)
    faces = np.vstack([faces, faces[:, ::-1]+len(blades)])
    build('grass', np.array(blades*2), faces, np.array(uvs*2), np.array(tints*2), material('dry_grass', (1, 1, 1), .85))
    bpy.ops.export_scene.gltf(filepath=str(OUT), export_format='GLB', export_normals=True, export_tangents=True,
                              export_vertex_color='ACTIVE', export_image_format='JPEG', export_image_quality=88)
    print('den', len(p), len(f), OUT.stat().st_size)


if __name__ == '__main__':
    main()
