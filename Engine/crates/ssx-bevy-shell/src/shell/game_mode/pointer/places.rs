use bevy::prelude::*;

// PORT(choice): a press on a placement that takes the pointer is a drag once the pointer moves more than 4 logical
// pixels from it on either axis — Windows' default drag rectangle (`GetSystemMetrics(SM_CXDRAG / SM_CYDRAG)`, 4) —,
// else its release is a click handed to the screen; the console had no pointer.
pub(crate) const DRAG_START: f32 = 4.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaceRegion {
    pub package: String,
    pub id: u64,
    pub rects: Vec<[f32; 4]>,
}

impl PlaceRegion {
    fn contains(&self, (x, y): (f32, f32)) -> bool {
        self.rects.iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaceInput {
    pub package: String,
    pub id: u64,
    pub kind: PlaceInputKind,
    pub dx: f64,
    pub dy: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceInputKind {
    Wheel,
    Drag(u8),
}

#[derive(Clone, Debug, PartialEq)]
struct Press {
    package: String,
    id: u64,
    button: u8,
    at: Vec2,
    last: (f32, f32),
    dragging: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Sum {
    package: String,
    id: u64,
    notches: f64,
    drag: (f64, f64),
    button: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Release {
    Pass,
    Click,
    DragEnd,
    Kept,
}

#[derive(Resource, Debug, Default)]
pub struct PlacementPointer {
    regions: Vec<PlaceRegion>,
    press: Option<Press>,
    kept: [bool; 3],
    sums: Vec<Sum>,
}

fn bound(v: f64) -> f64 {
    let max = f64::from(f32::MAX);
    if v.is_finite() { v.clamp(-max, max) } else { 0.0 }
}

impl PlacementPointer {
    pub fn set_regions(&mut self, regions: Vec<PlaceRegion>) {
        let here = |package: &str, id: u64| regions.iter().any(|r| r.id == id && r.package == package);
        if self.press.as_ref().is_some_and(|p| !here(&p.package, p.id)) {
            self.press = None;
        }
        self.sums.retain(|s| here(&s.package, s.id));
        self.regions = regions;
    }

    pub(crate) fn frame(&mut self, open: bool) -> bool {
        if open {
            return false;
        }
        self.kept = [false; 3];
        self.press.take().is_some_and(|p| p.dragging)
    }

    pub(crate) fn dragging(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.dragging)
    }

    fn under(&self, at: (f32, f32)) -> Option<&PlaceRegion> {
        self.regions.iter().rev().find(|r| r.contains(at))
    }

    pub(crate) fn press(&mut self, button: usize, stage: (f32, f32), window: Vec2) -> bool {
        if button >= 3 {
            return false;
        }
        if self.press.is_some() {
            self.kept[button] = true;
            return true;
        }
        let Some(r) = self.under(stage) else { return false };
        let (package, id, button) = (r.package.clone(), r.id, button as u8);
        self.press = Some(Press { package, id, button, at: window, last: stage, dragging: false });
        true
    }

    pub(crate) fn release(&mut self, button: usize) -> Release {
        if self.kept.get(button).copied().unwrap_or(false) {
            self.kept[button] = false;
            return Release::Kept;
        }
        match &self.press {
            Some(p) if usize::from(p.button) == button => {
                let dragging = p.dragging;
                self.press = None;
                if dragging { Release::DragEnd } else { Release::Click }
            }
            _ => Release::Pass,
        }
    }

    pub(crate) fn moved(&mut self, stage: (f32, f32), window: Vec2) {
        let Some(p) = self.press.as_mut() else { return };
        if !(stage.0.is_finite() && stage.1.is_finite() && window.is_finite()) {
            return;
        }
        if !p.dragging {
            let d = (window - p.at).abs();
            if d.x <= DRAG_START && d.y <= DRAG_START {
                return;
            }
            p.dragging = true;
        }
        let (dx, dy) = (f64::from(stage.0) - f64::from(p.last.0), f64::from(stage.1) - f64::from(p.last.1));
        p.last = stage;
        let (package, id, button) = (p.package.clone(), p.id, p.button);
        let s = self.sum(&package, id);
        s.drag = (bound(s.drag.0 + dx), bound(s.drag.1 + dy));
        s.button = button;
    }

    pub(crate) fn wheel(&mut self, notches: i32, stage: (f32, f32)) -> bool {
        let target = match &self.press {
            Some(p) => Some((p.package.clone(), p.id)),
            None => self.under(stage).map(|r| (r.package.clone(), r.id)),
        };
        let Some((package, id)) = target else { return false };
        let s = self.sum(&package, id);
        s.notches = bound(s.notches + f64::from(notches));
        true
    }

    fn sum(&mut self, package: &str, id: u64) -> &mut Sum {
        let k = match self.sums.iter().position(|s| s.id == id && s.package == package) {
            Some(k) => k,
            None => {
                let s = Sum { package: package.into(), id, notches: 0.0, drag: (0.0, 0.0), button: 0 };
                self.sums.push(s);
                self.sums.len() - 1
            }
        };
        &mut self.sums[k]
    }

    pub fn take(&mut self) -> Vec<PlaceInput> {
        let mut out = Vec::new();
        for s in &mut self.sums {
            let input = |kind, dx, dy| PlaceInput { package: s.package.clone(), id: s.id, kind, dx, dy };
            if s.drag != (0.0, 0.0) {
                out.push(input(PlaceInputKind::Drag(s.button), s.drag.0, s.drag.1));
                s.drag = (0.0, 0.0);
            } else if s.notches != 0.0 {
                out.push(input(PlaceInputKind::Wheel, 0.0, s.notches));
                s.notches = 0.0;
            }
        }
        self.sums.retain(|s| s.drag != (0.0, 0.0) || s.notches != 0.0);
        out
    }

    pub fn clear(&mut self) {
        *self = PlacementPointer::default();
    }
}

#[cfg(test)]
mod tests;
