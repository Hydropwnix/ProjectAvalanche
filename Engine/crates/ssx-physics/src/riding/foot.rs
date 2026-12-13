//! On foot (the On-foot mod, a package's `rider.onFoot` rule): the rider off the board, walking, running, climbing,
//! sliding, jumping and throwing snowballs. It lives in the rider's state, so a rewind takes it back with the ride.
// PORT(choice): SSX 2012 never lets the rider off the board in a ride; all of this is the port's own, and nothing of it
// runs without the rule. Lengths in metres, times in seconds here (the ride's own velocities are metres per tick).
use glam::{Quat, Vec2, Vec3};

use crate::collision::{CollisionWorld, Hit, RIDABLE_CLASS_MASK};

/// The trajectory joint's height over the feet while on foot (the rig's hips stand at 1 m).
pub const TRAJ_HEIGHT: f32 = 0.92;
/// Slower than this the rider may step off the board (m/s): a full stop.
pub const STOPPED_SPEED: f32 = 1.0;
pub const WALK_SPEED: f32 = 2.4;
pub const RUN_SPEED: f32 = 6.5;
pub const SPRINT_SPEED: f32 = 9.0;
const CLIMB_SPEED: f32 = 2.2;
const CLIMB_SPRINT_SPEED: f32 = 3.2;
/// The same with an ice axe in each hand.
const AXE_SPEED: f32 = 3.0;
const AXE_SPRINT_SPEED: f32 = 4.2;
/// Walking while the rider aims a throw.
const AIM_SPEED: f32 = 2.6;
const SLIDE_MAX_SPEED: f32 = 25.0;
/// A jump falls faster than it would: at the world's own gravity it feels like floating.
const GRAVITY: f32 = 13.0;
/// The fastest a fall gets.
const FALL_SPEED: f32 = 55.0;
pub const JUMP_SPEED: f32 = 5.0;
const SLIDE_GRAVITY: f32 = 9.81;
/// Boots hold on the snow: a run gets going at the first, and stops or turns at the second (m/s a second); on ice both
/// are the last.
const GROUND_ACCEL: f32 = 30.0;
const GROUND_GRIP: f32 = 48.0;
const ICE_GRIP: f32 = 13.0;
const AIR_ACCEL: f32 = 5.0;
/// How fast more than a sprint's speed is lost on the snow, and a roll's (m/s a second).
const FAST_SLOWING: f32 = 16.0;
const ROLL_SLOWING: f32 = 5.0;
const TURN_RATE: f32 = 9.0;
/// Landing faster than these into the ground (m/s): a hard landing that slows the run, a roll that carries it on.
pub const HARD_LANDING: f32 = 6.7;
pub const ROLL_LANDING: f32 = 9.2;
pub const ROLL_TIME: f32 = 0.80;
/// How long of it the rider can't steer, and its speed.
const ROLL_HELD: f32 = 0.62;
const ROLL_SPEED: f32 = 4.2;
/// The speed along the ground (m/s) from which a landing's roll goes faster, the one from which it goes no faster yet,
/// and how fast it goes then.
const ROLL_FASTER: (f32, f32, f32) = (5.0, 14.0, 1.35);
/// Steeper than this straight ahead is climbed, not walked (radians); steeper than the next is a wall.
pub const CLIMB_ANGLE: f32 = 0.66;
pub const WALL_ANGLE: f32 = 1.2;
/// Sprinting down a slope steeper than this slides (radians), until the slope is gentler than the next.
const SLIDE_ANGLE: f32 = 0.52;
const SLIDE_END_ANGLE: f32 = 0.35;
const SLIDE_MIN_SPEED: f32 = 2.5;
const SLIDE_FRICTION: f32 = 0.5;
const SLIDE_DRAG: f32 = 0.0075;
/// A slide starts with a push, and gets to this speed (m/s) on its gentlest slope too.
const SLIDE_PUSH: f32 = 2.0;
const SLIDE_CRUISE: f32 = 13.0;
const SLIDE_ACCEL: f32 = 5.0;
const SLIDE_STEER: f32 = 1.3;
/// The up of the steepest ground the feet take without hands on a wall.
const STEEPEST: f32 = 0.2;
const RADIUS: f32 = 0.28;
const LOW_SPHERE: f32 = 0.52;
const HIGH_SPHERE: f32 = 1.35;
const SKIN: f32 = 0.02;
const STEP_UP: f32 = 1.0;
const SNAP_DOWN: f32 = 0.5;
/// The throw: the arm goes back, the ball leaves, the arm comes down.
pub const THROW_RELEASE: f32 = 0.36;
/// The snow is pressed into a ball in the hand by then.
pub const THROW_PRESSED: f32 = 0.12;
pub const THROW_TIME: f32 = 0.84;
/// How far into it the arm is held back while the rider aims.
pub const THROW_WOUND: f32 = 0.22;
const THROW_SPEED: f32 = 75.0;
/// A ball falls slower than everything else, and is aimed at what it hits as far off as this.
const BALL_GRAVITY: f32 = 3.0;
const AIM_FAR: f32 = 400.0;
/// How far the boots sink into deep snow.
const SINK: f32 = 0.10;
const BALL_RADIUS: f32 = 0.06;
const BALL_LIFE: f32 = 8.0;
/// How long a burst ball's puff is kept.
pub const PUFF_TIME: f32 = 0.8;
pub const MAX_BALLS: usize = 8;
/// Getting off the board: the riding pose fades into the one on foot over the first, the rider steps down beside the
/// board over the second, has its edge in the hand at the third and the board under the arm at the last.
pub const CHANGE_TIME: f32 = 0.4;
const STEP_DOWN_TIME: f32 = 0.36;
pub const GRAB_TIME: f32 = 0.5;
pub const PICK_TIME: f32 = 1.1;
/// How far beside the board the rider steps down.
pub const ASIDE: f32 = 0.3;
/// Getting on: a last step and a hop, the board goes down under the feet, the rider lands on it.
pub const MOUNT_TIME: f32 = 0.8;
/// When the feet are on it, and the push that carries a run on into the ride: how long it lasts.
pub const MOUNTED_AT: f32 = 0.45;
/// Faster than this (m/s) the board is ridden on at once, slower it starts from its standstill.
pub const RIDE_ON_SPEED: f32 = 1.0;
const PUSH_TIME: f32 = 0.9;
/// The board slung from the hand to the back: when it starts (seconds since the step off), how long it takes.
const SLING_AT: f32 = 0.92;
const STOW_TIME: f32 = 0.85;
/// Falling faster than this (m/s) the rider slings the board at once, to land in a roll with it on the back.
const BRACE_SPEED: f32 = 6.4;
const BRACE_TIME: f32 = 0.35;
/// How long the rider pushes against a wall before taking hold of it, how high up it the body is held, and the time
/// over its top.
const GRIP_TIME: f32 = 0.15;
const HOLD_HEIGHT: f32 = 1.0;
const MANTLE_TIME: f32 = 0.65;
/// How long after a boot the other side's hand takes hold (a share of the stride), and how often a slide is heard.
const REACH_AT: f32 = 0.11;
const SKID_TIME: f32 = 0.34;
/// The wingsuit off a fall: how far over the ground it opens (metres), and how long the ride's pose takes to become the
/// one on foot again after it.
pub const FLY_ROOM: f32 = 2.6;
pub const UNFOLD_TIME: f32 = 0.45;
/// The axes' way into the hands and back (shares a second), and how long they stay out after a climb.
const AXE_RATE: f32 = 4.5;
const AXE_HELD: f32 = 0.5;
const CAMERA_CLASS_MASK: u32 = 0x1C00;
/// The right stick's fastest turns of the camera (radians a second), and how long the view stays where it was put.
const LOOK_YAW: f32 = 3.8;
const LOOK_PITCH: f32 = 2.4;
/// How far the camera is behind the rider (metres), and behind a slide.
const CAMERA_BACK: f32 = 4.7;
const CAMERA_SLIDE: f32 = 5.7;
const CAMERA_AIM: f32 = 2.5;
/// The room the camera looks for when a climb squeezes it.
const CAMERA_ROOM: f32 = 3.2;
const LOOK_HOLD: f32 = 2.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FootPad {
    pub stick: Vec2,
    pub look: Vec2,
    pub jump: bool,
    pub sprint: bool,
    /// Held to aim a snowball, let go to throw it.
    pub throw: bool,
    pub board: bool,
    /// The gear's button: the wingsuit in the air.
    pub gear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snowball {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    /// The surface it burst on: its normal, and the seconds since.
    pub burst: Option<(Vec3, f32)>,
    /// What it burst on: a rider, or the ground's stuff.
    pub on: Struck,
    /// Which of all thrown it is.
    pub number: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Struck {
    #[default]
    Nothing,
    Rider,
    Ground(Ground),
}

/// How far down and up from another rider's middle (their trajectory joint) a ball hits them, and how far aside.
const BODY_LOW: f32 = 0.85;
const BODY_HIGH: f32 = 0.90;
const BODY_WIDE: f32 = 0.38;

/// Where on its way a ball meets a rider (a share of the way), and the way out of them.
fn meets(rider: Vec3, from: Vec3, way: Vec3) -> Option<(f32, Vec3)> {
    let flat = |v: Vec3| Vec2::new(v.x, v.z);
    let (p, d) = (flat(from - rider), flat(way));
    let (a, b, c) = (d.dot(d), p.dot(d), p.dot(p) - BODY_WIDE * BODY_WIDE);
    let t = if c <= 0.0 {
        0.0
    } else {
        let root = b * b - a * c;
        if a < 1e-9 || root < 0.0 {
            return None;
        }
        (-b - root.sqrt()) / a
    };
    let at = from + way * t - rider;
    let out = Vec3::new(at.x, 0.0, at.z).try_normalize().unwrap_or(Vec3::Y);
    ((0.0..=1.0).contains(&t) && (-BODY_LOW..=BODY_HIGH).contains(&at.y)).then_some((t, out))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sound {
    #[default]
    Step,
    Run,
    /// A boot kicked into what the rider climbs, a hand taking hold of it.
    Kick,
    Reach,
    /// An ice axe struck into it.
    Axe,
    Skid,
    Jump,
    Land,
    Slam,
    Roll,
    Throw,
    Burst,
    /// A snowball on another rider.
    Hit,
    /// Off the board, the board in the hand or on the back, on the board.
    Unstrap,
    Grab,
    Board,
}

/// What the rider walks on, as it sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ground {
    #[default]
    Snow,
    Crust,
    Wet,
    Powder,
    Rock,
    Ice,
    Wood,
    Metal,
}

impl Ground {
    /// By the surfaces' order ([`crate::surface::SURFACE_NAMES`]).
    const OF: [Ground; crate::surface::SURFACE_COUNT] = {
        use Ground::*;
        [Snow, Crust, Wet, Snow, Crust, Powder, Rock, Ice, Wood, Metal, Rock, Metal]
    };

    fn under(c: &CollisionWorld, h: &Hit) -> Ground {
        let w = c.surface_weights(h.cluster, h.tri, h.bary, h.normal.y);
        let most = (0..Self::OF.len()).max_by(|&a, &b| w[a].total_cmp(&w[b])).unwrap_or(0);
        Self::OF[most]
    }
}

/// How much of each movement the rider shows (0 to 1 each, eased from step to step).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gait {
    pub moving: f32,
    pub run: f32,
    pub climb: f32,
    pub slide: f32,
    pub air: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    pub feet: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    /// How far over the collision ground the feet stand: the snow drawn on it, less what they sink in.
    pub snow: f32,
    pub grounded: bool,
    /// What is under the feet (or the hands, on a wall).
    pub ground: Ground,
    pub air_time: f32,
    pub sliding: bool,
    pub normal: Vec3,
    /// How far the snow `PROBE` ahead of the feet and as far behind them is over the plane of the normal (metres): where
    /// a slope gets steeper or gentler under a stride.
    pub bumps: [f32; 2],
    /// The stride's phase (0 to 1; the left foot comes down at 0, the right at a half).
    pub phase: f32,
    /// How long the stride is (metres along the level).
    pub stride: f32,
    /// How long a climb's stride is (metres along the slope).
    pub hold: f32,
    /// The way the legs go from where the rider looks, while they aim (radians to the left).
    pub strafe: f32,
    /// The left foot goes ahead in the air, not the right.
    pub left_leads: bool,
    pub gait: Gait,
    /// The lean into a turn (radians, positive to the left).
    pub bank: f32,
    /// Seconds into a throw, and how much the rider aims (0 to 1, eased).
    pub throw: Option<f32>,
    pub aim: f32,
    pub since: f32,
    pub clock: f32,
    /// Seconds since the last landing, how fast it went into the ground, the seconds into its roll.
    pub landed: f32,
    pub impact: f32,
    pub roll: Option<f32>,
    /// How fast its roll goes by: 1 at a run or slower, more the faster the rider landed.
    pub roll_rate: f32,
    /// The way out of the wall the rider climbs, how long they have pushed against one, and the way over its top: the
    /// share done, from where, to where.
    pub wall: Option<Vec3>,
    pub push: f32,
    pub mantle: Option<(f32, Vec3, Vec3)>,
    /// Where the board lies while the rider steps off it and picks it up.
    pub board: Vec3,
    /// The board's way from the hand (0) to the back (1), and the seconds since the last climb.
    pub stow: f32,
    pub climbed: f32,
    /// How far the ice axes are in the hands (0 to 1).
    pub axes: f32,
    /// Seconds since the wingsuit was folded, and the body's turn then from the upright one on foot.
    pub folded: f32,
    pub tilt: Quat,
    pub camera: FootCamera,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub height: f32,
    pub distance: f32,
    pub idle: f32,
    /// How fast it turns (radians a second, sideways and up), and how far back it is let by what is behind it.
    pub turning: Vec2,
    pub free: f32,
    pub eye: Vec3,
    pub target: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct FootState {
    pub pad: FootPad,
    pub prev: FootPad,
    /// Where the riding camera looks (the first view on foot).
    pub view: Vec3,
    pub walk: Option<Walk>,
    /// The last step on foot, kept while the rider gets back on the board.
    pub left: Option<Walk>,
    /// The last step on foot, kept while the rider flies the wingsuit from it (the ride's own flight), the board on the
    /// back: they are on foot again after it.
    pub flying: Option<Walk>,
    /// How far the body and the camera are from the one on foot to the flight's (0 to 1): the wingsuit opened and
    /// folded again and again goes on from where it was.
    pub flight: f32,
    /// Whether the rider has ice axes to climb with.
    pub has_axes: bool,
    /// The push onto the board: the seconds since, the speed (m/s) it gets the rider to; from a
    /// standstill none, the game's own push off is let in once the feet are on the board.
    pub launch: Option<(f32, f32)>,
    pub woman: bool,
    pub balls: [Option<Snowball>; MAX_BALLS],
    pub thrown: u32,
    /// Where the other riders are (their trajectory joints), for a snowball to hit them.
    pub others: Vec<Vec3>,
    pub sounds: Vec<Sound>,
}

pub fn facing(yaw: f32) -> Vec3 {
    Vec3::new(yaw.cos(), 0.0, -yaw.sin())
}

/// The rider's left.
pub fn left_of(yaw: f32) -> Vec3 {
    Vec3::Y.cross(facing(yaw))
}

pub fn yaw_of(v: Vec3) -> Option<f32> {
    (v.x * v.x + v.z * v.z > 1e-6).then(|| (-v.z).atan2(v.x))
}

pub fn wrap(a: f32) -> f32 {
    let t = (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    if t.is_finite() { t } else { 0.0 }
}

/// The slope straight ahead (radians, uphill positive) of ground with this normal.
pub fn grade(normal: Vec3, ahead: Vec3) -> f32 {
    (-(normal.x * ahead.x + normal.z * ahead.z)).atan2(normal.y.max(1e-3))
}

fn ease(value: f32, to: f32, rate: f32, dt: f32) -> f32 {
    to + (value - to) * (-rate * dt).exp()
}

/// How fast a roll goes by for the speed it was landed with.
fn roll_rate(speed: f32) -> f32 {
    let (from, to, most) = ROLL_FASTER;
    1.0 + (most - 1.0) * ((speed - from) / (to - from)).clamp(0.0, 1.0)
}

/// How far ahead and behind the feet the snow's height is felt, and the most it differs from a plain slope's there
/// (metres).
const PROBE: f32 = 0.6;
const BUMP: f32 = 0.4;

/// The most strides in a second.
const CADENCE: f32 = 2.4;

/// A climb's stride at its plain speed.
const CLIMB_STRIDE: f32 = 1.15;

/// Nearly nothing of a movement is none of it.
fn gone(value: f32) -> f32 {
    if value < 2e-3 { 0.0 } else { value }
}

/// Whether a phase went past a place in either half of the stride, up or down.
fn passes(before: f32, after: f32, at: f32) -> bool {
    let k = |p: f32| ((p - at) * 2.0).floor();
    k(before) != k(after)
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A push in the air: it speeds up to what a run has, brakes and steers, and takes nothing of a faster jump's speed.
fn air_push(v: Vec3, ahead: Vec3, target: f32, step: f32) -> Vec3 {
    let more = (target - v.dot(ahead)).clamp(0.0, step);
    (v + ahead * more).clamp_length_max(v.length().max(target))
}

/// A push on the ground: the speed goes to the wanted one, whatever goes another way is stopped first.
fn ground_push(v: Vec3, ahead: Vec3, target: f32, (gain, grip): (f32, f32), dt: f32) -> Vec3 {
    let along = v.dot(ahead);
    let aside = toward(v - ahead * along, Vec3::ZERO, grip * dt);
    let rate = if (0.0..target).contains(&along) { gain } else { grip };
    aside + ahead * (along + (target - along).clamp(-rate * dt, rate * dt))
}

fn toward(v: Vec3, to: Vec3, step: f32) -> Vec3 {
    let d = to - v;
    let l = d.length();
    if l <= step { to } else { v + d * (step / l) }
}

/// The length of one whole stride (both feet) at a speed on a slope (radians, uphill positive): a walk's, a run's, a
/// climb's. Faster is mostly longer steps, bounds that carry the rider through the air, and somewhat quicker ones. They
/// are shorter on a slope, going down most.
pub fn stride(woman: bool, run: f32, climb: f32, speed: f32, up: f32) -> f32 {
    let (length, at) = if woman { (1.44, 1.15) } else { (1.68, 1.66) };
    let walk = length * (speed / at).sqrt().clamp(0.4, 1.3);
    let running = 4.5 * (speed / RUN_SPEED).clamp(0.35, 1.6).powf(if speed > RUN_SPEED { 0.70 } else { 0.88 });
    let rise = up.tan().clamp(-1.0, 1.0);
    let flat = (walk + (running - walk) * run) / (1.0 + if rise < 0.0 { -1.0 } else { 0.4 } * rise);
    flat + (climb_stride(speed / up.cos().max(0.2)) * up.cos() - flat) * climb
}

/// A climb's stride along the slope: longer reaches to climb faster.
fn climb_stride(speed: f32) -> f32 {
    CLIMB_STRIDE * (speed / CLIMB_SPEED).clamp(0.6, 2.0).powf(0.6)
}

fn ground_below(c: &CollisionWorld, feet: Vec3, below: f32) -> Option<Hit> {
    c.ray_cast_masked(feet + Vec3::Y * STEP_UP, -Vec3::Y, STEP_UP + below, RIDABLE_CLASS_MASK)
        .filter(|h| h.normal.y > STEEPEST)
}

impl Walk {
    pub fn new(c: &CollisionWorld, at: Vec3, heading: Vec3, view: Vec3) -> Option<Self> {
        let ground = ground_below(c, at, 3.0)?;
        let yaw = yaw_of(heading).unwrap_or(0.0);
        let camera = FootCamera {
            yaw: yaw_of(view).unwrap_or(yaw),
            pitch: 0.2,
            height: ground.point.y,
            distance: CAMERA_BACK,
            idle: 0.0,
            turning: Vec2::ZERO,
            free: CAMERA_BACK,
            eye: Vec3::ZERO,
            target: Vec3::ZERO,
        };
        let mut w = Walk {
            feet: ground.point,
            velocity: Vec3::ZERO,
            yaw,
            snow: 0.0,
            grounded: true,
            ground: Ground::under(c, &ground),
            air_time: 0.0,
            sliding: false,
            normal: ground.normal,
            bumps: [0.0; 2],
            phase: 0.0,
            stride: 1.0,
            hold: CLIMB_STRIDE,
            strafe: 0.0,
            left_leads: false,
            gait: Gait::default(),
            bank: 0.0,
            throw: None,
            aim: 0.0,
            since: 0.0,
            clock: 0.0,
            landed: f32::MAX,
            impact: 0.0,
            roll: None,
            roll_rate: 1.0,
            wall: None,
            push: 0.0,
            mantle: None,
            board: ground.point,
            stow: 0.0,
            climbed: f32::MAX,
            axes: 0.0,
            folded: f32::MAX,
            tilt: Quat::IDENTITY,
            camera,
        };
        w.look(c, Vec2::ZERO, 0.0);
        Some(w)
    }

    pub fn speed(&self) -> f32 {
        Vec2::new(self.velocity.x, self.velocity.z).length()
    }

    pub fn traj(&self) -> Vec3 {
        self.soles() + Vec3::Y * TRAJ_HEIGHT
    }

    /// Where the feet are drawn.
    pub fn soles(&self) -> Vec3 {
        self.feet + Vec3::Y * self.snow
    }

    pub fn orientation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    /// How far the snow a way ahead of the feet (metres, negative behind them) is over the plane of the normal, and how
    /// much steeper it is there.
    pub fn curve(&self, ahead: f32) -> (f32, f32) {
        let [front, back] = self.bumps;
        let (lean, bow) = (0.5 * (front - back), 0.5 * (front + back));
        let t = (ahead / PROBE).clamp(-1.4, 1.4);
        (lean * t + bow * t * t, (lean + 2.0 * bow * t) / PROBE)
    }

    fn feel(&mut self, c: &CollisionWorld, dt: f32) {
        let (ahead, plain) = (facing(self.yaw), self.grounded && self.wall.is_none() && self.mantle.is_none());
        let rise = grade(self.normal, ahead).tan().clamp(-1.8, 1.8);
        for (bump, way) in self.bumps.iter_mut().zip([PROBE, -PROBE]) {
            let at = self.feet + ahead * way + Vec3::Y * rise * way;
            // (an edge or a wall is none: the feet don't go down it or into it)
            let over = ground_below(c, at, STEP_UP).map_or(0.0, |h| h.point.y - at.y);
            let over = if plain && over.abs() < BUMP { over } else { 0.0 };
            *bump = ease(*bump, over, 24.0, dt);
        }
    }

    fn step(
        &mut self,
        c: &CollisionWorld,
        pad: &FootPad,
        prev: &FootPad,
        woman: bool,
        sounds: &mut Vec<Sound>,
        dt: f32,
    ) {
        (self.since, self.clock) = (self.since + dt, self.clock + dt);
        let forward = facing(self.camera.yaw);
        let right = forward.cross(Vec3::Y);
        // The board is picked up first: the rider stands by it, then gets going with it.
        let picking = self.since < PICK_TIME;
        let free = ((self.since - 0.72) / (PICK_TIME - 0.72)).clamp(0.0, 1.0);
        self.landed += dt;
        self.roll = self.roll.map(|t| t + dt * self.roll_rate).filter(|t| *t < ROLL_TIME);
        let rolling = self.roll.is_some_and(|t| t < ROLL_HELD);
        let stick = pad.stick.clamp_length_max(1.0) * if free > 0.0 && !rolling { 1.0 } else { 0.0 };
        // (a hard landing is taken in the knees before the rider goes on)
        let hard = self.impact >= HARD_LANDING && self.roll.is_none();
        let free = if hard { free * ((self.landed - 0.12) / 0.35).clamp(0.0, 1.0) } else { free };
        if self.since <= STEP_DOWN_TIME {
            let kept = self.velocity;
            self.sweep(c, -left_of(self.yaw) * (ASIDE / STEP_DOWN_TIME), dt);
            self.velocity = kept;
        }
        if self.since - dt < GRAB_TIME && self.since >= GRAB_TIME {
            sounds.push(Sound::Grab);
        }
        let aims = self.aims() && !self.sliding;
        let wish = forward * stick.y + right * stick.x;
        let wanted = wish.length();
        let ahead = wish.try_normalize().unwrap_or_else(|| facing(self.yaw));
        if !picking && self.roll.is_none() && self.climb_wall(c, pad, prev, wish, sounds, dt) {
            self.settle(c, pad, woman, true, sounds, dt);
            return;
        }
        let up = grade(self.normal, ahead);
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let slope = self.normal.y.clamp(-1.0, 1.0).acos();
        let mut horizontal = flat(self.velocity);
        let speed = horizontal.length();
        let mut climbing = false;
        let leaps = self.grounded && pad.jump && !prev.jump && !picking && !rolling;

        if !self.grounded || !pad.sprint || rolling || slope < SLIDE_END_ANGLE || speed < SLIDE_MIN_SPEED {
            self.sliding = false;
        } else if speed > RUN_SPEED * 1.1 * up.cos() && wanted > 0.7 && up < -SLIDE_ANGLE {
            if !self.sliding {
                horizontal += horizontal.normalize_or_zero() * SLIDE_PUSH;
                sounds.push(Sound::Skid);
            }
            self.sliding = true;
        }
        if self.sliding {
            // Down the fall line by its own weight, steered a little, the snow holding it back.
            let down = flat(self.normal) * self.normal.y * SLIDE_GRAVITY;
            horizontal += down * dt;
            let v = horizontal.length().max(1e-4);
            let dir = horizontal / v;
            let turn = if wanted > 0.2 { dir.cross(ahead).y.clamp(-1.0, 1.0) * wanted } else { 0.0 };
            let dir = Quat::from_rotation_y(turn * SLIDE_STEER * dt) * dir;
            // (the snow piles up before the boots: a steeper slope gives little more speed along it)
            let fastest = SLIDE_MAX_SPEED * Vec3::new(dir.x, grade(self.normal, dir), dir.z).length().recip();
            let mut v = v - (SLIDE_FRICTION + SLIDE_DRAG * v * v) * dt;
            if grade(self.normal, dir) < -SLIDE_END_ANGLE {
                v = v.max((horizontal - down * dt).length() + (SLIDE_CRUISE - v).clamp(0.0, SLIDE_ACCEL * dt));
            }
            horizontal = dir * v.clamp(0.0, fastest.max(SLIDE_MIN_SPEED));
        } else {
            let mut top = if pad.sprint { SPRINT_SPEED } else { RUN_SPEED };
            if !pad.sprint && wanted < 0.75 {
                // The stick part way: a walk.
                top = WALK_SPEED / 0.75;
            }
            if aims {
                top = top.min(AIM_SPEED);
            }
            let mut target = top * wanted * free;
            if rolling {
                // (the speed it was landed with runs out over the roll)
                target = (speed - ROLL_SLOWING * dt).max(ROLL_SPEED * up.cos());
            } else if self.grounded {
                // (and goes on climbing over a little less)
                climbing = wanted > 0.1 && up > CLIMB_ANGLE - if self.gait.climb > 0.5 { 0.08 } else { 0.0 };
                if climbing {
                    let s = self.climb_speed(pad.sprint);
                    // (hardly a step while the board goes on the back)
                    let s = s * (0.2 + 0.8 * ((self.stow - 0.5) * 2.0).clamp(0.0, 1.0));
                    // (over a steep patch too, where there is no wall to take hold of)
                    target = s * wanted * up.cos();
                } else if up > 0.0 {
                    target *= (1.0 - 0.6 * (up / CLIMB_ANGLE)) * up.cos();
                } else {
                    // (a walk goes down a steep slope with care)
                    let care = if top < RUN_SPEED { 0.35 * (-up / CLIMB_ANGLE).min(1.0) } else { 0.0 };
                    target *= up.cos() * (1.0 - care);
                }
            }
            if self.grounded && !leaps {
                // (what a slide or a jump had over a sprint's speed runs out more slowly)
                let fast = speed > SPRINT_SPEED * 1.05 && wanted > 0.5 && horizontal.dot(ahead) > 0.7 * speed;
                let grip = if fast { FAST_SLOWING } else { GROUND_GRIP };
                let push = if self.ground == Ground::Ice { (ICE_GRIP, ICE_GRIP) } else { (GROUND_ACCEL, grip) };
                horizontal = ground_push(horizontal, ahead, target, push, dt);
            } else if wanted > 0.1 {
                horizontal = air_push(horizontal, ahead, target, AIR_ACCEL * dt);
            }
        }

        let mut vertical = self.velocity.y;
        if leaps {
            vertical = JUMP_SPEED + (self.velocity.y * 0.3).max(0.0);
            (self.grounded, self.sliding, self.air_time) = (false, false, 0.0);
            sounds.push(Sound::Jump);
        } else if !self.grounded {
            vertical = (vertical - GRAVITY * dt).max(-FALL_SPEED);
        }
        let was = self.feet;
        let rise = if self.grounded { 0.0 } else { vertical * dt };
        horizontal = self.sweep(c, horizontal, dt);
        self.feet += Vec3::Y * rise;
        let below = if self.grounded { SNAP_DOWN + horizontal.length() * dt * 1.5 } else { 0.02 };
        // (from where a fall came from: a long one takes more than a step's height at once)
        let fell = (-rise).max(0.0);
        let mut ground = ground_below(c, self.feet + Vec3::Y * fell, below + fell);
        if ground.is_none() && self.grounded && climbing {
            // (a step in the slope too steep to stand on is climbed as well)
            let from = self.feet + Vec3::Y * STEP_UP;
            ground =
                c.ray_cast_masked(from, -Vec3::Y, STEP_UP + below, RIDABLE_CLASS_MASK).filter(|h| h.normal.y > 0.0);
        }
        if let (true, Some(h)) = (self.grounded, ground) {
            // (onto a steep face no faster than the rider was going, not up it in one jerk)
            let (aside, up) = (flat(self.feet - was), h.point.y - was.y);
            let (way, most) = (aside.length().hypot(up), aside.length().max(self.climb_speed(pad.sprint) * dt) * 1.2);
            if up > 0.0 && h.normal.y < CLIMB_ANGLE.cos() && way > most {
                self.feet = was + aside * (most / way);
                let top = was.y + most;
                ground = ground_below(c, self.feet, below).or(Some(h)).map(|mut h| {
                    h.point.y = h.point.y.min(top);
                    h
                });
            }
        }
        match ground {
            Some(h) if self.grounded || vertical <= 0.0 || h.point.y > self.feet.y + 0.15 => {
                self.ground = Ground::under(c, &h);
                if !self.grounded {
                    let fall = horizontal + Vec3::Y * vertical;
                    (self.landed, self.impact) = (0.0, (-fall.dot(h.normal)).max(0.0));
                    if self.air_time > 0.25 {
                        // (the one ahead comes down first)
                        self.phase = if self.left_leads { 0.0 } else { 0.5 };
                    }
                    let run = horizontal.length();
                    if self.impact >= ROLL_LANDING {
                        // Over the shoulder and on, the way the rider was going.
                        (self.roll, self.throw) = (Some(0.0), None);
                        self.yaw = yaw_of(horizontal).filter(|_| run > 1.5).unwrap_or(self.yaw);
                        horizontal = facing(self.yaw) * run.max(ROLL_SPEED);
                        self.roll_rate = roll_rate(run);
                        sounds.extend([Sound::Slam, Sound::Roll]);
                    } else if self.impact >= HARD_LANDING {
                        horizontal *= 0.7;
                        sounds.push(Sound::Slam);
                    } else {
                        sounds.push(if self.impact > 2.0 { Sound::Land } else { Sound::Run });
                    }
                }
                self.feet.y = h.point.y;
                (self.grounded, self.air_time) = (true, 0.0);
                let n = self.normal.lerp(h.normal, 1.0 - (-14.0 * dt).exp());
                self.normal = n.try_normalize().unwrap_or(Vec3::Y);
                vertical = (self.feet.y - was.y) / dt.max(1e-4);
            }
            _ => {
                if self.grounded {
                    vertical = vertical.clamp(-SLIDE_MAX_SPEED, 2.0);
                }
                if self.air_time == 0.0 {
                    // (the leg on the snow pushes off, the other goes ahead)
                    self.left_leads = self.phase >= 0.5;
                }
                self.grounded = false;
                self.air_time += dt;
                self.normal = self.normal.lerp(Vec3::Y, 1.0 - (-3.0 * dt).exp()).normalize_or(Vec3::Y);
            }
        }
        self.velocity = horizontal + Vec3::Y * vertical;

        let speed = horizontal.length();
        let face = match self.throw {
            Some(_) if !self.sliding && !climbing => Some(self.camera.yaw),
            _ if picking && free == 0.0 || rolling => None,
            _ if self.sliding || !self.grounded => yaw_of(horizontal).filter(|_| speed > 1.0),
            _ => yaw_of(wish).filter(|_| wanted > 0.1),
        };
        let mut turned = 0.0;
        if let Some(to) = face {
            let d = wrap(to - self.yaw);
            turned = d.clamp(-TURN_RATE * dt, TURN_RATE * dt) * if self.grounded { 1.0 } else { 0.4 };
            self.yaw = wrap(self.yaw + turned);
        }
        // Aiming, the rider looks where they aim and the legs go their own way, backwards too.
        let way =
            yaw_of(horizontal).filter(|_| speed > 0.3 && self.throw.is_some()).map_or(0.0, |y| wrap(y - self.yaw));
        let back = way.abs() > 1.75;
        let way = if back { wrap(way + std::f32::consts::PI) } else { way };
        self.strafe = ease(self.strafe, way, 10.0, dt);
        let bank = (turned / dt.max(1e-4) * speed * 0.02).clamp(-0.35, 0.35);
        self.bank = ease(self.bank, bank, 8.0, dt);

        self.settle(c, pad, woman, climbing, sounds, if back { -dt } else { dt });
    }

    /// What is heard as a hand takes hold: the glove, or the axe in it.
    fn hold_sound(&self) -> Sound {
        if self.axes > 0.6 { Sound::Axe } else { Sound::Reach }
    }

    /// How fast the rider climbs: faster as the axes come into the hands.
    fn climb_speed(&self, sprint: bool) -> f32 {
        let (bare, axes) = if sprint { (CLIMB_SPRINT_SPEED, AXE_SPRINT_SPEED) } else { (CLIMB_SPEED, AXE_SPEED) };
        bare + (axes - bare) * ease_in_out(self.axes)
    }

    /// Whether there is room under the rider, falling, to open the wingsuit.
    pub fn can_fly(&self, c: &CollisionWorld) -> bool {
        !self.grounded
            && self.wall.is_none()
            && self.mantle.is_none()
            && self.since >= PICK_TIME
            && self.air_time > 0.1
            && c.ray_cast_masked(self.feet + Vec3::Y * 0.5, -Vec3::Y, FLY_ROOM + 0.5, RIDABLE_CLASS_MASK).is_none()
    }

    /// On foot again in the air after a flight: the body at `traj`, turned as the ride has it.
    pub fn fold(mut self, c: &CollisionWorld, traj: Vec3, turned: Quat, velocity: Vec3, view: Vec3) -> Self {
        self.feet = traj - Vec3::Y * TRAJ_HEIGHT;
        // (a flight low over the ground ends on it, not in it)
        let up = c.ray_cast_masked(traj + Vec3::Y * 0.4, -Vec3::Y, TRAJ_HEIGHT + 0.4, RIDABLE_CLASS_MASK);
        self.feet.y = up.map_or(self.feet.y, |h| self.feet.y.max(h.point.y));
        self.velocity = velocity;
        self.yaw = yaw_of(velocity).unwrap_or(self.yaw);
        (self.grounded, self.sliding, self.air_time, self.normal) = (false, false, 0.1, Vec3::Y);
        (self.snow, self.stow, self.axes, self.bank, self.strafe) = (0.0, 1.0, 0.0, 0.0, 0.0);
        (self.landed, self.impact, self.roll, self.throw) = (f32::MAX, 0.0, None, None);
        self.gait = Gait { moving: 1.0, run: 1.0, air: 1.0, ..Gait::default() };
        (self.folded, self.tilt) = (0.0, (self.orientation().inverse() * turned).normalize());
        self.since = self.since.max(PICK_TIME);
        self.camera.yaw = yaw_of(view).unwrap_or(self.yaw);
        (self.camera.pitch, self.camera.turning, self.camera.idle) = (0.25, Vec2::ZERO, 0.0);
        self.look(c, Vec2::ZERO, 0.0);
        self
    }

    /// Whether the arm is held back for a throw.
    pub fn aims(&self) -> bool {
        self.throw.is_some_and(|t| t <= THROW_WOUND)
    }

    /// The walk drawn on while the rider gets on the board: the step under way, then the hop.
    fn mounting(&mut self, before: f32, dt: f32) {
        let hop = |t: f32| ((t - 0.06) / (MOUNTED_AT + 0.05)).clamp(0.0, 1.0);
        if self.since < 0.16 {
            self.phase = (self.phase + self.speed() * dt / self.stride.max(0.5)).fract();
        }
        self.air_time += dt;
        // (from wherever a jump was)
        let rise = 4.6 * (0.8 - 1.7 * hop(self.since));
        self.velocity.y = if self.grounded { rise } else { ease(self.velocity.y, rise.min(0.0), 7.0, dt) };
        let up = f32::from(u8::from(before > 0.02));
        self.gait.air = ease(self.gait.air, up, 10.0, dt);
        self.gait.climb = ease(self.gait.climb, 0.0, 14.0, dt);
        self.gait.slide = ease(self.gait.slide, 0.0, 14.0, dt);
        self.bank = ease(self.bank, 0.0, 8.0, dt);
        self.aim = ease(self.aim, 0.0, 10.0, dt);
        self.strafe = ease(self.strafe, 0.0, 10.0, dt);
        self.stow = (self.stow - dt / 0.30).max(0.0);
        self.axes = (self.axes - AXE_RATE * dt).max(0.0);
        self.folded += dt;
        (self.gait.slide, self.gait.climb) = (gone(self.gait.slide), gone(self.gait.climb));
    }

    /// What every step ends with: the board's way to the back, the gait, the stride, the camera.
    fn settle(
        &mut self,
        c: &CollisionWorld,
        pad: &FootPad,
        woman: bool,
        climbing: bool,
        sounds: &mut Vec<Sound>,
        step: f32,
    ) {
        // (a step back: the stride runs backwards)
        let dt = step.abs();
        let speed = self.speed();
        self.climbed = if climbing { 0.0 } else { self.climbed + dt };
        // The board goes on the back in one swing up from the snow, faster for a roll, and stays there.
        let brace = self.roll.is_some() || !self.grounded && self.velocity.y < -BRACE_SPEED;
        let before = self.stow;
        if self.since >= SLING_AT || brace {
            self.stow = (before + dt / if brace { BRACE_TIME } else { STOW_TIME }).min(1.0);
        }
        if before < 0.75 && self.stow >= 0.75 {
            sounds.push(Sound::Grab);
        }

        let on = |b: bool| f32::from(u8::from(b));
        let g = &mut self.gait;
        g.moving = ease(g.moving, (speed / 0.8).clamp(0.0, 1.0), 10.0, dt);
        g.run = ease(g.run, ((speed - 2.6) / 1.6).clamp(0.0, 1.0), 8.0, dt);
        g.climb = ease(g.climb, on(climbing), 8.0, dt);
        // (slowly back after the throw, to see where the ball hits)
        self.aim = if self.throw.is_some() { ease(self.aim, 1.0, 9.0, dt) } else { (self.aim - 0.8 * dt).max(0.0) };
        g.slide = ease(g.slide, on(self.sliding), 9.0, dt);
        g.air = ease(g.air, on(!self.grounded && self.air_time > 0.06), 12.0, dt);
        (g.climb, g.slide, g.air) = (gone(g.climb), gone(g.slide), gone(g.air));
        self.folded += dt;
        if self.sliding && (self.clock / SKID_TIME).floor() != ((self.clock - dt) / SKID_TIME).floor() {
            sounds.push(Sound::Skid);
        }
        if self.grounded && !self.sliding && self.wall.is_none() && speed > 0.15 {
            let before = self.phase;
            let ahead = Vec3::new(self.velocity.x, 0.0, self.velocity.z) / speed;
            let up = grade(self.normal, ahead);
            self.stride = stride(woman, g.run, g.climb, speed, up);
            if speed > 0.4 {
                self.hold = climb_stride(speed / up.cos().max(0.2));
            }
            // (no legs go round faster than these: what is left of a slide's speed glides)
            self.phase += (speed / self.stride).min(CADENCE) * step;
            if passes(before, self.phase, 0.0) {
                let step = if g.climb > 0.5 {
                    Sound::Kick
                } else if g.run > 0.5 {
                    Sound::Run
                } else {
                    Sound::Step
                };
                sounds.push(step);
            }
            if g.climb > 0.5 && passes(before, self.phase, REACH_AT) {
                let held = if self.axes > 0.6 { Sound::Axe } else { Sound::Reach };
                sounds.push(held);
            }
            self.phase = self.phase.rem_euclid(1.0);
        }
        self.feel(c, dt);
        self.look(c, pad.look, dt);
    }

    /// Taking hold of a wall the rider pushes against, up, down and along it by the stick, over its top, and a jump off
    /// it. True while the rider is on one; the feet are then on its face.
    fn climb_wall(
        &mut self,
        c: &CollisionWorld,
        pad: &FootPad,
        prev: &FootPad,
        wish: Vec3,
        sounds: &mut Vec<Sound>,
        dt: f32,
    ) -> bool {
        let steep = |n: Vec3| n.y < WALL_ANGLE.cos() && n.y > -0.35;
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z).normalize_or_zero();
        if let Some((t, from, to)) = self.mantle {
            // Up until the body is over the edge, then onto it.
            let t = t + dt / MANTLE_TIME;
            let was = self.feet;
            // (up at once: the climb doesn't stop under the edge)
            let left = 1.0 - (t / 0.75).min(1.0);
            let (rise, on) = (1.0 - left * left, ((t - 0.22) / 0.78).clamp(0.0, 1.0).powf(1.4));
            self.feet = Vec3::new(0.0, from.y + (to.y - from.y) * rise, 0.0)
                + Vec3::new(from.x + (to.x - from.x) * on, 0.0, from.z + (to.z - from.z) * on);
            let top = ground_below(c, to, 0.3).map_or(Vec3::Y, |h| h.normal);
            self.normal = self.wall.unwrap_or(Vec3::Y).lerp(top, ease_in_out((t - 0.3) / 0.6)).normalize_or(Vec3::Y);
            let before = self.phase;
            self.phase += (self.feet - was).length() / self.hold;
            if passes(before, self.phase, REACH_AT) {
                sounds.push(if t >= 0.5 { Sound::Kick } else { self.hold_sound() });
            }
            self.phase = self.phase.fract();
            self.velocity = (self.feet - was) / dt;
            self.mantle = Some((t, from, to));
            if t >= 1.0 {
                (self.feet, self.normal, self.mantle, self.wall) = (to, top, None, None);
                (self.grounded, self.air_time, self.landed, self.impact) = (true, 0.0, 0.0, 2.2);
                self.velocity.y = 0.0;
                sounds.push(Sound::Step);
                return false;
            }
            return true;
        }
        let Some(n) = self.wall else {
            let ahead = wish.normalize_or_zero();
            // (what the hands meet first: a steep patch under a gentler slope is climbed like the slope)
            let found = [HOLD_HEIGHT, 0.55].into_iter().find_map(|h| {
                c.sphere_cast_masked(self.feet + Vec3::Y * h, ahead, RADIUS + 0.22, 0.12, RIDABLE_CLASS_MASK)
            });
            let found = found.map(|h| h.normal).filter(|n| steep(*n) && ahead.dot(-flat(*n)) > 0.6);
            let free = self.grounded || self.climbed > 0.5;
            let Some(n) = found.filter(|_| wish.length() > 0.5 && free && !self.sliding) else {
                self.push = 0.0;
                return false;
            };
            self.push += dt;
            // (one who climbs already takes hold at once, where it is a wall and not the edge of a slope's top)
            let wall = || {
                let eye = self.feet + Vec3::Y * HOLD_HEIGHT;
                c.ray_cast_masked(eye, ahead, RADIUS + 0.5, RIDABLE_CLASS_MASK).is_some_and(|h| steep(h.normal))
            };
            if self.push < GRIP_TIME && !(self.gait.climb > 0.5 && wall()) {
                return false;
            }
            (self.wall, self.push, self.sliding, self.throw) = (Some(n), 0.0, false, None);
            (self.velocity, self.grounded, self.air_time) = (Vec3::ZERO, true, 0.0);
            sounds.extend([Sound::Reach, Sound::Kick]);
            return self.climb_wall(c, pad, prev, wish, sounds, dt);
        };
        let off = flat(n);
        if pad.jump && !prev.jump {
            self.velocity = off * 3.4 + Vec3::Y * JUMP_SPEED * 0.8;
            self.feet += off * (RADIUS + 0.05);
            (self.wall, self.grounded, self.air_time, self.climbed) = (None, false, 0.0, 0.0);
            self.yaw = yaw_of(off).unwrap_or(self.yaw);
            self.left_leads = self.phase >= 0.5;
            sounds.push(Sound::Jump);
            // (the jump's own step begins with the next one)
            self.normal = Vec3::Y;
            return false;
        }
        let up = (Vec3::Y - n * n.y).normalize_or(Vec3::Y);
        let right = Vec3::Y.cross(off);
        let (into, side) = (wish.dot(-off), wish.dot(right));
        let top = self.climb_speed(pad.sprint);
        // (hardly a step while the board goes on the back)
        let top = top * (0.2 + 0.8 * ((self.stow - 0.5) * 2.0).clamp(0.0, 1.0));
        let mut go = (up * into + right * side).clamp_length_max(1.0) * top * dt;
        if wish.length() < 0.15 {
            go = Vec3::ZERO;
        }
        let was = self.feet;
        if into < -0.2
            && let Some(h) = ground_below(c, was + off * (RADIUS + 0.05), 0.06 - go.y)
            && h.normal.y > WALL_ANGLE.cos()
        {
            // Down on the ground again.
            (self.feet, self.wall, self.grounded) = (h.point, None, true);
            (self.normal, self.velocity) = (h.normal, Vec3::ZERO);
            return false;
        }
        let blocked = |from: Vec3, d: Vec3| {
            let l = d.length();
            l > 1e-5 && c.sphere_cast_masked(from, d / l, l + 0.05, 0.2, RIDABLE_CLASS_MASK).is_some()
        };
        if go.y > 0.0 && blocked(was + off * 0.5 + Vec3::Y * 1.5, Vec3::Y * go.y)
            || blocked(was + off * 0.5 + Vec3::Y * HOLD_HEIGHT, right * go.dot(right))
        {
            go = Vec3::ZERO;
        }
        let next = was + go;
        let hold = next + up * HOLD_HEIGHT + off * 0.6;
        let face = c.sphere_cast_masked(hold, -off, 1.2, 0.1, RIDABLE_CLASS_MASK);
        let eases = |h: &Hit| into > 0.2 && !steep(h.normal) && h.normal.y < CLIMB_ANGLE.cos();
        let stands = || ground_below(c, next, 0.3).is_some_and(|h| h.point.y < next.y + 0.25);
        if face.as_ref().is_some_and(eases) && stands() {
            // The wall leans back into a slope: on up it the same way, once the feet are there too.
            (self.wall, self.grounded, self.air_time) = (None, true, 0.0);
            self.velocity = go / dt.max(1e-4);
            return false;
        }
        if face.as_ref().is_some_and(eases) {
            self.feet = next;
        } else if let Some(h) = face.filter(|h| steep(h.normal)) {
            let turned = n.lerp(h.normal, 1.0 - (-10.0 * dt).exp()).normalize_or(h.normal);
            self.wall = Some(turned);
            self.ground = Ground::under(c, &h);
            // (the feet onto its face, no faster than a step)
            let gap = (h.point - next - up * HOLD_HEIGHT).dot(off);
            self.feet = next + off * gap.clamp(-2.0 * dt, 2.0 * dt);
        } else if into > 0.2 {
            let ledge = [0.35, 0.6].into_iter().find_map(|d| {
                let over = was - off * d + Vec3::Y * 2.0;
                c.ray_cast_masked(over, -Vec3::Y, 1.95, RIDABLE_CLASS_MASK).filter(|h| h.normal.y >= WALL_ANGLE.cos())
            });
            if let Some(h) = ledge {
                self.mantle = Some((0.0, was, h.point));
            }
        }
        (self.grounded, self.air_time) = (true, 0.0);
        self.normal = self.normal.lerp(self.wall.unwrap_or(n), 1.0 - (-9.0 * dt).exp()).normalize_or(n);
        self.velocity = (self.feet - was) / dt.max(1e-4);
        let to = yaw_of(-off).unwrap_or(self.yaw);
        self.yaw = wrap(self.yaw + wrap(to - self.yaw).clamp(-TURN_RATE * dt, TURN_RATE * dt));
        self.bank = ease(self.bank, 0.0, 8.0, dt);
        if self.mantle.is_none() {
            let moved = (self.feet - was).dot(up);
            let along = (self.feet - was).dot(right).abs();
            let before = self.phase;
            let speed = moved.hypot(along) / dt.max(1e-4);
            if speed > 0.4 {
                self.hold = ease(self.hold, climb_stride(speed), 8.0, dt);
            }
            self.phase += (moved + if moved < 0.0 { -along } else { along }) / self.hold;
            if (before < 0.5) != (self.phase.rem_euclid(1.0) < 0.5) {
                sounds.push(Sound::Kick);
            } else if passes(before, self.phase, REACH_AT) {
                sounds.push(self.hold_sound());
            }
            self.phase = self.phase.rem_euclid(1.0);
        }
        true
    }

    /// The sideways move, the body stopped by walls and slid along them. The velocity left.
    fn sweep(&mut self, c: &CollisionWorld, mut v: Vec3, dt: f32) -> Vec3 {
        let mut left = v * dt;
        for _ in 0..3 {
            let len = left.length();
            if len < 1e-5 {
                break;
            }
            let dir = left / len;
            let spheres = [self.feet + self.normal * LOW_SPHERE, self.feet + Vec3::Y * HIGH_SPHERE];
            let mut hit: Option<(f32, Vec3)> = None;
            for (k, center) in spheres.into_iter().enumerate() {
                let Some(h) = c.sphere_cast(center, dir, len + SKIN, RADIUS) else { continue };
                // The ground the feet can take is followed, not run into.
                if k == 0 && h.normal.y > STEEPEST || h.normal.dot(dir) >= 0.0 {
                    continue;
                }
                if hit.is_none_or(|(t, _)| h.t < t) {
                    hit = Some((h.t, h.normal));
                }
            }
            let Some((t, n)) = hit else {
                self.feet += left;
                return v;
            };
            let go = (t - SKIN).clamp(0.0, len);
            self.feet += dir * go;
            let n = Vec3::new(n.x, 0.0, n.z).try_normalize().unwrap_or(-dir);
            let rest = dir * (len - go);
            left = rest - n * rest.dot(n).min(0.0);
            v -= n * v.dot(n).min(0.0);
        }
        v
    }

    fn look(&mut self, c: &CollisionWorld, look: Vec2, dt: f32) {
        let (yaw, speed, feet, sliding) = (self.yaw, self.speed(), self.soles(), self.sliding);
        // (on a wall the camera stands off its face)
        let wall = self.gait.climb * (1.0 - self.normal.y / 0.4).clamp(0.0, 1.0);
        let off = Vec3::new(self.normal.x, 0.0, self.normal.z) * 0.6 * wall;
        let (normal, snow) = (self.normal.lerp(Vec3::Y, wall).normalize_or(Vec3::Y), self.snow);
        let (held, climbs) = (self.wall.is_some(), self.gait.climb > 0.5);
        let (aim, aims) = (ease_in_out(self.aim), self.throw.is_some());
        // (finer to aim with)
        let look = look * (1.0 - 0.5 * aim);
        let cam = &mut self.camera;
        // The stick turns it by a speed that is gathered and let go softly, finely near the middle.
        let curve = look * (0.35 + 0.65 * look.length().min(1.0));
        let wanted = Vec2::new(-curve.x * LOOK_YAW, -curve.y * LOOK_PITCH);
        let gather = if look == Vec2::ZERO { 11.0 } else { 9.0 };
        let before = cam.turning;
        cam.turning = wanted + (before - wanted) * (-gather * dt).exp();
        let by = (before + cam.turning) * 0.5 * dt;
        cam.yaw = wrap(cam.yaw + by.x);
        let pitch = (cam.pitch + by.y).clamp(-0.55, 1.05);
        if pitch != cam.pitch + by.y {
            cam.turning.y = 0.0;
        }
        cam.pitch = pitch;
        cam.idle = if look == Vec2::ZERO && !aims { cam.idle + dt } else { 0.0 };
        if held && cam.idle > 0.8 {
            // Behind the rider on a wall, where it has room.
            let d = wrap(yaw - cam.yaw);
            let rate = 2.2 * ((cam.idle - 0.8) / 0.6).min(1.0) * ((d.abs() - 0.35) / 0.3).clamp(0.0, 1.0);
            cam.yaw = wrap(cam.yaw + d * (1.0 - (-rate * dt).exp()));
        } else if cam.idle > LOOK_HOLD && speed > 1.0 {
            // Back behind the rider in time, gently at first; not when the rider runs at the camera.
            let d = wrap(yaw - cam.yaw);
            if d.abs() < 2.2 {
                let rate = 0.9 * ((cam.idle - LOOK_HOLD) / 1.5).min(1.0);
                cam.yaw = wrap(cam.yaw + d * (1.0 - (-rate * dt).exp()));
            }
        }
        cam.height =
            if dt == 0.0 { feet.y } else { ease(cam.height, feet.y, 12.0, dt).clamp(feet.y - 0.6, feet.y + 0.6) };
        let far = if sliding { CAMERA_SLIDE } else { CAMERA_BACK + 0.1 * speed };
        let far = far + (CAMERA_AIM - far) * aim;
        cam.distance = ease(cam.distance, far, if aims { 8.0 } else { 3.0 }, dt);
        let forward = facing(cam.yaw);
        let pitch = (cam.pitch - grade(normal, forward) * 0.6).clamp(-0.9, 1.25);
        // (the snow is drawn over the ground, so the camera keeps that much more off it; on a steep slope it looks
        // higher up, to start clear of the hillside)
        let wide = 0.22 + snow;
        let high = ((wide + 0.12) / normal.y.max(0.4)).clamp(1.1, 1.75);
        let body = Vec3::new(feet.x, cam.height + high, feet.z) + off;
        let right = forward.cross(Vec3::Y);
        // (over the shoulder to aim, clear of what is aimed at)
        let wide_by = 0.3 + 0.32 * aim;
        let aside = c
            .sphere_cast_masked(body, right, wide_by, 0.22, CAMERA_CLASS_MASK)
            .map_or(wide_by, |h| (h.t - 0.02).max(0.0));
        let target = body + right * aside;
        let back = -forward * pitch.cos() + Vec3::Y * pitch.sin();
        let reach = |radius: f32| {
            let hit = c.sphere_cast_masked(target, back, cam.distance, radius, CAMERA_CLASS_MASK);
            hit.map_or(cam.distance, |h| h.t - 0.05)
        };
        if climbs && cam.idle > 0.3 && reach(wide) < CAMERA_ROOM {
            // Squeezed against a rider in a corner: up and round to where there is room, the least way.
            let mut best = (reach(wide) + 0.15, Vec2::ZERO);
            for k in 0..15 {
                let by = Vec2::new([0.0, 0.45, -0.45, 0.9, -0.9][k % 5], [0.0, 0.35, 0.7][k / 5]);
                let (f, p) = (facing(cam.yaw + by.x), (pitch + by.y).min(1.25));
                let way = -f * p.cos() + Vec3::Y * p.sin();
                let room = c.sphere_cast_masked(target, way, CAMERA_ROOM, wide, CAMERA_CLASS_MASK);
                let room = room.map_or(CAMERA_ROOM, |h| h.t) - 0.6 * by.x.abs() - 0.3 * by.y;
                if room > best.0 {
                    best = (room, by);
                }
            }
            let by = best.1.clamp_length_max(1.8 * dt);
            (cam.yaw, cam.pitch) = (wrap(cam.yaw + by.x), (cam.pitch + by.y).min(1.05));
        }
        let free = match reach(wide) {
            t if t < 1.0 => reach(0.22).min(1.6),
            t => t,
        }
        .clamp(0.5, cam.distance);
        // (in quickly when something comes between, out again slowly, never with a jump)
        cam.free = if dt == 0.0 { free } else { ease(cam.free, free, if free < cam.free { 24.0 } else { 3.5 }, dt) };
        (cam.target, cam.eye) = (target, target + back * cam.free.min(cam.distance));
    }

    /// The ball leaving the right hand, thrown to hit what is in the middle of the view.
    fn throw_ball(&self, c: &CollisionWorld, others: &[Vec3]) -> Snowball {
        let f = facing(self.yaw);
        let hand = self.soles() + Vec3::Y * 1.75 + f * 0.35 + f.cross(Vec3::Y) * 0.28;
        let view = (self.camera.target - self.camera.eye).normalize_or(f);
        let from = self.camera.target + view * 0.4;
        let far = c.ray_cast(from, view, AIM_FAR).map_or(AIM_FAR, |h| h.t);
        // (a rider under the crosshair is what it is thrown at, not the ground behind them)
        let rider = others.iter().filter_map(|r| meets(*r, from, view * far)).map(|(t, _)| t);
        let far = (far * rider.fold(1.0, f32::min)).max(2.5);
        let way = from + view * far - hand;
        let time = way.length() / THROW_SPEED;
        let velocity = way / time.max(1e-3) + Vec3::Y * 0.5 * BALL_GRAVITY * time;
        Snowball { position: hand, velocity, age: 0.0, burst: None, on: Struck::Nothing, number: 0 }
    }
}

impl FootState {
    /// Back on the board: what is left of the walk, and the push the run gives the ride.
    pub fn step_on(&mut self, mut walk: Walk) {
        let speed = walk.speed();
        let target = if speed > 1.0 { speed * 1.35 + 1.5 } else { 0.0 };
        self.launch = walk.grounded.then_some((0.0, target));
        walk.since = 0.0;
        if walk.grounded {
            (walk.air_time, walk.left_leads) = (0.0, walk.phase >= 0.5);
        }
        (walk.roll, walk.throw, walk.wall, walk.mantle) = (None, None, None, None);
        (walk.landed, walk.impact) = (f32::MAX, 0.0);
        self.left = Some(walk);
    }

    /// How much faster (m/s) the push makes a ride that goes at a speed, in a step of `dt` seconds.
    pub fn push(&mut self, speed: f32, dt: f32) -> f32 {
        let Some((t, target)) = self.launch.as_mut() else { return 0.0 };
        *t += dt;
        let left = MOUNTED_AT * 0.5 + PUSH_TIME - *t;
        if left <= 0.0 {
            self.launch = None;
            return 0.0;
        }
        if *t < MOUNTED_AT * 0.5 {
            return 0.0;
        }
        (*target - speed).max(0.0) * (2.0 * dt / (left + dt)).min(1.0)
    }

    pub fn pressed_board(&self) -> bool {
        self.pad.board && !self.prev.board
    }

    /// One step: the rider's walk (when on foot), the snowballs in flight. `snow` is how deep the snow is drawn over
    /// the ground here.
    pub fn step(&mut self, c: &CollisionWorld, snow: f32, dt: f32) {
        self.sounds.clear();
        self.step_balls(c, dt);
        if let Some(l) = self.left.as_mut() {
            let before = l.since;
            l.since += dt;
            l.mounting(before, dt);
            if before < MOUNTED_AT && l.since >= MOUNTED_AT {
                self.sounds.push(Sound::Board);
            }
            if l.since > MOUNT_TIME {
                self.left = None;
            }
        }
        let (pad, prev) = (self.pad, self.prev);
        let Some(mut w) = self.walk else { return };
        let deep = (snow / w.normal.y.max(0.4) - SINK).clamp(0.0, 1.5);
        let deep = if w.wall.is_some() { 0.0 } else { deep };
        w.snow = if w.since == 0.0 { deep } else { ease(w.snow, deep, 10.0, dt) };
        // (the axes come out by themselves for a climb, once the board is on the back, and stay a moment after it)
        let out = self.has_axes && w.climbed < AXE_HELD && w.stow > 0.7;
        w.axes = (w.axes + if out { AXE_RATE } else { -AXE_RATE } * dt).clamp(0.0, 1.0);
        w.step(c, &pad, &prev, self.woman, &mut self.sounds, dt);
        if pad.throw && !prev.throw && w.throw.is_none() && w.roll.is_none() && w.wall.is_none() && w.since >= PICK_TIME
        {
            w.throw = Some(0.0);
        } else if let Some(t) = w.throw {
            // (held back until the button is let go)
            let now = if pad.throw && w.aims() { (t + dt).min(THROW_WOUND) } else { t + dt };
            if t < THROW_RELEASE && now >= THROW_RELEASE {
                self.throw(w.throw_ball(c, &self.others));
                self.sounds.push(Sound::Throw);
            }
            w.throw = (now < THROW_TIME).then_some(now);
        }
        self.walk = Some(w);
    }

    fn throw(&mut self, ball: Snowball) {
        // (no free place: the oldest goes)
        let slot = self.balls.iter().position(Option::is_none).or_else(|| {
            let age = |b: &Option<Snowball>| b.map_or(0.0, |b| b.age);
            (0..MAX_BALLS).max_by(|&a, &b| age(&self.balls[a]).total_cmp(&age(&self.balls[b])))
        });
        if let Some(k) = slot {
            self.thrown = self.thrown.wrapping_add(1);
            self.balls[k] = Some(Snowball { number: self.thrown, ..ball });
        }
    }

    fn step_balls(&mut self, c: &CollisionWorld, dt: f32) {
        for slot in &mut self.balls {
            let Some(b) = slot.as_mut() else { continue };
            b.age += dt;
            if let Some((_, t)) = b.burst.as_mut() {
                *t += dt;
                if *t > PUFF_TIME {
                    *slot = None;
                }
                continue;
            }
            b.velocity.y -= BALL_GRAVITY * dt;
            let d = b.velocity * dt;
            let len = d.length();
            let ground = (len > 1e-4).then(|| c.sphere_cast(b.position, d / len, len, BALL_RADIUS)).flatten();
            let far = ground.as_ref().map_or(1.0, |h| (h.t / len).clamp(0.0, 1.0));
            let rider = self.others.iter().filter_map(|r| meets(*r, b.position, d)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((t, out)) = rider.filter(|(t, _)| *t <= far) {
                b.position += d * t;
                (b.burst, b.on) = (Some((out, 0.0)), Struck::Rider);
                self.sounds.push(Sound::Hit);
            } else if let Some(h) = ground {
                b.position += d * far;
                (b.burst, b.on) = (Some((h.normal, 0.0)), Struck::Ground(Ground::under(c, &h)));
                self.sounds.push(Sound::Burst);
            } else {
                b.position += d;
                if b.age > BALL_LIFE {
                    *slot = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::plane;

    const DT: f32 = 1.0 / 30.0;

    fn on(slope: f32) -> (CollisionWorld, FootState) {
        let c = plane(400.0, slope);
        let walk = Walk::new(&c, c.ray_cast(Vec3::Y * 300.0, -Vec3::Y, 600.0).unwrap().point, Vec3::X, Vec3::X);
        // (with the board picked up)
        let walk = Walk { since: PICK_TIME, ..walk.expect("ground") };
        (c, FootState { walk: Some(walk), ..FootState::default() })
    }

    fn run(c: &CollisionWorld, f: &mut FootState, pad: FootPad, seconds: f32) -> Walk {
        for _ in 0..(seconds / DT) as usize {
            f.pad = pad;
            f.step(c, 0.0, DT);
            f.prev = pad;
        }
        f.walk.unwrap()
    }

    /// The stick that goes towards a direction in the world from the camera's present view.
    fn towards(f: &FootState, d: Vec3) -> Vec2 {
        let ahead = facing(f.walk.unwrap().camera.yaw);
        Vec2::new(d.dot(ahead.cross(Vec3::Y)), d.dot(ahead))
    }

    #[test]
    fn a_snowball_hits_what_is_aimed_at_far_off() {
        for height in [2.0f32, 12.0] {
            let (mut c, mut f) = on(0.0);
            let wall = [(0.0, -80.0), (60.0, -80.0), (60.0, 80.0), (0.0, 80.0)].map(|(y, z)| Vec3::new(150.0, y, z));
            c.push_cluster(&wall, None, None, &[[0, 2, 1], [0, 3, 2], [0, 1, 2], [0, 2, 3]], 0, 0);
            c.finish();
            let aim = FootPad { throw: true, ..FootPad::default() };
            run(&c, &mut f, aim, 0.6);
            let w = f.walk.as_mut().unwrap();
            (w.camera.yaw, w.camera.pitch) = (w.yaw, -(height - 1.0f32).atan2(150.0));
            let w = run(&c, &mut f, aim, DT * 2.0);
            let view = (w.camera.target - w.camera.eye).normalize();
            let seen = w.camera.eye + view * ((150.0 - w.camera.eye.x) / view.x);
            let mut hit = None;
            for _ in 0..120 {
                run(&c, &mut f, FootPad::default(), DT * 1.01);
                hit = hit.or(f.balls.iter().flatten().find(|b| b.burst.is_some()).map(|b| (b.position, b.age)));
            }
            let (at, age) = hit.expect("a hit");
            assert!((at - seen).length() < 0.5 && age < 3.0, "{at} for {seen}, {age} s");
        }
    }

    #[test]
    fn aiming_walks_any_way_and_looks_at_the_aim() {
        let (c, mut f) = on(0.0);
        for (stick, strafe) in [(Vec2::X, -1.57), (-Vec2::X, 1.57), (Vec2::Y, 0.0), (-Vec2::Y, 0.0)] {
            let pad = FootPad { stick, throw: true, sprint: true, ..FootPad::default() };
            let w = run(&c, &mut f, pad, 1.5);
            assert!((w.speed() - AIM_SPEED).abs() < 0.1 && wrap(w.yaw - w.camera.yaw).abs() < 0.05, "{w:?}");
            assert!((w.strafe - strafe).abs() < 0.1, "{stick}: {w:?}");
        }
    }

    #[test]
    fn feels_where_the_slope_gets_steeper() {
        let mut c = CollisionWorld::default();
        let at = |x: f32, z: f32| Vec3::new(x, 0.5 * x.max(0.0), z);
        let v = [at(-50.0, -50.0), at(0.0, -50.0), at(50.0, -50.0), at(-50.0, 50.0), at(0.0, 50.0), at(50.0, 50.0)];
        c.push_cluster(&v, None, None, &[[0, 3, 4], [0, 4, 1], [1, 4, 5], [1, 5, 2]], 0, 0);
        c.finish();
        let mut w = Walk::new(&c, Vec3::new(-0.2, 0.5, 0.0), Vec3::X, Vec3::X).unwrap();
        (0..30).for_each(|_| w.feel(&c, 1.0 / 30.0));
        // (0.4 m of the 0.6 ahead are on the slope)
        assert!((w.bumps[0] - 0.2).abs() < 0.01 && w.bumps[1].abs() < 0.01, "{:?}", w.bumps);
        assert!((w.curve(PROBE).0 - w.bumps[0]).abs() < 1e-5 && (w.curve(-PROBE).0 - w.bumps[1]).abs() < 1e-5);
        assert_eq!(w.curve(0.0).0, 0.0);
    }

    #[test]
    fn faster_is_longer_strides_not_quicker_ones() {
        for woman in [true, false] {
            let pace = |run, climb, v: f32| v / stride(woman, run, climb, v, 0.0);
            assert!(pace(1.0, 0.0, SPRINT_SPEED) < 1.20 * pace(1.0, 0.0, RUN_SPEED));
            assert!(pace(0.0, 1.0, CLIMB_SPRINT_SPEED) < 1.20 * pace(0.0, 1.0, CLIMB_SPEED));
        }
    }

    #[test]
    fn the_board_goes_on_the_back_and_stays_there_until_the_rider_gets_on_it() {
        let (c, mut f) = on(0.0);
        assert!(run(&c, &mut f, FootPad::default(), 2.0).stow == 1.0);
        for pad in [FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() }, FootPad::default()] {
            assert!(run(&c, &mut f, pad, 2.0).stow == 1.0);
        }
        let w = f.walk.take().unwrap();
        f.step_on(w);
        for _ in 0..(MOUNTED_AT / DT) as usize {
            f.step(&c, 0.0, DT);
        }
        assert!(f.left.is_some_and(|l| l.stow == 0.0), "{:?}", f.left);
    }

    #[test]
    fn walks_runs_and_sprints_on_the_flat() {
        let (c, mut f) = on(0.0);
        let w = run(&c, &mut f, FootPad { stick: Vec2::Y * 0.5, ..FootPad::default() }, 2.0);
        assert!((w.speed() - WALK_SPEED * 0.5 / 0.75).abs() < 0.1 && w.grounded, "{w:?}");
        let w = run(&c, &mut f, FootPad { stick: Vec2::Y, ..FootPad::default() }, 2.0);
        assert!((w.speed() - RUN_SPEED).abs() < 0.05 && w.velocity.x > 4.0, "{w:?}");
        let w = run(&c, &mut f, FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() }, 2.0);
        assert!((w.speed() - SPRINT_SPEED).abs() < 0.05 && !w.sliding, "no slide on the flat: {w:?}");
        let w = run(&c, &mut f, FootPad::default(), 1.0);
        assert!(w.speed() < 0.01);
    }

    #[test]
    fn the_stick_goes_by_the_camera() {
        let (c, mut f) = on(0.0);
        let w = run(&c, &mut f, FootPad { stick: Vec2::X, ..FootPad::default() }, 0.5);
        assert!(w.velocity.z > 3.0, "right of +X is +Z: {:?}", w.velocity);
    }

    #[test]
    fn steps_aside_and_picks_the_board_up_before_walking() {
        let (c, mut f) = on(0.0);
        f.walk.as_mut().unwrap().since = 0.0;
        let pad = FootPad { stick: Vec2::Y, ..FootPad::default() };
        let w = run(&c, &mut f, pad, GRAB_TIME);
        assert!(w.velocity.x == 0.0 && (w.feet.z - ASIDE).abs() < 0.05 && w.board == Vec3::ZERO, "{w:?}");
        let w = run(&c, &mut f, pad, 1.2);
        assert!(w.velocity.x > 4.0, "{w:?}");
    }

    #[test]
    fn the_right_stick_turns_the_camera_smoothly() {
        let (c, mut f) = on(0.0);
        let (mut yaw, mut rate) = (f.walk.unwrap().camera.yaw, 0.0);
        let mut turned = 0.0;
        for k in 0..60 {
            let look = if k < 30 { Vec2::X } else { Vec2::ZERO };
            let w = run(&c, &mut f, FootPad { look, ..FootPad::default() }, DT * 1.01);
            let now = wrap(w.camera.yaw - yaw) / DT;
            assert!((now - rate).abs() < LOOK_YAW * 0.3, "no jolt: {rate} to {now}");
            (yaw, rate, turned) = (w.camera.yaw, now, turned + now * DT);
        }
        assert!(turned < -2.5 && rate.abs() < 0.01, "right turns it right, let go it rests: {turned} {rate}");
    }

    #[test]
    fn jumps_and_lands() {
        let (c, mut f) = on(0.0);
        let held = FootPad { jump: true, ..FootPad::default() };
        let w = run(&c, &mut f, held, 0.3);
        assert!(!w.grounded && w.feet.y > 0.7, "{w:?}");
        let w = run(&c, &mut f, held, 1.5);
        assert!(w.grounded && w.feet.y.abs() < 0.01, "held, it jumps once: {w:?}");
    }

    #[test]
    fn a_fall_is_taken_in_the_knees_and_a_high_one_rolled_out_of() {
        let drop = |height: f32| {
            let (c, mut f) = on(0.0);
            let w = f.walk.as_mut().unwrap();
            (w.feet.y, w.grounded) = (height, false);
            let mut heard = Vec::new();
            for _ in 0..90 {
                f.pad = FootPad { stick: Vec2::Y, ..FootPad::default() };
                f.step(&c, 0.0, DT);
                heard.extend(f.sounds.iter().copied().filter(|s| matches!(s, Sound::Land | Sound::Slam | Sound::Roll)));
                if f.walk.unwrap().landed < 0.5 {
                    break;
                }
            }
            (heard, f.walk.unwrap(), c, f)
        };
        let (heard, w, ..) = drop(1.0);
        assert!(heard == [Sound::Land] && w.roll.is_none(), "{heard:?}");
        let (heard, w, ..) = drop(2.2);
        assert!(heard == [Sound::Slam] && w.roll.is_none(), "{heard:?}");
        let (heard, w, c, mut f) = drop(5.0);
        assert!(heard == [Sound::Slam, Sound::Roll] && w.roll.is_some(), "{heard:?}");
        let on = run(&c, &mut f, FootPad { stick: Vec2::Y, ..FootPad::default() }, 1.2);
        assert!(on.roll.is_none() && on.speed() > RUN_SPEED * 0.9 && on.feet.x - w.feet.x > 4.0, "{on:?}");
    }

    #[test]
    fn climbs_a_steep_slope_slowly_and_slides_down_at_a_sprint() {
        let (c, mut f) = on(45f32.to_radians());
        let n = f.walk.unwrap().normal;
        let down = Vec3::new(n.x, 0.0, n.z).normalize();
        let start = f.walk.unwrap().feet;
        let mut w = f.walk.unwrap();
        for _ in 0..80 {
            let stick = towards(&f, -down);
            w = run(&c, &mut f, FootPad { stick, ..FootPad::default() }, DT * 1.01);
        }
        assert!(w.feet.y - start.y > 1.0 && w.gait.climb > 0.9 && w.stow == 1.0 && w.speed() < 1.8, "{w:?}");
        for _ in 0..90 {
            let stick = towards(&f, down);
            w = run(&c, &mut f, FootPad { stick, sprint: true, ..FootPad::default() }, DT * 1.01);
        }
        assert!(w.sliding && w.speed() > SPRINT_SPEED * 1.2 && w.grounded, "{w:?}");
    }

    #[test]
    fn a_gentle_slope_is_sprinted_down_not_slid() {
        for (slope, slides) in [(15f32, false), (26.0, false), (33.0, true)] {
            for sprint in [false, true] {
                let (c, mut f) = on(slope.to_radians());
                let n = f.walk.unwrap().normal;
                let down = Vec3::new(n.x, 0.0, n.z).normalize();
                let mut w = f.walk.unwrap();
                for _ in 0..60 {
                    let stick = towards(&f, down);
                    w = run(&c, &mut f, FootPad { stick, sprint, ..FootPad::default() }, DT * 1.01);
                }
                assert_eq!(w.sliding, slides && sprint, "{slope} {sprint}: {w:?}");
            }
        }
    }

    /// Flat ground with a wall ahead (its face at 3 m), and the ground on top of it.
    fn walled(height: f32) -> (CollisionWorld, FootState) {
        let mut c = plane(400.0, 0.0);
        crate::testutil::add_floor(&mut c, [3.0, 30.0], [-20.0, 20.0], height, 0);
        let p = |y: f32, z: f32| Vec3::new(3.0, y, z);
        crate::testutil::add_quad(&mut c, [p(-1.0, 20.0), p(height, 20.0), p(height, -20.0), p(-1.0, -20.0)], 0);
        c.finish();
        let walk = Walk::new(&c, Vec3::ZERO, Vec3::X, Vec3::X).unwrap();
        let walk = Walk { since: PICK_TIME, ..walk };
        (c, FootState { walk: Some(walk), ..FootState::default() })
    }

    #[test]
    fn climbs_a_wall_and_over_its_top() {
        for height in [0.9, 2.5, 6.0] {
            let (c, mut f) = walled(height);
            let mut w = f.walk.unwrap();
            let mut held = 0;
            for _ in 0..300 {
                let stick = towards(&f, Vec3::X);
                let before = w;
                w = run(&c, &mut f, FootPad { stick, ..FootPad::default() }, DT * 1.01);
                held += i32::from(w.wall.is_some());
                assert!((w.feet - before.feet).length() < 0.45, "{height}: {before:?} {w:?}");
                if w.feet.x > 5.0 {
                    break;
                }
            }
            assert!(held > 10 && w.feet.x > 5.0 && (w.feet.y - height).abs() < 0.01, "{height} {held}: {w:?}");
        }
    }

    #[test]
    fn ice_axes_climb_faster_and_strike() {
        let mut heights = [0.0f32; 2];
        for (has_axes, height) in [false, true].into_iter().zip(&mut heights) {
            let (c, mut f) = walled(40.0);
            f.has_axes = has_axes;
            let mut strikes = 0;
            for _ in 0..150 {
                let stick = towards(&f, Vec3::X);
                run(&c, &mut f, FootPad { stick, ..FootPad::default() }, DT * 1.01);
                strikes += f.sounds.iter().filter(|s| **s == Sound::Axe).count();
            }
            let w = f.walk.unwrap();
            assert!(w.wall.is_some() && (w.axes > 0.9) == has_axes && (strikes > 4) == has_axes, "{strikes} {w:?}");
            *height = w.feet.y;
        }
        assert!(heights[1] > heights[0] * 1.25, "{heights:?}");
    }

    #[test]
    fn a_roll_goes_faster_the_faster_it_is_landed_to_a_point() {
        let takes = |speed: f32| {
            let (c, mut f) = on(0.0);
            let w = f.walk.as_mut().unwrap();
            (w.feet.y, w.grounded, w.velocity) = (5.0, false, Vec3::X * speed);
            let mut ticks = 0;
            for _ in 0..120 {
                run(&c, &mut f, FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() }, DT * 1.01);
                ticks += u32::from(f.walk.unwrap().roll.is_some());
            }
            ticks as f32 * DT
        };
        let times = [3.0, 9.0, 14.0, 30.0].map(takes);
        assert!((times[0] - ROLL_TIME).abs() < 2.0 * DT, "{times:?}");
        assert!(times[0] > times[1] && times[1] > times[2] && times[2] == times[3], "{times:?}");
        assert!(times[3] > 0.55, "never too fast: {times:?}");
    }

    #[test]
    fn an_uneven_face_is_climbed_without_a_stop() {
        // Slopes, steep patches and short walls one over the other (metres along, degrees).
        let face =
            [(8.0, 0.0), (1.0, 50.0), (1.0, 72.0), (1.0, 55.0), (1.0, 78.0), (1.0, 60.0), (0.8, 85.0), (1.0, 45.0)];
        let mut c = CollisionWorld::default();
        let (mut x, mut y) = (-6.0f32, 0.0f32);
        for (long, slope) in face.into_iter().chain([(30.0, 10.0f32)]) {
            let (nx, ny) = (x + long * slope.to_radians().cos(), y + long * slope.to_radians().sin());
            let p = Vec3::new;
            let corners = [p(x, y, -20.0), p(nx, ny, -20.0), p(nx, ny, 20.0), p(x, y, 20.0)];
            c.push_cluster(&corners, None, None, &[[0, 2, 1], [0, 3, 2]], 0, 0);
            (x, y) = (nx, ny);
        }
        c.finish();
        let walk = Walk::new(&c, Vec3::Y * 0.5, Vec3::X, Vec3::X).expect("ground");
        let mut f = FootState { walk: Some(Walk { since: 60.0, stow: 1.0, ..walk }), ..FootState::default() };
        let mut still = 0;
        for _ in 0..120 {
            let was = f.walk.unwrap();
            let stick = towards(&f, Vec3::X);
            let w = run(&c, &mut f, FootPad { stick, ..FootPad::default() }, DT * 1.01);
            let way = (w.feet - was.feet).length() / DT;
            assert!(way < RUN_SPEED * 1.1, "no jerk up it: {way} {w:?}");
            still = if way < 0.5 { still + 1 } else { 0 };
            assert!(still < 8, "no stop on it: {w:?}");
        }
        assert!(f.walk.unwrap().feet.y > 5.5, "{:?}", f.walk);
    }

    #[test]
    fn nothing_of_a_slide_is_left_in_the_walk_after_it() {
        let (c, mut f) = on(40f32.to_radians());
        let n = f.walk.unwrap().normal;
        let down = Vec3::new(n.x, 0.0, n.z).normalize();
        for _ in 0..60 {
            let stick = towards(&f, down);
            run(&c, &mut f, FootPad { stick, sprint: true, ..FootPad::default() }, DT * 1.01);
        }
        assert!(f.walk.unwrap().gait.slide > 0.9);
        for _ in 0..120 {
            let stick = towards(&f, Vec3::Z) * 0.5;
            run(&c, &mut f, FootPad { stick, ..FootPad::default() }, DT * 1.01);
        }
        let w = f.walk.unwrap();
        assert!(!w.sliding && w.gait.slide == 0.0, "{w:?}");
    }

    #[test]
    fn rests_on_a_wall_goes_down_it_and_jumps_off() {
        let (c, mut f) = walled(8.0);
        let go = |f: &mut FootState, d: Vec3, n: usize| {
            let mut w = f.walk.unwrap();
            for _ in 0..n {
                let stick = towards(f, d);
                w = run(&c, f, FootPad { stick, ..FootPad::default() }, DT * 1.01);
            }
            w
        };
        let w = go(&mut f, Vec3::X, 90);
        assert!(w.wall.is_some() && w.feet.y > 2.0 && w.stow == 1.0, "{w:?}");
        assert!(passes(0.10, 0.12, REACH_AT) && passes(0.62, 0.60, REACH_AT) && !passes(0.2, 0.5, REACH_AT));
        let rest = go(&mut f, Vec3::ZERO, 30);
        assert!((rest.feet - w.feet).length() < 0.02 && rest.wall.is_some(), "{rest:?}");
        let side = go(&mut f, Vec3::Z, 30);
        assert!(side.feet.z - w.feet.z > 1.0 && (side.feet.y - w.feet.y).abs() < 0.05, "{side:?}");
        let mut down = f.clone();
        let w = go(&mut down, -Vec3::X, 120);
        assert!(w.wall.is_none() && w.grounded && w.feet.y.abs() < 0.01, "{w:?}");
        let w = run(&c, &mut f, FootPad { jump: true, ..FootPad::default() }, 0.2);
        assert!(w.wall.is_none() && !w.grounded && w.velocity.x < -2.0, "{w:?}");
        let w = run(&c, &mut f, FootPad::default(), 2.0);
        assert!(w.grounded && w.feet.y.abs() < 0.01, "{w:?}");
    }

    #[test]
    fn the_push_gets_a_run_up_to_speed_and_no_further() {
        let (_, mut f) = on(0.0);
        let mut w = f.walk.take().unwrap();
        w.velocity = Vec3::X * RUN_SPEED;
        f.step_on(w);
        let mut v = RUN_SPEED;
        let mut most = 0.0f32;
        for _ in 0..60 {
            let d = f.push(v, DT);
            (v, most) = (v + d, most.max(d / DT));
        }
        assert!((v - (RUN_SPEED * 1.35 + 1.5)).abs() < 0.2 && most < 12.0 && f.launch.is_none(), "{v} {most}");
        assert_eq!(f.push(1.0, DT), 0.0);
    }

    #[test]
    fn a_jump_keeps_the_speed_it_had() {
        let (c, mut f) = on(0.0);
        let ahead = FootPad { stick: Vec2::Y, sprint: true, ..FootPad::default() };
        run(&c, &mut f, ahead, 1.5);
        // (faster than any run, as off a slide; the sprint let go, the stick half way)
        f.walk.as_mut().unwrap().velocity = facing(f.walk.unwrap().yaw) * 18.0;
        let up = run(&c, &mut f, FootPad { jump: true, stick: Vec2::Y * 0.5, ..FootPad::default() }, 0.5);
        assert!(!up.grounded && up.speed() > 17.5, "{up:?}");
        let braked = run(&c, &mut f, FootPad { stick: -Vec2::Y, ..FootPad::default() }, 0.2);
        assert!(braked.speed() < up.speed() - 0.7, "{braked:?}");
    }

    #[test]
    fn boots_hold_on_the_snow() {
        let (c, mut f) = on(0.0);
        run(&c, &mut f, FootPad { stick: Vec2::Y, ..FootPad::default() }, 1.5);
        let from = f.walk.unwrap().feet;
        let w = run(&c, &mut f, FootPad::default(), 0.5);
        assert!(w.speed() < 0.05 && w.feet.distance(from) < 0.7, "{} {}", w.speed(), w.feet.distance(from));
    }

    #[test]
    fn a_snowball_hits_another_rider_before_the_ground() {
        let (c, mut f) = on(0.0);
        run(&c, &mut f, FootPad { throw: true, ..FootPad::default() }, 0.6);
        f.walk.as_mut().unwrap().camera.pitch = 0.0;
        run(&c, &mut f, FootPad { throw: true, ..FootPad::default() }, DT * 2.0);
        let w = f.walk.unwrap();
        let view = (w.camera.target - w.camera.eye).normalize();
        f.others = vec![w.camera.target + view * 12.0 - Vec3::Y * 0.2];
        let mut hits = 0;
        for _ in 0..40 {
            f.pad = FootPad::default();
            f.step(&c, 0.0, DT);
            hits += f.sounds.iter().filter(|s| **s == Sound::Hit).count();
            if let Some(b) = f.balls.iter().flatten().find(|b| b.burst.is_some()) {
                assert_eq!(b.on, Struck::Rider);
                assert!(b.position.distance(f.others[0]) < 1.0, "{b:?}");
            }
        }
        assert_eq!(hits, 1);
    }

    #[test]
    fn a_snowball_flies_and_bursts_once() {
        let (c, mut f) = on(0.0);
        let throw = FootPad { throw: true, ..FootPad::default() };
        let w = run(&c, &mut f, throw, 1.0);
        assert!(w.aims() && w.aim > 0.9 && f.balls.iter().flatten().count() == 0, "held while it is aimed: {w:?}");
        run(&c, &mut f, FootPad::default(), 0.2);
        assert_eq!(f.balls.iter().flatten().count(), 1, "one ball for one press");
        let mut bursts = 0;
        for _ in 0..120 {
            f.step(&c, 0.0, DT);
            bursts += f.sounds.iter().filter(|s| **s == Sound::Burst).count();
        }
        assert_eq!((bursts, f.balls.iter().flatten().count()), (1, 0));
    }
}
