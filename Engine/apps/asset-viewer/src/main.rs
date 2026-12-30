//! Project Avalanche's asset viewer: a track's terrain and placed objects with a fly camera; `--ride` adds the rider
//! simulated by `ssx_physics` (`ssx_bevy_world::ride`). A development tool and the base for modding tools later; the
//! game is `apps/game`. `--screenshot` saves the window once the scene is fully drawn and exits (unattended checks).
//! `--preview-server` draws a package's models into PNG files for a modding tool, headless
//! (`ssx_bevy_shell::preview_server`).

use std::path::PathBuf;

use anyhow::{Context, Result};
use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::{App, AppExit, DefaultPlugins, PluginGroup, Startup, Vec2, Vec3, Window, WindowPlugin, default};
use bevy::window::PresentMode;
use clap::Parser;
use ssx_bevy_audio::{music, sfx};
use ssx_bevy_render::lighting;
use ssx_bevy_shell::{DebugViewArgs, RenderArgs, WINDOW_SIZE, level, screenshot};

#[derive(Parser, Debug)]
#[command(
    version = ssx_core::build::shown(),
    about = "View SSX (2012) track terrain and objects (a development tool; the game is avalanche-game)"
)]
struct Cli {
    /// Extracted track folder containing `*_mesh_subd.subd` files.
    /// Defaults to Game-Data/Extracted/big/data0/data/xenon/gameexplorer/alps0101,
    /// searched for upwards from the current directory, then alps0101 in the
    /// launcher's data folder (`ssx-assets setup` output).
    track_dir: Option<PathBuf>,

    /// Save a PNG of the window once the scene has rendered, then exit.
    #[arg(long, value_name = "OUT.png")]
    screenshot: Option<PathBuf>,

    /// Frames the fully drawn scene must have been on screen before the screenshot.
    #[arg(long, value_name = "N", default_value_t = 30)]
    frames: u32,

    /// Initial camera position (with --ride: start with the fly camera there; Tab: chase camera).
    #[arg(long, value_name = "X,Y,Z", value_parser = parse_vec3, allow_hyphen_values = true)]
    camera: Option<Vec3>,

    /// Initial camera target.
    #[arg(long, value_name = "X,Y,Z", value_parser = parse_vec3, allow_hyphen_values = true)]
    look_at: Option<Vec3>,

    #[command(flatten)]
    render: RenderArgs,

    #[command(flatten)]
    views: DebugViewArgs,

    /// Extracted archive root holding cache1/ (vaults) and cache3/ (textures).
    /// Defaults to the ancestor of TRACK_DIR that has them, or
    /// Game-Data/Extracted/big searched for upwards from the current directory.
    #[arg(long, value_name = "DIR")]
    big_root: Option<PathBuf>,

    /// Hide the text overlay (e.g. for close-up screenshots).
    #[arg(long)]
    no_hud: bool,

    /// Light the track like this drop (1-based, vault order); each drop picks a
    /// time-of-day lighting preset. Default: the first drop.
    #[arg(long, value_name = "N", conflicts_with = "lighting")]
    drop: Option<usize>,

    /// Light the track with the first drop using this preset (e.g. `day_sunny`, `dawn`).
    #[arg(long, value_name = "PRESET")]
    lighting: Option<String>,

    /// Ride the track: the rider simulated by the physics port (30 Hz), a chase
    /// camera (Tab: fly camera) and keyboard/gamepad controls (see the ride HUD).
    #[arg(long)]
    ride: bool,

    /// Ride start point (default: the physics port's spawn rule).
    #[arg(long, value_name = "X,Y,Z", value_parser = parse_vec3, allow_hyphen_values = true, requires = "ride")]
    spawn: Option<Vec3>,

    /// Ride start direction (default: steepest in-bounds descent, else the fall line).
    #[arg(long, value_name = "X,Y,Z", value_parser = parse_vec3, allow_hyphen_values = true, requires = "ride")]
    heading: Option<Vec3>,

    /// Fixed ride controls (stick x, brake, tuck), live input ignored — for
    /// reproducible screenshots. With --screenshot the ride advances one 30 Hz
    /// step per drawn frame and stops after --frames steps.
    #[arg(long, value_name = "STEER,BRAKE,TUCK", value_parser = parse_vec3, allow_hyphen_values = true, requires = "ride")]
    ride_input: Option<Vec3>,

