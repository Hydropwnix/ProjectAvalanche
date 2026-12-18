use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use ssx_assets::particles::{LynxVfx, ParticleNode};

use crate::particles::sim::{EffectInstance, RecordView, SetArena};
use crate::particles::track::{DefCache, textures_of};
use crate::rider::anim::JointRecord;

pub const EFFECT_RECORDS: usize = 0x180;

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptLocator {
    World(JointRecord),
    Joint(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptSwitch {
    On,
    Off,
    Finish,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptEffect {
    pub key: (String, u32),
    pub version: u64,
    pub serial: u64,
    pub system: String,
    pub effect: Option<String>,
    pub locator: ScriptLocator,
    pub node: (Vec3, Quat, Vec3),
    pub switch: ScriptSwitch,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScriptEffectState {
    Shown,
    Finished,
    Failed(String),
}

pub struct RiderJoints<'a> {
    pub records: &'a [JointRecord],
    pub find: &'a dyn Fn(&str) -> Option<usize>,
}

#[derive(Resource, Default)]
pub struct ScriptEffects {
    pub wanted: Vec<ScriptEffect>,
    pub states: BTreeMap<(String, u32), (u64, ScriptEffectState)>,
}

struct Slot {
    want: ScriptEffect,
    node: ParticleNode,
    instance: EffectInstance,
    start: f32,
    stop: f32,
    instant: bool,
    stamped: (u64, ScriptSwitch),
    lost: Option<String>,
}

pub struct Loader<'a> {
    pub root: &'a Path,
    pub defs: &'a mut DefCache,
    pub names: &'a mut Vec<String>,
    pub arena: &'a mut SetArena,
}

#[derive(Default)]
pub struct ScriptSlots {
    slots: Vec<Option<Slot>>,
    free: Vec<usize>,
    failed: BTreeMap<(String, u32), (u64, String)>,
}

fn node_of(w: &ScriptEffect, effect: &str) -> ParticleNode {
    let (s, q, p) = w.node;
    ParticleNode {
        key: 0,
        scale: s.extend(1.0).to_array(),
        position: p.extend(1.0).to_array(),
        orientation: q.to_array(),
        joint_name: match &w.locator {
            ScriptLocator::Joint(j) => j.clone(),
            ScriptLocator::World(_) => String::new(),
        },
        group_name: String::new(),
        lynx: Some(LynxVfx {
            collection: String::new(),
            name: effect.to_owned(),
            path: w.system.clone(),
            definition: effect.to_owned(),
        }),
        behaviour_path: None,
        unk_77e1adcd: 0,
        locator_type: i32::from(matches!(w.locator, ScriptLocator::Joint(_))),
        unk_a20a4677: false,
        unk_d8f68fb4: false,
    }
}

fn stamp(s: ScriptSwitch, clock: f32) -> (f32, f32, bool) {
    match s {
        ScriptSwitch::On => (clock, -1.0, false),
        ScriptSwitch::Off => (-1.0, clock, true),
        ScriptSwitch::Finish => (-1.0, clock, false),
    }
}

impl ScriptSlots {
    pub fn instances(&mut self) -> impl Iterator<Item = &mut EffectInstance> {
        self.slots.iter_mut().flatten().map(|s| &mut s.instance)
    }

    pub(super) fn apply<'a>(
        &'a mut self,
        records: &'a [Option<RecordView>],
    ) -> impl Iterator<Item = (&'a mut EffectInstance, &'a RecordView)> {
        self.slots.iter_mut().zip(records).filter_map(|(s, r)| Some((&mut s.as_mut()?.instance, r.as_ref()?)))
    }

    pub fn converge(&mut self, wanted: &[ScriptEffect], cx: Loader<'_>, clock: f32, bound: usize) -> Vec<String> {
        let Loader { root, defs, names, arena } = cx;
        let mut log = Vec::new();
        let by_key: BTreeMap<&(String, u32), &ScriptEffect> = wanted.iter().map(|w| (&w.key, w)).collect();
        let mut freed = Vec::new();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|s| !by_key.contains_key(&s.want.key)) {
                let s = slot.take().expect("checked");
                arena.release(s.instance);
                log.push(format!("script effect {}#{} removed", s.want.key.0, s.want.key.1));
                freed.push(i);
            }
        }
        self.failed.retain(|k, _| by_key.contains_key(k));
        for w in wanted {
            if let Some(s) = self.slots.iter_mut().flatten().find(|s| s.want.key == w.key) {
                if (w.serial, w.switch) != s.stamped {
                    (s.start, s.stop, s.instant) = stamp(w.switch, clock);
                    s.stamped = (w.serial, w.switch);
                }
                if s.want.locator != w.locator || s.want.node != w.node {
                    let effect = s.node.lynx.as_ref().map_or_else(String::new, |l| l.definition.clone());
                    s.node = node_of(w, &effect);
                    s.lost = None;
                }
                s.want = w.clone();
                continue;
            }
            if self.failed.get(&w.key).is_some_and(|(v, _)| *v == w.version) {
                continue;
            }
            let live = self.slots.iter().flatten().count();
            // PORT(choice): a script's effect binds only while the level's own effects and the scripts' together hold
            // fewer than the manager's 0x180 records, and the level's own are never refused for a script's (they bind
            // whatever the scripts hold), so a package cannot take an effect from the level. The console bound in the
            // order the effects came: the first free of the 384 records, none past them (0x8295B1E4-0x8295B31C).
            if bound + live >= EFFECT_RECORDS {
                let why =
                    format!("the game binds at most {EFFECT_RECORDS} effect records ({} are bound)", bound + live);
                self.failed.insert(w.key.clone(), (w.version, why));
                continue;
            }
            let made = (|| -> anyhow::Result<(ParticleNode, EffectInstance)> {
                let effect = match &w.effect {
                    Some(e) => e.clone(),
                    None => defs.first_effect(root, &w.system)?,
                };
                let node = node_of(w, &effect);
                let (def, _) = defs.node(root, &node)?;
                textures_of(&def, names);
                Ok((node, EffectInstance::new(def, arena)))
            })();
            match made {
                Ok((node, instance)) => {
                    let (start, stop, instant) = stamp(w.switch, clock);
                    log.push(format!(
                        "script effect {}#{}: {} {} at clock {clock:.3}",
                        w.key.0,
                        w.key.1,
                        w.system,
                        node.lynx.as_ref().map_or("", |l| l.definition.as_str())
                    ));
                    let slot = Slot {
                        want: w.clone(),
                        node,
                        instance,
                        start,
                        stop,
                        instant,
                        stamped: (w.serial, w.switch),
                        lost: None,
                    };
                    match self.free.pop() {
                        Some(i) => self.slots[i] = Some(slot),
                        None => self.slots.push(Some(slot)),
                    }
                }
                Err(e) => {
                    log.push(format!("script effect {}#{} not made: {e:#}", w.key.0, w.key.1));
                    self.failed.insert(w.key.clone(), (w.version, format!("{e:#}")));
                }
            }
        }
        self.free.extend(freed);
        log
    }

    pub fn records(&mut self, joints: Option<RiderJoints<'_>>, blend: &[(u8, f32)]) -> Vec<Option<RecordView>> {
        self.slots
            .iter_mut()
            .map(|slot| {
                let s = slot.as_mut()?;
                let locator = match &s.want.locator {
                    ScriptLocator::World(j) => *j,
                    ScriptLocator::Joint(name) => {
                        let found = joints.as_ref().and_then(|j| j.records.get((j.find)(name)?).copied());
                        match found {
                            Some(j) => j,
                            None => {
                                if joints.is_some() {
                                    s.lost = Some(format!("the local rider's rig has no joint {name}"));
                                }
                                return None;
                            }
                        }
                    }
                };
                s.lost = None;
                let (scale, rotation, position) = crate::particles::rider::compose(&locator, &s.node);
                Some(RecordView {
                    scale,
                    rotation,
                    position,
                    start: s.start,
                    stop: s.stop,
                    instant_off: s.instant,
                    ao: 1.0,
                    blend: blend.to_vec(),
                })
            })
            .collect()
    }

    pub fn states(&self, arena: &SetArena) -> BTreeMap<(String, u32), (u64, ScriptEffectState)> {
        let mut out: BTreeMap<_, _> =
            self.failed.iter().map(|(k, (v, why))| (k.clone(), (*v, ScriptEffectState::Failed(why.clone())))).collect();
        for s in self.slots.iter().flatten() {
            let state = match &s.lost {
                Some(why) => ScriptEffectState::Failed(why.clone()),
                None if s.want.switch == ScriptSwitch::Finish
                    && !matches!(s.instance.state, 0 | 1)
                    && s.instance.sets.iter().all(|&i| arena.sets[i].particles.is_empty()) =>
                {
                    ScriptEffectState::Finished
                }
                None => ScriptEffectState::Shown,
            };
            out.insert(s.want.key.clone(), (s.want.version, state));
        }
        out
    }
}
