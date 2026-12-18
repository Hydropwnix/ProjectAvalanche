use ssx_assets::anim_eval::curve_weight;
use ssx_physics::tags::{BoolTag, FloatTag, TagEvent, TagTracker, TagWindow};

use super::tutorial::{step_local, step_world};
use super::{
    CameraPresets, Channels, GraphState, Inputs, Shared, Variant, Variant15, blend, step, step_15p, step_death,
    step_reverse,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Node {
    Conduit,
    Ground,
    Airborne,
    Grind,
    Death,
    ReverseConduit,
    ReverseGround,
    ReverseDeath,
    P15Conduit,
    P15Ground,
    P15Airborne,
    P15Rails,
    P15Wipeout,
    P15Heli,
    P15Death,
    FarConduit,
    FarGround,
    FarAirborne,
    FarDeath,
    TutConduit,
    TutWorld,
    TutLocal,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Signals {
    pub in_air: bool,
    pub grinding: bool,
    pub wipeout: bool,
    pub dead: bool,
    pub heli_active: bool,
    pub local_enabled: bool,
}

impl Signals {
    pub fn of(s: &Shared, i: &Inputs) -> Self {
        Self {
            in_air: s.in_air,
            grinding: i.grinding,
            wipeout: i.wipeout,
            dead: i.dead,
            heli_active: i.heli_interact && i.heli_time > -60.0 && i.heli_time < 15.0,
            local_enabled: i.tutorial.values.local_enabled,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Cut,
    Default,
}

const FADE_TICKS: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TagVar {
    PlayerOffsetY,
    EnableMetaBlending,
    Handycam,
    TransitionTriggered,
    TransitionSpeedSet,
    BigAir,
    HingeDistance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TagValue {
    Bool(BoolTag),
    Float(FloatTag),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamTag {
    var: TagVar,
    window: TagWindow,
    value: TagValue,
}

const fn bool_tag(var: TagVar, value: bool, always: bool) -> CamTag {
    let duration = if always { 32767.0 } else { 0.0 };
    let tag = BoolTag { value, mode: 1, reset: None };
    CamTag { var, window: TagWindow::new(0.0, duration, always), value: TagValue::Bool(tag) }
}

const fn bool_tag_reset(var: TagVar, value: bool, reset: bool) -> CamTag {
    let tag = BoolTag { value, mode: 1, reset: Some(reset) };
    CamTag { var, window: TagWindow::new(0.0, 32767.0, true), value: TagValue::Bool(tag) }
}

const fn float_tag(var: TagVar, value: f32, duration: f32, reset: Option<f32>) -> CamTag {
    let tag = FloatTag { value, mode: 1, reset, spline: 1.0 };
    CamTag { var, window: TagWindow::new(0.0, duration, false), value: TagValue::Float(tag) }
}

const SPEED_DEFAULT: Option<f32> = Some(0.300_7);
const OFFSET_DEFAULT: Option<f32> = Some(CameraPresets::DISC.player_offset_y);
const HANDYCAM_DEFAULT: bool = CameraPresets::DISC.handycam;

const TRIGGERED: CamTag = bool_tag(TagVar::TransitionTriggered, true, false);
const SPEED_IN: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.1, 0.0, SPEED_DEFAULT);
const SPEED_BACK: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.1, 0.0, None);
const SPEED_DEATH: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.8, 0.0, None);
const SPEED_DEATH_GRIND: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.65, 0.0, None);
const BIG_AIR: CamTag = bool_tag(TagVar::BigAir, false, false);
const SPEED_15P_AIR: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.05, 0.0, SPEED_DEFAULT);
const SPEED_15P_GROUND: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.3, 0.0, SPEED_DEFAULT);
const SPEED_15P_WIPEOUT: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.2, 0.0, SPEED_DEFAULT);
const SPEED_FAR_AIR: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.1, 0.0, None);
const SPEED_FAR_GROUND: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.3, 0.0, SPEED_DEFAULT);
const SPEED_TUTORIAL_LOCAL: CamTag = float_tag(TagVar::TransitionSpeedSet, 0.01, 0.0, None);

