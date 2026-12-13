//! The snowballs of the rider on foot (the On-foot mod): the ball in the hand and in the air, the puff where it bursts,
//! lit as the snow on the map they are in (its light, its shadows, its fog).
use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::VertexAttributeValues;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Extent3d, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use ssx_physics::SIM_HZ;
use ssx_physics::foot::{MAX_BALLS, PUFF_TIME, THROW_PRESSED, THROW_RELEASE};

use super::Ride;
use crate::camera::FlyCam;
use crate::render::lighting::game::LEVEL_LIGHT;
use crate::rider::skin::RiderRig;

const RADIUS: f32 = 0.045;
/// A ball's middle in the right hand, in its joint's axes: on the palm, where the fingers close round it.
const IN_PALM: Vec3 = Vec3::new(0.096, 0.006, -0.065);
const CLUMPS: usize = 12;
const CLOUDS: usize = 3;
/// How much of its way a ball's trail shows: the seconds behind it, the metres at most.
const TRAIL_TIME: f32 = 0.085;
const TRAIL_LONG: f32 = 5.0;

type SnowMaterial = ExtendedMaterial<StandardMaterial, SnowLit>;

/// The map's snow by the game's light, as the terrain is drawn.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub(super) struct SnowLit {
    #[storage(100, read_only)]
    light: Handle<ShaderBuffer>,
    #[uniform(101)]
    kind: Vec4,
}

impl MaterialExtension for SnowLit {
    fn fragment_shader() -> ShaderRef {
        "embedded://ssx_bevy/ride/snowball.wesl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

pub(crate) fn embed_shaders(app: &mut App) {
    bevy::asset::embedded_asset!(app, "snowball.wesl");
}

pub(super) fn register(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<SnowMaterial>::default());
}

/// A ball of snow pressed in the hands: round, not quite.
fn lump() -> Option<Mesh> {
    let mut mesh = Sphere::new(1.0).mesh().ico(5).ok()?;
    let Some(VertexAttributeValues::Float32x3(at)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION) else { return None };
    for p in at {
        let v = Vec3::from_array(*p);
        let wide = (v.x * 3.1 + 0.7).sin() * (v.y * 2.7 + 1.9).sin() + (v.z * 3.7 + v.x * 1.3).sin() * 0.7;
        let fine = (v.x * 11.0 + v.z * 5.0).sin() * (v.y * 13.0 - v.x * 4.0).sin() * (v.z * 12.0 + 1.0).cos();
        *p = (v * (1.0 + 0.05 * wide + 0.035 * fine)).to_array();
    }
    mesh.compute_smooth_normals();
    Some(mesh)
}

/// A ball's trail, from the ball (the origin) back along +Y to 1, a half wide each side: round at the ball, thin to its
/// end, clear at its edges.
fn ribbon() -> Mesh {
    const LONG: usize = 14;
    let (mut at, mut spot) = (Vec::new(), Vec::new());
    for k in 0..=LONG {
        let u = k as f32 / LONG as f32;
        let wide = (1.0 - u).powf(0.7);
        for side in [-1.0f32, 1.0] {
            at.push([side * wide, u, 0.0]);
            spot.push([0.5 + 0.5 * side, u]);
        }
    }
    let faces = (0..LONG as u32).flat_map(|k| [0, 1, 2, 1, 3, 2].map(|i| 2 * k + i)).collect();
    Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 0.0, 1.0]; at.len()])
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, at)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, spot)
        .with_inserted_indices(bevy::mesh::Indices::U32(faces))
}

/// The trail's cover: soft across, coming up behind the ball (no edge over it), gone by its end.
fn fading() -> Image {
    const N: u32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let across = ((x as f32 + 0.5) / N as f32 * 2.0 - 1.0).abs();
            let along = (y as f32 + 0.5) / N as f32;
            let edge = ((1.0 - across) / 0.55).clamp(0.0, 1.0);
            let start = (along / 0.30).min(1.0);
            let a = edge * edge * (3.0 - 2.0 * edge) * start * start * (3.0 - 2.0 * start) * (1.0 - along).powf(1.1);
            data.extend([255, 255, 255, (a * 255.0) as u8]);
        }
    }
    let size = Extent3d { width: N, height: N, depth_or_array_layers: 1 };
    Image::new(size, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD)
}

/// The crosshair, its parts in pixels from the middle of the screen.
#[derive(Component)]
pub(super) struct Crosshair;

