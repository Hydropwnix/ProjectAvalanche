//! The menus' 3-D rider showcase (a port addition for the 3D Rider Select mod: `setRiderShowcase`). On the
//! equipment screen's rider step the highlighted rider stands in 3-D in its card (the `mcSelectedRider` card), in
//! place of its portrait: in its last suit and gear (as its run would dress it), doing the level start's idle. The
//! other cards keep their portraits; the portrait stays until the rider has loaded.
//!
//! The riders load on threads of their own (the menus keep running) as soon as the rider step opens: the
//! highlighted one first, then outwards, all of them, so each is there by the time it's highlighted. They stay
//! loaded while the menus run (a rider whose suit or gear changed loads again), and through a run too, hidden, so
//! they're there at once back in the menus. Anywhere else in the menus they load ahead (out of sight), so they're
//! there when the rider step opens.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bevy::camera::Viewport;
use bevy::core_pipeline::tonemapping::DebandDither;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::{
    Assets, ButtonInput, Camera, Camera3d, ClearColorConfig, Commands, Component, Entity, Gamepad, GamepadButton,
    Image, Mesh, MouseButton, Msaa, Name, PerspectiveProjection, Projection, Quat, Query, Res, ResMut, Resource, Time,
    Transform, UVec2, Vec2, Vec3, Vec4, Visibility, Window, With, default, info, warn,
};
use bevy::render::storage::ShaderBuffer;
use bevy::render::view::Tonemapping;
use bevy::time::Real;
use bevy::window::PrimaryWindow;
use ssx_ui::game::fe::equipment::showcase::{self as sc, ShowcaseRider};

use super::{GameUiRes, Shell, Stage};
use crate::render::lighting::game::GameLightAssets;
use crate::render::objects::foreground::ForegroundMaterial;
use crate::render::objects::material::ObjectMaterial;
use crate::render::uploads::LevelUploads;
use crate::rider::material::CharacterMaterial;
use crate::rider::skin::{self as rider_skin, LoadedRider, RiderRig};

/// At most this many riders let go are kept (to take back at once).
const KEPT_RIDERS: usize = 12;
/// At most this many riders load at once.
const LOADING_AT_ONCE: usize = 3;
/// A rider loaded ahead: at most this much of its pictures (about 10 MiB) goes to the GPU a frame, so the menus stay
/// smooth; one that's wanted now has them all at once.
const UPLOAD_BYTES_PER_FRAME: usize = 1 << 20;
/// How fast the rider's view moves to a new place (per second: the fraction of the way left goes as 1 - e^-rate·t).
const VIEW_MOVE_RATE: f32 = 9.0;
/// Elsewhere in the menus, the riders to load ahead are worked out again this often (seconds).
const PREFETCH_EVERY_SECS: f64 = 2.0;
/// The menus' first seconds (the game starting, the main menu fading in): no riders loaded ahead yet, so the start
/// stays smooth.
const MENUS_SETTLE_SECS: f64 = 6.0;

/// Riders put in the world in the latest frame (for the hitch log: a rider's meshes and pictures go to the GPU then).
pub(super) static SPAWNED_LAST_FRAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// A rider's origin is its riding height (about its waist): raised so its feet stand on the card's floor.
const LIFT: f32 = 0.95;
/// The animations count time in the game's ticks (60 a second).
const TICKS_PER_SECOND: f32 = 60.0;
/// The riders' frame values (what a run sets every step): ambient occlusion standing in the open, glowing apparel
/// fully lit.
const FRAME_AO: f32 = 0.6;
const FRAME_GLOW: f32 = 1.0;
/// The camera: where it looks (the rider's middle), how far away, its field of view (the card's height takes in the
/// rider and its board).
const LOOK_AT: Vec3 = Vec3::new(-0.12, 0.98, 0.0);
const DISTANCE: f32 = 3.7;
/// A suit's big-head / big-hands perk: the head's or the hands' size (the game's big-head scale).
const BIG_PART_SCALE: f32 = 2.0;
/// Turning the rider: the right stick's rate at full tilt, a mouse drag's per pixel (after a few pixels' slop, so
/// a click stays a click), and how far it tips towards or away from the camera.
const STICK_RADIANS_PER_SECOND: f32 = 3.0;
const STICK_DEAD_ZONE: f32 = 0.2;
/// The right stick (RB not held) on the gear steps scrolls the list all shown: past this much tilt, a row at once,
/// then (held) another after the first wait, and after the next, faster the further it's tilted.
const LIST_STICK: f32 = 0.5;
const LIST_FIRST_WAIT: f32 = 0.32;
const LIST_NEXT_WAIT: f32 = 0.12;
const DRAG_RADIANS_PER_PIXEL: f32 = 0.01;
const DRAG_SLOP: f32 = 4.0;
const MAX_TILT: f32 = 1.5;
/// Zoom: the camera's distance changes this much a wheel notch, and a second at a full trigger; its limits (a
/// fraction of the default distance). Pan: metres a mouse pixel and a second of full stick (at the default zoom),
/// and how far from the rider it may go.
const ZOOM_PER_NOTCH: f32 = 1.12;
const ZOOM_PER_SECOND: f32 = 2.5;
const MIN_ZOOM: f32 = 0.3;
const MAX_ZOOM: f32 = 1.6;
const DRAG_PAN_PER_PIXEL: f32 = 0.004;
const STICK_PAN_PER_SECOND: f32 = 1.2;
const MAX_PAN: f32 = 1.2;
const FOV: f32 = 0.62;
/// The camera's order: over the menus (0), under the level's HUD (10).
const ORDER: isize = 5;

#[derive(Component)]
pub(super) struct ShowcaseCamera;

#[derive(Component)]
pub(super) struct ShowcaseRoot;

pub(super) type Loaded = Result<LoadedRider, String>;

enum Slot {
    Empty,
    Loading(Mutex<Receiver<Loaded>>),
    /// Loaded, its pictures going to the GPU a few a frame (`UPLOAD_BYTES_PER_FRAME`).
    Uploading(Box<(LoadedRider, LevelUploads)>),
    Ready(Box<Shown>),
    Failed,
}

struct Shown {
    root: Entity,
    rig: RiderRig,
}

#[derive(Resource, Default)]
pub(super) struct ShowcaseState {
    /// Frames left of its camera's first showing (a pixel of it, as the game starts).
    warming: u32,
    keys: Vec<u32>,
    riders: Vec<ShowcaseRider>,
    slots: Vec<Slot>,
    camera: Option<Entity>,
    light: Option<GameLightAssets>,
    /// The riders' frame values written since the showcase opened (a run in between writes its own).
    frame_written: bool,
    /// The rider step was showing last frame.
    was_active: bool,
    /// Elsewhere in the menus: when the riders the rider step will show were last worked out (to load them ahead).
    prefetched_at: Option<f64>,
    /// When the menus were first up (the riders aren't loaded ahead in their first seconds).
    menus_since: Option<f64>,
    /// In a run: the riders kept loaded but hidden (so they're there at once back in the menus).
    parked: bool,
    /// The rider's view on the screen as drawn (fractions of the window): moving to where the menus have it.
    view: Option<[f32; 4]>,
    /// The view's long move under way (where from, how long it's been going).
    view_move: Option<([f32; 4], f32)>,
    /// On the gear steps: the chosen rider as dressed, and when that was worked out.
    chosen: Option<ShowcaseRider>,
    chosen_at: f64,
    /// The player's view of the highlighted rider: turned (about up, then across, radians), zoomed (the camera's
    /// distance, a fraction of its own) and panned (metres across and up); and which rider that is. A newly
    /// highlighted rider, and the rider step opened again, start at the default view.
    spin: Vec2,
    zoom: f32,
    pan: Vec2,
    spin_for: Option<usize>,
    /// A mouse drag on the rider: the left button turns it, the right pans.
    dragging: Option<MouseButton>,
    drag_moved: f32,
    /// Whether the view was the gear steps' (the player turns the rider only there; it starts at the default view
    /// each time they open, and back on the rider step).
    in_gear: bool,
    /// The rider the player's view is of (its key: the same rider in another suit keeps the view).
    spin_key: Option<u32>,
    /// The right stick (RB not held) scrolling the gear list: till its next row (seconds); held past its first.
    list_wait: f32,
    list_held: bool,
    /// On the gear steps: the hovered suit the chosen rider was last dressed in (None: as equipped), and the rider
    /// shown (while one in another suit loads, the last one stays).
    chosen_preview: Option<(usize, usize, (u32, u8))>,
    gear_shown: Option<usize>,
    /// The gear list's suits or boards on the chosen rider, loaded ahead (their riders' places, the hovered one's
    /// first), and what they were worked out for.
    previews: Vec<usize>,
    previews_key: String,
    /// Riders let go (another event's loadout, say), kept a while (the latest few): taken back at once when wanted
    /// again, and shown in place of the same rider in other gear till that one has loaded (the model, not the
    /// portrait, meanwhile).
    stale: Vec<(ShowcaseRider, Box<Shown>)>,
    /// How many of `riders` are the list's (those after: the chosen rider in other kinds of event's loadouts, loaded
    /// ahead).
    list_len: usize,
    /// The snow the shown rider stands on.
    ground: Option<Entity>,
    /// Coming onto the rider step with the highlighted rider not loaded yet (a fresh start: its card's model loads
    /// as the screen comes in): it waits to be shown till the screen has come in (its card still for a few frames),
    /// not shown for a moment as the cards slide in (SETTLE_MOST_SECS at most). The card's place last frame, and for
    /// how many frames it's been there.
    settling: bool,
    settle_since: f64,
    settle_at: Option<[f32; 4]>,
    settle_frames: u32,
}

