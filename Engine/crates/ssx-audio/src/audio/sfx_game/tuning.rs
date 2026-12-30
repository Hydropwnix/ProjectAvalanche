use std::path::Path;

use anyhow::{Result, bail};
use ssx_formats::attrib::Value;

use ssx_assets::vault_db::{Db, single};

pub const CLASS: u32 = 0x72C1_7EBF;

const SIZE: usize = 0x128;

#[derive(Clone, Copy, Debug)]
pub struct Fill {
    pub function: u32,
    pub collection: u32,
    pub fields: &'static [(u32, usize)],
}

pub const FILLS: [Fill; 6] = [
    Fill {
        function: 0x830B_CBD8,
        collection: 0x816C_4A5D,
        fields: &[
            (0x225C_4332, 0x00),
            (0x6887_C5A5, 0x04),
            (0x5479_F59C, 0x08),
            (0x7B36_780F, 0x0C),
            (0xA9C7_AD0D, 0x10),
            (0xC697_946F, 0x14),
            (0x1766_06CF, 0x18),
            (0x3DEC_F6BC, 0x1C),
            (0x887F_FB17, 0x20),
            (0x0539_B36A, 0x24),
        ],
    },
    Fill {
        function: 0x830B_CE70,
        collection: 0x3AE9_E173,
        fields: &[
            (0x7B39_AE67, 0x28),
            (0x049D_95F1, 0x2C),
            (0x049D_95F2, 0x30),
            (0x049D_95F3, 0x34),
            (0x352D_8B92, 0x38),
            (0x0E83_4059, 0x3C),
            (0x8582_C083, 0x40),
            (0x7911_D1A2, 0x44),
        ],
    },
    Fill {
        function: 0x830B_D098,
        collection: 0x97CA_D856,
        fields: &[
            (0x7CE2_03C9, 0x48),
            (0xE8F0_F5AF, 0x4C),
            (0xE950_5915, 0x50),
            (0x15AE_D410, 0x54),
            (0x38E4_6F15, 0x58),
        ],
    },
    Fill {
        function: 0x830B_D218,
        collection: 0x3B06_EC2C,
        fields: &[(0xE54B_AB47, 0x60), (0x5BE1_1899, 0x64), (0x1F27_A3BA, 0x5C)],
    },
    Fill {
        function: 0x830B_D328,
        collection: 0x7EB1_BBCE,
        fields: &[
            (0x31EA_E7C4, 0x68),
            (0xBE48_A268, 0x6C),
            (0x6B04_0EC9, 0x70),
            (0xE508_B57B, 0x74),
            (0x9C49_9920, 0x78),
            (0xC691_CB65, 0x7C),
            (0x6F90_CEDC, 0x80),
            (0x65CE_8BA9, 0x84),
            (0xCC13_05A5, 0x88),
            (0x0E2A_6666, 0x8C),
            (0xFD3C_30A7, 0x90),
            (0xD00D_5857, 0x94),
            (0x9D50_3B91, 0x98),
            (0x6DE1_1CE9, 0x9C),
            (0xF1A3_C554, 0xA0),
            (0xEE79_E8DD, 0xA4),
            (0x659D_B2AD, 0xA8),
            (0x0831_40F4, 0xAC),
            (0xB402_DFF8, 0xB0),
            (0x59F7_15A4, 0xB4),
            (0x2988_6BA0, 0xB8),
            (0x48AD_038D, 0xBC),
            (0xC79A_ECCA, 0xC0),
            (0x1984_076E, 0xC4),
            (0xAF14_40A2, 0xC8),
            (0x8345_4BFE, 0xCC),
            (0x5085_81C4, 0xD0),
            (0x4BD9_C515, 0xD4),
            (0x6C06_19AC, 0xD8),
            (0x1A95_CB70, 0xDC),
            (0x2474_DFAC, 0xE0),
            (0x15C0_FBB8, 0xE4),
            (0xCB67_32F5, 0xE8),
            (0x59A2_E032, 0xEC),
            (0x0C39_74E6, 0xF0),
            (0x4604_601A, 0xF4),
            (0x9245_66C6, 0xF8),
            (0x2444_4B64, 0xFC),
            (0x5589_BDE9, 0x100),
            (0xDF54_3A71, 0x104),
            (0xA89C_EE8D, 0x108),
            (0x1B3B_A438, 0x10C),
            (0x3CB6_D752, 0x110),
            (0x4252_941A, 0x114),
            (0x7A47_9B96, 0x118),
            (0x2890_92C3, 0x11C),
            (0xF495_6DC4, 0x120),
        ],
    },
    Fill { function: 0x830B_DDD8, collection: 0x5779_7342, fields: &[(0x46D2_6B70, 0x124)] },
];