fn node_tags(n: Node) -> &'static [CamTag] {
    const GROUND: [CamTag; 1] = [float_tag(TagVar::PlayerOffsetY, 0.3, 1.0, OFFSET_DEFAULT)];
    const DEATH: [CamTag; 1] = [bool_tag(TagVar::EnableMetaBlending, false, true)];
    const FAR_GROUND: [CamTag; 2] = [
        bool_tag_reset(TagVar::Handycam, false, HANDYCAM_DEFAULT),
        float_tag(TagVar::PlayerOffsetY, 0.3, 1.0, OFFSET_DEFAULT),
    ];
    match n {
        Node::Ground => &GROUND,
        Node::Death | Node::ReverseDeath | Node::P15Death | Node::FarDeath => &DEATH,
        Node::FarGround => &FAR_GROUND,
        _ => &[],
    }
}

const HINGE: CamTag = float_tag(TagVar::HingeDistance, 13.0, 1.0, None);
const HINGE_FAR: CamTag = float_tag(TagVar::HingeDistance, 24.0, 1.0, None);

pub const TUTORIAL_NODE_TAGS: &[CamTag] = &[bool_tag_reset(TagVar::EnableMetaBlending, false, true), HINGE];
pub const NORMAL_NODE_TAGS: &[CamTag] = &[bool_tag_reset(TagVar::Handycam, true, HANDYCAM_DEFAULT), HINGE];
pub const REVERSE_NODE_TAGS: &[CamTag] = &[HINGE];
pub const P15_NODE_TAGS: &[CamTag] = &[HINGE];
pub const FAR_NODE_TAGS: &[CamTag] = &[HINGE_FAR];

#[derive(Clone, Debug, Default)]
pub struct CameraNodeTags {
    current: Option<TagSet>,
    time: f32,
    updated: bool,
    released: Vec<TagSet>,
}

impl CameraNodeTags {
    pub fn entered(tags: &'static [CamTag]) -> Self {
        Self { current: TagSet::new(tags), ..Self::default() }
    }

    pub fn take(&mut self, tags: &'static [CamTag], left: &mut Flow) {
        if let Some(mut old) = self.current.take() {
            if !self.updated {
                old.update(self.time);
            }
            self.released.push(old);
        }
        self.released.extend(left.drain_tag_sets());
        (self.current, self.time, self.updated) = (TagSet::new(tags), 0.0, false);
    }

    pub fn update(&mut self, dt: f32) {
        if let Some(t) = &mut self.current {
            t.update(self.time);
        }
        self.updated = true;
        self.time += dt;
    }

    pub fn monitor(&mut self, flow: &mut Flow, s: &mut Shared, p: &CameraPresets) {
        flow.monitor_exits(s, p);
        for t in self.current.iter_mut().chain(self.released.iter_mut()) {
            t.monitor_exit(s, p);
        }
        flow.monitor_runs(s, p);
        for t in self.current.iter_mut() {
            t.monitor_run(s, p);
        }
        self.released.retain_mut(|t| {
            t.monitor_run(s, p);
            t.processed
        });
    }
}

#[derive(Clone, Debug)]
struct TagSet {
    tags: &'static [CamTag],
    tracker: TagTracker,
    saved: Vec<f32>,
    updated: bool,
    registered: bool,
    processed: bool,
}

impl TagSet {
    fn new(tags: &'static [CamTag]) -> Option<Self> {
        let windows: Vec<TagWindow> = tags.iter().map(|t| t.window).collect();
        (!tags.is_empty()).then(|| Self {
            tags,
            tracker: TagTracker::new(&windows),
            saved: vec![0.0; tags.len()],
            updated: false,
            registered: false,
            processed: false,
        })
    }

    fn update(&mut self, t: f32) {
        self.updated = true;
        self.registered |= self.tracker.update(t);
    }

