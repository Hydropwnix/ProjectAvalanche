use ssx_formats::attrib::fnv1;
use ssx_formats::vmx;

use crate::sfx::SfxEngine;
use crate::sfx_aems::CsisHandle;

pub const GENERIC_SFX_EVENT: u32 = fnv1(b"genericSfxEvent");
pub const GENERIC_SFX_LOOP_EVENT: u32 = fnv1(b"genericSfxLoopEvent");
pub const NO_LOOP: u32 = fnv1(b"");

const fn table(names: [&[u8]; 20], ids: [i32; 20]) -> [(u32, i32); 20] {
    let mut t = [(0, 0); 20];
    let mut i = 0;
    while i < 20 {
        t[i] = (fnv1(names[i]), ids[i]);
        i += 1;
    }
    t
}

pub const ONE_SHOTS: [(u32, i32); 20] = table(
    [
        b"sfxEventType0",
        b"sfxEventType1",
        b"sfxEventType2",
        b"sfxEventType3",
        b"sfxEventType4",
        b"sfxEventType5",
        b"sfxEventType6",
        b"sfxEventType7",
        b"sfxEventType8",
        b"sfxEventType9",
        b"sfxEventType10",
        b"sfxEventType11",
        b"sfxEventType12",
        b"sfxEventType13",
        b"sfxEventType14",
        b"sfxEventType15",
        b"sfxEventType16",
        b"sfxEventType17",
        b"sfxEventType18",
        b"sfxEventType19",
    ],
    [50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69],
);

pub const LOOPS: [(u32, i32); 20] = table(
    [
        b"sfxLoopEventType0",
        b"sfxLoopEventType1",
        b"sfxLoopEventType2",
        b"sfxLoopEventType3",
        b"sfxLoopEventType4",
        b"sfxLoopEventType5",
        b"sfxLoopEventType6",
        b"sfxLoopEventType7",
        b"sfxLoopEventType8",
        b"sfxLoopEventType9",
        b"sfxLoopEventType10",
        b"sfxLoopEventType11",
        b"sfxLoopEventType12",
        b"sfxLoopEventType13",
        b"sfxLoopEventType14",
        b"sfxLoopEventType15",
        b"sfxLoopEventType16",
        b"sfxLoopEventType17",
        b"sfxLoopEventType18",
        b"sfxLoopEventType19",
    ],
    [50, 52, 54, 56, 58, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74],
);

pub fn one_shot_id(key: u32) -> Option<i32> {
    ONE_SHOTS.iter().find(|&&(k, _)| k == key).map(|&(_, id)| id)
}

