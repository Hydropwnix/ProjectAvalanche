use glam::Vec3;
use ssx_lua::game::objectives::GsValue;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TutorialValues {
    pub fixed_pan: bool,
    pub local_enabled: bool,
    pub distance: f32,
    pub jitter_filter_rate: f32,
    pub jitter_offset_delay: f32,
    pub sway_filter_rate: f32,
    pub sway_offset_delay: f32,
    pub shake_intensity: f32,
    pub world_pan_rate: f32,
    pub world_pitch: f32,
    pub jitter_offset_scale: Vec3,
    pub sway_offset_scale: Vec3,
}

impl Default for TutorialValues {
    fn default() -> Self {
        Self {
            fixed_pan: false,
            local_enabled: false,
            distance: 7.0,
            jitter_filter_rate: 0.3,
            jitter_offset_delay: 2.0,
            sway_filter_rate: 0.02,
            sway_offset_delay: 80.0,
            shake_intensity: 0.0,
            world_pan_rate: 0.002,
            world_pitch: -0.7,
            jitter_offset_scale: Vec3::new(0.05, 0.12, 0.05),
            sway_offset_scale: Vec3::new(0.4, 0.7, 0.4),
        }
    }
}

impl TutorialValues {
    fn write(&mut self, name: &str, value: GsValue) -> bool {
        use GsValue::{Bool, Float, Vector};
        match (name, value) {
            ("BLN_CameraTutorialFixedPanEnabled", Bool(b)) => self.fixed_pan = b,
            ("BLN_CameraTutorialLocalEnabled", Bool(b)) => self.local_enabled = b,
            ("FLT_CameraDistanceTutorial", Float(v)) => self.distance = v,
            ("FLT_CameraTutorialJitterFilterRate", Float(v)) => self.jitter_filter_rate = v,
            ("FLT_CameraTutorialJitterOffsetDelay", Float(v)) => self.jitter_offset_delay = v,
            ("FLT_CameraTutorialSwayFilterRate", Float(v)) => self.sway_filter_rate = v,
            ("FLT_CameraTutorialSwayOffsetDelay", Float(v)) => self.sway_offset_delay = v,
            ("FLT_CameraTutorialShakeIntensity", Float(v)) => self.shake_intensity = v,
            ("FLT_CameraTutorialWorldPanRate", Float(v)) => self.world_pan_rate = v,
            ("FLT_CameraTutorialWorldPitch", Float(v)) => self.world_pitch = v,
            ("VEC_CameraTutorialJitterOffsetScale", Vector(v)) => self.jitter_offset_scale = Vec3::from_array(v),
            ("VEC_CameraTutorialSwayOffsetScale", Vector(v)) => self.sway_offset_scale = Vec3::from_array(v),
            _ => return false,
        }
        true
    }

