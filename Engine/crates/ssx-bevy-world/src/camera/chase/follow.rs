use std::f32::consts::FRAC_PI_2;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use ssx_physics::SIM_HZ;

use super::{
    ActorState, CameraNoise, CameraQol, Chase, ChaseCamera, MetaState, NisRig, NisStart, Snapshot, StepContext,
    TICKS_SINCE_COLLISION, WARP_HINGE_OFFSET, camera_presets, initial_type, inputs, render_blend, view_fraction,
};
use crate::camera::graph::{Inputs, Shared, TutorialInputs};
use crate::camera::{CameraMode, FlyCam, GAME_FAR, GameProjection};
use crate::ride::Ride;
use crate::rider::skin::RiderRig;
use ssx_bevy_core::camera::{GAME_NEAR, GAME_REST_HFOV_DEG};
use ssx_bevy_core::world_bridge::{ChaseView, ViewerCamera};
use ssx_physics::session::camera::TutorialValues;

pub fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    mut mode: ResMut<CameraMode>,
    mut cameras: Query<(&Transform, &mut FlyCam, &mut Projection)>,
) {
    if !keys.just_pressed(KeyCode::Tab) {
        return;
    }
    *mode = match *mode {
        CameraMode::Fly => CameraMode::Chase,
        CameraMode::Chase => {
            for (transform, mut cam, mut projection) in &mut cameras {
                cam.sync_to(transform.rotation);
                set_projection(&mut projection, GAME_REST_HFOV_DEG, GAME_NEAR, GAME_FAR);
            }
            CameraMode::Fly
        }
    };
}

pub fn set_projection(projection: &mut Projection, hfov_deg: f32, near: f32, far: f32) {
    if let Projection::Custom(custom) = projection
        && let Some(p) = custom.get_mut::<GameProjection>()
    {
        p.hfov_deg = hfov_deg;
        p.near = near;
        p.far = far;
    }
}

pub fn fov_near(projection: &Projection) -> (f32, f32) {
    match projection {
        Projection::Custom(custom) => {
            custom.get::<GameProjection>().map_or((GAME_REST_HFOV_DEG, GAME_NEAR), |p| (p.hfov_deg, p.near))
        }
        _ => (GAME_REST_HFOV_DEG, GAME_NEAR),
    }
}

fn current_view<'a>(mut cameras: impl Iterator<Item = (&'a Transform, &'a Projection)>) -> Snapshot {
    let Some((transform, projection)) = cameras.next() else {
        return Snapshot {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            fov_deg: GAME_REST_HFOV_DEG,
            near: GAME_NEAR,
        };
    };
    let (fov_deg, near) = fov_near(projection);
    Snapshot {
        position: transform.translation,
        rotation: transform.rotation * Quat::from_rotation_y(FRAC_PI_2),
        fov_deg,
        near,
    }
}

impl Chase {
    fn follow_filtered(&mut self, i: Inputs, ticks: f32) -> Inputs {
        let v = i.velocity;
        let filtered = v + (self.followed_velocity - v) * (-0.1 * ticks).exp();
        self.followed_velocity = if filtered.is_finite() { filtered } else { v };
        Inputs { velocity: self.followed_velocity, ..i }
    }
}

