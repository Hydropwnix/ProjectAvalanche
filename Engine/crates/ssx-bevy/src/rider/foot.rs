// PORT(choice): SSX 2012 never lets the rider off the board in a ride and has no pose for it; the poser is the
// contributor's (pull request #147), on the joints every disc rider's rig has (`Hips` … `Head`, the legs and arms).
// The idle clips are the disc's `neut_outro_sc01_snow_mac_p00` (from 1.2 s, 3.5 s) and `…_zoe_p00` (2.3 s).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::math::{Mat3, Mat4, Quat, Vec3};
use bevy::prelude::{debug, info, warn};
use ssx_assets::anim_db::AssetDb;
use ssx_assets::character::Srt;
use ssx_assets::rig_anim::{FPS, RIG_BUNDLE, RigClip, RigPose, float_dofs, has_bundle, load_clips_db};
use ssx_formats::crsf::SceneGraph;
use ssx_physics::foot::{self, CHANGE_TIME, FootState, MOUNT_TIME, TRAJ_HEIGHT, Walk};
use ssx_physics::rider::{RiderState, TRAJECTORY_HEIGHT_DOF};

use super::moves::{Moves, Pose, pump};

const ANKLE: f32 = 0.118;
const SPREAD: f32 = 0.045;
const WIDER: f32 = 0.04;
struct Source {
    bundle: &'static str,
    clip: &'static str,
    from: f32,
    seconds: f32,
}

const IDLE_MAN: usize = 0;
const IDLE_WOMAN: usize = 1;

const SOURCES: [Source; 2] = [
    Source { bundle: "mac.cba", clip: "neut_outro_sc01_snow_mac_p00", from: 1.2, seconds: 3.5 },
    Source { bundle: "zoe.cba", clip: "neut_outro_sc01_snow_zoe_p00", from: 0.0, seconds: 2.3 },
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    p: Vec3,
    q: Quat,
}

impl Place {
    const IDENTITY: Place = Place { p: Vec3::ZERO, q: Quat::IDENTITY };

    fn then(&self, local: &Place) -> Place {
        Place { p: self.p + self.q * local.p, q: (self.q * local.q).normalize() }
    }

    fn within(&self, world: &Place) -> Place {
        let i = self.q.inverse();
        Place { p: i * (world.p - self.p), q: (i * world.q).normalize() }
    }

    fn lerp(&self, to: &Place, t: f32) -> Place {
        Place { p: self.p.lerp(to.p, t), q: nlerp(self.q, to.q, t) }
    }
}

fn nlerp(a: Quat, b: Quat, t: f32) -> Quat {
    let b = if a.dot(b) < 0.0 { -b } else { b };
    a.lerp(b, t)
}

#[derive(Clone, Debug)]
struct Body {
    hips: Place,
    joints: Vec<Quat>,
}

impl Body {
    fn blend(&mut self, to: &Body, t: f32) {
        if t <= 0.0 {
            return;
        }
        self.hips = self.hips.lerp(&to.hips, t);
        for (a, b) in self.joints.iter_mut().zip(&to.joints) {
            *a = nlerp(*a, *b, t);
        }
    }
}

struct Clip {
    frames: Vec<Body>,
}

impl Clip {
    fn at(&self, u: f32) -> Body {
        let n = self.frames.len();
        let x = u.clamp(0.0, 1.0) * (n - 1) as f32;
        let i = (x as usize).min(n - 1);
        let mut b = self.frames[i].clone();
        b.blend(&self.frames[(i + 1).min(n - 1)], x - i as f32);
        b
    }
}

pub struct FootClips {
    joints: Vec<String>,
    clips: Vec<Clip>,
    moves: Moves,
    fingers: [[Option<usize>; 18]; 2],
}

type Fingers = [f32; 18];

const FINGERS: [&str; 18] = [
    "index_root",
    "index_mid",
    "index_tip",
    "middle_root",
    "middle_mid",
    "middle_tip",
    "ring_root",
    "ring_mid",
    "ring_tip",
    "pinky_root",
    "pinky_mid",
    "pinky_tip",
    "thumb_root_x",
    "thumb_root_y",
    "thumb_root_z",
    "thumb_mid",
    "thumb_tip",
    "hand_splay",
];
const GRIP_TOP: Fingers =
    [0.50, 0.50, 0.61, 0.48, 0.38, 0.50, 0.41, 0.40, 0.45, 0.30, 0.33, 0.50, 0.80, -0.07, -0.28, 0.09, 0.20, 0.0];
const LOOSE: Fingers =
    [0.21, 0.24, 0.22, 0.26, 0.29, 0.24, 0.30, 0.32, 0.28, 0.34, 0.36, 0.34, 0.30, -0.55, 0.05, 0.16, 0.12, 0.15];
const FIST: Fingers =
    [0.47, 0.60, 0.45, 0.52, 0.65, 0.45, 0.56, 0.70, 0.55, 0.62, 0.74, 0.70, -0.20, -0.59, 0.0, 0.20, 0.22, 0.10];
const FLAT: Fingers =
    [0.10, 0.16, 0.12, 0.10, 0.16, 0.12, 0.12, 0.18, 0.14, 0.14, 0.20, 0.16, 0.10, -0.60, 0.05, 0.10, 0.05, 0.60];
const BALL: Fingers =
    [0.51, 0.34, 0.21, 0.48, 0.36, 0.29, 0.46, 0.33, 0.25, 0.47, 0.29, 0.02, -0.80, -1.00, -0.05, 0.20, 0.13, -0.35];

fn bend(a: &Fingers, b: &Fingers, t: f32) -> Fingers {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t.clamp(0.0, 1.0))
}

fn is_under(rig: &SceneGraph, node: usize, over: usize) -> bool {
    let mut at = rig.nodes[node].parent;
    while let Some(p) = at {
        if p == over {
            return true;
        }
        at = rig.nodes[p].parent;
    }
    false
}

fn body_joints(rig: &SceneGraph) -> Option<Vec<usize>> {
    let (hips, head) = (rig.find("Hips")?, rig.find("Head")?);
    Some(
        (0..rig.nodes.len())
            .filter(|&i| {
                let n = rig.nodes[i].name.as_str();
                is_under(rig, i, hips)
                    && !is_under(rig, i, head)
                    && !n.starts_with("RM_")
                    && !n.contains("Wing")
                    && !n.contains("Aux")
                    && !n.contains("Effector")
            })
            .collect(),
    )
}

fn place(s: &Srt) -> Place {
    Place { p: Vec3::from_array(s.translation), q: Quat::from_array(s.rotation).normalize() }
}

fn world_of(rig: &SceneGraph, nodes: &[Srt], node: usize) -> Place {
    let mut out = place(&nodes[node]);
    let mut at = rig.nodes[node].parent;
    while let Some(p) = at {
        out = place(&nodes[p]).then(&out);
        at = rig.nodes[p].parent;
    }
    out
}

fn bake(rig: &SceneGraph, bind: &RigPose, joints: &[usize], clip: &RigClip, from: &Source) -> Option<Clip> {
    let find = |n: &str| rig.find(n);
    let hips = find("Hips")?;
    let (left, right) = (find("LeftFoot")?, find("RightFoot")?);
    let (arm_l, arm_r) = (find("LeftArm")?, find("RightArm")?);
    let n = ((from.seconds * FPS).round() as usize).max(2);
    struct Raw {
        hips: Place,
        low: f32,
        across: Vec3,
        joints: Vec<Quat>,
    }
    let raw: Vec<Raw> = (0..=n)
        .map(|k| {
            let mut pose = bind.clone();
            clip.sample_pose_into(from.from * FPS + k as f32, &mut pose);
            let at = |i: usize| world_of(rig, &pose.nodes, i);
            Raw {
                hips: at(hips),
                low: at(left).p.y.min(at(right).p.y),
                across: at(arm_l).p - at(arm_r).p,
                joints: joints.iter().map(|&j| place(&pose.nodes[j]).q).collect(),
            }
        })
        .collect();
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let ahead = flat(raw[0].across.cross(Vec3::Y)).try_normalize()?;
    let turn = Quat::from_rotation_y(ahead.x.atan2(ahead.z)).inverse();
    let ground = raw.iter().map(|r| r.low).fold(f32::MAX, f32::min) - ANKLE;
    let middle = raw.iter().map(|r| flat(r.hips.p)).sum::<Vec3>() / raw.len() as f32;
    let body = |r: &Raw| {
        let p = turn * (r.hips.p - middle - Vec3::Y * ground);
        Body { hips: Place { p, q: (turn * r.hips.q).normalize() }, joints: r.joints.clone() }
    };
    Some(Clip { frames: raw.iter().map(body).collect() })
}

