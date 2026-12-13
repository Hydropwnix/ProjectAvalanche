use std::path::Path;

use anyhow::{Context, Result};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::{
    App, Assets, Capsule3d, ChildOf, Color, Commands, Component, Cuboid, Handle, Image, IntoScheduleConfigs, Mesh,
    Mesh3d, MeshMaterial3d, Name, Quat, Res, ResMut, Resource, StandardMaterial, Transform, Vec3, Visibility, World,
    default, info, resource_exists, warn,
};
use ssx_assets::vault_db::{fnv1, single};
use ssx_formats::attrib::Value;

use crate::render::lighting::game::GameLightAssets;
use crate::render::objects::foreground::ForegroundMaterial;
use crate::render::objects::material::ObjectMaterial;
use crate::render::objects::{LoadedPart, load_part};
use crate::rider::material::{CharacterMaterial, CharacterShading, RiderShading};
use crate::rider::skin::{self as rider_skin, LoadedRider};

pub const BOARD_MESH: &str = "common_board_mesh";
pub const FALLBACK_HALF_WIDTH: f32 = 0.145;
const BODY_RADIUS: f32 = 0.15;
const BODY_LENGTH: f32 = 1.15;
const BOARD_TOP: f32 = 0.06;

#[derive(Component)]
pub struct RiderRoot;

#[derive(Component)]
pub struct RiderBody;

pub fn body_transform(board: Quat) -> Transform {
    let axis = (board * Vec3::Y + Vec3::Y).try_normalize().unwrap_or(Vec3::Y);
    let local = board.inverse() * Quat::from_rotation_arc(Vec3::Y, axis);
    let local_axis = local * Vec3::Y;
    Transform::from_translation(Vec3::Y * BOARD_TOP + local_axis * (BODY_RADIUS + BODY_LENGTH * 0.5))
        .with_rotation(local)
}

pub struct LoadedBoard {
    part: LoadedPart,
    pub source: String,
}

impl LoadedBoard {
    pub fn queue_images(&mut self, uploads: &mut crate::render::uploads::LevelUploads, images: &mut Assets<Image>) {
        self.part.queue_images(uploads, images);
    }

    pub fn into_part(self) -> LoadedPart {
        self.part
    }
}

pub fn load_board(big_root: &Path, track: Option<&str>) -> Result<LoadedBoard> {
    let (geom, material) = ssx_assets::vault_db::with_level_db(big_root, track, |db| {
        let fields = db.fields(fnv1("ge_mesh"), fnv1(BOARD_MESH))?;
        let reference = |name: &str| {
            fields
                .iter()
                .find(|f| f.key == fnv1(name))
                .and_then(|f| single(&f.data))
                .and_then(|v| if let Value::Ref(r) = v { Some(*r) } else { None })
                .filter(|r| r.collection != 0)
                .with_context(|| format!("{BOARD_MESH} has no {name}"))
        };
        let g = reference("Geometry")?;
        let geom = db.text_of(g.class, g.collection)?.context("board geometry without a path")?;
        let m = reference("Material")?;
        Ok((geom, db.material(m.class, m.collection)?))
    })?;
    board_part(big_root, &geom, &material)
}

pub fn board_part(big_root: &Path, geom: &str, material: &ssx_assets::vault_db::Material) -> Result<LoadedBoard> {
    let content = ssx_assets::content::GameContent::of(big_root);
    let id = ssx_assets::content::models::model_id(geom)
        .filter(|id| content.has(id))
        .with_context(|| format!("{geom} not found under {}", big_root.display()))?;
    let def = content.material_for(material, ssx_assets::content::resolve::MaterialUse::Riders);
    let part = load_part(big_root, &id, ssx_assets::content::resolve::ModelUse::Rider, &def)?;
    let diffuse =
        material.textures.get(ssx_assets::texture_slots::DIFFUSE_TEXTURE).map_or("no diffuse", String::as_str);
    let source =
        format!("{geom} ({}, {}, {diffuse})", material.name, material.effect.as_deref().unwrap_or("no effect"));
    Ok(LoadedBoard { part, source })
}

#[derive(Resource)]
struct PendingRider {
    board: Option<LoadedBoard>,
    body: Option<LoadedRider>,
}

pub fn register(app: &mut App) {
    app.add_systems(crate::shell::level::LevelStartup, spawn_rider.run_if(resource_exists::<PendingRider>));
    app.add_systems(
        bevy::prelude::Update,
        crate::rider::reload::follow.run_if(resource_exists::<crate::render::reload::ContentReload>),
    );
    app.add_systems(bevy::prelude::Update, crate::rider::look::fall_back);
    crate::shell::level::scoped::<PendingRider>(app);
    crate::shell::level::scoped::<RiderShading>(app);
    crate::shell::level::scoped::<crate::rider::skin::RiderRig>(app);
    app.add_systems(bevy::prelude::Update, follow_player_suit.run_if(resource_exists::<crate::rider::skin::RiderRig>));
}

/// The Custom Event Menus mod: the player's suit in their own look in a run, kept to it each frame (cheap once it's
/// drawn): the rider's pictures come in over a few frames as the level loads (each one's data kept as it does, before
/// it's let go of), each part drawn in the look once its picture's there.
fn follow_player_suit(
    rig: Res<crate::rider::skin::RiderRig>,
    uploads: Option<Res<crate::render::uploads::LevelUploads>>,
    mut characters: ResMut<Assets<CharacterMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut frames: bevy::prelude::Local<u32>,
) {
    let Some(look) = ssx_core::custom_suits::player() else { return };
    if bevy::ecs::change_detection::DetectChanges::is_added(&rig) {
        *frames = 0;
    }
    *frames += 1;
    // (how it's going, now and then while the level comes in: the pictures wanted, there, kept)
    if *frames == 1 || (*frames <= 600 && *frames % 60 == 0) {
        let wanted = suit_picture_ids(&characters, &rig.character_materials, &rig.character_slots);
        let there = wanted.iter().filter(|id| images.get(**id).is_some()).count();
        let with_data = wanted.iter().filter(|id| images.get(**id).is_some_and(|i| i.data.is_some())).count();
        let queued = uploads.as_ref().map_or(0, |u| u.queued_images().filter(|(id, _)| wanted.contains(id)).count());
        let kept = SUIT_SOURCES
            .lock()
            .ok()
            .and_then(|k| k.as_ref().map(|k| wanted.iter().filter(|id| k.contains_key(id)).count()))
            .unwrap_or(0);
        info!(
            "custom suit (run, frame {}): {} pictures wanted, {there} there ({with_data} with their data), {queued} waiting to go in, {kept} kept",
            *frames,
            wanted.len()
        );
    }
    // (its pictures still waiting to go in (a level's loading: they go in a few a frame, and are let go of as they
    // do): kept from the queue)
    if let Some(u) = uploads.as_ref() {
        let wanted = suit_picture_ids(&characters, &rig.character_materials, &rig.character_slots);
        if !wanted.is_empty() {
            for (id, image) in u.queued_images().filter(|(id, _)| wanted.contains(id)) {
                keep_suit_source(id, image);
            }
        }
    }
    capture_suit_sources(&characters, &images, &rig.character_materials, &rig.character_slots);
    set_suit_look_run(&mut characters, &mut images, &rig.character_materials, &rig.character_slots, Some(&look));
}

/// The Custom Event Menus mod: a rider's board's parts (those of its materials shaded as a board's) given a glow round
/// their sides in a colour, or none.
pub fn set_board_glow(
    characters: &mut Assets<CharacterMaterial>,
    materials: &[Handle<CharacterMaterial>],
    colour: Option<ssx_core::board_glow::Glow>,
) {
    board_glow(characters, materials, colour, 1.0);
}

/// `set_board_glow` for a board drawn in the menus' 3-D view (no bloom or tone mapping there: every colour channel
/// stops at white, so a strong glow's weaker channels catch up (a red's orange turning yellow)): drawn in its own
/// colour as bright as the screen shows it (its strength's sign, negative, tells the shader).
pub fn set_board_glow_menu(
    characters: &mut Assets<CharacterMaterial>,
    materials: &[Handle<CharacterMaterial>],
    colour: Option<ssx_core::board_glow::Glow>,
) {
    board_glow(characters, materials, colour, -1.0);
}

fn board_glow(
    characters: &mut Assets<CharacterMaterial>,
    materials: &[Handle<CharacterMaterial>],
    colour: Option<ssx_core::board_glow::Glow>,
    sign: f32,
) {
    let (z, w) =
        colour.map_or((0.0, 0.0), |c| (ssx_core::board_glow::packed(c), sign * ssx_core::board_glow::strength(c)));
    for handle in materials {
        // (looked at first: only a board's that differs changed (it's called every frame while a glow's picked))
        let differs = characters.get(handle).is_some_and(|m| {
            m.extension.params.shading.x.round() as u32 == CharacterShading::Board as u32
                && (m.extension.params.board.z != z || m.extension.params.board.w != w)
        });
        if differs && let Some(mut m) = characters.get_mut(handle) {
            m.extension.params.board.z = z;
            m.extension.params.board.w = w;
        }
    }
}

