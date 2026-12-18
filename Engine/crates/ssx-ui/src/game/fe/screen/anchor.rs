use super::{FOCUS, Segment};
use crate::avm1::Ctx;
use crate::avm1::object::ObjId;
use crate::avm1::value::Value;
use crate::display::{InstanceId, InstanceKind};
use crate::geom::{Cxform, RectF};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    Entering,
    Shown,
    Leaving,
}

impl Transition {
    pub const NAMES: &[&str] = &["entering", "shown", "leaving"];

    pub fn as_str(self) -> &'static str {
        match self {
            Transition::Entering => "entering",
            Transition::Shown => "shown",
            Transition::Leaving => "leaving",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    Clip,
    List,
    Grid,
    Text,
    Shape,
    Bitmap,
}

impl ClipKind {
    pub const NAMES: &[&str] = &["clip", "list", "grid", "text", "shape", "bitmap"];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub item: i32,
    pub stage: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnchorState {
    pub stage: [f32; 4],
    pub visible: bool,
    pub alpha: f32,
    pub kind: ClipKind,
    pub focus: Option<Focus>,
    pub transition: Transition,
}

fn data(cx: &Ctx, obj: ObjId, name: &str) -> Option<Value> {
    let mut cur = Some(obj);
    for _ in 0..64 {
        let o = cx.vm.heap.get(cur?)?;
        if let Some(p) = o.props.get(name) {
            return p.accessor.is_none().then(|| p.value.clone());
        }
        cur = o.proto.as_object();
    }
    None
}

fn list_kind(cx: &Ctx, clip: InstanceId) -> Option<ClipKind> {
    let &obj = cx.vm.display_objs.get(&clip)?;
    let menu = ["GetCellByIndex", "GetSelectedIndex", "SetSelectedIndex", "CanHighlightIndex"];
    if !menu.iter().all(|m| data(cx, obj, m).is_some()) {
        return None;
    }
    let grid = ["MoveHighlightRight", "GetRowByCellIndex"].iter().all(|m| data(cx, obj, m).is_some());
    Some(if grid { ClipKind::Grid } else { ClipKind::List })
}

pub(super) fn kind_of(cx: &Ctx, id: InstanceId) -> ClipKind {
    match cx.player.get(id).map(|i| &i.kind) {
        Some(InstanceKind::Sprite(_)) => list_kind(cx, id).unwrap_or(ClipKind::Clip),
        Some(InstanceKind::EditText(_) | InstanceKind::StaticText) => ClipKind::Text,
        Some(InstanceKind::Bitmap) => ClipKind::Bitmap,
        _ => ClipKind::Shape,
    }
}

fn focused(cx: &mut Ctx, list: InstanceId) -> Result<(InstanceId, i32), String> {
    let obj = cx.object_for(list);
    let num = |cx: &Ctx, n: &str| match data(cx, obj, n) {
        Some(Value::Number(v)) if v.is_finite() => Some(v),
        _ => None,
    };
    let index = num(cx, "mSelectedCellIndex").ok_or("the list has no focused cell (mSelectedCellIndex)")?;
    let first = num(cx, "mFirstVisibleItemIndex").unwrap_or(0.0);
    let total = num(cx, "mNumTotalItems").unwrap_or(0.0).clamp(0.0, f64::from(i32::MAX)) as i32;
    let circular = matches!(data(cx, obj, "mIsCircular"), Some(Value::Bool(true))) && total > 0;
    let raw = (first + index).clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let item = if circular { raw.rem_euclid(total) } else { raw };
    let get = data(cx, obj, "GetCellByIndex").filter(|f| cx.is_function(f)).ok_or("the list has no GetCellByIndex")?;
    let cell = cx.call_top(&get, Value::Object(obj), &[Value::Number(index)]);
    let clip = cx.display_of(&cell).ok_or("the focused cell is no clip on the screen")?;
    Ok((clip, item))
}

pub(super) fn focused_cell(cx: &mut Ctx, list: InstanceId) -> Result<InstanceId, String> {
    if list_kind(cx, list).is_none() {
        return Err("no list or grid".into());
    }
    focused(cx, list).map(|(c, _)| c)
}

fn stage_rect(cx: &Ctx, id: InstanceId) -> [f32; 4] {
    let local = crate::display::hit::drawn_bounds(cx.player, cx.lib, id);
    let m = cx.player.drawn_matrix(id);
    let r = if local.is_empty() { RectF::EMPTY } else { local.transform(&m) };
    if r.is_empty() {
        return [m.tx / 20.0, m.ty / 20.0, 0.0, 0.0];
    }
    [r.x0 / 20.0, r.y0 / 20.0, (r.x1 - r.x0) / 20.0, (r.y1 - r.y0) / 20.0]
}

pub fn read(cx: &mut Ctx, root: InstanceId, path: &[Segment]) -> Result<AnchorState, String> {
    let sensitive = cx.player.get(root).is_some_and(|r| cx.lib.movie(r.movie).version >= 7);
    let mut cur = root;
    let mut walked = String::new();
    for seg in path {
        cur = match seg {
            Segment::Name(n) => cx.player.child_by_name(cur, n, sensitive).ok_or_else(|| {
                let at = if walked.is_empty() { "the screen's root".to_string() } else { walked.clone() };
                format!("no clip {n} in {at}")
            })?,
            Segment::Focus if list_kind(cx, cur).is_none() => return Err(format!("{walked} is no list or grid")),
            Segment::Focus => focused(cx, cur)?.0,
        };
        if !walked.is_empty() {
            walked.push('.');
        }
        walked.push_str(match seg {
            Segment::Name(n) => n,
            Segment::Focus => FOCUS,
        });
    }
    let mut visible = true;
    let mut chain = Vec::new();
    let mut placed = 1.0;
    let mut at = Some(cur);
    while let Some(id) = at {
        let Some(inst) = cx.player.get(id) else { break };
        visible &= inst.visible;
        chain.push(inst.cxform);
        placed *= cx.player.hud_placements.get(&id).map_or(1.0, |p| p.alpha);
        at = inst.parent;
    }
    let cxform = chain.iter().rev().fold(Cxform::IDENTITY, |acc, c| acc.concat(c));
    let alpha = cxform.apply([1.0; 4])[3] * placed;
    let kind = kind_of(cx, cur);
    let focus = match kind {
        ClipKind::List | ClipKind::Grid => {
            focused(cx, cur).ok().map(|(cell, item)| Focus { item, stage: stage_rect(cx, cell) })
        }
        _ => None,
    };
    Ok(AnchorState { stage: stage_rect(cx, cur), visible, alpha, kind, focus, transition: Transition::Shown })
}