impl FootClips {
    fn load(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> anyhow::Result<FootClips> {
        use anyhow::Context;
        let mut bundles = vec![RIG_BUNDLE];
        for s in &SOURCES {
            anyhow::ensure!(has_bundle(big_root, s.bundle), "the disc data has no {}", s.bundle);
            if !bundles.contains(&s.bundle) {
                bundles.push(s.bundle);
            }
        }
        let db = AssetDb::load(big_root, &bundles)?;
        let names = SOURCES
            .iter()
            .map(|s| {
                let a = db.by_name(&format!("{} Anim", s.clip)).or_else(|| db.by_name(s.clip));
                Ok((a.with_context(|| format!("no animation {} in {}", s.clip, s.bundle))?.guid, s.clip.to_string()))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let (clips, index, problems) = load_clips_db(&db, rig, &names)?;
        let joints = body_joints(rig).context("the rig has no hips or head")?;
        let clips = SOURCES
            .iter()
            .zip(&names)
            .map(|(s, (g, _))| {
                let c = index.get(g).with_context(|| format!("{}: {problems:?}", s.clip))?;
                bake(rig, bind, &joints, &clips[*c], s).with_context(|| format!("{}: nobody in it", s.clip))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let floats = float_dofs(big_root)?;
        let finger = |hand: &str, f: &str| floats.iter().position(|n| *n == format!("FingerPoser.{hand}_{f}"));
        Ok(FootClips {
            fingers: ["l", "r"].map(|hand| FINGERS.map(|f| finger(hand, f))),
            joints: joints.iter().map(|&j| rig.nodes[j].name.clone()).collect(),
            clips,
            moves: Moves::read().context("the movements' file is not whole")?,
        })
    }
}

type Loaded = Arc<OnceLock<Option<FootClips>>>;

const MAX_KEPT: usize = 8;

#[derive(PartialEq)]
struct Baked {
    big_root: PathBuf,
    nodes: Vec<(String, Option<usize>)>,
    bind: Vec<Srt>,
}

pub fn clips(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> Loaded {
    static KEPT: Mutex<Vec<(Baked, Loaded)>> = Mutex::new(Vec::new());
    let key = Baked {
        big_root: big_root.to_path_buf(),
        nodes: rig.nodes.iter().map(|n| (n.name.clone(), n.parent)).collect(),
        bind: bind.nodes.clone(),
    };
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, l)) = kept.iter().find(|(k, _)| *k == key) {
        return l.clone();
    }
    let loaded = Loaded::default();
    if kept.len() >= MAX_KEPT {
        kept.remove(0);
    }
    kept.push((key, loaded.clone()));
    let (to, root, rig, bind) = (loaded.clone(), big_root.to_path_buf(), rig.clone(), bind.clone());
    let read = move || {
        let t = std::time::Instant::now();
        let read = FootClips::load(&root, &rig, &bind);
        match &read {
            Ok(_) => info!("on foot: the clips read in {:.1} s", t.elapsed().as_secs_f32()),
            Err(e) => warn!("on foot: the clips were not read, the rider walks without them: {e:#}"),
        }
        let _ = to.set(read.ok());
    };
    if let Err(e) = std::thread::Builder::new().name("foot-clips".into()).spawn(read) {
        warn!("on foot: no thread to read the clips ({e}), the rider walks without them");
        let _ = loaded.set(None);
    }
    loaded
}

#[derive(Clone, Copy)]
struct Limb {
    root: usize,
    mid: usize,
    end: usize,
}

struct Limbs {
    legs: [Limb; 2],
    arms: [Limb; 2],
    spine: [usize; 4],
    trunk: f32,
}

impl Limbs {
    fn clear(&self, at: Vec3, around: f32) -> Vec3 {
        let least = (self.trunk + around) * (1.0 - (at.z / 0.30).powi(2)).max(0.0);
        let (x, least) = (at.x, least.max(0.05));
        Vec3::new(0.5 * (x + least + ((x - least).powi(2) + 0.0012).sqrt()), at.y, at.z)
    }

    fn shoulders(&self, rig: &SceneGraph) -> [usize; 2] {
        self.arms.map(|a| rig.nodes[a.root].parent.unwrap_or(a.root))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pack: f32,
    lean: f32,
    trunk: f32,
}

impl Default for Fit {
    fn default() -> Self {
        Fit { pack: 0.34, lean: 0.0, trunk: 0.22 }
    }
}

impl Fit {
    pub fn of(character: &ssx_assets::character::Character, rig: &SceneGraph, bind: &[Srt]) -> Fit {
        let rest: Vec<Place> = bind.iter().map(place).collect();
        let (Some(hips), Some(chest)) = (rig.find("Hips"), rig.find("Spine3")) else { return Fit::default() };
        let fig = Figure { rig, local: rest.clone(), rest: &rest, hips, fingers: [LOOSE; 2] };
        let middle = fig.rest_at(chest).p;
        let length = SLUNG.normalize();
        let across = Vec3::new(-length.y, length.x, 0.0);
        let mut outline: Vec<(f32, f32)> = Vec::new();
        let (mut trunk, mut base) = (0.0f32, f32::MAX);
        for p in &character.parts {
            let board = p.slot == "snowboard";
            if ["head", "hair", "eyes", "goggles", "headlamp"].contains(&p.slot.as_str()) {
                continue;
            }
            let joints: Vec<(Place, Mat4, bool)> = (p.skin.palette.iter())
                .map(|j| {
                    let node = rig.find(&j.name).unwrap_or(hips);
                    let at = if board { Place::IDENTITY } else { fig.rest_at(node) };
                    (
                        at,
                        Mat4::from_cols_array_2d(&j.inverse_bind),
                        ["Spine", "Hips", "Pack"].iter().any(|n| j.name.contains(n)),
                    )
                })
                .collect();
            for ((v, js), ws) in p.mesh.positions.iter().zip(&p.skin.joints).zip(&p.skin.weights) {
                let (mut at, mut body) = (Vec3::ZERO, 0.0);
                for (j, w) in js.iter().zip(ws).filter(|(_, w)| **w > 0.0) {
                    let Some((place, inverse, of_body)) = joints.get(*j as usize) else { continue };
                    at += (place.p + place.q * inverse.transform_point3(Vec3::from_array(*v))) * *w;
                    body += if *of_body { *w } else { 0.0 };
                }
                if board {
                    if at.z.abs() < 0.45 {
                        base = base.min(at.x);
                    }
                } else if body > 0.7 {
                    if (1.0..1.36).contains(&at.y) && p.slot != "thermal" {
                        trunk = trunk.max(at.x.abs());
                    }
                    let d = at - middle;
                    if d.dot(across).abs() < 0.16 && at.y > 1.05 {
                        outline.push((-d.dot(length), -d.z));
                    }
                }
            }
        }
        let Some(far) = outline.iter().map(|p| p.1).reduce(f32::max) else { return Fit::default() };
        let top: Vec<f32> = outline.iter().filter(|p| p.1 > 0.8 * far).map(|p| p.0).collect();
        let centre = top.iter().sum::<f32>() / top.len().max(1) as f32;
        let over = |lean: f32| {
            let least = outline.iter().map(|(s, d)| d - lean * (s - centre)).fold(0.0, f32::max);
            (least, lean)
        };
        let best = (-9..=6).map(|k| over(k as f32 * 0.01)).min_by(|a, b| a.0.total_cmp(&b.0));
        let (depth, lean) = best.unwrap_or((far, 0.0));
        let base = if base < f32::MAX { -base } else { 0.0 };
        let fit = Fit { pack: depth - lean * centre + base - 0.004, lean, trunk: trunk.clamp(0.15, 0.28) };
        debug!("on foot: {}'s fit {fit:.3?} (board's base {base:.3}, pack {far:.3} at {centre:.2})", character.name);
        fit
    }
}

pub struct FootPoser {
    clips: Loaded,
    fit: Fit,
    map: Option<Vec<usize>>,
    rest: Vec<Place>,
    tail_ahead: bool,
    flow: Flow,
}

fn breaks(a: &Walk, b: &Walk) -> bool {
    let stands = |w: &Walk| w.velocity.length() < 0.3;
    (a.grounded, a.sliding, a.left_leads) != (b.grounded, b.sliding, b.left_leads)
        || (a.roll.is_some(), a.wall.is_some(), a.mantle.is_some())
            != (b.roll.is_some(), b.wall.is_some(), b.mantle.is_some())
        || stands(a) != stands(b)
}

fn between(a: &Walk, b: &Walk, t: f32) -> Walk {
    let mix = |a: f32, b: f32| if a == b { b } else { a + (b - a) * t };
    let round = |a: f32, b: f32, whole: f32| a + ((b - a + 0.5 * whole).rem_euclid(whole) - 0.5 * whole) * t;
    let moment = |a: Option<f32>, b: Option<f32>| match (a, b) {
        (Some(a), Some(b)) => Some(mix(a, b)),
        (_, b) => b,
    };
    let gait = foot::Gait {
        moving: mix(a.gait.moving, b.gait.moving),
        run: mix(a.gait.run, b.gait.run),
        climb: mix(a.gait.climb, b.gait.climb),
        slide: mix(a.gait.slide, b.gait.slide),
        air: mix(a.gait.air, b.gait.air),
    };
    Walk {
        feet: a.feet.lerp(b.feet, t),
        velocity: a.velocity.lerp(b.velocity, t),
        yaw: round(a.yaw, b.yaw, 2.0 * PI),
        air_time: mix(a.air_time, b.air_time),
        normal: a.normal.lerp(b.normal, t).normalize_or(b.normal),
        bumps: [mix(a.bumps[0], b.bumps[0]), mix(a.bumps[1], b.bumps[1])],
        phase: round(a.phase, b.phase, 1.0).rem_euclid(1.0),
        stride: mix(a.stride, b.stride),
        hold: mix(a.hold, b.hold),
        strafe: round(a.strafe, b.strafe, 2.0 * PI),
        gait,
        bank: mix(a.bank, b.bank),
        throw: moment(a.throw, b.throw),
        aim: mix(a.aim, b.aim),
        since: mix(a.since, b.since),
        clock: mix(a.clock, b.clock),
        landed: mix(a.landed, b.landed),
        roll: moment(a.roll, b.roll),
        wall: a.wall.zip(b.wall).map(|(a, b)| a.lerp(b, t).normalize_or(b)).or(b.wall),
        mantle: a.mantle.zip(b.mantle).map(|(a, b)| (mix(a.0, b.0), b.1, b.2)).or(b.mantle),
        stow: mix(a.stow, b.stow),
        climbed: mix(a.climbed, b.climbed),
        axes: mix(a.axes, b.axes),
        folded: mix(a.folded, b.folded),
        ..*b
    }
}

#[derive(Clone, Copy, Default)]
struct Left {
    was: Vec3,
    now: Vec3,
    speed: Vec3,
}

impl Left {
    fn fade(&mut self, rate: f32) {
        let push = (self.speed + self.now * rate) * STEP;
        let less = (-rate * STEP).exp();
        self.was = self.now;
        (self.now, self.speed) = ((self.now + push) * less, (self.speed - push * rate) * less);
    }

    fn take(&mut self, jerk: Vec3) {
        self.now -= jerk;
        self.speed -= jerk / STEP;
    }
}

const STEP: f32 = 1.0 / ssx_physics::SIM_HZ;

#[derive(Default)]
struct Flow {
    walks: [Option<Walk>; 2],
    joints: [Vec<Place>; 2],
    turns: Vec<Left>,
    hips: Left,
    open: u8,
}

impl Flow {
    fn stop(&mut self) {
        self.walks = [None; 2];
    }

    fn step(&mut self, w: &Walk, fig: &Figure, legs: &[usize]) {
        let mut joints = fig.local.clone();
        joints[fig.hips].q = w.orientation() * joints[fig.hips].q;
        let [older, last] = self.walks;
        if last.is_none_or(|l| w.since <= l.since) || self.turns.len() != joints.len() {
            self.turns = vec![Left::default(); joints.len()];
            (self.hips, self.open) = (Left::default(), 0);
            self.walks = [None, Some(*w)];
            self.joints = [Vec::new(), joints];
            return;
        }
        self.open = if last.is_some_and(|l| breaks(&l, w)) { 3 } else { self.open.saturating_sub(1) };
        self.hips.fade(FADE_LEGS);
        for (j, t) in self.turns.iter_mut().enumerate() {
            t.fade(if legs.contains(&j) { FADE_LEGS } else { FADE });
        }
        if self.open > 0 && older.is_some() {
            let way = |to: Quat, from: Quat| {
                let q = to * from.inverse();
                (if q.w < 0.0 { -q } else { q }).to_scaled_axis()
            };
            let [a, b] = &self.joints;
            for (j, t) in self.turns.iter_mut().enumerate() {
                t.take(way(joints[j].q, b[j].q) - way(b[j].q, a[j].q));
            }
            let h = fig.hips;
            self.hips.take(joints[h].p - 2.0 * b[h].p + a[h].p);
        }
        self.joints = [std::mem::take(&mut self.joints[1]), joints];
        self.walks = [last, Some(*w)];
    }

    fn put(&self, w: &Walk, fig: &mut Figure, t: f32) {
        for (j, (l, left)) in fig.local.iter_mut().zip(&self.turns).enumerate() {
            let by = left.was.lerp(left.now, t);
            if by.length_squared() > 1e-8 {
                let by = if j == fig.hips { w.orientation().inverse() * by } else { by };
                l.q = (Quat::from_scaled_axis(by) * l.q).normalize();
            }
        }
        fig.local[fig.hips].p += self.hips.was.lerp(self.hips.now, t);
    }

    fn rests(&self) -> bool {
        self.turns.iter().chain([&self.hips]).all(|l| l.was.length_squared() + l.now.length_squared() < 1e-7)
    }
}

const FADE: f32 = 17.0;
const FADE_LEGS: f32 = 26.0;

struct Figure<'a> {
    rig: &'a SceneGraph,
    local: Vec<Place>,
    rest: &'a [Place],
    hips: usize,
    fingers: [Fingers; 2],
}

impl Figure<'_> {
    fn mix(&mut self, before: &[Place], t: f32) {
        for (now, was) in self.local.iter_mut().zip(before) {
            *now = was.lerp(now, t);
            now.q = now.q.normalize();
        }
    }

    fn arm_to(&mut self, l: Limb, to: Vec3, pole: Vec3, weight: f32) {
        if weight <= 0.0 {
            return;
        }
        let joints = [l.root, l.mid, l.end];
        let before = joints.map(|j| self.local[j].q);
        for j in joints {
            self.local[j].q = self.rest[j].q;
        }
        self.reach(l, to, pole);
        for (j, q) in joints.into_iter().zip(before) {
            self.local[j].q = nlerp(q, self.local[j].q, weight.min(1.0)).normalize();
        }
    }

    fn rest_at(&self, node: usize) -> Place {
        let mut out = self.rest[node];
        let mut i = node;
        while i != self.hips {
            let Some(p) = self.rig.nodes[i].parent else { break };
            out = self.rest[p].then(&out);
            i = p;
        }
        out
    }

    fn at(&self, node: usize) -> Place {
        let mut out = self.local[node];
        let mut i = node;
        while i != self.hips {
            let Some(p) = self.rig.nodes[i].parent else { break };
            out = self.local[p].then(&out);
            i = p;
        }
        out
    }

    fn turn(&mut self, node: usize, by: Quat) {
        let up = self.rig.nodes[node].parent.map_or(Place::IDENTITY, |p| self.at(p));
        let q = up.q * self.local[node].q;
        self.local[node].q = (up.q.inverse() * by * q).normalize();
    }

    fn set_rotation(&mut self, node: usize, q: Quat) {
        let up = self.rig.nodes[node].parent.map_or(Place::IDENTITY, |p| self.at(p));
        self.local[node].q = (up.q.inverse() * q).normalize();
    }

    fn reach(&mut self, l: Limb, to: Vec3, pole: Vec3) {
        let (a, b, c) = (self.at(l.root).p, self.at(l.mid).p, self.at(l.end).p);
        let (ab, bc) = ((b - a).length(), (c - b).length());
        let d = (to - a).length().clamp((ab - bc).abs() + 0.02, (ab + bc) * 0.995);
        let axis = (b - a).cross(c - b);
        let ahead = if pole == Vec3::ZERO { Vec3::Z } else { pole };
        let axis = if axis.length() > 0.02 * ab * bc { axis } else { ahead.cross(c - a) };
        let Some(axis) = axis.try_normalize() else { return };
        let bend = |d: f32| ((ab * ab + bc * bc - d * d) / (2.0 * ab * bc)).clamp(-1.0, 1.0).acos();
        let now = (c - a).length();
        self.turn(l.mid, Quat::from_axis_angle(axis, bend(now) - bend(d)));
        let c = self.at(l.end).p;
        if let (Some(u), Some(v)) = ((c - a).try_normalize(), (to - a).try_normalize()) {
            self.turn(l.root, Quat::from_rotation_arc(u, v));
        }
        let (b, along) = (self.at(l.mid).p, (to - a).normalize_or(Vec3::Y));
        let off = |v: Vec3| (v - along * v.dot(along)).try_normalize();
        if pole != Vec3::ZERO
            && let (Some(u), Some(v)) = (off(b - a), off(pole))
        {
            self.turn(l.root, Quat::from_axis_angle(along, along.dot(u.cross(v)).atan2(u.dot(v))));
        }
    }
}

impl Figure<'_> {
    fn wear(&mut self, pose: &Pose, l: &Limbs, feet: &mut [Place; 2], weight: f32) {
        let before = self.local.clone();
        for j in l.spine.iter().chain(&l.shoulders(self.rig)) {
            self.local[*j].q = self.rest[*j].q;
        }
        let joint = |k: usize| self.rest_at(l.legs[k].root).p;
        let middle = (joint(0) + joint(1)) * 0.5 - self.rest[self.hips].p;
        self.local[self.hips] =
            Place { p: pose.hips - pose.pelvis * middle, q: (pose.pelvis * self.rest[self.hips].q).normalize() };
        for (k, s) in l.spine.iter().enumerate() {
            let q = pose.pelvis.slerp(pose.chest, (k + 1) as f32 / 4.0) * self.rest_at(*s).q;
            self.set_rotation(*s, q);
        }
        for (k, s) in pose.sides.iter().enumerate() {
            let side = if k == 0 { 1.0 } else { -1.0 };
            let turned = Quat::from_rotation_y(side * s.out) * Quat::from_rotation_x(s.pitch);
            let foot = Place { p: s.foot, q: (turned * self.rest_at(l.legs[k].end).q).normalize() };
            let leg = l.legs[k];
            for j in [leg.root, leg.mid, leg.end] {
                self.local[j].q = self.rest[j].q;
            }
            let along = (s.foot - self.at(leg.root).p).normalize_or(Vec3::NEG_Y);
            let knee = s.knee - along * s.knee.dot(along) + pose.pelvis * Vec3::Z * 0.10;
            self.reach(leg, s.foot, knee);
            self.set_rotation(leg.end, foot.q);
            feet[k] = feet[k].lerp(&foot, weight);
            feet[k].q = feet[k].q.normalize();

            let arm = l.arms[k];
            let length = |a: usize, b: usize| (self.at(a).p - self.at(b).p).length();
            let (upper, fore) = (length(arm.root, arm.mid), length(arm.mid, arm.end));
            let shoulder = self.at(arm.root).p;
            let from = pose.chest.inverse() * (shoulder - self.at(l.spine[3]).p);
            let out = |v: Vec3, around: f32| {
                let own = Vec3::new(side, 1.0, 1.0);
                l.clear((from + v) * own, around) * own - from
            };
            let elbow = out(s.elbow * upper, 0.055).normalize_or(Vec3::NEG_Y) * upper;
            let hand = elbow + s.hand * fore;
            let hand = elbow + (out(hand, 0.06) - elbow).normalize_or(Vec3::NEG_Y) * fore;
            let (elbow, hand) = (pose.chest * elbow, pose.chest * hand);
            for j in [arm.root, arm.mid, arm.end] {
                self.local[j].q = self.rest[j].q;
            }
            let along = hand.normalize_or(Vec3::NEG_Y);
            let pole = elbow - along * elbow.dot(along) + pose.chest * Vec3::new(side * 0.02, 0.0, -0.03);
            self.reach(arm, shoulder + hand, pole);
        }
        self.mix(&before, weight);
    }
}

fn leg_of(rig: &SceneGraph, side: &str) -> Option<Limb> {
    let find = |n: &str| rig.find(&format!("{side}{n}"));
    Some(Limb { root: find("UpLeg")?, mid: find("Leg")?, end: find("Foot")? })
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl FootPoser {
    pub fn new(big_root: &Path, rig: &SceneGraph, bind: &RigPose, fit: Fit) -> Self {
        Self {
            fit,
            clips: clips(big_root, rig, bind),
            map: None,
            rest: bind.nodes.iter().map(place).collect(),
            tail_ahead: false,
            flow: Flow::default(),
        }
    }

    pub fn apply(&mut self, s: &RiderState, rig: &SceneGraph, pose: &mut RigPose) -> bool {
        let Some(foot) = s.foot.as_deref() else { return false };
        self.place(s, foot, rig, pose, None)
    }

    pub fn apply_between(&mut self, s: &RiderState, rig: &SceneGraph, pose: &mut RigPose, t: f32) -> bool {
        let Some(foot) = s.foot.as_deref() else { return false };
        let [Some(a), Some(b)] = self.flow.walks else { return false };
        let whole = |w: &Walk| w.since >= CHANGE_TIME;
        if foot.walk != Some(b) || foot.flight > 0.0 || !whole(&a) || breaks(&a, &b) {
            return false;
        }
        self.place(s, foot, rig, pose, Some((&between(&a, &b, t), t)))
    }

    fn place(
        &mut self,
        s: &RiderState,
        foot: &FootState,
        rig: &SceneGraph,
        pose: &mut RigPose,
        drawn: Option<(&Walk, f32)>,
    ) -> bool {
        let flying = foot.flying.is_some();
        if foot.walk.is_none() {
            self.flow.stop();
        }
        let (walk, weight, mounting) = match (&foot.walk, &foot.flying, &foot.left) {
            (Some(w), ..) => {
                (drawn.map_or(w, |(w, _)| w), smooth(w.since / CHANGE_TIME).min(1.0 - smooth(foot.flight)), None)
            }
            (None, Some(f), _) => (f, 1.0 - smooth(foot.flight), None),
            (None, None, Some(l)) => {
                (l, 1.0 - smooth((l.since - 0.20) / (MOUNT_TIME - 0.24)), Some(l.since / MOUNT_TIME))
            }
            (None, None, None) => return false,
        };
        let Some(Some(clips)) = self.clips.get() else { return false };
        let map = self.map.get_or_insert_with(|| {
            let index: HashMap<&str, usize> = rig.nodes.iter().enumerate().map(|(i, n)| (n.name.as_str(), i)).collect();
            clips.joints.iter().map(|j| index.get(j.as_str()).copied().unwrap_or(usize::MAX)).collect()
        });
        let Some((mut fig, mut board)) =
            figure(clips, map, (rig, &self.rest, &self.fit), walk, foot.woman, &Pick::of(walk, mounting))
        else {
            return false;
        };
        let find = |n: &str| rig.find(n);
        if foot.walk.is_some()
            && let (Some(chest), Some(l), Some(r)) = (find("Spine3"), leg_of(rig, "Left"), leg_of(rig, "Right"))
        {
            if drawn.is_none() {
                self.flow.step(walk, &fig, &[l.root, l.mid, l.end, r.root, r.mid, r.end]);
            }
            if !self.flow.rests() {
                let own = trunk(&fig, chest);
                self.flow.put(walk, &mut fig, drawn.map_or(1.0, |(_, t)| t));
                if walk.grounded && walk.roll.is_none() {
                    let ahead = foot::facing(walk.yaw);
                    let n = Vec3::new(walk.normal.dot(Vec3::Y.cross(ahead)), walk.normal.y, walk.normal.dot(ahead));
                    for leg in [l, r] {
                        let foot = fig.at(leg.end);
                        let under = ANKLE * 0.9 * n.y - foot.p.dot(n) + walk.curve(foot.p.z).0 * n.y;
                        if under > 0.0 {
                            fig.reach(leg, foot.p + Vec3::Y * (under / n.y.max(0.3)), Vec3::ZERO);
                            fig.set_rotation(leg.end, foot.q);
                        }
                    }
                }
                let moved = trunk(&fig, chest).then(&own.within(&board));
                board = board.lerp(&moved, smooth(walk.stow));
                board.q = board.q.normalize();
            }
        }
        let side = Quat::from_rotation_y(-FRAC_PI_2);
        let (turn, height) = if mounting.is_some() || flying {
            let (now, height) = if s.graph.driven {
                (s.graph.traj_rotation, s.graph.traj_height_dof)
            } else {
                (s.traj_orientation * side, TRAJECTORY_HEIGHT_DOF)
            };
            (now.inverse() * walk.orientation() * side, height)
        } else {
            (Quat::IDENTITY, TRAJ_HEIGHT)
        };
        let half = turn * Quat::from_rotation_y(PI);
        let out = |p: &Place| Place { p: half * p.p - Vec3::Y * height, q: (half * p.q).normalize() };
        let node = rig.find("Board");
        let ridden = node.and_then(|b| pose.nodes.get(b)).map(|n| {
            let n = place(n);
            Place { p: half.inverse() * (n.p + Vec3::Y * height), q: (half.inverse() * n.q).normalize() }
        });
        if let (Some(r), true) = (&ridden, mounting.is_none() && !flying && walk.since < 0.2) {
            self.tail_ahead = (r.q * Vec3::Z).z < 0.0;
        }
        let over = if self.tail_ahead { Quat::from_rotation_x(PI) } else { Quat::IDENTITY };
        let mut board = Place { p: board.p, q: board.q * over };
        match (mounting, ridden) {
            (Some(t), Some(r)) => {
                if walk.grounded {
                    let n = (walk.orientation() * side).inverse() * walk.normal;
                    let up = n * ((r.p - Vec3::Y * 0.02).dot(n).clamp(0.0, 0.35) * smooth(t / 0.16));
                    fig.local[fig.hips].p += up;
                    board.p += up;
                }
                let down = smooth((t - 0.20) / 0.38);
                board = board.lerp(&r, down);
                board.p += Vec3::new(0.14, 0.0, 0.05) * (down * PI).sin();
                let find = |n: &str| rig.find(n);
                if let (Some(root), Some(mid), Some(end)) = (find("LeftArm"), find("LeftForeArm"), find("LeftHand")) {
                    let hold = smooth((t - 0.18) / 0.14) * (1.0 - smooth((t - 0.36) / 0.18));
                    let hand = Place { p: board.p, q: board.q * over }.then(&TOP_HAND);
                    hold_board(&mut fig, Limb { root, mid, end }, &hand, Vec3::new(0.9, 0.0, -0.4), hold);
                    fig.fingers[0] = bend(&fig.fingers[0], &GRIP_TOP, hold * hold);
                }
            }
            (None, Some(r)) if !flying => board = r.lerp(&board, smooth(walk.since / 0.12)),
            _ => {}
        }
        let legs: Vec<(Limb, Place)> = ["Left", "Right"]
            .iter()
            .filter_map(|side| {
                let leg = leg_of(rig, side)?;
                mounting.is_some().then(|| (leg, world_of(rig, &pose.nodes, leg.end)))
            })
            .collect();
        if foot.flight > 0.0 && !flying && mounting.is_none() {
            let turned = side.inverse() * Quat::IDENTITY.slerp(walk.tilt, foot.flight) * side;
            if let Some(n) = pose.nodes.get_mut(fig.hips) {
                let h = place(n);
                (n.translation, n.rotation) = ((turned * h.p).to_array(), (turned * h.q).normalize().to_array());
            }
        }
        let mut set = |node: usize, to: Place, weight: f32, moved: bool| {
            let Some(n) = pose.nodes.get_mut(node) else { return };
            let from = place(n);
            n.rotation = from.q.slerp(to.q, weight).normalize().to_array();
            if moved {
                n.translation = from.p.lerp(to.p, weight).to_array();
            }
        };
        set(fig.hips, out(&fig.local[fig.hips]), weight, true);
        for &j in map.iter().filter(|&&j| j != usize::MAX) {
            set(j, fig.local[j], weight, false);
        }
        if let Some(b) = node {
            set(b, out(&board), 1.0, true);
        }
        if let (Some(b), Some(chest), true) = (node, rig.find("Spine3"), weight < 1.0 && (flying || walk.stow >= 1.0))
            && mounting.is_none()
        {
            let local = pose.nodes.iter().map(place).collect();
            let drawn = Figure { rig, local, rest: &self.rest, hips: fig.hips, fingers: fig.fingers };
            let mut on_back = trunk(&drawn, chest).then(&slung(&self.fit));
            on_back.q *= over;
            if let Some(n) = pose.nodes.get_mut(b) {
                (n.translation, n.rotation) = (on_back.p.to_array(), on_back.q.normalize().to_array());
            }
        }
        if let Some(t) = mounting {
            let root = rig.nodes[fig.hips].parent.map_or(Place::IDENTITY, |p| world_of(rig, &pose.nodes, p));
            let local = pose.nodes.iter().map(place).collect();
            let mut both = Figure { rig, local, rest: &self.rest, hips: fig.hips, fingers: fig.fingers };
            let onto = smooth((t - 0.26) / 0.34);
            for (leg, ridden) in legs {
                let to = out(&fig.at(leg.end)).lerp(&root.within(&ridden), onto);
                both.reach(leg, to.p, Vec3::ZERO);
                both.set_rotation(leg.end, to.q.normalize());
                for j in [leg.root, leg.mid, leg.end] {
                    pose.nodes[j].rotation = both.local[j].q.to_array();
                }
            }
        }
        for (slots, bent) in clips.fingers.iter().zip(&fig.fingers) {
            for (slot, to) in slots.iter().zip(bent) {
                if let Some(v) = slot.and_then(|k| pose.floats.get_mut(k)) {
                    *v += (to - *v) * weight;
                }
            }
        }
        for side in ["Left", "Right"] {
            let (Some(e), Some(f)) = (rig.find(&format!("{side}AnkleEffectorAux")), rig.find(&format!("{side}Foot")))
            else {
                continue;
            };
            let foot = world_of(rig, &pose.nodes, f);
            let up = rig.nodes[e].parent.map_or(Place::IDENTITY, |p| world_of(rig, &pose.nodes, p));
            let l = up.within(&foot);
            (pose.nodes[e].translation, pose.nodes[e].rotation) = (l.p.to_array(), l.q.to_array());
        }
        true
    }
}

fn figure<'a>(
    clips: &FootClips,
    map: &[usize],
    (rig, rest, fit): (&'a SceneGraph, &'a [Place], &Fit),
    w: &Walk,
    woman: bool,
    u: &Pick,
) -> Option<(Figure<'a>, Place)> {
    let g = w.gait;
    let clip = |k: usize| &clips.clips[k];
    let there_and_back = |seconds: f32| 0.5 - 0.5 * (w.clock * std::f32::consts::PI / seconds).cos();
    let (idle, len) = if woman { (IDLE_WOMAN, 2.3) } else { (IDLE_MAN, 3.5) };
    let body = clip(idle).at(there_and_back(len));

    let find = |n: &str| rig.find(n);
    let hips = find("Hips")?;
    let limb = |a: &str, b: &str, c: &str| Some(Limb { root: find(a)?, mid: find(b)?, end: find(c)? });
    let legs = [limb("LeftUpLeg", "LeftLeg", "LeftFoot")?, limb("RightUpLeg", "RightLeg", "RightFoot")?];
    let arms = [limb("LeftArm", "LeftForeArm", "LeftHand")?, limb("RightArm", "RightForeArm", "RightHand")?];
    let spine = [find("Spine")?, find("Spine1")?, find("Spine2")?, find("Spine3")?];
    let mut fig = Figure { rig, local: rest.to_vec(), rest, hips, fingers: [LOOSE; 2] };
    fig.local[hips] = body.hips;
    for (&j, q) in map.iter().zip(&body.joints) {
        if j != usize::MAX {
            fig.local[j].q = *q;
        }
    }

    let limbs = Limbs { legs, arms, spine, trunk: fit.trunk };
    let mut feet = legs.map(|l| fig.at(l.end));
    let stepping = g.moving * (1.0 - g.slide) * (1.0 - g.climb);
    if stepping > 0.0 {
        let mut stride = clips.moves.stride(woman, g.run, w.phase, w.stride);
        pump(&mut stride, w.phase, smooth((w.speed() - 4.0) / 5.0), g.run);
        fig.wear(&stride, &limbs, &mut feet, stepping);
        if w.strafe.abs() > 1e-3 {
            let (way, half) = (Quat::from_rotation_y(w.strafe * stepping), 0.5 * w.strafe * stepping);
            for f in &mut feet {
                f.p = way * f.p;
                f.q = (Quat::from_rotation_y(half) * f.q).normalize();
            }
            fig.turn(hips, Quat::from_rotation_y(half));
            for s in spine {
                fig.turn(s, Quat::from_rotation_y(-half / 4.0));
            }
        }
    }
    let straight = g.slide.max(g.climb);
    for s in spine {
        fig.local[s].q = nlerp(fig.local[s].q, rest[s].q, straight).normalize();
    }
    if g.slide > 0.0 {
        let before = fig.local.clone();
        skid(&mut fig, &legs, &spine, w);
        for (f, l) in feet.iter_mut().zip(&legs) {
            *f = f.lerp(&fig.at(l.end), smooth(g.slide));
        }
        fig.mix(&before, smooth(g.slide));
    }

    let ahead = foot::facing(w.yaw);
    let left = Vec3::Y.cross(ahead);
    let n = w.normal;
    let rise = |d: Vec3| -(n.x * d.x + n.z * d.z) / n.y.max(0.25);
    let on_ground = 1.0 - g.air;
    let bound = |v: f32| v.clamp(-1.8, 1.8) * on_ground;
    let (up, side) = (bound(rise(ahead)), bound(rise(left)));
    let face = Vec3::new(n.dot(left), n.y, n.dot(ahead));
    let (pitch, roll) = (up.atan(), side.atan());
    let ground = |p: Vec3| p.z * up + p.x * side + w.curve(p.z).0 * on_ground;

    let still = (1.0 - g.moving) * (1.0 - g.slide) * (1.0 - g.climb) * on_ground;
    let apart = 0.17 - 0.07 * side.abs().min(1.0);
    for (k, (f, side)) in feet.iter_mut().zip([1.0f32, -1.0]).enumerate() {
        let toes_out = Quat::from_rotation_y(side * 0.22);
        let stand =
            Place { p: Vec3::new(side * apart, ANKLE, side * 0.04 - 0.03), q: toes_out * fig.rest_at(legs[k].end).q };
        *f = f.lerp(&stand, still);
    }
    let h = fig.local[hips].p;
    fig.local[hips].p =
        h.lerp(Vec3::new(h.x.clamp(-0.06, 0.06), h.y.clamp(0.965, 0.98), h.z.clamp(-0.05, 0.05)), still);
    let stepped = lying(w).p.x;
    let to_board = Quat::from_rotation_y(0.95 * u.crouch);
    for (f, step) in feet.iter_mut().zip(u.steps) {
        if step < 1.0 {
            f.p.x += stepped - foot::ASIDE * step;
            f.p.y += 0.13 * (step * PI).sin();
        }
        let q = Quat::from_rotation_y(0.6 * u.crouch);
        f.p = q * f.p;
        f.q = q * f.q;
    }
    if u.crouch > 0.0 {
        let h = &mut fig.local[hips];
        h.p = h.p.lerp(Vec3::new(-0.20, 0.58, -0.12), u.crouch);
        h.q = (to_board * h.q).normalize();
    }
    if g.air > 0.0 {
        let t = ((foot::JUMP_SPEED - w.velocity.y) / (2.0 * foot::JUMP_SPEED)).clamp(0.0, 1.0);
        let long = smooth((w.air_time - 0.95) / 0.4) * smooth((-w.velocity.y - 4.6) / 2.0);
        let t = t + (0.70 + 0.12 * (w.clock * 7.0).sin() - t) * long;
        let pose = clips.moves.jump(g.moving * (0.25 + 0.75 * g.run), t);
        let pose = if w.left_leads { pose.mirrored() } else { pose };
        fig.wear(&pose, &limbs, &mut feet, smooth(g.air));
    }
    let hop = (u.hop * PI).sin() * if w.grounded { 1.0 } else { 0.35 };
    for f in &mut feet {
        f.p.y += 0.24 * hop;
    }
    fig.local[hips].p.y += 0.13 * hop;
    let back = 0.40 * g.moving * smooth((u.hop - 0.35) / 0.55);
    fig.local[hips].p.z -= back;
    for f in &mut feet {
        f.p.z -= back;
    }
    let landing = Landing::of(w);
    let pack = fit.pack;
    if landing.knees > 0.0 {
        fig.local[hips].p += Vec3::new(0.0, -landing.knees, -0.35 * landing.knees);
        feet[0].p.x += 0.10 * landing.knees;
        feet[1].p.x -= 0.10 * landing.knees;
    }
    let across = side.abs().min(1.0) * g.moving * (1.0 - g.slide) * (1.0 - g.climb) * on_ground;
    let wider = WIDER * stepping * on_ground + SPREAD * across;
    for (f, own) in feet.iter_mut().zip([1.0f32, -1.0]) {
        f.p.x += own * wider * w.strafe.cos();
    }
    let edge = 0.45 * across;
    let lies = |f: &Place| {
        let up = up + w.curve(f.p.z).1 * on_ground;
        Quat::from_rotation_arc(Vec3::Y, Vec3::new(-side * (1.0 - edge), 1.0, -up).normalize())
    };
    let tilts = feet.map(|f| lies(&f));
    for (f, tilt) in feet.iter_mut().zip(tilts) {
        let lifted = ((f.p.y - ANKLE - 0.06) / 0.25).clamp(0.0, 1.0);
        let upper = ground(f.p).max(0.0) * g.moving * on_ground;
        f.p.y -= (f.p.y - ANKLE).max(0.0) * (upper * 3.2).min(0.8);
        f.p.y += ground(f.p);
        f.q = Quat::IDENTITY.slerp(tilt, (1.0 - 0.7 * lifted) * on_ground) * f.q;
    }
    if u.hop > 0.0 && w.grounded {
        let snow = |p: Vec3| ANKLE + 0.04 * hop + ground(p);
        let mut lift = 0.0f32;
        for f in &mut feet {
            let by = (snow(f.p) - f.p.y).max(0.0);
            f.p.y += by;
            lift = lift.max(by);
        }
        fig.local[hips].p.y += 0.5 * lift;
    }
    let bent = (0.03 * up.abs().min(0.8) + 0.07 * (-up).clamp(0.0, 0.8)) * g.moving;
    let ahead_of = if up > 0.0 { -0.22 * up.min(0.9) } else { 0.10 * up.max(-0.6) } * g.moving * (1.0 - g.slide);
    fig.local[hips].p += Vec3::new(0.0, -bent, ahead_of);
    if g.climb < 1.0 {
        let mut short = 0.0f32;
        for (l, f) in legs.iter().zip(&feet) {
            let d = f.p - fig.at(l.root).p;
            let long = 0.852 * 0.852 - d.x * d.x - d.z * d.z;
            let s = -d.y - long.max(0.04).sqrt();
            short = short.max(if s > 0.03 { s } else { (s + 0.03).max(0.0).powi(2) / 0.12 });
        }
        let mut whole = 0.0f32;
        if stepping > 0.0 {
            let way = Quat::from_rotation_y(w.strafe * stepping);
            for k in 0..16 {
                let pose = clips.moves.stride(woman, g.run, k as f32 / 16.0, w.stride);
                for (s, own) in pose.sides.iter().zip([1.0f32, -1.0]) {
                    let on = 1.0 - smooth((s.foot.y - ANKLE - 0.01) / 0.08);
                    if on <= 0.0 {
                        continue;
                    }
                    let f = way * s.foot + Vec3::X * own * wider;
                    let hip = pose.hips + Vec3::new(own * 0.093, -bent, ahead_of);
                    let d = f + Vec3::Y * ground(f) - hip;
                    let long = 0.852 * 0.852 - d.x * d.x - d.z * d.z;
                    whole = whole.max((-d.y - long.max(0.04).sqrt()) * on);
                }
            }
            whole = (whole - 0.045).max(0.0);
            whole = 0.14 * (1.0 - (-whole / 0.14).exp());
        }
        short += (whole - short) * stepping * (1.0 - (landing.knees / 0.1).min(1.0));
        fig.local[hips].p.y -= short * on_ground * (1.0 - g.climb);
    }
    for f in &mut feet {
        let top = fig.local[hips].p.y - 0.36;
        if g.climb < 1.0 && f.p.y > top {
            f.p.y = top + (f.p.y - top) * g.climb;
        }
    }

    let running = g.run * g.moving;
    let slant = if pitch > 0.0 { 0.42 - 0.22 * running } else { -0.16 + 0.06 * running };
    let rush = running * (0.05 + 0.15 * smooth((w.speed() - 4.0) / 6.0)) * on_ground;
    let lean = (slant * pitch.clamp(-0.7, 0.8) * (0.35 + 0.65 * g.moving) + rush) * (1.0 - g.climb) * (1.0 - g.slide);
    let bank = -0.06 * roll.clamp(-0.7, 0.7) + w.bank * 0.9;
    for s in spine {
        fig.turn(s, Quat::from_rotation_x(lean / 4.0) * Quat::from_rotation_z(bank / 4.0));
    }

    if u.crouch > 0.0 {
        let across = fig.local[hips].q * fig.rest[hips].q.inverse() * Vec3::X;
        for s in spine {
            fig.turn(s, Quat::from_axis_angle(across.normalize(), 0.42 * u.crouch));
        }
    }

    if u.crouch > 0.0 && u.lift < 1.0 {
        let shoulder = fig.at(arms[0].root).p;
        let length =
            (fig.at(arms[0].mid).p - shoulder).length() + (fig.at(arms[0].end).p - fig.at(arms[0].mid).p).length();
        let to = lying(w).then(&TOP_HAND).p - shoulder;
        let short = (to.length() - 0.95 * length).clamp(0.0, 0.42) * u.reach * (1.0 - smooth(u.lift / 0.6));
        let h = &mut fig.local[hips].p;
        *h += to.normalize_or_zero() * short;
        h.y = h.y.max(0.36);
    }
    let bow = 1.9 * landing.knees;
    for s in spine {
        fig.turn(s, Quat::from_rotation_x(bow / 4.0));
    }

    if let Some(t) = w.throw {
        throw_stance(&mut fig, &mut feet, t, still);
    }
    if g.climb > 0.01 {
        climb(&mut fig, &mut feet, &limbs, w, face);
    }
    swing(&mut fig, &limbs, w, &landing);
    if landing.tuck > 0.0 {
        roll_over(&mut fig, &mut feet, &legs, &spine, &landing, (pack, ground));
    }
    let knees = stepping * on_ground * (1.0 - landing.tuck);
    let hipped = fig.local[hips].q * fig.rest[hips].q.inverse();
    for ((l, f), own) in legs.into_iter().zip(feet).zip([1.0f32, -1.0]) {
        let (a, b) = (fig.at(l.root).p, fig.at(l.mid).p);
        let along = (f.p - a).normalize_or(Vec3::NEG_Y);
        let off = |v: Vec3| (v - along * v.dot(along)).normalize_or_zero();
        let ahead = hipped * Vec3::new(own * 0.10, 0.0, 1.0);
        let pole = off(b - a).lerp(off(ahead), 0.75) * knees;
        fig.reach(l, f.p, if knees > 0.5 { pole } else { Vec3::ZERO });
        fig.set_rotation(l.end, f.q);
    }
    for (k, n) in ["LeftToeBase", "RightToeBase"].into_iter().enumerate() {
        let Some(toe) = find(n) else { continue };
        fig.local[toe].q = rest[toe].q;
        let sole = feet[k].q * fig.rest_at(legs[k].end).q.inverse();
        let ball = fig.at(toe).p;
        let flat = if g.climb > 0.5 { face } else { tilts[k] * Vec3::Y };
        let over = ball.dot(flat) - 0.067;
        let heel = (sole * Vec3::Z).dot(-flat).clamp(0.0, 0.85).asin();
        let near = (1.0 - smooth(over / 0.07)) * (1.0 - smooth(g.air)) * (1.0 - landing.tuck);
        fig.turn(toe, Quat::from_axis_angle(sole * Vec3::X, -heel * near));
    }
    if let Some(t) = w.throw {
        throw(&mut fig, &spine, &arms, t);
    }

    if landing.tuck > 0.0 {
        let t = landing.roll;
        let hug = smooth((t - 0.20) / 0.22) * (1.0 - smooth((t - 0.56) / 0.22));
        for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
            let chest = trunk(&fig, spine[3]);
            let shoulder = fig.at(arms[k].root).p;
            let reach = if k == 0 { Vec3::new(0.10, -0.02, 0.46) } else { Vec3::new(-0.14, -0.10, 0.42) };
            let first = 1.0 - smooth((t - 0.16) / 0.24);
            let out = Vec3::new(side * 0.20, -0.26, 0.34);
            let way = out.lerp(reach, first).lerp(Vec3::new(side * 0.10, -0.27, 0.33), hug);
            let mut to = shoulder + chest.q * way;
            let over = to.y - ground(to) - 0.05;
            to.y += (0.5 * ((over * over + 0.0016).sqrt() - over)).max(0.0);
            let pole = chest.q * Vec3::new(side * 0.9, -0.6, -0.2);
            fig.arm_to(arms[k], to, pole, landing.tuck);
            let name = if k == 0 { "Left" } else { "Right" };
            let palm = hand_by(&fig, arms[k], name, Vec3::new(side * 0.2, 0.05, 1.0), Vec3::new(-side, 0.0, 0.2));
            let now = fig.at(arms[k].end).q;
            fig.set_rotation(arms[k].end, nlerp(now, palm, first * landing.tuck).normalize());
            let held = bend(&FLAT, &FIST, hug);
            fig.fingers[k] = bend(&fig.fingers[k], &held, landing.tuck);
        }
    }
    let board = carry_board(&mut fig, &arms, &spine, w, u, fit);
    let hill = if g.climb > 0.0 { (-face.z).atan2(face.y.max(0.0)) } else { up.atan() };
    look(&mut fig, &spine, w, u, &landing, (hill, &board));
    Some((fig, board))
}

const SLUNG: Vec3 = Vec3::new(0.42, -1.0, 0.0);

fn slung(fit: &Fit) -> Place {
    let length = SLUNG.normalize() + Vec3::Z * fit.lean;
    board_by(Vec3::new(0.0, 0.0, -fit.pack), -Vec3::Z + SLUNG.normalize() * fit.lean, length)
}

fn board_by(p: Vec3, normal: Vec3, length: Vec3) -> Place {
    let x = normal.normalize();
    let z = (length - x * length.dot(x)).normalize();
    Place { p, q: Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)).normalize() }
}

