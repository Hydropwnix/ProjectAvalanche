//! A port addition (Enhanced Menus' portraits): a rider photographed from its 3-D model for a portrait in the menus'
//! style (Travis has no drawn portrait of the size the others have). Nothing happens unless `portrait_studio.txt` is
//! put beside the game's data (in the menus): each shot it asks for is taken once, out of sight (as the icon studio's
//! are), and saved in `Portraits` beside it, the background clear; the request is then renamed
//! `portrait_studio.done.txt`. The pictures are made into the portraits outside the game (the background, the drawn
//! look, the frame).
//!
//! The request, a `key = value` a line (`#` starts a comment):
//!
//! ```text
//! rider = travis            # the rider (its portrait's name)
//! size = 704x2048           # the picture (four times the menus' 176 by 512)
//! yaw = 0                   # the camera round the rider (degrees; 0: in front, + to its left)
//! pitch = 4                 # the camera above the rider's look-at point (degrees)
//! fov = 14                  # the camera's field of view (degrees, up and down)
//! look = 1.05               # the height looked at (metres above the feet)
//! distance = 9.5            # the camera's distance (metres)
//! idle = 0                  # the idle's time held (seconds); several (0, 1.5, 3): one picture each, to choose from
//! head_pitch = 0            # the head raised (degrees; + lifts the chin), half of it at the neck
//! head_yaw = 0              # the head turned (degrees; + to the rider's left)
//! jacket = 0                # the suit worn (its jacket's and pants' ids)
//! pants = 0
//! jackets = 0-15            # pictures of each of these jackets (worn with `pants`)
//! pants_list = 0-15         # pictures of each of these pants (worn with `jacket`)
//! hide = goggles, headlamp, snowboard, iceaxe, wingsuit, oxygentank
//! ```

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{Camera, Camera3d, ClearColorConfig, RenderTarget};
use bevy::core_pipeline::tonemapping::DebandDither;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::render::view::Tonemapping;
use ssx_ui::game::fe::equipment::showcase::ShowcaseRider;

use super::icon_studio::{IconStudioCamera, ask, take, target_image, write_frame};
use super::{GameUiRes, Shell, Stage};
use crate::render::lighting::game::GameLightAssets;
use crate::render::objects::foreground::ForegroundMaterial;
use crate::render::objects::material::ObjectMaterial;
use crate::rider::material::CharacterMaterial;
use crate::rider::skin::{self as rider_skin, LoadedRider, RiderRig};

const REQUEST: &str = "portrait_studio.txt";
const DONE: &str = "portrait_studio.done.txt";
const OUT_DIR: &str = "Portraits";
/// A render layer and a place of its own (the icon studio's are 11, +600 on x).
const LAYER: usize = 12;
const AT: Vec3 = Vec3::new(-600.0, 0.0, 0.0);
const KEY: [u8; 3] = [255, 0, 255];
const ORDER: isize = -21;
/// Frames the rider stands posed before the shot (its parts put in the world, its pose taken, its materials ready).
const SETTLE_FRAMES: u32 = 20;
/// The idle's clock (ticks a second), and how far it's run on a frame (the animator takes small steps).
const TICKS_PER_SECOND: f32 = 60.0;
const TICKS_A_FRAME: f32 = 4.0;
/// A shot with nothing in it (the rider not drawn yet): taken again, so many times at most.
const RETRIES: u32 = 6;
/// Read-back tickets of its own (the icon studio's count up from 0).
const TICKETS: u64 = 1 << 40;
const JACKET_TYPE: usize = 12;
const PANTS_TYPE: usize = 13;

#[derive(Clone, Debug)]
struct Shot {
    file: String,
    jacket: i64,
    pants: i64,
    idle: f32,
}

#[derive(Clone, Debug)]
struct Settings {
    rider: String,
    size: UVec2,
    yaw: f32,
    pitch: f32,
    fov: f32,
    look: f32,
    distance: f32,
    head_pitch: f32,
    head_yaw: f32,
    hide: Vec<String>,
}

enum Step {
    Loading(Mutex<Receiver<Result<LoadedRider, String>>>),
    Settling(u32),
    Shooting(u64),
}

struct Current {
    shot: Shot,
    step: Step,
    root: Option<Entity>,
    camera: Option<Entity>,
    rig: Option<RiderRig>,
    image: Handle<Image>,
    /// The idle's ticks run so far (to the shot's), and the shots found empty.
    ran: f32,
    retries: u32,
}

#[derive(Resource, Default)]
pub(super) struct PortraitStudio {
    checked_at: f64,
    settings: Option<Settings>,
    queue: VecDeque<Shot>,
    current: Option<Current>,
    ticket: u64,
    light: Option<GameLightAssets>,
    written: usize,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct PortraitAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    objects: ResMut<'w, Assets<ObjectMaterial>>,
    foreground: ResMut<'w, Assets<ForegroundMaterial>>,
    characters: ResMut<'w, Assets<CharacterMaterial>>,
    bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
}

