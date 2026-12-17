use std::collections::BTreeMap;

use serde_json::{Map, Value as Json};

use crate::avm1::Ctx;
use crate::display::InstanceId;
use crate::geom::RectF;

pub const MEMBER: &str = "hud_layout";
pub const GRID: f32 = 8.0;
pub const STAGE: (f32, f32) = (1280.0, 720.0);
pub const OPACITY_STEP: u8 = 5;
pub const SIZE_STEP: u16 = 5;
pub const SIZES: (u16, u16) = (50, 200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Element {
    pub id: &'static str,
    pub binding: &'static str,
    pub label: &'static str,
}

const fn el(id: &'static str, binding: &'static str, label: &'static str) -> Element {
    Element { id, binding, label }
}

// PORT(choice): the HUD's layout (issue 154): each of these clips, the root the port's HUD binds for one of the HUD's
// parts, is drawn moved by the player's offset, sized by their size about its box's centre and faded by their
// opacity; the console's HUD has fixed places and sizes and no opacity setting.
pub const ELEMENTS: [Element; 13] = [
    el("frame", "db_hud_frame", "TXT_AVA_HUD_FRAME"),
    el("time", "db_hud_time_panel", "TXT_AVA_HUD_TIME"),
    el("score", "db_hud_scoring_component", "TXT_AVA_HUD_SCORE"),
    el("trick", "db_hud_trick_combo", "TXT_AVA_HUD_TRICK"),
    el("grab", "db_hud_trick_grabindicator", "TXT_AVA_HUD_GRAB"),
    el("wingsuit", "db_hud_trick_wingsuit_timer", "TXT_AVA_HUD_WINGSUIT"),
    el("rewind", "db_hud_rewindindicator", "TXT_AVA_HUD_REWIND"),
    el("meters", "db_hud_meters", "TXT_AVA_HUD_METERS"),
    el("boost", "db_hud_boostnotification", "TXT_AVA_HUD_BOOST"),
    el("leaderboard", "db_hud_dynamic_leaderboard", "TXT_AVA_HUD_LEADERBOARD"),
    el("finish", "db_hud_finishmessage_container", "TXT_AVA_HUD_FINISH"),
    el("hint", "db_hud_hint_container", "TXT_AVA_HUD_HINT"),
    el("nis", "db_hud_nisprompt_container", "TXT_AVA_HUD_NIS"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub opacity: u8,
    pub size: u16,
    pub pivot: Option<[f32; 2]>,
}

impl Default for Placement {
    fn default() -> Self {
        Placement { x: 0.0, y: 0.0, opacity: 100, size: 100, pivot: None }
    }
}

impl Placement {
    pub fn is_default(&self) -> bool {
        Placement { pivot: None, ..*self } == Placement::default()
    }

    pub fn alpha(&self) -> f32 {
        f32::from(self.opacity.min(100)) / 100.0
    }

    pub fn scale(&self) -> f32 {
        f32::from(self.size.clamp(SIZES.0, SIZES.1)) / 100.0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudLayout {
    placed: BTreeMap<String, Placement>,
}

fn clamp_offset(v: f32, span: f32) -> f32 {
    if v.is_finite() { v.clamp(-span, span) } else { 0.0 }
}

impl HudLayout {
    pub fn get(&self, id: &str) -> Placement {
        self.placed.get(id).copied().unwrap_or_default()
    }

    pub fn set(&mut self, id: &str, p: Placement) {
        let p = Placement {
            x: clamp_offset(p.x, STAGE.0),
            y: clamp_offset(p.y, STAGE.1),
            opacity: p.opacity.min(100),
            size: p.size.clamp(SIZES.0, SIZES.1),
            pivot: p.pivot.filter(|c| c.iter().all(|v| v.is_finite())),
        };
        if p.is_default() {
            self.placed.remove(id);
        } else {
            self.placed.insert(id.to_string(), p);
        }
    }

    pub fn is_default(&self) -> bool {
        self.placed.is_empty()
    }

    pub fn from_json(v: Option<&Json>, problems: &mut Vec<String>) -> HudLayout {
        let mut out = HudLayout::default();
        let Some(v) = v else { return out };
        let Some(m) = v.as_object() else {
            problems.push(format!("settings.json: `{MEMBER}` is not an object"));
            return out;
        };
        for (id, p) in m {
            if !ELEMENTS.iter().any(|e| e.id == id) {
                problems.push(format!("settings.json: `{MEMBER}` names no HUD part `{id}`"));
                continue;
            }
            let num = |k: &str| p.get(k).and_then(Json::as_f64).filter(|f| f.is_finite());
            let (Some(x), Some(y), Some(opacity)) = (num("x"), num("y"), num("opacity")) else {
                problems.push(format!("settings.json: `{MEMBER}.{id}` needs the numbers x, y and opacity"));
                continue;
            };
            let size = match p.get("size") {
                None => 100.0,
                Some(v) => match v.as_f64().filter(|f| f.is_finite()) {
                    Some(f) => f,
                    None => {
                        problems.push(format!("settings.json: `{MEMBER}.{id}.size` is not a number"));
                        100.0
                    }
                },
            };
            let size = size.clamp(f64::from(SIZES.0), f64::from(SIZES.1)).round() as u16;
            let opacity = opacity.clamp(0.0, 100.0).round() as u8;
            let pivot = match (num("px"), num("py")) {
                (Some(px), Some(py)) => Some([px as f32, py as f32]),
                _ => None,
            };
            out.set(id, Placement { x: x as f32, y: y as f32, opacity, size, pivot });
        }
        out
    }

    pub fn to_json(&self) -> Json {
        let mut m = Map::new();
        for (id, p) in &self.placed {
            let mut o = Map::new();
            o.insert("x".into(), Json::from(f64::from(p.x)));
            o.insert("y".into(), Json::from(f64::from(p.y)));
            o.insert("opacity".into(), Json::from(p.opacity));
            o.insert("size".into(), Json::from(p.size));
            if let Some([px, py]) = p.pivot {
                o.insert("px".into(), Json::from(f64::from(px)));
                o.insert("py".into(), Json::from(f64::from(py)));
            }
            m.insert(id.clone(), Json::Object(o));
        }
        Json::Object(m)
    }
}

pub fn snap(v: f32) -> f32 {
    (v / GRID).round() * GRID
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub element: usize,
    pub instance: Option<InstanceId>,
    pub rect: Option<RectF>,
    pub example: bool,
    pub stand_in: bool,
}

// TODO(guess): where the hint panel shows when the layout screen has none to measure; each hint places its own panel.
const HINT_STAND_IN: RectF = RectF { x0: 440.0, y0: 150.0, x1: 840.0, y1: 280.0 };

// TODO(guess): the dynamic leaderboard's clips hold a fifth row and a wider backer than it shows; its stand-in takes
// the four rows a race against three riders shows (measured in twips in its clip).
fn stand_in_bounds(id: &str) -> Option<RectF> {
    (id == "leaderboard").then_some(RectF { x0: 1338.0, y0: 0.0, x1: 6250.0, y1: 2680.0 })
}

// PORT(choice): in windows wider than 16:9 the leaderboard is drawn moved right by the window's extra stage width
// (`draw::render`, past its clips' own places), so its box is moved with it.
const WIDE_SHIFTED: [&str; 1] = ["leaderboard"];

// PORT(choice): the score's flow bar (its glowing fill and the lines out from it) is drawn in a lightening blend, which
// a part's box otherwise leaves out (as glows); the score's box takes it in, so that it holds the score, the bar and
// the multiplier.
const LIT: [&str; 1] = ["score"];

fn on_stage(r: RectF, extra: f32) -> Option<RectF> {
    let r = RectF::new(r.x0.max(-extra), r.y0.max(0.0), r.x1.min(STAGE.0 + extra), r.y1.min(STAGE.1));
    (r.x1 - r.x0 >= 4.0 && r.y1 - r.y0 >= 4.0).then_some(r)
}

// PORT(choice): on the layout screen (`examples`) a part the HUD hides is measured and drawn as if shown; a part that
// would still draw nothing gets a stand-in block over the space its clips take, so that every part has a box.
pub fn find(cx: &mut Ctx, bound: &[(String, String)], examples: bool) -> Vec<Shown> {
    let mut out = Vec::new();
    for (k, e) in ELEMENTS.iter().enumerate() {
        let instance = bound.iter().find(|(n, _)| n == e.binding).and_then(|(_, path)| {
            let mut clip = crate::game::clip::Clip::bind(cx, path);
            clip.instance(cx)
        });
        let Some(instance) = instance else {
            if examples && e.id == "hint" {
                out.push(Shown {
                    element: k,
                    instance: None,
                    rect: Some(HINT_STAND_IN),
                    example: true,
                    stand_in: true,
                });
            }
            continue;
        };
        let lit = LIT.contains(&e.id);
        let drawn = if lit {
            crate::display::hit::drawn_bounds_lit(cx.player, cx.lib, instance, false)
        } else {
            crate::display::hit::drawn_bounds(cx.player, cx.lib, instance)
        };
        let visible = !drawn.is_empty() && cx.player.get(instance).is_some_and(|i| i.visible);
        let example = !visible && examples;
        let mut local = match (example, lit) {
            (false, _) => drawn,
            (true, false) => crate::display::hit::example_bounds(cx.player, cx.lib, instance),
            (true, true) => crate::display::hit::drawn_bounds_lit(cx.player, cx.lib, instance, true),
        };
        let stand_in = example && local.is_empty();
        if stand_in {
            local = stand_in_bounds(e.id)
                .unwrap_or_else(|| crate::display::hit::layout_bounds(cx.player, cx.lib, instance));
        }
        let finite = [local.x0, local.y0, local.x1, local.y1].iter().all(|v| v.is_finite());
        let extra = cx.player.hud_extra as f32;
        let shift = if WIDE_SHIFTED.contains(&e.id) { extra } else { 0.0 };
        let rect = (!local.is_empty() && finite)
            .then(|| {
                let world = local.transform(&cx.player.world_matrix(instance));
                RectF::new(world.x0 / 20.0 + shift, world.y0 / 20.0, world.x1 / 20.0 + shift, world.y1 / 20.0)
            })
            .and_then(|r| if stand_in { on_stage(r, extra) } else { Some(r) });
        out.push(Shown { element: k, instance: Some(instance), rect, example, stand_in });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_keeps_only_moved_or_faded_parts_and_reads_back() {
        let mut l = HudLayout::default();
        l.set("time", Placement { x: 16.0, y: -8.0, opacity: 60, size: 120, pivot: Some([150.0, 116.0]) });
        l.set("score", Placement { pivot: Some([1.0, 2.0]), ..Placement::default() });
        assert_eq!(
            l.to_json(),
            serde_json::json!({"time": {"x": 16.0, "y": -8.0, "opacity": 60, "size": 120, "px": 150.0, "py": 116.0}})
        );
        let mut problems = Vec::new();
        let back = HudLayout::from_json(Some(&l.to_json()), &mut problems);
        assert_eq!(back, l);
        assert!(problems.is_empty());
    }

    #[test]
    fn a_bad_entry_is_told_and_left_out() {
        let mut problems = Vec::new();
        let v = serde_json::json!({"nope": {"x": 1, "y": 1, "opacity": 1}, "time": {"x": "a"}, "score": {"x": 1e9, "y": 0, "opacity": 250}});
        let l = HudLayout::from_json(Some(&v), &mut problems);
        assert_eq!(problems.len(), 2);
        assert_eq!(l.get("score"), Placement { x: STAGE.0, ..Placement::default() });
        assert_eq!(l.get("time"), Placement::default());
    }

    #[test]
    fn offsets_snap_to_the_grid() {
        assert_eq!(snap(11.0), 8.0);
        assert_eq!(snap(13.0), 16.0);
        assert_eq!(snap(-3.0), 0.0);
    }

    #[test]
    fn every_part_binds_a_name_the_hud_binds() {
        let names = super::super::HudProvider::default().binding_names();
        for e in ELEMENTS {
            assert!(names.contains(&e.binding), "{}", e.binding);
        }
    }
}