fn lying(w: &Walk) -> Place {
    let i = w.orientation().inverse();
    let turn = Quat::from_rotation_y(-FRAC_PI_2);
    let local = |v: Vec3| turn * (i * v);
    let n = local(w.normal).normalize_or(Vec3::Y);
    let p = local(w.board - w.feet);
    board_by(p + n * 0.075, n, Vec3::Z)
}

fn carry_board(fig: &mut Figure, arms: &[Limb; 2], spine: &[usize; 4], w: &Walk, pick: &Pick, fit: &Fit) -> Place {
    let low = trunk(fig, spine[1]);
    let ahead = low.q * Vec3::Z;
    let level = Quat::from_rotation_y(ahead.x.atan2(ahead.z));
    let body = Place { p: low.p, q: nlerp(level, low.q, 0.35).normalize() };
    let tip = Vec3::new(0.05, 0.16, 1.0);
    let under = body.then(&board_by(Vec3::new(0.245, -0.125, 0.03), Vec3::new(1.0, 0.07, 0.0), tip));
    let high = trunk(fig, spine[3]);
    let by = |p: Vec3, normal: Vec3, length: Vec3| high.then(&board_by(p, normal, length));
    let wide = fit.trunk + 0.065;
    let raised = by(Vec3::new(wide, -0.15, -0.26), Vec3::new(1.0, 0.0, -0.12), Vec3::new(0.0, -0.80, 0.60));
    let behind = by(
        Vec3::new(wide * 0.78, -0.02, -0.17 - 0.55 * fit.pack),
        Vec3::new(0.75, 0.0, -0.70),
        Vec3::new(0.16, -0.97, 0.12),
    );
    let on_back = high.then(&slung(fit));
    let u = w.stow;
    let carried = under
        .lerp(&raised, smooth(u / 0.50))
        .lerp(&behind, smooth((u - 0.26) / 0.42))
        .lerp(&on_back, smooth((u - 0.50) / 0.42));
    let mut board = lying(w).lerp(&carried, pick.lift);
    board.p += Vec3::new(0.16, 0.0, 0.0) * (pick.lift * PI).sin();
    board.q = board.q.normalize();

    let hold = pick.reach * (1.0 - smooth((u - 0.78) / 0.22));
    let palm = |fingers: Vec3, thumb: Vec3| hand_by(fig, arms[0], "Left", high.q * fingers, high.q * thumb);
    let edge = slung(fit);
    let edge = edge.p + edge.q * Vec3::new(0.02, 0.205, 0.24);
    let steady = Place {
        p: high.p + high.q * Vec3::new(wide + 0.09, -0.40, -0.02),
        q: palm(Vec3::new(0.05, -1.0, 0.15), Vec3::new(0.15, 0.1, 1.0)),
    };
    let pushing = Place {
        p: high.p + high.q * Vec3::new(wide + 0.09, -0.32, -0.17),
        q: palm(Vec3::new(0.05, -1.0, -0.20), Vec3::new(0.45, 0.0, 1.0)),
    };
    let last = Place { p: high.p + high.q * edge, q: palm(Vec3::new(0.22, -0.95, -0.30), Vec3::new(0.5, 0.0, 1.0)) };
    let to = board.then(&TOP_HAND);
    let to = to
        .lerp(&steady, smooth(u / 0.40))
        .lerp(&pushing, smooth((u - 0.25) / 0.35))
        .lerp(&last, smooth((u - 0.48) / 0.36));
    let pole = Vec3::new(0.9, 0.0, -0.5).lerp(Vec3::new(0.75, 0.0, -1.0), smooth(u / 0.4));
    hold_board(fig, arms[0], &to, low.q * pole, hold);
    if pick.lift > 0.0 && pick.lift < 1.0 {
        board.p += (fig.at(arms[0].end).p - to.p) * smooth(pick.lift / 0.2) * hold;
    }
    let grip = bend(&GRIP_TOP, &bend(&LOOSE, &FLAT, 0.5), smooth(u / 0.35));
    fig.fingers[0] = bend(&fig.fingers[0], &grip, hold * hold);
    let help = pick.reach * (1.0 - smooth((pick.lift - 0.40) / 0.4));
    if help > 0.0 {
        let q = hand_by(fig, arms[1], "Right", board.q * Vec3::new(0.10, -1.0, 0.0), board.q * Vec3::Z);
        let at = board.then(&Place { p: Vec3::new(-0.045, 0.235, 0.30), q: Quat::IDENTITY }).p;
        hold_board(fig, arms[1], &Place { p: at, q }, Vec3::new(-0.6, -0.2, -0.3), help);
        fig.fingers[1] = bend(&fig.fingers[1], &GRIP_TOP, help * help);
    }
    board
}

