# The intro's wipe (Blender): an unseen board carving across the whole screen, left to right; see pack.py.

import bpy, math, sys, os
argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
OUT = argv[0]
FRAMES = int(argv[1]) if len(argv) > 1 else 90
RES = int(argv[2]) if len(argv) > 2 else 128
SAMPLES = int(argv[3]) if len(argv) > 3 else 24
ONLY = [int(x) for x in argv[4].split(',')] if len(argv) > 4 and argv[4] else None
SMOKE = (argv[5] != 'nosmoke') if len(argv) > 5 else True
FPS = 60
CACHE = os.path.join(OUT, 'cache')

bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.frame_start, sc.frame_end = 1, FRAMES
sc.render.fps = FPS
sc.render.resolution_x, sc.render.resolution_y = 800, 450
sc.render.film_transparent = True
sc.render.image_settings.file_format = 'PNG'
sc.render.image_settings.color_mode = 'RGBA'
sc.render.use_motion_blur = True
sc.render.motion_blur_shutter = 0.6
sc.view_settings.view_transform = 'Standard'
sc.view_settings.exposure = -2.15
sc.render.engine = 'CYCLES'
cy = sc.cycles
cy.samples = SAMPLES
cy.use_denoising = True
cy.denoiser = 'OPTIX'
cy.device = 'GPU'
prefs = bpy.context.preferences.addons['cycles'].preferences
for kind in ('OPTIX', 'CUDA'):
    try:
        prefs.compute_device_type = kind
        prefs.get_devices()
        for d in prefs.devices:
            d.use = d.type == kind
        break
    except Exception:
        pass
cy.volume_step_rate = 2.0
cy.max_bounces = 4
sc.gravity = (0, 0, -22.0)

# the camera: looking along +Y, the slope's edge just under the frame
cam = bpy.data.objects.new('cam', bpy.data.cameras.new('cam'))
sc.collection.objects.link(cam); sc.camera = cam
cam.location = (0, 0, 0); cam.rotation_euler = (math.radians(90), 0, 0)
cam.data.lens = 32

# light: a low sun from the front left, a cool sky
sun = bpy.data.objects.new('sun', bpy.data.lights.new('sun', 'SUN'))
sc.collection.objects.link(sun); sun.data.energy = 5.0
sun.rotation_euler = (math.radians(50), math.radians(-25), math.radians(-30))
world = bpy.data.worlds.new('w'); sc.world = world; world.use_nodes = True
world.node_tree.nodes['Background'].inputs[0].default_value = (0.55, 0.68, 0.85, 1)
world.node_tree.nodes['Background'].inputs[1].default_value = 1.2

# the board's edge: carving across the whole screen, left to right, just in front of the camera: a tall slab of
# snow torn up along it (leaning like a carve) and thrown right, up and at the camera
D, Z = 4.2, 0.0
bpy.ops.mesh.primitive_cube_add(size=1)
em = bpy.context.object; em.name = 'edge'
em.scale = (0.35, 0.8, 3.6)
em.rotation_euler = (0, math.radians(-14), 0)
import bmesh, random
random.seed(11)
bm = bmesh.new(); bm.from_mesh(em.data)
bmesh.ops.subdivide_edges(bm, edges=[e for e in bm.edges if abs(e.verts[0].co.z - e.verts[1].co.z) > 0.5], cuts=30)
jag = {}
for v in bm.verts:
    z = round(v.co.z, 3)
    if z not in jag:
        jag[z] = random.uniform(-1.1, 1.1) + 1.6 * math.sin(z * 9 + 0.7)
    v.co.x += jag[z] - 2.2 * (z * 2) ** 2
bm.to_mesh(em.data); bm.free()
PASS = int(0.5 * FPS)
for f, x in ((1, -3.9), (PASS, 4.6)):
    em.location = (x, D, Z); em.keyframe_insert('location', frame=f)
for fc in em.animation_data.action.fcurves:
    for k in fc.keyframe_points:
        k.interpolation = 'LINEAR'

ps = em.modifiers.new('spray', 'PARTICLE_SYSTEM').particle_system
p = ps.settings
p.count = 180000
p.frame_start, p.frame_end = 1, PASS
p.lifetime, p.lifetime_random = 200, 0.0
p.emit_from = 'VOLUME'
p.normal_factor = 0.0
p.object_align_factor = (9.0, -2.5, 4.0)
p.factor_random = 7.5
p.object_factor = 0.45
p.damping = 0.04
p.drag_factor = 0.15
p.use_rotations = False
p.physics_type = 'NEWTON'
p.timestep = 1 / FPS
p.subframes = 1
# the grains: little lumps of snow
bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=1, location=(0, -50, 0))
grain = bpy.context.object; grain.name = 'grain'
gm = bpy.data.materials.new('snow'); gm.use_nodes = True
b = gm.node_tree.nodes['Principled BSDF']
b.inputs['Base Color'].default_value = (0.92, 0.95, 1.0, 1)
b.inputs['Roughness'].default_value = 0.6
b.inputs['Subsurface Weight'].default_value = 0.3
b.inputs['Emission Color'].default_value = (0.85, 0.9, 1.0, 1)
b.inputs['Emission Strength'].default_value = 0.12
grain.data.materials.append(gm)
p.render_type = 'OBJECT'; p.instance_object = grain
em.show_instancer_for_render = False
p.particle_size = 0.02; p.size_random = 0.8
grain.hide_render = False

