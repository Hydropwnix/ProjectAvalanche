use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::Subcommand;

/// `mod new`'s templates.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum TemplateArg {
    /// Texture overrides.
    TexturePack,
    /// A game object: a glTF model (LODs, collision), its material.toml and object.toml.
    Prop,
    /// A cubemap sky (six faces) a patch of a disc lighting preset draws.
    Sky,
    /// A patch of a disc lighting preset.
    Lighting,
    /// An object material with a shader hook (WGSL; client mods only).
    Shader,
    /// The board's carve voices replaced by a sample of the template's (sounds.toml).
    Sound,
    /// A playlist of one song added to the licensed soundtrack (music.toml).
    Music,
    /// An added rider: a mannequin skinned to the riders' skeleton (read from your disc: --data), its record, portrait.
    Character,
    /// A suit (jacket and pants) skinned to the riders' skeleton, and its gear.toml.
    Gear,
    /// A board skinned to the board's joints, and its board.toml.
    Board,
    /// A screen of your own in place of the game's main menu (a movie with ActionScript).
    Ui,
    /// String tables (strings/<language>.toml): four of the game's strings (a menu's, the ride HUD's) and one of the
    /// package's.
    Strings,
    /// A font of a few Greek, Cyrillic and Polish capitals, drawn where the game's fonts lack them.
    Font,
    /// A client script: a gate course of the package's own markers, timed on the HUD, with the API's definitions.
    Script,
    /// A movie of the template's own (a test card and a tone, encoded by FFmpeg: libaom-av1, libvorbis) in place of
    /// the boot movie.
    Movie,
    /// Patches of the game's data: a tuning patch, a scoring patch and an event patch (a survive drop's medal
    /// distances), with a README.
    Data,
    /// A map of its own: a slope, a rail, a spawn, two checkpoints, the finish, a gate marker (map.toml, maps/).
    Map,
    /// A layout on a disc drop (--drop): the drop's start slots as the map's spawns, its world kept.
    Layout,
    /// A gamemode: a race on the map template against the clock for medals (gamemode.toml, with the map).
    Gamemode,
    /// A clip of the riders' body (a glTF animation and its anim.toml) in place of the carve noise.
    Anim,
    /// An added trick: its record, its clip (a glTF animation and its anim.toml) and its names.
    Trick,
    /// A server resource: a scoreboard of server and client scripts (a remote event round trip, a console command).
    Scoreboard,
    /// A client script at API level 2: a menu page of its own, settings on the Mods page, an action the player binds,
    /// the speed over the ride, with the level-2 definitions.
    Menu,
}

/// A script side.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum SideArg {
    Client,
    Server,
}

/// What `mod check` and `mod pack` check against.
#[derive(clap::Args)]
pub struct CheckArgs {
    /// The data folder `ssx-assets setup` made (`big/`, `disc/`; its `content.tsv` is made when missing); default: the
    /// one the launcher set up.
    #[arg(long)]
    data: Option<PathBuf>,
    /// A package folder the package requires that is not installed (repeatable).
    #[arg(long, value_name = "DIR")]
    with: Vec<PathBuf>,
    /// The largest texture side the package may use (the game's cap is 4096).
    #[arg(long, default_value_t = 4096, value_parser = clap::value_parser!(u32).range(1..=4096))]
    max_texture_side: u32,
    /// The shader hooks' composition check (`ssx-shader-check`; default: beside this program).
    #[arg(long, value_name = "FILE")]
    shader_check: Option<PathBuf>,
    /// The scripts' check (`ssx-script-check`; default: beside this program).
    #[arg(long, value_name = "FILE")]
    script_check: Option<PathBuf>,
    /// The maps' start check (`ssx-map-check`; default: beside this program): each map loaded under each of its modes
    /// as a ride and a server start it.
    #[arg(long, value_name = "FILE")]
    map_check: Option<PathBuf>,
}

impl CheckArgs {
    fn data(&self) -> PathBuf {
        self.data.clone().unwrap_or_else(ssx_assets::setup::launcher_data_dir)
    }
}

