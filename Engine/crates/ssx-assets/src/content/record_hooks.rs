use std::sync::Arc;

use ssx_content::{ContentId, Kind, Layer};

use super::store::GameContent;

#[derive(Clone, Debug)]
pub struct RecordHook {
    pub file: String,
    pub package: String,
    pub text: Result<Arc<str>, String>,
}

impl GameContent {
    pub fn record_hook(&self, id: &ContentId, family: ssx_content::shader::HookFamily) -> Option<RecordHook> {
        let skip_client = super::view::view_hook(family) && !self.view_from_client_mods();
        let keep = |l: Layer| !(skip_client && l == Layer::ClientMods);
        self.with_registry(|r| {
            let (package, layer, value) = match r.record_key_source_in(id, ssx_content::shader::SHADER_KEY, keep) {
                Ok(Some(named)) => named,
                Ok(None) => return None,
                Err(e) => {
                    let text = Err(format!("{id}: {e}"));
                    return Some(RecordHook { file: String::new(), package: String::new(), text });
                }
            };
            let file = match ssx_content::shader::record_hook_file(&value) {
                Ok(f) => f,
                Err(e) => return Some(RecordHook { file: String::new(), package, text: Err(e) }),
            };
            let text = if layer == Layer::Base {
                Err(format!("{package} is the game's data, which names no shader hooks"))
            } else {
                match r.source_named(layer, &package).and_then(|s| s.shader_text(&file)) {
                    Some(t) => t,
                    None => Err(format!("{package} holds no GPU code (a client mod's [shaders])")),
                }
            };
            Some(RecordHook { file, package, text })
        })
    }

    pub fn particle_hook(&self, stored: &str) -> Option<RecordHook> {
        if !self.packages_provide(Kind::Particles) {
            return None;
        }
        let id = match stored.parse::<ContentId>() {
            Ok(id) => id,
            Err(_) => super::particles::particles_id(stored)?,
        };
        self.record_hook(&id, ssx_content::shader::HookFamily::Particles)
    }

    pub fn postfx_hook(&self, name: &str) -> Option<RecordHook> {
        if !self.packages_provide(Kind::Postfx) {
            return None;
        }
        let id =
            super::segment(name).and_then(|s| ContentId::new(ssx_content::BASE_NAMESPACE, Kind::Postfx, &s).ok())?;
        self.record_hook(&id, ssx_content::shader::HookFamily::Post)
    }

    pub fn ui_hook(&self) -> Option<RecordHook> {
        self.with_registry(|r| r.ui_shader(Layer::ClientMods)).map(|(package, file, text)| RecordHook {
            file,
            package,
            text,
        })
    }

    pub fn ribbon_hook(&self) -> Option<RecordHook> {
        self.with_registry(|r| r.ribbon_shader(Layer::ClientMods)).map(|(package, file, text)| RecordHook {
            file,
            package,
            text,
        })
    }
}