# turbulence: the air tearing the sheet into jets and clumps
bpy.ops.object.effector_add(type='TURBULENCE', location=(0, D, 0))
tb = bpy.context.object; tb.field.strength = 24; tb.field.size = 0.5; tb.field.flow = 0.0
bpy.ops.object.effector_add(type='TURBULENCE', location=(0, D, 0))
t2 = bpy.context.object; t2.field.strength = 75; t2.field.size = 1.1; t2.field.flow = 0.0; t2.field.seed = 7
# the clumps: fewer, bigger chunks torn out with the spray
em.modifiers.new('clumps', 'PARTICLE_SYSTEM')
ps2 = em.particle_systems[-1]
c = bpy.data.particles.new('clumps'); ps2.settings = c
c.count = 9000
c.frame_start, c.frame_end = 1, PASS
c.lifetime, c.lifetime_random = 200, 0.0
c.emit_from = 'VOLUME'
c.normal_factor = 0.0; c.object_align_factor = (8.0, -3.5, 4.5); c.factor_random = 6.0; c.object_factor = 0.5
c.drag_factor = 0.05
c.physics_type = 'NEWTON'; c.timestep = 1 / FPS
bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=1, location=(0, -60, 0))
clump = bpy.context.object; clump.name = 'clump'
dsp = clump.modifiers.new('rough', 'DISPLACE')
tex = bpy.data.textures.new('lumps', 'CLOUDS'); tex.noise_scale = 0.5; dsp.texture = tex; dsp.strength = 0.5
clump.data.materials.append(gm)
c.render_type = 'OBJECT'; c.instance_object = clump
c.particle_size = 0.05; c.size_random = 0.85
c.use_rotations = True; c.rotation_mode = 'NONE'; c.use_dynamic_rotation = True; c.angular_velocity_factor = 6

# the powder: smoke shed by the spray's grains
bpy.ops.mesh.primitive_cube_add(size=1, location=(1.0, D, 0.5))
dom = bpy.context.object; dom.name = 'domain'
dom.scale = (12, 6, 6)
fm = dom.modifiers.new('fluid', 'FLUID'); fm.fluid_type = 'DOMAIN'
ds = fm.domain_settings
ds.domain_type = 'GAS'
ds.resolution_max = RES
ds.cache_directory = CACHE
ds.cache_type = 'ALL'
ds.cache_frame_start, ds.cache_frame_end = 1, FRAMES
ds.use_dissolve_smoke = True; ds.dissolve_speed = 14; ds.use_dissolve_smoke_log = True
ds.vorticity = 0.25
ds.alpha = 0.0; ds.beta = 0.0
ds.use_adaptive_domain = False
ds.use_noise = True; ds.noise_scale = 2; ds.noise_strength = 1.4
vm = bpy.data.materials.new('powder'); vm.use_nodes = True
nt = vm.node_tree; nt.nodes.remove(nt.nodes['Principled BSDF'])
pv = nt.nodes.new('ShaderNodeVolumePrincipled')
pv.inputs['Color'].default_value = (0.95, 0.97, 1.0, 1)
pv.inputs['Density'].default_value = 0.9
pv.inputs['Emission Strength'].default_value = 0.4
pv.inputs['Emission Color'].default_value = (0.9, 0.95, 1.0, 1)
pv.inputs['Anisotropy'].default_value = 0.3
nt.links.new(pv.outputs[0], nt.nodes['Material Output'].inputs['Volume'])
dom.data.materials.append(vm)

ff = em.modifiers.new('flow', 'FLUID'); ff.fluid_type = 'FLOW'
fs = ff.flow_settings
fs.flow_type = 'SMOKE'; fs.flow_behavior = 'INFLOW'
fs.flow_source = 'PARTICLES'; fs.particle_system = ps
fs.smoke_color = (1, 1, 1)
fs.density = 0.5
fs.keyframe_insert('density', frame=PASS - 6)
fs.density = 0.0
fs.keyframe_insert('density', frame=PASS + 14)
fs.particle_size = 0.25
fs.use_initial_velocity = True; fs.velocity_factor = 0.9

bpy.context.view_layer.objects.active = dom
os.makedirs(OUT, exist_ok=True)
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, 'spray.blend'))
print('baking', RES, flush=True)
with bpy.context.temp_override(scene=sc):
    bpy.ops.ptcache.bake_all(bake=True)
if SMOKE:
    with bpy.context.temp_override(object=dom, active_object=dom):
        bpy.ops.fluid.bake_all()
else:
    dom.hide_render = True
print('baked', flush=True)
frames = ONLY or range(1, FRAMES + 1)
for f in frames:
    sc.frame_set(f)
    sc.render.filepath = os.path.join(OUT, 'f_%03d.png' % f)
    bpy.ops.render.render(write_still=True)
    print('frame', f, flush=True)