pub(super) fn register(app: &mut App) {
    app.init_resource::<PortraitStudio>().add_systems(Update, portrait_system);
}

fn app_dir() -> PathBuf {
    ssx_assets::setup::app_dir()
}

/// `0-15`, `0, 3, 7`: the numbers named.
fn numbers(v: &str) -> Vec<i64> {
    let mut out = Vec::new();
    for part in v.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>()) {
                    out.extend(a.min(b)..=a.max(b));
                }
            }
            None => {
                if let Ok(n) = part.parse::<i64>() {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// The request read: its settings and its shots.
fn read_request(text: &str) -> (Settings, Vec<Shot>) {
    let mut s = Settings {
        rider: "travis".into(),
        size: UVec2::new(704, 2048),
        yaw: 0.0,
        pitch: 4.0,
        fov: 14.0,
        look: 1.05,
        distance: 9.5,
        head_pitch: 0.0,
        head_yaw: 0.0,
        hide: ["goggles", "headlamp", "snowboard", "iceaxe", "wingsuit", "oxygentank"].map(String::from).to_vec(),
    };
    let (mut idle, mut jacket, mut pants) = (vec![0.0f32], 0i64, 0i64);
    let (mut jackets, mut pants_list) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        let f = || v.parse::<f32>().ok();
        match k.as_str() {
            "rider" => s.rider = v.to_ascii_lowercase(),
            "size" => {
                if let Some((w, h)) = v.split_once(['x', 'X'])
                    && let (Ok(w), Ok(h)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>())
                {
                    s.size = UVec2::new(w.clamp(16, 4096), h.clamp(16, 4096));
                }
            }
            "yaw" => s.yaw = f().unwrap_or(s.yaw),
            "pitch" => s.pitch = f().unwrap_or(s.pitch),
            "fov" => s.fov = f().unwrap_or(s.fov).clamp(1.0, 120.0),
            "look" => s.look = f().unwrap_or(s.look),
            "distance" => s.distance = f().unwrap_or(s.distance).max(0.1),
            "head_pitch" => s.head_pitch = f().unwrap_or(s.head_pitch),
            "head_yaw" => s.head_yaw = f().unwrap_or(s.head_yaw),
            "idle" => {
                let t: Vec<f32> = v.split(',').filter_map(|t| t.trim().parse::<f32>().ok()).collect();
                if !t.is_empty() {
                    idle = t;
                }
            }
            "jacket" => jacket = v.parse().unwrap_or(jacket),
            "pants" => pants = v.parse().unwrap_or(pants),
            "jackets" => jackets = numbers(v),
            "pants_list" => pants_list = numbers(v),
            "hide" => s.hide = v.split(',').map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty()).collect(),
            _ => {}
        }
    }
    let r = s.rider.clone();
    let mut shots = Vec::new();
    // (several idle times: the poses, to choose from; one: the suits' pictures in it)
    if idle.len() > 1 {
        for &t in &idle {
            shots.push(Shot { file: format!("{r}_pose_{t:.2}.png"), jacket, pants, idle: t });
        }
    } else {
        let t = idle[0];
        shots.push(Shot { file: format!("{r}_j{jacket}_p{pants}.png"), jacket, pants, idle: t });
        for j in jackets {
            if j != jacket {
                shots.push(Shot { file: format!("{r}_j{j}_p{pants}.png"), jacket: j, pants, idle: t });
            }
        }
        for p in pants_list {
            if p != pants {
                shots.push(Shot { file: format!("{r}_j{jacket}_p{p}.png"), jacket, pants: p, idle: t });
            }
        }
    }
    (s, shots)
}

