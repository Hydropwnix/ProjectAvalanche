// PORT(choice): the spectator's camera. The retail game has no spectator; the port's online modes (a server's round, a
// RiderNet Global Event) let a player watch the others. Three views: the watched rider's own chase camera (`Follow`),
// an orbit about the watched rider the spectator turns (`Rotate`), and a flight through the level (`Free`). The chase
// camera keeps running under the other two (its `SpectateTarget` stays), so a return to `Follow` has no cut to rebuild.

use std::f32::consts::FRAC_PI_2;

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use ssx_physics::session::bots::spawner::Holder;

use super::FlyCam;
use super::chase::set_projection;
use crate::ride::Ride;

const HFOV_DEG: f32 = 70.0;
const PAD_USED: f32 = 0.3;
const MOUSE_USED: f32 = 4.0;
const NEAR: f32 = 0.3;
const MOUSE_LOOK: f32 = 0.0025;
const STICK_LOOK: f32 = 2.6;
const STICK_DEAD: f32 = 0.2;
const MAX_PITCH: f32 = FRAC_PI_2 - 0.05;
const ORBIT_PITCH: (f32, f32) = (-0.1, 1.35);
const ORBIT_DISTANCE: (f32, f32) = (2.5, 40.0);
const ORBIT_START: (f32, f32) = (0.3, 8.0);
// (over the trajectory, which is at the hips: the orbit turns about a point clear of the slope and looks at the rider)
const ORBIT_HEIGHT: f32 = 1.0;
const ORBIT_AIM: f32 = 0.1;
const ZOOM_STEP: f32 = 1.15;
const STICK_ZOOM: f32 = 1.8;
const FREE_SPEED: (f32, f32) = (4.0, 400.0);
const FREE_START_SPEED: f32 = 30.0;
const FREE_FAST: f32 = 3.0;
const SPEED_STEP: f32 = 1.2;
const PIXELS_PER_NOTCH: f32 = 50.0;
const RADIUS: f32 = 0.6;
const CLASS_MASK: u32 = 0x1C00;
const MAX_FRAME: f32 = 0.1;
/// Fast forward and rewind of a watched ghost, times its own speed.
const SCRUB: f32 = 4.0;
/// The list's focus while a direction is held: the wait, then the time per row.
const LIST_REPEAT: (f32, f32) = (0.4, 0.1);
const LIST_STICK: f32 = 0.5;
const REACH_RATE: f32 = 4.0;
/// Farther than a rider or a ghost in fast forward comes in a step: it was put there.
const PATH_JUMP: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum View {
    #[default]
    Follow,
    Rotate,
    Free,
}

impl View {
    fn next(self) -> Self {
        match self {
            Self::Follow => Self::Rotate,
            Self::Rotate => Self::Free,
            Self::Free => Self::Follow,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Session = 1,
    LiveEvent = 2,
}

/// A watched ghost's playback, as the spectator's keys have it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    pub paused: bool,
    /// Fast forward (1) or rewind (-1), while its key is held.
    scrub: f32,
    again: bool,
}

impl Playback {
    /// The recording's rate: its own speed is 1.
    pub fn rate(&self) -> f32 {
        if self.scrub != 0.0 { self.scrub * SCRUB } else { f32::from(u8::from(!self.paused)) }
    }

    /// The run asked for from its start.
    pub fn take_again(&mut self) -> bool {
        std::mem::take(&mut self.again)
    }
}

#[derive(Resource, Debug)]
pub struct Spectator {
    by: u8,
    pub controls: bool,
    pub view: View,
    /// The device last used is a pad: the bar shows its buttons.
    pub pad: bool,
    pub watched: Option<Vec3>,
    pub eye: Option<Vec3>,
    /// The watched rider's place at the last two steps, and the newest one's number (a Global Event's, whose riders
    /// go by the ride's steps).
    path: Option<(u64, Vec3, Vec3)>,
    /// The playback of the ghost watched; none while a rider is.
    pub ghost: Option<Playback>,
    /// The player hid the UI, until the same key again or the pause menu.
    pub ui_hidden: bool,
    /// The list of runs and players is open: the keys are its own.
    pub list: bool,
    list_step: i32,
    list_choice: bool,
    list_held: (i32, f32),
    step: i32,
    orbit: Option<(f32, f32, f32)>,
    /// The rotate camera's distance as drawn: in at once before terrain, out again slowly.
    reach: Option<f32>,
    free: Option<(Vec3, f32, f32)>,
    speed: f32,
    cursor: Option<(CursorGrabMode, bool)>,
}

impl Default for Spectator {
    fn default() -> Self {
        Self {
            by: 0,
            controls: false,
            view: View::Follow,
            pad: false,
            watched: None,
            eye: None,
            path: None,
            ghost: None,
            ui_hidden: false,
            list: false,
            list_step: 0,
            list_choice: false,
            list_held: (0, 0.0),
            step: 0,
            orbit: None,
            reach: None,
            free: None,
            speed: FREE_START_SPEED,
            cursor: None,
        }
    }
}

impl Spectator {
    pub fn active(&self) -> bool {
        self.by != 0
    }

