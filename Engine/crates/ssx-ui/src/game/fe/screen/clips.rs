use super::anchor::{ClipKind, kind_of};
use super::{FOCUS, Segment};
use crate::avm1::Ctx;
use crate::display::InstanceId;

#[derive(Clone, Debug, PartialEq)]
pub struct ClipEntry {
    pub path: String,
    pub kind: ClipKind,
    pub stage: [f32; 4],
    pub visible: bool,
}

pub fn list(cx: &mut Ctx, root: InstanceId, max: usize) -> Vec<ClipEntry> {
    let mut out = Vec::new();
    let mut stack: Vec<(InstanceId, String)> = vec![(root, String::new())];
    let mut visits = 0;
    while let Some((id, path)) = stack.pop() {
        visits += 1;
        if visits > super::MAX_VISITS || out.len() >= max {
            break;
        }
        let kind = if id == root { ClipKind::Clip } else { kind_of(cx, id) };
        if id != root {
            let segs = super::parse_path(&path).unwrap_or_default();
            let st = super::read(cx, root, &segs);
            let (stage, visible) = st.map_or(([0.0; 4], false), |s| (s.stage, s.visible));
            out.push(ClipEntry { path: path.clone(), kind, stage, visible });
        }
        let mut next = Vec::new();
        if matches!(kind, ClipKind::List | ClipKind::Grid) && path.split('.').count() < super::MAX_SEGMENTS {
            let segs: Vec<Segment> = super::parse_path(&format!("{path}.{FOCUS}")).unwrap_or_default();
            if let Ok(cell) = resolve(cx, root, &segs) {
                next.push((cell, format!("{path}.{FOCUS}")));
            }
        }
        for (_, c) in cx.player.children(id).into_iter().rev() {
            let Some(name) = cx.player.get(c).map(|i| i.name.clone()).filter(|n| !n.is_empty()) else { continue };
            if name.len() > super::MAX_SEGMENT_BYTES || name.contains('.') || name == FOCUS {
                continue;
            }
            let p = if path.is_empty() { name } else { format!("{path}.{name}") };
            if p.len() <= super::MAX_PATH_BYTES {
                next.push((c, p));
            }
        }
        stack.extend(next.into_iter().rev());
    }
    out
}

fn resolve(cx: &mut Ctx, root: InstanceId, segs: &[Segment]) -> Result<InstanceId, String> {
    let sensitive = cx.player.get(root).is_some_and(|r| cx.lib.movie(r.movie).version >= 7);
    let mut cur = root;
    for s in segs {
        cur = match s {
            Segment::Name(n) => cx.player.child_by_name(cur, n, sensitive).ok_or("no clip")?,
            Segment::Focus => super::anchor::focused_cell(cx, cur)?,
        };
    }
    Ok(cur)
}