    /// With --ride-input: release the jump button at these ride steps (the jump request is the
    /// release, as in the game): held for the steps before the first release (prewind), and for the
    /// 9 steps (0.3 s, as `ride_sim --jump-hold`) before each later one.
    #[arg(long, value_name = "N[,N...]", value_delimiter = ',', requires = "ride_input")]
    ride_jump: Vec<u32>,

    /// With --ride-input: the left stick in the air (x = spin, y = flip: > 0 front flip) and on the
    /// jump's release step, which the take-off reads (a prewound launch after --ride-jump).
    #[arg(long, value_name = "SPIN,FLIP", value_parser = parse_vec2, allow_hyphen_values = true, requires = "ride_input")]
    ride_air: Option<Vec2>,

    /// With --ride-input: its stick x only from this ride second on, centred before (as `ride_sim --steer-from`: a
    /// turn off a line ridden straight, e.g. off the dam's crest on Mount Wakefield).
    #[arg(long, value_name = "S", requires = "ride_input")]
    ride_steer_from: Option<f32>,

    /// With --ride-input: hold the right stick in this direction in the air (a grab: up = Rocket,
    /// left = Melon, right = Indy, down = Truckdriver for a regular rider).
    #[arg(long, value_name = "DIR", value_enum, requires = "ride_input")]
    ride_grab: Option<GrabDir>,

    /// With --ride-input: hold R2 in the air (the tweak; with --ride-grab); with --ride-classic, X (the classic
    /// tweak, `BLN_Pad_X_Hold`).
    #[arg(long, requires = "ride_input")]
    ride_tweak: bool,

    /// With --ride-input and --ride-classic: hold this set of shoulder buttons in the air (a classic grab: `rb`,
    /// `lb+lt`, … — the classic tables' button sets).
    #[arg(long, value_name = "SET", value_parser = parse_shoulders, requires = "ride_classic")]
    ride_shoulders: Option<[bool; 4]>,

    /// With --ride-input: hold R2 fully on the ground (boost; needs a filled meter).
    #[arg(long, requires = "ride_input")]
    ride_boost: bool,

    /// With --ride: start with this boost meter (a test setup; the game's starts empty and fills from
    /// landed tricks).
    #[arg(long, value_name = "N", default_value_t = 0.0, requires = "ride")]
    ride_boost_meter: f32,

    /// With --ride: the classic controls (the shoulder trick tables, D-pad, X boost, Y grind, B rewind, A wingsuit).
    #[arg(long, requires = "ride")]
    ride_classic: bool,

    /// The rider drawn on the board (a `character` collection of the vault, e.g. `alex`, `zoe`).
    #[arg(long, value_name = "NAME", default_value = ssx_assets::character::DEFAULT_CHARACTER)]
    character: String,

    /// Mount the client mods the enabled list (`<app dir>/mods.toml`) names, as the game does.
    #[arg(long)]
    mods: bool,

    /// Mount the installed DLC packages below this folder (the game's `--dlc-root`): a DLC track's vaults, objects and
    /// materials are read through them. The preview server's default: `<app dir>/DLC`.
    #[arg(long, value_name = "DIR")]
    dlc: Option<PathBuf>,

    /// Run the preview server instead of the viewer: no window, no audio, no input device; one JSON request a line on
    /// stdin draws a model of --package into a PNG below --out-dir, one JSON reply a line on stdout; ends at stdin's
    /// end or {"quit": true} (Docs/architecture/content.md §13.17).
    #[arg(long, requires_all = ["package", "out_dir"], conflicts_with_all = ["track_dir", "screenshot", "ride", "mods"])]
    preview_server: bool,

    /// With --preview-server: the package folder whose models are drawn (mounted as --mod-dev mounts it, read again
    /// when it changes).
    #[arg(long, value_name = "DIR", requires = "preview_server")]
    package: Option<PathBuf>,

    /// With --preview-server: the folder the pictures are written below (a request's `out` is a path inside it).
    #[arg(long, value_name = "DIR", requires = "preview_server")]
    out_dir: Option<PathBuf>,

    /// With --preview-server: the game data folder (its `big/` is read; default the launcher's, as the mod tools').
    #[arg(long, value_name = "DIR", requires = "preview_server", conflicts_with = "big_root")]
    data: Option<PathBuf>,

