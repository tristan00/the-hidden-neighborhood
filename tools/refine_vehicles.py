import argparse
from io import BytesIO
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter

if __package__:
    from .packed_glb import PackedGlb
else:
    from packed_glb import PackedGlb


def texture(model, name, values):
    doc = model.doc
    image = next((i for i in doc['images'] if i['name'] == name), None)
    if image is None:
        image = dict(name=name, mimeType='image/png', bufferView=len(doc['bufferViews']))
        doc['bufferViews'].append(dict(buffer=0, byteLength=0))
        doc['textures'].append(dict(sampler=0, source=len(doc['images'])))
        doc['images'].append(image)
    data = BytesIO()
    Image.fromarray(np.uint8(np.clip(values,0,1)*255)).save(data,format='PNG')
    model.parts[image['bufferView']] = data.getvalue()
    return next(i for i,t in enumerate(doc['textures']) if t['source']==doc['images'].index(image))


def relief(height, strength):
    y,x = np.gradient(gaussian_filter(height,.78,mode='wrap'))
    v = np.stack([-x*strength,y*strength,np.ones_like(y)],axis=2)
    return .5+.5*v/np.linalg.norm(v,axis=2,keepdims=True)


def wheel_finish(model, kind, rim):
    n = 384
    y,x = np.mgrid[:n,:n]/n
    rng = np.random.default_rng(501)
    dust = rng.normal(size=x.shape)
    shoulder = np.abs(y-.5)
    groove = (shoulder < .23) & ((np.abs(shoulder-.13)<.012) | (shoulder<.009))
    siping = (np.sin(2*np.pi*(x*54 + shoulder*3.8))>.85) & (shoulder<.27)
    bead = (np.abs(shoulder-.455)<.009) | (np.abs(shoulder-.365)<.006)
    rubber = .165+.012*dust+.032*bead-.072*groove-.035*siping
    texture(model,'tyre_alb',rubber[:,:,None]*[.97,.99,1])
    texture(model,'tyre_nrm',relief(.17*bead-.57*groove-.29*siping+.015*dust,2))
    x,y = 2*x-1,2*y-1
    r = np.hypot(x,y)
    a = np.arctan2(y,x)
    count = dict(saloon=10,hatchback=6,suv=5,pickup=6,van=9,box=8,bus=10)[kind]
    steel = kind in ('bus','van','box')
    angle = a*count+.65*r
    slot = np.abs(np.sin(angle*.5))
    if steel:
        spoke = ((r-.667)**2 + (.37*slot)**2)>.016
    else:
        spoke = slot < np.clip(.21+.09/r.clip(.14)+.6*np.maximum(0,r-.7),0,.98)
        if kind in ('suv','pickup'):
            spoke &= (slot>.072) | (r<.48)
    solid = spoke | (r>.89) | (r<.32)
    bolt = np.hypot(r-.232,np.sin(a*(4 if steel else 2.5))*.12)
    lip = (r>.94) & (r<.975)
    rim_value = .68+.05*np.cos(a*2)+.12*lip-.18*(r>.978)
    rotor = .24+.04*np.cos(167*r)-.10*(r>.79)
    value = np.where(solid,rim_value,rotor)
    value = np.where(bolt<.05,.16,value)
    value = np.where(bolt<.027,.75,value)
    value = np.where(r<.15,.32,value)+.01*dust
    depth = solid*.54+lip*.31-.5*(bolt<.05)+.37*(bolt<.027)+.25*(r<.15)
    alb = texture(model,'alloy_albedo',value[:,:,None]*[.96,.98,1.0])
    nrm = texture(model,'alloy_normal',relief(depth,3.6))
    orm = texture(model,'alloy_orm',np.stack([np.ones_like(r),np.where(solid,.28,.66),np.where(solid,.78,.35)],axis=2))
    rim['pbrMetallicRoughness'] = dict(baseColorTexture=dict(index=alb),metallicRoughnessTexture=dict(index=orm))
    rim['normalTexture'] = dict(index=nrm)


def primitive(model, material, arrays):
    doc = model.doc
    prim = dict(material=material,attributes={})
    for key,data in arrays.items():
        indices = key=='indices'
        data = np.asarray(data,dtype='<u2' if indices else '<f4')
        view = len(doc['bufferViews'])
        doc['bufferViews'].append(dict(buffer=0, byteLength=0, target=34963 if indices else 34962))
        entry = dict(bufferView=view,componentType=5123 if indices else 5126,
                     count=data.size if indices else len(data),type='SCALAR' if indices else 'VEC'+str(data.shape[1]))
        if key=='POSITION':
            entry.update(min=data.min(0).tolist(),max=data.max(0).tolist())
        if indices:
            prim[key] = len(doc['accessors'])
        else:
            prim['attributes'][key] = len(doc['accessors'])
        doc['accessors'].append(entry)
        model.parts[view] = data.tobytes()
    doc['meshes'][0]['primitives'].append(prim)


