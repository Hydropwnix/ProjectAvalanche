use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::math::Affine3A;
use bevy::prelude::*;
use ssx_assets::track_lights::{LightShape, SceneLight};
use ssx_content::ContentId;
use ssx_script::host::game::GameFrame;
use ssx_script::host::game::place::{
    HintReport, LightKind, LightSpec, Node, Place, PlaceReport, PlaceSpec, PlaceSync, PlacedFrame, SCRIPT_LIGHTS,
    SCRIPT_MODELS, Switch, WantedHint, WantedPlace,
};
use ssx_ui::game::fe::tutorial_pause;

use crate::particles::scripted::{ScriptEffect, ScriptEffectState, ScriptEffects, ScriptLocator, ScriptSwitch};
use crate::render::lighting::local::{DynamicLight, DynamicLocalLights, LevelScriptLights, ScriptLightReserve};
use crate::render::objects::{ScriptLook, ScriptModel, ScriptModelReserve, ScriptObjectState, ScriptObjects};
use crate::rider::anim::JointRecord;

struct Hint {
    tag: u64,
}

#[derive(Default)]
pub(in crate::script) struct Placements {
    wanted: Option<Arc<PlaceSync>>,
    hints: BTreeMap<(String, u64), Hint>,
    next_tag: u64,
    light_reports: BTreeMap<(String, u32), (u64, PlaceReport)>,
    look_misses: BTreeMap<(String, u32), u64>,
    frame: PlacedFrame,
    pub(super) movies: super::movie::Movies,
}

impl Placements {
    pub(in crate::script) fn take(&mut self, wanted: Option<Arc<PlaceSync>>) {
        if let Some(w) = wanted {
            self.wanted = Some(w);
        }
    }

    pub(in crate::script) fn clear(&mut self) {
        self.wanted = None;
        self.light_reports.clear();
        self.look_misses.clear();
        self.movies.clear();
    }

    pub(super) fn fill(&mut self, f: &mut GameFrame) {
        let mut frame = std::mem::take(&mut self.frame);
        frame.places.extend(std::mem::take(&mut self.light_reports));
        frame.movies = self.movies.reports.clone();
        f.placed = Arc::new(frame);
    }
}

fn of_level(wanted: Option<&Arc<PlaceSync>>, level: Option<u64>) -> (&[WantedPlace], &[WantedHint]) {
    match wanted {
        Some(w) if w.level.is_some() && w.level == level => (&w.places, &w.hints),
        _ => (&[], &[]),
    }
}

fn node_of(n: &Node) -> (Vec3, Quat, Vec3) {
    let [x, y, z] = n.rotation.map(f32::to_radians);
    (Vec3::splat(n.scale), Quat::from_euler(EulerRot::YXZ, y, x, z), Vec3::from_array(n.position))
}

fn locator_key(object: &ContentId, near: [f32; 3]) -> (ContentId, [u32; 3]) {
    (object.clone(), near.map(f32::to_bits))
}

