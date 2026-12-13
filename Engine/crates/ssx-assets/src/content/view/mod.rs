pub mod roles;
pub mod rows;
#[cfg(test)]
mod tests;

use ssx_content::material::{Family, MaterialDef, ShaderRef};
use ssx_content::policy::ClientMods;
use ssx_content::shader::HookFamily;
use ssx_content::{ContentId, Layer};

use super::store::GameContent;

#[derive(Default)]
pub struct ViewCache {
    roles: roles::RoleCache,
}

pub const LIGHTING_VIEW_FIELDS: [&str; 56] = [
    "atmosExtinctionMultiplier",
    "atmosHenyeyGreensteinParam",
    "atmosInScatteringMultiplier",
    "atmosMieColour",
    "atmosMieHeightFalloff",
    "atmosMieHeightOffset",
    "atmosMieMultiplier",
    "atmosPlanetRadius",
    "atmosRayleighColour",
    "atmosRayleighHeightFalloff",
    "atmosRayleighHeightOffset",
    "atmosRayleighMultiplier",
    "bloom_threshold",
    "bloom_weight",
    "dirLightTextureUVScale",
    "dirLight_Colour",
    "dynamicExposureAdaptionRate",
    "dynamicExposureKeyValue",
    "fillColor",
    "fillIntensity",
    "fillMaxShadowAttenuation",
    "fillOffsetPitchAngle",
    "fillOffsetYawAngle",
    "fog_color",
    "fog_data",
    "globalLightingMult",
    "globalSpecularColour",
    "localLightsIntensity",
    "maxAOAttenuation",
    "maxContactShadowAttenuation",
    "maxShadowAttenuation",
    "rampBounceAtt",
    "rampBounceOffset",
    "rampBounceSpread",
    "rampColor0",
    "rampColor1",
    "rampColor2",
    "rampIntensity",
    "rampRimFalloff",
    "rampRimInLight",
    "rampRimInShadow",
    "rimColor",
    "rimFalloff",
    "rimIntensity",
    "rimMaxShadowAttenuation",
    "rimOffsetAmount",
    "rimOffsetAngle",
    "rimOffsetFalloff",
    "rimSpread",
    "toneMappingLinearAngle",
    "toneMappingLinearStrength",
    "toneMappingLinearWhite",
    "toneMappingShoulderStrength",
    "toneMappingToeDenominator",
    "toneMappingToeNumerator",
    "toneMappingToeStrength",
];

pub fn postfx_view_key(key: &str) -> bool {
    use ssx_content::postfx::{BLENDS_KEY, CUBE_KEY, LAYER_KEY};
    key == CUBE_KEY
        || key == BLENDS_KEY
        || key == LAYER_KEY
        || key == ssx_content::shader::SHADER_KEY
        || key.starts_with("topogrid_")
}

pub const MATERIAL_VIEW_PARAMETERS: [&str; 3] = ["glowColour", "glowEnable", "glowIntensity"];

pub fn view_hook(family: HookFamily) -> bool {
    matches!(family, HookFamily::Terrain | HookFamily::Object | HookFamily::Post)
}

pub fn view_vertex_hook(family: HookFamily) -> bool {
    view_hook(family) || family == HookFamily::Character
}

fn view_material_hook(family: HookFamily, s: &ShaderRef) -> bool {
    if view_hook(family) {
        return true;
    }
    if !view_vertex_hook(family) {
        return false;
    }
    #[cfg(feature = "shader")]
    {
        s.source.as_deref().and_then(|t| ssx_content::shader::defines_vertex_hook(family, t)) == Some(true)
    }
    #[cfg(not(feature = "shader"))]
    {
        let _ = s;
        false
    }
}

fn view_family(def: &MaterialDef) -> Option<Family> {
    let family = def.family?;
    let hooks = family.hooks()?;
    let view = view_hook(hooks) || def.shader.as_ref().is_some_and(|s| view_material_hook(hooks, s));
    view.then_some(family)
}

impl GameContent {
    pub fn view_from_client_mods(&self) -> bool {
        self.sim_policy() == ClientMods::Any
    }

    pub fn view_set_aside(&self, layer: Layer) -> bool {
        layer == Layer::ClientMods && !self.view_from_client_mods()
    }

    pub(crate) fn view_routed_material(&self, id: &ContentId, def: MaterialDef, layer: Layer) -> MaterialDef {
        if !self.view_set_aside(layer) {
            return def;
        }
        let below = self.with_registry(|r| {
            r.providers(id)
                .find(|(m, _)| m.layer != Layer::ClientMods)
                .and_then(|(_, s)| s.load(id).ok())
                .and_then(|a| a.into_value::<MaterialDef>())
                .map(|d| (*d).clone())
        });
        with_view_parts(def, below.as_ref())
    }
}