    /// With --preview-server: a request's time from its line to its reply, in seconds (1 … 600).
    #[arg(long, value_name = "S", default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=600))]
    preview_timeout: u64,
}

/// A right-stick grab direction (`--ride-grab`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum GrabDir {
    Up,
    Left,
    Right,
    Down,
}

impl GrabDir {
    fn stick(self) -> Vec2 {
        match self {
            GrabDir::Up => Vec2::Y,
            GrabDir::Left => Vec2::NEG_X,
            GrabDir::Right => Vec2::X,
            GrabDir::Down => Vec2::NEG_Y,
        }
    }
}

fn main() -> AppExit {
    ssx_core::program_build!();
    // (before the parse: the game's command lines carry options this program no longer has)
    if std::env::args_os().skip(1).any(|a| a == "--game") {
        ssx_core::eprintln!(
            "error: the game is its own program now: run avalanche-game (next to the launcher), not asset-viewer --game"
        );
        return AppExit::error();
    }
    let cli = Cli::parse();
    // the app folder resolved as the game resolves it (`ssx_assets::app_folder`; the viewer only reads its mods)
    if let Err(e) = ssx_assets::app_folder::resolved() {
        ssx_core::eprintln!("error: {e}");
        return AppExit::error();
    }
    match run(cli) {
        Ok(exit) => exit,
        Err(e) => {
            // the error may quote a package's text: escaped and bounded
            ssx_core::eprintln!("error: {}", ssx_core::text::one_line(e.as_ref()));
            AppExit::error()
        }
    }
}

/// `--preview-server`: the data folder, the app folder's mods and DLC, the server run.
fn preview(cli: Cli) -> Result<AppExit> {
    let app_dir = ssx_assets::setup::app_dir();
    let big_root = match (cli.big_root, cli.data) {
        (Some(big), _) => big,
        (None, data) => ssx_assets::setup::big_root(&data.unwrap_or_else(ssx_assets::setup::launcher_data_dir)),
    };
    let dlc = cli.dlc.unwrap_or_else(|| app_dir.join(ssx_assets::content::dlc::DLC_DIR));
    ssx_bevy_shell::preview_server::run(ssx_bevy_shell::preview_server::PreviewServerOptions {
        package: cli.package.context("--preview-server needs --package")?,
        big_root,
        app_dir,
        dlc,
        out_dir: cli.out_dir.context("--preview-server needs --out-dir")?,
        // PORT(choice): a preview request is answered within 60 s by default (1 … 600 s by --preview-timeout), the
        // bound a package's shader hook has to compose in (`hooks::runtime`), so a request that waits for its hook is
        // drawn, not refused. Measured at 960 × 540 on the integrated GPU of an Intel Core Ultra 7 255H: a first
        // request 0.7–2.0 s, a rider's first 2.4 s, a warm one 0.2–0.5 s, a 720 000-triangle model 3.6–4.2 s, a
        // request waiting for a new hook 4.2–4.3 s; up to 37 s while the machine built (load 37). The console had no
        // preview server.
        timeout: std::time::Duration::from_secs(cli.preview_timeout),
    })
}