    pub fn on(&self, by: Source) -> bool {
        self.by & by as u8 != 0
    }

    pub fn set(&mut self, by: Source, on: bool) {
        let was = self.by;
        self.by = if on { was | by as u8 } else { was & !(by as u8) };
        if (was == 0) != (self.by == 0) {
            let cursor = self.cursor.take();
            *self = Self { by: self.by, cursor, pad: self.pad, ..Self::default() };
        }
    }

    /// The watched rider's place at the ride's step `steps`.
    pub fn stepped(&mut self, steps: u64, at: Option<Vec3>) {
        self.path = at.map(|at| match self.path {
            Some((s, before, _)) if s == steps => (s, before, at),
            Some((s, _, last)) if s + 1 == steps && last.distance(at) < PATH_JUMP => (steps, last, at),
            _ => (steps, at, at),
        });
    }

    pub fn take_step(&mut self) -> i32 {
        std::mem::take(&mut self.step)
    }

    /// The rows the list's focus moves, and whether its row was chosen.
    pub fn take_list(&mut self) -> (i32, bool) {
        (std::mem::take(&mut self.list_step), std::mem::take(&mut self.list_choice))
    }

    pub fn close_list(&mut self) {
        self.list = false;
        self.take_list();
    }

    /// The rider or run picked in the list: seen at once, also from the free camera, which belongs to no rider.
    pub fn picked(&mut self) {
        self.close_list();
        if self.view == View::Free {
            self.show(View::Follow);
        }
    }

    fn list_way(&mut self, way: i32, dt: f32) {
        let (was, left) = self.list_held;
        if way != was {
            self.list_held = (way, LIST_REPEAT.0);
            self.list_step += way;
        } else if way != 0 && left <= dt {
            self.list_held.1 = LIST_REPEAT.1;
            self.list_step += way;
        } else {
            self.list_held.1 = left - dt;
        }
    }

    pub fn show(&mut self, view: View) {
        if view != self.view {
            match view {
                View::Follow => {}
                View::Rotate => self.orbit = None,
                View::Free => self.free = None,
            }
            self.view = view;
        }
    }