pub fn with_view_parts(mut def: MaterialDef, below: Option<&MaterialDef>) -> MaterialDef {
    let Some(family) = view_family(&def) else { return def };
    if family == Family::Object {
        for k in MATERIAL_VIEW_PARAMETERS {
            match below.and_then(|b| b.floats.get(k)) {
                Some(v) => def.floats.insert(k.to_string(), *v),
                None => def.floats.remove(k),
            };
            match below.and_then(|b| b.vectors.get(k)) {
                Some(v) => def.vectors.insert(k.to_string(), v.clone()),
                None => def.vectors.remove(k),
            };
        }
    }
    def.shader = below.and_then(|b| b.shader.clone());
    def
}

pub fn material_view_table(def: &MaterialDef) -> toml::Table {
    let mut t = toml::Table::new();
    let Some(family) = view_family(def) else { return t };
    if family == Family::Object {
        for k in MATERIAL_VIEW_PARAMETERS {
            if let Some(v) = def.floats.get(k) {
                t.insert(k.to_string(), toml::Value::Float(ssx_content::data::ant::float(*v)));
            }
            if let Some(v) = def.vectors.get(k) {
                let a = v.iter().map(|x| toml::Value::Float(ssx_content::data::ant::float(*x))).collect();
                t.insert(k.to_string(), toml::Value::Array(a));
            }
        }
    }
    if let Some(s) = &def.shader {
        t.insert("shader".into(), toml::Value::String(s.file.clone()));
        let hash = s.hash.map_or_else(|| "unread".to_string(), |h| h.to_string());
        t.insert("shader_hash".into(), toml::Value::String(hash));
    }
    t
}

pub fn with_view_keys(mut all: toml::Table, kept: &toml::Table, view: impl Fn(&str) -> bool) -> toml::Table {
    all.retain(|k, _| !view(k));
    for (k, v) in kept.iter().filter(|(k, _)| view(k)) {
        all.insert(k.clone(), v.clone());
    }
    all
}

pub fn check_note(what: &str) -> String {
    format!(
        "{what}: view content (it can change what a player sees of the course), read as simulation is: switched off \
         on servers that allow only client mods' looks, and a result ridden with it alone is marked as one ridden with \
         mods that change the game"
    )
}

pub fn shown_names(names: &[&str]) -> String {
    match names.len() {
        0..=3 => names.join(", "),
        n => format!("{} and {} more", names[..3].join(", "), n - 3),
    }
}

pub fn lighting_check_note(
    content: &GameContent,
    id: &ContentId,
    patch: bool,
    r: &ssx_content::lighting::LightingRecord,
) -> Option<String> {
    let set: Vec<&str> = r.fields().map(|(k, _)| k).filter(|k| LIGHTING_VIEW_FIELDS.contains(k)).collect();
    if set.is_empty() || id.namespace() != ssx_content::BASE_NAMESPACE {
        return None;
    }
    let names = content.disc_records()?.names().ok()?;
    let &(_, key) = names.by_id.get(id)?;
    let night = match r.floats.get("isNightCondition") {
        Some(v) => *v > 0.0,
        None if patch => match super::presets::disc_lighting_record(content.big_root(), key) {
            Ok(ssx_content::Asset::Record(t)) => roles::night(&t),
            _ => false,
        },
        None => false,
    };
    content
        .role_presets()
        .holds(key, night)
        .then(|| check_note(&format!("sets {} of a preset where darkness or a whiteout is play", shown_names(&set))))
}

pub fn postfx_check_note(text: &str) -> Option<String> {
    let table: toml::Table = text.parse().ok()?;
    let set: Vec<&str> = table.keys().map(String::as_str).filter(|k| postfx_view_key(k)).collect();
    (!set.is_empty()).then(|| check_note(&format!("sets {} of a post-FX preset", shown_names(&set))))
}

pub fn material_check_note(def: &MaterialDef) -> Option<String> {
    let family = view_family(def)?;
    let on = |k: &str| def.floats.get(k).is_some_and(|v| *v > 0.0);
    let glow = family == Family::Object && on("glowEnable") && on("glowIntensity");
    let what = match (def.shader.is_some(), glow) {
        (true, true) => "names a shader hook and a glow",
        (true, false) if family == Family::Character => "names a shader hook that moves the rider's vertices",
        (true, false) => "names a shader hook",
        (false, true) => "sets a glow",
        (false, false) => return None,
    };
    Some(check_note(&format!("{what} of the {} family", family.as_str())))
}
