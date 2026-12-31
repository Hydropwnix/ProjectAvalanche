// PORT(choice): the spectator's camera. The retail game has no spectator; the port's online modes (a server's round, a
// RiderNet Global Event) let a player watch the others. Three views: the watched rider's own chase camera (`Follow`),
// an orbit about the watched rider the spectator turns (`Rotate`), and a flight through the level (`Free`). The chase
// camera keeps running under the other two (its `SpectateTarget` stays), so a return to `Follow` has no cut to rebuild.

use std::f32::consts::FRAC_PI_2;

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use ssx_physics::collision::CollisionWorld;
use ssx_physics::session::bots::spawner::Holder;

use super::FlyCam;
use super::chase::{QUERY_CLASS_MASK, set_projection};
use crate::ride::Ride;

// PORT(choice): the Rotate and Free views' lens: 70° across a 16:9 view, a calmer one than the chase camera's
// (`GAME_REST_HFOV_DEG`, 89.52°), with the near plane at 0.3 m, half the camera's own radius below. The console has no
// spectator.
const HFOV_DEG: f32 = 70.0;
const NEAR: f32 = 0.3;
// PORT(choice): what counts as a use of the pad (a trigger past 0.3) or of the mouse (4 pixels in a frame): the bar shows
// the buttons of the device last used, and a trigger at rest or a table that shakes is no use.
const PAD_USED: f32 = 0.3;
const MOUSE_USED: f32 = 4.0;
// PORT(choice): how the two views turn: 0.0025 rad per mouse count, 2.6 rad/s at the right stick's end, the sticks from
// 0.2 on, up and down to 0.05 rad short of straight up; the orbit from just below the rider's height to nearly over it.
const MOUSE_LOOK: f32 = 0.0025;
const STICK_LOOK: f32 = 2.6;
const STICK_DEAD: f32 = 0.2;
const MAX_PITCH: f32 = FRAC_PI_2 - 0.05;
const ORBIT_PITCH: (f32, f32) = (-0.1, 1.35);
// PORT(choice): the orbit's distance: 2.5 to 40 m, from 6 to 12 m at first, by where the camera was (the chase camera's
// own distance is 6 m, `FLT_CameraDistance`); 15 % per wheel notch, 1.8 times per second on the triggers.
const ORBIT_DISTANCE: (f32, f32) = (2.5, 40.0);
const ORBIT_START: (f32, f32) = (0.3, 8.0);
const ZOOM_STEP: f32 = 1.15;
const STICK_ZOOM: f32 = 1.8;
// PORT(choice): the orbit turns about a point 1 m over the trajectory, which is at the rider's hips, clear of the slope
// behind it, and looks at the rider itself.
const ORBIT_HEIGHT: f32 = 1.0;
const ORBIT_AIM: f32 = 0.1;
// PORT(choice): the free camera's speed: 30 m/s at first (a rider's), 4 to 400 m/s by the wheel in steps of a fifth,
// three times as fast while the fast key is held; a touch pad's 50 pixels are a wheel's notch.
const FREE_SPEED: (f32, f32) = (4.0, 400.0);
const FREE_START_SPEED: f32 = 30.0;
const FREE_FAST: f32 = 3.0;
const SPEED_STEP: f32 = 1.2;
const PIXELS_PER_NOTCH: f32 = 50.0;
// PORT(choice): both views keep 0.6 m off the terrain and the objects, by the classes the chase camera's own collision
// queries hit (`QUERY_CLASS_MASK`, 0x1C00); after a long frame they move by 0.1 s at most.
const RADIUS: f32 = 0.6;
const MAX_FRAME: f32 = 0.1;
/// Fast forward and rewind of a watched ghost, times its own speed.
// PORT(choice): 4: a run of two minutes in half a one. The console plays its ghosts at their own speed alone.
const SCRUB: f32 = 4.0;
/// The list's focus while a direction is held: the wait, then the time per row.
// PORT(choice): 0.4 s and 0.1 s, from half of the stick's way on.
const LIST_REPEAT: (f32, f32) = (0.4, 0.1);
const LIST_STICK: f32 = 0.5;
// PORT(choice): the orbit goes in at once where the terrain comes before the rider and out again by 4/s, so that a tree
// that passes does not throw it back and forth.
const REACH_RATE: f32 = 4.0;
/// Farther than a rider or a ghost in fast forward comes in a step: it was put there.
// PORT(choice): 12 m in 1/30 s: 90 m/s at the fast forward's four times.
const PATH_JUMP: f32 = 12.0;