fn catch_up(
    camera: &mut ChaseCamera,
    ride: &Ride,
    rig: Option<&mut RiderRig>,
    clip: Option<&CameraNoise>,
    view: impl FnOnce() -> Snapshot,
    (restore, spectate, qol): (Option<i32>, Option<&super::SpectateTarget>, CameraQol),
) {
    camera.begin_run(ride.run());
    if let (Some(saved), Some(c)) = (restore, camera.0.as_mut()) {
        c.restore_fallback(saved);
    }
    let fresh = camera.0.as_ref().and_then(|c| ride.steps.checked_sub(c.steps));
    if fresh == Some(0) {
        return;
    }
    let target = spectate.and_then(|t| t.rider.zip(t.inputs));
    if let Some((rider, i)) = target {
        let presets = camera_presets(ride, qol.0);
        let tutorial = TutorialInputs { values: TutorialValues::with_presets(&ride.camera_presets), ..i.tutorial };
        let i = Inputs { presets, tutorial, qol: qol.0, ..i };
        match camera.0.as_mut() {
            Some(c) if c.spectating == Some(rider) && fresh == Some(1) => {
                c.take_camera_type(&ride.session.camera);
                let i = c.follow_filtered(i, ride.step().1);
                let s = c.update(StepContext::of(ride), &i, ride.step().1, clip);
                (c.prev, c.curr, c.steps) = (c.curr, s, ride.steps);
            }
            _ => {
                info!("chase camera: the spectator's camera on {rider:?} at step {}", ride.steps);
                let kept = camera.0.as_ref().map(Chase::actor_state);
                let mut c = Chase::new(ride, &i, view(), clip, kept.as_ref());
                (c.spectating, c.followed_velocity) = (Some(rider), i.velocity);
                camera.0 = Some(c);
            }
        }
        return;
    }
    let i = inputs(ride, rig, qol.0);
    let (ctx, dt) = (StepContext::of(ride), if ride.steps == 0 { 0.0 } else { ride.step().1 });
    let mut kept = None;
    if camera.0.as_ref().is_some_and(|c| c.spectating.is_some()) {
        info!("chase camera: the spectator's camera ends at step {}: the player's own", ride.steps);
        kept = camera.0.take().map(|c| ActorState {
            meta: MetaState::types(&c.meta),
            camera_type_writes: c.camera_type_writes,
            ..built_state(ride, &i)
        });
    }
    let fresh = fresh.filter(|_| camera.0.is_some());
    if let Some((v, nis_rig, warped)) = nis_view(ride) {
        match camera.0.as_mut() {
            Some(c) if c.nis && fresh == Some(1) => {
                c.take_camera_type(&ride.session.camera);
                let v = c.nis_update(ctx, &i, dt, clip, (nis_rig.as_ref(), v));
                (c.prev, c.curr, c.steps, c.nis_rig) = (c.curr, v, ride.steps, nis_rig);
                c.view_warps = (c.view_warps.1, c.view_warps.1.wrapping_add(u32::from(warped)));
            }
            _ => {
                let start = NisStart {
                    steps: ride.steps,
                    run: ride.run(),
                    view: v,
                    rig: nis_rig,
                    warped,
                    blend: camera_entry_blend(ride),
                };
                let built = kept.unwrap_or_else(|| built_state(ride, &i));
                let mut c = Chase::enter_nis(camera.0.take(), built, start);
                c.take_camera_type(&ride.session.camera);
                c.curr = c.nis_update(ctx, &i, dt, clip, (nis_rig.as_ref(), v));
                camera.0 = Some(c);
            }
        }
        return;
    }
    // TODO(guess): without a camera-end object the outro's `SF_Cam_Vista` takes `CameraController3PFar_Ground`; the normal 3P camera stands in (no disc drop lacks one); settle: porting the far camera graph.
    if camera.0.as_ref().is_some_and(|c| c.nis)
        && let Some(mut c) = camera.0.take()
    {
        c.take_camera_type(&ride.session.camera);
        camera.0 = Some(match c.nis_rig {
            Some(r) => Chase::after_nis(ctx, &i, (&c, r), ride.previous_step().traj, dt, clip),
            None => Chase::new(ride, &i, c.curr, clip, Some(&c.actor_state())),
        });
        return;
    }
    match camera.0.as_mut() {
        Some(c) if fresh == Some(1) => {
            c.take_camera_type(&ride.session.camera);
            let s = c.update(ctx, &i, dt, clip);
            (c.prev, c.curr, c.steps) = (c.curr, s, ride.steps);
        }
        _ => {
            let kept = camera.0.as_ref().map(Chase::actor_state).or(kept);
            camera.0 = Some(Chase::new(ride, &i, view(), clip, kept.as_ref()));
        }
    }
}