fn run(cli: Cli) -> Result<AppExit> {
    if cli.preview_server {
        return preview(cli);
    }
    let track_dir = match cli.track_dir.clone() {
        Some(dir) => dir,
        None => ssx_bevy_shell::find_default_track().context("no TRACK_DIR given")?,
    };
    let ride = cli.ride.then(|| level::RideOptions {
        spawn: cli.spawn,
        heading: cli.heading,
        input: cli.ride_input,
        jump_release: cli.ride_jump.clone(),
        air_input: cli.ride_air,
        steer_from: cli.ride_steer_from,
        grab: cli.ride_grab.map(GrabDir::stick),
        tweak: cli.ride_tweak,
        shoulders: cli.ride_shoulders,
        boost: cli.ride_boost,
        boost_meter: cli.ride_boost_meter,
        classic: cli.ride_classic,
        fly_camera: cli.camera.is_some(),
        screenshot_steps: cli.screenshot.as_ref().map(|_| cli.frames),
        // the test gear and the rail debug (`SSX_RIDE_LOADOUT`, `SSX_RIDE_GEAR`, `SSX_RIDE_RAIL_DEBUG`): the viewer's
        viewer: ssx_bevy_core::world_bridge::ViewerRide::from_env(),
        ..default()
    });
    // the root every part reads: the one given, else searched for once here (the level's loaders never search)
    let big_root = cli.big_root.clone().or_else(|| ssx_bevy_render::terrain::look::find_big_root(&track_dir));
    if cli.mods {
        let big = big_root.as_deref().context("--mods needs the extracted archive root (--big-root)")?;
        // the packages' tuning passes the simulation's readers from the first read on (as in the game)
        ssx_assets::content::data::tuning::set_bundle_reader(ssx_physics::tuning::read_check);
        let report = ssx_assets::content::GameContent::of(big).mount_client_mods(&ssx_assets::setup::app_dir());
        report.lines().iter().for_each(|l| ssx_core::eprintln!("{l}"));
    }
    if let Some(root) = &cli.dlc {
        let big = big_root.as_deref().context("--dlc needs the extracted archive root (--big-root)")?;
        let report = ssx_assets::content::GameContent::of(big).mount_dlc(root);
        report.lines().iter().for_each(|l| ssx_core::eprintln!("{l}"));
    }
    let spec = level::LevelSpec {
        track_dir,
        big_root,
        // The game always refines ×2 (`ssx_assets::subdiv::GAME_LEVELS`); `--subdivide 0` shows the stored cage.
        subdivide: cli.render.subdivide.unwrap_or(ssx_assets::subdiv::GAME_LEVELS as u32),
        shading: level::TerrainShading::Viewer(cli.views.shading),
        objects: !cli.render.no_objects,
        drop: match (&cli.lighting, cli.drop) {
            (Some(name), _) => lighting::DropSelect::Preset(name.clone()),
            (None, n) => lighting::DropSelect::Index(n.unwrap_or(1).saturating_sub(1)),
        },
        drop_explicit: cli.drop.is_some() || cli.lighting.is_some(),
        camera: cli.camera,
        look_at: cli.look_at,
        aspect: WINDOW_SIZE.x as f32 / WINDOW_SIZE.y as f32,
        ride,
        character: cli.character.clone(),
        screenshot: cli.screenshot.is_some(),
        // the viewer's debug view: `SSX_POST_LUT=identity` draws without the colour cubes (the game reads no switch)
        colour_cubes: ssx_bevy_render::debug_views::colour_cubes(),
        map: None,
    };
    // (before the level's surfaces are built)
    ssx_bevy_render::anisotropy::set(cli.render.anisotropic_filtering);
    // Load before opening a window so bad input fails fast with a plain error.
    let data = level::LevelData::load(&spec)?;
    let name = data.name.clone();
    let big_root = data.big_root.clone();
    let drop_key = data.lighting.as_ref().map(|l| l.drop_key);

    let mut app = App::new();
    let window = Window {
        // a folder's name from the disk
        title: format!("SSX-Rust asset viewer — {}", ssx_core::text::shown(&name)),
        resolution: WINDOW_SIZE.into(),
        present_mode: if cli.render.no_vsync { PresentMode::AutoNoVsync } else { PresentMode::default() },
        ..default()
    };
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin { primary_window: Some(window), ..default() })
            .set(if cli.screenshot.is_some() && screenshot::fixed_clock() {
                screenshot::on_fixed_clock(ssx_bevy_render::debug_views::render_plugin())
            } else {
                ssx_bevy_render::debug_views::render_plugin()
            })
            .set(level::log_plugin())
            .set(level::task_pool_plugin()),
        FrameTimeDiagnosticsPlugin::default(),
    ));
    level::register(
        &mut app,
        level::Registration {
            view_distance: cli.render.view_distance,
            viewer_hud: !cli.no_hud,
            shadow_quality: cli.render.shadow_quality,
            post_levels: cli.render.post_levels(),
        },
    );
    // the viewer's own: the wireframe (F) and the terrain's debug shadings; the game has neither
    app.add_plugins(ssx_bevy_render::debug_views::DebugViewsPlugin { wireframe: cli.views.wireframe });
    // and its controls: the fly camera, Tab (chase / fly), G (the distance fades), R (a restart), N (the rail debug)
    app.add_plugins(ssx_bevy_shell::viewer_controls::ViewerControlsPlugin);
    level::begin(app.world_mut());
    data.insert(app.world_mut())?;
    app.add_systems(Startup, level::startup_system);
    music::insert(&mut app, big_root.as_deref(), &name, drop_key, cli.screenshot.is_some());
    let ride = ssx_bevy_shell::audio_bridge::ride_view;
    sfx::insert(&mut app, big_root.as_deref(), &name, &cli.character, cli.screenshot.is_some(), ride);
    // their frames, which read the ride (the world's, above the audio; pull request #185)
    ssx_bevy_shell::audio_bridge::register(&mut app);
    if let Some(path) = cli.screenshot {
        app.add_plugins(screenshot::AutoScreenshotPlugin { path, frames: cli.frames });
    }
    Ok(app.run())
}

