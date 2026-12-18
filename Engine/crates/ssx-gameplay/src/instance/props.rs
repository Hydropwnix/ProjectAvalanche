use std::sync::Arc;

use glam::{Quat, Vec3};
use ssx_net_proto::props::{
    MAX_PROP_OBJECT_BYTES, MAX_PROP_OBJECTS, MAX_PROP_SPANS, MAX_PROPS, PropSpan, PropTransform, PropsView,
};

use crate::validate::{PropSolid, ShapePiece, SolidPiece, shape_pieces};

// PORT(choice): 8 192 triangles, twice the disc's largest object collision (`dam_section_left_hls_physicsobject.pob`'s
// 4 126 triangles in 57 clusters; median 324 over the 255 `.pob` files); a prop's triangles enter every client's
// collision of the instance and the validation's replay; the console had no scripts.
pub const MAX_PROP_TRIANGLES: usize = 8192;
// PORT(choice): 32 768 triangles (four of the largest props; the layer every client builds when the props change, the
// validation's chord tests); the console had no scripts.
pub const MAX_INSTANCE_PROP_TRIANGLES: usize = 32_768;
// PORT(choice): 512 m; the disc's largest object collision's longest side is 351 m (over the 255 `.pob` files; median
// 38.5 m); the console had no scripts.
pub const MAX_PROP_EXTENT_M: f32 = 512.0;
// PORT(choice): 30 ticks (1 s) after the end; a client whose steps lag the server's time by more puts the span's end in
// late (its own collision only; the validation keeps the span longer, `VALIDATION_KEEP_TICKS`); the console had no
// scripts.
pub const VIEW_KEEP_TICKS: u32 = 30;
// PORT(choice): 330 ticks (11 s); a span dropped earlier is not checked (never an honest run refused); the console had
// no scripts.
pub const VALIDATION_KEEP_TICKS: u32 = 330;
// PORT(choice): 256 spans (16 moves a second of a package's props for 11 s, beside 48 live props); the console had no
// scripts.
pub const MAX_KEPT_SPANS: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct PropShape {
    pieces: Vec<ShapePiece>,
    triangles: usize,
    side: f32,
}

impl PropShape {
    pub fn new(triangles: &[[Vec3; 3]]) -> Result<Self, String> {
        if triangles.len() > MAX_PROP_TRIANGLES {
            return Err(format!(
                "its collision is {} triangles (at most {MAX_PROP_TRIANGLES} a prop)",
                triangles.len()
            ));
        }
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for c in triangles.iter().flatten() {
            if !c.is_finite() {
                return Err("its collision has a corner that is not finite".into());
            }
            (lo, hi) = (lo.min(*c), hi.max(*c));
        }
        let side = if triangles.is_empty() { 0.0 } else { (hi - lo).max_element() };
        Ok(Self { pieces: shape_pieces(triangles), triangles: triangles.len(), side })
    }

    pub fn pieces(&self) -> &[ShapePiece] {
        &self.pieces
    }

    pub fn triangles(&self) -> usize {
        self.triangles
    }

    pub fn extent(&self, scale: f32) -> f32 {
        self.side * scale
    }
}

pub fn place(t: &PropTransform, p: Vec3) -> Vec3 {
    let [x, y, z, w] = t.rotation;
    Vec3::from_array(t.position) + Quat::from_xyzw(x, y, z, w) * (Vec3::splat(t.scale) * p)
}

#[derive(Clone, Debug)]
pub struct PropRecord {
    pub key: u64,
    pub id: u32,
    pub package: String,
    pub object: String,
    pub shape: Arc<PropShape>,
    pub transform: PropTransform,
    pub from: u32,
    pub until: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropRefusal(pub String);

impl std::fmt::Display for PropRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn refused<T>(why: impl Into<String>) -> Result<T, PropRefusal> {
    Err(PropRefusal(why.into()))
}

#[derive(Clone, Debug, Default)]
pub struct Props {
    records: Vec<PropRecord>,
    next: u32,
    generation: u64,
    latest: u32,
}

impl Props {
    fn effective(&mut self, at: u32) -> u32 {
        self.latest = self.latest.max(at);
        self.latest
    }