    fn monitor_exit(&mut self, s: &mut Shared, p: &CameraPresets) {
        if !self.registered && self.processed && !self.updated {
            for (i, e) in self.tracker.exit() {
                apply_tag(&self.tags[i], e, &mut self.saved[i], s, p);
            }
        }
    }

    fn monitor_run(&mut self, s: &mut Shared, p: &CameraPresets) {
        let events = if self.registered { self.tracker.process() } else { Vec::new() };
        (self.processed, self.registered, self.updated) = (self.registered, false, false);
        for (i, e) in events {
            apply_tag(&self.tags[i], e, &mut self.saved[i], s, p);
        }
    }
}

fn apply_tag(t: &CamTag, e: TagEvent, saved: &mut f32, s: &mut Shared, p: &CameraPresets) {
    fn on_bool(tag: &BoolTag, e: TagEvent, var: &mut bool, saved: &mut f32) {
        let mut sv = *saved != 0.0;
        tag.on(e, var, &mut sv);
        *saved = f32::from(u8::from(sv));
    }
    match (t.var, t.value) {
        (TagVar::EnableMetaBlending, TagValue::Bool(b)) => on_bool(&b, e, &mut s.enable_meta_blending, saved),
        (TagVar::Handycam, TagValue::Bool(b)) => {
            on_bool(&BoolTag { reset: b.reset.map(|_| p.handycam), ..b }, e, &mut s.handycam, saved)
        }
        (TagVar::TransitionTriggered, TagValue::Bool(b)) => on_bool(&b, e, &mut s.transition_triggered, saved),
        (TagVar::BigAir, TagValue::Bool(b)) => on_bool(&b, e, &mut s.big_air, saved),
        (TagVar::PlayerOffsetY, TagValue::Float(f)) => {
            FloatTag { reset: f.reset.map(|_| p.player_offset_y), ..f }.on(e, &mut s.player_offset_y, saved)
        }
        (TagVar::TransitionSpeedSet, TagValue::Float(f)) => f.on(e, &mut s.transition_speed_set, saved),
        (TagVar::HingeDistance, TagValue::Float(f)) => f.on(e, &mut s.hinge_distance, saved),
        _ => {}
    }
}

fn occurred_signal(n: Node) -> bool {
    matches!(n, Node::TutWorld | Node::TutLocal)
}

