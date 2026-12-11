# The logo's ice growing in three jolts (Blender): shards thrust out from under the ice already there, each landing
# as its part of the logo's own ice. Seen straight on and unlit at rest, so it ends exactly the logo's picture.
import bpy, math, sys, json, random, os
HERE=os.path.dirname(os.path.abspath(__file__)); OUT=sys.argv[sys.argv.index('--')+1]; ONLY=sys.argv[sys.argv.index('--')+2:]
JOLTS=(1.30,1.70,2.14); T0=1.28; FRAMES=76; FPS=60
cells=json.load(open(HERE+'/cells.json')); rnd=random.Random(3)
bpy.ops.wm.read_factory_settings(use_empty=True); sc=bpy.context.scene
r=sc.render; r.engine='CYCLES'; r.resolution_x,r.resolution_y=946,942; r.film_transparent=True; r.fps=FPS
r.image_settings.file_format='PNG'; r.image_settings.color_mode='RGBA'; r.use_motion_blur=True; r.motion_blur_shutter=.45
sc.view_settings.view_transform='Standard'; sc.cycles.samples=48; sc.cycles.use_denoising=False; sc.cycles.max_bounces=3; sc.cycles.transparent_max_bounces=24
p=bpy.context.preferences.addons['cycles'].preferences; p.compute_device_type='OPTIX'; p.get_devices()
for d in p.devices: d.use=d.type=='OPTIX'
sc.cycles.device='GPU'
W=lambda x,y:((x-1079)/100,-(y-601.5)/100)
cam=bpy.data.objects.new('cam',bpy.data.cameras.new('cam')); sc.collection.objects.link(cam); sc.camera=cam
cam.data.type='ORTHO'; cam.data.ortho_scale=11.05; cx,cy=W(520+552.5,20+550.2); cam.location=(cx,cy,20)
w=bpy.data.worlds.new('w'); sc.world=w; w.use_nodes=True; nt=w.node_tree
bg=nt.nodes['Background']; sky=nt.nodes.new('ShaderNodeTexGradient'); tc=nt.nodes.new('ShaderNodeTexCoord'); ra=nt.nodes.new('ShaderNodeValToRGB')
wv=nt.nodes.new('ShaderNodeTexWave'); wv.inputs['Scale'].default_value=1.3; wv.inputs['Distortion'].default_value=3
nt.links.new(tc.outputs['Generated'],wv.inputs['Vector']); nt.links.new(wv.outputs['Color'],ra.inputs[0]); nt.links.new(ra.outputs[0],bg.inputs[0])
ra.color_ramp.elements[0].color=(.01,.12,.35,1); ra.color_ramp.elements[1].color=(1.2,1.5,1.7,1)
def mat(tex,side):
    m=bpy.data.materials.new(tex+str(side)); m.use_nodes=True; t=m.node_tree; t.nodes.clear(); L=t.links.new; N=t.nodes.new
    im=N('ShaderNodeTexImage'); im.image=bpy.data.images.load(HERE+'/'+tex+'.png',check_existing=True); im.extension='CLIP'; im.image.alpha_mode='CHANNEL_PACKED'
    em=N('ShaderNodeEmission'); gl=N('ShaderNodeBsdfGlossy'); gl.inputs['Roughness'].default_value=.12; gl.inputs['Color'].default_value=(.8,.93,1,1)
    if side:
        mx0=N('ShaderNodeMixRGB'); mx0.inputs[0].default_value=.45; mx0.inputs[2].default_value=(.35,.8,1,1); L(im.outputs[0],mx0.inputs[1]); L(mx0.outputs[0],em.inputs[0])
        fac=N('ShaderNodeValue'); fac.outputs[0].default_value=.35; f=fac.outputs[0]
    else:
        L(im.outputs[0],em.inputs[0]); lw=N('ShaderNodeLayerWeight'); lw.inputs['Blend'].default_value=.5
        mu=N('ShaderNodeMath'); mu.operation='MULTIPLY_ADD'; mu.use_clamp=True; mu.inputs[1].default_value=2.2; mu.inputs[2].default_value=-.01; L(lw.outputs['Facing'],mu.inputs[0])
        mn=N('ShaderNodeMath'); mn.operation='MINIMUM'; mn.inputs[1].default_value=.65; L(mu.outputs[0],mn.inputs[0]); f=mn.outputs[0]
    mi=N('ShaderNodeMixShader'); L(f,mi.inputs[0]); L(em.outputs[0],mi.inputs[1]); L(gl.outputs[0],mi.inputs[2])
    tr=N('ShaderNodeBsdfTransparent'); ma=N('ShaderNodeMixShader'); L(im.outputs[1],ma.inputs[0]); L(tr.outputs[0],ma.inputs[1]); L(mi.outputs[0],ma.inputs[2])
    o=N('ShaderNodeOutputMaterial'); L(ma.outputs[0],o.inputs[0]); return m