#[derive(Subcommand)]
pub enum ModCommand {
    /// A package skeleton `<out>/<name>/` with a commented `resource.toml` and its template's folders (the gamemode
    /// template: a map and a race with medals on it).
    New {
        /// The package's name, also its namespace (lower case a-z, 0-9, `_`, `.`, `-`).
        name: String,
        #[arg(long, value_enum, default_value = "texture-pack")]
        template: TemplateArg,
        #[arg(long, default_value = ".")]
        out: PathBuf,
        /// The data folder `ssx-assets setup` made: the character, gear and board templates read the riders' skeleton
        /// from it (default: the one the launcher set up).
        #[arg(long)]
        data: Option<PathBuf>,
        /// The layout template's disc drop: `ssx:drop/<ui_drop name>` or the name (`ssx-assets content ids --kind
        /// drop`).
        #[arg(long)]
        drop: Option<String>,
    },
    /// Checks a package folder: the manifest, every file it names (decoded under the caps), ids against the base game
    /// and required packages, no disc or exported bytes; every problem with its file and line; exits 1 on an error.
    /// Luau scripts are compiled and their `require`s resolved by `ssx-script-check`, and each map is loaded under each
    /// of its modes as a ride and a server start it by `ssx-map-check` (both beside this program).
    Check {
        dir: PathBuf,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Writes the package's own luau-lsp definitions into `<dir>/types/` (`ssx-api<level>-<side>.d.luau`): the API of
    /// its level with the functions its `[permissions]` open, made by `ssx-script-check` (beside this program).
    Defs {
        dir: PathBuf,
        /// A side to write (repeatable; default: the sides the package's `[scripts]` name).
        #[arg(long, value_enum)]
        side: Vec<SideArg>,
        /// The helper (`ssx-script-check`; default: beside this program).
        #[arg(long, value_name = "FILE")]
        script_check: Option<PathBuf>,
    },
    /// Packs a package folder that passes `mod check` into a deterministic `.zip` with a content index.
    Pack {
        dir: PathBuf,
        /// The archive (default `<name>-<version>.zip` beside the folder).
        #[arg(long)]
        out: Option<PathBuf>,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Installs a package (`.zip` or folder) into `<app dir>/Mods/` and enables it in `mods.toml`.
    Install {
        package: PathBuf,
        /// Replace an installed package of the same name (its folder is deleted).
        #[arg(long)]
        replace: bool,
        /// List it in `mods.toml` switched off.
        #[arg(long)]
        disabled: bool,
    },
    /// Exports your own ghost of an added event (the run kept beside your save, `<save>.mods.ghosts`) into the event's
    /// package as a rival: `ghosts/<name>.bin`, its `[add]` entry `<package>:ghost/<name>` and a row of the event's
    /// `rivals`. The package is checked with it (as `mod check`) and every file put back on an error.
    Rival {
        /// The package folder; the event is one of its `[add]` entries.
        dir: PathBuf,
        /// The event (`<package>:event/<path>`).
        event: String,
        /// Your profile's save file (`.mods.ghosts` beside it).
        #[arg(long)]
        save: PathBuf,
        /// The replay's name (`ghosts/<name>.bin`).
        #[arg(long)]
        name: String,
        /// The rival's rider: a `character` record's name (`griff`, `elise`, …).
        #[arg(long)]
        character: String,
        /// The rival's catch-up curve: a `bot_catchup` record's name (the race rows' `none`).
        #[arg(long, default_value = "none")]
        catchup: String,
        /// The start slot (`startingidx`): one of the map's spawns.
        #[arg(long, default_value_t = 0)]
        start: u32,
        /// The row written (default: a new one after the last).
        #[arg(long)]
        row: Option<usize>,
        /// Replace an existing replay file or row.
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        check: CheckArgs,
    },
}

fn print_findings(dir: &Path, report: &ssx_assets::content::modtool::check::Report) -> usize {
    use ssx_content::check::Severity;
    let c = &report.checked;
    for f in &c.findings {
        let path = if f.file.is_empty() { dir.display().to_string() } else { dir.join(&f.file).display().to_string() };
        let path = ssx_core::text::shown_max(&path, ssx_core::text::PATH_CHARS);
        let what = match f.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        match f.line {
            0 => println!("{path}: {what}: {}", f.message),
            l => println!("{path}:{l}:{}: {what}: {}", f.column, f.message),
        }
    }
    let count = |s: Severity| c.findings.iter().filter(|f| f.severity == s).count();
    println!(
        "check: {} errors, {} warnings, {} notes; {} files compared with the disc's and the exports' hashes ({} below {} \
         bytes not compared)",
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Note),
        report.hashed,
        report.short,
        ssx_assets::content::modtool::check::MIN_REFUSED_BYTES
    );
    count(Severity::Error)
}

pub fn run_mod(command: ModCommand) -> Result<()> {
    use ssx_assets::content::modtool::{self, Template, check};
    let app = ssx_assets::app_folder::resolved()?.path.clone();
    fn options<'a>(a: &'a CheckArgs, app: &'a Path, data: &'a Path) -> check::CheckOptions<'a> {
        let texture_limits = ssx_content::texture::Limits { max_side: a.max_texture_side, ..Default::default() };
        check::CheckOptions {
            data,
            app_dir: app,
            with: &a.with,
            texture_limits,
            shader_check: a.shader_check.as_deref(),
            script_check: a.script_check.as_deref(),
            map_check: a.map_check.as_deref(),
        }
    }
    match command {
        ModCommand::New { name, template, out, data, drop } => {
            let data = data.unwrap_or_else(ssx_assets::setup::launcher_data_dir);
            match (template, drop) {
                (TemplateArg::Layout, Some(drop)) => {
                    let root = modtool::new_layout(&name, &drop, &out, &data)?;
                    let drop = ssx_core::text::shown(&drop);
                    let root =
                        ssx_core::text::shown_max(&root.to_string_lossy(), ssx_core::text::PATH_CHARS).to_string();
                    println!("{root}: a layout on {drop}: its start slots as spawns (maps/layout.gltf)");
                    return Ok(());
                }
                (TemplateArg::Layout, None) => anyhow::bail!("--template layout needs --drop <ui_drop name>"),
                (_, Some(_)) => anyhow::bail!("--drop is the layout template's"),
                _ => {}
            }
            let template = match template {
                TemplateArg::TexturePack => Template::TexturePack,
                TemplateArg::Prop => Template::Prop,
                TemplateArg::Sky => Template::Sky,
                TemplateArg::Lighting => Template::Lighting,
                TemplateArg::Shader => Template::Shader,
                TemplateArg::Sound => Template::Sound,
                TemplateArg::Music => Template::Music,
                TemplateArg::Character => Template::Character,
                TemplateArg::Gear => Template::Gear,
                TemplateArg::Board => Template::Board,
                TemplateArg::Ui => Template::Ui,
                TemplateArg::Strings => Template::Strings,
                TemplateArg::Font => Template::Font,
                TemplateArg::Movie => Template::Movie,
                TemplateArg::Map => Template::Map,
                TemplateArg::Layout => Template::Layout,
                TemplateArg::Script => Template::Script,
                TemplateArg::Data => Template::Data,
                TemplateArg::Gamemode => Template::Gamemode,
                TemplateArg::Anim => Template::Anim,
                TemplateArg::Trick => Template::Trick,
                TemplateArg::Scoreboard => Template::Scoreboard,
                TemplateArg::Menu => Template::Menu,
            };
            let made = match template {
                Template::Prop => {
                    "a prop: a starter box in models/, its material and object; replace the model, and switch on the \
                     [override] line to draw it in a disc object's place"
                }
                Template::Sky => "a cubemap sky of six faces (skies/), drawn by a patch of the disc's sunny day preset",
                Template::Lighting => "a patch of the disc's sunny day lighting preset (lighting/)",
                Template::Shader => {
                    "an object material with a shader hook (materials/, shaders/), in place of a chalet's walls"
                }
                Template::Sound => "the board's carve voices replaced by a sample of the template's (sounds/)",
                Template::Music => "a playlist of one song added to the licensed soundtrack (music/)",
                Template::Character => {
                    "an added rider standing in for Elise: a mannequin skinned to the riders' skeleton (characters/), its \
                     record and portrait"
                }
                Template::Gear => "a suit (jacket and pants) skinned to the riders' skeleton, and its record (gear/)",
                Template::Board => "a board skinned to the board's joints, and its record (boards/)",
                Template::Ui => "the main menu replaced by a screen of the template's own (ui/), with its calls",
                Template::Strings => {
                    "four of the game's strings in English, three in German, one of the package's (strings/)"
                }
                Template::Font => "a font of a few Greek, Cyrillic and Polish capitals (fonts/), added as a fallback",
                Template::Script => {
                    "a client script: a gate course of markers with a timer drawn over the HUD (client/, lib/, \
                     markers/; the API's type definitions in types/)"
                }
                Template::Movie => "the boot movie replaced by a test card and a tone of the template's (movies/)",
                Template::Data => {
                    "patches of the game's data (data/): a faster tuck, a longer combo link, and Mount Craddock's \
                     Headshot survive drop with its medals at 250 m / 1 km / 2.5 km (its drop screen's targets and \
                     the medal a run earns); README.md says how to export and check records"
                }
                Template::Map => {
                    "a map of its own (map.toml, maps/course.gltf): a slope, a rail, a spawn, two checkpoints, the \
                     finish, a gate marker and a death volume; README.md says what each node is"
                }
                Template::Gamemode => {
                    "a gamemode (gamemodes/gully_race.toml) racing the map template's course (map.toml, \
                     maps/course.gltf) against gold, silver and bronze times; README.md says what a gamemode states"
                }
                Template::Anim => {
                    "a clip in place of the carve noise (anims/): a sway of the spine, neck, head and arms; README.md \
                     says how to export, animate and check clips"
                }
                Template::Trick => {
                    "an added trick on up-up in the Indy's places (tricks/, anims/, strings/): the Air Walk, 1300 \
                     points; README.md says what a trick carries"
                }
                Template::Scoreboard => {
                    "a server resource: a scoreboard kept by the server (server/) and drawn by every player (client/), \
                     a remote event round trip, the console command `scoreboard`; README.md says how a server runs it"
                }
                Template::Menu => {
                    "a client script at API level 2 (client/init.luau): a menu page of its own, its settings on the \
                     Mods page, an action the player binds, the speed over the ride; the level-2 definitions in \
                     types/, README.md says how to check them"
                }
                _ => "a texture pack; add files to textures/ and name them in resource.toml",
            };
            let root = modtool::new_package(&name, template, &out, &data)?;
            println!("{}: {made}", ssx_core::text::shown_max(&root.to_string_lossy(), ssx_core::text::PATH_CHARS));
        }
        ModCommand::Check { dir, check } => {
            let report = check::check(&dir, &options(&check, &app, &check.data()))?;
            let errors = print_findings(&dir, &report);
            if errors > 0 {
                anyhow::bail!(
                    "{}: {errors} errors",
                    ssx_core::text::shown_max(&dir.to_string_lossy(), ssx_core::text::PATH_CHARS)
                );
            }
        }
        ModCommand::Defs { dir, side, script_check } => {
            let sides: Vec<modtool::defs::Side> = side
                .iter()
                .map(|s| match s {
                    SideArg::Client => modtool::defs::Side::Client,
                    SideArg::Server => modtool::defs::Side::Server,
                })
                .collect();
            for path in modtool::defs::write_defs(&dir, &sides, script_check.as_deref())? {
                println!("{}", ssx_core::text::shown_max(&path.to_string_lossy(), ssx_core::text::PATH_CHARS));
            }
        }
        ModCommand::Pack { dir, out, check } => {
            let (report, packed) = modtool::pack::pack(&dir, out.as_deref(), &options(&check, &app, &check.data()))?;
            let errors = print_findings(&dir, &report);
            let shown =
                |p: &Path| ssx_core::text::shown_max(&p.to_string_lossy(), ssx_core::text::PATH_CHARS).to_string();
            let Some(p) = packed else { anyhow::bail!("{}: {errors} errors: not packed", shown(&dir)) };
            println!(
                "{}: {} files, {} bytes packed into {} bytes, BLAKE3 {}",
                shown(&p.zip),
                p.files,
                p.bytes,
                p.size,
                p.hash
            );
        }
        ModCommand::Rival { dir, event, save, name, character, catchup, start, row, force, check } => {
            let event: ssx_content::ContentId = event.parse().map_err(|e| anyhow::anyhow!("{event:?}: {e}"))?;
            let x = modtool::rival::RivalExport {
                dir: &dir,
                save: &save,
                event: &event,
                name: &name,
                character: &character,
                catchup: &catchup,
                starting_idx: start,
                row,
                force,
            };
            let exported = modtool::rival::export(&x, &options(&check, &app, &check.data()))?;
            print_findings(&dir, &exported.report);
            let Some(done) = exported.kept else {
                anyhow::bail!(
                    "mod check finds {} errors in the package with the rival: nothing is kept",
                    exported.errors
                )
            };
            println!("{}", ssx_core::text::Text::new(done));
        }
        ModCommand::Install { package, replace, disabled } => {
            let done = modtool::install(&package, &app, replace, disabled)?;
            for line in modtool::install_report(&done, &app) {
                println!("{}", ssx_core::text::Text::new(line));
            }
            if let Some((_, aside)) = &done.previous {
                std::fs::remove_dir_all(aside).with_context(|| format!("deleting {}", aside.display()))?;
                println!(
                    "deleted the replaced version ({})",
                    ssx_core::text::shown_max(&aside.to_string_lossy(), ssx_core::text::PATH_CHARS)
                );
            }
        }
    }
    Ok(())
}
