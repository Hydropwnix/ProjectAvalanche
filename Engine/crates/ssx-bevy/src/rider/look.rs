use std::collections::BTreeSet;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use ssx_assets::content::GameContent;
use ssx_assets::texture_slots;
use ssx_content::ContentId;
use ssx_content::shader::look::{EffectGlow, Look, MAX_MASK_SIDE};

use crate::render::hooks::runtime::{self, HookRequest};
use crate::rider::material::{CharacterLook, CharacterMaterial, CharacterShading, NO_PART_MASK};

// PORT(choice): a look that needs a hook and names none is drawn by the family's template hook
// (`ssx_content::shader::CHARACTER_TEMPLATE`): entry 0 over the whole material, then the part a mask texel's red
// channel names (0 none, 32 · k part k, the nearest; read texel by texel); a colour as colour × 2 · the texel's luma
// (Rec. 601 weights; a mid grey texel takes the colour as it is), a finish replacing the specular intensity,
// eccentricity and rim, a part's glow over the whole part with its alpha kill lifted. The console had no looks.
pub(crate) const LOOK_HOOK: &str = "the character family's look hook";

const SHADOW_TECHNIQUE: &str = "render_shadowbuffer_GpuSkinned4";

pub(crate) fn template_hash() -> u64 {
    static HASH: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *HASH.get_or_init(|| {
        runtime::hook_hash(ssx_content::shader::HookFamily::Character, ssx_content::shader::CHARACTER_TEMPLATE)
    })
}

pub(crate) fn template() -> u64 {
    let hash = template_hash();
    if runtime::state(hash).is_some() {
        return hash;
    }
    runtime::request(HookRequest::character(LOOK_HOOK, Arc::from(ssx_content::shader::CHARACTER_TEMPLATE)))
}