pub const FE_MUSIC: u32 = 0xBE5E_89BC;
pub const FE_PICK_FIELDS: [u32; 3] = [0x3703_A0B4, 0xA364_299B, 0xFD2F_34A5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioTuning {
    words: [u32; SIZE / 4],
    fe_picks: [usize; 3],
}

fn word(v: &Value) -> Option<u32> {
    match v {
        Value::Float(f) => Some(f.to_bits()),
        Value::Int32(i) => Some(*i as u32),
        Value::Raw { bytes, .. } => <[u8; 4]>::try_from(bytes.as_slice()).ok().map(u32::from_be_bytes),
        _ => None,
    }
}

fn read_word(db: &Db, collection: u32, key: u32) -> Result<u32> {
    if db.find(CLASS, collection).is_none() {
        return Ok(0);
    }
    let Some(f) = db.field(CLASS, collection, key)? else { return Ok(0) };
    match single(&f.data).and_then(word) {
        Some(w) => Ok(w),
        None => bail!("audio_tuning {collection:#010x} field {key:#010x}: not a 4-byte value"),
    }
}

impl AudioTuning {
    pub fn read(db: &Db) -> Result<Self> {
        let mut words = [0; SIZE / 4];
        for fill in &FILLS {
            for &(key, offset) in fill.fields {
                words[offset / 4] = read_word(db, fill.collection, key)?;
            }
        }
        let mut fe_picks = [0; 3];
        for (n, key) in fe_picks.iter_mut().zip(FE_PICK_FIELDS) {
            let v = i64::from(read_word(db, FE_MUSIC, key)? as i32);
            let range = ssx_content::data::vault_kinds::FE_PICK_COUNTS;
            if !range.contains(&v) {
                bail!("audio_tuning {FE_MUSIC:#010x} field {key:#010x}: pick list size {v} outside {range:?}");
            }
            *n = usize::try_from(v)?;
        }
        Ok(Self { words, fe_picks })
    }

    pub fn load(big_root: &Path) -> Result<Self> {
        ssx_assets::vault_db::with_all_db(big_root, Self::read)
    }

    #[cfg(test)]
    pub(crate) fn from_words(words: &[(usize, u32)], fe_picks: [usize; 3]) -> Self {
        let mut t = Self { words: [0; SIZE / 4], fe_picks };
        for &(offset, w) in words {
            t.words[offset / 4] = w;
        }
        t
    }

    fn f(&self, offset: usize) -> f32 {
        f32::from_bits(self.words[offset / 4])
    }

    fn i(&self, offset: usize) -> i32 {
        self.words[offset / 4] as i32
    }

    pub fn intro_delay(&self) -> f32 {
        self.f(0x00)
    }

    pub fn race_time_delay(&self) -> f32 {
        self.f(0x08)
    }

    pub fn landing_delay(&self) -> f32 {
        self.f(0x0C)
    }

    pub fn avalanche_size_mass(&self) -> f32 {
        self.f(0x10)
    }

    pub fn avalanche_probe_mass(&self) -> f32 {
        self.f(0x14)
    }

    pub fn landing_air_time(&self) -> f32 {
        self.f(0x18)
    }

    pub fn collision_impact(&self) -> f32 {
        self.f(0x1C)
    }

    pub fn passing_distance(&self) -> f32 {
        self.f(0x24)
    }

    pub fn avalanche_snap_distance(&self) -> f32 {
        self.f(0x28)
    }

    pub fn avalanche_snap_mass(&self) -> [f32; 3] {
        [self.f(0x2C), self.f(0x30), self.f(0x34)]
    }

    pub fn big_landing_hold(&self) -> f32 {
        self.f(0x38)
    }

    pub fn big_air_snap(&self) -> (i32, i32, i32) {
        (self.i(0x3C), self.i(0x40), self.i(0x44))
    }

    pub fn music_race_event_delay(&self) -> f32 {
        self.f(0x4C)
    }

    pub fn music_level_start_fade(&self) -> f32 {
        self.f(0x50)
    }

    pub fn music_level_end_fade(&self) -> f32 {
        self.f(0x58)
    }

    pub fn wingsuit_mode1(&self) -> i32 {
        self.i(0x68)
    }

    pub fn rotor_base(&self) -> i32 {
        self.i(0x6C)
    }

    pub fn snow_coverage(&self) -> f32 {
        self.f(0x70)
    }

    pub fn spray(&self) -> f32 {
        self.f(0x74)
    }

    pub fn speed(&self) -> f32 {
        self.f(0x78)
    }

    pub fn time_dilation(&self) -> (f32, f32, f32) {
        (self.f(0x80), self.f(0x84), self.f(0x88))
    }

    pub fn avalanche(&self) -> (f32, f32) {
        (self.f(0x8C), self.f(0x90))
    }

    pub fn land(&self) -> f32 {
        self.f(0x94)
    }

    pub fn flip_spin(&self) -> (f32, f32) {
        (self.f(0x9C), self.f(0xA0))
    }

    pub fn object_collision(&self) -> (f32, f32) {
        (self.f(0xA4), self.f(0xA8))
    }

    pub fn grind_material(&self, class: i32) -> i32 {
        const BY_CLASS: [Option<usize>; 10] = [
            Some(0xEC),
            Some(0xE8),
            Some(0xDC),
            Some(0xF0),
            Some(0xD8),
            Some(0xE0),
            Some(0xF4),
            None,
            Some(0xE4),
            Some(0xF8),
        ];
        class
            .checked_sub(1)
            .and_then(|c| usize::try_from(c).ok())
            .and_then(|i| BY_CLASS.get(i).copied().flatten())
            .map_or(0, |offset| self.i(offset))
    }

    pub fn nis_hold(&self) -> f32 {
        self.f(0xFC)
    }

    pub fn ahead(&self) -> f32 {
        self.f(0x100)
    }

    pub fn wind_zones(&self) -> (f32, f32) {
        (self.f(0x10C), self.f(0x110))
    }

    pub fn big_air(&self) -> (i32, i32, i32) {
        (self.i(0x114), self.i(0x118), self.i(0x11C))
    }

    pub fn crash(&self) -> f32 {
        self.f(0x120)
    }

    pub fn mixer_interval(&self) -> f32 {
        self.f(0x124)
    }

    pub fn fe_picks(&self) -> [usize; 3] {
        self.fe_picks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fills_cover_the_block() {
        let mut seen = [false; SIZE / 4];
        for fill in &FILLS {
            for &(_, offset) in fill.fields {
                assert_eq!(offset % 4, 0);
                assert!(!seen[offset / 4], "+{offset:#x} twice");
                seen[offset / 4] = true;
            }
        }
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn grind_materials_by_class() {
        let t = AudioTuning::from_words(&[(0xEC, 12), (0xD8, 3), (0xF8, 5)], [0; 3]);
        assert_eq!(t.grind_material(1), 12);
        assert_eq!(t.grind_material(5), 3);
        assert_eq!(t.grind_material(10), 5);
        assert_eq!([0, 8, 11, -3].map(|c| t.grind_material(c)), [0; 4]);
    }

    #[test]
    fn words_of_values() {
        assert_eq!(word(&Value::Float(1.5)), Some(1.5f32.to_bits()));
        assert_eq!(word(&Value::Int32(-2)), Some(0xFFFF_FFFE));
        assert_eq!(word(&Value::Raw { bytes: vec![0, 0, 0, 0x11], pointers: Vec::new() }), Some(0x11));
        assert_eq!(word(&Value::Raw { bytes: vec![0; 8], pointers: Vec::new() }), None);
        assert_eq!(word(&Value::Bool(true)), None);
    }
}