/// The spectator's three views.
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

/// What the player watches: a server's riders, a Global Event's.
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

/// The spectator: on while the player watches, its view and its cameras.
#[derive(Resource, Debug)]
pub struct Spectator {
    /// The [`Source`]s the player watches (0: it rides).
    by: u8,
    /// Its keys reach it this frame (`shell::game_mode::spectator::controls`).
    pub controls: bool,
    pub view: View,
    /// The device last used is a pad: the bar shows its buttons.
    pub pad: bool,
    /// Where the watched rider is drawn in this frame, and the camera.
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
    /// The rows its focus moved and whether its row was chosen, not taken yet; the direction held and its next repeat.
    list_step: i32,
    list_choice: bool,
    list_held: (i32, f32),
    /// The steps to another rider, not taken yet.
    step: i32,
    /// The Rotate view's yaw, pitch and distance; none before its first frame.
    orbit: Option<(f32, f32, f32)>,
    /// The rotate camera's distance as drawn: in at once before terrain, out again slowly.
    reach: Option<f32>,
    /// The Free view's place, yaw and pitch, and its speed (m/s).
    free: Option<(Vec3, f32, f32)>,
    speed: f32,
    /// The cursor as it was before a view took the mouse.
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
    /// The player watches.
    pub fn active(&self) -> bool {
        self.by != 0
    }

    pub fn on(&self, by: Source) -> bool {
        self.by & by as u8 != 0
    }

    /// `by` begins or ends; the first one and the last start the views over.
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

    /// The steps to another rider since the last call.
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

    /// The list's focus by the direction held (-1 up, 1 down, 0 none).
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

    /// Another view, begun anew where the camera is.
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

/// The keyboard, the mouse and the pads in this frame.
#[derive(SystemParam)]
pub struct Devices<'w, 's> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    pads: Query<'w, 's, &'static Gamepad>,
}

/// What the player asks of the cameras in this frame.
struct Moves {
    cycle: bool,
    pick: Option<View>,
    rider: i32,
    /// The mouse's way and the right stick.
    look: Vec2,
    turn: Vec2,
    /// To the right, up and forward.
    walk: Vec3,
    wheel: f32,
    zoom: f32,
    fast: bool,
    hide: bool,
}

impl Devices<'_, '_> {
    fn pressed(&self, key: KeyCode, button: GamepadButton) -> bool {
        self.keys.just_pressed(key) || self.pads.iter().any(|p| p.just_pressed(button))
    }

    fn held(&self, key: KeyCode, button: GamepadButton) -> bool {
        self.keys.pressed(key) || self.pads.iter().any(|p| p.pressed(button))
    }

    /// The most a trigger is pulled, over the pads.
    fn trigger(&self, button: GamepadButton) -> f32 {
        self.pads.iter().map(|p| p.get(button).unwrap_or(0.0)).fold(0.0, f32::max)
    }

    /// The stick farthest from its middle, over the pads.
    fn stick(&self, of: impl Fn(&Gamepad) -> Vec2) -> Vec2 {
        let longer = |a: Vec2, b: Vec2| if b.length() > a.length() { b } else { a };
        self.pads.iter().map(|p| stick(of(p))).fold(Vec2::ZERO, longer)
    }

    fn wheel(&self) -> f32 {
        match self.scroll.unit {
            MouseScrollUnit::Line => self.scroll.delta.y,
            MouseScrollUnit::Pixel => self.scroll.delta.y / PIXELS_PER_NOTCH,
        }
    }

