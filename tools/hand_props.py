from pathlib import Path

import numpy as np
import trimesh


root = Path(__file__).resolve().parents[1]/'assets'/'models'/'props'


class Object:
    def __init__(self):
        self.parts = {}

    def add(self, mesh, material):
        self.parts.setdefault(material,[]).append(mesh)

    def box(self, p, size, material, bevel=0):
        if bevel:
            r = np.minimum(np.array(size)/2-.01,bevel)
            points = []
            for a in np.ndindex(2,2,2):
                sign = np.array(a)*2-1
                corner = sign*(np.array(size)/2-r)
                points.extend(corner+np.eye(3)*sign*r)
            mesh = trimesh.convex.convex_hull(np.array(points))
            mesh.unmerge_vertices()
        else:
            mesh = trimesh.creation.box(size)
        self.add(mesh.apply_translation(p),material)

    def rod(self, a, b, r, material, sides=12):
        self.add(trimesh.creation.cylinder(radius=r,segment=[a,b],sections=sides),material)

    def oval(self, p, radius, material, level=2):
        self.add(trimesh.creation.icosphere(subdivisions=level).apply_scale(radius).apply_translation(p),material)

    def save(self, name):
        scene = trimesh.Scene()
        for key,parts in self.parts.items():
            label,colour,rough,metal = key
            mesh = trimesh.util.concatenate(parts).apply_scale(.001)
            mat = trimesh.visual.material.PBRMaterial(name=label,baseColorFactor=[*colour,255],roughnessFactor=rough,metallicFactor=metal)
            mesh.visual = trimesh.visual.TextureVisuals(material=mat)
            scene.add_geometry(mesh,geom_name=label)
        scene.export(root/(name+'.glb'),include_normals=True)
        print(name,sum(len(m.faces) for m in scene.geometry.values()))


steel = ('brushed_steel',(143,149,152),.36,.76)
black = ('rubber',(31,34,38),.65,.05)
paint = ('enamel',(46,94,82),.39,.24)
wood = ('ash',(175,129,82),.63,0.)
rim = ('rolled_edge',(77,129,105),.40,.18)


def handset():
    obj = Object()
    screen = ('display',(43,65,83),.15,.08)
    lens = ('lens',(16,19,24),.09,.40)
    obj.box([0,-15,0],[73,151,9],steel,3)
    obj.box([0,-15,.9],[72.9,150.8,8],black,3)
    obj.box([0,-15,-4.5],[68,143,1.2],screen,.6)
    for i in range(3):
        obj.box([0,-52+32*i,-5.2],[60,22,.4],('cards',(136,165,179),.35,0.))
        obj.box([-13+13*i,-52+32*i,-5.5],[24,3,.3],screen)
    obj.box([0,-81,-5.4],[14,3,.8],lens)
    obj.box([18,-70,5],[28,32,3],steel,1.4)
    for x,y in [(24,-78),(12,-70),(24,-62)]:
        obj.rod([x,y,6],[x,y,7.5],5.2,black)
        obj.rod([x,y,7.5],[x,y,8],3.8,lens)
    obj.box([-37,-36,0],[2,25,3],steel)
    obj.save('handset')


def watering_can():
    obj = Object()
    obj.rod([-112,0,0],[112,0,0],13,black)
    for side in (-1,1):
        x = side*112
        obj.rod([x,0,0],[x,-116,0],10,paint)
        obj.oval([x,0,0],[10,10,10],paint,1)
    body = trimesh.creation.cylinder(radius=1,height=1,sections=32)
    body.apply_transform(trimesh.transformations.rotation_matrix(np.pi/2,[1,0,0]))
    body.apply_scale([154,227,98]).apply_translation([0,-219,0])
    obj.add(body,paint)
    for y in [-326,-309,-168,-111]:
        obj.add(trimesh.creation.cylinder(radius=1,height=1,sections=32).apply_transform(
            trimesh.transformations.rotation_matrix(np.pi/2,[1,0,0])).apply_scale([157,8,101]).apply_translation([0,y,0]),rim)
    obj.rod([0,-108,0],[0,-99,0],64,rim,24)
    obj.rod([0,-99,0],[0,-98,0],59,black,24)
    obj.rod([105,-277,0],[370,-79,0],19,paint,16)
    obj.rod([344,-98,0],[363,-84,0],23,rim)
    obj.rod([359,-87,0],[388,-65,0],37,black,20)
    obj.rod([388,-65,0],[391,-63,0],36,steel,20)
    for i in range(12):
        a = i*np.pi/6
        obj.oval([391-14*np.cos(a),-63+19*np.cos(a),23*np.sin(a)],[2,2,2],black,1)
    obj.oval([0,0,0],[3.7,16,3.7],('spray',(177,211,225),.16,.18),1)
    obj.save('watering_can')


def garden_rake():
    obj = Object()
    obj.rod([-1000,0,0],[446,0,0],15,wood,16)
    obj.rod([336,0,0],[456,0,0],17,black)
    obj.rod([-1034,0,0],[-905,0,0],19,paint)
    obj.rod([-930,0,0],[-912,0,0],20,steel)
    obj.box([-1033,0,0],[25,20,378],paint,4)
    for sign in [-1,1]:
        obj.rod([-1030,0,sign*139],[-930,0,0],5,paint,8)
    for z in np.linspace(-175,175,14):
        obj.rod([-1033,0,z],[-1046,51,z],4,paint,7)
        obj.rod([-1046,51,z],[-1044,74,z],3.4,steel,7)
    obj.save('garden_rake')