const TOP_HAND: Place =
    Place { p: Vec3::new(0.086, -0.033, 0.095), q: Quat::from_xyzw(0.4678, -0.4979, -0.6248, 0.3780) };

fn trunk(fig: &Figure, joint: usize) -> Place {
    let at = fig.at(joint);
    Place { p: at.p, q: (at.q * fig.rest_at(joint).q.inverse()).normalize() }
}

fn hold_board(fig: &mut Figure, arm: Limb, hand: &Place, pole: Vec3, weight: f32) {
    if weight <= 0.0 {
        return;
    }
    let now = fig.at(arm.end);
    fig.arm_to(arm, now.p.lerp(hand.p, weight), pole, weight);
    fig.reach(arm, now.p.lerp(hand.p, weight), Vec3::ZERO);
    fig.set_rotation(arm.end, nlerp(now.q, hand.q, weight).normalize());
}

fn hand_by(fig: &Figure, arm: Limb, side: &str, fingers: Vec3, thumb: Vec3) -> Quat {
    let hand = fig.rest_at(arm.end);
    let find = |n: &str| fig.rig.find(&format!("RM_{side}{n}")).map(|j| fig.rest_at(j).p);
    let (Some(knuckle), Some(index), Some(pinky)) = (find("HandMiddle1"), find("HandIndex1"), find("HandPinky1"))
    else {
        return hand.q;
    };
    let frame = |f: Vec3, t: Vec3| {
        let f = f.normalize();
        let t = (t - f * t.dot(f)).normalize();
        Quat::from_mat3(&Mat3::from_cols(f, t, f.cross(t)))
    };
    (frame(fingers, thumb) * frame(knuckle - hand.p, index - pinky).inverse() * hand.q).normalize()
}