/// The rider dressed for a shot (its jacket and pants by their ids), as the showcase loads it.
fn rider_for(fe: &ssx_ui::game::fe::FrontEnd, s: &Settings, shot: &Shot) -> Option<ShowcaseRider> {
    let career = &fe.career;
    let rider = career
        .riders
        .iter()
        .find(|r| r.portrait.eq_ignore_ascii_case(&s.rider) || r.name.eq_ignore_ascii_case(&s.rider))?;
    let piece = |slot: usize, id: i64| {
        career
            .descriptions
            .iter()
            .filter(|d| d.rider == rider.key && d.slot == slot as i64 && d.id == id)
            .min_by_key(|d| d.excluded)
            .map(|d| (slot, d.key))
    };
    let items: Vec<(usize, u32)> =
        [piece(JACKET_TYPE, shot.jacket), piece(PANTS_TYPE, shot.pants)].into_iter().flatten().collect();
    if items.len() < 2 {
        warn!("portrait studio: {}: jacket {} or pants {} not found", s.rider, shot.jacket, shot.pants);
    }
    Some(ShowcaseRider {
        key: rider.key,
        name: rider.name.clone(),
        portrait: rider.portrait.to_ascii_lowercase(),
        locked: false,
        items,
        lamp: [None, None],
        note: format!("portrait {}", shot.file),
        suit: String::new(),
        glowing: false,
        big_head: false,
        big_hands: false,
        board_glow: None,
        board_texture: None,
        suit_look: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn portrait_system(
    mut st: ResMut<PortraitStudio>,
    shell: Res<Shell>,
    ui: Res<GameUiRes>,
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut assets: PortraitAssets,
    mut transforms: Query<&mut Transform>,
    parts: Query<(Entity, &Name, &ChildOf)>,
) {
    if shell.stage != Stage::Menus {
        if let Some(c) = st.current.take() {
            drop_shot(&mut commands, c, &mut assets);
        }
        return;
    }
    // (a request looked for every few seconds, while none is being worked)
    let now = time.elapsed_secs_f64();
    if st.settings.is_none() && st.current.is_none() && st.queue.is_empty() {
        if now < st.checked_at {
            return;
        }
        st.checked_at = now + 3.0;
        let file = app_dir().join(REQUEST);
        let Ok(text) = std::fs::read_to_string(&file) else { return };
        let (settings, shots) = read_request(&text);
        info!("portrait studio: {}: {} pictures ({settings:?})", file.display(), shots.len());
        let _ = std::fs::rename(&file, app_dir().join(DONE));
        st.settings = Some(settings);
        st.queue = shots.into();
        st.written = 0;
    }
    let Some(settings) = st.settings.clone() else { return };
    let Some(fe) = ui.0.fe.as_ref() else { return };

    // The next shot: its rider loading on a thread of its own.
    if st.current.is_none() {
        let Some(shot) = st.queue.pop_front() else {
            info!("portrait studio: done: {} pictures in {}", st.written, app_dir().join(OUT_DIR).display());
            st.settings = None;
            return;
        };
        let Some(rider) = rider_for(fe, &settings, &shot) else {
            warn!("portrait studio: no rider {:?}", settings.rider);
            st.queue.clear();
            st.settings = None;
            return;
        };
        let big_root = shell.big_root.clone();
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name("portrait".into())
            .spawn(move || drop(tx.send(super::showcase::load(&big_root, &rider))));
        if let Err(e) = spawned {
            warn!("portrait studio: no loader thread: {e}");
            st.settings = None;
            st.queue.clear();
            return;
        }
        let image = assets.images.add(target_image(settings.size.x, settings.size.y));
        st.current = Some(Current {
            shot,
            step: Step::Loading(Mutex::new(rx)),
            root: None,
            camera: None,
            rig: None,
            image,
            ran: 0.0,
            retries: 0,
        });
    }
    let Some(mut cur) = st.current.take() else { return };

    // (posed, and only what's wanted shown, every frame it's in the world)
    let mut running = false;
    if let (Some(rig), Some(root)) = (cur.rig.as_mut(), cur.root) {
        // (the idle run to the shot's time a few ticks a frame, then held; the head turned as asked)
        let want = cur.shot.idle * TICKS_PER_SECOND;
        let dt = (want - cur.ran).clamp(0.0, TICKS_A_FRAME);
        if rider_skin::animate_idle(rig, dt, &mut transforms) {
            cur.ran += dt;
            let (p, y) = (settings.head_pitch.to_radians(), settings.head_yaw.to_radians());
            if p != 0.0 || y != 0.0 {
                let half = Quat::from_rotation_y(y / 2.0) * Quat::from_rotation_x(-p / 2.0);
                rider_skin::turn_joint(rig, &mut transforms, "Neck", half);
                rider_skin::turn_joint(rig, &mut transforms, "Head", half);
            }
        }
        running = cur.ran + 0.01 < want;
        for (e, name, parent) in &parts {
            if parent.parent() != root {
                continue;
            }
            let Some(slot) = name.as_str().strip_prefix("rider ") else { continue };
            let shown = !settings.hide.iter().any(|h| h == slot);
            commands
                .entity(e)
                .insert((RenderLayers::layer(LAYER), if shown { Visibility::Inherited } else { Visibility::Hidden }));
        }
    }

    let step = std::mem::replace(&mut cur.step, Step::Settling(0));
    cur.step = match step {
        Step::Loading(rx) => {
            let got = match rx.lock() {
                Ok(r) => r.try_recv(),
                Err(_) => Err(TryRecvError::Disconnected),
            };
            match got {
                Err(TryRecvError::Empty) => Step::Loading(rx),
                Err(TryRecvError::Disconnected) => {
                    drop_shot(&mut commands, cur, &mut assets);
                    return;
                }
                Ok(Err(e)) => {
                    warn!("portrait studio: {}: the rider not loaded: {e}", cur.shot.file);
                    drop_shot(&mut commands, cur, &mut assets);
                    return;
                }
                Ok(Ok(rider)) => {
                    spawn(&mut st, &mut cur, &settings, rider, &mut commands, &mut assets);
                    Step::Settling(0)
                }
            }
        }
        Step::Settling(_) if running => Step::Settling(0),
        Step::Settling(n) if n < SETTLE_FRAMES => Step::Settling(n + 1),
        Step::Settling(_) => {
            let ticket = TICKETS + st.ticket;
            st.ticket += 1;
            ask(ticket, cur.image.id(), settings.size);
            Step::Shooting(ticket)
        }
        Step::Shooting(ticket) => match take(ticket) {
            None => Step::Shooting(ticket),
            // (nothing drawn yet: taken again a little later)
            Some(pixels) if cur.retries < RETRIES && pixels.chunks_exact(4).all(is_key) => {
                cur.retries += 1;
                Step::Settling(SETTLE_FRAMES / 2)
            }
            Some(pixels) => {
                save(&cur.shot.file, settings.size, pixels);
                st.written += 1;
                drop_shot(&mut commands, cur, &mut assets);
                return;
            }
        },
    };
    st.current = Some(cur);
}

/// The rider put in the world, out of sight, and its camera.
fn spawn(
    st: &mut PortraitStudio,
    cur: &mut Current,
    s: &Settings,
    rider: LoadedRider,
    commands: &mut Commands,
    a: &mut PortraitAssets,
) {
    crate::render::lighting::local::ensure_empty(&mut a.buffers, &mut a.images);
    let light = st.light.get_or_insert_with(|| GameLightAssets::viewer(&mut a.images)).clone();
    let root = commands
        .spawn((
            Name::new(format!("portrait studio {}", cur.shot.file)),
            Transform::from_translation(AT),
            Visibility::default(),
            RenderLayers::layer(LAYER),
        ))
        .id();
    let rig = rider_skin::spawn(
        commands,
        root,
        rider,
        None,
        &mut a.meshes,
        &mut a.images,
        &light,
        &mut a.objects,
        &mut a.foreground,
        &mut a.characters,
        &mut a.bindposes,
    );
    // (no glow: a portrait's suit as it is by day)
    for handle in &rig.character_materials {
        if let Some(mut m) = a.characters.get_mut(handle) {
            m.extension.rider.frame.x = 1.0;
            m.extension.params.glow = Vec4::ZERO;
        }
    }
    write_frame(&mut a.buffers, false);
    let (yaw, pitch) = (s.yaw.to_radians(), s.pitch.to_radians());
    let target = AT + Vec3::Y * s.look;
    let from = target + Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()) * s.distance;
    let camera = commands
        .spawn((
            Name::new("portrait studio camera"),
            Camera3d::default(),
            Camera {
                order: ORDER,
                is_active: true,
                clear_color: ClearColorConfig::Custom(Color::srgb_u8(KEY[0], KEY[1], KEY[2])),
                ..default()
            },
            RenderTarget::Image(cur.image.clone().into()),
            Projection::Perspective(PerspectiveProjection {
                fov: s.fov.to_radians(),
                near: 0.05,
                ..default()
            }),
            Tonemapping::None,
            DebandDither::Disabled,
            Msaa::Off,
            RenderLayers::layer(LAYER),
            Transform::from_translation(from).looking_at(target, Vec3::Y),
            IconStudioCamera,
        ))
        .id();
    cur.root = Some(root);
    cur.camera = Some(camera);
    cur.rig = Some(rig);
}

fn drop_shot(commands: &mut Commands, cur: Current, a: &mut PortraitAssets) {
    if let Some(c) = cur.camera {
        commands.entity(c).despawn();
    }
    if let Some(r) = cur.root {
        commands.entity(r).despawn();
    }
    a.images.remove(&cur.image);
}

fn is_key(p: &[u8]) -> bool {
    p[0] > 240 && p[1] < 16 && p[2] > 240
}

/// The shot saved, its background (the key colour) clear.
fn save(file: &str, size: UVec2, mut pixels: Vec<u8>) {
    for p in pixels.chunks_exact_mut(4) {
        p[3] = if is_key(p) { 0 } else { 255 };
    }
    let dir = app_dir().join(OUT_DIR);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        warn!("portrait studio: {}: {e}", dir.display());
        return;
    }
    let path = dir.join(file);
    match ::image::RgbaImage::from_raw(size.x, size.y, pixels) {
        Some(img) => match img.save(&path) {
            Ok(()) => info!("portrait studio: saved {}", path.display()),
            Err(e) => warn!("portrait studio: {}: {e}", path.display()),
        },
        None => warn!("portrait studio: {file}: the shot's size is off"),
    }
}
