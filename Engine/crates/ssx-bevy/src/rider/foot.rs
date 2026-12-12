//! The rider on foot drawn (the On-foot mod): the walk and the run of the disc's own cutscenes, read at run time, and
//! the poses made here for what the disc has none of (climbing, the throw, the leans), over the riding graph's pose.
// PORT(choice): the game has no walking rider in a ride. The walk is Tyler's and Zoe's to their helicopters, the run the
// riders' from the survive events' end; every rider's skeleton has the same body
// joints, so one clip fits them all.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::math::{Mat3, Quat, Vec3};
use bevy::prelude::{info, warn};
use ssx_assets::anim_db::AssetDb;
use ssx_assets::character::Srt;
use ssx_assets::rig_anim::{FPS, RIG_BUNDLE, RigClip, RigPose, float_dofs, has_bundle, load_clips_db};
use ssx_formats::crsf::SceneGraph;
use ssx_physics::foot::{self, CHANGE_TIME, MOUNT_TIME, TRAJ_HEIGHT, Walk};
use ssx_physics::rider::RiderState;

/// The ankle's height over the sole.
const ANKLE: f32 = 0.118;
/// The frames a loop's end is faded into its start over.
const CLOSE_FRAMES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// One whole stride, looped, its travel taken off.
    Stride,
    /// A stretch played there and back, standing.
    Stand,
}

struct Source {
    bundle: &'static str,
    clip: &'static str,
    from: f32,
    seconds: f32,
    kind: Kind,
}

const WALK_MAN: usize = 0;
const WALK_WOMAN: usize = 1;
const RUN: usize = 2;
const IDLE_MAN: usize = 3;
const IDLE_WOMAN: usize = 4;

const fn source(bundle: &'static str, clip: &'static str, from: f32, seconds: f32, kind: Kind) -> Source {
    Source { bundle, clip, from, seconds, kind }
}

const SOURCES: [Source; 5] = [
    source("proxybank_nis_intro_race_tyler.cba", "rc_intro_sc02_int_ty_p00", 6.75, 1.133, Kind::Stride),
    source("nis_binding_intro_dd_lhotse.cba", "dd_lhotse_sc03_zoe_p00", 1.75, 1.333, Kind::Stride),
    source("nis_binding_outro_survive_til_die.cba", "surv_till_u_die_outro_sc01_p00", 0.0, 0.567, Kind::Stride),
    source("mac.cba", "neut_outro_sc01_snow_mac_p00", 1.2, 3.5, Kind::Stand),
    source("zoe.cba", "neut_outro_sc01_snow_zoe_p00", 0.0, 2.3, Kind::Stand),
];

/// A place in the rider's own frame: the feet at the origin, ahead +Z, up +Y, the left +X.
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

/// A whole body: the hips' place, each body joint's own rotation (in [`FootClips::joints`]' order).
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
    kind: Kind,
}

impl Clip {
    /// The body `u` through the clip: a stride's phase (looped), a stretch's share (held at its ends).
    fn at(&self, u: f32) -> Body {
        let n = self.frames.len();
        let x = match self.kind {
            Kind::Stride => u.rem_euclid(1.0) * n as f32,
            _ => u.clamp(0.0, 1.0) * (n - 1) as f32,
        };
        let i = (x as usize).min(n - 1);
        let next = if self.kind == Kind::Stride { (i + 1) % n } else { (i + 1).min(n - 1) };
        let mut b = self.frames[i].clone();
        b.blend(&self.frames[next], x - i as f32);
        b
    }
}

pub struct FootClips {
    /// The body joints' names, without the hips.
    joints: Vec<String>,
    /// The ones of the left arm (the hand that carries the board).
    carry: Vec<bool>,
    clips: Vec<Clip>,
    /// The pose's values that bend each hand's fingers, in [`Fingers`]' order.
    fingers: [[Option<usize>; 18]; 2],
}

/// A hand's fingers as the disc's clips bend them (0 straight, 1 a fist): the index's, middle's, ring's and pinky's
/// root, middle and tip joint, the thumb's root (three ways), middle and tip, the spread.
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
/// Round a board's edge from its top side (Tyler's on the way to the helicopter) and from its base side (the riders'
/// at the survive events' end).
const GRIP_TOP: Fingers =
    [0.50, 0.50, 0.61, 0.48, 0.38, 0.50, 0.41, 0.40, 0.45, 0.30, 0.33, 0.50, 0.80, -0.07, -0.28, 0.09, 0.20, 0.0];
const GRIP_BASE: Fingers =
    [0.40, 0.77, 0.63, 0.45, 0.77, 0.63, 0.45, 0.77, 0.63, 0.66, 0.36, 0.98, 0.80, -0.14, 0.0, 0.19, 0.19, 0.0];
const LOOSE: Fingers =
    [0.21, 0.24, 0.22, 0.26, 0.29, 0.24, 0.30, 0.32, 0.28, 0.34, 0.36, 0.34, 0.30, -0.55, 0.05, 0.16, 0.12, 0.15];
const FIST: Fingers =
    [0.47, 0.60, 0.45, 0.52, 0.65, 0.45, 0.56, 0.70, 0.55, 0.62, 0.74, 0.70, -0.20, -0.59, 0.0, 0.20, 0.22, 0.10];
const FLAT: Fingers =
    [0.10, 0.16, 0.12, 0.10, 0.16, 0.12, 0.12, 0.18, 0.14, 0.14, 0.20, 0.16, 0.10, -0.60, 0.05, 0.10, 0.05, 0.60];