    /// Whether a pad (true) or the keyboard and mouse (false) were used this frame; a stick or a mouse at rest is
    /// neither.
    fn used(&self) -> Option<bool> {
        let pad = self.pads.iter().any(|p| p.get_just_pressed().next().is_some())
            || self.stick(Gamepad::left_stick) != Vec2::ZERO
            || self.stick(Gamepad::right_stick) != Vec2::ZERO
            || self.trigger(GamepadButton::LeftTrigger2) > PAD_USED
            || self.trigger(GamepadButton::RightTrigger2) > PAD_USED;
        let board = self.keys.get_just_pressed().next().is_some()
            || self.mouse.get_just_pressed().next().is_some()
            || self.motion.delta.length() > MOUSE_USED
            || self.scroll.delta.y != 0.0;
        if pad { Some(true) } else { board.then_some(false) }
    }

    /// The cameras' keys in `view`; `look`: the mouse is the view's.
    fn moves(&self, view: View, look: bool) -> Moves {
        let on = |k: KeyCode| f32::from(u8::from(self.keys.pressed(k)));
        let aimed = view != View::Follow;
        let next = self.pressed(KeyCode::ArrowRight, GamepadButton::DPadRight)
            || self.pressed(KeyCode::KeyE, GamepadButton::RightTrigger)
            || (aimed && self.mouse.just_pressed(MouseButton::Left));
        let previous = self.pressed(KeyCode::ArrowLeft, GamepadButton::DPadLeft)
            || self.pressed(KeyCode::KeyQ, GamepadButton::LeftTrigger)
            || (aimed && self.mouse.just_pressed(MouseButton::Right));
        let pick = [(KeyCode::Digit1, View::Follow), (KeyCode::Digit2, View::Rotate), (KeyCode::Digit3, View::Free)]
            .into_iter()
            .find(|(k, _)| self.keys.just_pressed(*k))
            .map(|(_, v)| v);
        let left = self.stick(Gamepad::left_stick);
        let zoom = self.trigger(GamepadButton::RightTrigger2) - self.trigger(GamepadButton::LeftTrigger2);
        let up = on(KeyCode::Space) + on(KeyCode::KeyE) - on(KeyCode::ControlLeft) - on(KeyCode::KeyQ) + zoom;
        let walk = Vec3::new(
            on(KeyCode::KeyD) - on(KeyCode::KeyA) + left.x,
            up,
            on(KeyCode::KeyW) - on(KeyCode::KeyS) + left.y,
        );
        Moves {
            cycle: self.pressed(KeyCode::KeyC, GamepadButton::North),
            pick,
            rider: i32::from(next) - i32::from(previous),
            look: if look { self.motion.delta } else { Vec2::ZERO },
            turn: self.stick(Gamepad::right_stick),
            walk: walk.clamp(Vec3::NEG_ONE, Vec3::ONE),
            wheel: self.wheel(),
            zoom,
            fast: self.held(KeyCode::ShiftLeft, GamepadButton::South) || self.keys.pressed(KeyCode::ShiftRight),
            hide: self.pressed(KeyCode::KeyH, GamepadButton::RightThumb),
        }
    }

    /// The list's keys: its focus, a choice, and the way out.
    fn list(&self, s: &mut Spectator, dt: f32) {
        let tilt = |down: bool| {
            let past = |p: &Gamepad| if down { -p.left_stick().y } else { p.left_stick().y };
            self.pads.iter().any(|p| past(p) > LIST_STICK)
        };
        let down = self.held(KeyCode::ArrowDown, GamepadButton::DPadDown) || self.keys.pressed(KeyCode::KeyS);
        let up = self.held(KeyCode::ArrowUp, GamepadButton::DPadUp) || self.keys.pressed(KeyCode::KeyW);
        s.list_way(i32::from(down || tilt(true)) - i32::from(up || tilt(false)), dt);
        s.list_choice |= self.pressed(KeyCode::Space, GamepadButton::South);
        if self.pressed(KeyCode::Backspace, GamepadButton::East) {
            s.close_list();
        }
    }

