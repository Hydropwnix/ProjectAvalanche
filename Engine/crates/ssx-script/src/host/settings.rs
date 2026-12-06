use ssx_content::manifest::SettingsPage;

use super::call::{Dispatch, dispatch};
use super::storage::{SETTINGS_CAPS, Store};
use super::{ScriptHost, Side};
use crate::value::NetValue;

#[derive(Clone, Debug, PartialEq)]
pub struct PageValues {
    pub package: String,
    pub page: SettingsPage,
    pub values: Vec<(String, toml::Value)>,
    pub title: String,
    pub about: String,
}

fn to_toml(v: &NetValue) -> Option<toml::Value> {
    match v {
        NetValue::Bool(b) => Some(toml::Value::Boolean(*b)),
        NetValue::Number(n) => Some(toml::Value::Float(*n)),
        NetValue::String(s) => String::from_utf8(s.clone()).ok().map(toml::Value::String),
        _ => None,
    }
}

pub(super) fn player_values(page: &SettingsPage, store: &mut Store) -> Vec<(String, toml::Value)> {
    if store.unavailable.is_some() {
        return Vec::new();
    }
    let names: Vec<String> = store.key_names().map(str::to_string).collect();
    let mut out = Vec::new();
    for name in names {
        let taken =
            page.control(&name).and_then(|c| store.get(&name).and_then(|v| to_toml(&v)).and_then(|v| c.check(&v).ok()));
        match taken {
            Some(v) => out.push((name, v)),
            None => {
                let _ = store.set(&name, None, &SETTINGS_CAPS);
            }
        }
    }
    out
}

pub(super) fn set_field(table: &mut NetValue, name: &str, v: NetValue) {
    let NetValue::Table(t) = table else { return };
    let key = NetValue::String(name.as_bytes().to_vec());
    match t.iter_mut().find(|(k, _)| *k == key) {
        Some((_, old)) => *old = v,
        None => t.push((key, v)),
    }
}

impl ScriptHost {
    pub fn settings_pages(&self) -> Vec<PageValues> {
        self.book().map(|b| b.pages()).unwrap_or_default()
    }

    pub fn set_setting(&self, package: &str, name: &str, value: &toml::Value) -> Result<(), String> {
        let book = self.book().ok_or("a server's packages have no settings page")?;
        let v = book.set(package, name, value)?;
        self.setting_changed(package, name, &v);
        Ok(())
    }

    pub fn setting_changed(&self, package: &str, name: &str, value: &NetValue) -> bool {
        if self.shared.side != Side::Client {
            return false;
        }
        let root = {
            let mut w = self.shared.lock();
            let Some(p) = w.packages.get_mut(package).filter(|p| p.state != super::world::PkgState::Stopped) else {
                return false;
            };
            if p.page.as_ref().and_then(|page| page.control(name)).is_none() {
                return false;
            }
            set_field(&mut p.settings, name, value.clone());
            p.root
        };
        let args = [NetValue::String(name.as_bytes().to_vec()), value.clone()];
        let d =
            Dispatch { name: "onClientSettingChange", source: root, args: &args, only: Some(package), client: None };
        let _ = dispatch(&self.shared, &d);
        self.settle();
        true
    }

    pub(super) fn book(&self) -> Option<super::book::SettingsBook> {
        self.shared.lock().book.clone()
    }
}