const BALL: Fingers =
    [0.42, 0.42, 0.32, 0.42, 0.42, 0.32, 0.42, 0.44, 0.34, 0.44, 0.46, 0.36, 0.75, -0.35, -0.10, 0.20, 0.20, 0.35];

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
    let extra = if from.kind == Kind::Stride { CLOSE_FRAMES } else { 0 };
    struct Raw {
        hips: Place,
        feet: [Vec3; 2],
        across: Vec3,
        joints: Vec<Quat>,
    }
    let raw: Vec<Raw> = (0..=n + extra)
        .map(|k| {
            let mut pose = bind.clone();
            clip.sample_pose_into(from.from * FPS + k as f32, &mut pose);
            let at = |i: usize| world_of(rig, &pose.nodes, i);
            Raw {
                hips: at(hips),
                feet: [at(left).p, at(right).p],
                across: at(arm_l).p - at(arm_r).p,
                joints: joints.iter().map(|&j| place(&pose.nodes[j]).q).collect(),
            }
        })
        .collect();
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let travel = raw[n].hips.p - raw[0].hips.p;
    let stride = from.kind == Kind::Stride;
    let ahead = if stride { flat(travel) } else { flat(raw[0].across.cross(Vec3::Y)) }.try_normalize()?;
    let turn = Quat::from_rotation_y(ahead.x.atan2(ahead.z)).inverse();
    let share = |k: usize| k as f32 / n as f32;
    let drift = |k: usize| if stride { travel * share(k) } else { Vec3::ZERO };
    let low = |k: usize| raw[k].feet[0].y.min(raw[k].feet[1].y);
    let ground = (0..=n).map(|k| low(k) - drift(k).y).fold(f32::MAX, f32::min) - ANKLE;
    let middle = if stride {
        (0..n).map(|k| flat(raw[k].hips.p - drift(k))).sum::<Vec3>() / n as f32
    } else {
        (0..n).map(|k| flat(raw[k].hips.p)).sum::<Vec3>() / n as f32
    };
    let body = |k: usize| {
        let r = &raw[k];
        let mut p = r.hips.p - drift(k) - middle;
        p.y = r.hips.p.y - drift(k).y - ground;
        let hips = Place { p: turn * p, q: (turn * r.hips.q).normalize() };
        Body { hips, joints: r.joints.clone() }
    };
    let mut frames: Vec<Body> = match from.kind {
        Kind::Stride => (0..n)
            .map(|k| {
                if k < CLOSE_FRAMES {
                    let mut b = body(k + n);
                    b.blend(&body(k), (k as f32 + 0.5) / CLOSE_FRAMES as f32);
                    b
                } else {
                    body(k)
                }
            })
            .collect(),
        _ => (0..=n).map(body).collect(),
    };
    if stride {
        // The phase starts with the left foot furthest ahead.
        let reach = |k: usize| (turn * (raw[k].feet[0] - raw[k].feet[1])).z;
        let start = (0..n).max_by(|&a, &b| reach(a).total_cmp(&reach(b)))?;
        frames.rotate_left(start);
    }
    Some(Clip { frames, kind: from.kind })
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
                // (a clip's player has the clip's plain name in some banks)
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
                bake(rig, bind, &joints, &clips[*c], s).with_context(|| format!("{}: no stride in it", s.clip))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let shoulder = rig.find("LeftShoulder").context("no left shoulder")?;
        let floats = float_dofs(big_root)?;
        let finger = |hand: &str, f: &str| floats.iter().position(|n| *n == format!("FingerPoser.{hand}_{f}"));
        Ok(FootClips {
            fingers: ["l", "r"].map(|hand| FINGERS.map(|f| finger(hand, f))),
            carry: joints.iter().map(|&j| j == shoulder || is_under(rig, j, shoulder)).collect(),
            joints: joints.iter().map(|&j| rig.nodes[j].name.clone()).collect(),
            clips,
        })
    }
}

type Loaded = Arc<OnceLock<Option<FootClips>>>;

/// The clips, read once for a session in the background (some seconds of the disc's cutscene banks).
pub fn clips(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> Loaded {
    static KEPT: Mutex<Vec<(PathBuf, Loaded)>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, l)) = kept.iter().find(|(p, _)| p == big_root) {
        return l.clone();
    }
    let loaded = Loaded::default();
    kept.push((big_root.to_path_buf(), loaded.clone()));
    let (to, root, rig, bind) = (loaded.clone(), big_root.to_path_buf(), rig.clone(), bind.clone());
    std::thread::spawn(move || {
        let t = std::time::Instant::now();
        let read = FootClips::load(&root, &rig, &bind);
        match &read {
            Ok(_) => info!("on foot: the walk and run clips read in {:.1} s", t.elapsed().as_secs_f32()),
            Err(e) => warn!("on foot: the clips were not read, the rider walks without them: {e:#}"),
        }
        let _ = to.set(read.ok());
    });
    loaded
}

#[derive(Clone, Copy)]
struct Limb {
    root: usize,
    mid: usize,
    end: usize,
}

pub struct FootPoser {
    clips: Loaded,
    map: Option<Vec<usize>>,
    rest: Vec<Place>,
    /// The board's tail is ahead (the rider rode it so when stepping off).
    tail_ahead: bool,
}

/// The body's joints placed in the rider's frame, changed in place.
struct Figure<'a> {
    rig: &'a SceneGraph,
    local: Vec<Place>,
    rest: &'a [Place],
    hips: usize,
    /// The left hand's fingers, the right's.
    fingers: [Fingers; 2],
}

