use std::path::Path;

use anyhow::{Context, Result};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::{
    App, Assets, Capsule3d, ChildOf, Color, Commands, Component, Cuboid, Handle, Image, IntoScheduleConfigs, Mesh, Mesh3d,
    MeshMaterial3d, Name, Quat, Res, ResMut, Resource, StandardMaterial, Transform, Vec3, Visibility, World, default,
    info, resource_exists, warn,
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
    let diffuse = material.textures.get("diffuseTexture").map_or("no diffuse", String::as_str);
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
    crate::shell::level::scoped::<PendingRider>(app);
    crate::shell::level::scoped::<RiderShading>(app);
    crate::shell::level::scoped::<crate::rider::skin::RiderRig>(app);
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
    let kept = LOADED.lock().ok().and_then(|l| l.iter().find(|(f, v, _)| f == file && *v == version).map(|(_, _, h)| h.clone()));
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

/// The Custom Event Menus mod: the custom boards' folder's template (`_template.png`, a board's own picture, to paint
/// over), written from a rider's board's picture if it isn't there yet.
pub fn write_board_template(characters: &Assets<CharacterMaterial>, images: &Assets<Image>, materials: &[Handle<CharacterMaterial>]) {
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
        (None, F::Rgba8Unorm | F::Rgba8UnormSrgb) => data.get(..(w * h * 4) as usize).map(<[u8]>::to_vec).unwrap_or_default(),
        (None, F::Bgra8Unorm | F::Bgra8UnormSrgb) => data
            .get(..(w * h * 4) as usize)
            .map(|d| d.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect())
            .unwrap_or_default(),
        (None, f) => {
            warn!("custom boards: the template not written (the board's picture is {f:?})");
            return;
        }
    };
    let (Some(picture), Some(dir)) = (image::RgbaImage::from_raw(w, h, rgba), ssx_core::custom_boards::ensure_dir()) else {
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
    if picture.save(dir.join(ssx_core::custom_boards::TEMPLATE)).is_err() {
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
                        nx >= 0 && ny >= 0 && (nx as usize) < wu && (ny as usize) < hu && straps[ny as usize * wu + nx as usize]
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
        Ok(()) => info!("custom boards: the templates written from the white board ({w}x{h}, {} triangles)", tris.len()),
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