OFF={'main':(600,103,946,422),'right':(600,103,946,422),'tri':(1014,937,129,135)}
MATS={t:(mat(t,0),mat(t,1)) for t in OFF}
def back(x,s=2.1): x-=1; return 1+(s+1)*x**3+s*x*x
for k,c in enumerate(cells):
    ox,oy,ow,oh=OFF[c['tex']]; cxp,cyp=W(*c['c']); P=[W(*q) for q in c['poly']]; n=len(P)
    th=.45
    vs=[(x-cxp,y-cyp,0) for x,y in P]+[((x-cxp)*.75,(y-cyp)*.75,-th) for x,y in P]
    fs=[tuple(range(n)),tuple(range(2*n-1,n-1,-1))]+[(i,n+i,n+(i+1)%n,(i+1)%n) for i in range(n)]
    me=bpy.data.meshes.new('s'); me.from_pydata(vs,[],fs); uv=me.uv_layers.new()
    px=c['poly']+c['poly']
    for l in me.loops:
        x,y=px[l.vertex_index]; uv.data[l.index].uv=((x-ox)/ow,1-(y-oy)/oh)
    me.materials.append(MATS[c['tex']][0]); me.materials.append(MATS[c['tex']][1])
    for f in me.polygons: f.material_index=0 if f.index==0 else 1
    area=sum((P[i][0]*P[(i+1)%n][1]-P[(i+1)%n][0]*P[i][1]) for i in range(n))
    if area<0: me.flip_normals()
    ob=bpy.data.objects.new('s',me); sc.collection.objects.link(ob); ob.rotation_mode='XYZ'
    dx,dy=c['dir'][0],-c['dir'][1]
    born=JOLTS[c['jolt']]+.15*c['r']**.85+rnd.uniform(-.008,.012); dur=rnd.uniform(.11,.16); L=rnd.uniform(.7,1.25)
    tilt=rnd.uniform(.7,1.2); spin=rnd.uniform(-.55,.55); rx,ry=rnd.uniform(-1,1),rnd.uniform(-1,1)
    c['born']=born
    for fr in range(1,FRAMES+2):
        t=T0+(fr-1)/FPS; x=(t-born)/dur
        if x<=0: ob.scale=(0,0,0); ob.location=(cxp-dx*L,cyp-dy*L,-.9); ob.rotation_euler=(0,0,0)
        else:
            e=back(min(x,1)); q=max(0,1-x); s=.12+.88*min(e,1.08); lag=1-e
            wob=0.; push=0.
            for j in JOLTS[c['jolt']+1:]:  # shoved by the jolts after
                a=t-j
                if a>0: g=math.exp(-a/.07)*math.sin(a*46); wob+=.16*g; push+=.035*g
            z=-.9*max(lag,0)+.02*(k%7)/7*max(0,q)
            ob.scale=(s,s,s); ob.location=(cxp-dx*(L*lag-push),cyp-dy*(L*lag-push),z)
            ob.rotation_euler=(-dy*tilt*q*q+rx*wob, dx*tilt*q*q+ry*wob, spin*q*q)
        ob.keyframe_insert('location',frame=fr); ob.keyframe_insert('scale',frame=fr); ob.keyframe_insert('rotation_euler',frame=fr)
    for fc in ob.animation_data.action.fcurves:
        for kp in fc.keyframe_points: kp.interpolation='LINEAR'
json.dump(cells,open(HERE+'/born.json','w'))
os.makedirs(OUT,exist_ok=True)
for f in ([int(x) for x in ONLY] or range(1,FRAMES+1)):
    sc.frame_set(f); r.filepath=f'{OUT}/i_{f:03d}.png'; bpy.ops.render.render(write_still=True)