impl Figure<'_> {
    /// Reaches an arm to a place as a resting one bends, over the pose it has.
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

    /// A joint of the rider standing at rest.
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

    /// Turns a joint by a rotation of the rider's frame.
    fn turn(&mut self, node: usize, by: Quat) {
        let up = self.rig.nodes[node].parent.map_or(Place::IDENTITY, |p| self.at(p));
        let q = up.q * self.local[node].q;
        self.local[node].q = (up.q.inverse() * by * q).normalize();
    }

    fn set_rotation(&mut self, node: usize, q: Quat) {
        let up = self.rig.nodes[node].parent.map_or(Place::IDENTITY, |p| self.at(p));
        self.local[node].q = (up.q.inverse() * q).normalize();
    }

    /// Reaches a limb's end to a place, its middle joint bent as it is or towards `pole`.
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
        // The middle joint swung about the limb towards the pole.
        let (b, along) = (self.at(l.mid).p, (to - a).normalize_or(Vec3::Y));
        let off = |v: Vec3| (v - along * v.dot(along)).try_normalize();
        if pole != Vec3::ZERO
            && let (Some(u), Some(v)) = (off(b - a), off(pole))
        {
            self.turn(l.root, Quat::from_axis_angle(along, along.dot(u.cross(v)).atan2(u.dot(v))));
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl FootPoser {
    pub fn new(big_root: &Path, rig: &SceneGraph, bind: &RigPose) -> Self {
        Self {
            clips: clips(big_root, rig, bind),
            map: None,
            rest: bind.nodes.iter().map(place).collect(),
            tail_ahead: false,
        }
    }

    /// The pose on foot over the riding pose, faded in and out as the rider gets off and on the board. True when it
    /// changed the pose.
    pub fn apply(&mut self, s: &RiderState, rig: &SceneGraph, pose: &mut RigPose) -> bool {
        let (walk, weight, mounting) = match (&s.foot.walk, &s.foot.left) {
            (Some(w), _) => (w, smooth(w.since / CHANGE_TIME), None),
            (None, Some(l)) => (l, 1.0 - smooth((l.since - 0.10) / (MOUNT_TIME - 0.14)), Some(l.since / MOUNT_TIME)),
            (None, None) => return false,
        };
        let Some(Some(clips)) = self.clips.get() else { return false };
        let map = self.map.get_or_insert_with(|| {
            let index: HashMap<&str, usize> = rig.nodes.iter().enumerate().map(|(i, n)| (n.name.as_str(), i)).collect();
            clips.joints.iter().map(|j| index.get(j.as_str()).copied().unwrap_or(usize::MAX)).collect()
        });
        let Some((fig, board)) = figure(clips, map, rig, &self.rest, walk, s.foot.woman, &Pick::of(walk, mounting))
        else {
            return false;
        };
        // The trajectory joint looks along the ride's ahead: the rider's frame turned half round, at its height.
        let half = Quat::from_rotation_y(std::f32::consts::PI);
        let out = |p: &Place| Place { p: half * (p.p - Vec3::Y * TRAJ_HEIGHT), q: (half * p.q).normalize() };
        // The board as the ride has it, in the rider's frame.
        let node = rig.find("Board");
        let ridden = node.and_then(|b| pose.nodes.get(b)).map(|n| {
            let n = place(n);
            Place { p: half.inverse() * n.p + Vec3::Y * TRAJ_HEIGHT, q: (half.inverse() * n.q).normalize() }
        });
        if let (Some(r), true) = (&ridden, mounting.is_none() && walk.since < 0.2) {
            self.tail_ahead = (r.q * Vec3::Z).z < 0.0;
        }
        let over = if self.tail_ahead { Quat::from_rotation_x(PI) } else { Quat::IDENTITY };
        let mut board = Place { p: board.p, q: board.q * over };
        match (mounting, ridden) {
            (Some(t), Some(r)) => {
                // Down past the side and under the feet, before the rider lands on it.
                let down = smooth(t / 0.6);
                board = board.lerp(&r, down);
                board.p += Vec3::new(0.22, 0.0, 0.10) * (down * PI).sin();
            }
            (None, Some(r)) => board = r.lerp(&board, smooth(walk.since / 0.12)),
            _ => {}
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
        for (slots, bent) in clips.fingers.iter().zip(&fig.fingers) {
            for (slot, to) in slots.iter().zip(bent) {
                if let Some(v) = slot.and_then(|k| pose.floats.get_mut(k)) {
                    *v += (to - *v) * weight;
                }
            }
        }
        // The legs' effectors go with the feet, so a rewind's poses (which keep them) don't pin the feet to the board.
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
    rig: &'a SceneGraph,
    rest: &'a [Place],
    w: &Walk,
    woman: bool,
    u: &Pick,
) -> Option<(Figure<'a>, Place)> {
    let g = w.gait;
    let clip = |k: usize| &clips.clips[k];
    // There and back, eased at the ends.
    let there_and_back = |seconds: f32| 0.5 - 0.5 * (w.clock * std::f32::consts::PI / seconds).cos();
    let (walk, idle, len) = if woman { (WALK_WOMAN, IDLE_WOMAN, 2.3) } else { (WALK_MAN, IDLE_MAN, 3.5) };
    let carry = |b: &mut Body, from: &Body, t: f32| {
        for (k, (a, c)) in b.joints.iter_mut().zip(&from.joints).enumerate() {
            if clips.carry[k] {
                *a = nlerp(*a, *c, t);
            }
        }
    };
    let carried = clip(WALK_MAN).at(w.phase);
    let mut body = clip(idle).at(there_and_back(len));
    carry(&mut body, &clip(WALK_MAN).at(0.25), 1.0);
    let mut stepping = clip(walk).at(w.phase);
    if woman {
        carry(&mut stepping, &carried, 1.0);
    }
    stepping.blend(&clip(RUN).at(w.phase), g.run);
    body.blend(&stepping, g.moving);
    if g.slide > 0.0 {
        // (the arms as a walk's, under the skid made below)
        body.blend(&clip(WALK_MAN).at(0.1), g.slide);
    }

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

    if g.slide > 0.0 {
        skid(&mut fig, &legs, &spine, w);
    }

    // The ground's slope in the rider's frame: its rise for each metre ahead and to the left.
    let ahead = foot::facing(w.yaw);
    let left = Vec3::Y.cross(ahead);
    let n = w.normal;
    let rise = |d: Vec3| -(n.x * d.x + n.z * d.z) / n.y.max(0.25);
    let on_ground = 1.0 - g.air;
    let (up, side) = (rise(ahead) * on_ground, rise(left) * on_ground);
    let (pitch, roll) = (up.atan(), side.atan());
    let ground = |p: Vec3| p.z * up + p.x * side;

    // The feet as the clip has them, taken to the slope; the hips come down for the lower one.
    // (steps are shorter on a slope, going down most, or the back leg folds up under the body)
    let mut feet = legs.map(|l| fig.at(l.end));
    let shorter = 1.0 + (if up < 0.0 { 1.15 } else { 0.45 } * up.abs()).min(1.2);
    for f in &mut feet {
        f.p.z /= 1.0 + (shorter - 1.0) * g.moving * (1.0 - g.slide);
    }
    // Standing, both feet are flat on the snow (in the cutscenes' waits one rests on the board).
    let still = (1.0 - g.moving) * (1.0 - g.slide) * (1.0 - g.climb) * on_ground;
    // (closer together across a steep slope, where the upper leg would be folded up)
    let apart = 0.13 - 0.06 * side.abs().min(1.0);
    for (k, (f, side)) in feet.iter_mut().zip([1.0f32, -1.0]).enumerate() {
        let toes_out = Quat::from_rotation_y(side * 0.22);
        let stand =
            Place { p: Vec3::new(side * apart, ANKLE, side * 0.04 - 0.03), q: toes_out * fig.rest_at(legs[k].end).q };
        *f = f.lerp(&stand, still);
    }
    let h = fig.local[hips].p;
    fig.local[hips].p =
        h.lerp(Vec3::new(h.x.clamp(-0.06, 0.06), h.y.clamp(0.965, 0.98), h.z.clamp(-0.05, 0.05)), still);
    // Off the board: a foot after the other steps down beside it, then the rider crouches over it, turned to it.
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
    // Onto the board: a hop.
    let hop = (u.hop * PI).sin();
    for f in &mut feet {
        f.p.y += 0.24 * hop;
    }
    fig.local[hips].p.y += 0.13 * hop;
    if g.air > 0.0 {
        leap(&mut fig, &mut feet, &legs, w);
    }
    let landing = Landing::of(w);
    if landing.knees > 0.0 {
        // (the knees take it; the feet a little apart)
        fig.local[hips].p += Vec3::new(0.0, -landing.knees, -0.35 * landing.knees);
        feet[0].p.x += 0.10 * landing.knees;
        feet[1].p.x -= 0.10 * landing.knees;
    }
    let tilt = Quat::from_rotation_arc(Vec3::Y, Vec3::new(-side, 1.0, -up).normalize());
    let mut drop = 0.0f32;
    for f in &mut feet {
        let h = ground(f.p);
        let lifted = ((f.p.y - ANKLE - 0.04) / 0.25).clamp(0.0, 1.0);
        f.p.y += h;
        f.q = Quat::IDENTITY.slerp(tilt, (1.0 - 0.7 * lifted) * on_ground) * f.q;
        drop = drop.min(h);
    }
    // (steep ground is taken with bent knees, more so going down)
    let crouch = 0.05 * g.moving * up.abs().min(0.8) + 0.10 * (-up).clamp(0.0, 0.8) * g.moving;
    fig.local[hips].p.y += drop * 0.75 - crouch;
    for f in &mut feet {
        // (no foot higher than a bent knee takes it)
        let top = fig.local[hips].p.y - 0.40;
        if g.climb < 1.0 && f.p.y > top {
            f.p.y = top + (f.p.y - top) * g.climb;
        }
    }
    fig.local[hips].p.z += (0.10 * up.clamp(-0.6, 0.9)) * g.moving * (1.0 - g.slide);

    // The back: into the hill going up and across, held back going down, into a turn.
    let running = g.run * g.moving;
    let slant = if pitch > 0.0 { 0.42 - 0.22 * running } else { 0.36 + 0.34 * running };
    let lean = (slant * pitch.clamp(-0.7, 0.8) * (0.35 + 0.65 * g.moving)) * (1.0 - g.climb) * (1.0 - g.slide);
    let bank = -0.06 * roll.clamp(-0.7, 0.7) + w.bank * 0.9;
    // (climbing, the back goes along the slope, so the hands are on it)
    let over = (FRAC_PI_2 - up.max(0.4).atan() + 0.02).clamp(0.45, 1.05);
    for s in spine {
        fig.turn(s, Quat::from_rotation_x((lean + over * g.climb) / 4.0) * Quat::from_rotation_z(bank / 4.0));
    }

    if u.crouch > 0.0 {
        let across = fig.local[hips].q * fig.rest[hips].q.inverse() * Vec3::X;
        for s in spine {
            fig.turn(s, Quat::from_axis_angle(across.normalize(), 0.42 * u.crouch));
        }
    }

    if u.crouch > 0.0 && u.lift < 1.0 {
        // As far down and over as it takes the left hand to get round the board's far edge.
        let shoulder = fig.at(arms[0].root).p;
        let length =
            (fig.at(arms[0].mid).p - shoulder).length() + (fig.at(arms[0].end).p - fig.at(arms[0].mid).p).length();
        let to = lying(w).then(&TOP_HAND).p - shoulder;
        let short = (to.length() - 0.95 * length).clamp(0.0, 0.42) * u.reach * (1.0 - smooth(u.lift / 0.6));
        let h = &mut fig.local[hips].p;
        *h += to.normalize_or_zero() * short;
        h.y = h.y.max(0.36);
    }
    let bow = 1.9 * landing.knees + g.air * (0.14 - 0.22 * running + 0.10 * smooth(-w.velocity.y / 9.0));
    for s in spine {
        fig.turn(s, Quat::from_rotation_x(bow / 4.0));
    }

    if g.climb > 0.01 {
        climb(&mut fig, &mut feet, (&legs, &arms), w, (up, side));
    }
    swing(&mut fig, &arms, &spine, w, &landing);
    if landing.tuck > 0.0 {
        roll_over(&mut fig, &mut feet, &legs, &spine, &landing, ground);
    }
    for (l, f) in legs.into_iter().zip(feet) {
        fig.reach(l, f.p, Vec3::ZERO);
        fig.set_rotation(l.end, f.q);
    }
    if let Some(t) = w.throw {
        throw(&mut fig, &spine, arms[1], t);
    }

    if landing.tuck > 0.0 {
        // Both hands round the shins, the elbows in.
        let turned = trunk(&fig, hips).q;
        for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
            let shin = fig.at(legs[k].mid).p.lerp(fig.at(legs[k].end).p, 0.45);
            let to = shin + turned * Vec3::new(side * 0.06, 0.0, 0.10);
            fig.arm_to(arms[k], to, turned * Vec3::new(side * 0.45, -1.0, 0.1), landing.tuck);
            fig.fingers[k] = bend(&fig.fingers[k], &FIST, landing.tuck);
        }
    }
    // Let go of for a roll, the board slides along on the snow by the rider.
    let beside = landing.tuck.min(1.0);
    let at = Vec3::new(0.50, 0.0, 0.12);
    let normal = Vec3::new(-side, 1.0, -up).normalize();
    let down = board_by(at + Vec3::Y * (ground(at) + 0.075), normal, Vec3::Z);
    let pack = if woman { 0.24 } else { 0.32 };
    let board = carry_board(&mut fig, &arms, &spine, w, u, (pack, beside, down));
    Some((fig, board))
}

/// The board's place by its own axes: its top's normal (+X) and its length (+Z).
fn board_by(p: Vec3, normal: Vec3, length: Vec3) -> Place {
    let x = normal.normalize();
    let z = (length - x * length.dot(x)).normalize();
    Place { p, q: Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)).normalize() }
}