/// The Custom Event Menus mod: a rider's board's parts (those of its materials shaded as a board's) drawn in a picture
/// of the player's (its file in the custom boards' folder); none, as they are. Each picture read once, kept.
pub fn set_board_texture(
    characters: &mut Assets<CharacterMaterial>,
    images: &mut Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    file: Option<&str>,
) {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    // (each picture read kept, by its file's name and which picture that is now (a new one under an old name read anew))
    static LOADED: std::sync::Mutex<Vec<(String, String, Handle<Image>)>> = std::sync::Mutex::new(Vec::new());
    let Some(file) = file else { return };
    let version = ssx_core::custom_boards::version(file);
    let kept = LOADED
        .lock()
        .ok()
        .and_then(|l| l.iter().find(|(f, v, _)| f == file && *v == version).map(|(_, _, h)| h.clone()));
    let handle = match kept.filter(|h| images.get(h).is_some()) {
        Some(h) => h,
        None => {
            let Some(path) = ssx_core::custom_boards::path(file) else { return };
            let picture = match image::open(&path) {
                Ok(p) => p.to_rgba8(),
                Err(e) => {
                    warn!("custom board {file}: not read: {e}");
                    return;
                }
            };
            let (w, h) = picture.dimensions();
            let extent = Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let image = Image::new(
                extent,
                TextureDimension::D2,
                picture.into_raw(),
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            );
            let added = images.add(image);
            info!("custom board {file}: {w}x{h} read");
            if let Ok(mut l) = LOADED.lock() {
                l.retain(|(f, _, _)| f != file);
                l.push((file.to_string(), version, added.clone()));
            }
            added
        }
    };
    for m in materials {
        let board = characters
            .get(m)
            .is_some_and(|c| c.extension.params.shading.x.round() as u32 == CharacterShading::Board as u32);
        if board && let Some(mut c) = characters.get_mut(m) {
            c.base.base_color_texture = Some(handle.clone());
        }
    }
}

/// The Custom Event Menus mod: the custom boards' folder's layout (`_template_blank.png`: a board's picture's layout, to paint
/// over), written from a rider's board's picture if it isn't there yet.
pub fn write_board_template(
    characters: &Assets<CharacterMaterial>,
    images: &Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
) {
    use bevy::render::render_resource::TextureFormat as F;
    use ssx_content::texture::BlockFormat as B;
    if !ssx_core::custom_boards::wants_template() {
        return;
    }
    let Some(img) = materials
        .iter()
        .filter_map(|m| characters.get(m))
        .filter(|c| c.extension.params.shading.x.round() as u32 == CharacterShading::Board as u32)
        .find_map(|c| c.base.base_color_texture.as_ref().and_then(|t| images.get(t)))
    else {
        return;
    };
    let (w, h) = (img.texture_descriptor.size.width, img.texture_descriptor.size.height);
    let Some(data) = img.data.as_ref() else { return };
    let block = match img.texture_descriptor.format {
        F::Bc1RgbaUnorm | F::Bc1RgbaUnormSrgb => Some(B::Bc1),
        F::Bc2RgbaUnorm | F::Bc2RgbaUnormSrgb => Some(B::Bc2),
        F::Bc3RgbaUnorm | F::Bc3RgbaUnormSrgb => Some(B::Bc3),
        F::Bc7RgbaUnorm | F::Bc7RgbaUnormSrgb => Some(B::Bc7),
        _ => None,
    };
    let rgba = match (block, img.texture_descriptor.format) {
        (Some(b), _) => {
            let bytes = b.level_bytes(w, h) as usize;
            match data.get(..bytes).map(|d| ssx_content::texture::bc::decode_level(b, d, w, h)) {
                Some(Ok(v)) => v,
                _ => return,
            }
        }
        (None, F::Rgba8Unorm | F::Rgba8UnormSrgb) => {
            data.get(..(w * h * 4) as usize).map(<[u8]>::to_vec).unwrap_or_default()
        }
        (None, F::Bgra8Unorm | F::Bgra8UnormSrgb) => data
            .get(..(w * h * 4) as usize)
            .map(|d| d.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect())
            .unwrap_or_default(),
        (None, f) => {
            warn!("custom boards: the template not written (the board's picture is {f:?})");
            return;
        }
    };
    let (Some(picture), Some(dir)) = (image::RgbaImage::from_raw(w, h, rgba), ssx_core::custom_boards::ensure_dir())
    else {
        return;
    };
    // (where on its picture the board's triangles take it)
    let tris = crate::render::objects::BOARD_UVS.lock().map(|t| t.clone()).unwrap_or_default();
    if tris.is_empty() {
        return;
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut used = vec![false; wu * hu];
    for t in &tris {
        let p = (*t).map(|uv| (uv[0].rem_euclid(1.0) * w as f32, uv[1].rem_euclid(1.0) * h as f32));
        // (a triangle across the picture's edge (its corners wrapped apart): left out)
        let (xs, ys) = (p.map(|q| q.0), p.map(|q| q.1));
        let (x0, x1) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
        let (y0, y1) = (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max));
        if x1 - x0 > w as f32 * 0.5 || y1 - y0 > h as f32 * 0.5 {
            continue;
        }
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if area.abs() < 1e-6 {
            continue;
        }
        for y in (y0.floor().max(0.0) as usize)..=(y1.ceil() as usize).min(hu - 1) {
            for x in (x0.floor().max(0.0) as usize)..=(x1.ceil() as usize).min(wu - 1) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let edge = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0);
                let (e0, e1, e2) = (edge(p[0], p[1]), edge(p[1], p[2]), edge(p[2], p[0]));
                // (a half pixel's slack: neighbouring triangles leave no gaps)
                let slack = 0.75 * area.abs().sqrt().max(1.0);
                let inside = if area > 0.0 {
                    e0 >= -slack && e1 >= -slack && e2 >= -slack
                } else {
                    e0 <= slack && e1 <= slack && e2 <= slack
                };
                if inside {
                    used[y * wu + x] = true;
                }
            }
        }
    }
    let luma_of = |c: [u8; 4]| (0.299 * f32::from(c[0]) + 0.587 * f32::from(c[1]) + 0.114 * f32::from(c[2])) / 255.0;
    let sat_of = |c: [u8; 4]| (f32::from(c[0].max(c[1]).max(c[2])) - f32::from(c[0].min(c[1]).min(c[2]))) / 255.0;
    // (a white board (the white carbon fibre one): its picture almost all light and colourless where the board takes
    // it. The templates made from it (its plain white makes its bindings easy to tell apart))
    let (mut n, mut lum, mut sat) = (0.0f32, 0.0f32, 0.0f32);
    for (i, &on) in used.iter().enumerate() {
        if on {
            let c = picture.get_pixel((i % wu) as u32, (i / wu) as u32).0;
            (n, lum, sat) = (n + 1.0, lum + luma_of(c), sat + sat_of(c));
        }
    }
    // (only the white board's: any other's design would be in its blank)
    let white = n > 0.0 && lum / n > 0.6 && sat / n < 0.1;
    if !white {
        return;
    }
    // (the bindings on its top: about each disc (where the board's picture has them, as fractions of it), its whole
    // round disc (its black ring and silver middle: as wide as its dark ring reaches either side of its middle), its
    // straps (the dark parts round it) and their silver studs (next to the straps, a little way out))
    const DISCS: [(f32, f32); 2] = [(0.195, 0.396), (0.195, 0.684)];
    const REACH: (f32, f32) = (0.17, 0.11);
    let mut keep = vec![false; wu * hu];
    for &(fx, fy) in &DISCS {
        let (cx, cy) = (fx * w as f32, fy * h as f32);
        let (rx, ry) = (REACH.0 * w as f32, REACH.1 * h as f32);
        let row = (cy as usize).min(hu - 1);
        let dark = |x: usize, y: usize| luma_of(picture.get_pixel(x as u32, y as u32).0) < 0.45;
        let mut radius: f32 = 0.0;
        for dx in 0..(rx as usize) {
            for x in [cx as isize + dx as isize, cx as isize - dx as isize] {
                if x >= 0 && (x as usize) < wu && dark(x as usize, row) {
                    radius = radius.max(dx as f32);
                }
            }
        }
        if radius < 3.0 {
            radius = 0.1 * w as f32;
        }
        let (y0, y1) = ((cy - ry).max(0.0) as usize, ((cy + ry) as usize).min(hu - 1));
        let (x0, x1) = ((cx - rx).max(0.0) as usize, ((cx + rx) as usize).min(wu - 1));
        let mut straps = vec![false; wu * hu];
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
                if dx * dx + dy * dy > 1.0 {
                    continue;
                }
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                if d <= radius + 1.5 {
                    keep[y * wu + x] = true;
                } else if dark(x, y) {
                    straps[y * wu + x] = true;
                }
            }
        }
        // (the straps' studs: what isn't the board's white beside them (within a few pixels))
        let near = (w as f32 / 128.0).ceil().max(2.0) as isize;
        for y in y0..=y1 {
            for x in x0..=x1 {
                if straps[y * wu + x] {
                    keep[y * wu + x] = true;
                    continue;
                }
                let c = picture.get_pixel(x as u32, y as u32).0;
                let plain = luma_of(c) > 0.78 && sat_of(c) < 0.06;
                let by = (-near..=near).any(|dy| {
                    (-near..=near).any(|dx| {
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        nx >= 0
                            && ny >= 0
                            && (nx as usize) < wu
                            && (ny as usize) < hu
                            && straps[ny as usize * wu + nx as usize]
                    })
                });
                if by && !plain {
                    keep[y * wu + x] = true;
                }
            }
        }
    }
    // (the blank: the board's own picture kept where nothing of the board goes (the bindings' parts beside it), and
    // its bindings; elsewhere on the board clear, a white line round each part)
    let mut layout = image::RgbaImage::new(w, h);
    for y in 0..hu {
        for x in 0..wu {
            let on = used[y * wu + x];
            let next_off = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                nx < 0 || ny < 0 || nx >= wu as i32 || ny >= hu as i32 || !used[ny as usize * wu + nx as usize]
            });
            let own = picture.get_pixel(x as u32, y as u32).0;
            let px = if !on || keep[y * wu + x] {
                [own[0], own[1], own[2], 255]
            } else if next_off {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 0]
            };
            layout.put_pixel(x as u32, y as u32, image::Rgba(px));
        }
    }
    match layout.save(dir.join(ssx_core::custom_boards::LAYOUT)) {
        Ok(()) => {
            info!("custom boards: the templates written from the white board ({w}x{h}, {} triangles)", tris.len())
        }
        Err(e) => warn!("custom boards: the blank template not written: {e}"),
    }
}

pub fn insert(world: &mut World, board: Option<LoadedBoard>, body: Option<LoadedRider>) {
    world.insert_resource(PendingRider { board, body });
}