pub fn loop_id(key: u32) -> i32 {
    LOOPS.iter().find(|&&(k, _)| k == key).map_or(-1, |&(_, id)| id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenericMode {
    OneShot = 1,
    LoopStart = 2,
    LoopStop = 3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GenericSfxMsg {
    pub mode: GenericMode,
    pub id: i32,
    pub position: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenericLoop {
    current: u32,
    posted: u32,
}

impl Default for GenericLoop {
    fn default() -> Self {
        Self { current: NO_LOOP, posted: NO_LOOP }
    }
}

impl GenericLoop {
    pub fn post(&mut self, event: u32, parameter: u32, position: [f32; 3]) -> Option<GenericSfxMsg> {
        if event == GENERIC_SFX_EVENT {
            return one_shot_id(parameter).map(|id| GenericSfxMsg { mode: GenericMode::OneShot, id, position });
        }
        if event != GENERIC_SFX_LOOP_EVENT {
            return None;
        }
        let msg = if parameter == self.current {
            None
        } else if self.current != NO_LOOP {
            let id = loop_id(self.current);
            self.current = NO_LOOP;
            Some(GenericSfxMsg { mode: GenericMode::LoopStop, id, position: [0.0; 3] })
        } else {
            self.current = parameter;
            Some(GenericSfxMsg { mode: GenericMode::LoopStart, id: loop_id(parameter), position })
        };
        self.posted = self.current;
        msg
    }

    pub fn frame_end(&mut self) -> Option<GenericSfxMsg> {
        let msg = (self.current != NO_LOOP && self.posted == NO_LOOP).then(|| {
            let id = loop_id(self.current);
            self.current = self.posted;
            GenericSfxMsg { mode: GenericMode::LoopStop, id, position: [0.0; 3] }
        });
        self.posted = NO_LOOP;
        msg
    }

    pub fn playing(&self) -> bool {
        self.current != NO_LOOP
    }
}

pub const HUD_ONE_SHOTS: (u32, &str) = (0x004D_0387, "HUD_One_Shots");
pub const HUD_LOOPS: (u32, &str) = (0x004D_121F, "HUD_Loops");

const PI: f32 = f32::from_bits(0x4049_0FDB);
const TWO_PI: f32 = f32::from_bits(0x40C9_0FDB);
const HALF_PI: f32 = f32::from_bits(0x3FC9_0FDB);
const PER_TURN: f64 = f64::from_bits(0x3FC4_5F30_6446_F9B4);
const AZIMUTH_RANGE: f64 = 65535.0;

fn plane_angle(x: f32, z: f32) -> f32 {
    let y0 = vmx::refp(x);
    let inv = vmx::madd(y0, vmx::nmsub(y0, x, 1.0), y0);
    let t = vmx::atan(vmx::madd(z, inv, 0.0));
    let signed = |c: f32| f32::from_bits(c.to_bits() | (z.to_bits() & 0x8000_0000));
    let a = if vmx::gt(0.0, x) { vmx::add(signed(PI), t) } else { t };
    if vmx::eq(0.0, x) { signed(HALF_PI) } else { a }
}

fn flat_unit(x: f32, z: f32) -> (f32, f32) {
    let v = [x, 0.0, z];
    let r = vmx::rsqrt(vmx::dot3(v, v));
    (vmx::mul(x, r), vmx::mul(z, r))
}

pub fn listener_angle(eye: [f32; 3], look: [f32; 3], p: [f32; 3]) -> f32 {
    let (bx, bz) = flat_unit(look[0], look[2]);
    let (dx, dz) = flat_unit(vmx::sub(p[0], eye[0]), vmx::sub(p[2], eye[2]));
    let f = vmx::sub(plane_angle(dx, dz), plane_angle(bx, bz));
    if f > 0.0 { f } else { f + TWO_PI }
}

fn fctiwz(x: f64) -> i32 {
    if x.is_nan() { i32::MIN } else { x as i32 }
}

pub fn azimuth(eye: [f32; 3], look: [f32; 3], p: [f32; 3]) -> i32 {
    let turns = f64::from(listener_angle(eye, look, p)) * PER_TURN;
    fctiwz(turns * AZIMUTH_RANGE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudOneShot {
    pub id: i32,
    pub volume: i32,
    pub pitch: i32,
    pub lpf: i32,
    pub hpf: i32,
    pub attack: i32,
    pub decay: i32,
    pub sustain: i32,
    pub release: i32,
    pub reverb_level: i32,
    pub azimuth: i32,
    pub boost_bar_amount: i32,
}

impl HudOneShot {
    pub fn generic(id: i32, azimuth: i32) -> Self {
        Self {
            id,
            volume: 32767,
            pitch: 4096,
            lpf: 25000,
            hpf: 0,
            attack: 0,
            decay: 0,
            sustain: 32767,
            release: 0,
            reverb_level: 0,
            azimuth,
            boost_bar_amount: -1,
        }
    }

    pub fn params(&self) -> [i32; 12] {
        [
            self.id.clamp(0, 100),
            self.volume.clamp(0, 32767),
            self.pitch.clamp(2000, 7000),
            self.lpf.clamp(0, 25000),
            self.hpf.clamp(0, 25000),
            self.attack.clamp(0, 1000),
            self.decay.clamp(0, 1000),
            self.sustain.clamp(0, 32767),
            self.release.clamp(0, 1000),
            self.reverb_level.clamp(0, 100),
            self.azimuth.clamp(0, 65535),
            self.boost_bar_amount.clamp(-100, 100),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudLoop {
    pub id: i32,
    pub volume: i32,
    pub pitch: i32,
    pub lpf: i32,
    pub hpf: i32,
    pub attack: i32,
    pub release: i32,
    pub reverb_level: i32,
    pub azimuth: i32,
}

impl HudLoop {
    pub fn generic(id: i32, azimuth: i32) -> Self {
        Self { id, volume: 32767, pitch: 4096, lpf: 25000, hpf: 0, attack: 0, release: 0, reverb_level: 0, azimuth }
    }

    pub fn params(&self) -> [i32; 9] {
        [
            self.id.clamp(0, 100),
            self.volume.clamp(0, 32767),
            self.pitch.clamp(2000, 7000),
            self.lpf.clamp(0, 25000),
            self.hpf.clamp(0, 25000),
            self.attack.clamp(0, 1000),
            self.release.clamp(0, 1000),
            self.reverb_level.clamp(0, 100),
            self.azimuth.clamp(0, 65535),
        ]
    }
}

#[derive(Debug, Default)]
pub struct GenericSounds {
    looping: Option<CsisHandle>,
    listener: Option<([f32; 3], [f32; 3])>,
}

impl GenericSounds {
    pub fn receive(
        &mut self,
        sfx: &mut SfxEngine,
        m: &GenericSfxMsg,
        camera: Option<([f32; 3], [f32; 3])>,
    ) -> (bool, String) {
        if let Some(c) = camera {
            self.listener = Some(c);
        }
        let mut line = String::new();
        if matches!(m.mode, GenericMode::LoopStart | GenericMode::LoopStop)
            && let Some(h) = self.looping.take()
        {
            sfx.stop(h);
            line = format!("generic sfx: HUD_Loops stopped (handle {h}); ");
        }
        if m.mode == GenericMode::LoopStop {
            return (false, format!("{line}loop iD {} ended", m.id));
        }
        // PORT(choice): a port run without a game camera in any frame so far (a Bevy world with no `Camera3d`, such as
        // a headless test of the audio) places a generic sound at azimuth 0, the listener's front; the console's level
        // always has its game camera, which the camera manager copies into the game info (0x824F86A0 → 0x83084B48,
        // 0x8308A6C0).
        let az = self.listener.map_or(0, |(eye, look)| azimuth(eye, look, m.position));
        let (class, params): ((u32, &str), Vec<i32>) = match m.mode {
            GenericMode::OneShot => (HUD_ONE_SHOTS, HudOneShot::generic(m.id, az).params().to_vec()),
            _ => (HUD_LOOPS, HudLoop::generic(m.id, az).params().to_vec()),
        };
        let Some(key) = sfx.aems.resolve(class.0, class.1) else {
            return (true, format!("{line}no CSIS class {} (hudsfx.csi not loaded): iD {} not played", class.1, m.id));
        };
        let h = sfx.call_key(key, &params);
        if m.mode == GenericMode::OneShot {
            sfx.stop(h);
        } else {
            self.looping = Some(h);
        }
        (false, format!("{line}call {} {params:?} → handle {h}", class.1))
    }

    pub fn looping(&self) -> bool {
        self.looping.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [f32; 3] = [1.0, 2.0, 3.0];

    fn loop_post(c: &mut GenericLoop, name: &str) -> Option<GenericSfxMsg> {
        c.post(GENERIC_SFX_LOOP_EVENT, fnv1(name.as_bytes()), AT)
    }

    #[test]
    fn the_tables_name_the_hud_sounds() {
        assert_eq!(NO_LOOP, 0x811C_9DC5);
        assert_eq!(one_shot_id(fnv1(b"sfxEventType0")), Some(50));
        assert_eq!(one_shot_id(fnv1(b"sfxEventType4")), Some(54));
        assert_eq!(one_shot_id(fnv1(b"sfxEventType19")), Some(69));
        assert_eq!(one_shot_id(fnv1(b"sfxLoopEventType2")), None);
        let loops: Vec<i32> = LOOPS.iter().map(|&(_, id)| id).collect();
        assert_eq!(loops, [50, 52, 54, 56, 58, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74]);
        assert_eq!(loop_id(fnv1(b"sfxLoopEventType3")), 56);
        assert_eq!(loop_id(fnv1(b"sfxLoopEventType4")), 58);
        assert_eq!(loop_id(fnv1(b"sfxEventType3")), -1);
        let mut c = GenericLoop::default();
        let shot = c.post(GENERIC_SFX_EVENT, fnv1(b"sfxEventType2"), AT);
        assert_eq!(shot, Some(GenericSfxMsg { mode: GenericMode::OneShot, id: 52, position: AT }));
        assert_eq!(c.post(GENERIC_SFX_EVENT, fnv1(b"sfxLoopEventType2"), AT), None);
        assert_eq!(c.post(fnv1(b"collision"), fnv1(b"sfxEventType2"), AT), None);
        assert!(!c.playing() && c.frame_end().is_none());
    }

    #[test]
    fn a_loop_holds_while_each_update_posts_it() {
        let mut c = GenericLoop::default();
        let start = loop_post(&mut c, "sfxLoopEventType4");
        assert_eq!(start, Some(GenericSfxMsg { mode: GenericMode::LoopStart, id: 58, position: AT }));
        assert_eq!(c.frame_end(), None);
        for _ in 0..3 {
            assert_eq!(loop_post(&mut c, "sfxLoopEventType4"), None);
            assert_eq!(c.frame_end(), None);
        }
        let stop = GenericSfxMsg { mode: GenericMode::LoopStop, id: 58, position: [0.0; 3] };
        assert_eq!(c.frame_end(), Some(stop));
        assert!(!c.playing() && c.frame_end().is_none());
        loop_post(&mut c, "sfxLoopEventType3");
        let stop3 = loop_post(&mut c, "sfxLoopEventType4");
        assert_eq!(stop3, Some(GenericSfxMsg { mode: GenericMode::LoopStop, id: 56, position: [0.0; 3] }));
        assert!(!c.playing());
        assert_eq!(c.frame_end(), None);
        assert_eq!(loop_post(&mut c, "sfxLoopEventType4").map(|m| m.mode), Some(GenericMode::LoopStart));
        assert_eq!(c.frame_end(), None);
        c.post(GENERIC_SFX_EVENT, fnv1(b"sfxEventType0"), AT);
        assert_eq!(c.frame_end().map(|m| (m.mode, m.id)), Some((GenericMode::LoopStop, 58)));
        assert_eq!(loop_post(&mut c, "fireworks").map(|m| m.id), Some(-1));
        assert_eq!(c.frame_end(), None);
        assert_eq!(c.frame_end().map(|m| m.id), Some(-1));
        assert_eq!(loop_post(&mut c, ""), None);
    }

    #[test]
    fn the_azimuth_turns_from_the_look() {
        let (eye, look) = ([0.0; 3], [1.0, 0.0, 0.0]);
        assert_eq!(azimuth(eye, look, [0.0, 0.0, 1.0]), 16383);
        assert_eq!(azimuth(eye, look, [0.0, 50.0, 1.0]), 16383);
        assert_eq!(azimuth(eye, look, [-1.0, 0.0, 0.0]), 32767);
        assert_eq!(azimuth(eye, look, [0.0, 0.0, -1.0]), 49151);
        assert_eq!(azimuth(eye, look, [2.0, 0.0, 0.0]), 65534);
        assert_eq!(azimuth([5.0, 1.0, 5.0], [0.0, 0.0, 1.0], [6.0, 1.0, 5.0]), 49151);
        let up = azimuth(eye, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
        assert_eq!(up, i32::MIN);
        assert_eq!(HudOneShot::generic(50, up).params()[10], 0);
    }

    #[test]
    fn the_hud_calls_clamp_their_parameters() {
        assert_eq!(HudOneShot::generic(54, 16383).params(), [54, 32767, 4096, 25000, 0, 0, 0, 32767, 0, 0, 16383, -1]);
        assert_eq!(HudLoop::generic(58, 65534).params(), [58, 32767, 4096, 25000, 0, 0, 0, 0, 65534]);
        let clamped = HudLoop::generic(-1, 70000).params();
        assert_eq!((clamped[0], clamped[8]), (0, 65535));
        let wide = HudOneShot {
            id: 101,
            volume: 40000,
            pitch: 1000,
            lpf: -1,
            hpf: 30000,
            attack: 1001,
            decay: -5,
            sustain: 40000,
            release: 2000,
            reverb_level: 101,
            azimuth: -1,
            boost_bar_amount: -101,
        };
        assert_eq!(wide.params(), [100, 32767, 2000, 0, 25000, 1000, 0, 32767, 1000, 100, 0, -100]);
        let wide_loop = HudLoop { pitch: 8000, attack: -1, release: 1001, reverb_level: -1, ..HudLoop::generic(0, 0) };
        assert_eq!(wide_loop.params(), [0, 32767, 7000, 25000, 0, 0, 1000, 0, 0]);
    }
}
