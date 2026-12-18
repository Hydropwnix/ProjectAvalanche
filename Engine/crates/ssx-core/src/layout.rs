use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const APP_FOLDER: &str = "app";
pub const LAUNCHER: &str = if cfg!(windows) { "Project Avalanche.exe" } else { "project-avalanche" };
pub const GAME: &str = "avalanche-game";
pub const PROGRAMS: [&str; 9] = [
    GAME,
    "avalanche-movie",
    "avalanche-movie-probe",
    "avalanche-server",
    "asset-viewer",
    "ssx-assets",
    "ssx-script-check",
    "ssx-map-check",
    "ssx-shader-check",
];

pub fn file_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    root: PathBuf,
    files: PathBuf,
}

impl Layout {
    // PORT(choice): told by what is there, from the running program's own path alone: the launcher is the one file of a
    // build outside `app`, and a folder `app` counts only with the game in it or with no game beside the launcher, so a
    // new build unpacked over an older flat one starts its own game, never the old one. No list of folders to try, no
    // PATH and no variable: a mod's or a link's process environment cannot name a program to start. The console's game
    // was one program on its disc.
    pub fn of(exe: &Path) -> Self {
        let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        if exe.file_stem().and_then(OsStr::to_str).is_some_and(is_program) {
            let root = match dir.parent() {
                Some(up) if is_app(&dir) && is_file(&up.join(LAUNCHER)) && !is_file(&dir.join(LAUNCHER)) => up.into(),
                _ => dir.clone(),
            };
            return Self { root, files: dir };
        }
        let app = dir.join(APP_FOLDER);
        let game = file_name(GAME);
        let files = match app.is_dir() && (is_file(&app.join(&game)) || !is_file(&dir.join(&game))) {
            true => app,
            false => dir.clone(),
        };
        Self { root: dir, files }
    }

    pub fn this() -> &'static Result<Self, String> {
        static THIS: OnceLock<Result<Layout, String>> = OnceLock::new();
        THIS.get_or_init(|| {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            match exe.parent() {
                Some(dir) if dir.is_absolute() => Ok(Self::of(&exe)),
                _ => Err("the program's path has no folder".to_owned()),
            }
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn files(&self) -> &Path {
        &self.files
    }

    pub fn has_app_folder(&self) -> bool {
        self.files != self.root
    }

    pub fn program(&self, name: &str) -> PathBuf {
        self.files.join(file_name(name))
    }
}

pub fn program(name: &str) -> PathBuf {
    Layout::this().as_ref().map(|layout| layout.program(name)).unwrap_or_default()
}

fn is_program(stem: &str) -> bool {
    PROGRAMS.contains(&stem.strip_suffix(" (deleted)").unwrap_or(stem))
}

fn is_app(dir: &Path) -> bool {
    let name = dir.file_name().unwrap_or_default();
    if cfg!(windows) { name.eq_ignore_ascii_case(APP_FOLDER) } else { name == APP_FOLDER }
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str, files: &[&str]) -> Self {
            let dir = std::env::temp_dir().join(format!("ssx-core layout-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            for file in files {
                let path = dir.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, b"x").unwrap();
            }
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn flat() -> Vec<String> {
        PROGRAMS.map(file_name).into_iter().chain([LAUNCHER.to_owned(), "fonts/a.ttf".to_owned()]).collect()
    }

    fn in_app() -> Vec<String> {
        let files = PROGRAMS.map(file_name).into_iter().chain(["fonts/a.ttf".to_owned()]);
        files.map(|f| format!("{APP_FOLDER}/{f}")).chain([LAUNCHER.to_owned()]).collect()
    }

    fn strs(files: &[String]) -> Vec<&str> {
        files.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_flat_installation_has_everything_beside_every_program() {
        let s = Scratch::new("flat", &strs(&flat()));
        for exe in PROGRAMS.map(file_name).iter().map(String::as_str).chain([LAUNCHER]) {
            let layout = Layout::of(&s.0.join(exe));
            assert_eq!((layout.root(), layout.files()), (s.0.as_path(), s.0.as_path()), "{exe}");
            assert!(!layout.has_app_folder());
            for program in PROGRAMS {
                assert!(layout.program(program).is_file(), "{exe} finds {program}");
            }
        }
    }

    #[test]
    fn with_an_app_folder_everything_but_the_launcher_is_in_it() {
        let s = Scratch::new("app", &strs(&in_app()));
        let app = s.0.join(APP_FOLDER);
        let programs = PROGRAMS.map(|p| app.join(file_name(p)));
        for exe in programs.iter().cloned().chain([s.0.join(LAUNCHER)]) {
            let layout = Layout::of(&exe);
            assert_eq!((layout.root(), layout.files()), (s.0.as_path(), app.as_path()), "{}", exe.display());
            assert!(layout.has_app_folder());
            for program in PROGRAMS {
                assert!(layout.program(program).is_file(), "{} finds {program}", exe.display());
            }
        }
    }

    #[test]
    fn a_running_programs_replaced_file_is_still_its_own() {
        let s = Scratch::new("deleted", &strs(&in_app()));
        let layout = Layout::of(&s.0.join(APP_FOLDER).join("avalanche-game (deleted)"));
        assert_eq!(layout.root(), s.0);
        assert!(!is_program("project-avalanche") && !is_program("avalanche-game2"));
    }

    #[test]
    fn a_neighbour_has_an_absolute_path() {
        let path = program(GAME);
        assert!(path.is_absolute() && path.ends_with(file_name(GAME)), "{}", path.display());
    }

    #[test]
    fn a_missing_program_is_not_looked_for_elsewhere() {
        let s = Scratch::new("missing", &[LAUNCHER, "app/fonts/a.ttf"]);
        let layout = Layout::of(&s.0.join(LAUNCHER));
        assert_eq!(layout.program("avalanche-server"), s.0.join("app").join(file_name("avalanche-server")));
        let up = Scratch::new("above", &[&file_name(GAME), &format!("inner/{LAUNCHER}")]);
        let layout = Layout::of(&up.0.join("inner").join(LAUNCHER));
        assert_eq!(layout.program(GAME), up.0.join("inner").join(file_name(GAME)));
        assert!(!layout.program(GAME).exists());
    }

    #[test]
    fn the_game_decides_between_both() {
        let game = file_name(GAME);
        let s = Scratch::new("stray", &[LAUNCHER, &game, "app/notes.txt"]);
        assert_eq!(Layout::of(&s.0.join(LAUNCHER)).files(), s.0);
        let s = Scratch::new("over", &[LAUNCHER, &game, &format!("app/{game}")]);
        assert_eq!(Layout::of(&s.0.join(LAUNCHER)).files(), s.0.join("app"));
        assert_eq!(Layout::of(&s.0.join("renamed")).files(), s.0.join("app"));
        let s = Scratch::new("file", &[LAUNCHER, "app"]);
        assert_eq!(Layout::of(&s.0.join(LAUNCHER)).files(), s.0);
    }

    #[test]
    fn a_flat_installation_called_app() {
        let game = file_name(GAME);
        let s = Scratch::new("called", &[&format!("app/{LAUNCHER}"), &format!("app/{game}"), LAUNCHER]);
        let app = s.0.join("app");
        let layout = Layout::of(&app.join(&game));
        assert_eq!((layout.root(), layout.files()), (app.as_path(), app.as_path()));
        let s = Scratch::new("alone", &[&format!("app/{game}")]);
        assert_eq!(Layout::of(&s.0.join("app").join(&game)).root(), s.0.join("app"));
    }
}
