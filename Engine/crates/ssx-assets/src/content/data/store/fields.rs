use ssx_content::data::schema::{Class, FieldType, Scalar};
use ssx_formats::attrib::value::ValueKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Int,
    Float,
    Enum,
    MinMax,
    Slots,
    Ref,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Info,
    Template,
    Group,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    StoreChildren,
    Templates,
    Descriptions,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    Int(i64, i64),
    Factor,
    MinMax(i64),
    Slots(i64),
    Ref(Target),
}

pub struct Decoded {
    pub key: u32,
    pub part: Part,
    pub layout: Layout,
    pub range: Range,
    pub count: Option<(usize, usize)>,
    pub read_by: &'static str,
    pub note: &'static str,
}

const I32: i64 = i32::MAX as i64;
const LEVEL_ROWS: usize = 51;
const RARITIES: usize = 5;

const fn d(
    key: u32,
    part: Part,
    layout: Layout,
    range: Range,
    count: Option<(usize, usize)>,
    read_by: &'static str,
    note: &'static str,
) -> Decoded {
    Decoded { key, part, layout, range, count, read_by, note }
}

use Layout::{Enum, Float as F, Int, MinMax, Ref, Slots};
use Part::{Group, Info, Template};

// PORT(choice): a package's store record is checked against these ranges before it is used: an amount of credits or
// points 0 … i32::MAX (BILL, MONEYEARNED and COST are signed 32-bit columns), a percent 0 … 100 and a weight 0 … 1000
// (the generator draws below 100 and below 1000, so a value outside acts as the nearest bound), a value that becomes a
// profile column within that column (ssxv-meta.xml: LEVEL 0 … 50, NAMEFORMATID … EQUIPTYPEID 0 … 20, STAT1 … 6
// 0 … 100), a per-rarity table of the five rarities the disc's tables hold, a level table of at most 51 rows, a slot
// count 0 … 4 (the slot reader caps it there); the console reads the vault's values as they are (no packages).
pub const FIELDS: [Decoded; 39] = [
    d(
        0x69BB_AD40,
        Info,
        Int,
        Range::Int(0, I32),
        Some((1, LEVEL_ROWS)),
        "Rider_UpdateLevel 0x82490208 (MONEYEARNED, a signed 32-bit column)",
        "the credits a rider must have earned for each level",
    ),
    d(
        0x665F_A517,
        Info,
        Int,
        Range::Int(0, I32),
        Some((0, LEVEL_ROWS)),
        "Rider_PurchaseLevel 0x824993D0 (paid from BILL)",
        "the price of buying each level (0: earned only)",
    ),
    d(
        0x446D_D69D,
        Info,
        Slots,
        Range::Slots(4),
        Some((0, LEVEL_ROWS)),
        "the slot counts' reader 0x82496F40 (four slots at most)",
        "per level the slots of the suit, board, gear, boosts and geotags",
    ),
    d(
        0x1A3F_D5C3,
        Info,
        Ref,
        Range::Ref(Target::StoreChildren),
        Some((5, 5)),
        "StoreGen_Generate 0x82522FB8 → the template chooser 0x82520650",
        "the template group of each kind: suit, board, gear, boost, geotag",
    ),
    d(
        0x98AF_33F3,
        Info,
        Int,
        Range::Int(0, 1000),
        Some((RARITIES, RARITIES)),
        "0x82522FB8's rarity draw (below 1000, the weights summed in order)",
        "the rarities' weights out of 1000",
    ),
    d(
        0xCBD9_D504,
        Info,
        Int,
        Range::Int(0, 100),
        Some((RARITIES, RARITIES)),
        "0x82522FB8 (each a percent of the level's stat points range)",
        "the share of a level's stat range each rarity spans",
    ),
    d(
        0x01F0_1ABE,
        Info,
        F,
        Range::Factor,
        Some((RARITIES, RARITIES)),
        "0x82522FB8's price (not on suits or geotags)",
        "the price factor of each rarity",
    ),
    d(
        0x1FEF_6756,
        Info,
        MinMax,
        Range::MinMax(I32),
        Some((1, LEVEL_ROWS)),
        "0x82522FB8 (the rolled points, spread over the stats up to the cap)",
        "per level the stat points' range",
    ),
    d(
        0xE27A_B77B,
        Info,
        MinMax,
        Range::MinMax(100),
        Some((0, LEVEL_ROWS)),
        "0x82522FB8 (the bonus stat's value: a STAT column, 0 … 100)",
        "per level the bonus stat's range",
    ),
    d(
        0xA1A6_A9D3,
        Info,
        MinMax,
        Range::MinMax(I32),
        Some((1, 100)),
        "0x82522FB8's price (a bucket per share of the score 0 … 100, 0x82524948)",
        "the price range of each score bucket",
    ),
    d(
        0x59E3_CBF1,
        Info,
        Int,
        Range::Int(0, I32),
        Some((1, LEVEL_ROWS)),
        "0x82522FB8's price (row 5 for suits)",
        "the price's random spread per level",
    ),
    d(
        0x6E97_A28C,
        Info,
        Int,
        Range::Int(0, u32::MAX as i64),
        Some((1, ssx_content::limits::MAX_LIST)),
        "0x82522FB8 (minutes; a normal offer the last, a special one any)",
        "the offers' durations in minutes",
    ),
    d(
        0x7B55_AC0D,
        Info,
        MinMax,
        Range::MinMax(I32),
        None,
        "Store_Refresh 0x82524078 (minutes)",
        "the minutes between special offers",
    ),
    d(
        0x48D8_3C1E,
        Info,
        Enum,
        Range::Int(0, 4),
        None,
        "Store_Refresh 0x82524078 (the special offer's request)",
        "a special offer's lowest rarity",
    ),
    d(
        0x8129_F431,
        Info,
        Int,
        Range::Int(0, 100),
        None,
        "0x82522FB8 (below 100)",
        "the percent chance a special offer is a mystery item",
    ),
    d(
        0x1E82_2913,
        Info,
        Int,
        Range::Int(0, 100),
        None,
        "0x82522FB8 (a STAT column, 0 … 100)",
        "the most points one stat takes",
    ),
    d(
        0x0985_4FC3,
        Info,
        Enum,
        Range::Int(0, 5),
        None,
        "0x82522FB8 (compared with the item's rarity)",
        "the lowest rarity with a bonus stat",
    ),
    d(0xD059_1403, Info, F, Range::Factor, None, "0x82522FB8's price", "the price factor of an item with a bonus stat"),
    d(
        0xAAC3_9713,
        Info,
        Int,
        Range::Int(0, 21),
        None,
        "0x82522FB8 (a pick below it: NAMEFORMATID, 0 … 20)",
        "the name formats' variant count",
    ),
    d(
        0xF9C9_A6B2,
        Info,
        Int,
        Range::Int(0, 21),
        None,
        "0x82522FB8 (a pick below it: DESCRIPTORID, 0 … 20)",
        "the rareness words' variant count",
    ),
    d(
        0x1182_F749,
        Info,
        Int,
        Range::Int(0, 21),
        None,
        "0x82522FB8 (a pick below it: STATTYPEID, 0 … 20)",
        "the stat words' variant count",
    ),
    d(
        0xFC57_3105,
        Info,
        Int,
        Range::Int(0, 21),
        None,
        "0x82522FB8 (a pick below it: EQUIPTYPEID, 0 … 20)",
        "the kind words' variant count",
    ),
    d(
        0x4464_A727,
        Info,
        Int,
        Range::Int(0, 100),
        None,
        "the look chooser 0x82521948 (below 100)",
        "the percent chance a suit's bottom matches its top",
    ),
    d(
        0x0667_1AD9,
        Info,
        Int,
        Range::Int(0, 100),
        None,
        "the sell price 0x8248C218 (floor(cost · percent / 100))",
        "the sell price in percent of the cost",
    ),
    d(
        0x2CDB_E895,
        Info,
        Int,
        Range::Int(0, 100),
        None,
        "the score 0x82524948 (clamped to 0 … 100)",
        "a suit's score (its price bucket)",
    ),
    d(
        0xCE9C_0603,
        Template,
        Enum,
        Range::Int(-1, 15),
        None,
        "0x82522FB8 → GEARTYPE (GearItemType, −1 none)",
        "the item's slot",
    ),
    d(
        0x972C_8CB2,
        Template,
        Enum,
        Range::Int(0, 4),
        None,
        "0x82522FB8 → TYPE (EquipmentTypes)",
        "the item's kind: suit, board, gear, boost, geotag",
    ),
    d(
        0x0A78_9FA7,
        Template,
        Enum,
        Range::Int(0, 36),
        Some((0, 6)),
        "0x82522FB8 (the first six; GearStats_SumStat 0x82C64778 sums 0 … 36)",
        "the stats the item rolls",
    ),
    d(0xB862_10C3, Template, F, Range::Factor, None, "0x82522FB8's price", "the price factor"),
    d(
        0x2E98_BC3F,
        Template,
        Int,
        Range::Int(0, 100),
        None,
        "0x82522FB8 (below 100)",
        "the percent chance the item is locked to the current rider",
    ),
    d(
        0xE120_8475,
        Template,
        Int,
        Range::Int(0, 100),
        None,
        "0x82522FB8 (below 100, at the lowest bonus rarity or above)",
        "the percent chance of the bonus stat",
    ),
    d(
        0x5CAD_E5A0,
        Template,
        Int,
        Range::Int(0, 255),
        None,
        "the template chooser 0x82520650 (compared with the level index)",
        "the lowest rider level index it is offered at",
    ),
    d(
        0xDEF5_B19A,
        Template,
        Int,
        Range::Int(0, 255),
        None,
        "the template chooser 0x82520650 (compared with the level index)",
        "the highest rider level index it is offered at",
    ),
    d(
        0xEC0D_8C05,
        Template,
        Enum,
        Range::Int(0, 5),
        None,
        "the template chooser 0x82520650 (compared with the rarity)",
        "the lowest rarity it is offered at",
    ),
    d(
        0x57CE_9BD3,
        Template,
        Enum,
        Range::Int(0, 5),
        None,
        "the template chooser 0x82520650 (compared with the rarity)",
        "the highest rarity it is offered at",
    ),
    d(
        0xD867_E313,
        Template,
        Int,
        Range::Int(i32::MIN as i64, I32),
        None,
        "0x82522FB8 (spread over the stats up to the cap)",
        "fixed stat points (above 0), else the points are rolled",
    ),
    d(
        0x20BF_EB89,
        Template,
        Enum,
        Range::Int(0, 36),
        Some((0, 37)),
        "0x82522FB8 (one picked)",
        "the bonus stat's candidates",
    ),
    d(
        0xB251_4A1A,
        Template,
        Ref,
        Range::Ref(Target::Descriptions),
        Some((0, 2)),
        "the look chooser 0x82521948 (the first two)",
        "the item's looks, else one is chosen",
    ),
    d(
        0x95DA_EEAD,
        Group,
        Ref,
        Range::Ref(Target::Templates),
        Some((0, ssx_content::limits::MAX_LIST)),
        "the template chooser 0x82520650",
        "the group's templates",
    ),
];