/// The board's place (its top up, its tip ahead) where it lies by the rider who steps off it.
fn lying(w: &Walk) -> Place {
    let i = w.orientation().inverse();
    let turn = Quat::from_rotation_y(-FRAC_PI_2);
    // (the walk's frame looks along +X, the rider's along +Z)
    let local = |v: Vec3| turn * (i * v);
    let n = local(w.normal).normalize_or(Vec3::Y);
    let p = local(w.board - w.feet);
    board_by(p + n * 0.075, n, Vec3::Z)
}

/// The board in the rider's hands: picked up from the snow, carried under the left arm, slung onto the back for a
/// climb (`pack` is how far behind the spine the backpack ends), let go of for a roll (`slid` of the way to `down`). The
/// hands are taken to it.
fn carry_board(
    fig: &mut Figure,
    arms: &[Limb; 2],
    spine: &[usize; 4],
    w: &Walk,
    pick: &Pick,
    (pack, slid, down): (f32, f32, Place),
) -> Place {
    // Under the arm: flat against the hip, the bindings out, the tip a little up whatever the back does.
    let low = trunk(fig, spine[1]);
    let ahead = low.q * Vec3::Z;
    let level = Quat::from_rotation_y(ahead.x.atan2(ahead.z));
    let body = Place { p: low.p, q: nlerp(level, low.q, 0.35).normalize() };
    let tip = Vec3::new(0.05, 0.16, 1.0);
    let under = body.then(&board_by(Vec3::new(0.245, -0.125, 0.03), Vec3::new(1.0, 0.07, 0.0), tip));
    // Up on its tail beside the rider, round behind the shoulder, flat on the pack.
    let high = trunk(fig, spine[2]);
    let beside =
        high.then(&board_by(Vec3::new(0.47, 0.05, 0.08), Vec3::new(1.0, 0.1, 0.1), Vec3::new(-0.1, 1.0, 0.25)));
    let behind =
        high.then(&board_by(Vec3::new(0.40, 0.10, -0.34), Vec3::new(0.8, 0.0, -0.7), Vec3::new(-0.1, 1.0, 0.0)));
    let slung =
        trunk(fig, spine[3]).then(&board_by(Vec3::new(0.0, -0.12, -pack), -Vec3::Z, Vec3::new(-0.32, 1.0, 0.0)));
    let u = w.stow;
    let carried = under
        .lerp(&beside, smooth(u / 0.48))
        .lerp(&behind, smooth((u - 0.30) / 0.38))
        .lerp(&slung, smooth((u - 0.52) / 0.40));
    let mut board = lying(w).lerp(&carried, pick.lift);
    // (round the legs on its way up)
    board.p += Vec3::new(0.16, 0.0, 0.0) * (pick.lift * PI).sin();
    board = board.lerp(&down, smooth(slid));
    board.q = board.q.normalize();

    // The left hand over the top side and round the far (the lower) edge, as Tyler carries his; from the base side
    // once the board stands up behind the shoulder; let go of when it is on the back.
    let over = smooth((u - 0.30) / 0.25);
    let hold = pick.reach * (1.0 - smooth((u - 0.80) / 0.20)) * (1.0 - smooth((slid - 0.25) / 0.3));
    let mut hand = TOP_HAND.lerp(&BASE_HAND, over);
    hand.p += Vec3::NEG_Y * 0.14 * (over * PI).sin();
    hand.p.z -= 0.06 * (1.0 - over);
    let pole = Vec3::new(0.9, 0.0, -0.5).lerp(Vec3::new(0.9, -0.5, -0.1), over);
    let to = board.then(&hand);
    hold_board(fig, arms[0], &to, low.q * pole, hold);
    if pick.lift > 0.0 && pick.lift < 1.0 {
        // (it comes up in the hand, not ahead of it)
        board.p += (fig.at(arms[0].end).p - to.p) * smooth(pick.lift / 0.2) * hold;
    }
    fig.fingers[0] = bend(&fig.fingers[0], &bend(&GRIP_TOP, &GRIP_BASE, over), hold * hold);
    // The right hand helps it up, under the near edge.
    let help = pick.reach * (1.0 - smooth((pick.lift - 0.40) / 0.4));
    if help > 0.0 {
        let q = hand_by(fig, arms[1], "Right", board.q * Vec3::new(0.10, -1.0, 0.0), board.q * Vec3::Z);
        let at = board.then(&Place { p: Vec3::new(-0.045, 0.235, 0.30), q: Quat::IDENTITY }).p;
        hold_board(fig, arms[1], &Place { p: at, q }, Vec3::new(-0.6, -0.2, -0.3), help);
        fig.fingers[1] = bend(&fig.fingers[1], &GRIP_TOP, help * help);
    }
    board
}

