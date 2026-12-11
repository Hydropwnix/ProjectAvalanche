# Fine splinters of ice (Blender): six, each rolling over about its length in TURN pictures (192 x 192),
# lying along x (pack_pieces.py turns each the way it flies). Coloured as the logo's own ice.
import bpy, bmesh, math, sys, os, random
from mathutils import Vector, Euler, Quaternion
OUT=sys.argv[sys.argv.index('--')+1]; TURN=12; os.makedirs(OUT,exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True); sc=bpy.context.scene; r=sc.render
r.engine='CYCLES'; r.resolution_x=r.resolution_y=192; r.film_transparent=True; r.image_settings.file_format='PNG'; r.image_settings.color_mode='RGBA'; r.filter_size=1.2
sc.view_settings.view_transform='Standard'; sc.cycles.samples=128; sc.cycles.use_denoising=False; sc.cycles.max_bounces=4; sc.cycles.device='GPU'
p=bpy.context.preferences.addons['cycles'].preferences; p.compute_device_type='OPTIX'; p.get_devices()
for d in p.devices: d.use=d.type=='OPTIX'
w=bpy.data.worlds.new('w'); sc.world=w; w.use_nodes=True; nt=w.node_tree; tc=nt.nodes.new('ShaderNodeTexCoord'); gr=nt.nodes.new('ShaderNodeTexWave'); gr.inputs['Scale'].default_value=.9; gr.inputs['Distortion'].default_value=2
rp=nt.nodes.new('ShaderNodeValToRGB'); rp.color_ramp.elements[0].position=.55; rp.color_ramp.elements[0].color=(.02,.2,.5,1); rp.color_ramp.elements[1].position=.9; rp.color_ramp.elements[1].color=(1.6,2,2.2,1)
nt.links.new(tc.outputs['Generated'],gr.inputs['Vector']); nt.links.new(gr.outputs['Color'],rp.inputs[0]); nt.links.new(rp.outputs[0],nt.nodes['Background'].inputs[0])
cam=bpy.data.objects.new('c',bpy.data.cameras.new('c')); sc.collection.objects.link(cam); sc.camera=cam; cam.data.type='ORTHO'; cam.data.ortho_scale=2.12; cam.location=(0,0,9)
def mat(edge,shave):
    m=bpy.data.materials.new('m'); m.use_nodes=True; t=m.node_tree; t.nodes.clear(); N=t.nodes.new; L=t.links.new; o=N('ShaderNodeOutputMaterial'); em=N('ShaderNodeEmission')
    if edge: em.inputs[0].default_value=(.82,.96,1,1); L(em.outputs[0],o.inputs[0]); return m
    g=N('ShaderNodeNewGeometry'); dt=N('ShaderNodeVectorMath'); dt.operation='DOT_PRODUCT'; dt.inputs[1].default_value=Vector((-.5,.65,.57)).normalized(); L(g.outputs['Normal'],dt.inputs[0])
    tx=N('ShaderNodeTexCoord'); mp=N('ShaderNodeMapping'); mp.inputs['Scale'].default_value=(1.2,4,4); L(tx.outputs['Object'],mp.inputs[0]); nz=N('ShaderNodeTexNoise'); nz.inputs['Scale'].default_value=1.6; nz.inputs['Detail'].default_value=4; nz.inputs['Distortion'].default_value=1.2; L(mp.outputs[0],nz.inputs['Vector'])
    ad=N('ShaderNodeMath'); ad.operation='MULTIPLY_ADD'; ad.inputs[1].default_value=.5; L(dt.outputs['Value'],ad.inputs[0])
    nm=N('ShaderNodeMath'); nm.operation='MULTIPLY_ADD'; nm.inputs[1].default_value=.9; nm.inputs[2].default_value=.06 if not shave else .16; L(nz.outputs['Fac'],nm.inputs[0]); L(nm.outputs[0],ad.inputs[2])
    c=N('ShaderNodeValToRGB'); e=c.color_ramp.elements; e[0].position=.12; e[0].color=(.005,.10,.42,1); e[1].position=.95; e[1].color=(.80,.97,1,1)
    for q,col in((.38,(.0,.30,.78,1)),(.60,(.02,.62,.95,1)),(.78,(.22,.85,1,1))): x=e.new(q); x.color=col
    L(ad.outputs[0],c.inputs[0]); L(c.outputs[0],em.inputs[0]); gl=N('ShaderNodeBsdfGlossy'); gl.inputs['Roughness'].default_value=.1; lw=N('ShaderNodeFresnel'); lw.inputs[0].default_value=1.5
    mx=N('ShaderNodeMixShader'); L(lw.outputs[0],mx.inputs[0]); L(em.outputs[0],mx.inputs[1]); L(gl.outputs[0],mx.inputs[2])
    if shave:
        tr=N('ShaderNodeBsdfTransparent'); f=N('ShaderNodeLayerWeight'); f.inputs[0].default_value=.4; a=N('ShaderNodeMath'); a.operation='MULTIPLY_ADD'; a.use_clamp=True; a.inputs[1].default_value=.6; a.inputs[2].default_value=.62; L(f.outputs['Facing'],a.inputs[0])
        m2=N('ShaderNodeMixShader'); L(a.outputs[0],m2.inputs[0]); L(tr.outputs[0],m2.inputs[1]); L(mx.outputs[0],m2.inputs[2]); mx=m2
    L(mx.outputs[0],o.inputs[0]); return m
MF,ME,MS=mat(0,0),mat(1,0),mat(0,1); rnd=random.Random(8)
def splinter(k):
    fat=(.055,.085,.07,.11,.045,.095)[k]; bm=bmesh.new(); n=(4,5,4,5,4,6)[k]
    bm.verts.new((1,0,0)); bm.verts.new((-1,rnd.uniform(-.05,.05),0))
    for x in (.45,-.15,-.6):
        for i in range(n):
            a=(i+rnd.uniform(-.25,.25))/n*6.283; q=fat*rnd.uniform(.7,1.25)*(.75 if x>.3 or x<-.5 else 1); bm.verts.new((x+rnd.uniform(-.15,.15),q*math.cos(a)+(.06 if k%2 else -.03)*(1-x*x),q*math.sin(a)))
    bmesh.ops.convex_hull(bm,input=bm.verts); bmesh.ops.delete(bm,geom=[v for v in bm.verts if not v.link_faces],context='VERTS'); bmesh.ops.dissolve_limit(bm,angle_limit=.12,verts=bm.verts,edges=bm.edges)
    res=bmesh.ops.bevel(bm,geom=bm.edges[:],offset=.007,segments=1,affect='EDGES',profile=.5)
    for f in res['faces']: f.material_index=1
    me=bpy.data.meshes.new('s'); bm.normal_update(); bm.to_mesh(me); me.materials.append(MF); me.materials.append(ME); return me
for k in range(6):
    ob=bpy.data.objects.new('o',splinter(k)); sc.collection.objects.link(ob)
    for f in range(TURN):
        ob.rotation_euler=(f/TURN*2*math.pi,0,0); r.filepath=f'{OUT}/p_{k}_{f:02d}.png'; bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(ob)