    /// The keys of a watched ghost's playback.
    fn play(&self, p: &mut Playback, controls: bool) {
        p.scrub = 0.0;
        if !controls {
            return;
        }
        let on = |held: bool| f32::from(u8::from(held));
        p.scrub =
            on(self.held(KeyCode::KeyL, GamepadButton::DPadUp)) - on(self.held(KeyCode::KeyJ, GamepadButton::DPadDown));
        if self.pressed(KeyCode::KeyK, GamepadButton::West) {
            p.paused = !p.paused;
        }
        if self.pressed(KeyCode::KeyR, GamepadButton::East) {
            (p.again, p.paused) = (true, false);
        }
    }
}

impl Spectator {
    /// The mouse is a view's that turns with it, while its keys reach it; the cursor is given back after.
    fn hold_cursor(&mut self, aim: bool, cursor: &mut CursorOptions) {
        if aim && self.cursor.is_none() {
            self.cursor = Some((cursor.grab_mode, cursor.visible));
            (cursor.grab_mode, cursor.visible) = (CursorGrabMode::Locked, false);
        } else if !aim && let Some(before) = self.cursor.take() {
            (cursor.grab_mode, cursor.visible) = before;
        }
    }

    /// The frame's keys on the view in use.
    fn turn(&mut self, m: &Moves, world: &CollisionWorld, dt: f32) {
        match self.view {
            View::Follow => {}
            View::Rotate => {
                if let Some((yaw, pitch, distance)) = self.orbit.as_mut() {
                    *yaw += m.look.x * MOUSE_LOOK + m.turn.x * STICK_LOOK * dt;
                    *pitch = (*pitch + m.look.y * MOUSE_LOOK - m.turn.y * STICK_LOOK * dt)
                        .clamp(ORBIT_PITCH.0, ORBIT_PITCH.1);
                    *distance = (*distance * ZOOM_STEP.powf(-m.wheel) * STICK_ZOOM.powf(-m.zoom * dt))
                        .clamp(ORBIT_DISTANCE.0, ORBIT_DISTANCE.1);
                }
            }
            View::Free => {
                self.speed = (self.speed * SPEED_STEP.powf(m.wheel)).clamp(FREE_SPEED.0, FREE_SPEED.1);
                let speed = self.speed * if m.fast { FREE_FAST } else { 1.0 };
                if let Some((eye, yaw, pitch)) = self.free.as_mut() {
                    *yaw += m.look.x * MOUSE_LOOK + m.turn.x * STICK_LOOK * dt;
                    *pitch = (*pitch - m.look.y * MOUSE_LOOK + m.turn.y * STICK_LOOK * dt).clamp(-MAX_PITCH, MAX_PITCH);
                    let forward = facing(*yaw, *pitch);
                    let side = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
                    let by = (forward * m.walk.z + side * m.walk.x + Vec3::Y * m.walk.y) * speed * dt;
                    *eye = moved(world, *eye, by);
                }
            }
        }
    }

    /// The Rotate view about `at`, opened from where the camera is; before terrain that comes between.
    fn orbit_view(&mut self, at: Vec3, camera: &Transform, world: &CollisionWorld, dt: f32) -> Transform {
        let focus = at + Vec3::Y * ORBIT_HEIGHT;
        let (yaw, pitch, distance) = *self.orbit.get_or_insert_with(|| {
            // from the chase camera's side, so the change of view has no jump in direction
            let out = camera.translation - focus;
            let (yaw, _) = angles(out.normalize_or(Vec3::NEG_X));
            (yaw, ORBIT_START.0, out.length().clamp(ORBIT_START.1 * 0.75, ORBIT_START.1 * 1.5))
        });
        let out = facing(yaw, pitch);
        let reach = match world.sphere_cast_masked(focus, out, distance, RADIUS, QUERY_CLASS_MASK) {
            Some(hit) => hit.t.clamp(1.5, distance),
            None => distance,
        };
        let reach = match self.reach {
            Some(r) if r < reach => r + (reach - r) * (1.0 - (-REACH_RATE * dt).exp()),
            _ => reach,
        };
        self.reach = Some(reach);
        Transform::from_translation(focus + out * reach).looking_at(at + Vec3::Y * ORBIT_AIM, Vec3::Y)
    }