pub fn field_type(d: &Decoded, targets: &[String]) -> FieldType {
    let s = FieldType::Scalar;
    let int = |lo: i64, hi: i64| s(Scalar::Int { min: lo, max: hi });
    let item = match d.range {
        Range::Int(lo, hi) => int(lo, hi),
        Range::Factor => s(Scalar::Float { min: 0.0, max: f64::from(f32::MAX), f32: true }),
        Range::MinMax(hi) => FieldType::Tuple(vec![int(0, hi), int(0, hi)]),
        Range::Slots(hi) => FieldType::Tuple(vec![int(0, hi); 5]),
        Range::Ref(_) => s(Scalar::Text { max: ssx_content::limits::MAX_SHORT_TEXT, one_of: targets.to_vec() }),
    };
    match d.count {
        Some((min, max)) => FieldType::List { elem: Box::new(item), min, max, ascending: false },
        None => item,
    }
}

pub const CLASS: Class = Class::Presentation;

pub fn layout_fits(layout: Layout, kind: ValueKind, name: &str, size: u32) -> bool {
    match layout {
        Int => matches!(kind, ValueKind::Int8 | ValueKind::UInt8 | ValueKind::Int32 | ValueKind::UInt32),
        F => kind == ValueKind::Float,
        Enum => kind == ValueKind::Raw && size == 4,
        MinMax => kind == ValueKind::Raw && size == 8 && name.ends_with("MinMaxPair"),
        Slots => kind == ValueKind::Raw && size == 5 && name.ends_with("LevelSlotInfo"),
        Ref => matches!(kind, ValueKind::ClassRefSpec(_)),
    }
}
