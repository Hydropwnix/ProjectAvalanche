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

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct LookHooks(pub Vec<u64>);

type RiderPart = (
    &'static Mesh3d,
    &'static MeshMaterial3d<CharacterMaterial>,
    &'static bevy::mesh::skinning::SkinnedMesh,
    &'static ChildOf,
);

// PORT(choice): while a client package of API level 2 runs in single player, the level's start draws the rider's parts
// once more for each pipeline key a script's look (`look.set`) can give them: with each hook of [`LookHooks`] (the
// family's look hook and the packages' declared ones), and with the alpha test a glow lifts on the apparel and board
// parts (alpha mode Opaque), one draw per distinct key. Round pipe2 measured on main a look set mid-ride asking six
// pipelines per hook (three before the hook's def sets were admitted, three after; 17 to 227 ms each). The console had
// no looks.
pub(crate) fn warm_looks(
    mut commands: Commands,
    hooks: Option<Res<LookHooks>>,
    ride: Option<Res<crate::ride::Ride>>,
    parts: Query<RiderPart, With<crate::rider::skin::PartSlot>>,
    roots: Query<(), With<crate::rider::visual::RiderRoot>>,
    meshes: Res<Assets<Mesh>>,
    mut materials: ResMut<Assets<CharacterMaterial>>,
) {
    let Some(hooks) = hooks.filter(|h| !h.0.is_empty()) else { return };
    if ride.is_some_and(|r| r.live.is_some()) {
        return;
    }
    let hooks: Vec<u64> = hooks.0.iter().copied().filter(|&h| runtime::refusal(h).is_none()).collect();
    let layers = bevy::camera::visibility::RenderLayers::layer(crate::render::shadows::CHARACTER_LAYER);
    let mut seen = std::collections::HashSet::new();
    let (mut variants, mut draws) = (0, 0);
    for (mesh, material, skin, parent) in &parts {
        if !roots.contains(parent.parent()) {
            continue;
        }
        let (Some(base), Some(drawn_mesh)) = (materials.get(&material.0), meshes.get(&mesh.0)) else { continue };
        let base = base.clone();
        let key = crate::render::objects::keys::DrawKey::of(drawn_mesh, &base, true);
        let shading = base.extension.params.shading.x;
        let glows = [CharacterShading::Apparel, CharacterShading::Board].iter().any(|&s| shading == f32::from(s as u8));
        let lifted = glows && base.base.alpha_mode != AlphaMode::Opaque;
        for hook in std::iter::once(None).chain(hooks.iter().copied().map(Some)) {
            for opaque in [false, true] {
                if (hook.is_none() && !opaque) || (opaque && !lifted) {
                    continue;
                }
                variants += 1;
                if !seen.insert((key.clone(), hook, opaque)) {
                    continue;
                }
                let mut m = base.clone();
                if opaque {
                    m.base.alpha_mode = AlphaMode::Opaque;
                }
                if let Some(h) = hook {
                    draw_hook(&mut m, h);
                }
                let m = materials.add(m);
                let draw = (Name::new("warm-up: a look"), Mesh3d(mesh.0.clone()), MeshMaterial3d(m), layers.clone());
                let joints = skin.joints.len();
                crate::render::warm_up::spawn_skinned(&mut commands, draw, skin.inverse_bindposes.clone(), joints);
                draws += 1;
            }
        }
    }
    info!("look keys: {} hooks, {variants} variants of the rider's parts, {draws} warm-up draws", hooks.len());
}

#[cfg(test)]
pub(crate) mod tests;
