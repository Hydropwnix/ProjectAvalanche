use super::super::schema::{Class, FieldSchema, FieldType, RecordSchema, Scalar};
use super::{f, generated, id, s};
use crate::live::view::{MAX_DISTANCE, MAX_ITEMS, MAX_PITCH};
use crate::recipe::{CAMERA_KEYS, GEAR_KINDS, ID_KEYS, KEYS, MAX_SIDE};

#[cfg(test)]
mod tests;

const F32_MAX: f64 = f32::MAX as f64;

const CLASS: Class = Class::View;
const NO_SIM_ROW: &str = "the session's view rule applies; no row of the sim content id (content.md §33.7)";

fn float(min: f64, max: f64) -> FieldType {
    s(Scalar::Float { min, max, f32: true })
}

fn ids(kinds: &[crate::Kind]) -> FieldType {
    match kinds {
        [one] => id(*one),
        more => FieldType::OneOf(more.iter().map(|k| id(*k)).collect()),
    }
}

fn field(ty: FieldType, source: &str) -> FieldSchema {
    let mut x = f(ty, CLASS, source);
    x.note = NO_SIM_ROW.into();
    x
}

fn camera() -> RecordSchema {
    let distance = f64::from(MAX_DISTANCE);
    let pitch = f64::from(MAX_PITCH);
    let mut target = field(
        FieldType::Tuple(vec![float(-distance, distance); 3]),
        "the point looked at, in the subject's metres (absent: its bounds' centre)",
    );
    target.note = format!("within {MAX_DISTANCE} m of the origin; {NO_SIM_ROW}");
    generated(
        "camera",
        &CAMERA_KEYS,
        vec![
            (
                "yaw",
                field(float(-F32_MAX, F32_MAX), "degrees the subject turns about its vertical axis (0 when absent)"),
            ),
            (
                "pitch",
                field(float(-pitch, pitch), "degrees of the camera above the target, up positive (0 when absent)"),
            ),
            (
                "distance",
                field(
                    float(f64::from(f32::from_bits(1)), distance),
                    "metres from the target (absent: the subject fits)",
                ),
            ),
            ("target", target),
        ],
    )
}

pub fn render_recipe() -> RecordSchema {
    let side = || {
        let mut x = field(s(Scalar::Int { min: 1, max: i64::from(MAX_SIDE) }), "the picture's pixels");
        x.optional = false;
        x
    };
    let mut typed: Vec<(&str, FieldSchema)> =
        ID_KEYS.iter().map(|&(k, kinds)| (k, field(ids(kinds), "an id the registry provides"))).collect();
    let gear = FieldType::List { elem: Box::new(ids(GEAR_KINDS)), min: 0, max: MAX_ITEMS, ascending: false };
    let mut gear = field(gear, "what the rider wears besides the suit and the board");
    gear.note = format!("at most {MAX_ITEMS} items with the suit and the board; {NO_SIM_ROW}");
    let mut hold = field(float(0.0, F32_MAX), "seconds into `anim` (0 when absent)");
    hold.note = format!("only with `anim`; {NO_SIM_ROW}");
    typed.extend([
        ("gear", gear),
        ("hold", hold),
        ("camera", field(FieldType::Table(Box::new(camera())), "the view's camera")),
        ("width", side()),
        ("height", side()),
    ]);
    generated("render recipe", &KEYS, typed)
}