fn spawn_crosshair(commands: &mut Commands) {
    let whole = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    };
    commands.spawn((Crosshair, whole, GlobalZIndex(1), Visibility::Hidden)).with_children(|c| {
        c.spawn(Node { width: px(0), height: px(0), ..default() }).with_children(|c| {
            // (a dot and four ticks, dark at the edges to be seen on snow)
            for (x, y, w, h) in [(0, 0, 4, 4), (-17, 0, 12, 3), (17, 0, 12, 3), (0, -17, 3, 12), (0, 17, 3, 12)] {
                for (edge, color) in [(4, Color::srgba(0.03, 0.05, 0.10, 0.85)), (0, Color::WHITE)] {
                    let (w, h) = (w + edge, h + edge);
                    let left = Val::Px(x as f32 - w as f32 * 0.5);
                    let top = Val::Px(y as f32 - h as f32 * 0.5);
                    let position_type = PositionType::Absolute;
                    let node = Node { position_type, left, top, width: px(w), height: px(h), ..default() };
                    c.spawn((node, BackgroundColor(color)));
                }
            }
        });
    });
}

/// Shows the crosshair while the arm is held back.
pub(super) fn crosshair(ride: Res<Ride>, mut shown: Query<&mut Visibility, With<Crosshair>>) {
    let aims = ride.state.foot.walk.is_some_and(|w| w.aims()) && !ride.session.buffer.is_active();
    for mut v in &mut shown {
        v.set_if_neq(if aims { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// A part of a snowball's place: the ball, a clump of its burst, a cloud of its snow.
#[derive(Component, Clone, Copy)]
pub(super) enum Part {
    Ball(usize),
    Clump(usize, usize),
    Cloud(usize, usize),
    Trail(usize),
    InHand,
}

/// A number from 0 to 1 for a part, the same each time.
fn noise(a: usize, b: usize, c: usize) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ (c as u32) << 13;
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    (h ^ h >> 13) as f32 / u32::MAX as f32
}

/// A soft round spot, white, clear at its edge.
fn soft_spot() -> Image {
    const N: u32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let at = |v: u32| (v as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let r = Vec2::new(at(x), at(y));
            let ragged = 0.12 * ((r.y.atan2(r.x) * 5.0).sin() + (r.y.atan2(r.x) * 3.0 + 1.0).cos()) * 0.5;
            let a = (1.0 - r.length() * (1.0 + ragged)).clamp(0.0, 1.0);
            data.extend([255, 255, 255, (a * a * (3.0 - 2.0 * a) * 255.0) as u8]);
        }
    }
    let size = Extent3d { width: N, height: N, depth_or_array_layers: 1 };
    Image::new(size, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD)
}

fn snow(alpha: f32) -> Color {
    Color::linear_rgba(1.0, 1.0, 1.0, alpha)
}

pub(super) fn spawn(
    mut commands: Commands,
    ride: Res<Ride>,
    parts: Query<(), With<Part>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<SnowMaterial>>,
) {
    if !ride.world().switches.on_foot || ride.state.foot.walk.is_none() || !parts.is_empty() {
        return;
    }
    let Some(ball) = lump() else { return };
    spawn_crosshair(&mut commands);
    let (ball, quad) = (meshes.add(ball), meshes.add(Rectangle::new(2.0, 2.0)));
    let lit = |puff: f32| SnowLit { light: LEVEL_LIGHT, kind: Vec4::X * puff };
    let solid = materials
        .add(SnowMaterial { base: StandardMaterial { base_color: snow(1.0), ..default() }, extension: lit(0.0) });
    let loose = materials
        .add(SnowMaterial { base: StandardMaterial { base_color: snow(1.0), ..default() }, extension: lit(0.6) });
    let spot = images.add(soft_spot());
    let hidden = || (Transform::default(), Visibility::Hidden, NotShadowCaster, NotShadowReceiver);
    let trail = materials.add(SnowMaterial {
        base: StandardMaterial {
            base_color: snow(0.80),
            base_color_texture: Some(images.add(fading())),
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            cull_mode: None,
            ..default()
        },
        extension: SnowLit { light: LEVEL_LIGHT, kind: Vec4::new(1.0, 1.0, 0.0, 0.0) },
    });
    let ribbon = meshes.add(ribbon());
    commands.spawn((Part::InHand, Mesh3d(ball.clone()), MeshMaterial3d(solid.clone()), hidden()));
    for k in 0..MAX_BALLS {
        commands.spawn((Part::Trail(k), Mesh3d(ribbon.clone()), MeshMaterial3d(trail.clone()), hidden()));
        commands.spawn((Part::Ball(k), Mesh3d(ball.clone()), MeshMaterial3d(solid.clone()), hidden()));
        for i in 0..CLUMPS {
            commands.spawn((Part::Clump(k, i), Mesh3d(ball.clone()), MeshMaterial3d(loose.clone()), hidden()));
        }
        for i in 0..CLOUDS {
            let cloud = materials.add(SnowMaterial {
                base: StandardMaterial {
                    base_color: snow(0.0),
                    base_color_texture: Some(spot.clone()),
                    alpha_mode: AlphaMode::Blend,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                },
                extension: lit(1.0),
            });
            commands.spawn((Part::Cloud(k, i), Mesh3d(quad.clone()), MeshMaterial3d(cloud), hidden()));
        }
    }
}

pub(super) fn place(
    ride: Res<Ride>,
    rig: Option<Res<RiderRig>>,
    cameras: Query<&Transform, (With<FlyCam>, Without<Part>)>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility, &MeshMaterial3d<SnowMaterial>)>,
    mut materials: ResMut<Assets<SnowMaterial>>,
) {
    if parts.is_empty() {
        return;
    }
    let facing = cameras.iter().next().map_or(Quat::IDENTITY, |c| c.rotation);
    let eye = cameras.iter().next().map(|c| c.translation);
    // (larger far away, or a long throw isn't seen)
    let far = |p: Vec3, each: f32, most: f32| eye.map_or(1.0, |e| (1.0 + (e - p).length() / each).min(most));
    let lag = ride.render_lag.min(1.0 / SIM_HZ);
    let foot = &ride.state.foot;
    let shown = !ride.session.buffer.is_active();
    for (part, mut at, mut visible, material) in &mut parts {
        let place = match *part {
            Part::InHand => foot
                .walk
                .and_then(|w| w.throw)
                .filter(|t| *t < THROW_RELEASE)
                .and_then(|t| Some((t, rig.as_ref()?.anim.drawn_joint("RightHand")?)))
                .map(|(t, j)| {
                    // (the snow gathers as the hand closes on it)
                    let size = RADIUS * (0.3 + 0.7 * (t / THROW_PRESSED).min(1.0));
                    Transform::from_translation(j.p + j.q * IN_PALM).with_rotation(j.q).with_scale(Vec3::splat(size))
                }),
            Part::Ball(k) => foot.balls[k].filter(|b| b.burst.is_none()).map(|b| {
                Transform::from_translation(b.position - b.velocity * lag.min(b.age))
                    .with_scale(Vec3::splat(RADIUS * far(b.position, 22.0, 6.0)))
            }),
            Part::Trail(k) => foot.balls[k].filter(|b| b.burst.is_none()).and_then(|b| {
                let p = b.position - b.velocity * lag.min(b.age);
                let speed = b.velocity.length();
                // (no farther back than the hand it left)
                let long = (speed * TRAIL_TIME.min(b.age - lag)).min(TRAIL_LONG);
                let back = -b.velocity.try_normalize()?;
                let side = back.cross(eye? - p).try_normalize()?;
                let wide = 0.85 * RADIUS * far(p, 22.0, 6.0);
                let turned = Quat::from_mat3(&Mat3::from_cols(side, back, side.cross(back)));
                (long > 0.1).then(|| {
                    Transform::from_translation(p + back * RADIUS)
                        .with_rotation(turned)
                        .with_scale(Vec3::new(wide, long, 1.0))
                })
            }),
            Part::Clump(k, i) => {
                foot.balls[k].and_then(|b| b.burst.map(|(n, t)| (b, n, (t - lag).max(0.0)))).map(|(b, n, t)| {
                    let turn = TAU * noise(k, i, 1);
                    let side = n.any_orthonormal_vector();
                    let out = Quat::from_axis_angle(n, turn) * side;
                    let v = n * (0.8 + 2.4 * noise(k, i, 2)) + out * (0.4 + 2.0 * noise(k, i, 3));
                    let big = far(b.position, 25.0, 7.0);
                    let p = b.position + (v * t - Vec3::Y * 4.9 * t * t) * big.sqrt();
                    let size = big * (0.010 + 0.022 * noise(k, i, 4)) * (1.0 - t / PUFF_TIME).max(0.0).sqrt();
                    Transform::from_translation(p).with_scale(Vec3::splat(size))
                })
            }
            Part::Cloud(k, i) => {
                foot.balls[k].and_then(|b| b.burst.map(|(n, t)| (b, n, (t - lag).max(0.0)))).map(|(b, n, t)| {
                    let u = t / PUFF_TIME;
                    if let Some(mut m) = materials.get_mut(&material.0) {
                        m.base.base_color = snow(0.75 * (1.0 - u).clamp(0.0, 1.0).powf(1.5));
                    }
                    let side = Quat::from_axis_angle(n, TAU * (i as f32 / CLOUDS as f32 + noise(k, i, 5)))
                        * n.any_orthonormal_vector();
                    let spread = 1.0 - (-5.0 * t).exp();
                    let big = far(b.position, 25.0, 7.0);
                    let p = b.position + (n * (0.05 + 0.22 * spread) + side * 0.16 * spread + Vec3::Y * 0.10 * t) * big;
                    let size = big * (0.08 + (0.22 + 0.16 * noise(k, i, 6)) * spread);
                    // (before the snow it lies on, or the flat sheet is cut off by it)
                    Transform::from_translation(p + facing * Vec3::Z * (1.8 * size))
                        .with_rotation(facing * Quat::from_rotation_z(TAU * noise(k, i, 7)))
                        .with_scale(Vec3::splat(size))
                })
            }
        };
        match place.filter(|_| shown) {
            Some(t) => {
                *at = t;
                visible.set_if_neq(Visibility::Visible);
            }
            None => {
                visible.set_if_neq(Visibility::Hidden);
            }
        }
    }
}
