use std::collections::BTreeMap;

use super::Place;
use super::hotkey::SWALLOW_FRAMES;
use super::model::{self, Kind};
use crate::game::fe::FrontEnd;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub also: Vec<String>,
    pub clash: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Binding {
    pub key: Option<Named>,
    pub pad: Option<Named>,
    pub pad_icon: Option<&'static str>,
    pub suggestion: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Controls {
    pub rows: BTreeMap<(String, String), Binding>,
    pub capture: Option<(String, String)>,
    pub(super) swallow: u8,
    pub cleared: Vec<(String, String)>,
}

impl Controls {
    pub fn set(&mut self, rows: BTreeMap<(String, String), Binding>) {
        self.rows = rows;
    }

    pub fn read(&mut self) {
        if self.capture.take().is_some() {
            self.swallow = SWALLOW_FRAMES;
        }
    }

    pub fn holds_input(&self) -> bool {
        self.capture.is_some() || self.swallow > 0
    }

    pub fn frame(&mut self) {
        self.swallow = self.swallow.saturating_sub(1);
    }
}

pub(super) fn selected(fe: &FrontEnd) -> Option<(String, String)> {
    let m = &fe.ava.mods;
    let Place::Page { package, .. } = m.place() else { return None };
    let row = super::input::selected_row(m)?;
    matches!(row.kind, Kind::Binding).then(|| (package.clone(), row.id.clone()))
}

pub(super) fn assign(fe: &mut FrontEnd) -> bool {
    let Some((package, action)) = selected(fe) else { return false };
    fe.note(format!("mods: the binding of {package}/{action} is read next"));
    fe.ava.mods.controls.capture = Some((package, action));
    true
}

pub(super) fn clear(fe: &mut FrontEnd) -> bool {
    let Some((package, action)) = selected(fe) else { return false };
    fe.note(format!("mods: a binding of {package}/{action} cleared"));
    fe.ava.mods.controls.cleared.push((package, action));
    true
}

pub(super) fn binding<'a>(m: &'a super::Mods, package: &str, row: &model::Row) -> Option<&'a Binding> {
    m.controls.rows.get(&(package.to_string(), row.id.clone()))
}

pub(super) fn reading(m: &super::Mods, package: &str, action: &str) -> bool {
    m.controls.capture.as_ref().is_some_and(|(p, a)| p == package && a == action)
}