fn entry_ok(n: Node, g: &Signals) -> bool {
    match n {
        Node::Airborne => !g.wipeout && !g.grinding,
        Node::Death | Node::ReverseDeath | Node::P15Death | Node::FarDeath => g.dead,
        Node::FarAirborne => g.in_air && !g.wipeout && !g.dead,
        Node::FarGround => !g.dead,
        Node::TutWorld | Node::TutLocal => !g.dead,
        _ => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Take {
    pub to: Node,
    pub blend: Blend,
    pub(super) tags: &'static [CamTag],
}

pub fn choose(node: Node, g: &Signals) -> Option<Take> {
    use Blend::{Cut, Default};
    let pick = |list: &[(Node, bool, Blend, &'static [CamTag])]| {
        list.iter().find(|t| t.1 && entry_ok(t.0, g)).map(|&(to, _, blend, tags)| Take { to, blend, tags })
    };
    let (air, grind, wipe) = (g.in_air, g.grinding, g.wipeout);
    match node {
        Node::Conduit => pick(&[
            (Node::Grind, grind && !air && !wipe, Default, &[TRIGGERED, SPEED_IN]),
            (Node::Airborne, air && !grind && !wipe, Cut, &[TRIGGERED, SPEED_IN, BIG_AIR]),
            (Node::Death, true, Cut, &[TRIGGERED, SPEED_DEATH_GRIND]),
            (Node::Ground, true, Cut, &[SPEED_IN, TRIGGERED]),
        ]),
        Node::Ground => pick(&[
            (Node::Conduit, grind && !wipe && !air, Default, &[]),
            (Node::Conduit, air && !wipe && !grind, Default, &[]),
            (Node::Death, true, Cut, &[SPEED_DEATH, TRIGGERED]),
        ]),
        Node::Airborne => pick(&[
            (Node::Death, true, Cut, &[TRIGGERED, SPEED_DEATH]),
            (Node::Conduit, !air, Cut, &[SPEED_BACK, TRIGGERED]),
        ]),
        Node::Grind => pick(&[
            (Node::Death, true, Default, &[SPEED_DEATH_GRIND, TRIGGERED]),
            (Node::Conduit, !grind, Default, &[]),
        ]),
        Node::Death => pick(&[(Node::Conduit, !g.dead, Cut, &[])]),
        Node::ReverseConduit => {
            pick(&[(Node::ReverseDeath, true, Default, &[]), (Node::ReverseGround, true, Cut, &[])])
        }
        Node::ReverseGround => pick(&[(Node::ReverseDeath, true, Default, &[])]),
        Node::ReverseDeath => None,
        Node::P15Conduit => pick(&[
            (Node::P15Heli, g.heli_active && !wipe && !grind, Default, &[TRIGGERED, SPEED_15P_AIR]),
            (Node::P15Airborne, air && !wipe && !grind, Cut, &[TRIGGERED, SPEED_15P_AIR]),
            (Node::P15Wipeout, wipe && !air && !grind, Cut, &[TRIGGERED, SPEED_15P_WIPEOUT]),
            (Node::P15Rails, grind && !air && !wipe, Cut, &[SPEED_15P_GROUND, TRIGGERED]),
            (Node::P15Ground, !air && !wipe && !grind, Cut, &[TRIGGERED, SPEED_15P_GROUND]),
            (Node::P15Death, true, Cut, &[TRIGGERED, SPEED_DEATH_GRIND]),
        ]),
        Node::P15Airborne => pick(&[
            (Node::P15Conduit, !air, Cut, &[]),
            (Node::P15Conduit, g.heli_active, Default, &[]),
            (Node::P15Death, true, Cut, &[SPEED_DEATH, TRIGGERED]),
        ]),
        Node::P15Heli => {
            pick(&[(Node::P15Conduit, !g.heli_active, Default, &[]), (Node::P15Death, true, Default, &[])])
        }
        Node::P15Ground => pick(&[
            (Node::P15Conduit, grind || wipe || air, Cut, &[]),
            (Node::P15Death, true, Cut, &[SPEED_DEATH, TRIGGERED]),
        ]),
        Node::P15Rails => {
            pick(&[(Node::P15Conduit, !grind, Cut, &[]), (Node::P15Death, true, Cut, &[TRIGGERED, SPEED_DEATH_GRIND])])
        }
        Node::P15Wipeout => {
            pick(&[(Node::P15Conduit, !wipe, Cut, &[]), (Node::P15Death, true, Cut, &[TRIGGERED, SPEED_DEATH_GRIND])])
        }
        Node::P15Death => pick(&[(Node::P15Conduit, !g.dead, Cut, &[])]),
        Node::FarConduit => pick(&[
            (Node::FarDeath, true, Cut, &[SPEED_DEATH_GRIND, TRIGGERED]),
            (Node::FarAirborne, true, Cut, &[TRIGGERED, BIG_AIR, SPEED_FAR_AIR]),
            (Node::FarGround, true, Cut, &[SPEED_FAR_GROUND, TRIGGERED]),
        ]),
        Node::FarGround => pick(&[
            (Node::FarDeath, true, Cut, &[SPEED_DEATH_GRIND, TRIGGERED]),
            (Node::FarAirborne, true, Cut, &[SPEED_FAR_AIR, BIG_AIR, TRIGGERED]),
        ]),
        Node::FarAirborne => pick(&[
            (Node::FarDeath, true, Cut, &[SPEED_DEATH_GRIND, TRIGGERED]),
            (Node::FarConduit, !air, Cut, &[TRIGGERED, SPEED_DEATH_GRIND]),
        ]),
        Node::FarDeath => pick(&[(Node::FarConduit, !g.dead, Cut, &[])]),
        Node::TutConduit => pick(&[
            (Node::TutLocal, g.local_enabled, Cut, &[SPEED_TUTORIAL_LOCAL, TRIGGERED]),
            (Node::TutWorld, !g.local_enabled, Cut, &[SPEED_BACK, TRIGGERED]),
        ]),
        Node::TutWorld => pick(&[(Node::TutConduit, g.local_enabled, Cut, &[])]),
        Node::TutLocal => pick(&[(Node::TutConduit, !g.local_enabled, Cut, &[])]),
    }
}

#[derive(Clone, Debug)]
pub struct NodeInst {
    pub node: Node,
    graph: GraphState,
    fade: Option<Box<Fade>>,
    time: f32,
    trans_time: f32,
    updated: bool,
    tags: Option<TagSet>,
    trans: Vec<TagSet>,
}

#[derive(Clone, Debug)]
struct Fade {
    elapsed: f32,
    old: NodeInst,
}

fn run(node: Node, graph: &mut GraphState, s: &mut Shared, i: &Inputs, rig: &Channels, dt: f32) -> Channels {
    let camera_pos = s.camera_pos;
    match node {
        Node::Conduit | Node::Ground => step(Variant::Ground, graph, s, i, dt),
        Node::Airborne => step(Variant::Air, graph, s, i, dt),
        Node::Grind => step(Variant::Grind, graph, s, i, dt),
        Node::Death | Node::ReverseDeath | Node::P15Death | Node::FarDeath => step_death(s, i, rig),
        Node::FarConduit | Node::FarGround => step(Variant::FarGround, graph, s, i, dt),
        Node::FarAirborne => step(Variant::FarAir, graph, s, i, dt),
        Node::ReverseConduit | Node::ReverseGround => step_reverse(s, i),
        Node::P15Conduit | Node::P15Ground => step_15p(Variant15::Ground, graph, s, i, camera_pos, dt),
        Node::P15Airborne => step_15p(Variant15::Air, graph, s, i, camera_pos, dt),
        Node::P15Rails => step_15p(Variant15::Rails, graph, s, i, camera_pos, dt),
        Node::P15Wipeout => step_15p(Variant15::Wipeout, graph, s, i, camera_pos, dt),
        Node::P15Heli => step_15p(Variant15::Heli, graph, s, i, camera_pos, dt),
        Node::TutWorld => step_world(&mut graph.tutorial, s, i, rig, dt),
        Node::TutConduit | Node::TutLocal => step_local(&mut graph.tutorial, s, i, rig, dt),
    }
}

impl NodeInst {
    fn new(node: Node) -> Self {
        Self {
            node,
            graph: GraphState::default(),
            fade: None,
            time: 0.0,
            trans_time: 0.0,
            updated: false,
            tags: TagSet::new(node_tags(node)),
            trans: Vec::new(),
        }
    }

    fn release_into(mut self, out: &mut Vec<TagSet>) {
        self.drain_into(out);
    }

    fn drain_into(&mut self, out: &mut Vec<TagSet>) {
        out.extend(self.tags.take());
        out.append(&mut self.trans);
        if let Some(f) = &mut self.fade {
            f.old.drain_into(out);
        }
    }

    fn take(&mut self, tags: &'static [CamTag]) {
        self.trans.extend(TagSet::new(tags));
        if !self.updated
            && let Some(t) = &mut self.tags
        {
            t.update(self.time);
        }
        for t in &mut self.trans {
            t.update(self.trans_time);
        }
    }

    fn update_tags(&mut self, dt: f32) {
        for t in &mut self.trans {
            t.update(self.trans_time);
        }
        if let Some(t) = &mut self.tags {
            t.update(self.time);
        }
        self.updated = true;
        if !self.trans.is_empty() {
            self.trans_time += dt;
        }
        self.time += dt;
    }

    fn monitor_exits(&mut self, s: &mut Shared, p: &CameraPresets) {
        for t in self.tags.iter_mut().chain(self.trans.iter_mut()) {
            t.monitor_exit(s, p);
        }
        if let Some(f) = &mut self.fade {
            f.old.monitor_exits(s, p);
        }
    }

    fn monitor_runs(&mut self, s: &mut Shared, p: &CameraPresets) {
        for t in self.tags.iter_mut().chain(self.trans.iter_mut()) {
            t.monitor_run(s, p);
        }
        if let Some(f) = &mut self.fade {
            f.old.monitor_runs(s, p);
        }
    }

    #[cfg(test)]
    pub fn depth(&self) -> usize {
        self.fade.as_ref().map_or(0, |f| 1 + f.old.depth())
    }

    fn update(&mut self, s: &mut Shared, i: &Inputs, rig: &Channels, dt: f32, released: &mut Vec<TagSet>) -> Channels {
        if self.fade.as_ref().is_some_and(|f| FADE_TICKS - f.elapsed <= dt)
            && let Some(f) = self.fade.take()
        {
            f.old.release_into(released);
        }
        let mut w = 0.0;
        if let Some(f) = self.fade.as_mut() {
            f.elapsed = (f.elapsed + dt.max(0.0)).min(FADE_TICKS);
            w = curve_weight(f.elapsed / FADE_TICKS, 0);
        }
        if w <= 0.01
            && let Some(f) = self.fade.take()
        {
            f.old.release_into(released);
        }
        let new = run(self.node, &mut self.graph, s, i, rig, dt);
        let out = match self.fade.as_mut() {
            Some(f) => blend(&new, &f.old.update(s, i, rig, dt, released), w),
            None => new,
        };
        self.update_tags(dt);
        out
    }
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub current: NodeInst,
    released: Vec<TagSet>,
    exited: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self::at(Node::Conduit)
    }
}

impl Flow {
    fn at(node: Node) -> Self {
        Self { current: NodeInst::new(node), released: Vec::new(), exited: false }
    }

    pub fn reverse() -> Self {
        Self::at(Node::ReverseConduit)
    }

    pub fn far() -> Self {
        Self::at(Node::FarConduit)
    }

    pub fn cam15p() -> Self {
        Self::at(Node::P15Conduit)
    }

    pub fn tutorial() -> Self {
        Self::at(Node::TutConduit)
    }

    pub fn exit(&mut self, s: &mut Shared) {
        if self.exited {
            return;
        }
        self.exited = true;
        if occurred_signal(self.current.node) {
            s.transition_occurred = false;
        }
    }

    pub fn update(&mut self, s: &mut Shared, i: &Inputs, rig: &Channels, dt: f32) -> Channels {
        let g = Signals::of(s, i);
        for _ in 0..25 {
            let Some(Take { to, blend, tags }) = choose(self.current.node, &g).filter(|_| !self.exited) else { break };
            let mut old = std::mem::replace(&mut self.current, NodeInst::new(to));
            old.take(tags);
            if occurred_signal(old.node) {
                s.transition_occurred = false;
            }
            if occurred_signal(to) {
                s.transition_occurred = true;
            }
            if blend == Blend::Default {
                self.current.fade = Some(Box::new(Fade { elapsed: 0.0, old }));
            } else {
                old.release_into(&mut self.released);
            }
        }
        self.current.update(s, i, rig, dt, &mut self.released)
    }

    #[cfg(test)]
    pub fn monitor(&mut self, s: &mut Shared, p: &CameraPresets) {
        self.monitor_exits(s, p);
        self.monitor_runs(s, p);
    }

    pub fn monitor_exits(&mut self, s: &mut Shared, p: &CameraPresets) {
        self.current.monitor_exits(s, p);
        for t in &mut self.released {
            t.monitor_exit(s, p);
        }
    }

    pub fn monitor_runs(&mut self, s: &mut Shared, p: &CameraPresets) {
        self.current.monitor_runs(s, p);
        self.released.retain_mut(|t| {
            t.monitor_run(s, p);
            t.processed
        });
    }

    fn drain_tag_sets(&mut self) -> Vec<TagSet> {
        let mut sets = std::mem::take(&mut self.released);
        self.current.drain_into(&mut sets);
        sets
    }
}