/// Coming onto the rider step with its rider still loading: its card this many frames in one place before the rider
/// shows in it (the screen's cards come in moving).
const SETTLE_FRAMES: u32 = 8;
const SETTLE_MOST_SECS: f64 = 1.5;

#[derive(SystemParam)]
pub(super) struct ShowcaseAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    objects: ResMut<'w, Assets<ObjectMaterial>>,
    foreground: ResMut<'w, Assets<ForegroundMaterial>>,
    characters: ResMut<'w, Assets<CharacterMaterial>>,
    bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    standard: ResMut<'w, Assets<bevy::prelude::StandardMaterial>>,
}

impl ShowcaseState {
    fn clear(&mut self, commands: &mut Commands) {
        for slot in self.slots.drain(..) {
            if let Slot::Ready(s) = slot {
                commands.entity(s.root).despawn();
            }
        }
        for (_, s) in self.stale.drain(..) {
            commands.entity(s.root).despawn();
        }
        self.list_len = 0;
        if let Some(c) = self.camera.take() {
            commands.entity(c).despawn();
        }
        if let Some(g) = self.ground.take() {
            commands.entity(g).despawn();
        }
        self.keys.clear();
        self.riders.clear();
        self.frame_written = false;
        self.was_active = false;
        self.prefetched_at = None;
        self.parked = false;
        self.chosen = None;
        self.view = None;
    }

    /// In a run (or on its way): the riders kept, hidden, so the rider step has them at once afterwards (they'd take a
    /// moment each to load again).
    fn park(&mut self, commands: &mut Commands, cameras: &mut Query<&mut Camera>) {
        self.hide(cameras);
        self.frame_written = false;
        if self.parked {
            return;
        }
        self.parked = true;
        for root in self.roots() {
            commands.entity(root).insert(Visibility::Hidden);
        }
    }

    /// Back in the menus: the riders kept through a run shown again (they're still out of sight till highlighted),
    /// and the riders to show worked out again at once (a rider's gear may have changed).
    fn unpark(&mut self, commands: &mut Commands) {
        if !self.parked {
            return;
        }
        self.parked = false;
        self.prefetched_at = None;
        for root in self.roots() {
            commands.entity(root).insert(Visibility::Inherited);
        }
    }

    /// Lets go of the riders whose root is no longer in the world.
    fn forget_gone(&mut self, alive: impl Fn(Entity) -> bool) {
        for slot in &mut self.slots {
            if matches!(slot, Slot::Ready(s) if !alive(s.root)) {
                *slot = Slot::Empty;
            }
        }
        self.stale.retain(|(_, s)| alive(s.root));
    }

    fn roots(&self) -> Vec<Entity> {
        let ready = self.slots.iter().filter_map(|s| if let Slot::Ready(s) = s { Some(s.root) } else { None });
        ready.chain(self.stale.iter().map(|(_, s)| s.root)).collect()
    }

    /// Off screen: the camera off and the portrait back; the riders kept (for the next time).
    fn hide(&mut self, cameras: &mut Query<&mut Camera>) {
        if let Some(c) = self.camera
            && let Ok(mut cam) = cameras.get_mut(c)
        {
            cam.is_active = false;
        }
        self.frame_written = false;
        self.was_active = false;
        self.view = None;
    }