    pub fn records(&self) -> &[PropRecord] {
        &self.records
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn live(&self, key: u64) -> Option<usize> {
        self.records.iter().position(|r| r.key == key && r.until.is_none())
    }

    pub fn live_props(&self) -> impl Iterator<Item = (u64, &str, usize)> + '_ {
        self.records.iter().filter(|r| r.until.is_none()).map(|r| (r.key, r.package.as_str(), r.shape.triangles))
    }

    fn in_view(&self, now: u32) -> impl Iterator<Item = &PropRecord> + '_ {
        self.records.iter().filter(move |r| r.until.is_none_or(|u| u.saturating_add(VIEW_KEEP_TICKS) > now))
    }

    fn view_fits(&self, now: u32, extra: usize, object: Option<&str>) -> Result<(), PropRefusal> {
        let spans = self.in_view(now).count() + extra;
        if spans > MAX_PROP_SPANS {
            return refused(format!(
                "the instance's props hold {} spans (at most {MAX_PROP_SPANS}: the live props' and those ended in the \
                 last second)",
                spans - extra
            ));
        }
        let mut objects: Vec<&str> = self.in_view(now).map(|r| r.object.as_str()).collect();
        objects.extend(object);
        objects.sort_unstable();
        objects.dedup();
        let bytes: usize = objects.iter().map(|o| o.len()).sum();
        if objects.len() > MAX_PROP_OBJECTS || bytes > MAX_PROP_OBJECT_BYTES {
            return refused(format!(
                "the instance's props would show {} objects of {bytes} bytes of ids (at most {MAX_PROP_OBJECTS} of \
                 {MAX_PROP_OBJECT_BYTES})",
                objects.len()
            ));
        }
        Ok(())
    }

    pub fn create(
        &mut self,
        key: u64,
        package: &str,
        object: &str,
        shape: Arc<PropShape>,
        transform: PropTransform,
        (now, at): (u32, u32),
    ) -> Result<u32, PropRefusal> {
        let at = at.max(self.latest);
        transform.check().map_err(PropRefusal)?;
        let extent = shape.extent(transform.scale);
        if extent.is_nan() || extent > MAX_PROP_EXTENT_M {
            return refused(format!("it spans {extent:.1} m placed (at most {MAX_PROP_EXTENT_M} m)"));
        }
        if self.records.iter().any(|r| r.key == key) {
            return refused("the prop is placed already");
        }
        let live = self.live_props().count();
        if live >= MAX_PROPS {
            return refused(format!("the instance has {live} props (at most {MAX_PROPS})"));
        }
        let triangles: usize = self.live_props().map(|(_, _, t)| t).sum::<usize>() + shape.triangles;
        if triangles > MAX_INSTANCE_PROP_TRIANGLES {
            return refused(format!(
                "the instance's props would be {triangles} collision triangles (at most {MAX_INSTANCE_PROP_TRIANGLES})"
            ));
        }
        self.view_fits(now, 1, Some(object))?;
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or(PropRefusal("the level placed 2^32 props".into()))?;
        let (package, object) = (package.to_string(), object.to_string());
        self.records.push(PropRecord { key, id, package, object, shape, transform, from: at, until: None });
        self.generation += 1;
        self.effective(at);
        Ok(id)
    }

    pub fn moved(
        &mut self,
        key: u64,
        package: &str,
        transform: PropTransform,
        (now, at): (u32, u32),
    ) -> Result<(), PropRefusal> {
        let at = at.max(self.latest);
        transform.check().map_err(PropRefusal)?;
        let i = self.live(key).ok_or(PropRefusal("the prop is not placed (removed, or its level ended)".into()))?;
        if self.records[i].package != package {
            return refused("the prop is another package's");
        }
        let extent = self.records[i].shape.extent(transform.scale);
        if extent.is_nan() || extent > MAX_PROP_EXTENT_M {
            return refused(format!("it spans {extent:.1} m placed (at most {MAX_PROP_EXTENT_M} m)"));
        }
        if self.records[i].from >= at {
            self.records[i].transform = transform;
            self.generation += 1;
            self.effective(at);
            return Ok(());
        }
        self.view_fits(now, 1, None)?;
        self.generation += 1;
        self.effective(at);
        let mut next = self.records[i].clone();
        self.records[i].until = Some(at);
        (next.transform, next.from) = (transform, at);
        self.records.push(next);
        self.trim();
        Ok(())
    }