/// The left hand on the board in the board's own axes: on its top side with the fingers round the lower edge, on its
/// base side round the same one (the places the disc's clips have them in).
const TOP_HAND: Place =
    Place { p: Vec3::new(0.086, -0.033, 0.095), q: Quat::from_xyzw(0.4678, -0.4979, -0.6248, 0.3780) };
const BASE_HAND: Place =
    Place { p: Vec3::new(-0.052, -0.080, 0.130), q: Quat::from_xyzw(-0.4401, 0.5492, -0.2658, 0.6588) };

/// The trunk's place at a joint of the spine: its turn from the rider's who stands at rest.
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
    // (the blend of the joints falls short of the place)
    fig.reach(arm, now.p.lerp(hand.p, weight), Vec3::ZERO);
    fig.set_rotation(arm.end, nlerp(now.q, hand.q, weight).normalize());
}

/// A hand's rotation with its fingers and its thumb's side pointing given ways.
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

/// What a landing does to the body.
struct Landing {
    /// How far the knees give (metres).
    knees: f32,
    /// How much of the roll's tuck shows, and how far over the body is (radians).
    tuck: f32,
    turn: f32,
}

impl Landing {
    fn of(w: &Walk) -> Landing {
        if let Some(t) = w.roll {
            let tuck = smooth(t / 0.16) * (1.0 - smooth((t - 0.60) / (foot::ROLL_TIME - 0.62)));
            let over = ((t - 0.07) / 0.60).clamp(0.0, 1.0);
            // (into it at once, out of it slower)
            let over = over * (1.35 - 0.35 * over);
            return Landing { knees: 0.0, tuck, turn: 2.0 * PI * over };
        }
        let hard = ((w.impact - 1.8) / 5.5).clamp(0.0, 1.0);
        let t = w.landed;
        let knees = 0.36 * hard * smooth(t / 0.08) * (1.0 - smooth((t - 0.10) / (0.22 + 0.30 * hard)));
        Landing { knees: if w.grounded { knees } else { 0.0 }, tuck: 0.0, turn: 0.0 }
    }
}