    /// The list's riders (and `extras` after them, loaded ahead), keeping those loaded already whose suit and gear are
    /// the same (or kept from before).
    fn take_riders(&mut self, mut riders: Vec<ShowcaseRider>, extras: Vec<ShowcaseRider>, commands: &mut Commands) {
        self.list_len = riders.len();
        for e in extras {
            if !riders.contains(&e) {
                riders.push(e);
            }
        }
        let mut old: Vec<(ShowcaseRider, Slot)> =
            std::mem::take(&mut self.riders).into_iter().zip(std::mem::take(&mut self.slots)).collect();
        let mut slots = Vec::with_capacity(riders.len());
        for r in &riders {
            let slot = match old.iter().position(|(o, s)| o == r && !matches!(s, Slot::Failed)) {
                Some(at) => old.swap_remove(at).1,
                None => match self.stale.iter().position(|(o, _)| o == r) {
                    Some(at) => Slot::Ready(self.stale.remove(at).1),
                    None => Slot::Empty,
                },
            };
            slots.push(slot);
        }
        for (r, slot) in old {
            if let Slot::Ready(s) = slot {
                self.stale.push((r, s));
            }
        }
        // (the latest few kept)
        while self.stale.len() > KEPT_RIDERS {
            let (_, s) = self.stale.remove(0);
            commands.entity(s.root).despawn();
        }
        self.riders = riders;
        self.slots = slots;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn showcase_system(
    mut state: ResMut<ShowcaseState>,
    shell: Res<Shell>,
    mut ui: ResMut<GameUiRes>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut commands: Commands,
    mut assets: ShowcaseAssets,
    mut transforms: Query<&mut Transform>,
    mut cameras: Query<&mut Camera>,
    (mouse, motion, scroll, pads): (
        Res<ButtonInput<MouseButton>>,
        Res<AccumulatedMouseMotion>,
        Res<AccumulatedMouseScroll>,
        Query<&Gamepad>,
    ),
    level: Option<Res<crate::shell::level::LevelScope>>,
) {
    let _lag = ssx_core::lag::part(|| "showcase");
    // (riders no longer in the world are let go, to be loaded again: a level's teardown takes whatever was spawned
    // while it was in the world)
    state.forget_gone(|e| transforms.contains(e));
    // (back in the menus from a run, the level stays in the world a few frames more: no rider is spawned till it has
    // gone, or the level's teardown would take it with the level's own)
    let menus = ssx_core::rider_showcase::enabled() && shell.stage == Stage::Menus && level.is_none();
    // (the Custom Event Menus mod: the retro riders given a suit and a board of their own to start in, once)
    static RETRO_GIVEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if menus
        && !RETRO_GIVEN.load(std::sync::atomic::Ordering::Relaxed)
        && let Some(fe) = ui.0.fe.as_mut()
    {
        RETRO_GIVEN.store(true, std::sync::atomic::Ordering::Relaxed);
        for line in fe.profile.give_retro_defaults(&fe.career) {
            info!("{line}");
        }
        // (the mods given once to Mac to test their icons: each at its design's rarity)
        if let Some(mac) = fe.career.riders.iter().find(|r| r.name.eq_ignore_ascii_case("mac")).map(|r| r.key) {
            for line in fe.profile.fix_test_items(&fe.career, mac, 3) {
                info!("{line}");
            }
            // (a one-time test: Mac's geotags replaced by one of each look, at level 15)
            for line in fe.profile.reset_test_geotags(&fe.career, mac, "hd_icons_test_geotags_15") {
                info!("{line}");
            }
            // (a one-time test: two of every mod, legendary, for Mac)
            for line in fe.profile.give_legendary_mods(&fe.career, mac, 2, "test_legendary_mods_x2") {
                info!("{line}");
            }
        }
    }
    // (the camera made as the game starts, a pixel of it drawn for a few frames: the graphics card's program it draws
    // through is made the first time it's shown, the frame waiting for it, and that froze the equipment screen as it
    // opened)
    if menus && state.camera.is_none() {
        let c = spawn_camera(&mut commands);
        commands.entity(c).insert(Camera {
            order: ORDER,
            clear_color: ClearColorConfig::None,
            viewport: Some(Viewport { physical_size: UVec2::ONE, ..default() }),
            ..default()
        });
        state.camera = Some(c);
        state.warming = 4;
    } else if state.warming > 0 {
        state.warming -= 1;
        if state.warming == 0 && !state.was_active {
            state.hide(&mut cameras);
        }
    }
    // (past the rider step, on the gear steps: the chosen rider in a view of its own)
    let gear = menus && ui.fe.as_ref().is_some_and(sc::gear_view);
    let rider_step = menus && ui.fe.as_ref().is_some_and(sc::active);
    // (on the equipment screen between its steps (the rider chosen, or the way back): the rider stays in view, moving
    // between its card's place and its gear view's)
    let between = menus
        && !gear
        && !rider_step
        && state.was_active
        && state.spin_for.is_some()
        && ui.fe.as_ref().is_some_and(|fe| fe.screen == ssx_ui::game::fe::screens::id::EQUIPMENT);
    ssx_core::rider_showcase::set_gear_view(gear || between);
    // (a movie playing over the menus, the pre-launch stinger on the equipment screen say: the rider out of sight, its
    // camera drawn over the movie's otherwise)
    let movie = shell.movie.is_some();
    let active = (gear || rider_step || between) && !movie;
    if !active {
        // (the snow the rider stood on out of sight too: it's in the world's own view, and left showing it stood in a
        // run at the world's middle (Garibaldi's first drop) as a white drum)
        if let Some(g) = state.ground {
            commands.entity(g).insert(Visibility::Hidden);
        }
        ssx_core::rider_showcase::set_portrait_hidden(false);
        ssx_core::rider_showcase::set_highlight_portrait("");
        ssx_core::rider_showcase::set_list_order(Vec::new());
        let on = ssx_core::rider_showcase::enabled();
        if !on && (state.camera.is_some() || !state.slots.is_empty()) {
            info!("showcase: off (the riders let go)");
            state.clear(&mut commands);
        } else if on && !menus {
            // (in a run: the riders kept, hidden, for the rider step afterwards)
            if !state.parked && !state.slots.is_empty() {
                info!("showcase: the riders kept through the run (hidden)");
            }
            state.park(&mut commands, &mut cameras);
        } else if state.was_active {
            state.hide(&mut cameras);
            // (just out of the rider and gear steps (a launch, often): the riders worked out again a moment later,
            // not while the level starts loading)
            state.prefetched_at = Some(time.elapsed_secs_f64());
        }
        if menus {
            state.unpark(&mut commands);
        }
        // Elsewhere in the menus: the rider step's riders loaded ahead, out of sight (worked out again now and
        // then: the profile, a rider's gear may change meanwhile; those already loaded and the same are kept).
        let g = &mut ui.0;
        let now = time.elapsed_secs_f64();
        let settled = menus && now - *state.menus_since.get_or_insert(now) >= MENUS_SETTLE_SECS;
        // (not on the loading screen either: the level loads then, and the riders wait till the run's over)
        if settled
            && let Some(fe) = g.fe.as_ref()
            && fe.screen != ssx_ui::game::fe::screens::id::LOADING
        {
            if state.prefetched_at.is_none_or(|t| now - t >= PREFETCH_EVERY_SECS) {
                state.prefetched_at = Some(now);
                let riders = sc::prefetch(fe, &mut g.loc);
                // (and the rider last played in each other kind of event's loadout)
                let extras = sc::variants(fe, &mut g.loc, sc::last_played(fe), &riders);
                let all: Vec<ShowcaseRider> = riders.iter().chain(&extras).cloned().collect();
                if !riders.is_empty() && all != state.riders {
                    info!(
                        "showcase: {} riders loading ahead ({} in other events' loadouts)",
                        riders.len(),
                        extras.len()
                    );
                    state.keys.clear();
                    state.take_riders(riders, extras, &mut commands);
                }
            }
            let highlighted = 0;
            load_and_spawn(&mut state, &shell, &mut commands, &mut assets, highlighted, false, None, true);
        }
        return;
    }
    let dt = time.delta_secs().min(0.1);

    // The list's riders (built again when the list changes: another drop, a rider bought).
    let g = &mut ui.0;
    let Some(fe) = g.fe.as_ref() else { return };
    let gear_rider = if between {
        state.spin_for
    } else if gear {
        // (the chosen rider as now dressed, worked out a few times a second: it's dressed anew as gear is equipped)
        let now = time.elapsed_secs_f64();
        // (a hovered suit: the rider in it at once)
        let preview = fe.equipment.preview;
        if state.chosen.is_none() || now - state.chosen_at >= 0.25 || state.chosen_preview != preview {
            state.chosen_at = now;
            state.chosen_preview = preview;
            state.chosen = sc::chosen(fe, &mut g.loc);
        }
        // (the list's suits or boards on the rider, loaded ahead; those no longer near let go)
        let key = sc::previews_key(fe);
        if key != state.previews_key {
            state.previews_key = key;
            let riders = sc::previews(fe, &mut g.loc);
            let mut at = Vec::with_capacity(riders.len());
            for r in riders {
                let i = match state.riders.iter().position(|x| *x == r) {
                    Some(i) => i,
                    None => {
                        state.riders.push(r);
                        state.slots.push(Slot::Empty);
                        state.riders.len() - 1
                    }
                };
                at.push(i);
            }
            let keep: Vec<usize> = state.gear_shown.into_iter().collect();
            let chosen = state.chosen.clone();
            for old in std::mem::take(&mut state.previews) {
                if at.contains(&old) || keep.contains(&old) || chosen.as_ref() == state.riders.get(old) {
                    continue;
                }
                if let Some(slot) = state.slots.get_mut(old)
                    && let Slot::Ready(s) = std::mem::replace(slot, Slot::Empty)
                {
                    commands.entity(s.root).despawn();
                } else if let Some(slot) = state.slots.get_mut(old)
                    && matches!(slot, Slot::Loading(_) | Slot::Uploading(_))
                {
                    *slot = Slot::Empty;
                }
            }
            state.previews = at;
        }
        let Some(c) = state.chosen.clone() else { return };
        // (back on the rider step its list is worked out again)
        state.keys.clear();
        Some(match state.riders.iter().position(|r| *r == c) {
            Some(i) => i,
            None => {
                state.riders.push(c);
                state.slots.push(Slot::Empty);
                state.riders.len() - 1
            }
        })
    } else {
        state.chosen = None;
        state.previews.clear();
        state.previews_key.clear();
        None
    };
    // (the gear steps themselves, not on the way between)
    let gear_steps = gear;
    let gear = gear || between;
    let keys = sc::keys(fe);
    let highlighted = sc::highlighted(&fe.equipment);
    // (each time the step opens, or its list changes: what each rider wears may have changed meanwhile)
    if gear_rider.is_none() && (keys != state.keys || !state.was_active) {
        let Some(show) = sc::showcase(fe, &mut g.loc) else { return };
        // (and the chosen rider in each other kind of event's loadout, loaded ahead)
        let extras = sc::variants(fe, &mut g.loc, sc::chosen_rider(fe), &show.riders);
        info!(
            "showcase: {} riders, {} highlighted ({} in other events' loadouts)",
            show.riders.len(),
            show.highlighted,
            extras.len()
        );
        state.keys = keys;
        state.take_riders(show.riders, extras, &mut commands);
    }
    let entering = !state.was_active;
    state.was_active = true;
    let n = state.riders.len();
    if n == 0 {
        return;
    }
    let highlighted = gear_rider.unwrap_or(highlighted).min(n - 1);
    // (the list's menu moves its highlight as the button's pressed, the game a step later: the menu's rider shown till
    // the game has it too)
    let highlighted = match ssx_ui::render::rider_list_early().filter(|_| !gear) {
        Some(r) if state.riders[highlighted].portrait == r => {
            ssx_ui::render::clear_rider_list_early();
            highlighted
        }
        Some(r) => state.riders.iter().position(|x| x.portrait == r).unwrap_or(highlighted),
        None => highlighted,
    };
    // (on the gear steps, the rider in another suit loading: the one shown stays till it's ready)
    let wanted = highlighted;
    let highlighted = if gear {
        let ready = |i: usize| matches!(state.slots.get(i), Some(Slot::Ready(_)));
        let (wanted_ready, shown) = (ready(wanted), state.gear_shown.filter(|&i| i < n && ready(i)));
        if wanted_ready {
            state.gear_shown = Some(wanted);
            wanted
        } else {
            shown.filter(|&i| state.riders[i].key == state.riders[wanted].key).unwrap_or(wanted)
        }
    } else {
        state.gear_shown = None;
        wanted
    };
    // (the Custom Event Menus mod: a board's glow being picked in the shop shown on it as it's picked; else its own)
    if gear
        && let Some(Slot::Ready(s)) = state.slots.get(highlighted)
        && let Some(r) = state.riders.get(highlighted)
    {
        let glow = ssx_core::board_glow::preview().or(r.board_glow);
        crate::rider::visual::set_board_glow_menu(&mut assets.characters, &s.rig.character_materials, glow);
        // (and a suit being made in the shop shown in its look as it's picked; else its own)
        let look = ssx_core::custom_suits::preview().or_else(|| r.suit_look.clone());
        crate::rider::visual::set_suit_look(
            &mut assets.characters,
            &mut assets.images,
            &s.rig.character_materials,
            &s.rig.character_slots,
            look.as_ref(),
        );
        // (a custom suit shown (the shop's): its pieces' colours told to the shop, for its rows)
        if let Some(l) = look.as_ref() {
            let regions = crate::rider::visual::suit_regions(
                &assets.characters,
                &assets.images,
                &s.rig.character_materials,
                &s.rig.character_slots,
                l.picture.as_deref(),
            );
            ssx_core::custom_suits::set_regions(&r.name, regions);
        }
    }

    // The camera, drawing over the cards' band.
    if state.camera.is_none() {
        state.camera = Some(spawn_camera(&mut commands));
    }
    // In the highlighted card's portrait (where the menus drew it last), when the rider there is ready.
    // (on the gear steps the menus draw the chosen rider's view where its card was: no list to lay out)
    // (the gear steps themselves (no list shown there): the chosen rider's card kept as the highlighted one, its
    // portrait hidden, so the first frame back on the rider step (drawn before this runs again) draws its card with
    // the rider's view in it, not its portrait for a moment)
    if gear_steps {
        ssx_core::rider_showcase::set_highlight_portrait(&state.riders[highlighted].portrait);
        ssx_core::rider_showcase::set_list_order(Vec::new());
    } else if gear {
        ssx_core::rider_showcase::set_highlight_portrait("");
        ssx_core::rider_showcase::set_list_order(Vec::new());
    } else {
        ssx_core::rider_showcase::set_highlight_portrait(&state.riders[highlighted].portrait);
        let list = state.list_len.min(state.riders.len());
        ssx_core::rider_showcase::set_list_order(state.riders[..list].iter().map(|r| r.portrait.clone()).collect());
    }
    // (the highlighted rider not loaded in its new gear yet: the same rider in its old gear shown meanwhile)
    let mut ready = matches!(state.slots.get(highlighted), Some(Slot::Ready(_)));
    let slot = ssx_core::rider_showcase::slot();
    // (coming onto the rider step with the rider still loading (a fresh start): not shown till the screen has come
    // in, its card still a few frames; on the gear steps, or once shown, as it is)
    let now = time.elapsed_secs_f64();
    if entering {
        state.settling = !ready && !gear;
        state.settle_since = now;
        state.settle_at = None;
        state.settle_frames = 0;
    }
    if state.settling {
        let still = matches!((state.settle_at, slot), (Some(a), Some(b))
            if a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.0005));
        state.settle_frames = if still { state.settle_frames + 1 } else { 0 };
        state.settle_at = slot;
        let waited = now - state.settle_since >= SETTLE_MOST_SECS;
        if gear || (ready && (state.settle_frames >= SETTLE_FRAMES || waited)) {
            state.settling = false;
        } else {
            ready = false;
        }
    }
    // (only once a rider's been shown since the screen came up: coming onto it, a rider in gear it no longer has
    // (loaded ahead, or kept from before) is never shown, not even for a moment; the card empty till it's loaded)
    let stale_at = if ready || state.view.is_none() || state.settling {
        None
    } else {
        state.stale.iter().rposition(|(r, _)| r.key == state.riders[highlighted].key)
    };
    ready |= stale_at.is_some();
    // (the highlighted card's portrait never shown: the card shows the rider in 3-D only, empty for the moment its
    // model takes to load (back from a run, say))
    ssx_core::rider_showcase::set_portrait_hidden(!gear || gear_steps);
    if let (Some(c), Ok(w)) = (state.camera, windows.single())
        && let Ok(mut cam) = cameras.get_mut(c)
    {
        let (ww, wh) = (w.physical_width().max(1) as f32, w.physical_height().max(1) as f32);
        // (the view moves smoothly to where the menus have it now: from the list's card to the gear view's place and
        // back; between the steps, where the menus have no place for it, it stays where it was)
        let target = slot.filter(|_| ready);
        // (the Custom Event Menus mod: an equipment screen with no rider step (a World Tour event's) just opened: the
        // view put straight in its place, not moved there from where it was last (no card to grow out of))
        static LAST_TARGET: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let fresh = LAST_TARGET.lock().ok().is_some_and(|mut l| {
            let fresh = l.is_none_or(|t| t.elapsed().as_secs_f32() > 0.3);
            if target.is_some() {
                *l = Some(std::time::Instant::now());
            }
            fresh
        });
        if target.is_some() && fresh && ssx_core::rider_showcase::no_rider_step() {
            state.view = None;
            state.view_move = None;
        }
        state.view = match (state.view, target) {
            (Some(v), Some(t)) => {
                let mut mv = state.view_move;
                let n = ssx_core::rider_showcase::view_step(v, t, dt, 0.03, VIEW_MOVE_RATE, &mut mv);
                state.view_move = mv;
                Some(if mv.is_none() && n.iter().zip(&t).all(|(a, b)| (a - b).abs() < 0.0005) { t } else { n })
            }
            (None, Some(t)) => Some(t),
            // (no place for it this frame (between the steps, or the list not laid out yet on the way back): it stays)
            (Some(v), None) if ready => Some(v),
            _ => None,
        };
        if state.view.is_none() {
            state.view_move = None;
        }
        ssx_core::rider_showcase::set_view_arrived(target.is_some() && state.view == target);
        let full = state.view.and_then(|[x0, y0, x1, y1]| {
            let (px, py) = ((x0.clamp(0.0, 1.0) * ww) as u32, (y0.clamp(0.0, 1.0) * wh) as u32);
            let (qx, qy) = ((x1.clamp(0.0, 1.0) * ww) as u32, (y1.clamp(0.0, 1.0) * wh) as u32);
            (qx > px + 1 && qy > py + 1).then_some((px, py, qx, qy))
        });
        // (only the part within the frame round it drawn (the highlighted card's inner frame on the rider step, the
        // view's frame on the gear steps and on the way between them): the view cut to it, the camera's picture cut
        // the same (the rider where it would be, not squeezed in))
        let clip = ssx_core::rider_showcase::clip();
        let cut = full.zip(clip).and_then(|((px, py, qx, qy), [c0, d0, c1, d1])| {
            let (cx, cy) = (((c0 * ww).max(0.0) as u32).max(px), ((d0 * wh).max(0.0) as u32).max(py));
            let (ex, ey) = (((c1 * ww).max(0.0) as u32).min(qx), ((d1 * wh).max(0.0) as u32).min(qy));
            (ex > cx + 1 && ey > cy + 1 && (cx, cy, ex, ey) != (px, py, qx, qy)).then_some((cx, cy, ex, ey))
        });
        let want = full.map(|(px, py, qx, qy)| {
            let (vx, vy, wx, wy) = cut.unwrap_or((px, py, qx, qy));
            Viewport { physical_position: UVec2::new(vx, vy), physical_size: UVec2::new(wx - vx, wy - vy), ..default() }
        });
        let sub = full.zip(cut).map(|((px, py, qx, qy), (vx, vy, wx, wy))| bevy::camera::SubCameraView {
            full_size: UVec2::new(qx - px, qy - py),
            offset: Vec2::new((vx - px) as f32, (vy - py) as f32),
            size: UVec2::new(wx - vx, wy - vy),
        });
        let key = |v: &Option<bevy::camera::SubCameraView>| v.as_ref().map(|s| (s.full_size, s.offset, s.size));
        if key(&cam.sub_camera_view) != key(&sub) {
            cam.sub_camera_view = sub;
        }
        cam.is_active = want.is_some();
        if let Some(want) = want
            && cam
                .viewport
                .as_ref()
                .is_none_or(|v| v.physical_position != want.physical_position || v.physical_size != want.physical_size)
        {
            cam.viewport = Some(want);
        }
    }

    // (on the gear steps only the rider shown and the list's previews load (the hovered one first): the rider
    // step's others wait)
    let only: Option<Vec<usize>> =
        gear.then(|| std::iter::once(wanted).chain(state.previews.iter().copied()).collect());
    load_and_spawn(&mut state, &shell, &mut commands, &mut assets, wanted, entering, only.as_deref(), false);

    // The riders' frame values (a run writes them each step; none runs here).
    if !state.frame_written
        && let Some(mut buffer) = assets.buffers.get_mut(&crate::rider::material::RIDER_FRAME)
    {
        // (dynamic, the shadow point, the hologlitch: 48 bytes, as v0.4.2's shader reads them)
        let floats = [FRAME_AO, FRAME_GLOW, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        buffer.clear();
        buffer.extend_from_slice(&bytes);
        state.frame_written = true;
    }

    // The player's view: the right stick with RB held turns the rider (with LB held too, it pans), the triggers zoom;
    // with the mouse, on the rider: a left drag turns it, a right drag pans, the wheel zooms. (The right stick without
    // RB scrolls the gear list.)
    let key = state.riders[highlighted].key;
    if state.spin_key != Some(key) || entering || state.in_gear != gear {
        state.spin = Vec2::ZERO;
        state.zoom = 1.0;
        state.pan = Vec2::ZERO;
        state.dragging = None;
    }
    state.spin_key = Some(key);
    state.spin_for = Some(highlighted);
    state.in_gear = gear;
    // (the rider step's rider stays as it stands: turned, panned and zoomed on the gear steps only)
    let controls = gear;
    let over = windows.single().ok().and_then(|w| {
        let c = w.cursor_position()?;
        (w.width() > 0.0 && w.height() > 0.0).then(|| (c.x / w.width(), c.y / w.height()))
    });
    let on_model = over.is_some_and(|(x, y)| ssx_core::rider_showcase::over_model(x, y));
    if mouse.get_just_pressed().next().is_some() {
        ssx_core::pad_style::set_in_use(false);
    }
    for b in [MouseButton::Left, MouseButton::Right] {
        if controls && mouse.just_pressed(b) && on_model && state.dragging.is_none() {
            state.dragging = Some(b);
            state.drag_moved = 0.0;
            ssx_core::rider_showcase::set_dragged(false);
        }
    }
    // (the rider step: no turning there, so a press is never a drag (one left over from turning the rider on the gear
    // steps would keep a click on the highlighted card's top, over its rider, from picking it))
    if !controls && (mouse.just_pressed(MouseButton::Left) || mouse.just_pressed(MouseButton::Right)) {
        ssx_core::rider_showcase::set_dragged(false);
    }
    if state.dragging.is_some_and(|b| !mouse.pressed(b)) {
        state.dragging = None;
    }
    if let Some(b) = state.dragging
        && motion.delta != Vec2::ZERO
    {
        state.drag_moved += motion.delta.length();
        if state.drag_moved > DRAG_SLOP {
            ssx_core::rider_showcase::set_dragged(true);
            if b == MouseButton::Left {
                state.spin += motion.delta * DRAG_RADIANS_PER_PIXEL;
            } else {
                let metres = DRAG_PAN_PER_PIXEL * state.zoom;
                state.pan += Vec2::new(-motion.delta.x, motion.delta.y) * metres;
            }
        }
    }
    if controls && on_model && scroll.delta.y != 0.0 {
        let notches = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        state.zoom *= ZOOM_PER_NOTCH.powf(-notches);
    }
    let pad =
        |f: &dyn Fn(&Gamepad) -> f32| pads.iter().map(f).fold(0.0f32, |a, v| if v.abs() > a.abs() { v } else { a });
    let stick =
        pads.iter().map(|p| p.right_stick()).fold(Vec2::ZERO, |a, s| if s.length() > a.length() { s } else { a });
    let panning = pads.iter().any(|p| p.pressed(GamepadButton::LeftTrigger));
    // (the stick turns the model every way, RB held or not (the d-pad moves through the list): the stick no longer
    // scrolls it)
    let holding = true;
    if controls && !holding && stick.y.abs() > LIST_STICK && stick.y.abs() > stick.x.abs() {
        state.list_wait -= dt;
        if state.list_wait <= 0.0 {
            ssx_ui::render::gear_view_scroll(if stick.y > 0.0 { -1 } else { 1 });
            let fast = ((stick.y.abs() - LIST_STICK) / (1.0 - LIST_STICK)).clamp(0.0, 1.0);
            state.list_wait = if state.list_held { LIST_NEXT_WAIT * (1.5 - fast) } else { LIST_FIRST_WAIT };
            state.list_held = true;
        }
    } else {
        state.list_wait = 0.0;
        state.list_held = false;
    }
    if controls && holding && stick.length() > STICK_DEAD_ZONE {
        if panning {
            let zoom = state.zoom;
            state.pan += stick * STICK_PAN_PER_SECOND * zoom * dt;
        } else {
            state.spin += Vec2::new(stick.x, -stick.y) * STICK_RADIANS_PER_SECOND * dt;
        }
    }
    let zoom_in = pad(&|p| p.get(GamepadButton::RightTrigger2).unwrap_or(0.0));
    let zoom_out = pad(&|p| p.get(GamepadButton::LeftTrigger2).unwrap_or(0.0));
    let triggers = zoom_in.max(0.0) - zoom_out.max(0.0);
    if controls && triggers.abs() > 0.1 {
        state.zoom *= ZOOM_PER_SECOND.powf(-triggers * dt);
    }
    state.spin.y = state.spin.y.clamp(-MAX_TILT, MAX_TILT);
    state.zoom = state.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    state.pan = state.pan.clamp(Vec2::splat(-MAX_PAN), Vec2::splat(MAX_PAN));
    let turn = Quat::from_rotation_x(state.spin.y) * Quat::from_rotation_y(state.spin.x);
    let stand = LOOK_AT + turn * (Vec3::new(0.0, LIFT, 0.0) - LOOK_AT);

    // The highlighted rider in its card, posed; the others (loaded, waiting) out of sight.
    let mut floor = None;
    for (i, slot) in state.slots.iter_mut().enumerate() {
        let Slot::Ready(s) = slot else { continue };
        let here = i == highlighted;
        if let Ok(mut t) = transforms.get_mut(s.root) {
            *t = Transform {
                translation: if here { stand } else { Vec3::new(0.0, -100.0, 0.0) },
                rotation: if here { turn } else { Quat::IDENTITY },
                scale: Vec3::ONE,
            };
        }
        if here {
            rider_skin::animate_idle(&mut s.rig, dt * TICKS_PER_SECOND, &mut transforms);
            floor = floor.or(rider_skin::idle_floor(&s.rig));
        }
    }
    // (and once the rider's loaded in its new gear, that one)
    let loaded = matches!(state.slots.get(highlighted), Some(Slot::Ready(_)));
    for (i, (_, s)) in state.stale.iter_mut().enumerate() {
        let here = stale_at == Some(i) && !loaded;
        if let Ok(mut t) = transforms.get_mut(s.root) {
            *t = Transform {
                translation: if here { stand } else { Vec3::new(0.0, -100.0, 0.0) },
                rotation: if here { turn } else { Quat::IDENTITY },
                scale: Vec3::ONE,
            };
        }
        if here {
            rider_skin::animate_idle(&mut s.rig, dt * TICKS_PER_SECOND, &mut transforms);
            floor = floor.or(rider_skin::idle_floor(&s.rig));
        }
    }

    // The snow the rider stands on: a slab of snow under its feet (its top at the floor the rider stands on), turned
    // with it; shown with the rider (not in a run, nor while no rider's shown).
    if state.ground.is_none() {
        state.ground = Some(spawn_ground(&mut commands, &mut assets));
    }
    let ground_at = stand + turn * Vec3::new(0.0, floor.unwrap_or(-LIFT), 0.0);
    let ground_shown = menus && state.view.is_some() && ready && floor.is_some();
    if let Some(g) = state.ground {
        commands.entity(g).insert(if ground_shown { Visibility::Inherited } else { Visibility::Hidden });
        if let Ok(mut t) = transforms.get_mut(g) {
            *t = Transform { translation: ground_at, rotation: turn, scale: Vec3::ONE };
        }
    }

    // The camera: where the player's view has it; but never with the snow between it and the rider (the rider turned
    // to be seen from under the snow): brought in along its line to the rider to just over the snow's top.
    if let Some(c) = state.camera
        && let Ok(mut t) = transforms.get_mut(c)
    {
        let target = LOOK_AT + state.pan.extend(0.0);
        let mut eye = target + Vec3::Z * DISTANCE * state.zoom;
        if ground_shown {
            // (in the snow's own space: its top flat at GROUND_SINK, round, GROUND_RADIUS out)
            let back = turn.inverse();
            let (e, f) = (back * (eye - ground_at), back * (target - ground_at));
            let top = GROUND_SINK + CAMERA_OVER_SNOW;
            if e.y < top && f.y > top {
                let k = (top - e.y) / (f.y - e.y);
                let cross = e + (f - e) * k;
                // (the line's part under the snow's top through the pillar: seen from above, it passes within its
                // edge)
                let (a, b) = (Vec2::new(e.x, e.z), Vec2::new(cross.x, cross.z));
                let ab = b - a;
                let u =
                    if ab.length_squared() > 1e-8 { (-a.dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                if (a + ab * u).length() < GROUND_RADIUS + CAMERA_OVER_SNOW {
                    // (not nearer the rider than this, whatever)
                    let most = 1.0 - (MIN_CAMERA_DISTANCE / (target - eye).length().max(1e-3)).min(1.0);
                    eye += (target - eye) * k.min(most);
                }
            }
        }
        *t = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    }
}

/// The camera kept this far over the snow's top when it's brought in over it, and no nearer the rider than this
/// (metres).
const CAMERA_OVER_SNOW: f32 = 0.12;
const MIN_CAMERA_DISTANCE: f32 = 0.35;

/// The snow under the rider: how far out (metres); how deep its slab, and how far its edge rounds over; how far the
/// rider's feet sink into it (no gap under them).
const GROUND_RADIUS: f32 = 1.5;
const GROUND_DEPTH: f32 = 0.22;
const GROUND_LIP: f32 = 0.14;
const GROUND_SINK: f32 = 0.015;
/// The snow's side, straight down from its rounded edge to its underside (metres): a pillar, down out of the view.
const GROUND_SIDE: f32 = 8.0;

/// The snow the shown rider stands on: a round slab of snow (flat where the rider stands, gently uneven further out,
/// its edge rounded over), its light and the rider's soft shadow made in its colours (it's drawn unlit), in the
/// showcase's camera's view only while a rider's shown.
fn spawn_ground(commands: &mut Commands, assets: &mut ShowcaseAssets) -> Entity {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    use bevy::prelude::{Color, Mesh3d, MeshMaterial3d, StandardMaterial};
    const RINGS: usize = 40;
    const SEGMENTS: usize = 96;
    let hash = |x: i32, y: i32| -> f32 {
        let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    let noise = |x: f32, y: f32| -> f32 {
        let (ix, iy) = (x.floor() as i32, y.floor() as i32);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let a = hash(ix, iy) + (hash(ix + 1, iy) - hash(ix, iy)) * sx;
        let b = hash(ix, iy + 1) + (hash(ix + 1, iy + 1) - hash(ix, iy + 1)) * sx;
        a + (b - a) * sy
    };
    let smooth = |e0: f32, e1: f32, x: f32| {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // (its surface's height at a point: flat (a little above the feet, so they're in it) where the rider stands, a few
    // centimetres of drifts further out, rounding down over its edge)
    let height = |x: f32, z: f32| -> f32 {
        let r = (x * x + z * z).sqrt();
        let drifts = (noise(x * 1.6 + 5.0, z * 1.6 + 9.0) - 0.5) * 0.07 + (noise(x * 4.5 + 2.0, z * 4.5) - 0.5) * 0.02;
        let lip = (r - (GROUND_RADIUS - GROUND_LIP)).max(0.0) / GROUND_LIP;
        let round = GROUND_DEPTH * (1.0 - (1.0 - lip.min(1.0) * lip.min(1.0)).max(0.0).sqrt());
        GROUND_SINK + drifts * smooth(0.45, 0.9, r) - round
    };
    let light = Vec3::new(0.35, 0.85, 0.4).normalize();
    let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let colour = |x: f32, z: f32, n: Vec3| -> [f32; 4] {
        let r = (x * x + z * z).sqrt();
        let lit = 0.62 + 0.38 * n.dot(light).max(0.0);
        // (the rider's soft shadow under it, a little bluer)
        let shadow = 0.38 * (-(r / 0.32).powi(2)).exp() + 0.1 * (-(r / 0.7).powi(2)).exp();
        let grain = 0.97 + 0.03 * hash((x * 90.0) as i32, (z * 90.0) as i32);
        let k = lit * grain * (1.0 - shadow);
        let tint = [0.84, 0.9, 0.98];
        [linear(tint[0] * k), linear(tint[1] * k), linear((tint[2] * k + 0.04 * shadow).min(1.0)), 1.0]
    };
    let normal = |x: f32, z: f32| -> Vec3 {
        let e = 0.01;
        let dx = height(x + e, z) - height(x - e, z);
        let dz = height(x, z + e) - height(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize()
    };
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut colours: Vec<[f32; 4]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    // (its top: a middle, then rings out to its edge)
    positions.push([0.0, height(0.0, 0.0), 0.0]);
    normals.push([0.0, 1.0, 0.0]);
    colours.push(colour(0.0, 0.0, Vec3::Y));
    for ring in 1..=RINGS {
        // (rings closer together towards its edge, where it rounds over)
        let f = ring as f32 / RINGS as f32;
        let r = GROUND_RADIUS * f.powf(0.8);
        for s in 0..SEGMENTS {
            let a = s as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
            let (x, z) = (a.cos() * r, a.sin() * r);
            let n = normal(x, z);
            positions.push([x, height(x, z), z]);
            normals.push(n.to_array());
            colours.push(colour(x, z, n));
        }
    }
    let at = |ring: usize, s: usize| (1 + (ring - 1) * SEGMENTS + s % SEGMENTS) as u32;
    for s in 0..SEGMENTS {
        indices.extend([0, at(1, s + 1), at(1, s)]);
    }
    for ring in 1..RINGS {
        for s in 0..SEGMENTS {
            let (a, b, c, d) = (at(ring, s), at(ring, s + 1), at(ring + 1, s), at(ring + 1, s + 1));
            indices.extend([a, b, c, b, d, c]);
        }
    }
    // (its side, straight down from its rounded edge a long way (a pillar of snow, its foot out of the view), and its
    // underside closing it off (nothing of the rider's feet or board seen through it from below))
    let base = positions.len() as u32;
    let mut bottom = 0.0;
    for s in 0..SEGMENTS {
        let p = positions[at(RINGS, s) as usize];
        let out = Vec3::new(p[0], 0.0, p[2]).normalize_or_zero();
        let c = colour(p[0], p[2], (out + Vec3::Y * 0.2).normalize());
        let dim = [c[0] * 0.8, c[1] * 0.8, c[2] * 0.85, 1.0];
        // (darker down its length, as out of the light)
        let deep = [c[0] * 0.35, c[1] * 0.38, c[2] * 0.48, 1.0];
        positions.push(p);
        positions.push([p[0], p[1] - GROUND_SIDE, p[2]]);
        bottom += (p[1] - GROUND_SIDE) / SEGMENTS as f32;
        normals.extend([out.to_array(), out.to_array()]);
        colours.extend([dim, deep]);
    }
    for s in 0..SEGMENTS {
        let (a, b) = (base + 2 * s as u32, base + 2 * ((s + 1) % SEGMENTS) as u32);
        indices.extend([a, b, a + 1, b, b + 1, a + 1]);
    }
    let under = colour(GROUND_RADIUS, 0.0, Vec3::NEG_Y);
    let under = [under[0] * 0.55, under[1] * 0.55, under[2] * 0.62, 1.0];
    let middle = positions.len() as u32;
    positions.push([0.0, bottom, 0.0]);
    normals.push([0.0, -1.0, 0.0]);
    colours.push(under);
    let rim = positions.len() as u32;
    for s in 0..SEGMENTS {
        let p = positions[(base + 2 * s as u32 + 1) as usize];
        positions.push(p);
        normals.push([0.0, -1.0, 0.0]);
        colours.push(under);
    }
    for s in 0..SEGMENTS as u32 {
        indices.extend([middle, rim + s, rim + (s + 1) % SEGMENTS as u32]);
    }
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
        .with_inserted_indices(Indices::U32(indices));
    let material = assets.standard.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        cull_mode: None,
        double_sided: true,
        fog_enabled: false,
        ..default()
    });
    commands
        .spawn((
            Name::new("showcase snow"),
            Mesh3d(assets.meshes.add(mesh)),
            MeshMaterial3d(material),
            Transform::default(),
            Visibility::Hidden,
        ))
        .id()
}

/// The showcase's camera, drawing over the cards' band.
fn spawn_camera(commands: &mut Commands) -> Entity {
    commands
        .spawn((
            Name::new("rider showcase camera"),
            Camera3d::default(),
            Camera { order: ORDER, clear_color: ClearColorConfig::None, ..default() },
            Projection::Perspective(PerspectiveProjection { fov: FOV, ..default() }),
            Tonemapping::None,
            DebandDither::Disabled,
            Msaa::Off,
            Transform::from_translation(LOOK_AT + Vec3::Z * DISTANCE).looking_at(LOOK_AT, Vec3::Y),
            ShowcaseCamera,
        ))
        .id()
}

/// The riders not loaded yet: loading (a few at once, the highlighted one first, then outwards); those loaded: spawned
/// (out of sight, till highlighted on the rider step).
#[allow(clippy::too_many_arguments)]
fn load_and_spawn(
    state: &mut ShowcaseState,
    shell: &Shell,
    commands: &mut Commands,
    assets: &mut ShowcaseAssets,
    highlighted: usize,
    entering: bool,
    only: Option<&[usize]>,
    ahead: bool,
) {
    let n = state.riders.len();
    if n == 0 {
        return;
    }
    let highlighted = highlighted.min(n - 1);
    // Loading: every rider, the highlighted one first, then outwards (or only these, in this order).
    let order: Vec<usize> = match only {
        Some(o) => o.iter().copied().filter(|&i| i < n).collect(),
        None => {
            // (the list's riders by their distance round it; the chosen rider in other events' loadouts just after
            // the highlighted one)
            let list = state.list_len.clamp(1, n);
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by_key(|&i| {
                if i >= list {
                    1
                } else if i == highlighted {
                    0
                } else {
                    2 + i.abs_diff(highlighted).min(list.saturating_sub(i.abs_diff(highlighted)))
                }
            });
            order
        }
    };
    let mut loading = state.slots.iter().filter(|s| matches!(s, Slot::Loading(_))).count();
    for (k, i) in order.into_iter().enumerate() {
        // (the one wanted (the hovered suit or board on the rider) starts at once, others loading or not)
        if loading >= LOADING_AT_ONCE && k > 0 {
            break;
        }
        if matches!(state.slots[i], Slot::Empty) {
            let rider = state.riders[i].clone();
            let big_root = shell.big_root.clone();
            let (tx, rx) = channel();
            let spawned = std::thread::Builder::new().name(format!("showcase {}", rider.name)).spawn(move || {
                let _ = tx.send(load(&big_root, &rider));
            });
            match spawned {
                Ok(_) => {
                    state.slots[i] = Slot::Loading(Mutex::new(rx));
                    loading += 1;
                }
                Err(e) => {
                    warn!("showcase: no loader thread: {e}");
                    state.slots[i] = Slot::Failed;
                }
            }
        }
    }

    // Finished loads: spawned.
    // (the light list and textures a level makes: empty ones if no level has run yet, or riders can't draw)
    // (in daylight: a run's lighting, a night drop's, left in the shared light list is put back to the viewer's)
    if entering {
        crate::render::lighting::local::reset_empty(&mut assets.buffers, &mut assets.images);
    } else {
        crate::render::lighting::local::ensure_empty(&mut assets.buffers, &mut assets.images);
    }
    let light = state.light.get_or_insert_with(|| GameLightAssets::viewer(&mut assets.images)).clone();
    // (one rider put in the world a frame: each sends its meshes and pictures to the GPU, so they're spread out)
    // (while the logo intro is on the screen, none in a custom suit: that is drawn and its pictures sent on this thread,
    // and the intro would stutter; they wait, loaded, and go in once it is over)
    let mut spawned = 0;
    for i in 0..n {
        if spawned > 0 {
            break;
        }
        // (a custom suit's, a glowing suit's and the boards' template's pictures are read as the rider is made: those
        // riders' go in with it, at once)
        // (and on the gear steps, those that aren't the one shown: as it moves along a list, each it nears comes in a
        // little at a time)
        let ahead = ahead || (only.is_some() && i != highlighted);
        let r = &state.riders[i];
        let read = r.suit_look.is_some() || r.glowing;
        if r.suit_look.is_some() && crate::ui::intro::active() {
            continue;
        }
        // (loaded ahead: one rider's pictures going in at a time, a few a frame)
        let uploading = state.slots.iter().position(|s| matches!(s, Slot::Uploading(_)));
        if ahead && uploading.is_some_and(|u| u != i) {
            continue;
        }
        if let Slot::Uploading(u) = &mut state.slots[i]
            && !u.1.step(&mut assets.images, if ahead { UPLOAD_BYTES_PER_FRAME } else { usize::MAX })
        {
            continue;
        }
        let taken = match &state.slots[i] {
            Slot::Uploading(_) => std::mem::replace(&mut state.slots[i], Slot::Empty),
            _ => Slot::Empty,
        };
        let was_uploading = matches!(taken, Slot::Uploading(_));
        let got = if let Slot::Uploading(u) = taken {
            Ok(Ok(u.0))
        } else {
            match &state.slots[i] {
                Slot::Loading(m) => match m.lock() {
                    Ok(rx) => rx.try_recv(),
                    Err(_) => Err(TryRecvError::Disconnected),
                },
                _ => continue,
            }
        };
        match got {
            Ok(Ok(mut rider)) if ahead && !read && !was_uploading && !ssx_core::custom_boards::wants_template() => {
                let mut uploads = LevelUploads::spread();
                rider.queue_images(&mut uploads, &mut assets.images);
                state.slots[i] = Slot::Uploading(Box::new((rider, uploads)));
                continue;
            }
            Ok(Ok(rider)) => {
                let name = state.riders[i].name.clone();
                info!("showcase: {name} loaded ({}, {:.2}s)", rider.summary, rider.load_secs);
                info!("showcase: {name}: {}", state.riders[i].note);
                let root = commands
                    .spawn((
                        Name::new(format!("showcase {name}")),
                        ShowcaseRoot,
                        Transform::from_xyz(0.0, -100.0, 0.0),
                        Visibility::default(),
                    ))
                    .id();
                let rig = rider_skin::spawn(
                    commands,
                    root,
                    rider,
                    None,
                    &mut assets.meshes,
                    &mut assets.images,
                    &light,
                    &mut assets.objects,
                    &mut assets.foreground,
                    &mut assets.characters,
                    &mut assets.bindposes,
                );
                // Its materials read the riders' frame values (the glow), as a run's rider's do; only a rider in a
                // glowing suit glows (else its gloves' and pack's glow stays dark).
                let glows: Vec<(String, Vec3)> = rig
                    .character_materials
                    .iter()
                    .zip(&rig.character_slots)
                    .filter_map(|(h, slot)| {
                        let g = assets.characters.get(h)?.extension.params.glow.truncate();
                        (g != Vec3::ZERO).then(|| (slot.clone(), g))
                    })
                    .collect();
                info!("showcase: {name}: suit {:?}, glowing parts {glows:?}", state.riders[i].suit);
                // A glowing suit (its name ends "Glowing Suit") glows; the others' glowing parts (the gloves and pack
                // every rider has, in its colour) stay dark.
                let glowing_suit = state.riders[i].glowing;
                // (its parts' glows as made kept first: a custom suit's glow colour as strong as each part's own)
                crate::rider::visual::remember_glows(&assets.characters, &rig.character_materials);
                // A suit's big-head / big-hands perk, shown.
                let mut rig = rig;
                let big = |on: bool| if on { BIG_PART_SCALE } else { 1.0 };
                rider_skin::set_big(&mut rig, big(state.riders[i].big_head), big(state.riders[i].big_hands));
                for handle in &rig.character_materials {
                    if let Some(mut m) = assets.characters.get_mut(handle) {
                        m.extension.rider.frame.x = 1.0;
                        if !glowing_suit {
                            m.extension.params.glow = Vec4::ZERO;
                        } else if m.extension.params.glow != Vec4::ZERO
                            && let Some(img) = m.base.base_color_texture.as_ref().and_then(|t| assets.images.get(t))
                            && !has_glow_mask(img)
                        {
                            // (a part whose picture has no glow pattern (no alpha: a glowing suit's plain pants)
                            // would glow all over: it doesn't)
                            m.extension.params.glow = Vec4::ZERO;
                        }
                    }
                }
                info!(
                    "showcase: {name}: {}",
                    if glowing_suit { "a glowing suit" } else { "no glowing suit (its gear's glow off)" }
                );
                // (the Custom Event Menus mod: its board's sides glowing, if it was bought with a glow)
                crate::rider::visual::set_board_glow_menu(
                    &mut assets.characters,
                    &rig.character_materials,
                    state.riders[i].board_glow,
                );
                // (and drawn in a picture of the player's, if it is; the custom boards' template written from a board's
                // own picture, once)
                crate::rider::visual::write_board_template(
                    &assets.characters,
                    &assets.images,
                    &rig.character_materials,
                );
                crate::rider::visual::set_board_texture(
                    &mut assets.characters,
                    &mut assets.images,
                    &rig.character_materials,
                    state.riders[i].board_texture.as_deref(),
                );
                // (its suit's pieces' pictures' data kept (it's let go of once they're drawn): its colours made from
                // them later, as they're picked in the shop)
                crate::rider::visual::capture_suit_sources(
                    &assets.characters,
                    &assets.images,
                    &rig.character_materials,
                    &rig.character_slots,
                );
                // (its suit in a look of the player's, if it is (the rider's default suit's pictures written as the
                // custom suits' templates first, once))
                if state.riders[i].suit_look.is_some() {
                    crate::rider::visual::write_suit_templates(
                        &assets.characters,
                        &assets.images,
                        &rig.character_materials,
                        &rig.character_slots,
                        &state.riders[i].name,
                    );
                }
                crate::rider::visual::set_suit_look(
                    &mut assets.characters,
                    &mut assets.images,
                    &rig.character_materials,
                    &rig.character_slots,
                    state.riders[i].suit_look.as_ref(),
                );
                state.slots[i] = Slot::Ready(Box::new(Shown { root, rig }));
                spawned += 1;
            }
            Ok(Err(e)) => {
                warn!("showcase: {} not loaded: {e}", state.riders[i].name);
                state.slots[i] = Slot::Failed;
            }
            Err(TryRecvError::Disconnected) => state.slots[i] = Slot::Failed,
            Err(TryRecvError::Empty) => {}
        }
    }
    SPAWNED_LAST_FRAME.fetch_add(spawned, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a part's picture carries a glow pattern (in its alpha): a picture with none (block-compressed without alpha,
/// or every texel opaque) marks no glow, and would glow all over.
pub(super) fn has_glow_mask(img: &Image) -> bool {
    use bevy::render::render_resource::TextureFormat as F;
    match img.texture_descriptor.format {
        F::Bc1RgbaUnorm | F::Bc1RgbaUnormSrgb => false,
        F::Rgba8Unorm | F::Rgba8UnormSrgb | F::Bgra8Unorm | F::Bgra8UnormSrgb => {
            img.data.as_ref().is_none_or(|d| d.chunks_exact(4).any(|p| p[3] < 240))
        }
        _ => true,
    }
}

/// A rider as its run would load it: the character (or its stand-in), then dressed in its suit and gear.
pub(super) fn load(big_root: &std::path::Path, r: &ShowcaseRider) -> Loaded {
    let start = std::time::Instant::now();
    let keys: Vec<u32> = r.items.iter().map(|&(_, d)| d).collect();
    let rr = ssx_assets::content::characters::ride::ride_rider(big_root, &r.name, None, &keys, false)?;
    let ride_secs = start.elapsed().as_secs_f32();
    // (dressed in its loadout as it loads: its parts read once, not twice (the default ones, then the loadout's))
    let loadout = ssx_assets::character::Loadout::from_setup(&r.items, r.lamp);
    let mut rider =
        rider_skin::load_rider_dressed(big_root, None, &rr.request, &loadout).map_err(|e| format!("{e:#}"))?;
    // (where the time went, for the log)
    rider.summary.push_str(&format!("; ride {ride_secs:.2}s, all {:.2}s", start.elapsed().as_secs_f32()));
    Ok(rider)
}
