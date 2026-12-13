use super::schema::Class;

mod table;

pub use table::CLASSES;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VaultKind {
    LoadingTip,
    LoadingTipChooser,
    Tutorial,
    BotCatchup,
    ExploreRewards,
    Globe,
    Ripple,
    Helicopter,
    AudioGameInfo,
    AudioTuning,
    Audio3dSettings,
    PostfxLayers,
    Weather,
    FeTrickhud,
}

impl VaultKind {
    pub const COUNT: usize = 14;
    pub const ALL: [VaultKind; Self::COUNT] = [
        VaultKind::LoadingTip,
        VaultKind::LoadingTipChooser,
        VaultKind::Tutorial,
        VaultKind::BotCatchup,
        VaultKind::ExploreRewards,
        VaultKind::Globe,
        VaultKind::Ripple,
        VaultKind::Helicopter,
        VaultKind::AudioGameInfo,
        VaultKind::AudioTuning,
        VaultKind::Audio3dSettings,
        VaultKind::PostfxLayers,
        VaultKind::Weather,
        VaultKind::FeTrickhud,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            VaultKind::LoadingTip => "loading_tip",
            VaultKind::LoadingTipChooser => "loading_tip_choosers",
            VaultKind::Tutorial => "tutorial",
            VaultKind::BotCatchup => "bot_catchup",
            VaultKind::ExploreRewards => "explorerewards",
            VaultKind::Globe => "globe",
            VaultKind::Ripple => "ripple",
            VaultKind::Helicopter => "helicopter",
            VaultKind::AudioGameInfo => "audio_game_info",
            VaultKind::AudioTuning => "audio_tuning",
            VaultKind::Audio3dSettings => "audio_3d_settings",
            VaultKind::PostfxLayers => "postfx_layers",
            VaultKind::Weather => "weather",
            VaultKind::FeTrickhud => "fe_trickhud",
        }
    }

    pub fn spec(self) -> &'static VaultClass {
        &CLASSES[self as usize]
    }

    pub fn like_simulation(self) -> bool {
        self.spec().fields.iter().any(|r| r.read.class().is_some_and(Class::like_simulation))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultFile {
    Attribdb = 0,
    GeAttribdb = 1,
}

impl VaultFile {
    pub const fn path(self) -> &'static str {
        match self {
            VaultFile::Attribdb => "bootcache/data/xenon/attribdb/attribdb.vlt",
            VaultFile::GeAttribdb => "bootcache/data/xenon/attribdb/ge_attribdb.vlt",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Simulation(&'static str),
    View(&'static str),
    Presentation(&'static str),
    NotPorted(&'static str),
    Unread,
}

impl Read {
    pub fn class(self) -> Option<Class> {
        match self {
            Read::Simulation(_) => Some(Class::Simulation),
            Read::View(_) => Some(Class::View),
            Read::Presentation(_) => Some(Class::Presentation),
            Read::NotPorted(_) | Read::Unread => None,
        }
    }

    pub fn readers(self) -> &'static str {
        match self {
            Read::Simulation(a) | Read::View(a) | Read::Presentation(a) | Read::NotPorted(a) => a,
            Read::Unread => "",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: u32,
    pub read: Read,
}

#[derive(Clone, Copy, Debug)]
pub struct VaultClass {
    pub kind: VaultKind,
    pub vault: VaultFile,
    pub class: u32,
    pub port: &'static [&'static str],
    pub fields: &'static [Row],
}

impl VaultClass {
    pub fn row(&self, key: u32) -> Option<&'static Row> {
        self.fields.iter().find(|r| r.key == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Member {
    pub name: &'static str,
    pub offset: usize,
    pub elem: Elem,
    pub len: usize,
    pub min: i64,
    pub max: i64,
    pub source: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elem {
    U32,
    F32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StructType {
    pub name: &'static str,
    pub size: usize,
    pub members: &'static [Member],
    pub reader: &'static str,
}

pub const STRUCTS: &[StructType] = &[
    StructType {
        name: "FN::TCBSpline8Variable",
        size: 0x54,
        members: &[
            Member {
                name: "count",
                offset: 0x10,
                elem: Elem::U32,
                len: 1,
                min: 0,
                max: 8,
                source: "at most the struct's eight points (xs +0x14, ys +0x34: a larger count reads past them); 0 is \
                     no curve: the setter 0x82ACDCA8 clears +0x54 and sets it with the points only for a count > 0, \
                     the factor 0x82ACDB28 is 1.0 without it",
            },
            Member { name: "x", offset: 0x14, elem: Elem::F32, len: 8, min: 0, max: 0, source: "" },
            Member { name: "y", offset: 0x34, elem: Elem::F32, len: 8, min: 0, max: 0, source: "" },
        ],
        reader: "Racers_Activate 0x82501438 reads count +0x10, xs +0x14, ys +0x34 (0x82501810…) into IRaceInterface \
             +0x64 (0x82ACDCA8), which copies `count` points; the header +0x00…+0x0F is not read",
    },
    StructType {
        name: "SurfaceProperties",
        size: 4,
        members: &[Member {
            name: "material",
            offset: 0,
            elem: Elem::U32,
            len: 1,
            min: 0,
            max: u32::MAX as i64,
            source: "any word: the grind's material 0x830F1400 keeps 1…19, takes 0x19 as 10 and every other value as 0",
        }],
        reader: "the audio tuning's fill 0x830BD328 copies the word to the block (lwz / stw, +0xAC…+0xF8); the grind \
             sweetener's material 0x830F15F8 reads +0xD8…+0xF8 by surface class",
    },
    StructType {
        name: "EmitterPosition",
        size: 0x18,
        members: &[Member { name: "offset", offset: 0, elem: Elem::F32, len: 3, min: 0, max: 0, source: "" }],
        reader: "the emitter settings' reader 0x830B5DD0 copies the 0x18 bytes to the emitter +0x50 \
             (0x830B5EB4…0x830B5ED0); the emitter's position offset is the three floats at +0 (+0x0C…+0x17 are zero \
             in every collection of the disc and kept)",
    },
];

pub fn struct_type(name: &str) -> Option<&'static StructType> {
    let last = |n: &str| n.rsplit("::").next().unwrap_or(n).to_string();
    STRUCTS.iter().find(|s| last(s.name) == last(name))
}

// PORT(choice): a pick list holds at most 6554 pieces (the saved word's 16-bit halves hold a pick × 10 up to 65 530);
// the console fills a list of any Int32 size (0x830CD498 pushes 0 … size − 1) from a vault no package changes, the
// disc's sizes are 12, 12 and 11.
pub const FE_PICK_COUNTS: std::ops::RangeInclusive<i64> = 1..=6554;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound {
    pub kind: VaultKind,
    pub key: u32,
    pub min: i64,
    pub max: i64,
    pub source: &'static str,
}

const FE_PICK_SOURCE: &str = "the front-end music's pick list size (0x830CD5F8 fills the list 0 … size − 1 with \
                              0x830CD498, its draw 0x830CD3C8 takes an entry without testing for an empty list; the \
                              saved word \"Fe\" 7 keeps a pick × 10 in 16 bits): 1 … 6554";

pub const BOUNDS: &[Bound] = &[
    Bound {
        kind: VaultKind::AudioTuning,
        key: 0x3703_A0B4,
        min: *FE_PICK_COUNTS.start(),
        max: *FE_PICK_COUNTS.end(),
        source: FE_PICK_SOURCE,
    },
    Bound {
        kind: VaultKind::AudioTuning,
        key: 0xA364_299B,
        min: *FE_PICK_COUNTS.start(),
        max: *FE_PICK_COUNTS.end(),
        source: FE_PICK_SOURCE,
    },
    Bound {
        kind: VaultKind::AudioTuning,
        key: 0xFD2F_34A5,
        min: *FE_PICK_COUNTS.start(),
        max: *FE_PICK_COUNTS.end(),
        source: FE_PICK_SOURCE,
    },
];

pub fn bound(kind: VaultKind, key: u32) -> Option<&'static Bound> {
    BOUNDS.iter().find(|b| b.kind == kind && b.key == key)
}

// PORT(choice): two layers of one priority are refused (the package's records checked together, `mod check`, and the
// routing); the sort leaves equal priorities in the class walk's order, which is not decoded; the disc's ten layers
// have the priorities 0 … 9.
pub fn distinct(kind: VaultKind) -> Option<(u32, &'static str)> {
    match kind {
        VaultKind::PostfxLayers => Some((
            0xCA71_6E55,
            "PostFxLayers_Build 0x82FCD150 sorts the post-FX layers by it; two layers of one priority are refused",
        )),
        _ => None,
    }
}

pub fn iterated(kind: VaultKind) -> Option<&'static str> {
    match kind {
        VaultKind::Tutorial => Some("the settings' reset 0x824D2CC8"),
        VaultKind::AudioGameInfo => Some("the name map 0x8308ABE8 and the speech conditions 0x824F93B8"),
        VaultKind::Audio3dSettings => Some("0x830B7048, each collection's emitter info 0x1F6B06D4"),
        VaultKind::PostfxLayers => Some("the post-FX manager's layer list, PostFxLayers_Build 0x82FCD150"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_the_kinds() {
        assert_eq!(CLASSES.len(), VaultKind::COUNT);
        for (i, k) in VaultKind::ALL.iter().enumerate() {
            assert_eq!(CLASSES[i].kind, *k);
            assert_eq!(CLASSES[i].class, ssx_formats::attrib::fnv1(k.as_str().as_bytes()), "{}", k.as_str());
            let mut keys: Vec<u32> = CLASSES[i].fields.iter().map(|r| r.key).collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), CLASSES[i].fields.len(), "{}", k.as_str());
            assert!(CLASSES[i].fields.iter().all(|r| r.read.class().is_none() || !r.read.readers().is_empty()));
        }
        assert!(VaultKind::BotCatchup.like_simulation());
        assert!(VaultKind::Helicopter.like_simulation());
        assert!(!VaultKind::LoadingTip.like_simulation());
        assert!(VaultKind::PostfxLayers.like_simulation(), "the layers' order is view");
        assert!(!VaultKind::Weather.like_simulation() && !VaultKind::AudioTuning.like_simulation());
        for b in BOUNDS {
            assert!(b.kind.spec().row(b.key).is_some_and(|r| r.read.class().is_some()) && b.min <= b.max);
        }
        for k in VaultKind::ALL {
            if let Some((key, _)) = distinct(k) {
                assert!(k.spec().row(key).is_some_and(|r| r.read.class().is_some()));
            }
        }
    }

    #[test]
    fn struct_members_fit() {
        for s in STRUCTS {
            for m in s.members {
                assert!(m.offset + 4 * m.len <= s.size, "{}.{}", s.name, m.name);
            }
        }
    }
}