    /// The Free view, begun where the camera is.
    fn free_view(&mut self, camera: &Transform) -> Transform {
        let (eye, yaw, pitch) = *self.free.get_or_insert_with(|| {
            let (yaw, pitch) = angles(camera.forward().as_vec3());
            (camera.translation, yaw, pitch.clamp(-MAX_PITCH, MAX_PITCH))
        });
        Transform::from_translation(eye).looking_to(facing(yaw, pitch), Vec3::Y)
    }
}

/// Every frame, after the chase camera: the spectator's keys, and its own views' camera over the chase camera's.
pub fn drive(
    mut s: ResMut<Spectator>,
    ride: Option<Res<Ride>>,
    time: Res<Time<Real>>,
    devices: Devices,
    mut cameras: Query<(&mut Transform, &mut Projection), With<FlyCam>>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    // (also in the menus, so that the bar starts with the device the watch was picked with)
    if let Some(pad) = devices.used()
        && s.pad != pad
    {
        s.pad = pad;
    }
    let on = s.active() && ride.is_some();
    let aim = on && s.controls && s.view != View::Follow;
    if let Some(mut c) = cursor.iter_mut().next()
        && aim != s.cursor.is_some()
    {
        s.hold_cursor(aim, &mut c);
    }
    let Some(ride) = ride.filter(|_| on) else { return };
    let Some((mut camera, mut projection)) = cameras.iter_mut().next() else { return };
    let dt = time.delta_secs().min(MAX_FRAME);
    let listed = s.list;
    if !s.controls {
        s.close_list();
    } else if devices.pressed(KeyCode::Tab, GamepadButton::Select) {
        s.close_list();
        s.list = !listed;
    } else if listed {
        devices.list(&mut s, dt);
    }
    // (also in the frame the list closes in: its keys are no camera's)
    let controls = s.controls && !listed && !s.list;
    let world = &ride.world().collision;
    if controls {
        let m = devices.moves(s.view, s.cursor.is_some());
        s.step_rider(m.rider);
        s.ui_hidden ^= m.hide;
        if let Some(v) = m.pick.or_else(|| m.cycle.then(|| s.view.next())) {
            s.show(v);
        }
        s.turn(&m, world, dt);
    }
    if let Some(p) = s.ghost.as_mut() {
        devices.play(p, controls);
    }
    let view = match (s.view, s.watched) {
        (View::Follow, _) | (View::Rotate, None) => None,
        (View::Rotate, Some(at)) => Some(s.orbit_view(at, &camera, world, dt)),
        (View::Free, _) => Some(s.free_view(&camera)),
    };
    if s.view != View::Rotate || view.is_none() {
        s.reach = None;
    }
    if let Some(view) = view {
        *camera = view;
        set_projection(&mut projection, HFOV_DEG, NEAR, ride.camera_presets.far_plane);
    }
    s.eye = Some(camera.translation);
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

/// The free camera moved `by`, along what is in its way.
fn moved(collision: &CollisionWorld, from: Vec3, by: Vec3) -> Vec3 {
    let length = by.length();
    if length < 1e-5 {
        return from;
    }
    let dir = by / length;
    let Some(hit) = collision.sphere_cast_masked(from, dir, length + RADIUS, RADIUS, QUERY_CLASS_MASK) else {
        return from + by;
    };
    // Stopped short of the surface, the rest of the move slides along it (one pass; a corner holds the camera).
    let gone = (hit.t - RADIUS).clamp(0.0, length);
    let at = from + dir * gone;
    let rest = by - dir * gone;
    let slide = rest - hit.normal * rest.dot(hit.normal).min(0.0);
    let l = slide.length();
    if l < 1e-5 || collision.sphere_cast_masked(at, slide / l, l + RADIUS, RADIUS, QUERY_CLASS_MASK).is_some() {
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