/// Parses `x,y` into a vector.
/// Parses a `+`-separated set of `lb`, `rb`, `lt`, `rt` into the held shoulder buttons (LB, RB, LT, RT).
fn parse_shoulders(s: &str) -> Result<[bool; 4], String> {
    let mut held = [false; 4];
    for b in s.split('+') {
        let i = match b.trim() {
            "lb" => 0,
            "rb" => 1,
            "lt" => 2,
            "rt" => 3,
            other => return Err(format!("{other:?}: one of lb, rb, lt, rt")),
        };
        held[i] = true;
    }
    Ok(held)
}

fn parse_vec2(s: &str) -> Result<Vec2, String> {
    let parts = s
        .split(',')
        .map(|p| p.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{s:?}: {e}"))?;
    match parts[..] {
        [x, y] => Ok(Vec2::new(x, y)),
        _ => Err(format!("expected x,y, got {s:?}")),
    }
}

/// Parses `x,y,z` into a vector.
fn parse_vec3(s: &str) -> Result<Vec3, String> {
    let parts = s
        .split(',')
        .map(|p| p.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{s:?}: {e}"))?;
    match parts[..] {
        [x, y, z] => Ok(Vec3::new(x, y, z)),
        _ => Err(format!("expected x,y,z, got {s:?}")),
    }
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;
    use clap::{CommandFactory, Parser};

    use super::Cli;

    /// `--help` / `-h` are clap's usage with exit code 0, a word that is no option (a second track folder too) is
    /// refused with its name and exit code 2; `main` parses before anything else, so neither opens a window.
    #[test]
    fn help_is_the_usage_and_an_unknown_word_is_refused() {
        Cli::command().debug_assert();
        for help in ["--help", "-h"] {
            let e = Cli::try_parse_from(["asset-viewer", help]).unwrap_err();
            assert_eq!((e.kind(), e.exit_code()), (ErrorKind::DisplayHelp, 0), "{help}");
            assert!(e.to_string().contains("--screenshot <OUT.png>"), "{help}: {e}");
        }
        let refused: [&[&str]; 3] = [&["--bogus"], &["track", "extra"], &["--ride", "--Help"]];
        for words in refused {
            let e = Cli::try_parse_from(std::iter::once("asset-viewer").chain(words.iter().copied())).unwrap_err();
            assert_eq!((e.kind(), e.exit_code()), (ErrorKind::UnknownArgument, 2), "{words:?}: {e}");
            let word = words.last().expect("a word");
            assert!(e.to_string().contains(&format!("'{word}'")), "{words:?}: {e}");
        }
    }

    /// `--preview-server` takes its package and its picture folder; its words need it; it is no viewer run.
    #[test]
    fn the_preview_server_needs_its_package_and_its_folder() {
        let ok = Cli::try_parse_from(["asset-viewer", "--preview-server", "--package", "p", "--out-dir", "o"]);
        let ok = ok.expect("parsed");
        assert!(ok.preview_server && ok.preview_timeout == 60 && ok.data.is_none());
        let refused: [&[&str]; 6] = [
            &["--preview-server", "--package", "p"],
            &["--preview-server", "--out-dir", "o"],
            &["--package", "p", "--out-dir", "o"],
            &["--preview-server", "--package", "p", "--out-dir", "o", "track"],
            &["--preview-server", "--package", "p", "--out-dir", "o", "--preview-timeout", "0"],
            &["--preview-server", "--package", "p", "--out-dir", "o", "--data", "d", "--big-root", "b"],
        ];
        for words in refused {
            let parsed = Cli::try_parse_from(std::iter::once("asset-viewer").chain(words.iter().copied()));
            assert!(parsed.is_err(), "{words:?}");
        }
    }
}