fn built_state(ride: &Ride, i: &Inputs) -> ActorState {
    ActorState {
        shared: Shared::new(ride.state.level_start + WARP_HINGE_OFFSET, &i.presets),
        meta: MetaState::typed(initial_type(ride)),
        ticks_since_collision: TICKS_SINCE_COLLISION,
        camera_type_writes: ride.session.camera.camera_type_writes,
    }
}

fn camera_entry_blend(ride: &Ride) -> Option<ssx_assets::anim_graph::Blend> {
    let intro = ride.state.start.as_ref()?.intro.as_ref()?;
    Some(intro.assets.nis.camera_entry_blend.clone()).filter(|b| b.blend_time > 0.0)
}

fn nis_view(ride: &Ride) -> Option<(Snapshot, Option<NisRig>, bool)> {
    let intro = ride.state.start.as_ref()?.intro.as_ref()?;
    let (pose, _) = ride.step();
    if let Some(v) = intro.camera((pose.traj_rot, pose.traj)) {
        let rig = NisRig {
            trajectory: v.trajectory,
            eye: v.eye,
            fov_deg: v.hfov_deg,
            interest: v.interest,
            near: v.near,
            nis_orientation: intro.orientation,
            start_position: ride.state.level_start,
        };
        let (traj_rot, traj_pos) = v.trajectory;
        let near = super::collision::post_update_near(
            &ride.world().collision,
            traj_pos,
            traj_rot,
            v.hfov_deg,
            v.near.unwrap_or(super::collision::DEFAULT_NEAR_CLIPPING_PLANE),
        );
        let view = Snapshot { position: v.position, rotation: v.rotation, fov_deg: v.hfov_deg, near };
        return Some((view, Some(rig), intro.camera_warped()));
    }
    let cut = intro.assets.choice.variant == ssx_physics::nis::IntroVariant::Outro
        && matches!(intro.scene, ssx_physics::nis::Scene::Jump { .. });
    let v = ride.vista.filter(|_| cut)?;
    let near = super::collision::post_update_near(
        &ride.world().collision,
        v.position,
        v.rotation,
        v.fov_deg,
        ride.camera_presets.near_plane,
    );
    Some((Snapshot { position: v.position, rotation: v.rotation, fov_deg: v.fov_deg, near }, None, false))
}

pub(super) fn step(
    mode: Res<CameraMode>,
    ride: Res<Ride>,
    mut rig: Option<ResMut<RiderRig>>,
    mut camera: ResMut<ChaseCamera>,
    cameras: Query<(&Transform, &Projection), With<FlyCam>>,
    (clip, spectate): (Option<Res<CameraNoise>>, Option<Res<super::SpectateTarget>>),
    (mut link, qol): (Option<ResMut<ssx_bevy_core::world_bridge::CameraTypeLink>>, Res<CameraQol>),
) {
    if *mode == CameraMode::Chase {
        let restore = link.as_mut().and_then(|l| l.restore.take());
        let view = || current_view(cameras.iter());
        let more = (restore, spectate.as_deref(), *qol);
        catch_up(&mut camera, &ride, rig.as_deref_mut(), clip.as_deref(), view, more);
    }
    report_type(&mut camera, link);
}

fn report_type(camera: &mut ChaseCamera, link: Option<ResMut<ssx_bevy_core::world_bridge::CameraTypeLink>>) {
    let (Some(mut l), Some(c)) = (link, camera.0.as_mut()) else { return };
    if l.current != Some(c.meta.camera_type) {
        l.current = Some(c.meta.camera_type);
    }
    if let Some(p) = c.picked.take() {
        l.picked = Some(p);
    }
}

#[derive(SystemParam)]
pub struct FollowSources<'w> {
    clip: Option<Res<'w, CameraNoise>>,
    spectate: Option<Res<'w, super::SpectateTarget>>,
    viewer: Option<Res<'w, ViewerCamera>>,
    qol: Res<'w, CameraQol>,
}