def axle(model, material, z, inner, outer, radius, rim_ratio, alloy, segments):
    positions, normals, uv, faces = [],[],[],[]
    if alloy:
        profile = [(1.01,rim_ratio,1,0),(.965,rim_ratio*.90,1,0),
                   (.992,rim_ratio*.30,1,0),(.995,0,1,0)]
    else:
        profile = [(0,0,-1,0),(0,.92,-1,.12),(.12,1,-.08,1),
                   (.88,1,.08,1),(1,.92,1,.15),(1,rim_ratio,.98,0)]
    for side in [-1,1]:
        for j,(depth,r,nx,nr) in enumerate(profile):
            for k in range(segments+1):
                a = 2*np.pi*k/segments
                c,s = np.cos(a), np.sin(a)
                positions.append([side*(inner+(outer-inner)*depth),radius*(1+c*r),z+s*r*radius])
                normals.append(np.array([nx*side,nr*c,nr*s])/np.hypot(nx,nr))
                if alloy:
                    uv.append([.5+.499*r*c/rim_ratio,.5+.499*r*s/rim_ratio])
                else:
                    uv.append([k/segments,[.01,.18,.27,.73,.82,.99][j]])
                if j and k:
                    v = len(positions)-1
                    u = v-segments-1
                    tris = []
                    if profile[j-1][1]:
                        tris.append((u-1,u,v))
                    if r:
                        tris.append((u-1,v,v-1))
                    faces.extend(tris if side==1 else [tri[::-1] for tri in tris])
    primitive(model,material,dict(POSITION=positions,NORMAL=normals,TEXCOORD_0=uv,indices=faces))


def compact(model):
    doc = model.doc
    if doc.get('skins') or doc.get('animations') or len(doc['meshes']) != 1:
        raise ValueError('Expected a single static vehicle mesh')
    prims = doc['meshes'][0]['primitives']
    used = set()
    for prim in prims:
        attrs = prim['attributes']
        for key in list(attrs):
            if key.startswith('TEXCOORD_') and key != 'TEXCOORD_0':
                del attrs[key]
        used.update(attrs.values())
        used.add(prim['indices'])
    remap = {old:new for new,old in enumerate(sorted(used))}
    for prim in prims:
        prim['indices'] = remap[prim['indices']]
        prim['attributes'] = {k:remap[i] for k,i in prim['attributes'].items()}
    doc['accessors'] = [doc['accessors'][i] for i in remap]
    owners = doc['accessors']+doc['images']
    views = sorted({a['bufferView'] for a in owners})
    remap = {old:new for new,old in enumerate(views)}
    for a in owners:
        a['bufferView'] = remap[a['bufferView']]
    doc['bufferViews'] = [doc['bufferViews'][i] for i in views]
    model.parts = {remap[i]:part for i,part in model.parts.items() if i in remap}


def finish(model,kind):
    doc = model.doc
    prims = doc['meshes'][0]['primitives']
    materials = {m['name']:i for i,m in enumerate(doc['materials'])}
    def mat(name):
        return doc['materials'][materials[name]]
    if 'glass' in materials:
        glass = mat('glass')['pbrMetallicRoughness']
        glass.update(baseColorFactor=[.009,.018,.024,.89],roughnessFactor=.13,metallicFactor=0)
    if 'body_paint' in materials:
        rng = np.random.default_rng(151)
        flake = rng.standard_normal((256,256))
        texture(model,'body_paint_nrm',relief(flake*.009,1.6))
        texture(model,'body_paint_alb',np.repeat((.97+.012*flake)[:,:,None],3,axis=2))
        texture(model,'body_paint_rgh',np.stack([np.ones_like(flake),.243+.016*flake,np.ones_like(flake)],axis=2))
    if 'rim' not in materials:
        return
    tyres = [p for p in prims if p['material']==materials['tyre']]
    coords = np.concatenate([model.array(t['attributes']['POSITION']) for t in tyres])
    inner,outer = np.abs(coords[:,0]).min(),np.abs(coords[:,0]).max()
    radius = coords[:,1].max()*.5
    zs = np.sort(coords[:,2])
    groups = np.split(zs,np.flatnonzero(np.diff(zs)>radius*.55)+1)
    if len(groups)==2 and kind=='bus':
        rear = groups.pop()
        split = (rear.min()+rear.max())*.5
        groups.extend([rear[rear<split],rear[rear>=split]])
    if len(groups)!=(3 if kind=='bus' else 2) or not all(len(g) for g in groups):
        raise ValueError(kind)
    remove = {materials[n] for n in ('tyre','rim','brake_disc')}
    prims[:] = [p for p in prims if p['material'] not in remove]
    wheel_finish(model,kind,mat('rim'))
    ratio = dict(saloon=.72,hatchback=.63,suv=.69,pickup=.59,van=.61,bus=.63,box=.64)[kind]
    for group in groups:
        z = (group.min()+group.max())*.5
        for alloy in [False,True]:
            axle(model,materials['rim' if alloy else 'tyre'],z,inner,outer,radius,ratio,alloy,24 if kind=='suv' else 28)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output',type=Path)
    parser.add_argument('--source',type=Path,default=Path('assets/models/vehicles'))
    args = parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=True)
    for path in sorted(args.source.glob('*.glb')):
        if path.stem=='bicycle':
            continue
        model = PackedGlb(path)
        finish(model,path.stem)
        compact(model)
        model.save(args.output/path.name)


if __name__ == '__main__':
    main()
