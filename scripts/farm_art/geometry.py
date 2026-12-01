"""Small deterministic mesh authoring and glTF 2.0 writer. Metres, Y up, +Z forward."""
import json
import math
import struct
from collections import defaultdict
from pathlib import Path

TAU = math.tau
WHITE = "ffffff"
def rgb(color):
    return tuple(int(color[i:i+2],16)/255 for i in (0,2,4))
def unit(v):
    n = math.sqrt(sum(x*x for x in v)) or 1
    return tuple(x/n for x in v)
def cross(a,b):
    return (a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0])
def sub(a,b):
    return tuple(x-y for x,y in zip(a,b))
def shade(color,f):
    return "".join(f"{min(255,round(x*255*f)):02x}" for x in rgb(color))

class Model:
    def __init__(self):
        self.tris=[]
    def tri(self,a,b,c,color):
        self.tris.append(((a,b,c),color))
    def quad(self,a,b,c,d,color):
        self.tri(a,b,c,color)
        self.tri(a,c,d,color)
    def box(self,at,size,color):
        x,y,z=at
        a,b,c=(v/2 for v in size)
        pts=[(x+i*a,y+j*b,z+k*c) for i,j,k in [(-1,-1,1),(1,-1,1),(1,1,1),(-1,1,1),(-1,-1,-1),(1,-1,-1),(1,1,-1),(-1,1,-1)]]
        for face in [(0,1,2,3),(5,4,7,6),(1,5,6,2),(4,0,3,7),(3,2,6,7),(4,5,1,0)]:
            self.quad(*(pts[i] for i in face),color)
    def rings(self,rows,color,n=12,angle=0):
        """Each row is (center x, height, center z, radius x, radius z)."""
        loops=[[(x+rx*math.sin(angle+TAU*i/n),y,z+rz*math.cos(angle+TAU*i/n)) for i in range(n)] for x,y,z,rx,rz in rows]
        for lo,hi in zip(loops,loops[1:]):
            for i in range(n):
                j=(i+1)%n
                self.quad(lo[i],lo[j],hi[j],hi[i],color)
        for i in range(1,n-1):
            self.tri(loops[0][0],loops[0][i+1],loops[0][i],color)
            self.tri(loops[-1][0],loops[-1][i],loops[-1][i+1],color)
    def blob(self,at,size,color,n=9,bands=5,angle=0):
        x,y,z=at
        rx,ry,rz=size
        rows=[]
        for i in range(bands+1):
            a=math.pi*(i/bands-0.5)
            rows.append((x,y+ry*math.sin(a),z,max(.001,rx*math.cos(a)),max(.001,rz*math.cos(a))))
        self.rings(rows,color,n,angle)
    def rod(self,a,b,r0,r1,color,n=8):
        v=unit(sub(b,a))
        u=unit(cross(v,(0,0,1) if abs(v[2])<.9 else (0,1,0)))
        w=cross(u,v)
        def ring(p,r):
            return [tuple(p[k]+r*(u[k]*math.sin(TAU*i/n)+w[k]*math.cos(TAU*i/n)) for k in range(3)) for i in range(n)]
        lo,hi=ring(a,r0),ring(b,r1)
        for i in range(n):
            j=(i+1)%n
            self.quad(lo[i],lo[j],hi[j],hi[i],color)
        for i in range(1,n-1):
            self.tri(lo[0],lo[i+1],lo[i],color)
            self.tri(hi[0],hi[i],hi[i+1],color)
    def add(self,other,at=(0,0,0),scale=(1,1,1),yaw=0):
        s,c=math.sin(yaw),math.cos(yaw)
        def move(v):
            x,y,z=[a*b for a,b in zip(v,scale)]
            return (at[0]+c*x+s*z,at[1]+y,at[2]-s*x+c*z)
        self.tris.extend((tuple(move(v) for v in tri),col) for tri,col in other.tris)

def write_library(models,folder):
    folder.mkdir(parents=True,exist_ok=True)
    data=bytearray()
    g={"asset":{"version":"2.0","generator":"Botfarm farm_art"},"buffers":[],"bufferViews":[],"accessors":[],"meshes":[],"nodes":[],"scenes":[{"nodes":[]}],"scene":0}
    def attribute(buf,count,fmt,kind,**extra):
        offset=len(data)
        data.extend(buf)
        while len(data)%4: data.append(0)
        view=len(g["bufferViews"])
        g["bufferViews"].append({"buffer":0,"byteOffset":offset,"byteLength":len(buf),"target":34962})
        g["accessors"].append({"bufferView":view,"componentType":fmt,"count":count,"type":kind,**extra})
        return len(g["accessors"])-1
    for name,m in models.items():
        vertices=bytearray(); normals=bytearray(); colors=bytearray()
        low=[float("inf")]*3; high=[-float("inf")]*3
        # Smooth organic forms while keeping joinery, hems and material boundaries crisp.
        smooth = name.startswith(("hair-", "torso-")) or name in {"face","features","iris","upper-arm","forearm","thigh","shin","tomato"}
        sums = defaultdict(lambda: [0., 0., 0.])
        def joint(point, col):
            return (*[round(v,5) for v in point], col)
        if smooth:
            for tri,col in m.tris:
                area=cross(sub(tri[1],tri[0]),sub(tri[2],tri[0]))
                for point in tri:
                    total=sums[joint(point,col)]
                    for k in range(3): total[k]+=area[k]
        for tri,col in m.tris:
            normal=unit(cross(sub(tri[1],tri[0]),sub(tri[2],tri[0])))
            # glTF vertex colors are linear.
            color=bytes([round((v/12.92 if v<=.04045 else ((v+.055)/1.055)**2.4)*255) for v in rgb(col)]+[255])
            for point in tri:
                vertices.extend(struct.pack("<3f",*point)); normals.extend(struct.pack("<3f",*(unit(sums[joint(point,col)]) if smooth else normal))); colors.extend(color)
                for k,v in enumerate(point):
                    low[k]=min(low[k],v); high[k]=max(high[k],v)
        count=len(vertices)//12
        attrs={"POSITION":attribute(vertices,count,5126,"VEC3",min=low,max=high),"NORMAL":attribute(normals,count,5126,"VEC3"),"COLOR_0":attribute(colors,count,5121,"VEC4",normalized=True)}
        idx=len(g["meshes"])
        g["meshes"].append({"name":name,"primitives":[{"attributes":attrs}]})
        g["nodes"].append({"name":name,"mesh":idx})
        g["scenes"][0]["nodes"].append(idx)
    g["buffers"]=[{"byteLength":len(data)}]
    js=json.dumps(g,separators=(",",":")).encode()
    js+=b" "*(-len(js)%4)
    (folder/"farm.glb").write_bytes(struct.pack("<4sII",b"glTF",2,28+len(js)+len(data))+struct.pack("<I4s",len(js),b"JSON")+js+struct.pack("<I4s",len(data),b"BIN\0")+data)
    (folder/"meshes.json").write_text(json.dumps(list(models),indent=2)+"\n")