/// In the air: the legs hang loosely under the body, one ahead of the other when it was a run, and reach for the snow
/// coming down.
fn leap(fig: &mut Figure, feet: &mut [Place; 2], legs: &[Limb; 2], w: &Walk) {
    let t = smooth(w.gait.air);
    let (rise, fall) = (smooth(w.velocity.y / 4.0), smooth(-w.velocity.y / 5.0));
    let run = w.gait.moving * (0.45 + 0.55 * w.gait.run);
    // (the leg that was ahead stays ahead)
    let lead = if (w.phase * 2.0 * PI).cos() >= 0.0 { 1.0 } else { -1.0 };
    let top = 1.0 - rise.max(fall);
    fig.local[fig.hips].p = fig.local[fig.hips].p.lerp(Vec3::new(0.0, 0.97, 0.0), t);
    for ((foot, l), side) in feet.iter_mut().zip(legs).zip([1.0f32, -1.0]) {
        let first = side * lead > 0.0;
        let apart = if first { 0.27 } else { -0.30 } * run * (1.0 - 0.45 * fall);
        let up = 0.03 + 0.10 * top + run * if first { 0.16 } else { 0.20 } * (1.0 - 0.8 * fall);
        let still = if first { 0.05 } else { -0.05 };
        let p = Vec3::new(side * 0.12, ANKLE + up, apart + still * (1.0 - run));
        // The toes point down off the snow, and come up for it.
        let toes = 0.45 * (1.0 - fall) + if first { -0.10 } else { 0.45 } * run * (1.0 - fall);
        let to = Place { p, q: Quat::from_rotation_x(toes) * fig.rest_at(l.end).q };
        *foot = foot.lerp(&to, t);
    }
}