def apple():
    obj = Object()
    mesh = trimesh.creation.icosphere(subdivisions=3)
    x,y,z = mesh.vertices.T.copy()
    r = 1+.027*np.cos(5*np.arctan2(z,x))*(.3+y*y)-.07*y
    mesh.vertices = np.column_stack([x*r*33,y*(35-8*y**10),z*r*31])
    obj.add(mesh,('peel',(166,41,26),.36,0.))
    obj.rod([0,-26,0],[4,-39,1],1.6,wood,7)
    obj.oval([11,-35,1],[9,1.6,4],('green',(73,108,37),.61,0.),1)
    obj.save('apple')


def cane():
    obj = Object()
    walnut = ('walnut',(97,52,32),.37,0.)
    brass = ('brass',(184,142,75),.28,.68)
    shaft = ('graphite',(54,58,61),.35,.64)
    handle = [(-86,-24,10),(-74,-9,15),(-53,-1,17),(-19,2,16),
              (12,0,15),(42,-1,17),(61,-5,19),(70,-15,16),(72,-29,12)]
    obj.add(trimesh.util.concatenate([trimesh.creation.icosphere(subdivisions=1).apply_scale([r,r*.85,r]).apply_translation([x,y,0])
                                      for x,y,r in handle]),walnut)
    for a,b in zip(handle,handle[1:]):
        obj.rod([a[0],a[1],0],[b[0],b[1],0],min(a[2],b[2]),walnut,16)
    obj.rod([0,-5,0],[0,-44,0],13,walnut,20)
    obj.rod([0,-38,0],[0,-48,0],14,brass,20)
    obj.rod([0,-47,0],[0,-492,0],11,shaft,18)
    obj.rod([0,-485,0],[0,-805,0],9,steel,16)
    obj.rod([0,-477,0],[0,-495,0],12,black,16)
    obj.rod([0,-481,0],[0,-484,0],12.5,brass,16)
    for y in range(-530,-740,-25):
        obj.rod([0,y,8],[0,y,9.4],2.9,black,8)
    for y,r,h in [(-795,12,20),(-813,15,13),(-825,18,11),(-835,16,5)]:
        obj.rod([0,y,0],[0,y-h,0],r,black,18)
    obj.save('walking_cane')


def tote():
    obj = Object()
    canvas = ('canvas',(177,143,97),.93,0.)
    lining = ('lining',(93,69,47),.95,0.)
    binding = ('binding',(78,99,93),.87,0.)
    thread = ('stitch',(202,179,136),.87,0.)
    def ring(y,rx,rz):
        a=np.arange(40)*np.pi/20
        x=rx*np.sign(np.cos(a))*np.abs(np.cos(a))**.47
        z=rz*np.sign(np.sin(a))*np.abs(np.sin(a))**.66
        h=y+np.clip((y+505)/300,0,1)*(6*np.sin(a*3)-12*np.cos(a*4))
        z+=np.sin(a*10+y*.018)*3+np.cos(7*a+y*.024)*3
        return np.stack([x,h,z],axis=1)
    def strip(rows,material,inside=False):
        faces=[]
        for j in range(len(rows)-1):
            for k in range(40):
                a,b=j*40+k,j*40+(k+1)%40
                faces.extend([[a,a+40,b],[b,a+40,b+40]])
        mesh=trimesh.Trimesh(np.vstack(rows),faces,process=False)
        if inside:
            mesh.invert()
        obj.add(mesh,material)
    base=ring(-525,151,63)
    rim=ring(-204,181,54)
    strip([base,ring(-513,169,76),ring(-454,173,78)],binding)
    strip([ring(-454,173,78),ring(-438,174,79),ring(-383,175,83),
           ring(-328,170,74),ring(-267,179,67),rim],canvas)
    strip([ring(-458,163,66),ring(-282,171,56),rim],lining,True)
    strip([rim,ring(-184,183,55),ring(-184,177,50),ring(-210,175,48)],binding)
    for outline,material,reverse in [(base,binding,False),(ring(-458,163,66),lining,True)]:
        disk=trimesh.Trimesh(np.vstack([outline,outline.mean(axis=0)]),[[40,i,(i+1)%40] for i in range(40)],process=False)
        if reverse:
            disk.invert()
        obj.add(disk,material)
    for side in [-1,1]:
        for sign in [-1,1]:
            path=[[sign*x,y,side*z] for x,y,z in [(30,0,5),(58,-5,8),(86,-42,22),(99,-107,38),(99,-181,49),(98,-246,62)]]
            for a,b in zip(path,path[1:]):
                obj.rod(a,b,9,binding,10)
            obj.box([sign*98,-226,side*62],[26,53,6],binding,2)
            for k in [-1,1]:
                obj.rod([sign*98+k*9,-203,side*66],[sign*98-k*9,-247,side*66],1,thread,5)
            obj.oval([sign*98,-241,side*67],[4,4,2],steel,1)
        obj.rod([-31,0,side*5],[31,0,side*5],9,binding,12)
    obj.save('canvas_tote')


if __name__=='__main__':
    handset()
    watering_can()
    garden_rake()
    apple()
    cane()
    tote()