struct Landing {
    knees: f32,
    tuck: f32,
    roll: f32,
}

impl Landing {
    fn of(w: &Walk) -> Landing {
        if let Some(t) = w.roll {
            let t = t / foot::ROLL_TIME;
            let tuck = smooth(t / 0.16) * (1.0 - smooth((t - 0.74) / 0.25));
            return Landing { knees: 0.0, tuck, roll: t };
        }
        let hard = ((w.impact - 1.8) / 5.5).clamp(0.0, 1.0);
        let t = w.landed;
        let knees = 0.36 * hard * smooth(t / 0.08) * (1.0 - smooth((t - 0.10) / (0.22 + 0.30 * hard)));
        Landing { knees: if w.grounded { knees } else { 0.0 }, tuck: 0.0, roll: 0.0 }
    }
}

fn swing(fig: &mut Figure, l: &Limbs, w: &Walk, landing: &Landing) {
    let (arms, spine) = (&l.arms, &l.spine);
    let g = w.gait;
    let chest = trunk(fig, spine[3]);
    let breath = (w.clock * 1.7).sin();
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let shoulder = fig.at(arms[k].root).p;
        let upright = Quat::IDENTITY.slerp(chest.q, 0.45);
        let heading = {
            let z = chest.q * Vec3::Z;
            Quat::from_rotation_y(z.x.atan2(z.z))
        };
        let q = nlerp(heading, upright, 0.5).normalize();
        let angle = 0.07 + 0.012 * breath;
        let hang =
            Vec3::new(side * (l.trunk - 0.115 + 0.004 * breath).max(0.075), -0.485 * angle.cos(), 0.485 * angle.sin());
        let mut hand = hang;
        let mut pole = Vec3::new(side * 0.35, -0.1, -1.0);
        let long = smooth((w.air_time - 0.75) / 0.5) * smooth(g.air);
        let wave = w.clock * 9.0 + if k == 0 { 0.0 } else { 1.4 };
        let air = Vec3::new(side * 0.38, -0.08, 0.04) + Vec3::new(0.0, wave.sin(), wave.cos()) * 0.13;
        hand = hand.lerp(air, long);
        let give = (landing.knees / 0.36).clamp(0.0, 1.0);
        hand = hand.lerp(Vec3::new(side * 0.24, -0.34, 0.22), give);
        let sway = (w.clock * 5.3).sin() * 0.5 + (w.clock * 8.9).sin() * 0.3;
        hand = hand.lerp(Vec3::new(side * 0.34, -0.27 + 0.03 * sway, 0.08 - 0.02 * sway), smooth(g.slide));
        pole = pole.lerp(Vec3::new(side * 0.5, -0.7, -0.6), smooth(g.slide).max(long));
        let still = (1.0 - g.moving) * (1.0 - smooth(g.air));
        let weight = still.max(long).max(0.8 * give).max(smooth(g.slide));
        let weight = weight * (1.0 - smooth(g.climb)) * (1.0 - landing.tuck);
        fig.arm_to(arms[k], shoulder + q * hand, q * pole, weight);
        let mut fingers = bend(&LOOSE, &FIST, g.run * g.moving * (1.0 - g.air) * (1.0 - g.slide));
        fingers = bend(&fingers, &FLAT, (0.6 * smooth(g.air)).max(0.5 * g.slide).max(g.climb).max(0.6 * give));
        fig.fingers[k] = bend(&fingers, &FIST, g.climb * w.axes);
    }
}