#[allow(clippy::too_many_arguments)]
fn spawn_rider(
    mut commands: Commands,
    mut pending: ResMut<PendingRider>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut objects: ResMut<Assets<ObjectMaterial>>,
    mut foreground: ResMut<Assets<ForegroundMaterial>>,
    mut characters: ResMut<Assets<CharacterMaterial>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    light: Res<GameLightAssets>,
) {
    let root = commands.spawn((Name::new("rider"), RiderRoot, Transform::default(), Visibility::default())).id();
    let mut board_material = None;
    let separate = pending.board.take().filter(|_| !pending.body.as_ref().is_some_and(|b| b.has_board_part()));
    let board_entity = match separate {
        Some(board) => {
            info!("Ride: board {}", board.source);
            for problem in &board.part.problems {
                warn!("board: {problem}");
            }
            let (lo, hi) = board.part.bounds;
            let offset = -Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5);
            let (mesh, material) = board.part.add_character(&mut meshes, &mut images, &light, &mut characters);
            board_material = Some(material.clone());
            let entity = commands.spawn((
                Name::new("snowboard"),
                Mesh3d(mesh),
                MeshMaterial3d(material),
                Transform::from_translation(offset),
                ChildOf(root),
            ));
            Some((entity.id(), true))
        }
        None if pending.body.as_ref().is_some_and(|b| b.has_board_part()) => None,
        None => {
            let id = commands
                .spawn((
                    Name::new("board placeholder"),
                    Mesh3d(meshes.add(Cuboid::new(1.6, BOARD_TOP, FALLBACK_HALF_WIDTH * 2.0))),
                    MeshMaterial3d(
                        standard.add(StandardMaterial { base_color: Color::srgb(0.2, 0.2, 0.25), ..default() }),
                    ),
                    Transform::from_xyz(0.0, BOARD_TOP * 0.5, 0.0),
                    ChildOf(root),
                ))
                .id();
            Some((id, false))
        }
    };
    if let Some(body) = pending.body.take() {
        info!("Ride: character {} (loaded in {:.2}s)", body.summary, body.load_secs);
        for problem in &body.problems {
            warn!("character: {problem}");
        }
        let rig = rider_skin::spawn(
            &mut commands,
            root,
            body,
            board_entity,
            &mut meshes,
            &mut images,
            &light,
            &mut objects,
            &mut foreground,
            &mut characters,
            &mut bindposes,
        );
        for line in rig.anim.clip_lines() {
            info!("Ride: clip {line}");
        }
        for g in &rig.gear_lights {
            let l = &g.light;
            info!("Ride: gear light {} / {}: {} ({}, enable {})", g.slot, g.group, l.name, l.shape.kind(), l.enable);
        }
        let mut materials = rig.character_materials.clone();
        materials.extend(board_material);
        // (the Custom Event Menus mod: the board's sides glowing, if it was bought with a glow)
        let glow = ssx_core::board_glow::player();
        set_board_glow(&mut characters, &materials, glow);
        // (the Custom Event Menus mod: the board in the player's own picture, if it is)
        set_board_texture(&mut characters, &mut images, &materials, ssx_core::custom_boards::player().as_deref());
        // (and the suit in the player's own look, if it is)
        capture_suit_sources(&characters, &images, &rig.character_materials, &rig.character_slots);
        // (a glowing suit glows all run: a part whose picture marks no glow (a glowing suit's plain pants) would glow
        // all over, so it doesn't; as on the equipment screen)
        if ssx_core::custom_suits::player_glowing() {
            remember_glows(&characters, &rig.character_materials);
            for handle in &rig.character_materials {
                let plain = characters
                    .get(handle)
                    .and_then(|m| m.base.base_color_texture.as_ref())
                    .and_then(|t| images.get(t))
                    .is_some_and(|img| !glow_mask(img));
                if plain && let Some(mut m) = characters.get_mut(handle) {
                    let w = m.extension.params.glow.w;
                    m.extension.params.glow = bevy::math::Vec4::new(0.0, 0.0, 0.0, w);
                }
            }
            info!("Ride: a glowing suit: its glowing parts lit");
        }
        set_suit_look_run(
            &mut characters,
            &mut images,
            &rig.character_materials,
            &rig.character_slots,
            ssx_core::custom_suits::player().as_ref(),
        );
        if let Some(c) = glow {
            info!("Ride: the board's sides glow #{}", ssx_core::board_glow::hex(c));
        }
        commands.insert_resource(RiderShading::new(materials, rig.wingsuit_materials.clone()));
        commands.insert_resource(rig);
        return;
    }
    if let Some(board) = board_material {
        commands.insert_resource(RiderShading::new(vec![board], Vec::new()));
    }
    commands.spawn((
        Name::new("rider placeholder (capsule)"),
        RiderBody,
        Mesh3d(meshes.add(Capsule3d::new(BODY_RADIUS, BODY_LENGTH))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.95, 0.4, 0.1),
            perceptual_roughness: 0.8,
            ..default()
        })),
        body_transform(Quat::IDENTITY),
        ChildOf(root),
    ));
}

/// The Custom Event Menus mod: a picture's pixels (RGBA, its top level) from its data as kept (its size, its format).
fn decode_rgba(w: u32, h: u32, format: bevy::render::render_resource::TextureFormat, data: &[u8]) -> Option<Vec<u8>> {
    use bevy::render::render_resource::TextureFormat as F;
    use ssx_content::texture::BlockFormat as B;
    let block = match format {
        F::Bc1RgbaUnorm | F::Bc1RgbaUnormSrgb => Some(B::Bc1),
        F::Bc2RgbaUnorm | F::Bc2RgbaUnormSrgb => Some(B::Bc2),
        F::Bc3RgbaUnorm | F::Bc3RgbaUnormSrgb => Some(B::Bc3),
        F::Bc7RgbaUnorm | F::Bc7RgbaUnormSrgb => Some(B::Bc7),
        _ => None,
    };
    let rgba = match (block, format) {
        (Some(b), _) => {
            let bytes = b.level_bytes(w, h) as usize;
            data.get(..bytes).and_then(|d| ssx_content::texture::bc::decode_level(b, d, w, h).ok())?
        }
        (None, F::Rgba8Unorm | F::Rgba8UnormSrgb) => data.get(..(w * h * 4) as usize)?.to_vec(),
        (None, F::Bgra8Unorm | F::Bgra8UnormSrgb) => {
            data.get(..(w * h * 4) as usize)?.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
        }
        _ => return None,
    };
    (rgba.len() == (w * h * 4) as usize).then_some(rgba)
}

/// A picture's top level's data as kept (its size, its format, its bytes).
type SuitSource = std::sync::Arc<(u32, u32, bevy::render::render_resource::TextureFormat, Vec<u8>)>;

/// Which pixels of each rider's piece's picture its triangles cover (by the picture's own asset; `COVERAGE_SIZE` square
/// (small: every rider's every piece's kept): those seen on the rider, the colour round its pieces not.
#[allow(clippy::type_complexity)]
static SUIT_COVERAGE: std::sync::Mutex<
    Option<std::collections::HashMap<bevy::asset::AssetId<Image>, (usize, usize, Vec<bool>)>>,
> = std::sync::Mutex::new(None);
const COVERAGE_SIZE: usize = 256;

/// Which of its picture's pixels a rider's piece's mesh's triangles cover (`note_suit_coverage`): worked out as the
/// piece loads, off the game's thread (a rider's pieces take 10 to 20 ms, a few frames' worth).
pub fn mesh_coverage(mesh: &Mesh) -> Option<Vec<bool>> {
    use bevy::mesh::{Indices, VertexAttributeValues};
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else { return None };
    let triangles: Vec<u32> = match mesh.indices() {
        Some(Indices::U32(i)) => i.clone(),
        Some(Indices::U16(i)) => i.iter().map(|&i| u32::from(i)).collect(),
        None => (0..uvs.len() as u32).collect(),
    };
    Some(ssx_core::suit_colours::uv_coverage(uvs, &triangles, COVERAGE_SIZE, COVERAGE_SIZE, 1))
}

/// A rider's piece's mesh's triangles noted on its picture (`SUIT_COVERAGE`), as it's made; with any other mesh's
/// drawn in the same picture.
pub fn note_suit_coverage(covered: &[bool], picture: &Handle<Image>) {
    if let Ok(mut c) = SUIT_COVERAGE.lock() {
        let map = c.get_or_insert_with(Default::default);
        // (riders loaded again and again: the oldest let go of, all at once, now and then)
        if map.len() >= 512 && !map.contains_key(&picture.id()) {
            map.clear();
        }
        let e = map
            .entry(picture.id())
            .or_insert_with(|| (COVERAGE_SIZE, COVERAGE_SIZE, vec![false; COVERAGE_SIZE * COVERAGE_SIZE]));
        for (a, b) in e.2.iter_mut().zip(covered) {
            *a |= *b;
        }
    }
}

/// The riders' heads' pictures (a hat drawn on a head, its Hat: coloured only as its known design has it, its face
/// never).
static HEAD_PICTURES: std::sync::Mutex<Vec<bevy::asset::AssetId<Image>>> = std::sync::Mutex::new(Vec::new());

/// A rider's head's picture noted (`HEAD_PICTURES`), as it's made.
pub fn note_head_picture(picture: &Handle<Image>) {
    if let Ok(mut h) = HEAD_PICTURES.lock()
        && !h.contains(&picture.id())
    {
        if h.len() >= 256 {
            h.clear();
        }
        h.push(picture.id());
    }
}

/// A picture's pixels (`w` by `h`) seen on the rider (`SUIT_COVERAGE`), if its triangles were noted.
fn suit_coverage(picture: &Handle<Image>, w: u32, h: u32) -> Option<Vec<bool>> {
    let c = SUIT_COVERAGE.lock().ok()?;
    let (cw, ch, m) = c.as_ref()?.get(&picture.id())?;
    let (w, h) = (w as usize, h as usize);
    Some((0..w * h).map(|i| m[(i / w * ch / h) * cw + (i % w) * cw / w]).collect())
}

