use std::path::Path;

use anyhow::Result;
use ssx_formats::vmx;

use super::audio_objects::AudioObjects;
use super::generic::azimuth;
use crate::sfx::SfxEngine;
use crate::sfx_aems::CsisHandle;

pub const GENERIC_OBJECT: &str = "GenericObject";
pub const FLARE: &str = "flare";
pub const SFX_FLARE: &str = "SFX_Flare";
const FEET_PER_METRE: f32 = f32::from_bits(0x4051_F948);
const STOP_MARGIN: f32 = 5.0;
const FLARE_FIRST: i32 = 0;
const AZIMUTH_MAX: i32 = 0xFFFE;
const FEET_MAX: i32 = 1000;

pub trait FlareCalls {
    fn call(&mut self, function: &str, params: &[i32]) -> Option<CsisHandle>;
    fn update(&mut self, handle: CsisHandle, params: &[i32]);
    fn stop(&mut self, handle: CsisHandle);
}

impl FlareCalls for SfxEngine {
    fn call(&mut self, function: &str, params: &[i32]) -> Option<CsisHandle> {
        SfxEngine::call(self, function, params)
    }

    fn update(&mut self, handle: CsisHandle, params: &[i32]) {
        SfxEngine::update(self, handle, params);
    }

    fn stop(&mut self, handle: CsisHandle) {
        SfxEngine::stop(self, handle);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenericPlacement {
    pub position: [f32; 3],
    pub sub_type: String,
}

pub fn placements(big_root: &Path, track: &str, drop_key: Option<u32>) -> Result<Vec<GenericPlacement>> {
    let objects = ssx_assets::track_objects::load_track_objects(big_root, track, drop_key)?;
    let packages = ssx_assets::content::GameContent::of(big_root).track_packages(track);
    let mut out = Vec::new();
    for (idx, list) in &objects.instances {
        let Some(object) = objects.objects.get(*idx) else { continue };
        let audio = match packages.object(object.key) {
            Some(found) => found.value.audio.as_ref(),
            None => object.audio.as_ref(),
        };
        let Some(audio) = audio.filter(|a| a.type_name == GENERIC_OBJECT) else { continue };
        out.extend(list.iter().map(|pl| GenericPlacement { position: pl.position, sub_type: audio.sub_type.clone() }));
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FlareCall {
    handle: Option<CsisHandle>,
    params: [i32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Object {
    started: bool,
    call: Option<FlareCall>,
}

#[derive(Clone, Debug, PartialEq)]
struct Component {
    position: [f32; 3],
    flare: bool,
    radius: f32,
    active: bool,
    object: Option<Object>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GenericObjects {
    components: Vec<Component>,
    list: Vec<usize>,
}

fn above(a: f32, b: f32) -> bool {
    a > b
}

fn not_above(a: f32, b: f32) -> bool {
    a <= b
}

fn fctiwz(x: f64) -> i32 {
    if x.is_nan() { i32::MIN } else { x as i32 }
}

pub fn listener_distance(eye: [f32; 3], p: [f32; 3]) -> f32 {
    let d = [vmx::sub(eye[0], p[0]), vmx::sub(eye[1], p[1]), vmx::sub(eye[2], p[2])];
    let d2 = vmx::dot3(d, d);
    if vmx::eq(0.0, d2) { 0.0 } else { vmx::mul(d2, vmx::rsqrt(d2)) }
}

fn flare_params(eye: [f32; 3], look: [f32; 3], p: [f32; 3], distance: f32) -> (i32, i32) {
    let feet = fctiwz(f64::from(vmx::mul(distance, FEET_PER_METRE)));
    (azimuth(eye, look, p).clamp(0, AZIMUTH_MAX), feet.clamp(0, FEET_MAX))
}

impl GenericObjects {
    pub fn new(placements: &[GenericPlacement], objects: &AudioObjects) -> Self {
        let components = placements
            .iter()
            .map(|p| {
                let info = objects.info(GENERIC_OBJECT, &p.sub_type);
                Component {
                    position: p.position,
                    flare: p.sub_type == FLARE,
                    radius: info.map_or(-1.0, |i| i.radius),
                    active: info.is_some_and(|i| i.active),
                    object: None,
                }
            })
            .collect();
        Self { components, list: Vec::new() }
    }

    pub fn active(&self) -> usize {
        self.components.iter().filter(|c| c.active).count()
    }

    pub fn made(&self) -> usize {
        self.list.len()
    }

    pub fn components_update(&mut self, sfx: &mut impl FlareCalls, rider: [f32; 3]) -> Vec<String> {
        let mut lines = Vec::new();
        for (k, c) in self.components.iter_mut().enumerate() {
            if !c.active {
                continue;
            }
            let d = [
                vmx::sub(rider[0], c.position[0]),
                vmx::sub(rider[1], c.position[1]),
                vmx::sub(rider[2], c.position[2]),
            ];
            let d2 = vmx::dot3(d, d);
            let r2 = vmx::mul(c.radius, c.radius);
            if c.object.is_none() {
                if !above(d2, r2) {
                    c.object = Some(Object { started: false, call: None });
                    self.list.insert(0, k);
                    lines.push(format!("generic object {k} made ({:.1} m from the rider)", d2.sqrt()));
                }
            } else if !not_above(d2, r2) {
                if let Some(h) = c.object.take().and_then(|o| o.call).and_then(|call| call.handle) {
                    sfx.stop(h);
                }
                self.list.retain(|&x| x != k);
                lines.push(format!("generic object {k} destroyed ({:.1} m from the rider)", d2.sqrt()));
            }
        }
        lines
    }
}

impl GenericObjects {
    pub fn objects_update(&mut self, sfx: &mut impl FlareCalls, eye: [f32; 3], look: [f32; 3]) -> Vec<String> {
        let mut lines = Vec::new();
        for &k in &self.list {
            let c = &mut self.components[k];
            let Some(o) = c.object.as_mut() else { continue };
            let distance = listener_distance(eye, c.position);
            if !above(distance, c.radius) {
                let (az, feet) = flare_params(eye, look, c.position, distance);
                if !o.started {
                    if c.flare && o.call.is_none() {
                        let params = [FLARE_FIRST, az, feet];
                        let handle = sfx.call(SFX_FLARE, &params);
                        o.call = Some(FlareCall { handle, params });
                        lines.push(format!("generic object {k}: {SFX_FLARE} {params:?} (listener {distance:.2} m)"));
                    }
                    o.started = true;
                } else if let Some(call) = o.call.as_mut().filter(|_| c.flare) {
                    call.params[1] = az;
                    call.params[2] = feet;
                    if let Some(h) = call.handle {
                        sfx.update(h, &call.params);
                    }
                }
            } else if !o.started && above(distance, c.radius + STOP_MARGIN) {
                if c.flare
                    && let Some(h) = o.call.take().and_then(|call| call.handle)
                {
                    sfx.stop(h);
                }
                o.started = false;
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sfx_game::audio_objects::{Materials, ObjectInfo};

    #[derive(Default)]
    struct Recorder {
        log: Vec<(&'static str, CsisHandle, Vec<i32>)>,
        next: CsisHandle,
    }

    impl FlareCalls for Recorder {
        fn call(&mut self, function: &str, params: &[i32]) -> Option<CsisHandle> {
            assert_eq!(function, SFX_FLARE);
            self.next += 1;
            self.log.push(("call", self.next, params.to_vec()));
            Some(self.next)
        }

        fn update(&mut self, handle: CsisHandle, params: &[i32]) {
            self.log.push(("update", handle, params.to_vec()));
        }

        fn stop(&mut self, handle: CsisHandle) {
            self.log.push(("stop", handle, Vec::new()));
        }
    }

    fn table() -> AudioObjects {
        let mut t = AudioObjects::default();
        let m = Materials { board: 0, collision: 26 };
        t.insert(GENERIC_OBJECT, FLARE, ObjectInfo { radius: 100.0, active: true, materials: m });
        t.insert(
            GENERIC_OBJECT,
            "geo_tag",
            ObjectInfo { radius: 100.0, active: false, materials: Materials::default() },
        );
        t
    }

    fn at(position: [f32; 3], sub_type: &str) -> GenericPlacement {
        GenericPlacement { position, sub_type: sub_type.into() }
    }

    const LOOK: [f32; 3] = [0.0, 0.0, -1.0];

    #[test]
    fn the_rider_within_the_radius_makes_the_object_and_beyond_it_destroys_it() {
        let mut g = GenericObjects::new(&[at([0.0; 3], FLARE), at([0.0; 3], "geo_tag")], &table());
        let mut e = Recorder::default();
        assert_eq!(g.active(), 1);
        g.components_update(&mut e, [0.0, 0.0, 100.5]);
        assert_eq!(g.made(), 0);
        g.components_update(&mut e, [0.0, 0.0, 100.0]);
        assert_eq!(g.made(), 1, "a squared distance equal to the radius squared makes it");
        g.objects_update(&mut e, [0.0, 0.0, 99.0], LOOK);
        assert_eq!(e.log.len(), 1);
        g.components_update(&mut e, [0.0, 0.0, 100.5]);
        assert_eq!(g.made(), 0);
        assert_eq!(e.log.last(), Some(&("stop", 1, Vec::new())));
    }

    #[test]
    fn the_listener_within_the_radius_starts_the_flare_and_updates_it() {
        let p = [0.0, 0.0, 0.0];
        let mut g = GenericObjects::new(&[at(p, FLARE)], &table());
        let mut e = Recorder::default();
        g.components_update(&mut e, [0.0, 0.0, 90.0]);
        g.objects_update(&mut e, [0.0, 0.0, 102.0], LOOK);
        assert!(e.log.is_empty(), "the listener beyond the radius: no start");
        let eye = [0.0, 0.0, 99.0];
        g.objects_update(&mut e, eye, LOOK);
        let az = azimuth(eye, LOOK, p).clamp(0, AZIMUTH_MAX);
        assert_eq!(e.log, vec![("call", 1, vec![0, az, 324])]);
        let eye = [30.0, 0.0, 40.0];
        g.objects_update(&mut e, eye, LOOK);
        let az = azimuth(eye, LOOK, p).clamp(0, AZIMUTH_MAX);
        assert_eq!(e.log[1], ("update", 1, vec![0, az, 164]));
        g.objects_update(&mut e, [0.0, 0.0, 150.0], LOOK);
        assert_eq!(e.log.len(), 2, "a started object beyond the radius is neither updated nor stopped");
    }

    #[test]
    fn an_object_not_started_starts_when_the_listener_comes_back() {
        let mut g = GenericObjects::new(&[at([0.0; 3], FLARE)], &table());
        let mut e = Recorder::default();
        g.components_update(&mut e, [0.0, 0.0, 50.0]);
        g.objects_update(&mut e, [0.0, 0.0, 104.0], LOOK);
        g.objects_update(&mut e, [0.0, 0.0, 106.0], LOOK);
        assert!(e.log.is_empty());
        g.objects_update(&mut e, [0.0, 0.0, 10.0], LOOK);
        assert_eq!(e.log.len(), 1);
        assert_eq!(e.log[0].2[2], 32);
    }

    #[test]
    fn objects_made_together_update_newest_first() {
        let mut g = GenericObjects::new(&[at([0.0, 0.0, 0.0], FLARE), at([0.0, 0.0, -10.0], FLARE)], &table());
        let mut e = Recorder::default();
        g.components_update(&mut e, [0.0, 0.0, 5.0]);
        g.objects_update(&mut e, [0.0, 0.0, 5.0], LOOK);
        let feet: Vec<i32> = e.log.iter().map(|l| l.2[2]).collect();
        assert_eq!(feet, vec![49, 16]);
    }

    #[test]
    fn the_listener_distance_is_the_refined_length() {
        assert_eq!(listener_distance([0.0; 3], [0.0; 3]), 0.0);
        let d = listener_distance([3.0, 0.0, 0.0], [0.0, 4.0, 0.0]);
        assert!((d - 5.0).abs() < 1e-5, "{d}");
    }
}
