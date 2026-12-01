#!/usr/bin/env python3
"""Bake original Botfarm meshes and HUD renders. Run from any directory with Pillow."""
from pathlib import Path
import math
import sys
sys.path.insert(0,str(Path(__file__).resolve().parent/"farm_art"))
from geometry import Model, write_library, unit, cross, sub, rgb
from farmers import farmer_models
from landscape import world_models
from PIL import Image,ImageDraw

folder=Path(__file__).resolve().parents[1]/"client/public/assets/farm3d"
models=world_models() | farmer_models()
write_library(models,folder)
icons=folder/"icons"
icons.mkdir(exist_ok=True)
def icon(name,model,human=False):
    front=unit((.32,.16,1.) if human else (.65,.64,1.))
    right=unit(cross((0,1,0),front)); up=cross(front,right)
    dot=lambda a,b:sum(x*y for x,y in zip(a,b))
    faces=[]
    for tri,col in model.tris:
        normal=unit(cross(sub(tri[1],tri[0]),sub(tri[2],tri[0])))
        if dot(normal,front)<=0: continue
        light=.78+.22*max(0,dot(normal,unit((-.4,.85,.55))))
        faces.append((sum(dot(p,front) for p in tri),[(dot(p,right),-dot(p,up)) for p in tri],tuple(round(255*c*light) for c in rgb(col))))
    xs=[x for _,pts,_ in faces for x,_ in pts];ys=[y for _,pts,_ in faces for _,y in pts]
    if human: scale=218/.73; cx=0;cy=-.23
    else: scale=211/max(max(xs)-min(xs),max(ys)-min(ys));cx=(min(xs)+max(xs))/2;cy=(min(ys)+max(ys))/2
    img=Image.new("RGBA",(224,224));draw=ImageDraw.Draw(img)
    for _,pts,col in sorted(faces,key=lambda f:f[0]):
        draw.polygon([((x-cx)*scale+112,(y-cy)*scale+112) for x,y in pts],fill=col+(255,))
    size=224 if name.startswith("market") else 80
    img.resize((size,size),Image.Resampling.LANCZOS).save(icons/(name+".png"))
for name in ["market-stocked","market-fair","tree","boulder","stone","wood","house","axe","hoe","pickaxe","farm-plot","tomato","tomato-seeds"]:
    icon(name,models["oak" if name=="tree" else name])
for name in [name for name in models if name.startswith(("hat-","hair-")) or name in ("face","features","iris")]:
    icon(name,models[name],True)
print(f"Baked {len(models)} meshes and {len(list(icons.glob('*.png')))} icons")