/// The riders' (and the Retro riders') suits' pieces' designs (`suit_designs.bin`): how each of a piece's colours looks
/// (a 16 by 16 picture of it), and each pixel's part of its design (a picture, 255 for none). Jackets, pants and oxygen
/// tanks worked out by comparing their colours (the pixels that change together a part; what never changes none);
/// gloves, boots, pads, packs, hair, hats and headlamps from their one picture (its colours apart, its shading not);
/// Travis' printed jacket and pants their print's black and white a part too.
static SUIT_DESIGNS: &[u8] = include_bytes!("suit_designs.bin");

/// The piece a known design (`SUIT_DESIGNS`, named rider_slot...: eddie_jacket, dlceddie_headlamp_05) is for.
fn design_piece(name: &str) -> Option<usize> {
    let slot = name.split('_').nth(1)?;
    // (a head's pieces one: a hat's headgear can be worn as a helmet (Griff's), a headlamp as a hat)
    ssx_core::custom_suits::piece_of(if slot == "jacket" { "jackets" } else { slot }).map(head_as_one)
}

/// A piece, the head's (its Hat and its Helmet) as one (its Helmet), to tell designs apart by.
fn head_as_one(piece: usize) -> usize {
    if piece == ssx_core::custom_suits::HAT { 8 } else { piece }
}

