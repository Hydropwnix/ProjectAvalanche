use std::collections::BTreeMap;

use anyhow::{Context, Result};
use ssx_content::data::simid::record_hash;
use ssx_content::data::{Class, SimRow};
use ssx_content::material::MaterialDef;
use ssx_content::{Asset, ContentId, Kind, Layer};

use super::super::presets::{disc_lighting_record, disc_postfx_record};
use super::super::store::GameContent;
use super::{LIGHTING_VIEW_FIELDS, material_view_table, postfx_view_key};

pub const VIEW_CLASS: &str = "view";

pub const VIEW_SCRIPTS_ROW: &str = "scripts:";

pub const VIEW_KINDS: [Kind; 4] = [Kind::Lighting, Kind::Postfx, Kind::Material, Kind::Camera];

fn view_part(t: &toml::Table, view: impl Fn(&str) -> bool) -> toml::Table {
    t.iter().filter(|(k, _)| view(k)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn lighting_view(k: &str) -> bool {
    LIGHTING_VIEW_FIELDS.contains(&k)
}

impl GameContent {
    pub fn view_changed(&self) -> bool {
        VIEW_KINDS.iter().any(|&k| self.packages_provide(k)) || !self.client_view_scripts().is_empty()
    }

    pub fn client_view_scripts(&self) -> Vec<String> {
        self.with_registry(|r| {
            let mut names: Vec<String> = Vec::new();
            for (m, _) in r.sources().filter(|(m, s)| m.layer == Layer::ClientMods && s.view_scripts()) {
                if !names.iter().any(|n| n == m.name) {
                    names.push(m.name.to_string());
                }
            }
            names
        })
    }

    fn view_script_rows(&self) -> Result<Vec<SimRow>> {
        if !self.view_from_client_mods() {
            return Ok(Vec::new());
        }
        let hashes: Vec<(String, Option<Result<ssx_content::ContentHash, String>>)> = self.with_registry(|r| {
            let mut out: Vec<(String, Option<Result<ssx_content::ContentHash, String>>)> = Vec::new();
            for (m, s) in r.sources().filter(|(m, s)| m.layer == Layer::ClientMods && s.view_scripts()) {
                if !out.iter().any(|(n, _)| n == m.name) {
                    out.push((m.name.to_string(), s.scripts_hash()));
                }
            }
            out
        });
        let mut rows = Vec::with_capacity(hashes.len());
        for (name, hash) in hashes {
            let shown = ssx_core::text::shown(&name);
            let hash = hash.with_context(|| format!("{shown}: its scripts have no hash"))?;
            let hash = hash.map_err(anyhow::Error::msg).with_context(|| format!("{shown}: its scripts"))?;
            let layer = Layer::ClientMods.source_text(&name);
            rows.push(SimRow { id: format!("{VIEW_SCRIPTS_ROW}{name}"), class: VIEW_CLASS.into(), hash, layer });
        }
        Ok(rows)
    }

    pub(crate) fn view_rows(&self) -> Result<Vec<SimRow>> {
        let mut rows = self.view_script_rows()?;
        if !VIEW_KINDS.iter().any(|&k| self.packages_provide(k)) {
            return Ok(rows);
        }
        let names = self.disc_records().map(|r| r.names().map_err(anyhow::Error::msg)).transpose()?;
        let disc_key = |id: &ContentId| names.as_ref().and_then(|n| n.by_id.get(id)).map(|&(_, key)| key);
        let mut row = |id: &ContentId, part: &toml::Table| {
            rows.push(SimRow {
                id: id.to_string(),
                class: VIEW_CLASS.into(),
                hash: record_hash(part),
                layer: self.layer_of(id),
            })
        };
        if self.packages_provide(Kind::Lighting) {
            let roles = self.role_presets();
            for id in self.changed_ids(&[Kind::Lighting]) {
                let Some(key) = disc_key(&id) else { continue };
                let base = record_table(disc_lighting_record(self.big_root(), key), &id)?;
                let (sim, _, _) = self.sim_record(&id, base.clone()).map_err(anyhow::Error::msg)?;
                if !roles.holds(key, super::roles::night(&sim)) {
                    continue;
                }
                let (now, _, _) = self.record_for(&id, base.clone(), Class::View).map_err(anyhow::Error::msg)?;
                let part = view_part(&now, lighting_view);
                if part != view_part(&base, lighting_view) {
                    row(&id, &part);
                }
            }
        }
        if self.packages_provide(Kind::Postfx) {
            for id in self.changed_ids(&[Kind::Postfx]) {
                let Some(key) = disc_key(&id) else { continue };
                let base = record_table(disc_postfx_record(self.big_root(), key, id.path()), &id)?;
                let (now, _, _) = self.record_for(&id, base.clone(), Class::View).map_err(anyhow::Error::msg)?;
                let mut part = view_part(&now, postfx_view_key);
                if part == view_part(&base, postfx_view_key) {
                    continue;
                }
                self.add_postfx_inputs(&id, &mut part)?;
                row(&id, &part);
            }
        }
        if self.packages_provide(Kind::Material) {
            for id in self.changed_ids(&[Kind::Material]) {
                let (now, base) = self.material_views(&id, self.view_from_client_mods());
                if now != base {
                    row(&id, &now);
                }
            }
        }
        if self.packages_provide(Kind::Camera)
            && let Some(disc) = self.disc_tuning()
        {
            for c in self.tuning_candidates().iter().filter(|c| c.id.kind() == Kind::Camera) {
                if disc.class(&c.id) != Some(Class::View) {
                    continue;
                }
                let table =
                    ssx_content::data::ant::to_table(&disc.stream.schema, &c.object).map_err(anyhow::Error::msg)?.0;
                row(&c.id, &table);
            }
        }
        Ok(rows)
    }

    fn add_postfx_inputs(&self, id: &ContentId, part: &mut toml::Table) -> Result<()> {
        if let Some(hook) = self.record_hook(id, ssx_content::shader::HookFamily::Post) {
            let text = hook.text.map_err(anyhow::Error::msg).with_context(|| format!("{id}: its shader hook"))?;
            let hash = ssx_content::ContentHash::of(text.as_bytes());
            part.insert("shader_hash".into(), toml::Value::String(hash.to_string()));
        }
        if let Some(cube) = part.get(ssx_content::postfx::CUBE_KEY).and_then(toml::Value::as_str) {
            let cube: ContentId = cube.parse().map_err(|e| anyhow::anyhow!("{id}: its cube: {e}"))?;
            let bytes = self.with_registry(|r| r.load(&cube)).map_err(|e| anyhow::anyhow!("{id}: its cube: {e}"))?;
            let bytes = bytes.asset.bytes().with_context(|| format!("{id}: its cube {cube} is no file"))?;
            let hash = ssx_content::ContentHash::of(bytes);
            part.insert("cube_hash".into(), toml::Value::String(hash.to_string()));
        }
        Ok(())
    }

    fn material_views(&self, id: &ContentId, client: bool) -> (toml::Table, toml::Table) {
        let load = |layers: &dyn Fn(Layer) -> bool| -> Option<(Layer, MaterialDef)> {
            self.with_registry(|r| {
                let (m, s) = r.providers(id).find(|(m, _)| layers(m.layer))?;
                let def = s.load(id).ok()?.into_value::<MaterialDef>()?;
                Some((m.layer, (*def).clone()))
            })
        };
        let now = load(&|l| client || l != Layer::ClientMods);
        let base = load(&|l| l == Layer::Base);
        let table =
            |d: &Option<(Layer, MaterialDef)>| d.as_ref().map(|(_, d)| material_view_table(d)).unwrap_or_default();
        (table(&now), table(&base))
    }

    pub(crate) fn client_view_ids(&self) -> Vec<(String, Vec<ContentId>)> {
        let mods: BTreeMap<String, Vec<ContentId>> = self.with_registry(|r| {
            let mut out: BTreeMap<String, Vec<ContentId>> = BTreeMap::new();
            for m in r.mounts().filter(|m| m.layer == Layer::ClientMods) {
                let ids = r.ids_of(Layer::ClientMods, m.name);
                let view =
                    ids.into_iter().filter(|id| matches!(id.kind(), Kind::Postfx | Kind::Material | Kind::Camera));
                out.entry(m.name.to_string()).or_default().extend(view);
            }
            out
        });
        let mut out = Vec::new();
        for (name, ids) in mods {
            let off: Vec<ContentId> = ids.into_iter().filter(|id| self.client_view_differs(id)).collect();
            if !off.is_empty() {
                out.push((name, off));
            }
        }
        out
    }

    fn client_view_differs(&self, id: &ContentId) -> bool {
        match id.kind() {
            Kind::Material => {
                let (with, _) = self.material_views(id, true);
                let (without, _) = self.material_views(id, false);
                with != without
            }
            Kind::Postfx => {
                let names = self.disc_records().and_then(|r| r.names().ok());
                let Some(&(_, key)) = names.as_ref().and_then(|n| n.by_id.get(id)) else { return false };
                let Ok(base) = record_table(disc_postfx_record(self.big_root(), key, id.path()), id) else {
                    return false;
                };
                let all = self.routed_record(id, base.clone()).map(|r| view_part(&r.0, postfx_view_key));
                let below =
                    self.routed_record_below(id, base, Layer::ClientMods).map(|r| view_part(&r.0, postfx_view_key));
                all.ok() != below.ok()
            }
            Kind::Camera => {
                let Some(disc) = self.disc_tuning() else { return false };
                let Ok(base) = disc.record(id) else { return false };
                if disc.class(id) != Some(Class::View) {
                    return false;
                }
                let all = self.routed_record(id, base.clone()).map(|r| r.0);
                let below = self.routed_record_below(id, base, Layer::ClientMods).map(|r| r.0);
                all.ok() != below.ok()
            }
            _ => false,
        }
    }
}

fn record_table(asset: Result<Asset>, id: &ContentId) -> Result<toml::Table> {
    match asset.with_context(|| format!("{id}: the disc's record"))? {
        Asset::Record(t) => Ok(t),
        _ => anyhow::bail!("{id}: the disc's record is not a record"),
    }
}