fn world_of(place: &Place, objects: &ScriptObjects) -> Result<Option<JointRecord>, String> {
    match place {
        Place::At(p) => Ok(Some(JointRecord { s: Vec3::ONE, q: Quat::IDENTITY, p: Vec3::from_array(*p) })),
        Place::Object { object, near } => match objects.located.get(&locator_key(object, *near)) {
            Some(Some(t)) => Ok(Some(JointRecord { s: t.scale, q: t.rotation, p: t.translation })),
            Some(None) => Err(format!("{object}: no placement of it in this level")),
            None => Ok(None),
        },
        Place::Rider { .. } => Ok(None),
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub(in crate::script) struct Targets<'w> {
    inbox: Option<Res<'w, crate::script::snapshot::Inbox>>,
    effects: ResMut<'w, ScriptEffects>,
    objects: ResMut<'w, ScriptObjects>,
    light_reserve: ResMut<'w, ScriptLightReserve>,
    model_reserve: ResMut<'w, ScriptModelReserve>,
    ui: ResMut<'w, crate::shell::game_mode::GameUiRes>,
    images: ResMut<'w, Assets<Image>>,
    shown: ResMut<'w, crate::ui::UiViewImages>,
    bridge: Res<'w, crate::script::ScriptBridge>,
    time: Res<'w, Time>,
}

pub(in crate::script) fn run(mut l2: ResMut<super::Level2>, mut t: Targets) {
    let l2 = &mut *l2;
    let (lights, models) = if l2.api >= 2 { (SCRIPT_LIGHTS as u32, SCRIPT_MODELS) } else { (0, 0) };
    if t.light_reserve.0 != lights {
        t.light_reserve.0 = lights;
    }
    if t.model_reserve.0 != models {
        t.model_reserve.0 = models;
    }
    if models > 0 {
        crate::render::objects::keys::prefetch(t.bridge.content.big_root());
    }
    let level = t.inbox.as_ref().and_then(|i| i.level());
    let p = &mut l2.place;
    let wanted = p.wanted.clone();
    let (places, hints) = of_level(wanted.as_ref(), level);
    hand_on(places, &mut t.effects, &mut t.objects);
    let mut frame = PlacedFrame::default();
    for w in places {
        let key = (w.package.clone(), w.n);
        let report = match &w.spec {
            PlaceSpec::Effect(e) => match (world_of(&e.place, &t.objects), t.effects.states.get(&key)) {
                (Err(why), _) => Some((w.version, PlaceReport::Failed(why))),
                (_, Some((v, s))) => Some((
                    *v,
                    match s {
                        ScriptEffectState::Shown => PlaceReport::Shown,
                        ScriptEffectState::Finished => PlaceReport::Finished,
                        ScriptEffectState::Failed(why) => PlaceReport::Failed(why.clone()),
                    },
                )),
                _ => None,
            },
            PlaceSpec::Look(_) => {
                t.objects.states.get(&key).map(|(v, s)| (*v, look_report(&key, *v, s, &mut p.look_misses)))
            }
            PlaceSpec::Model(_) => t.objects.states.get(&key).map(|(v, s)| {
                (
                    *v,
                    match s {
                        ScriptObjectState::Loading => PlaceReport::Loading,
                        ScriptObjectState::Shown => PlaceReport::Shown,
                        ScriptObjectState::Failed(why) => PlaceReport::Failed(why.clone()),
                    },
                )
            }),
            PlaceSpec::Light(_) => None,
        };
        if let Some(r) = report {
            frame.places.insert(key, r);
        }
    }
    p.look_misses.retain(|k, _| places.iter().any(|w| w.package == k.0 && w.n == k.1));
    frame.hints = follow_hints(&mut p.hints, &mut p.next_tag, hints, &mut t.ui.0);
    p.frame = frame;
    let wanted_movies = wanted.as_ref().map_or(&[][..], |w| &w.movies[..]);
    let content = Some(&t.bridge.content);
    p.movies.run(wanted_movies, content, &mut t.images, f64::from(t.time.delta_secs()), &mut t.shown);
}

fn look_report(
    key: &(String, u32),
    version: u64,
    state: &ScriptObjectState,
    misses: &mut BTreeMap<(String, u32), u64>,
) -> PlaceReport {
    match state {
        ScriptObjectState::Loading => PlaceReport::Loading,
        ScriptObjectState::Shown => PlaceReport::Shown,
        ScriptObjectState::Failed(why) => {
            if misses.insert(key.clone(), version) != Some(version) {
                warn!("scripts: [{}] place.objectLook: {why}", key.0);
            }
            PlaceReport::Shown
        }
    }
}

fn hand_on(places: &[WantedPlace], effects: &mut ScriptEffects, objects: &mut ScriptObjects) {
    let mut wanted = Vec::new();
    let (mut models, mut looks, mut locators) = (Vec::new(), Vec::new(), Vec::new());
    for w in places {
        let key = (w.package.clone(), w.n);
        match &w.spec {
            PlaceSpec::Effect(e) => {
                if let Place::Object { object, near } = &e.place {
                    locators.push((object.clone(), Vec3::from_array(*near)));
                }
                let locator = match &e.place {
                    Place::Rider { joint } => ScriptLocator::Joint(joint.clone()),
                    place => match world_of(place, objects) {
                        Ok(Some(j)) => ScriptLocator::World(j),
                        _ => continue,
                    },
                };
                wanted.push(ScriptEffect {
                    key,
                    version: w.version,
                    serial: w.serial,
                    system: e.particles.to_string(),
                    effect: e.effect.clone(),
                    locator,
                    node: node_of(&e.node),
                    switch: match w.switch {
                        Switch::On => ScriptSwitch::On,
                        Switch::Off => ScriptSwitch::Off,
                        Switch::Finish => ScriptSwitch::Finish,
                    },
                });
            }
            PlaceSpec::Light(l) => {
                if let Place::Object { object, near } = &l.place {
                    locators.push((object.clone(), Vec3::from_array(*near)));
                }
            }
            PlaceSpec::Model(m) => {
                let [x, y, z] = m.rotation.map(f32::to_radians);
                models.push(ScriptModel {
                    key,
                    version: w.version,
                    object: m.object.clone(),
                    transform: Transform {
                        translation: Vec3::from_array(m.at),
                        rotation: Quat::from_euler(EulerRot::YXZ, y, x, z),
                        scale: Vec3::from_array(m.scale),
                    },
                    ao: m.ao,
                    shown: w.switch == Switch::On,
                });
            }
            PlaceSpec::Look(l) => looks.push(ScriptLook {
                key,
                version: w.version,
                object: l.object.clone(),
                near: l.near.map(|(p, r)| (Vec3::from_array(p), r)),
                ao: l.ao.filter(|_| w.switch == Switch::On),
                visible: l.visible.filter(|_| w.switch == Switch::On),
            }),
        }
    }
    locators.dedup();
    if effects.wanted != wanted {
        effects.wanted = wanted;
    }
    if objects.models != models {
        objects.models = models;
    }
    if objects.looks != looks {
        objects.looks = looks;
    }
    if objects.locators != locators {
        objects.locators = locators;
    }
}

fn follow_hints(
    held: &mut BTreeMap<(String, u64), Hint>,
    next_tag: &mut u64,
    wanted: &[WantedHint],
    ui: &mut ssx_ui::game::GameUi,
) -> BTreeMap<(String, u64), HintReport> {
    let keys: BTreeSet<(String, u64)> = wanted.iter().map(|h| (h.package.clone(), h.id)).collect();
    held.retain(|k, _| keys.contains(k));
    let tags: BTreeSet<u64> = held.values().map(|h| h.tag).collect();
    ui.fe_call(|fe, _| tutorial_pause::withdraw_tagged(fe, |t| tags.contains(&t)));
    let mut out = BTreeMap::new();
    let mut queued_one = false;
    for h in wanted {
        let key = (h.package.clone(), h.id);
        if !held.contains_key(&key) {
            if queued_one {
                out.insert(key, HintReport::Queued);
                continue;
            }
            let tag = *next_tag;
            let mut done = false;
            ui.fe_call(|fe, env| done = tutorial_pause::show_tagged(fe, env, tag, &h.text));
            if done {
                *next_tag += 1;
                queued_one = true;
                info!("mods: {}: hint {} queued on the game's popups", h.package, h.id);
                held.insert(key.clone(), Hint { tag });
            } else {
                out.insert(key, HintReport::Queued);
                continue;
            }
        }
        let Some(hint) = held.get(&key) else { continue };
        let up = ui.fe.as_ref().and_then(|fe| tutorial_pause::tagged_state(fe, hint.tag));
        let report = match up {
            Some(true) => HintReport::Shown,
            Some(false) => HintReport::Queued,
            None => HintReport::Closed,
        };
        out.insert(key, report);
    }
    out
}

fn scene_light(name: String, l: &LightSpec, projected: Option<String>) -> SceneLight {
    let c = l.colour;
    let channel = |shift: u32| ((c >> shift) & 0xFF) as f32 / 255.0;
    let shape = match l.kind {
        LightKind::Point => LightShape::Point { outer_radius: l.outer, inner_radius: l.inner },
        LightKind::Spot => LightShape::Spot {
            cone_angle: l.cone.to_radians(),
            penumbra_angle: l.penumbra.to_radians(),
            outer_length: l.outer,
            inner_length: l.inner,
            drop_off: l.dropoff,
        },
        LightKind::Box => LightShape::Box {
            width: l.width,
            height: l.height,
            penumbra: l.penumbra,
            outer_length: l.outer,
            inner_length: l.inner,
            projected_texture: projected,
            unk_fe912176: String::new(),
            unk_ebeca5b9: false,
        },
    };
    SceneLight {
        debug_name: name.clone(),
        name,
        color: [channel(16), channel(8), channel(0), 1.0],
        diffuse_intensity: l.diffuse,
        specular_intensity: l.specular,
        fall_off: l.falloff,
        enable_specular: l.specular_on,
        enable: true,
        shape,
    }
}

pub(in crate::script) fn lights(
    mut l2: ResMut<super::Level2>,
    inbox: Option<Res<crate::script::snapshot::Inbox>>,
    rig: Option<Res<crate::rider::skin::RiderRig>>,
    objects: Res<ScriptObjects>,
    level_lights: Res<LevelScriptLights>,
    mut dynamic: ResMut<DynamicLocalLights>,
) {
    let level = inbox.as_ref().and_then(|i| i.level());
    let p = &mut l2.place;
    let wanted = p.wanted.clone();
    let (places, _) = of_level(wanted.as_ref(), level);
    let mut scripted = Vec::new();
    let mut reports = BTreeMap::new();
    for w in places {
        let PlaceSpec::Light(l) = &w.spec else { continue };
        let key = (w.package.clone(), w.n);
        let fail = |why: String| (w.version, PlaceReport::Failed(why));
        let place = match &l.place {
            Place::Rider { joint } => match rig.as_ref() {
                Some(r) => {
                    r.anim.drawn_joint(joint).ok_or_else(|| format!("the local rider's rig has no joint {joint}"))
                }
                None => Err("no local rider is drawn".to_string()),
            }
            .map(Some),
            place => world_of(place, &objects),
        };
        let at = match place {
            Ok(Some(j)) => j,
            Ok(None) => {
                reports.insert(key, (w.version, PlaceReport::Loading));
                continue;
            }
            Err(why) => {
                reports.insert(key, fail(why));
                continue;
            }
        };
        let projected = match &l.projection {
            Some(id) => {
                let path = level_lights
                    .projections
                    .iter()
                    .find(|p| ssx_assets::content::textures::texture_id(p).as_ref() == Some(id))
                    .cloned();
                match path {
                    Some(path) => Some(path),
                    None => {
                        reports.insert(key, fail(format!("{id}: no light of this level projects it")));
                        continue;
                    }
                }
            }
            None => None,
        };
        if level_lights.records == 0 {
            reports.insert(key, fail("the level started with no light records for the scripts".into()));
            continue;
        }
        if w.switch == Switch::On {
            let (s, q, t) = node_of(&l.node);
            let world = Affine3A::from_scale_rotation_translation(at.s, at.q, at.p)
                * Affine3A::from_scale_rotation_translation(s, q, t);
            let light = scene_light(format!("script:{}#{}", w.package, w.n), l, projected.clone());
            scripted.push((DynamicLight { world, light, factor: 1.0 }, projected));
        }
        reports.insert(key, (w.version, PlaceReport::Shown));
    }
    p.light_reports = reports;
    if dynamic.scripted.len() != scripted.len() || !scripted.is_empty() {
        dynamic.scripted = scripted;
    }
}

#[cfg(test)]
mod tests {
    use ssx_script::host::game::place::{EffectSpec, LookSpec, ModelSpec};

    use super::*;

    fn id(s: &str) -> ContentId {
        s.parse().unwrap()
    }

    fn wanted(package: &str, n: u32, spec: PlaceSpec) -> WantedPlace {
        WantedPlace { package: package.into(), n, version: 1, serial: u64::from(n), spec, switch: Switch::On }
    }

    fn sync(level: Option<u64>, with_a: bool) -> Arc<PlaceSync> {
        let effect = PlaceSpec::Effect(EffectSpec {
            particles: id("ssx:particles/fx/lynx/fx_markersmoke_orange"),
            effect: None,
            place: Place::At([0.0, 10.0, 0.0]),
            node: Node::default(),
        });
        let model = PlaceSpec::Model(ModelSpec {
            object: id("ssx:object/chalet_wood_b_gameobject"),
            at: [1.0, 2.0, 3.0],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            ao: 1.0,
        });
        let look = |o: &str| PlaceSpec::Look(LookSpec { object: id(o), near: None, ao: Some(0.0), visible: None });
        let mut places = vec![wanted("b", 1, look("ssx:object/rock_boulder_alps_a_gameobject"))];
        if with_a {
            places.extend([
                wanted("a", 1, effect),
                wanted("a", 2, model),
                wanted("a", 3, look("ssx:object/fg_mt_alps_1_gameobject")),
            ]);
        }
        Arc::new(PlaceSync { level, places, hints: Vec::new(), movies: Vec::new() })
    }

    fn handed(
        wanted: Option<&Arc<PlaceSync>>,
        level: Option<u64>,
        e: &mut ScriptEffects,
        o: &mut ScriptObjects,
    ) -> [usize; 3] {
        let (places, hints) = of_level(wanted, level);
        assert!(hints.is_empty());
        hand_on(places, e, o);
        [e.wanted.len(), o.models.len(), o.looks.len()]
    }

    #[test]
    fn a_looks_state_does_not_tell_whether_a_placement_matched() {
        let key = ("p".to_string(), 3);
        let mut misses = BTreeMap::new();
        let miss = ScriptObjectState::Failed("ssx:object/sign_a: no placement of it in this level within 1 m".into());
        assert_eq!(look_report(&key, 1, &ScriptObjectState::Loading, &mut misses), PlaceReport::Loading);
        assert_eq!(look_report(&key, 1, &ScriptObjectState::Shown, &mut misses), PlaceReport::Shown);
        assert!(misses.is_empty());
        assert_eq!(look_report(&key, 2, &miss, &mut misses), PlaceReport::Shown);
        assert_eq!(look_report(&key, 2, &miss, &mut misses), PlaceReport::Shown);
        assert_eq!(misses.get(&key), Some(&2), "named once for version 2");
        assert_eq!(look_report(&key, 3, &miss, &mut misses), PlaceReport::Shown);
        assert_eq!(misses.get(&key), Some(&3));
    }

    #[test]
    fn only_the_running_levels_wanted_placements_are_drawn() {
        let (mut e, mut o) = (ScriptEffects::default(), ScriptObjects::default());
        let both = sync(Some(1), true);
        assert_eq!(handed(Some(&both), Some(1), &mut e, &mut o), [1, 1, 2]);
        assert_eq!(handed(Some(&both), Some(2), &mut e, &mut o), [0, 0, 0]);
        assert_eq!(handed(Some(&both), Some(1), &mut e, &mut o), [1, 1, 2]);
        assert_eq!(handed(Some(&both), None, &mut e, &mut o), [0, 0, 0]);
        assert_eq!(handed(Some(&both), Some(1), &mut e, &mut o), [1, 1, 2]);
        assert_eq!(handed(Some(&sync(Some(1), false)), Some(1), &mut e, &mut o), [0, 0, 1]);
        assert_eq!(o.looks[0].key, ("b".to_string(), 1));
        let mut p = Placements::default();
        p.take(Some(both));
        assert_eq!(handed(p.wanted.as_ref(), Some(1), &mut e, &mut o), [1, 1, 2]);
        p.clear();
        assert_eq!(handed(p.wanted.as_ref(), Some(1), &mut e, &mut o), [0, 0, 0]);
        p.take(Some(sync(Some(1), true)));
        p.take(None);
        assert_eq!(handed(p.wanted.as_ref(), Some(1), &mut e, &mut o), [1, 1, 2]);
    }
}