/// A known design's (`SUIT_DESIGNS`) parts for a picture (`w` by `h`) of a piece, if it's one of the colours of a design
/// for that piece: its name and each pixel's part. (Only that piece's designs: some pictures are drawn for two pieces
/// (Retro Eddie's jacket and pants one picture), each with its own design.)
fn known_design(px: &[u8], w: u32, h: u32, piece: usize) -> Option<(String, Vec<u8>)> {
    static READ: std::sync::OnceLock<Vec<(String, Vec<[u8; 768]>, std::ops::Range<usize>)>> =
        std::sync::OnceLock::new();
    let designs = READ.get_or_init(|| {
        let d = SUIT_DESIGNS;
        let mut out = Vec::new();
        if d.get(..5) != Some(b"SSXD1".as_slice()) {
            return out;
        }
        let count = u16::from_le_bytes([d[5], d[6]]);
        let mut at = 7usize;
        for _ in 0..count {
            let Some(&len) = d.get(at) else { break };
            let name = String::from_utf8_lossy(&d[at + 1..at + 1 + usize::from(len)]).into_owned();
            at += 1 + usize::from(len);
            let looks = usize::from(d[at]);
            at += 1;
            let thumbs =
                (0..looks).map(|i| d[at + i * 768..at + (i + 1) * 768].try_into().unwrap_or([0; 768])).collect();
            at += looks * 768;
            let size = u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as usize;
            at += 4;
            out.push((name, thumbs, at..at + size));
            at += size;
        }
        out
    });
    let (wu, hu) = (w as usize, h as usize);
    if wu < 16 || hu < 16 || px.len() != wu * hu * 4 {
        return None;
    }
    // (the picture as 16 by 16, each square its pixels' mean)
    let mut thumb = [0f32; 768];
    let (bw, bh) = (wu / 16, hu / 16);
    for ty in 0..16 {
        for tx in 0..16 {
            let mut s = [0f32; 3];
            for y in ty * bh..(ty + 1) * bh {
                for x in tx * bw..(tx + 1) * bw {
                    let p = &px[(y * wu + x) * 4..];
                    for j in 0..3 {
                        s[j] += f32::from(p[j]);
                    }
                }
            }
            for j in 0..3 {
                thumb[(ty * 16 + tx) * 3 + j] = s[j] / (bw * bh) as f32;
            }
        }
    }
    let best = designs
        .iter()
        .filter(|(name, ..)| design_piece(name).is_none_or(|p| p == head_as_one(piece)))
        .flat_map(|(name, thumbs, at)| thumbs.iter().map(move |t| (name, t, at)))
        .map(|(name, t, at)| {
            (thumb.iter().zip(t).map(|(a, b)| (a - f32::from(*b)).abs()).sum::<f32>() / 768.0, name, at)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    if best.0 > DESIGN_NEAR {
        return None;
    }
    let labels = image::load_from_memory(&SUIT_DESIGNS[best.2.clone()]).ok()?.to_luma8();
    let (lw, lh) = (labels.width() as usize, labels.height() as usize);
    let raw = labels.as_raw();
    info!("custom suit: a {w}x{h} picture's design {} (as near as {:.2})", best.1, best.0);
    Some((best.1.clone(), (0..wu * hu).map(|i| raw[(i / wu * lh / hu) * lw + (i % wu) * lw / wu]).collect()))
}
/// How near (each colour's mean difference, of 255) a picture must look to one of a known design's colours to be it.
const DESIGN_NEAR: f32 = 3.0;

/// The suits' pieces' pictures' data, kept as they're made: the game hands a part's picture's data to the graphics
/// card and lets go of it, so a custom suit's colours can't be made from it later (the shop's, as they're picked).
#[allow(clippy::type_complexity)]
static SUIT_SOURCES: std::sync::Mutex<Option<std::collections::HashMap<bevy::asset::AssetId<Image>, SuitSource>>> =
    std::sync::Mutex::new(None);

/// The Custom Event Menus mod: a rider's suit's pieces' pictures' data kept (while it's still there: as the rider's
/// made), to colour them later.
pub fn capture_suit_sources(
    characters: &Assets<CharacterMaterial>,
    images: &Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
) {
    // (those of riders gone let go of, past a few riders' worth (the lock let go before more are kept))
    if let Ok(mut kept) = SUIT_SOURCES.lock()
        && let Some(kept) = kept.as_mut()
        && kept.len() > 96
    {
        kept.retain(|id, _| images.get(*id).is_some());
    }
    for id in suit_picture_ids(characters, materials, slots) {
        if let Some(img) = images.get(id) {
            keep_suit_source(id, img);
        }
    }
}

/// A rider's suit's pieces' pictures and specular maps (their finishes made from them): their ids.
fn suit_picture_ids(
    characters: &Assets<CharacterMaterial>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
) -> Vec<bevy::asset::AssetId<Image>> {
    let mut out = Vec::new();
    for (m, slot) in materials.iter().zip(slots) {
        use ssx_core::custom_suits as cs;
        if cs::piece_in(slot, slots).or_else(|| cs::hair_head(slot, slots)).is_none() {
            continue;
        }
        let Some(c) = characters.get(m) else { continue };
        out.extend(c.base.base_color_texture.as_ref().map(|t| t.id()));
        out.push(c.extension.specular.id());
    }
    out
}

/// A picture's data kept (its top level), if it's still there and isn't kept already.
pub(crate) fn keep_suit_source(id: bevy::asset::AssetId<Image>, img: &Image) {
    let Ok(mut kept) = SUIT_SOURCES.lock() else { return };
    let kept = kept.get_or_insert_with(std::collections::HashMap::new);
    if kept.contains_key(&id) {
        return;
    }
    let Some(data) = img.data.as_ref() else { return };
    let (w, h) = (img.texture_descriptor.size.width, img.texture_descriptor.size.height);
    let format = img.texture_descriptor.format;
    let top = match format.block_dimensions() {
        (1, 1) => (w * h * format.block_copy_size(None).unwrap_or(4)) as usize,
        (bw, bh) => (w.div_ceil(bw) * h.div_ceil(bh) * format.block_copy_size(None).unwrap_or(16)) as usize,
    };
    kept.insert(id, std::sync::Arc::new((w, h, format, data[..top.min(data.len())].to_vec())));
}

/// A part's picture's pixels (RGBA), its size, whether it's sRGB and its sampler: from its data (if it's still
/// there) or as kept.
fn source_rgba(
    images: &Assets<Image>,
    handle: &Handle<Image>,
) -> Option<(u32, u32, Vec<u8>, bool, bevy::image::ImageSampler)> {
    let img = images.get(handle)?;
    let (w, h) = (img.texture_descriptor.size.width, img.texture_descriptor.size.height);
    let format = img.texture_descriptor.format;
    let sampler = img.sampler.clone();
    let px = match img.data.as_ref() {
        Some(d) => decode_rgba(w, h, format, d),
        None => None,
    }
    .or_else(|| {
        let kept = SUIT_SOURCES.lock().ok()?.as_ref()?.get(&handle.id()).cloned()?;
        decode_rgba(kept.0, kept.1, kept.2, &kept.3)
    })?;
    Some((w, h, px, format.is_srgb(), sampler))
}

/// A part's picture made ready for colouring: its pixels (an imported suit's picture drawn on it), its design's parts
/// and each pixel's shares of them.
struct SuitAnalysis {
    w: u32,
    h: u32,
    srgb: bool,
    sampler: bevy::image::ImageSampler,
    px: Vec<u8>,
    /// Its shading with some places made as light as the rest of their part (`match_lightness`), if it has any.
    shade: Option<Vec<u8>>,
    regions: ssx_core::suit_colours::Regions,
    weights: Vec<u8>,
    /// Its known design's name (`known_design`), if it's one.
    design: Option<String>,
}

/// The parts' pictures made ready (by their own picture, and the imported picture drawn on them): the last few kept.
static SUIT_ANALYSED: std::sync::Mutex<Vec<(String, std::sync::Arc<SuitAnalysis>)>> = std::sync::Mutex::new(Vec::new());
const SUIT_ANALYSED_KEPT: usize = 16;

/// Which picture a part's is (its size, format and a sample of its bytes): the same picture loaded again (the rider
/// made anew, as each board's tried on in the menus) known for it, its colours not worked out again.
/// (worked out once a picture: the menus ask for every part's on every frame a suit's shown, 3 ms of each)
fn suit_print(images: &Assets<Image>, original: &Handle<Image>) -> Option<u64> {
    static PRINTS: std::sync::Mutex<Option<std::collections::HashMap<bevy::asset::AssetId<Image>, u64>>> =
        std::sync::Mutex::new(None);
    if let Ok(p) = PRINTS.lock()
        && let Some(&print) = p.as_ref().and_then(|p| p.get(&original.id()))
        && images.get(original).is_some()
    {
        return Some(print);
    }
    let print = suit_print_of(images, original)?;
    if let Ok(mut p) = PRINTS.lock() {
        let p = p.get_or_insert_with(Default::default);
        if p.len() >= 1024 {
            p.clear();
        }
        p.insert(original.id(), print);
    }
    Some(print)
}

fn suit_print_of(images: &Assets<Image>, original: &Handle<Image>) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let img = images.get(original)?;
    let kept;
    let (w, h, format, data): (u32, u32, _, &[u8]) = match img.data.as_ref() {
        Some(d) => (
            img.texture_descriptor.size.width,
            img.texture_descriptor.size.height,
            img.texture_descriptor.format,
            d.as_slice(),
        ),
        None => {
            kept = SUIT_SOURCES.lock().ok()?.as_ref()?.get(&original.id()).cloned()?;
            (kept.0, kept.1, kept.2, kept.3.as_slice())
        }
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (w, h, format!("{format:?}"), data.len()).hash(&mut hasher);
    let step = (data.len() / 65536).max(1);
    for chunk in data.iter().step_by(step) {
        chunk.hash(&mut hasher);
    }
    Some(hasher.finish())
}

/// Parts' pictures made ready (`analyse_suit_part`), all at once, on threads of their own where they aren't yet.
fn analyse_suit_parts(images: &Assets<Image>, parts: &[(Handle<Image>, Option<String>, usize)]) {
    let waiting: Vec<_> = parts
        .iter()
        .filter(|(own, pic, piece)| {
            let key = suit_part_key(images, own, pic.as_deref(), *piece);
            SUIT_ANALYSED.lock().is_ok_and(|a| !a.iter().any(|e| e.0 == key))
                && (images.get(own).is_some_and(|i| i.data.is_some())
                    || SUIT_SOURCES.lock().is_ok_and(|k| k.as_ref().is_some_and(|k| k.contains_key(&own.id()))))
        })
        .collect();
    if waiting.len() < 2 {
        return;
    }
    std::thread::scope(|s| {
        for (own, pic, piece) in waiting {
            s.spawn(move || drop(analyse_suit_part(images, own, pic.as_deref(), *piece)));
        }
    });
}

/// What a part's picture made ready is known by.
fn suit_part_key(images: &Assets<Image>, original: &Handle<Image>, picture: Option<&str>, piece: usize) -> String {
    let least = ssx_core::custom_suits::least_parts(piece);
    let solid = ssx_core::custom_suits::solid_parts(piece);
    let lines = ssx_core::custom_suits::line_parts(piece);
    // (its piece too: one picture drawn on two pieces (Retro Zoe's boots' and pads') each its piece's design)
    format!(
        "{:016x}|{piece}|{least}|{solid}|{lines}|{}|{}|{}",
        suit_print(images, original).unwrap_or(0),
        SUIT_COVERAGE.lock().ok().and_then(|c| c.as_ref().map(|c| c.contains_key(&original.id()))).unwrap_or(false),
        picture.unwrap_or_default(),
        picture.map(ssx_core::custom_suits::version).unwrap_or_default()
    )
}

fn analyse_suit_part(
    images: &Assets<Image>,
    original: &Handle<Image>,
    picture: Option<&str>,
    piece: usize,
) -> Option<std::sync::Arc<SuitAnalysis>> {
    let least = ssx_core::custom_suits::least_parts(piece);
    let solid = ssx_core::custom_suits::solid_parts(piece);
    let lines = ssx_core::custom_suits::line_parts(piece);
    let key = suit_part_key(images, original, picture, piece);
    if let Ok(a) = SUIT_ANALYSED.lock()
        && let Some(found) = a.iter().find(|e| e.0 == key)
    {
        return Some(found.1.clone());
    }
    let Some((w, h, mut px, srgb, sampler)) = source_rgba(images, original) else {
        let why = match images.get(original) {
            None => "not there yet".to_string(),
            Some(i) => format!(
                "{:?} {}x{}, its data {}",
                i.texture_descriptor.format,
                i.texture_descriptor.size.width,
                i.texture_descriptor.size.height,
                i.data.as_ref().map_or("let go of".to_string(), |d| format!("{} bytes", d.len()))
            ),
        };
        static SAID: std::sync::Mutex<Vec<bevy::asset::AssetId<Image>>> = std::sync::Mutex::new(Vec::new());
        if let Ok(mut s) = SAID.lock()
            && !s.contains(&original.id())
        {
            s.push(original.id());
            info!("custom suit: a part's picture ({:?}) not to be had: {why}", original.id());
        }
        return None;
    };
    if let Some(file) = picture
        && let Some(path) = ssx_core::custom_suits::path(file)
    {
        match image::open(&path) {
            Ok(p) => {
                let p = p.to_rgba8();
                let p = if p.dimensions() == (w, h) {
                    p
                } else {
                    image::imageops::resize(&p, w, h, image::imageops::FilterType::Triangle)
                };
                for (o, n) in px.chunks_exact_mut(4).zip(p.pixels()) {
                    o[..3].copy_from_slice(&n.0[..3]);
                }
                info!("custom suit {file}: drawn on a {w}x{h} part");
            }
            Err(e) => warn!("custom suit {file}: not read: {e}"),
        }
    }
    // (the pixels seen on the rider: the colour round its pieces not a part)
    let seen = suit_coverage(original, w, h);
    // (a rider's own jacket or pants: its design's parts as known from all its colours; else its colours' parts, and
    // its places of their own if it's a picture known for them (Mac's pads' straps), pants' lines on their cloth a
    // part of their own)
    // (a head (its hat or hair drawn on it): no parts at all unless its design is known (its face never coloured))
    let head = HEAD_PICTURES.lock().is_ok_and(|h| h.contains(&original.id()));
    // (a head's design a head's, a piece's a piece's)
    let mut known = if picture.is_none() && ssx_core::custom_suits::known_designs(piece) {
        known_design(&px, w, h, piece).filter(|(name, _)| (name.split('_').nth(1) == Some("head")) == head)
    } else {
        None
    };
    // (places of its design drawn darker or lighter than the rest of their part: coloured as light as it)
    let shade = known.as_mut().and_then(|(_, labels)| ssx_core::suit_colours::match_lightness(&px, labels));
    let (regions, mut weights) = if let Some((_, labels)) = &known {
        ssx_core::suit_colours::regions_from_labels(shade.as_deref().unwrap_or(&px), labels, seen.as_deref())
    } else if head {
        (ssx_core::suit_colours::Regions::default(), vec![0; (w * h) as usize * ssx_core::custom_suits::REGIONS])
    } else if lines {
        ssx_core::suit_colours::regions_and_weights_lines(&px, w, h)
    } else {
        ssx_core::suit_colours::regions_and_weights_seen(&px, w, h, least, seen.as_deref())
    };
    // (goggles: their lens and their frame solid areas, not the frame's light bevels the lens's; a known design's
    // parts drawn as they are (a thin frame round its lens not taken for a stray))
    if solid && known.is_none() {
        ssx_core::suit_colours::solidify(&px, w, h, &regions, &mut weights);
    }
    info!(
        "custom suit: a {w}x{h} part's colours {:?}",
        regions.colours.iter().map(|c| ssx_core::custom_suits::hex(*c)).collect::<Vec<_>>()
    );
    let design = known.map(|k| k.0);
    let done = std::sync::Arc::new(SuitAnalysis { w, h, srgb, sampler, px, shade, regions, weights, design });
    if let Ok(mut a) = SUIT_ANALYSED.lock() {
        if a.len() >= SUIT_ANALYSED_KEPT {
            a.remove(0);
        }
        a.push((key, done.clone()));
    }
    Some(done)
}

/// Each rider's part drawn in a custom suit's look: its own picture (to go back to, or make the look from again) and
/// the look it's drawn in now (by its material).
#[allow(clippy::type_complexity)]
static SUIT_DRAWN: std::sync::Mutex<
    Option<std::collections::HashMap<bevy::asset::AssetId<CharacterMaterial>, (Handle<Image>, String)>>,
> = std::sync::Mutex::new(None);
/// The pictures made for the looks (a part's own picture, the look): kept, the last few.
#[allow(clippy::type_complexity)]
static SUIT_MADE: std::sync::Mutex<Vec<(u64, String, Handle<Image>)>> = std::sync::Mutex::new(Vec::new());
const SUIT_MADE_KEPT: usize = 32;

/// The Custom Event Menus mod: a rider's suit's pieces (its hat, goggles, jacket, pants, gloves, boots and backpack:
/// its materials by their parts' slots) drawn in a custom suit's look: each piece in its colour (if it has one), its
/// jacket (and pants) in its picture (if it's an imported suit); none, each as it is. Called again with another look
/// (the shop's, as it's picked), each part made again from its own picture.
pub fn set_suit_look(
    characters: &mut Assets<CharacterMaterial>,
    images: &mut Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
    look: Option<&ssx_core::custom_suits::Look>,
) {
    suit_look(characters, images, materials, slots, look, false);
}

/// `set_suit_look` for a run (the screen tone mapped: a glow in the look's colour drawn to reach the screen in that
/// colour, as a board's is).
pub fn set_suit_look_run(
    characters: &mut Assets<CharacterMaterial>,
    images: &mut Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
    look: Option<&ssx_core::custom_suits::Look>,
) {
    suit_look(characters, images, materials, slots, look, true);
}

/// A suit part's flags (its material's `params.glow.w`): 1 its finish's specular map, 2 its glow in a look's colour
/// (drawn as a board's glow is: on the screen in that colour), 4 in a run (the screen tone mapped).
const SUIT_FINISH: u32 = 1;
const SUIT_GLOW_COLOUR: u32 = 2;
const SUIT_IN_RUN: u32 = 4;
/// 8 its glow only where its picture's quite solid (its parts set to glow; the rest `GLOW_MARK`).
const SUIT_GLOW_PICKED: u32 = 8;
/// A picture with no glow of its own, its parts set to glow: its other places' alpha (solid enough not to be cut out).
const GLOW_MARK: u8 = 250;

fn suit_flags(w: f32) -> u32 {
    if w.is_finite() && w > 0.0 { w.round() as u32 } else { 0 }
}

fn suit_look(
    characters: &mut Assets<CharacterMaterial>,
    images: &mut Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
    look: Option<&ssx_core::custom_suits::Look>,
    run: bool,
) {
    use ssx_core::custom_suits as cs;
    let Ok(mut drawn) = SUIT_DRAWN.lock() else { return };
    let drawn = drawn.get_or_insert_with(std::collections::HashMap::new);
    // (riders gone: their parts forgotten)
    if drawn.len() > 512 {
        drawn.retain(|id, _| characters.get(*id).is_some());
    }
    let mut ready = Vec::new();
    for (m, slot) in materials.iter().zip(slots) {
        // (a head under hair: its hair painted on it coloured as the hair is)
        let Some(piece) = cs::piece_in(slot, slots).or_else(|| cs::hair_head(slot, slots)) else { continue };
        let colours = look.map(|l| l.colours[piece]).unwrap_or_default();
        let picture = look.and_then(|l| l.picture.as_deref()).and_then(|p| suit_piece_picture(p, piece));
        // (its parts set to glow: their places marked to glow in its picture)
        let glowing = cs::glowing_parts(look, piece);
        let want = match (colours.iter().all(Option::is_none) && !glowing.contains(&true), &picture) {
            (true, None) => String::new(),
            _ => format!(
                "{}|{}|{}|{}",
                colours.iter().map(|c| c.map(cs::hex).unwrap_or_default()).collect::<Vec<_>>().join("/"),
                picture.as_deref().unwrap_or_default(),
                picture.as_deref().map(cs::version).unwrap_or_default(),
                glowing.iter().map(|g| if *g { '1' } else { '0' }).collect::<String>()
            ),
        };
        let id = m.id();
        let original = match drawn.get(&id) {
            Some((_, now)) if *now == want => continue,
            Some((orig, _)) => orig.clone(),
            None if want.is_empty() => continue,
            None => match characters.get(m).and_then(|c| c.base.base_color_texture.clone()) {
                Some(t) => t,
                None => continue,
            },
        };
        let texture = if want.is_empty() {
            Some(original.clone())
        } else {
            // (goggles: their own specular map (as it was before a finish made another), where their lens is)
            let spec = if cs::solid_parts(piece) {
                SUIT_SPEC
                    .lock()
                    .ok()
                    .and_then(|s| s.as_ref().and_then(|s| s.get(&id).map(|e| e.0.clone())))
                    .or_else(|| characters.get(m).map(|c| c.extension.specular.clone()))
            } else {
                None
            };
            ready.push((m, slot, SuitJob { original, want, colours, glowing, picture, piece, spec }));
            continue;
        };
        // (as it is: at once)
        if let Some(mut c) = characters.get_mut(m) {
            c.base.base_color_texture = texture;
        }
        info!("custom suit: the {slot} drawn as it is");
        drawn.insert(id, (original, want));
    }
    // (its parts' pictures made all at once, on threads: one after another they held the menus up)
    let jobs: Vec<&SuitJob> = ready.iter().map(|r| &r.2).collect();
    let mut made = suit_pictures(images, &jobs);
    for (k, (m, slot, job)) in ready.into_iter().enumerate() {
        let id = m.id();
        let texture = made[k].take();
        let SuitJob { original, want, .. } = job;
        // (its picture not to be had yet (still coming in): drawn as it is meanwhile, tried again next time)
        let Some(texture) = texture else {
            warn_once_for(id, || warn!("custom suit: the {slot}'s picture can't be read (yet): drawn as it is"));
            continue;
        };
        if let Some(mut c) = characters.get_mut(m) {
            c.base.base_color_texture = Some(texture);
        }
        info!("custom suit: the {slot} drawn {want}");
        drawn.insert(id, (original, want));
    }
    // (its glowing parts' glow in the look's colour (as strong as each glowed); none, as they were)
    let want_glow = look.and_then(|l| l.glow);
    let Ok(mut glows) = SUIT_GLOW.lock() else { return };
    let glows = glows.get_or_insert_with(std::collections::HashMap::new);
    if glows.len() > 512 {
        glows.retain(|id, _| characters.get(*id).is_some());
    }
    for (m, slot) in materials.iter().zip(slots) {
        if cs::piece_in(slot, slots).is_none() {
            continue;
        }
        let id = m.id();
        // (its parts set to glow: glowing in the glow's colour, even if it had no glow of its own)
        let toggled = cs::glowing_parts(look, cs::piece_in(slot, slots).unwrap_or(usize::MAX)).contains(&true);
        let entry = glows.get(&id).copied();
        if entry.map_or(want_glow.is_none(), |e| e.1 == want_glow && e.2 == toggled) {
            continue;
        }
        let Some(now) = characters.get(m).map(|c| c.extension.params.glow) else { continue };
        let base = entry.map_or(now, |e| e.0);
        let mut coloured = false;
        let mut picked = false;
        let glow = match want_glow {
            Some(c) => {
                // (as strong as the part glowed when it was made (before a suit that doesn't glow turned it off))
                let was = REMEMBERED_GLOW
                    .lock()
                    .ok()
                    .and_then(|r| r.as_ref().and_then(|r| r.get(&id).copied()))
                    .unwrap_or(base);
                let strength = was.x.max(was.y).max(was.z);
                // (a part whose picture marks no glow would glow all over: left as it is)
                let own = drawn
                    .get(&id)
                    .map(|d| d.0.clone())
                    .or_else(|| characters.get(m).and_then(|c| c.base.base_color_texture.clone()));
                let masked = own.and_then(|t| images.get(&t)).is_some_and(glow_mask);
                picked = toggled && !masked;
                if (strength <= 0.0 || !masked) && !toggled {
                    base
                } else {
                    let strength = if strength > 0.0 { strength } else { 1.0 };
                    coloured = true;
                    let lin = c.map(|v| (f32::from(v) / 255.0).powf(2.2));
                    let top = lin[0].max(lin[1]).max(lin[2]).max(1e-4);
                    bevy::math::Vec4::new(
                        lin[0] / top * strength,
                        lin[1] / top * strength,
                        lin[2] / top * strength,
                        base.w,
                    )
                }
            }
            None => base,
        };
        if let Some(mut c) = characters.get_mut(m) {
            // (its `w` (a custom suit's finish's flag) as it is)
            let flags = (suit_flags(now.w) & !(SUIT_GLOW_COLOUR | SUIT_GLOW_PICKED))
                | if coloured { SUIT_GLOW_COLOUR } else { 0 }
                | if picked { SUIT_GLOW_PICKED } else { 0 };
            c.extension.params.glow = glow.truncate().extend(flags as f32);
        }
        glows.insert(id, (base, want_glow, toggled));
    }
    // (each part's finish (its gloss, its metal): a specular map made for it, the shader told it's one)
    let Ok(mut specs) = SUIT_SPEC.lock() else { return };
    let specs = specs.get_or_insert_with(std::collections::HashMap::new);
    if specs.len() > 512 {
        specs.retain(|id, _| characters.get(*id).is_some());
    }
    for (m, slot) in materials.iter().zip(slots) {
        let Some(piece) = cs::piece_in(slot, slots) else { continue };
        let finish = look.map(|l| l.finish[piece]).unwrap_or_default();
        let picture = look.and_then(|l| l.picture.as_deref()).and_then(|p| suit_piece_picture(p, piece));
        let want = if finish.iter().all(|f| *f == (0, 0)) { String::new() } else { format!("{finish:?}|{picture:?}") };
        let id = m.id();
        let original = match specs.get(&id) {
            Some((_, now)) if *now == want => continue,
            Some((orig, _)) => orig.clone(),
            None if want.is_empty() => continue,
            None => match characters.get(m) {
                Some(c) => c.extension.specular.clone(),
                None => continue,
            },
        };
        let base = drawn
            .get(&id)
            .map(|d| d.0.clone())
            .or_else(|| characters.get(m).and_then(|c| c.base.base_color_texture.clone()));
        let made = if want.is_empty() {
            Some(original.clone())
        } else {
            base.and_then(|b| finish_map(images, &b, &original, &want, &finish, picture.as_deref(), piece))
        };
        let Some(made) = made else {
            warn_once_for(id, || warn!("custom suit: the {slot}'s finish can't be made (yet): as it is"));
            continue;
        };
        if let Some(mut c) = characters.get_mut(m) {
            c.extension.specular = made;
            let flags =
                (suit_flags(c.extension.params.glow.w) & !SUIT_FINISH) | if want.is_empty() { 0 } else { SUIT_FINISH };
            c.extension.params.glow.w = flags as f32;
        }
        info!("custom suit: the {slot}'s finish {}", if want.is_empty() { "as it is" } else { want.as_str() });
        specs.insert(id, (original, want));
    }
    // (each part told whether it's in a run (its glow drawn through the screen's tone map) or the menus' 3-D view)
    for (m, slot) in materials.iter().zip(slots) {
        if cs::piece_in(slot, slots).is_none() {
            continue;
        }
        let Some(now) = characters.get(m).map(|c| c.extension.params.glow.w) else { continue };
        let flags = (suit_flags(now) & !SUIT_IN_RUN) | if run { SUIT_IN_RUN } else { 0 };
        if suit_flags(now) != flags
            && let Some(mut c) = characters.get_mut(m)
        {
            c.extension.params.glow.w = flags as f32;
        }
    }
}

/// A warning for a part said once (its look tried again every frame till it can be drawn).
fn warn_once_for(id: bevy::asset::AssetId<CharacterMaterial>, say: impl FnOnce()) {
    static SAID: std::sync::Mutex<Vec<bevy::asset::AssetId<CharacterMaterial>>> = std::sync::Mutex::new(Vec::new());
    if let Ok(mut s) = SAID.lock()
        && !s.contains(&id)
    {
        if s.len() > 256 {
            s.clear();
        }
        s.push(id);
        say();
    }
}

/// Each rider's part's specular map before a custom suit's finish replaced it, and the finish it's in now.
#[allow(clippy::type_complexity)]
static SUIT_SPEC: std::sync::Mutex<
    Option<std::collections::HashMap<bevy::asset::AssetId<CharacterMaterial>, (Handle<Image>, String)>>,
> = std::sync::Mutex::new(None);
/// The specular maps made for finishes (a part's own map, the finish): kept, the last few.
#[allow(clippy::type_complexity)]
static SUIT_SPEC_MADE: std::sync::Mutex<Vec<(bevy::asset::AssetId<Image>, String, Handle<Image>)>> =
    std::sync::Mutex::new(Vec::new());

/// A part's specular map in a finish (`want` its key): its own map's (`spec`, at its picture's size), each part of its
/// design (its picture's: `base`) as glossy or matte as picked (its green: the highlights' strength) and as metallic
/// (its blue, read by the shader). Made once, kept.
fn finish_map(
    images: &mut Assets<Image>,
    base: &Handle<Image>,
    spec: &Handle<Image>,
    want: &str,
    finish: &[(i8, u8); ssx_core::custom_suits::REGIONS],
    picture: Option<&str>,
    piece: usize,
) -> Option<Handle<Image>> {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use ssx_core::custom_suits::REGIONS;
    if let Ok(made) = SUIT_SPEC_MADE.lock()
        && let Some(h) = made.iter().find(|(o, k, _)| *o == spec.id() && k == want).map(|m| m.2.clone())
        && images.get(&h).is_some()
    {
        return Some(h);
    }
    let a = analyse_suit_part(images, base, picture, piece)?;
    let (w, h) = (a.w, a.h);
    // (its own map (any size: read where each pixel of the picture falls on it); none to be had, a middling one)
    let own = source_rgba(images, spec);
    let sampler = images.get(spec).map(|i| i.sampler.clone()).unwrap_or_default();
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let s = match &own {
                Some((sw, sh, sp, ..)) => {
                    let (sx, sy) = ((x * sw / w).min(sw - 1), (y * sh / h).min(sh - 1));
                    let j = ((sy * sw + sx) * 4) as usize;
                    [sp[j], sp[j + 1], sp[j + 2], sp[j + 3]]
                }
                None => [128, 128, 128, 255],
            };
            let wt = &a.weights[i * REGIONS..i * REGIONS + REGIONS];
            let (mut gloss, mut metal, mut total) = (0.0f32, 0.0f32, 0.0f32);
            for k in 0..REGIONS {
                let f = f32::from(wt[k]);
                total += f;
                gloss += f * f32::from(finish[k].0) / 100.0;
                metal += f * f32::from(finish[k].1) / 100.0;
            }
            if total > 0.0 {
                gloss /= total;
                metal /= total;
            }
            let g = f32::from(s[1]) / 255.0;
            // (glossy (below 0): toward full highlights; matte (above): toward none)
            let g = if gloss < 0.0 { g + (1.0 - g) * (-gloss) * 0.85 } else { g * (1.0 - gloss) };
            px[i * 4] = s[0];
            px[i * 4 + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
            px[i * 4 + 2] = (metal.clamp(0.0, 1.0) * 255.0).round() as u8;
            // (its alpha the finish's gloss for the shader (128 as it is, up to 255 glossy, down to 0 matte): a glossy
            // part's sharp highlight and reflection, a matte one's sheen)
            px[i * 4 + 3] = (128.0 - gloss.clamp(-1.0, 1.0) * if gloss < 0.0 { 127.0 } else { 128.0 }).round() as u8;
        }
    }
    let mut image = Image::new(
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = sampler;
    let added = images.add(image);
    if let Ok(mut made) = SUIT_SPEC_MADE.lock() {
        if made.len() >= 16 {
            made.remove(0);
        }
        made.push((spec.id(), want.to_string(), added.clone()));
    }
    Some(added)
}

/// Each rider's part's glow before a custom suit's glow coloured it (to go back to), the colour it's in now, and
/// whether its parts set to glow do.
#[allow(clippy::type_complexity)]
type SuitGlows =
    std::collections::HashMap<bevy::asset::AssetId<CharacterMaterial>, (bevy::math::Vec4, Option<[u8; 3]>, bool)>;
static SUIT_GLOW: std::sync::Mutex<Option<SuitGlows>> = std::sync::Mutex::new(None);
/// Each rider's part's glow as it was made (the showcase turns a suit's glow off if it isn't a glowing suit: a custom
/// suit's glow as strong as the part's own).
#[allow(clippy::type_complexity)]
static REMEMBERED_GLOW: std::sync::Mutex<
    Option<std::collections::HashMap<bevy::asset::AssetId<CharacterMaterial>, bevy::math::Vec4>>,
> = std::sync::Mutex::new(None);

/// The Custom Event Menus mod: a rider's parts' glows as made, kept (before they're turned off).
pub fn remember_glows(characters: &Assets<CharacterMaterial>, materials: &[Handle<CharacterMaterial>]) {
    let Ok(mut r) = REMEMBERED_GLOW.lock() else { return };
    let r = r.get_or_insert_with(std::collections::HashMap::new);
    if r.len() > 1024 {
        r.retain(|id, _| characters.get(*id).is_some());
    }
    for m in materials {
        if let Some(c) = characters.get(m) {
            r.insert(m.id(), c.extension.params.glow);
        }
    }
}

/// Whether a part's picture carries a glow pattern (in its alpha): one with none would glow all over.
fn glow_mask(img: &Image) -> bool {
    use bevy::render::render_resource::TextureFormat as F;
    match img.texture_descriptor.format {
        F::Bc1RgbaUnorm | F::Bc1RgbaUnormSrgb => false,
        F::Rgba8Unorm | F::Rgba8UnormSrgb | F::Bgra8Unorm | F::Bgra8UnormSrgb => {
            img.data.as_ref().is_none_or(|d| d.chunks_exact(4).any(|p| p[3] < 240))
        }
        _ => true,
    }
}

/// An imported suit's picture for a piece: its jacket's the picture, its pants' the picture's pants' (if it has one).
fn suit_piece_picture(picture: &str, piece: usize) -> Option<String> {
    use ssx_core::custom_suits as cs;
    match piece {
        cs::JACKET => Some(picture.to_string()),
        cs::PANTS => cs::pants_of(picture),
        _ => None,
    }
}

/// A part's picture in a look (`want` its key): its own picture (`original`; an imported picture drawn on it), each
/// part of its design in its colour (`colours`; none, as it is), its pattern and shading kept. Made once, kept.
fn suit_pictures(images: &mut Assets<Image>, jobs: &[&SuitJob]) -> Vec<Option<Handle<Image>>> {
    // (known by which picture it is, not its asset: the same picture loaded again (the rider made anew) given the same
    // one, not made and sent to the graphics card again)
    let kept = |images: &Assets<Image>, job: &SuitJob| {
        let print = suit_print(images, &job.original)?;
        let made = SUIT_MADE.lock().ok()?;
        let h = made.iter().find(|(o, k, _)| *o == print && *k == job.want).map(|m| m.2.clone())?;
        images.get(&h).is_some().then_some(h)
    };
    let mut out: Vec<Option<Handle<Image>>> = jobs.iter().map(|j| kept(images, j)).collect();
    let missing: Vec<usize> = (0..jobs.len()).filter(|&i| out[i].is_none()).collect();
    let pictures: Vec<(usize, Option<Image>)> = if missing.len() < 2 {
        missing.iter().map(|&i| (i, suit_image(images, jobs[i]))).collect()
    } else {
        let images: &Assets<Image> = images;
        std::thread::scope(|s| {
            let made: Vec<_> = missing.iter().map(|&i| (i, s.spawn(move || suit_image(images, jobs[i])))).collect();
            made.into_iter().map(|(i, t)| (i, t.join().ok().flatten())).collect()
        })
    };
    for (i, image) in pictures {
        // (two parts of one picture: one made for both)
        out[i] = kept(images, jobs[i]);
        if out[i].is_some() {
            continue;
        }
        let Some(image) = image else { continue };
        let Some(print) = suit_print(images, &jobs[i].original) else { continue };
        let added = images.add(image);
        if let Ok(mut made) = SUIT_MADE.lock() {
            if made.len() >= SUIT_MADE_KEPT {
                made.remove(0);
            }
            made.push((print, jobs[i].want.clone(), added.clone()));
        }
        out[i] = Some(added);
    }
    out
}

/// A part's picture to be drawn in a look.
struct SuitJob {
    original: Handle<Image>,
    want: String,
    colours: [Option<[u8; 3]>; ssx_core::custom_suits::REGIONS],
    glowing: [bool; ssx_core::custom_suits::REGIONS],
    picture: Option<String>,
    piece: usize,
    spec: Option<Handle<Image>>,
}

fn suit_image(images: &Assets<Image>, job: &SuitJob) -> Option<Image> {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let SuitJob { original, colours, glowing, picture, piece, spec, .. } = job;
    let (picture, piece) = (picture.as_deref(), *piece);
    let a = analyse_suit_part(images, original, picture, piece)?;
    let mut px = a.px.clone();
    match &a.shade {
        Some(shade) => ssx_core::suit_colours::recolour_shaded(&mut px, shade, &a.regions, &a.weights, colours),
        None => ssx_core::suit_colours::recolour_with(&mut px, &a.regions, &a.weights, colours),
    }
    // (its parts set to glow: their places marked to glow in its alpha (its glow mask). A picture with glowing places
    // of its own: those kept. One with none (its alpha its cut-out's, all solid): its other places a little under
    // solid (`GLOW_MARK`: still solid, the shader told to glow only where it's quite solid, `SUIT_GLOW_PICKED`))
    if glowing.contains(&true) {
        let n = a.regions.centres.len().min(ssx_core::custom_suits::REGIONS);
        let own_mask = a.px.chunks_exact(4).any(|p| p[3] < 240);
        for (p, w) in px.chunks_exact_mut(4).zip(a.weights.chunks_exact(ssx_core::custom_suits::REGIONS)) {
            if (0..n).any(|k| glowing[k] && w[k] >= 128) {
                p[3] = 255;
            } else if !own_mask {
                p[3] = p[3].min(GLOW_MARK);
            }
        }
    }
    // (goggles: their lens coloured flat, none of the glare drawn into their picture)
    if let Some(spec) = spec.as_ref().and_then(|s| source_rgba(images, s)) {
        flat_lens(&mut px, &a, (spec.0, spec.1, &spec.2), colours);
    }
    let mut image = Image::new(
        Extent3d { width: a.w, height: a.h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px,
        if a.srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm },
        // (never read back: made again from the part's own picture)
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = a.sampler.clone();
    Some(image)
}

/// Goggles' lens coloured flat (the glare and shading drawn into its picture gone): the part of their design most
/// glossy on their specular map (`spec`: its width, height, pixels) is their lens, and where it's glossy (not a
/// strap or a buckle the same colour) it's drawn in its colour as chosen, if one is.
fn flat_lens(
    px: &mut [u8],
    a: &SuitAnalysis,
    spec: (u32, u32, &[u8]),
    colours: &[Option<[u8; 3]>; ssx_core::custom_suits::REGIONS],
) {
    use ssx_core::custom_suits::REGIONS;
    let (sw, sh, sp) = spec;
    let (w, h) = (a.w, a.h);
    let n = a.regions.centres.len().min(REGIONS);
    if n < 2 || sw == 0 || sh == 0 || sp.len() < (sw * sh * 4) as usize || a.weights.len() != (w * h) as usize * REGIONS
    {
        return;
    }
    let gloss = |x: u32, y: u32| -> f32 {
        let (sx, sy) = ((x * sw / w).min(sw - 1), (y * sh / h).min(sh - 1));
        let j = ((sy * sw + sx) * 4) as usize;
        (f32::from(sp[j]) * 0.299 + f32::from(sp[j + 1]) * 0.587 + f32::from(sp[j + 2]) * 0.114) / 255.0
    };
    // (a pixel of no part none's: off the goggles, not counted for their last part)
    let owner = |i: usize| {
        let o = &a.weights[i * REGIONS..i * REGIONS + n];
        if o.iter().all(|&v| v == 0) { None } else { (0..n).max_by_key(|&k| o[k]) }
    };
    let mut sum = [0.0f32; REGIONS];
    let mut count = [0usize; REGIONS];
    for y in 0..h {
        for x in 0..w {
            let Some(k) = owner((y * w + x) as usize) else { continue };
            sum[k] += gloss(x, y);
            count[k] += 1;
        }
    }
    let Some(lens) = (0..n)
        .filter(|&k| count[k] > 0)
        .max_by(|&p, &q| (sum[p] / count[p] as f32).total_cmp(&(sum[q] / count[q] as f32)))
    else {
        return;
    };
    let Some(c) = colours[lens] else { return };
    let mean = sum[lens] / count[lens].max(1) as f32;
    let least = (mean * 0.6).max(0.35);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if owner(i) == Some(lens) && gloss(x, y) >= least {
                px[i * 4..i * 4 + 3].copy_from_slice(&c);
            }
        }
    }
}

/// The Custom Event Menus mod: a rider's suit's pieces' colours as it's shown (each piece's design's parts' own
/// colours, the most of it first; none for a piece it hasn't): its pieces' own pictures' (an imported suit's picture
/// drawn on its jacket and pants), for the shop's custom suit's rows.
pub fn suit_regions(
    characters: &Assets<CharacterMaterial>,
    images: &Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
    picture: Option<&str>,
) -> Vec<Vec<[u8; 3]>> {
    use ssx_core::custom_suits as cs;
    let mut out = vec![Vec::new(); cs::PIECES.len()];
    // (its hat's and helmet's rows named as they are: hair or a hat, a hat, a helmet or a headlamp)
    let (mut hat_slot, mut hat_design, mut helmet_design) = (None, None, None);
    // (its jacket's and goggles' rows named as they are: a jacket or a shirt, goggles or glasses)
    let (mut jacket_design, mut goggles_design) = (None, None);
    // (the parts not worked out yet worked out all at once, on threads: one after another they froze the shop as it
    // opened)
    let own_of = |m: &Handle<CharacterMaterial>| {
        SUIT_DRAWN
            .lock()
            .ok()
            .and_then(|d| d.as_ref().and_then(|d| d.get(&m.id()).map(|e| e.0.clone())))
            .or_else(|| characters.get(m).and_then(|c| c.base.base_color_texture.clone()))
    };
    let mut first = std::collections::HashSet::new();
    let parts: Vec<(Handle<Image>, Option<String>, usize)> = materials
        .iter()
        .zip(slots)
        .filter_map(|(m, slot)| {
            let piece = cs::piece_in(slot, slots)?;
            first
                .insert(piece)
                .then(|| own_of(m).map(|own| (own, picture.and_then(|p| suit_piece_picture(p, piece)), piece)))
                .flatten()
        })
        .collect();
    analyse_suit_parts(images, &parts);
    for (m, slot) in materials.iter().zip(slots) {
        let Some(piece) = cs::piece_in(slot, slots) else { continue };
        if !out[piece].is_empty() {
            continue;
        }
        let own = SUIT_DRAWN
            .lock()
            .ok()
            .and_then(|d| d.as_ref().and_then(|d| d.get(&m.id()).map(|e| e.0.clone())))
            .or_else(|| characters.get(m).and_then(|c| c.base.base_color_texture.clone()));
        let Some(own) = own else { continue };
        let pic = picture.and_then(|p| suit_piece_picture(p, piece));
        if let Some(a) = analyse_suit_part(images, &own, pic.as_deref(), piece) {
            out[piece] = a.regions.colours.clone();
            // (a hat row only if it has colours: a head without its hat known (Travis') no Hat row)
            if piece == cs::HAT && !a.regions.colours.is_empty() {
                hat_slot = Some(slot.as_str());
                hat_design = a.design.clone();
            } else if piece == cs::HELMET {
                helmet_design = a.design.clone();
            } else if piece == cs::JACKET {
                jacket_design = a.design.clone();
            } else if piece == cs::GOGGLES {
                goggles_design = a.design.clone();
            }
        }
    }
    cs::set_head_names(cs::head_names(hat_slot, hat_design.as_deref(), helmet_design.as_deref()));
    cs::set_worn_names((cs::jacket_name(jacket_design.as_deref()), cs::goggles_name(goggles_design.as_deref())));
    out
}

/// The Custom Event Menus mod: a rider's default suit's pieces' own pictures written to the rider's own folder in the
/// custom suits' folder as templates (`_template_<rider>_jacket.png`, `..._pants.png`), if they aren't there yet (its
/// parts as they are, before any look's drawn on them).
pub fn write_suit_templates(
    characters: &Assets<CharacterMaterial>,
    images: &Assets<Image>,
    materials: &[Handle<CharacterMaterial>],
    slots: &[String],
    rider: &str,
) {
    use ssx_core::custom_suits as cs;
    for (want, name) in cs::PIECES.iter().enumerate() {
        let part = name.to_lowercase();
        let part = part.as_str();
        let Some(path) = cs::template_path(rider, part) else { return };
        // (and which of its pixels are seen on the rider: white those, black the rest)
        let Some(cover_path) = cs::template_path(rider, &format!("{part}_coverage")) else { return };
        if path.exists() && cover_path.exists() {
            continue;
        }
        let own = |m: &Handle<CharacterMaterial>| {
            SUIT_DRAWN
                .lock()
                .ok()
                .and_then(|d| d.as_ref().and_then(|d| d.get(&m.id()).map(|e| e.0.clone())))
                .or_else(|| characters.get(m).and_then(|c| c.base.base_color_texture.clone()))
        };
        let Some((handle, (w, h, mut px, ..))) = materials
            .iter()
            .zip(slots)
            .filter(|(_, s)| cs::piece_in(s, slots) == Some(want))
            .find_map(|(m, _)| own(m).and_then(|t| source_rgba(images, &t).map(|r| (t, r))))
        else {
            continue;
        };
        if cs::ensure_rider_dir(rider).is_none() {
            return;
        }
        // (written on a thread of its own, once a run: the pictures' compressing froze the menus a tenth of a second)
        static BEGUN: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
        if let Ok(mut b) = BEGUN.lock() {
            if b.contains(&path) {
                continue;
            }
            b.push(path.clone());
        }
        let seen = suit_coverage(&handle, w, h);
        let (rider, part) = (rider.to_string(), part.to_string());
        let write = move || {
            if !cover_path.exists()
                && let Some(seen) = seen
                && let Some(cover) =
                    image::GrayImage::from_raw(w, h, seen.iter().map(|s| if *s { 255 } else { 0 }).collect())
            {
                match cover.save_with_format(&cover_path, image::ImageFormat::Png) {
                    Ok(()) => info!("custom suits: {rider}'s {part} coverage written ({w}x{h})"),
                    Err(e) => warn!("custom suits: {rider}'s {part} coverage not written: {e}"),
                }
            }
            if path.exists() {
                return;
            }
            // (its alpha (where a glowing suit glows) left out: the picture as it looks)
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
            let Some(picture) = image::RgbaImage::from_raw(w, h, px) else { return };
            match picture.save_with_format(&path, image::ImageFormat::Png) {
                Ok(()) => info!("custom suits: {rider}'s {part} template written ({w}x{h})"),
                Err(e) => warn!("custom suits: {rider}'s {part} template not written: {e}"),
            }
        };
        if let Err(e) = std::thread::Builder::new().name("suit template".into()).spawn(write) {
            warn!("custom suits: no thread to write a template: {e}");
        }
    }
}