const ROLL: [[f32; 6]; 9] = [
    [0.00, 12.0, 15.0, 25.0, 0.80, 0.0],
    [0.12, 42.0, 45.0, 52.0, 0.58, 12.0],
    [0.25, 100.0, 70.0, 56.0, 0.58, 62.0],
    [0.38, 168.0, 80.0, 70.0, 0.53, 130.0],
    [0.52, 238.0, 78.0, 74.0, 0.47, 212.0],
    [0.64, 298.0, 66.0, 48.0, 0.44, 296.0],
    [0.74, 339.0, 53.0, 32.0, 0.45, 344.0],
    [0.86, 368.0, 38.0, 25.0, 0.58, 360.0],
    [1.00, 374.0, 20.0, 20.0, 0.76, 360.0],
];

fn roll_at(t: f32) -> [f32; 6] {
    std::array::from_fn(|n| through::<9>(|k| (ROLL[k][0], ROLL[k][n]), t))
}

fn roll_over(
    fig: &mut Figure,
    feet: &mut [Place; 2],
    legs: &[Limb; 2],
    spine: &[usize; 4],
    landing: &Landing,
    (pack, ground): (f32, impl Fn(Vec3) -> f32),
) {
    let t = landing.tuck;
    let [_, over, bent, drawn, long, toes] = roll_at(landing.roll);
    let way = |a: f32| Quat::from_rotation_x(a.to_radians());
    let aslant = smooth((over - 10.0) / 75.0) * (1.0 - smooth((over - 235.0) / 105.0));
    let dropped = smooth((over - 10.0) / 70.0) * (1.0 - smooth((over - 120.0) / 110.0));
    let turned = way(over) * Quat::from_rotation_y(-0.80 * aslant) * Quat::from_rotation_z(-0.34 * dropped);
    let before = fig.local.clone();
    for s in spine {
        fig.local[*s].q = fig.rest[*s].q;
    }
    fig.local[fig.hips] = Place { p: Vec3::new(0.0, 0.6, 0.0), q: turned * rest_hips(fig) };
    for s in spine {
        fig.turn(*s, Quat::from_axis_angle(turned * Vec3::X, bent.to_radians() / 4.0));
    }
    for (n, by) in [("Neck", 0.45), ("Neck1", 0.40), ("Head", 0.15)] {
        if let Some(j) = fig.rig.find(n) {
            fig.local[j].q = fig.rest[j].q;
            let under = smooth((over - 20.0) / 50.0) * (1.0 - smooth((over - 250.0) / 90.0));
            fig.turn(j, Quat::from_axis_angle(turned * Vec3::X, by * under));
            fig.turn(j, Quat::from_axis_angle(turned * Vec3::Z, 0.8 * by * dropped));
        }
    }
    let mut to = [Place::IDENTITY; 2];
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let leg = legs[k];
        let apart = side * smooth((over - 250.0) / 80.0);
        let hip = fig.at(leg.root).p;
        let line = turned * way(-drawn - 14.0 * apart) * Vec3::new(side * 0.05, -1.0, 0.0);
        let foot = way(toes) * Quat::from_rotation_y(-0.5 * aslant) * fig.rest_at(leg.end).q;
        to[k] = Place { p: hip + line.normalize() * long, q: foot.normalize() };
        for j in [leg.root, leg.mid, leg.end] {
            fig.local[j].q = fig.rest[j].q;
        }
        fig.reach(leg, to[k].p, turned * Vec3::new(side * 0.22, 0.25, 1.0));
    }
    const SOFT: f32 = 0.022;
    let (mut low, mut parts) = (f32::MAX, Vec::with_capacity(13));
    let mut touch = |p: Vec3, r: f32| {
        let y = p.y - r - ground(p);
        low = low.min(y);
        parts.push(y);
    };
    for (k, leg) in legs.iter().enumerate() {
        let sole = to[k].q * fig.rest_at(leg.end).q.inverse();
        touch(to[k].p + sole * Vec3::new(0.0, -ANKLE, -0.05), 0.0);
        touch(to[k].p + sole * Vec3::new(0.0, -ANKLE, 0.18), 0.0);
        touch(fig.at(leg.mid).p, 0.06);
        touch(fig.at(leg.root).p, 0.12);
    }
    touch(trunk(fig, spine[3]).then(&Place { p: Vec3::new(0.0, 0.0, -pack), q: Quat::IDENTITY }).p, 0.07);
    touch(trunk(fig, spine[1]).then(&Place { p: Vec3::new(0.0, 0.0, -0.10), q: Quat::IDENTITY }).p, 0.03);
    for n in ["LeftArm", "RightArm"] {
        if let Some(j) = fig.rig.find(n) {
            touch(fig.at(j).p, 0.08);
        }
    }
    if let Some(j) = fig.rig.find("Head") {
        let head = trunk(fig, j);
        touch(head.p + head.q * Vec3::new(0.0, 0.10, 0.01), 0.11);
    }
    let low = low - SOFT * parts.iter().map(|y| ((low - y) / SOFT).exp()).sum::<f32>().ln();
    let middle = (fig.local[fig.hips].p + fig.at(spine[3]).p) * 0.5;
    let over = smooth(landing.roll / 0.2) * (1.0 - smooth((landing.roll - 0.55) / 0.3));
    let by = Vec3::new(-middle.x * over, -low, -middle.z * over);
    fig.local[fig.hips].p += by;
    for (foot, mut to) in feet.iter_mut().zip(to) {
        to.p += by;
        *foot = foot.lerp(&to, t);
        foot.q = foot.q.normalize();
    }
    fig.mix(&before, t);
}