    /// The free camera belongs to no rider: only another view leaves it.
    fn step_rider(&mut self, by: i32) {
        if self.view != View::Free {
            self.step += by;
        }
    }
}

fn stick(v: Vec2) -> Vec2 {
    let l = v.length();
    if l <= STICK_DEAD { Vec2::ZERO } else { v / l * ((l - STICK_DEAD) / (1.0 - STICK_DEAD)).min(1.0) }
}

fn facing(yaw: f32, pitch: f32) -> Vec3 {
    let (s, c) = pitch.sin_cos();
    Vec3::new(c * yaw.cos(), s, c * yaw.sin())
}

fn angles(dir: Vec3) -> (f32, f32) {
    (dir.z.atan2(dir.x), dir.y.clamp(-1.0, 1.0).asin())
}

struct Moves {
    cycle: bool,
    pick: Option<View>,
    rider: i32,
    look: Vec2,
    turn: Vec2,
    walk: Vec3,
    wheel: f32,
    zoom: f32,
    fast: bool,
    hide: bool,
}

/// Whether a pad (true) or the keyboard and mouse (false) were used this frame; a stick or a mouse at rest is neither.
fn device(
    keys: &ButtonInput<KeyCode>,
    mouse: &ButtonInput<MouseButton>,
    motion: Vec2,
    wheel: f32,
    pads: &Query<&Gamepad>,
) -> Option<bool> {
    let trigger = |p: &Gamepad, b| p.get(b).unwrap_or(0.0) > PAD_USED;
    let pad = pads.iter().any(|p| {
        p.get_just_pressed().next().is_some()
            || stick(p.left_stick()) != Vec2::ZERO
            || stick(p.right_stick()) != Vec2::ZERO
            || trigger(p, GamepadButton::LeftTrigger2)
            || trigger(p, GamepadButton::RightTrigger2)
    });
    let board = keys.get_just_pressed().next().is_some()
        || mouse.get_just_pressed().next().is_some()
        || motion.length() > MOUSE_USED
        || wheel != 0.0;
    if pad { Some(true) } else { board.then_some(false) }
}

fn read(
    view: View,
    keys: &ButtonInput<KeyCode>,
    mouse: &ButtonInput<MouseButton>,
    motion: Vec2,
    wheel: f32,
    pads: &Query<&Gamepad>,
) -> Moves {
    let pad = |b: GamepadButton| pads.iter().any(|p| p.just_pressed(b));
    let held = |k: KeyCode| f32::from(u8::from(keys.pressed(k)));
    let aimed = view != View::Follow;
    let next = keys.just_pressed(KeyCode::ArrowRight)
        || keys.just_pressed(KeyCode::KeyE)
        || pad(GamepadButton::RightTrigger)
        || pad(GamepadButton::DPadRight)
        || (aimed && mouse.just_pressed(MouseButton::Left));
    let previous = keys.just_pressed(KeyCode::ArrowLeft)
        || keys.just_pressed(KeyCode::KeyQ)
        || pad(GamepadButton::LeftTrigger)
        || pad(GamepadButton::DPadLeft)
        || (aimed && mouse.just_pressed(MouseButton::Right));
    let pick = [(KeyCode::Digit1, View::Follow), (KeyCode::Digit2, View::Rotate), (KeyCode::Digit3, View::Free)]
        .into_iter()
        .find(|(k, _)| keys.just_pressed(*k))
        .map(|(_, v)| v);
    let longer = |a: Vec2, b: Vec2| if b.length() > a.length() { b } else { a };
    let right = pads.iter().map(|p| stick(p.right_stick())).fold(Vec2::ZERO, longer);
    let left = pads.iter().map(|p| stick(p.left_stick())).fold(Vec2::ZERO, longer);
    let trigger = |b: GamepadButton| pads.iter().map(|p| p.get(b).unwrap_or(0.0)).fold(0.0, f32::max);
    let (lt, rt) = (trigger(GamepadButton::LeftTrigger2), trigger(GamepadButton::RightTrigger2));
    let walk = Vec3::new(
        held(KeyCode::KeyD) - held(KeyCode::KeyA) + left.x,
        held(KeyCode::Space) + held(KeyCode::KeyE) - held(KeyCode::ControlLeft) - held(KeyCode::KeyQ) + rt - lt,
        held(KeyCode::KeyW) - held(KeyCode::KeyS) + left.y,
    );
    Moves {
        cycle: keys.just_pressed(KeyCode::KeyC) || pad(GamepadButton::North),
        pick,
        rider: i32::from(next) - i32::from(previous),
        look: motion,
        turn: right,
        walk: walk.clamp(Vec3::NEG_ONE, Vec3::ONE),
        wheel,
        zoom: rt - lt,
        fast: keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])
            || pads.iter().any(|p| p.pressed(GamepadButton::South)),
        hide: keys.just_pressed(KeyCode::KeyH) || pad(GamepadButton::RightThumb),
    }
}