pub fn follow(
    mode: Res<CameraMode>,
    ride: Res<Ride>,
    mut rig: Option<ResMut<RiderRig>>,
    mut camera: ResMut<ChaseCamera>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<FlyCam>>,
    sources: FollowSources,
    mut link: Option<ResMut<ssx_bevy_core::world_bridge::CameraTypeLink>>,
) {
    if *mode != CameraMode::Chase {
        return;
    }
    let FollowSources { clip, spectate, viewer, qol } = sources;
    let restore = link.as_mut().and_then(|l| l.restore.take());
    let view = || current_view(cameras.iter());
    catch_up(&mut camera, &ride, rig.as_deref_mut(), clip.as_deref(), view, (restore, spectate.as_deref(), *qol));
    report_type(&mut camera, link);
    let Some(c) = camera.0.as_ref() else { return };
    let t = (ride.render_time * SIM_HZ - (c.steps as f32 - 1.0)).clamp(0.0, 1.0);
    let view = render_blend(&c.prev, &c.curr, view_fraction(c.view_warps.0 == c.view_warps.1, t));
    let rotation = view.rotation * Quat::from_rotation_y(-FRAC_PI_2);
    let placed = Transform::from_translation(view.position).with_rotation(rotation);
    let (placed, fov) = on_foot_view(&ride, placed, view.fov_deg);
    let placed = viewer.and_then(|v| v.chase_view).map_or(placed, |view| debug_view(&ride, view));
    let far = ride.camera_presets.far_plane;
    for (mut transform, mut projection) in &mut cameras {
        *transform = placed;
        set_projection(&mut projection, fov, view.near, far);
    }
}

const FOOT_FOV_DEG: f32 = 72.0;
const FOOT_AIM_FOV_DEG: f32 = 14.0;

// PORT(choice): the camera on foot is the port's (pull request #147: 72° narrowed by up to 14° while aiming a
// snowball, eased in and out with the stepping off and on); SSX 2012 has no rider off the board and so no camera
// for one.
fn on_foot_view(ride: &Ride, ride_view: Transform, fov_deg: f32) -> (Transform, f32) {
    let foot = ride.render.foot;
    if foot.weight <= 0.0 {
        return (ride_view, fov_deg);
    }
    let at = ride.render.traj;
    let view = Transform::from_translation(at + foot.eye).looking_at(at + foot.target, Vec3::Y);
    let w = foot.weight * foot.weight * (3.0 - 2.0 * foot.weight);
    let placed = Transform::from_translation(ride_view.translation.lerp(view.translation, w))
        .with_rotation(ride_view.rotation.slerp(view.rotation, w));
    (placed, fov_deg + (FOOT_FOV_DEG - FOOT_AIM_FOV_DEG * foot.aim - fov_deg) * w)
}

fn debug_view(ride: &Ride, (kind, distance): (ChaseView, f32)) -> Transform {
    let v = ride.state.velocity;
    let forward = Vec3::new(v.x, 0.0, v.z).try_normalize().unwrap_or(Vec3::X);
    let target = ride.render.traj - Vec3::Y * 0.35;
    let (eye, up) = match kind {
        ChaseView::Side => (target + forward.cross(Vec3::Y) * distance + Vec3::Y * 0.3, Vec3::Y),
        ChaseView::Front => (target + forward * distance + Vec3::Y * 0.5, Vec3::Y),
        ChaseView::Top => (target + Vec3::Y * distance, forward),
    };
    Transform::from_translation(eye).looking_at(target, up)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_view_inverts_the_drawn_rotation() {
        let game = Quat::from_rotation_y(0.7) * Quat::from_rotation_z(-0.3);
        let transform = Transform::from_xyz(1.0, 2.0, 3.0).with_rotation(game * Quat::from_rotation_y(-FRAC_PI_2));
        let projection = Projection::default();
        let view = current_view([(&transform, &projection)].into_iter());
        assert!(view.rotation.angle_between(game) < 1e-5 && view.position == Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(view.fov_deg, GAME_REST_HFOV_DEG);
    }
}