/// The free arm (and both when the board is on the back): it hangs and swings with the step, comes out for the balance
/// in the air, in a skid and at a landing. The clips' own arms are kept in a run only.
fn swing(fig: &mut Figure, arms: &[Limb; 2], spine: &[usize; 4], w: &Walk, landing: &Landing) {
    let g = w.gait;
    let chest = trunk(fig, spine[3]);
    let phase = (w.phase * 2.0 * PI).cos();
    let breath = (w.clock * 1.7).sin();
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        // (the left one swings against its own leg: back when the left foot is ahead)
        let shoulder = fig.at(arms[k].root).p;
        let upright = Quat::IDENTITY.slerp(chest.q, 0.45);
        let heading = {
            let z = chest.q * Vec3::Z;
            Quat::from_rotation_y(z.x.atan2(z.z))
        };
        let q = nlerp(heading, upright, 0.5).normalize();
        let walk = g.moving * (1.0 - g.run);
        let angle = 0.07 + 0.012 * breath - side * phase * 0.36 * walk;
        let hang = Vec3::new(side * (0.075 + 0.004 * breath), -0.485 * angle.cos(), 0.485 * angle.sin() + 0.03 * walk);
        let mut hand = hang;
        let mut pole = Vec3::new(side * 0.35, -0.1, -1.0);
        // In the air: out and a little up; a long fall waves.
        let long = smooth((w.air_time - 0.75) / 0.5);
        let wave = w.clock * 9.0 + if k == 0 { 0.0 } else { 1.4 };
        let rise = smooth(w.velocity.y / 4.0);
        let air = Vec3::new(side * (0.30 + 0.08 * long), -0.26 + 0.12 * rise + 0.18 * long, 0.20 * rise + 0.04)
            + Vec3::new(0.0, wave.sin(), wave.cos()) * 0.13 * long;
        hand = hand.lerp(air, smooth(g.air));
        // A landing: forward and out.
        let give = (landing.knees / 0.36).clamp(0.0, 1.0);
        hand = hand.lerp(Vec3::new(side * 0.24, -0.34, 0.22), give);
        // A skid: low and out to the side, the elbow soft.
        let sway = (w.clock * 5.3).sin() * 0.5 + (w.clock * 8.9).sin() * 0.3;
        hand = hand.lerp(Vec3::new(side * 0.34, -0.27 + 0.03 * sway, 0.08 - 0.02 * sway), smooth(g.slide));
        pole = pole.lerp(Vec3::new(side * 0.5, -0.7, -0.6), smooth(g.slide).max(smooth(g.air)));
        let weight = 1.0 - g.run * g.moving * (1.0 - smooth(g.air)) * (1.0 - give) * (1.0 - smooth(g.slide));
        let weight = weight * (1.0 - smooth(g.climb)) * (1.0 - landing.tuck);
        fig.arm_to(arms[k], shoulder + q * hand, q * pole, weight);
        let mut fingers = bend(&LOOSE, &FIST, g.run * g.moving * (1.0 - g.air) * (1.0 - g.slide));
        fingers = bend(&fingers, &FLAT, (0.6 * smooth(g.air)).max(0.5 * g.slide).max(g.climb).max(0.6 * give));
        fig.fingers[k] = fingers;
    }
}

/// Over the shoulder and onto the feet again: the body in a ball, turned about its middle.
fn roll_over(
    fig: &mut Figure,
    feet: &mut [Place; 2],
    legs: &[Limb; 2],
    spine: &[usize; 4],
    landing: &Landing,
    ground: impl Fn(Vec3) -> f32,
) {
    let t = landing.tuck;
    let hips = Place { p: Vec3::new(0.0, 0.36, -0.20), q: Quat::from_rotation_x(0.35) * rest_hips(fig) };
    fig.local[fig.hips] = fig.local[fig.hips].lerp(&hips, t);
    fig.local[fig.hips].q = fig.local[fig.hips].q.normalize();
    for s in spine {
        // (the back round, whatever it did before)
        let q = nlerp(fig.local[*s].q, fig.rest[*s].q, t).normalize();
        fig.local[*s].q = q;
        fig.turn(*s, Quat::from_rotation_x(0.34 * t));
    }
    for n in ["Neck", "Neck1"] {
        if let Some(j) = fig.rig.find(n) {
            fig.turn(j, Quat::from_rotation_x(0.42 * t));
        }
    }
    let middle = Vec3::new(0.0, 0.46, 0.0);
    // (the right shoulder goes first)
    let lean =
        Quat::from_rotation_z(0.40 * (landing.turn * 0.5).sin()) * Quat::from_rotation_y(0.30 * landing.turn.sin() * t);
    let turned = lean * Quat::from_rotation_x(landing.turn);
    let over = |p: Place| Place {
        p: turned * (p.p - middle) + middle + Vec3::Y * ground(Vec3::ZERO) * t,
        q: (turned * p.q).normalize(),
    };
    for ((foot, l), side) in feet.iter_mut().zip(legs).zip([1.0f32, -1.0]) {
        let tucked = Place {
            p: Vec3::new(side * 0.10, ANKLE + 0.02, 0.10 + side * 0.03),
            q: Quat::from_rotation_x(0.25) * fig.rest_at(l.end).q,
        };
        *foot = over(foot.lerp(&tucked, t));
        foot.q = foot.q.normalize();
    }
    fig.local[fig.hips] = over(fig.local[fig.hips]);
}

/// How far the rider is with picking the board up.
struct Pick {
    /// The crouch over the board and the turn to it, the hands' reach for it, its way up.
    crouch: f32,
    reach: f32,
    lift: f32,
    /// Each foot's step down from the board.
    steps: [f32; 2],
    /// The hop onto the board.
    hop: f32,
}

impl Pick {
    fn of(w: &Walk, mounting: Option<f32>) -> Pick {
        // (the clock runs from the step off the board, and stops when the rider gets on it)
        let t = w.clock;
        let span = |from: f32, to: f32| smooth((t - from) / (to - from));
        Pick {
            crouch: span(0.10, foot::GRAB_TIME - 0.03) * (1.0 - span(foot::GRAB_TIME + 0.04, foot::PICK_TIME - 0.05)),
            reach: span(0.16, foot::GRAB_TIME),
            lift: span(foot::GRAB_TIME + 0.02, foot::PICK_TIME - 0.02),
            steps: [span(0.16, 0.38), span(0.02, 0.24)],
            hop: mounting.map_or(0.0, |m| (m / 0.75).clamp(0.0, 1.0)),
        }
    }
}