/// The list's keys: its focus, a choice, and the way out.
fn list(s: &mut Spectator, keys: &ButtonInput<KeyCode>, pads: &Query<&Gamepad>, dt: f32) {
    let pad = |b: GamepadButton| pads.iter().any(|p| p.just_pressed(b));
    let held = |b: GamepadButton, up: bool| {
        pads.iter()
            .any(|p| p.pressed(b) || if up { p.left_stick().y > LIST_STICK } else { p.left_stick().y < -LIST_STICK })
    };
    let down = keys.any_pressed([KeyCode::ArrowDown, KeyCode::KeyS]) || held(GamepadButton::DPadDown, false);
    let up = keys.any_pressed([KeyCode::ArrowUp, KeyCode::KeyW]) || held(GamepadButton::DPadUp, true);
    s.list_way(i32::from(down) - i32::from(up), dt);
    s.list_choice |= keys.just_pressed(KeyCode::Space) || pad(GamepadButton::South);
    if keys.just_pressed(KeyCode::Backspace) || pad(GamepadButton::East) {
        s.close_list();
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn drive(
    mut s: ResMut<Spectator>,
    ride: Option<Res<Ride>>,
    time: Res<Time<Real>>,
    (keys, mouse, motion, scroll): (
        Res<ButtonInput<KeyCode>>,
        Res<ButtonInput<MouseButton>>,
        Res<AccumulatedMouseMotion>,
        Res<AccumulatedMouseScroll>,
    ),
    pads: Query<&Gamepad>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<FlyCam>>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    // (also in the menus, so that the bar starts with the device the watch was picked with)
    if let Some(pad) = device(&keys, &mouse, motion.delta, scroll.delta.y, &pads)
        && s.pad != pad
    {
        s.pad = pad;
    }
    let mut cursor = cursor.iter_mut().next();
    let on = s.active() && ride.is_some();
    let aim = on && s.controls && s.view != View::Follow;
    if let Some(c) = cursor.as_mut() {
        if aim && s.cursor.is_none() {
            s.cursor = Some((c.grab_mode, c.visible));
            c.grab_mode = CursorGrabMode::Locked;
            c.visible = false;
        } else if !aim && let Some((grab, visible)) = s.cursor.take() {
            c.grab_mode = grab;
            c.visible = visible;
        }
    }
    let (true, Some(ride)) = (on, ride) else { return };
    let Some((mut transform, mut projection)) = cameras.iter_mut().next() else { return };
    let dt = time.delta_secs().min(MAX_FRAME);
    let listed = s.list;
    if !s.controls {
        s.close_list();
    } else if keys.just_pressed(KeyCode::Tab) || pads.iter().any(|p| p.just_pressed(GamepadButton::Select)) {
        s.close_list();
        s.list = !listed;
    } else if listed {
        list(&mut s, &keys, &pads, dt);
    }
    // (also in the frame the list closes in: its keys are no camera's)
    let controls = s.controls && !listed && !s.list;
    if controls {
        let wheel = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_NOTCH,
        };
        let look = if s.cursor.is_some() { motion.delta } else { Vec2::ZERO };
        let m = read(s.view, &keys, &mouse, look, wheel, &pads);
        s.step_rider(m.rider);
        s.ui_hidden ^= m.hide;
        if let Some(v) = m.pick {
            s.show(v);
        } else if m.cycle {
            let v = s.view.next();
            s.show(v);
        }
        match s.view {
            View::Follow => {}
            View::Rotate => {
                if let Some((yaw, pitch, distance)) = s.orbit.as_mut() {
                    *yaw += m.look.x * MOUSE_LOOK + m.turn.x * STICK_LOOK * dt;
                    *pitch = (*pitch + m.look.y * MOUSE_LOOK - m.turn.y * STICK_LOOK * dt)
                        .clamp(ORBIT_PITCH.0, ORBIT_PITCH.1);
                    *distance = (*distance * ZOOM_STEP.powf(-m.wheel) * STICK_ZOOM.powf(-m.zoom * dt))
                        .clamp(ORBIT_DISTANCE.0, ORBIT_DISTANCE.1);
                }
            }
            View::Free => {
                s.speed = (s.speed * SPEED_STEP.powf(m.wheel)).clamp(FREE_SPEED.0, FREE_SPEED.1);
                let speed = s.speed * if m.fast { FREE_FAST } else { 1.0 };
                if let Some((eye, yaw, pitch)) = s.free.as_mut() {
                    *yaw += m.look.x * MOUSE_LOOK + m.turn.x * STICK_LOOK * dt;
                    *pitch = (*pitch - m.look.y * MOUSE_LOOK + m.turn.y * STICK_LOOK * dt).clamp(-MAX_PITCH, MAX_PITCH);
                    let forward = facing(*yaw, *pitch);
                    let side = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
                    let by = (forward * m.walk.z + side * m.walk.x + Vec3::Y * m.walk.y) * speed * dt;
                    *eye = moved(&ride, *eye, by);
                }
            }
        }
    }
    if let Some(p) = s.ghost.as_mut() {
        play(p, controls, &keys, &pads);
    }
    let far = ride.camera_presets.far_plane;
    match s.view {
        View::Follow => s.reach = None,
        View::Rotate => {
            let Some(at) = s.watched else {
                s.eye = Some(transform.translation);
                s.reach = None;
                return;
            };
            let focus = at + Vec3::Y * ORBIT_HEIGHT;
            let (yaw, pitch, distance) = *s.orbit.get_or_insert_with(|| {
                // The orbit opens from where the chase camera stands, so the change of view has no jump in direction.
                let out = transform.translation - focus;
                let (yaw, _) = angles(out.normalize_or(Vec3::NEG_X));
                (yaw, ORBIT_START.0, out.length().clamp(ORBIT_START.1 * 0.75, ORBIT_START.1 * 1.5))
            });
            let out = facing(yaw, pitch);
            let reach = match ride.world().collision.sphere_cast_masked(focus, out, distance, RADIUS, CLASS_MASK) {
                Some(hit) => hit.t.clamp(1.5, distance),
                None => distance,
            };
            let reach = match s.reach {
                Some(r) if r < reach => r + (reach - r) * (1.0 - (-REACH_RATE * dt).exp()),
                _ => reach,
            };
            s.reach = Some(reach);
            let aim = at + Vec3::Y * ORBIT_AIM;
            *transform = Transform::from_translation(focus + out * reach).looking_at(aim, Vec3::Y);
            set_projection(&mut projection, HFOV_DEG, NEAR, far);
        }
        View::Free => {
            s.reach = None;
            let (eye, yaw, pitch) = *s.free.get_or_insert_with(|| {
                let (yaw, pitch) = angles(transform.forward().as_vec3());
                (transform.translation, yaw, pitch.clamp(-MAX_PITCH, MAX_PITCH))
            });
            *transform = Transform::from_translation(eye).looking_to(facing(yaw, pitch), Vec3::Y);
            set_projection(&mut projection, HFOV_DEG, NEAR, far);
        }
    }
    s.eye = Some(transform.translation);
}

/// Every frame, before the camera that turns about it: the watched rider's place between the last two steps, where it
/// is drawn.
pub fn focus(mut s: ResMut<Spectator>, ride: Res<Ride>) {
    let Some((_, before, at)) = s.path else { return };
    let part = ride.drawn_part();
    let spawner = ride.session.bots.as_ref().and_then(|b| b.spawner.as_ref());
    // (a player's record is drawn on its own curve, a ghost between its two steps' places)
    let record = spawner.and_then(|sp| {
        let entry = sp.entry_of(Holder::Record(sp.watch?.record?))?;
        Some(Vec3::from_array(sp.entries.get(entry)?.drawn_pose(part)?.trajectory_position))
    });
    s.watched = Some(record.filter(|p| p.is_finite()).unwrap_or(before.lerp(at, part)));
}

fn play(p: &mut Playback, controls: bool, keys: &ButtonInput<KeyCode>, pads: &Query<&Gamepad>) {
    p.scrub = 0.0;
    if !controls {
        return;
    }
    let pressed = |k: KeyCode, b: GamepadButton| keys.just_pressed(k) || pads.iter().any(|p| p.just_pressed(b));
    let held = |k: KeyCode, b: GamepadButton| keys.pressed(k) || pads.iter().any(|p| p.pressed(b));
    let on = |held: bool| f32::from(u8::from(held));
    p.scrub = on(held(KeyCode::KeyL, GamepadButton::DPadUp)) - on(held(KeyCode::KeyJ, GamepadButton::DPadDown));
    if pressed(KeyCode::KeyK, GamepadButton::West) {
        p.paused = !p.paused;
    }
    if pressed(KeyCode::KeyR, GamepadButton::East) {
        (p.again, p.paused) = (true, false);
    }
}

fn moved(ride: &Ride, from: Vec3, by: Vec3) -> Vec3 {
    let length = by.length();
    if length < 1e-5 {
        return from;
    }
    let collision = &ride.world().collision;
    let dir = by / length;
    let Some(hit) = collision.sphere_cast_masked(from, dir, length + RADIUS, RADIUS, CLASS_MASK) else {
        return from + by;
    };
    // Stopped short of the surface, the rest of the move slides along it (one pass; a corner holds the camera).
    let gone = (hit.t - RADIUS).clamp(0.0, length);
    let at = from + dir * gone;
    let rest = by - dir * gone;
    let slide = rest - hit.normal * rest.dot(hit.normal).min(0.0);
    let l = slide.length();
    if l < 1e-5 || collision.sphere_cast_masked(at, slide / l, l + RADIUS, RADIUS, CLASS_MASK).is_some() {
        return at;
    }
    at + slide
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_views_cycle_and_a_rider_step_never_leaves_the_free_view() {
        let mut s = Spectator::default();
        s.set(Source::LiveEvent, true);
        assert!(s.active());
        assert_eq!(s.view, View::Follow);
        s.show(View::Rotate);
        s.step_rider(1);
        assert_eq!((s.view, s.take_step(), s.take_step()), (View::Rotate, 1, 0));
        s.show(View::Free);
        s.step_rider(-1);
        assert_eq!((s.view, s.take_step()), (View::Free, 0));
        assert_eq!(View::Free.next(), View::Follow);
    }

    #[test]
    fn a_new_watch_starts_in_the_follow_view_and_two_sources_keep_it_on() {
        let mut s = Spectator::default();
        s.set(Source::Session, true);
        s.show(View::Free);
        s.set(Source::LiveEvent, true);
        assert_eq!(s.view, View::Free);
        s.set(Source::Session, false);
        assert!(s.active());
        s.set(Source::LiveEvent, false);
        assert!(!s.active());
        s.set(Source::Session, true);
        assert_eq!(s.view, View::Follow);
    }

    #[test]
    fn the_lists_focus_repeats_while_held_and_a_pick_leaves_the_free_view() {
        let mut s = Spectator::default();
        s.set(Source::LiveEvent, true);
        s.show(View::Free);
        s.list = true;
        s.list_way(1, 0.1);
        s.list_way(1, 0.1);
        assert_eq!(s.take_list(), (1, false));
        for _ in 0..4 {
            s.list_way(1, 0.11);
        }
        assert_eq!(s.take_list().0, 2);
        s.list_way(0, 0.1);
        s.list_way(-1, 0.1);
        assert_eq!(s.take_list().0, -1);
        s.picked();
        assert_eq!((s.list, s.view), (false, View::Follow));
    }

    #[test]
    fn a_ghosts_playback_holds_while_paused_and_scrubs_either_way() {
        let mut p = Playback::default();
        assert_eq!(p.rate(), 1.0);
        p.paused = true;
        assert_eq!(p.rate(), 0.0);
        p.scrub = -1.0;
        assert_eq!(p.rate(), -SCRUB);
        p.again = true;
        assert!(p.take_again() && !p.take_again());
    }

    #[test]
    fn the_watched_path_is_of_the_last_two_steps_and_a_jump_or_another_rider_starts_it_again() {
        let mut s = Spectator::default();
        let at = |x: f32| Some(Vec3::new(x, 0.0, 0.0));
        let ends = |s: &Spectator| s.path.map(|(k, a, b)| (k, a.x, b.x));
        s.stepped(5, at(1.0));
        assert_eq!(ends(&s), Some((5, 1.0, 1.0)));
        s.stepped(6, at(2.0));
        s.stepped(6, at(2.5));
        assert_eq!(ends(&s), Some((6, 1.0, 2.5)), "the same step again");
        s.stepped(7, at(90.0));
        assert_eq!(ends(&s), Some((7, 90.0, 90.0)), "a jump");
        s.stepped(9, at(91.0));
        assert_eq!(ends(&s), Some((9, 91.0, 91.0)), "a step missed");
        s.stepped(10, None);
        assert_eq!(ends(&s), None);
    }

    #[test]
    fn the_facing_and_its_angles_agree_and_the_stick_has_a_dead_zone() {
        let (yaw, pitch) = angles(facing(0.7, -0.4));
        assert!((yaw - 0.7).abs() < 1e-5 && (pitch + 0.4).abs() < 1e-5);
        assert_eq!(stick(Vec2::new(0.1, 0.1)), Vec2::ZERO);
        assert!((stick(Vec2::new(1.0, 0.0)).x - 1.0).abs() < 1e-6);
    }
}