struct Pick {
    crouch: f32,
    reach: f32,
    lift: f32,
    steps: [f32; 2],
    hop: f32,
}

impl Pick {
    fn of(w: &Walk, mounting: Option<f32>) -> Pick {
        let t = w.clock;
        let span = |from: f32, to: f32| smooth((t - from) / (to - from));
        Pick {
            crouch: span(0.10, foot::GRAB_TIME - 0.03) * (1.0 - span(foot::GRAB_TIME + 0.04, foot::PICK_TIME - 0.05)),
            reach: span(0.16, foot::GRAB_TIME),
            lift: span(foot::GRAB_TIME + 0.02, foot::PICK_TIME - 0.02),
            steps: [span(0.16, 0.38), span(0.02, 0.24)],
            hop: mounting.map_or(0.0, |m| ((m - 0.06) / 0.66).clamp(0.0, 1.0)),
        }
    }
}

fn skid(fig: &mut Figure, legs: &[Limb; 2], spine: &[usize; 4], w: &Walk) {
    let sway = (w.clock * 5.3).sin() * 0.5 + (w.clock * 8.9).sin() * 0.3;
    let side_on = Quat::from_rotation_y(-0.95);
    let hips = Place {
        p: Vec3::new(0.0, 0.77 + 0.015 * sway, -0.03),
        q: side_on * Quat::from_rotation_x(0.20) * rest_hips(fig),
    };
    fig.local[fig.hips] = hips;
    for s in spine {
        fig.turn(*s, Quat::from_rotation_y(0.11) * Quat::from_rotation_x(0.05 + 0.01 * sway));
    }
    for (l, z) in legs.iter().zip([0.21f32, -0.28]) {
        let foot = Place { p: Vec3::new(z * 0.10, ANKLE, z), q: Quat::from_rotation_y(-0.85) * fig.rest_at(l.end).q };
        for j in [l.root, l.mid, l.end] {
            fig.local[j].q = fig.rest[j].q;
        }
        fig.reach(*l, foot.p, side_on * Vec3::Z);
        fig.set_rotation(l.end, foot.q);
    }
}

fn rest_hips(fig: &Figure) -> Quat {
    fig.rest[fig.hips].q
}

fn climb(fig: &mut Figure, feet: &mut [Place; 2], l: &Limbs, w: &Walk, n: Vec3) {
    let t = smooth(w.gait.climb);
    let left = (Vec3::X - n * n.x).normalize_or(Vec3::X);
    let slope = left.cross(n).normalize_or(Vec3::Y);
    let steep = slope.y.atan2(slope.z).clamp(0.38, 1.9);
    let slope = Vec3::new(slope.x, slope.x.hypot(slope.y.hypot(slope.z)) * steep.sin(), steep.cos()).normalize();
    let out = slope.cross(left).normalize();
    let on = |along: f32, across: f32, off: f32| slope * along + left * across + out * off;
    let turn = w.phase * 2.0 * PI;
    let sway = (turn - 0.9).cos();
    let hips = on(
        0.58 + (0.02 + 0.035 * ((w.hold - 0.95) / 0.5).clamp(0.0, 1.0)) * (2.0 * turn + 0.6).sin(),
        0.045 * sway,
        0.43,
    );
    let over = FRAC_PI_2 - steep;
    let roll = Quat::from_axis_angle(out, 0.10 * sway);
    let h = &mut fig.local[fig.hips];
    let q = roll * Quat::from_rotation_x(0.76 * over - 0.06) * fig.rest[fig.hips].q;
    *h = h.lerp(&Place { p: hips, q }, t);
    h.q = h.q.normalize();
    for s in l.spine {
        let by = Quat::from_axis_angle(out, -0.22 * sway / 4.0) * Quat::from_rotation_x((0.16 * over + 0.02) / 4.0);
        fig.turn(s, Quat::IDENTITY.slerp(by, t));
    }
    const HOLD: f32 = 0.56;
    const HANDS: f32 = 1.17;
    let held = |most: f32| HOLD.min(most / w.hold.max(0.1));
    let long = ((w.hold - 0.95) / 0.5).clamp(0.0, 1.0);
    let cycle = |phase: f32, held: f32| {
        let reach = w.hold * held;
        let p = phase.rem_euclid(1.0);
        if p < held {
            (reach * (0.5 - p / held), 0.0)
        } else {
            let s = (p - held) / (1.0 - held);
            (reach * (smooth(s) - 0.5), (s * PI).sin())
        }
    };
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let half = k as f32 * 0.5;
        let (along, lift) = cycle(w.phase + half, held(0.68));
        let target = on(along + 0.10 + 0.07 * long, side * (0.13 + 0.03 * lift), ANKLE + (0.09 + 0.07 * long) * lift);
        let toes = Quat::from_rotation_y(side * 0.15) * Quat::from_rotation_x(-steep.min(1.0) * 0.6 + 0.15 * lift);
        let flat = fig.rest_at(l.legs[k].end).q;
        feet[k] = feet[k].lerp(&Place { p: target, q: toes * flat }, t);
        feet[k].q = feet[k].q.normalize();
        let now = fig.at(l.legs[k].end).p;
        let leg = [l.legs[k].root, l.legs[k].mid];
        let before = leg.map(|j| fig.local[j].q);
        fig.reach(l.legs[k], now.lerp(target, t), Vec3::new(side * 0.35, 0.3, 1.0));
        for (j, q) in leg.into_iter().zip(before) {
            fig.local[j].q = nlerp(q, fig.local[j].q, t).normalize();
        }
        let (along, lift) = cycle(w.phase + half + 0.46, held(0.46));
        let hand = on(HANDS + along, side * 0.20, 0.04 + (0.10 + 0.06 * long) * lift);
        let arm = l.arms[k];
        let high = smooth((along + 0.12) / 0.30);
        if let Some(shoulder) = fig.rig.nodes[arm.root].parent {
            fig.turn(shoulder, Quat::IDENTITY.slerp(Quat::from_axis_angle(out, -side * 0.26 * high), t));
        }
        let elbow = Vec3::NEG_Y + left * side * 0.12 + out * (0.45 - 0.15 * high);
        let now = fig.at(arm.end).p;
        fig.arm_to(arm, now.lerp(hand, t), elbow, t);
        let name = if k == 0 { "Left" } else { "Right" };
        let palm = hand_by(fig, arm, name, slope + out * (0.10 - 0.25 * lift) + left * side * 0.15, -left * side);
        let q = nlerp(fig.at(arm.end).q, palm, t).normalize();
        fig.set_rotation(arm.end, q);
        let Some(axe) = fig.rig.find(&format!("{name}AxeAux")).filter(|_| w.axes > 0.0) else { continue };
        let axes = t * smooth(w.axes);
        let (palm, axe) = (fig.rest_at(arm.end), fig.rest_at(axe));
        let turned = (palm.q.inverse() * axe.q).normalize();
        let held = palm.q.inverse() * (axe.p - palm.p);
        let back = -0.55 - 0.65 * lift;
        let shaft = slope * back.cos() - out * back.sin();
        let pick = -slope * back.sin() - out * back.cos();
        let (x, z) = (-shaft, pick * side);
        let grip = (Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)) * turned.inverse()).normalize();
        let fist = on(HANDS + along, side * 0.21, 0.10 + 0.15 * lift);
        let now = fig.at(arm.end);
        fig.arm_to(arm, now.p.lerp(fist - grip * held, axes), elbow, axes);
        fig.set_rotation(arm.end, nlerp(now.q, grip, axes).normalize());
    }
}