/// Skidding down on the boots: side on and low, the left foot ahead.
fn skid(fig: &mut Figure, legs: &[Limb; 2], spine: &[usize; 4], w: &Walk) {
    let t = smooth(w.gait.slide);
    let sway = (w.clock * 5.3).sin() * 0.5 + (w.clock * 8.9).sin() * 0.3;
    let side_on = Quat::from_rotation_y(-0.95);
    let hips = Place {
        p: Vec3::new(0.0, 0.79 + 0.015 * sway, -0.10),
        q: side_on * Quat::from_rotation_x(0.20) * rest_hips(fig),
    };
    fig.local[fig.hips] = fig.local[fig.hips].lerp(&hips, t);
    for s in spine {
        fig.turn(*s, Quat::from_rotation_y(0.11 * t) * Quat::from_rotation_x((0.05 + 0.01 * sway) * t));
    }
    for (l, z) in legs.iter().zip([0.27f32, -0.30]) {
        let foot = Place { p: Vec3::new(z * 0.10, ANKLE, z), q: Quat::from_rotation_y(-0.85) * fig.rest_at(l.end).q };
        let to = fig.at(l.end).lerp(&foot, t);
        fig.reach(*l, to.p, side_on * Vec3::Z);
        fig.set_rotation(l.end, to.q);
    }
}

fn rest_hips(fig: &Figure) -> Quat {
    fig.rest[fig.hips].q
}

/// Climbing: the body close over the slope, a hand and the other side's foot going up in turn.
fn climb(
    fig: &mut Figure,
    feet: &mut [Place; 2],
    (legs, arms): (&[Limb; 2], &[Limb; 2]),
    w: &Walk,
    (up, side): (f32, f32),
) {
    let t = smooth(w.gait.climb);
    // The ground's own plane: up it the way the rider goes, across it, off it.
    let up = up.max(0.4);
    let slope = Vec3::new(0.0, up, 1.0).normalize();
    let left = Vec3::new(1.0, side, 0.0).normalize();
    let out = slope.cross(left).normalize();
    let on = |along: f32, across: f32, off: f32| slope * along + left * across + out * off;
    let bob = (w.phase * std::f32::consts::TAU * 2.0).sin() * 0.02;
    let hips = on(0.50 + bob, 0.0, 0.41);
    let sway = (w.phase * std::f32::consts::TAU).cos() * 0.05;
    fig.local[fig.hips].p = fig.local[fig.hips].p.lerp(hips + Vec3::X * sway, t);
    // A limb's way along the slope: down with the body's climb while it holds, up again off the snow.
    let cycle = |phase: f32| {
        let p = phase.rem_euclid(1.0);
        if p < 0.5 {
            (0.225 - 0.9 * p, 0.0)
        } else {
            let s = p * 2.0 - 1.0;
            (-0.225 + 0.45 * smooth(s), (s * std::f32::consts::PI).sin())
        }
    };
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let half = k as f32 * 0.5;
        let (along, lift) = cycle(w.phase + half);
        let target = on(along, side * 0.15, ANKLE + 0.10 * lift);
        feet[k].p = feet[k].p.lerp(target, t);
        let toes = Quat::from_rotation_x(-up.atan() * 0.55);
        let flat = fig.rest_at(legs[k].end).q;
        feet[k].q = nlerp(feet[k].q, toes * flat, t);
        let (along, lift) = cycle(w.phase + half + 0.5);
        let hand = on(1.04 + along * 0.7, side * 0.25, 0.04 + 0.12 * lift);
        let now = fig.at(arms[k].end).p;
        fig.arm_to(arms[k], now.lerp(hand, t), Vec3::new(side * 0.8, -0.6, -0.2), t);
        // The palm on the snow, the fingers up the slope.
        let name = if k == 0 { "Left" } else { "Right" };
        let palm = hand_by(fig, arms[k], name, slope + out * 0.10 + left * side * 0.15, -left * side);
        let q = nlerp(fig.at(arms[k].end).q, palm, t).normalize();
        fig.set_rotation(arms[k].end, q);
    }
}

/// The throw: the right arm back over the shoulder, through, and down across the body.
fn throw(fig: &mut Figure, spine: &[usize; 4], arm: Limb, t: f32) {
    let release = foot::THROW_RELEASE;
    let keys = [
        (0.0, Vec3::new(-0.30, -0.45, 0.05), 0.0),
        (release * 0.62, Vec3::new(-0.34, 0.22, -0.34), -0.55),
        (release, Vec3::new(-0.16, 0.34, 0.42), 0.30),
        (release + 0.12, Vec3::new(0.16, -0.12, 0.50), 0.45),
        (foot::THROW_TIME, Vec3::new(-0.10, -0.45, 0.20), 0.0),
    ];
    let k = keys.windows(2).position(|w| t < w[1].0).unwrap_or(keys.len() - 2);
    let u = smooth((t - keys[k].0) / (keys[k + 1].0 - keys[k].0));
    let (hand, twist) = (keys[k].1.lerp(keys[k + 1].1, u), keys[k].2 + (keys[k + 1].2 - keys[k].2) * u);
    for &s in spine {
        fig.turn(s, Quat::from_rotation_y(twist / 4.0));
    }
    let weight = smooth(t / 0.08) * (1.0 - smooth((t - release - 0.12) / (foot::THROW_TIME - release - 0.12)));
    // (from the shoulders' middle, so the twist carries it)
    let chest = fig.at(spine[3]).p + Vec3::Y * 0.12;
    let target = chest + Quat::from_rotation_y(twist * 0.5) * hand;
    let now = fig.at(arm.end).p;
    fig.arm_to(arm, now.lerp(target, weight), Vec3::new(-0.8, -0.5, -0.3), weight);
    let held = 1.0 - smooth((t - release + 0.03) / 0.06);
    fig.fingers[1] = bend(&fig.fingers[1], &bend(&FLAT, &BALL, held), weight.max(held));
}