    fn read(&self, name: &str) -> Option<GsValue> {
        use GsValue::{Bool, Float, Vector};
        Some(match name {
            "BLN_CameraTutorialFixedPanEnabled" => Bool(self.fixed_pan),
            "BLN_CameraTutorialLocalEnabled" => Bool(self.local_enabled),
            "FLT_CameraDistanceTutorial" => Float(self.distance),
            "FLT_CameraTutorialJitterFilterRate" => Float(self.jitter_filter_rate),
            "FLT_CameraTutorialJitterOffsetDelay" => Float(self.jitter_offset_delay),
            "FLT_CameraTutorialSwayFilterRate" => Float(self.sway_filter_rate),
            "FLT_CameraTutorialSwayOffsetDelay" => Float(self.sway_offset_delay),
            "FLT_CameraTutorialShakeIntensity" => Float(self.shake_intensity),
            "FLT_CameraTutorialWorldPanRate" => Float(self.world_pan_rate),
            "FLT_CameraTutorialWorldPitch" => Float(self.world_pitch),
            "VEC_CameraTutorialJitterOffsetScale" => Vector(self.jitter_offset_scale.to_array()),
            "VEC_CameraTutorialSwayOffsetScale" => Vector(self.sway_offset_scale.to_array()),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RandomValue(u32);

const UNIT: u32 = 0x3380_0001;

impl RandomValue {
    pub fn seeded(seed: u32) -> Self {
        match seed {
            u32::MAX => Self(ssx_assets::career::random::time_base()),
            0 => Self(0xAAAA_AAAA),
            s => Self(s),
        }
    }

    pub fn unit(&mut self) -> f32 {
        let s64 = u64::from(self.0) * 0x41C6_4E6D + 0x3039;
        self.0 = s64 as u32;
        let r = (s64 >> 16) as u32;
        ((r >> 6) & 0x00FF_FFFF) as f32 * f32::from_bits(UNIT)
    }

    pub fn vector3(&mut self, min: f32, max: f32) -> Vec3 {
        let mut c = || min + self.unit() * (max - min);
        let (x, y, z) = (c(), c(), c());
        Vec3::new(x, y, z)
    }
}

const RANDOM_OFFSET_RANGE: (f32, f32) = (-1.0, 1.0);

pub struct CameraRing(Vec<Option<Block>>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Block {
    tutorial: TutorialValues,
    random: RandomValue,
    random_offset: Vec3,
}

#[derive(Clone, Debug)]
pub struct CameraActor {
    pub tutorial: TutorialValues,
    pub camera_type: Option<i32>,
    pub camera_type_writes: u64,
    random: RandomValue,
    pub random_offset: Vec3,
    snapshots: Vec<Option<Block>>,
}

impl CameraActor {
    pub fn built() -> Self {
        Self::with_seed(ssx_assets::career::random::below(u32::MAX))
    }

    pub fn with_seed(seed: u32) -> Self {
        let local = RandomValue::seeded(seed);
        Self {
            tutorial: TutorialValues::default(),
            camera_type: None,
            camera_type_writes: 0,
            random: RandomValue::seeded(local.0),
            random_offset: Vec3::new(0.0, 0.0, 99_999.0),
            snapshots: Vec::new(),
        }
    }

    pub fn rebuild(&mut self) {
        let mut snapshots = std::mem::take(&mut self.snapshots);
        snapshots.fill(None);
        *self = Self { camera_type_writes: self.camera_type_writes, snapshots, ..Self::built() };
    }

    pub fn relay(&mut self) {
        let (min, max) = RANDOM_OFFSET_RANGE;
        self.random_offset = self.random.vector3(min, max);
    }

    pub fn write(&mut self, name: &str, value: GsValue) -> bool {
        if let ("INT_CameraType", GsValue::Int(v)) = (name, value) {
            self.camera_type = Some(v);
            self.camera_type_writes += 1;
            return true;
        }
        self.tutorial.write(name, value)
    }

    pub fn read(&self, name: &str) -> Option<GsValue> {
        self.tutorial.read(name)
    }

    pub fn reserve_ring(n: usize) -> Result<CameraRing, std::collections::TryReserveError> {
        let mut ring = Vec::new();
        ring.try_reserve_exact(n)?;
        ring.resize(n, None);
        Ok(CameraRing(ring))
    }

    pub fn take_ring(&mut self, ring: CameraRing) {
        self.snapshots = ring.0;
    }

    pub fn record(&mut self, slot: usize, ring: usize) {
        if self.snapshots.len() < ring {
            self.snapshots.resize(ring, None);
        }
        let block = Block { tutorial: self.tutorial, random: self.random, random_offset: self.random_offset };
        if let Some(x) = self.snapshots.get_mut(slot) {
            *x = Some(block);
        }
    }

    pub fn restore(&mut self, slot: usize) {
        if let Some(b) = self.snapshots.get(slot).copied().flatten() {
            (self.tutorial, self.random, self.random_offset) = (b.tutorial, b.random, b.random_offset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_random_value_is_the_lcg_s_bits_22_to_45() {
        let mut r = RandomValue::seeded(1_876_900_708);
        let s64 = 1_876_900_708u64 * 0x41C6_4E6D + 0x3039;
        let want = (((s64 >> 16) as u32 >> 6) & 0x00FF_FFFF) as f32 * f32::from_bits(UNIT);
        assert_eq!(r.unit(), want);
        assert_eq!(r.0, s64 as u32);
        assert!((0.0..1.0).contains(&want));
        assert_eq!(RandomValue::seeded(0).0, 0xAAAA_AAAA);
    }

    #[test]
    fn a_vector_takes_three_draws_x_y_z() {
        let (mut a, mut b) = (RandomValue::seeded(7), RandomValue::seeded(7));
        let v = a.vector3(-1.0, 1.0);
        let (x, y, z) = (b.unit(), b.unit(), b.unit());
        assert_eq!(v, Vec3::new(-1.0 + x * 2.0, -1.0 + y * 2.0, -1.0 + z * 2.0));
        assert_eq!(a, b);
    }

    #[test]
    fn a_rewind_restores_the_block_but_not_the_camera_type() {
        let mut c = CameraActor::with_seed(5);
        c.relay();
        c.record(3, crate::rewind::REWIND_SNAPSHOTS);
        let kept = (c.random, c.random_offset);
        assert!(c.write("FLT_CameraTutorialWorldPitch", GsValue::Float(-0.2)));
        assert!(c.write("INT_CameraType", GsValue::Int(6)));
        c.relay();
        c.restore(3);
        assert_eq!((c.random, c.random_offset), kept);
        assert_eq!(c.tutorial.world_pitch, -0.7);
        assert_eq!((c.camera_type, c.camera_type_writes), (Some(6), 1));
        c.rebuild();
        assert_eq!((c.camera_type, c.camera_type_writes, c.tutorial), (None, 1, TutorialValues::default()));
    }

    #[test]
    fn writes_of_another_type_are_not_kept() {
        let mut c = CameraActor::with_seed(1);
        assert!(!c.write("FLT_CameraDistanceTutorial", GsValue::Int(3)));
        assert!(!c.write("FLT_NisWindValue", GsValue::Float(1.0)));
        assert!(c.write("VEC_CameraTutorialSwayOffsetScale", GsValue::Vector([0.4, 0.7, 0.4])));
        assert_eq!(c.read("FLT_CameraDistanceTutorial"), Some(GsValue::Float(7.0)));
    }
}