    fn end(&mut self, i: usize, at: u32) {
        self.generation += 1;
        if self.records[i].from >= at {
            self.records.remove(i);
        } else {
            self.records[i].until = Some(at);
        }
    }

    pub fn remove(&mut self, key: u64, package: &str, at: u32) -> Result<(), PropRefusal> {
        let i = self.live(key).ok_or(PropRefusal("the prop is not placed (removed, or its level ended)".into()))?;
        if self.records[i].package != package {
            return refused("the prop is another package's");
        }
        let at = self.effective(at);
        self.end(i, at);
        self.trim();
        Ok(())
    }

    pub fn withdraw(&mut self, package: &str, at: u32) -> Vec<u64> {
        let at = self.effective(at);
        let mut gone = Vec::new();
        while let Some(i) = self.records.iter().position(|r| r.package == package && r.until.is_none()) {
            gone.push(self.records[i].key);
            self.end(i, at);
        }
        self.trim();
        gone
    }

    pub fn reset(&mut self) -> Vec<u64> {
        let gone = self.live_props().map(|(k, _, _)| k).collect();
        let (generation, latest) = (self.generation + 1, self.latest);
        *self = Props { generation, latest, ..Props::default() };
        gone
    }

    pub fn prune(&mut self, now: u32) -> bool {
        let left_view = |r: &PropRecord| r.until.is_some_and(|u| u.saturating_add(VIEW_KEEP_TICKS) == now);
        let changed = self.records.iter().any(left_view);
        let before = self.records.len();
        self.records.retain(|r| r.until.is_none_or(|u| u.saturating_add(VALIDATION_KEEP_TICKS) > now));
        if self.records.len() != before {
            self.generation += 1;
        }
        changed
    }

    fn trim(&mut self) {
        let ended = self.records.iter().filter(|r| r.until.is_some()).count();
        for _ in MAX_KEPT_SPANS..ended {
            let oldest = self.records.iter().enumerate().filter_map(|(i, r)| Some((r.until?, i))).min();
            if let Some((_, i)) = oldest {
                self.records.remove(i);
                self.generation += 1;
            }
        }
    }

    pub fn view(&self, now: u32) -> Result<PropsView, String> {
        let mut records: Vec<&PropRecord> = self.in_view(now).collect();
        records.sort_by_key(|r| (r.id, r.from));
        let mut objects: Vec<String> = Vec::new();
        let mut spans = Vec::with_capacity(records.len());
        for r in records {
            let object = match objects.iter().position(|o| *o == r.object) {
                Some(k) => k,
                None => {
                    objects.push(r.object.clone());
                    objects.len() - 1
                }
            };
            let object = u8::try_from(object).map_err(|_| format!("{} objects", objects.len()))?;
            spans.push(PropSpan { prop: r.id, object, transform: r.transform, from: r.from, until: r.until });
        }
        PropsView::new(objects, spans)
    }

    pub fn solids(&self) -> Vec<PropSolid> {
        self.records
            .iter()
            .map(|r| {
                let at = |c: Vec3| place(&r.transform, c);
                let pieces: Vec<SolidPiece> = r
                    .shape
                    .pieces
                    .iter()
                    .map(|p| {
                        let triangles = p.triangles.iter().map(|t| t.map(at)).collect();
                        SolidPiece::new(p.enclosure, triangles, p.rim.iter().map(|e| e.map(at)).collect())
                    })
                    .collect();
                PropSolid::new(r.id, r.from, r.until, pieces)
            })
            .collect()
    }
}

impl super::Instance {
    pub fn props(&self) -> &Props {
        &self.props
    }

    pub fn props_mut(&mut self) -> &mut Props {
        &mut self.props
    }
}

#[cfg(test)]
mod tests;