fn look(fig: &mut Figure, spine: &[usize; 4], w: &Walk, pick: &Pick, landing: &Landing, (hill, board): (f32, &Place)) {
    let g = w.gait;
    let joints = ["Neck", "Neck1", "Head"].map(|n| fig.rig.find(n));
    let [Some(neck), Some(upper), Some(head)] = joints else { return };
    let still = (1.0 - g.moving) * (1.0 - g.air) * (1.0 - g.climb);
    let wander = |a: f32, b: f32| ((w.clock * a).sin() + 0.6 * (w.clock * b + 1.0).sin()) * still;
    let yaw = 0.16 * wander(0.43, 0.97) + (w.bank * 1.1).clamp(-0.35, 0.35);
    let back = smooth(-w.velocity.y / 0.8) * if w.wall.is_some() { 1.0 } else { 0.0 };
    let hill = hill.clamp(-0.9, 1.35) * (1.0 - 1.5 * back);
    let along = if hill > 0.0 { 0.55 + 0.15 * g.climb } else { 0.32 };
    let falling = smooth(g.air) * smooth(-w.velocity.y / 7.0);
    let down = 0.06 + 0.03 * wander(0.31, 0.77) - along * hill + 0.38 * falling + 0.8 * landing.knees;
    let mut gaze = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(down);
    let at = pick.crouch.max(pick.reach * (1.0 - pick.lift)).max(0.6 * (pick.hop * PI).sin());
    if at > 0.0 {
        let d = board.p - fig.at(head).p;
        let to = Quat::from_rotation_y(d.x.atan2(d.z.max(0.15)))
            * Quat::from_rotation_x((-d.y).atan2(d.x.hypot(d.z)).min(1.0));
        gaze = gaze.slerp(to, at.min(1.0));
    }
    let chest = trunk(fig, spine[3]).q;
    let far = chest.angle_between(gaze);
    let gaze = chest.slerp(gaze, (1.15 / far.max(0.01)).min(1.0));
    for (joint, share) in [(neck, 0.35), (upper, 0.65), (head, 1.0)] {
        let was = fig.at(joint).q;
        let to = chest.slerp(gaze, share) * fig.rest_at(joint).q;
        fig.set_rotation(joint, nlerp(was, to, 1.0 - landing.tuck).normalize());
    }
}

type ThrowKey = (f32, [f32; 6], [[Vec3; 2]; 2]);

const THROW: [ThrowKey; 7] = {
    const W: f32 = foot::THROW_WOUND;
    const R: f32 = foot::THROW_RELEASE;
    const HANG: [[Vec3; 2]; 2] = [
        [Vec3::new(-0.35, -0.94, 0.0), Vec3::new(-0.10, -0.80, 0.60)],
        [Vec3::new(0.35, -0.94, 0.0), Vec3::new(0.10, -0.80, 0.60)],
    ];
    [
        (0.0, [0.0; 6], HANG),
        (
            W,
            [-0.55, -0.45, -0.12, 0.08, -0.08, -0.05],
            [
                [Vec3::new(-0.90, 0.12, -0.42), Vec3::new(-0.22, 0.95, -0.20)],
                [Vec3::new(0.76, -0.08, 0.65), Vec3::new(0.68, 0.10, 0.72)],
            ],
        ),
        (
            R - 0.07,
            [-0.22, 0.10, -0.06, 0.02, 0.02, -0.06],
            [
                [Vec3::new(-0.92, 0.26, 0.05), Vec3::new(-0.30, 0.78, -0.55)],
                [Vec3::new(0.84, -0.20, 0.42), Vec3::new(0.40, 0.12, 0.90)],
            ],
        ),
        (
            R,
            [0.22, 0.28, 0.14, -0.10, 0.08, -0.07],
            [
                [Vec3::new(-0.66, 0.42, 0.62), Vec3::new(-0.12, 0.62, 0.78)],
                [Vec3::new(0.58, -0.76, -0.05), Vec3::new(-0.20, 0.05, 0.96)],
            ],
        ),
        (
            R + 0.08,
            [0.42, 0.34, 0.28, -0.10, 0.11, -0.08],
            [
                [Vec3::new(-0.28, 0.05, 0.96), Vec3::new(0.22, -0.40, 0.88)],
                [Vec3::new(0.46, -0.84, -0.30), Vec3::new(-0.10, -0.10, 0.97)],
            ],
        ),
        (
            R + 0.20,
            [0.46, 0.30, 0.34, -0.06, 0.10, -0.08],
            [
                [Vec3::new(-0.05, -0.68, 0.73), Vec3::new(0.55, -0.78, 0.32)],
                [Vec3::new(0.42, -0.86, -0.30), Vec3::new(0.02, -0.35, 0.93)],
            ],
        ),
        (foot::THROW_TIME, [0.0; 6], HANG),
    ]
};

fn through<const N: usize>(at: impl Fn(usize) -> (f32, f32), t: f32) -> f32 {
    let k = (1..N - 1).find(|&k| t < at(k).0).unwrap_or(N - 1) - 1;
    let (a, b) = (at(k), at(k + 1));
    let slope = |i: usize, j: usize| (at(j).1 - at(i).1) / (at(j).0 - at(i).0);
    let h = b.0 - a.0;
    let u = ((t - a.0) / h).clamp(0.0, 1.0);
    let from = if k == 0 { 0.0 } else { slope(k - 1, k + 1) };
    let to = if k + 2 == N { 0.0 } else { slope(k, k + 2) };
    let (u2, u3) = (u * u, u * u * u);
    a.1 * (2.0 * u3 - 3.0 * u2 + 1.0)
        + from * h * (u3 - 2.0 * u2 + u)
        + b.1 * (3.0 * u2 - 2.0 * u3)
        + to * h * (u3 - u2)
}

fn throw_body(t: f32) -> [f32; 6] {
    std::array::from_fn(|n| through::<7>(|k| (THROW[k].0, THROW[k].1[n]), t))
}

fn throw_stance(fig: &mut Figure, feet: &mut [Place; 2], t: f32, still: f32) {
    let [_, yaw, _, _, ahead, up] = throw_body(t);
    let h = &mut fig.local[fig.hips];
    h.p += Vec3::new(0.0, up, ahead) * still;
    h.q = (Quat::from_rotation_y(yaw * (0.35 + 0.65 * still)) * h.q).normalize();
    let gone = |from: f32, long: f32| ((t - from) / long).clamp(0.0, 1.0);
    let (out, back) = (gone(0.0, foot::THROW_WOUND), gone(foot::THROW_TIME - 0.24, 0.24));
    let stand = (smooth(out) - smooth(back)) * still;
    let lift = ((out * PI).sin() + (back * PI).sin()).max(0.0) * still;
    feet[0].p += Vec3::new(0.02, 0.0, 0.24) * stand + Vec3::Y * 0.07 * lift;
    feet[1].p += Vec3::new(-0.03, 0.0, -0.15) * stand;
    let over = smooth(gone(foot::THROW_WOUND, 0.16)) * (1.0 - smooth(back)) * still;
    feet[1].p += Vec3::new(0.0, 0.07, 0.05) * over;
    feet[1].q =
        (Quat::from_rotation_y(-0.75 * (stand - over).max(0.0)) * Quat::from_rotation_x(0.55 * over) * feet[1].q)
            .normalize();
}

fn throw(fig: &mut Figure, spine: &[usize; 4], arms: &[Limb; 2], t: f32) {
    let release = foot::THROW_RELEASE;
    let [twist, _, bow, lean, ..] = throw_body(t);
    let by = Quat::from_rotation_y(twist / 4.0) * Quat::from_rotation_x(bow / 4.0) * Quat::from_rotation_z(lean / 4.0);
    for &s in spine {
        fig.turn(s, by);
    }
    let weight = smooth(t / 0.12) * (1.0 - smooth((t - release - 0.20) / (foot::THROW_TIME - release - 0.20)));
    let chest = trunk(fig, spine[3]).q;
    for (k, arm) in [(0, arms[1]), (1, arms[0])] {
        let way = |part: usize| {
            let part = |n: usize| through::<7>(|i| (THROW[i].0, THROW[i].2[k][part].normalize()[n]), t);
            Vec3::new(part(0), part(1), part(2)).normalize_or(Vec3::NEG_Y)
        };
        let shoulder = fig.at(arm.root).p;
        let length = |a: usize, b: usize| (fig.at(a).p - fig.at(b).p).length();
        let elbow = chest * way(0) * length(arm.root, arm.mid);
        let hand = elbow + chest * way(1) * length(arm.mid, arm.end);
        let along = hand.normalize_or(Vec3::NEG_Y);
        fig.arm_to(arm, shoulder + hand, elbow - along * elbow.dot(along), weight);
    }
    let round = if t < release { smooth(t / foot::THROW_PRESSED) } else { weight };
    fig.fingers[1] = bend(&fig.fingers[1], &bend(&BALL, &FLAT, smooth((t - release) / 0.07)), round);
    fig.fingers[0] = bend(&fig.fingers[0], &bend(&FLAT, &FIST, smooth((t - foot::THROW_WOUND) / 0.12)), 0.7 * weight);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_of_a_movement_goes_on_and_runs_out() {
        let mut left = Left::default();
        let way = Vec3::X * 0.2;
        left.fade(FADE);
        left.take(-way);
        let (first, mut most) = (left.now.x, 0.0f32);
        for _ in 0..20 {
            left.fade(FADE);
            most = most.max((left.now.x - left.was.x).abs());
        }
        assert!((first - 0.2).abs() < 1e-5 && most < 0.2, "{first} {most}");
        assert!(left.now.length() < 1e-2, "{}", left.now);
    }

    #[test]
    fn each_rig_gets_clips_baked_against_it() {
        let root = Path::new("/nonexistent/foot1-clips-test");
        let rig = SceneGraph::default();
        let bind = |height: f32| RigPose {
            nodes: vec![Srt { scale: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0, height, 0.0] }],
            floats: Vec::new(),
        };
        let first = clips(root, &rig, &bind(1.0));
        assert!(Arc::ptr_eq(&first, &clips(root, &rig, &bind(1.0))), "the same rig: the same clips");
        assert!(!Arc::ptr_eq(&first, &clips(root, &rig, &bind(1.1))), "another rider's bind pose: clips of its own");
        for k in 0..MAX_KEPT {
            clips(root, &rig, &bind(2.0 + k as f32));
        }
        assert!(!Arc::ptr_eq(&first, &clips(root, &rig, &bind(1.0))), "the oldest rig was let go");
    }
}