pub(crate) fn look_key(hash: u64) -> String {
    format!("look/{hash:016x}")
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Applied {
    pub switched: Option<(AlphaMode, Vec4)>,
    pub wanted: Option<(u64, String)>,
    pub needs_hook: bool,
}

pub(crate) fn apply(
    m: &mut CharacterMaterial,
    look: &Look,
    hook: Option<(&str, &Arc<str>)>,
    mask: Option<Handle<Image>>,
    slot: u32,
) -> Applied {
    let effect = m.extension.params.shading.x;
    let is = |s: CharacterShading| effect == f32::from(s as u8);
    let (glow, rim, fx) = if is(CharacterShading::Apparel) {
        (EffectGlow::Coloured, false, texture_slots::PLAYER_APPAREL_EFFECT)
    } else if is(CharacterShading::Board) {
        (EffectGlow::Albedo, true, texture_slots::PLAYER_BOARD_EFFECT)
    } else {
        (EffectGlow::None, false, "")
    };
    let (values, entry0) = look.effect(glow, rim);
    let e = &mut m.extension;
    if let Some(v) = values.specular {
        e.params.shading.y = v;
    }
    if let Some(v) = values.eccentricity {
        e.params.shading.z = v;
    }
    if let Some(v) = values.rim_mult {
        e.params.board.x = v;
    }
    let mut switched = None;
    if let Some(g) = values.glow {
        match glow {
            EffectGlow::Coloured => e.params.glow = Vec3::from_array(g).extend(0.0),
            _ => e.params.board.y = g[0],
        }
        switched = Some((m.base.alpha_mode, e.shadow_alpha));
        m.base.alpha_mode = AlphaMode::Opaque;
        e.shadow_alpha = crate::render::shadows::shadow_alpha(fx, SHADOW_TECHNIQUE, 1.0);
    }
    let masked = mask.is_some();
    let needs_hook = look.needs_hook(&entry0, masked);
    e.look = CharacterLook::of(&look.uniform(masked, &entry0, slot));
    e.part_mask = mask.unwrap_or(NO_PART_MASK);
    let wanted = match hook {
        Some((file, text)) => Some((runtime::request(HookRequest::character(file, text.clone())), file.to_string())),
        None if needs_hook => Some((template(), LOOK_HOOK.to_string())),
        None => None,
    };
    if let Some((hash, _)) = &wanted {
        draw_hook(m, *hash);
    }
    Applied { switched, wanted, needs_hook }
}

fn draw_hook(m: &mut CharacterMaterial, hash: u64) {
    let e = &mut m.extension;
    let key = look_key(hash);
    e.hook = runtime::drawn(hash, &key);
    e.hook_epoch = e.hook.map_or(0, runtime::epoch);
    e.hook_wanted = Some((hash, key));
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct LookHook {
    pub hash: u64,
    pub file: String,
    pub package: String,
    pub needs_hook: bool,
}

impl LookHook {
    pub(crate) fn of(applied: &Applied, package: &str) -> Option<LookHook> {
        let (hash, file) = applied.wanted.clone().filter(|(_, f)| f != LOOK_HOOK)?;
        Some(LookHook { hash, file, package: package.to_string(), needs_hook: applied.needs_hook })
    }
}

// PORT(choice): a refused look hook's fallback is logged once per package and hook, the record holding at most 1 024
// of them (past that it starts again, so a long `--mod-dev` session's edits are bounded); the console had no looks.
const MAX_TOLD: usize = 1024;

// PORT(choice): a look whose package hook is refused stays and is drawn without it: the family's look hook draws the
// look's colours, mask and glows (its values as the package gave them), as it does for a look that names no hook. The
// console had no looks.
pub(crate) fn fall_back(
    mut seen: Local<u64>,
    mut told: Local<BTreeSet<(String, u64)>>,
    parts: Query<(Ref<LookHook>, &MeshMaterial3d<CharacterMaterial>)>,
    mut materials: ResMut<Assets<CharacterMaterial>>,
) {
    let now = runtime::settled();
    let fresh = std::mem::replace(&mut *seen, now) != now;
    for (hook, material) in &parts {
        if !fresh && !hook.is_changed() {
            continue;
        }
        let Some(why) = runtime::refusal(hook.hash) else { continue };
        let wanted = (hook.hash, look_key(hook.hash));
        let still = materials.get(&material.0).is_some_and(|m| m.extension.hook_wanted.as_ref() == Some(&wanted));
        if !still {
            continue;
        }
        let Some(mut m) = materials.get_mut(&material.0) else { continue };
        if hook.needs_hook {
            draw_hook(&mut m, template());
        } else {
            let e = &mut m.extension;
            (e.hook, e.hook_epoch, e.hook_wanted) = (None, 0, None);
        }
        if told.len() >= MAX_TOLD {
            told.clear();
        }
        if told.insert((hook.package.clone(), hook.hash)) {
            let by = if hook.needs_hook { "the family's look hook draws" } else { "the effect's parameters draw" };
            warn!("{}: the look hook {} is refused ({why}); {by} the look", hook.package, hook.file);
        }
    }
}

pub(crate) fn mask_image(width: u32, height: u32, rgba: Vec<u8>) -> Image {
    Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub(crate) fn checked_texels(what: &str, width: u32, height: u32, texels: &[u8]) -> Result<(), String> {
    if width == 0 || height == 0 || width > MAX_MASK_SIDE || height > MAX_MASK_SIDE {
        return Err(format!("{what}: {width} × {height} (a part mask is at most {MAX_MASK_SIDE} a side)"));
    }
    if texels.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(format!("{what}: not 8-bit RGBA texels"));
    }
    Ok(())
}

pub(crate) fn load_mask(content: &GameContent, id: &ContentId) -> Result<Image, String> {
    let found = content.texture(id, &ssx_content::texture::Want::PLANE).map_err(|e| e.to_string())?;
    let level = found.texture.levels.first().ok_or("no texels")?;
    let texels = level.images.first().ok_or("no texels")?;
    checked_texels(&id.to_string(), level.width, level.height, texels)?;
    Ok(mask_image(level.width, level.height, texels.clone()))
}

#[cfg(test)]
pub(crate) mod tests;
