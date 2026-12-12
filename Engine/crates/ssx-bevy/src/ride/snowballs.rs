//! The snowballs of the rider on foot (the On-foot mod): the ball in the hand and in the air, the puff where it bursts.
use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use ssx_physics::SIM_HZ;
use ssx_physics::foot::{MAX_BALLS, PUFF_TIME, THROW_RELEASE};

use super::Ride;
use crate::camera::FlyCam;
use crate::rider::skin::RiderRig;

const RADIUS: f32 = 0.055;
const CLUMPS: usize = 12;
const CLOUDS: usize = 3;

/// A part of a snowball's place: the ball, a clump of its burst, a cloud of its snow.
#[derive(Component, Clone, Copy)]
pub(super) enum Part {
    Ball(usize),
    Clump(usize, usize),
    Cloud(usize, usize),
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
    Color::linear_rgba(0.62, 0.66, 0.76, alpha)
}

pub(super) fn spawn(
    mut commands: Commands,
    ride: Res<Ride>,
    parts: Query<(), With<Part>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !ride.world().switches.on_foot || ride.state.foot.walk.is_none() || !parts.is_empty() {
        return;
    }
    let Ok(ball) = Sphere::new(1.0).mesh().ico(2) else { return };
    let (ball, quad) = (meshes.add(ball), meshes.add(Rectangle::new(2.0, 2.0)));
    let solid = materials.add(StandardMaterial { base_color: snow(1.0), unlit: true, ..default() });
    let spot = images.add(soft_spot());
    let hidden = || (Transform::default(), Visibility::Hidden, NotShadowCaster, NotShadowReceiver);
    commands.spawn((Part::InHand, Mesh3d(ball.clone()), MeshMaterial3d(solid.clone()), hidden()));
    for k in 0..MAX_BALLS {
        commands.spawn((Part::Ball(k), Mesh3d(ball.clone()), MeshMaterial3d(solid.clone()), hidden()));
        for i in 0..CLUMPS {
            commands.spawn((Part::Clump(k, i), Mesh3d(ball.clone()), MeshMaterial3d(solid.clone()), hidden()));
        }
        for i in 0..CLOUDS {
            let cloud = materials.add(StandardMaterial {
                base_color: snow(0.0),
                base_color_texture: Some(spot.clone()),
                alpha_mode: AlphaMode::Blend,
                unlit: true,
                double_sided: true,
                cull_mode: None,
                ..default()
            });
            commands.spawn((Part::Cloud(k, i), Mesh3d(quad.clone()), MeshMaterial3d(cloud), hidden()));
        }
    }
}

pub(super) fn place(
    ride: Res<Ride>,
    rig: Option<Res<RiderRig>>,
    cameras: Query<&Transform, (With<FlyCam>, Without<Part>)>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility, &MeshMaterial3d<StandardMaterial>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if parts.is_empty() {
        return;
    }
    let facing = cameras.iter().next().map_or(Quat::IDENTITY, |c| c.rotation);
    let lag = ride.render_lag.min(1.0 / SIM_HZ);
    let foot = &ride.state.foot;
    let shown = !ride.session.buffer.is_active();
    for (part, mut at, mut visible, material) in &mut parts {
        let place = match *part {
            Part::InHand => foot
                .walk
                .and_then(|w| w.throw)
                .filter(|t| *t < THROW_RELEASE)
                .and_then(|_| rig.as_ref()?.anim.drawn_joint("RightHand"))
                .map(|j| Transform::from_translation(j.p + j.q * Vec3::X * 0.09).with_scale(Vec3::splat(RADIUS))),
            Part::Ball(k) => foot.balls[k].filter(|b| b.burst.is_none()).map(|b| {
                Transform::from_translation(b.position - b.velocity * lag.min(b.age)).with_scale(Vec3::splat(RADIUS))
            }),
            Part::Clump(k, i) => {
                foot.balls[k].and_then(|b| b.burst.map(|(n, t)| (b, n, (t - lag).max(0.0)))).map(|(b, n, t)| {
                    let turn = TAU * noise(k, i, 1);
                    let side = n.any_orthonormal_vector();
                    let out = Quat::from_axis_angle(n, turn) * side;
                    let v = n * (0.8 + 2.4 * noise(k, i, 2)) + out * (0.4 + 2.0 * noise(k, i, 3));
                    let p = b.position + v * t - Vec3::Y * 4.9 * t * t;
                    let size = (0.010 + 0.022 * noise(k, i, 4)) * (1.0 - t / PUFF_TIME).max(0.0).sqrt();
                    Transform::from_translation(p).with_scale(Vec3::splat(size))
                })
            }
            Part::Cloud(k, i) => {
                foot.balls[k].and_then(|b| b.burst.map(|(n, t)| (b, n, (t - lag).max(0.0)))).map(|(b, n, t)| {
                    let u = t / PUFF_TIME;
                    if let Some(mut m) = materials.get_mut(&material.0) {
                        m.base_color = snow(0.75 * (1.0 - u).clamp(0.0, 1.0).powf(1.5));
                    }
                    let side = Quat::from_axis_angle(n, TAU * (i as f32 / CLOUDS as f32 + noise(k, i, 5)))
                        * n.any_orthonormal_vector();
                    let spread = 1.0 - (-5.0 * t).exp();
                    let p = b.position + n * (0.05 + 0.22 * spread) + side * 0.16 * spread + Vec3::Y * 0.10 * t;
                    let size = 0.08 + (0.22 + 0.16 * noise(k, i, 6)) * spread;
                    Transform::from_translation(p)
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
