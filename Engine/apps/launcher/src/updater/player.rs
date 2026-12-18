use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ssx_assets::app_folder::backup::{self, Build};
use ssx_assets::app_folder::{self, dev};
use ssx_assets::content::mods::ENABLED_FILE;
use ssx_assets::profiles::{LIST_FILE, PROFILES_DIR};
use ssx_assets::setup::MARKER;
use ssx_files::newer::Syntax;
use ssx_update::list::{BuildList, Data};
use ssx_update::types::Line;
use ssx_update::updater::Host;

const SETTINGS: &str = app_folder::copy_in::SETTINGS;

#[derive(Clone, Debug)]
pub struct Player {
    app: PathBuf,
    normal: PathBuf,
}

impl Player {
    pub fn this() -> Self {
        let app = app_folder::path();
        let normal = app_folder::current().as_ref().ok().and_then(|folder| folder.dev_copy_of.clone());
        Self { normal: normal.or_else(|| copied_from(&app)).unwrap_or_else(|| app.clone()), app }
    }

    #[cfg(test)]
    pub fn at(app: &Path) -> Self {
        Self { app: app.to_path_buf(), normal: app.to_path_buf() }
    }

    fn folder_of(&self, list: &BuildList) -> PathBuf {
        match list.line {
            Line::Dev => dev::of(&self.normal),
            Line::Stable => self.normal.clone(),
        }
    }

    pub fn copy_for(&self, list: &BuildList) -> Option<u64> {
        let offer = (list.line == Line::Dev).then(|| dev::offer(&self.normal)).flatten()?;
        Some(offer.items.iter().map(|found| found.bytes).sum())
    }

    pub fn folder(&self) -> &Path {
        &self.normal
    }
}

fn copied_from(app: &Path) -> Option<PathBuf> {
    (dev::is_copy(app) && app.file_name()? == dev::FOLDER).then(|| app.parent().map(Path::to_path_buf))?
}

impl Host for Player {
    fn data(&self, list: &BuildList) -> BTreeMap<Data, u64> {
        let app = Some(self.folder_of(list)).filter(|folder| folder.is_dir()).unwrap_or_else(|| self.normal.clone());
        let number = |syntax: Syntax, path: PathBuf| {
            path.is_file().then(|| syntax.number_in(&path).and_then(|n| u64::try_from(n).ok()).unwrap_or(1))
        };
        let profiles = app.join(PROFILES_DIR);
        let folders = std::fs::read_dir(&profiles).into_iter().flatten().flatten().map(|entry| entry.path());
        let records = folders.map(|folder| folder.join("ssxvprofile.mods.toml"));
        let profiles = records.chain([profiles.join(LIST_FILE)]).filter_map(|path| number(Syntax::Toml, path)).max();
        let found = [
            (Data::Profiles, profiles),
            (Data::Settings, number(Syntax::Json, app.join(SETTINGS))),
            (Data::Mods, number(Syntax::Toml, app.join(ENABLED_FILE))),
            (Data::GameData, number(Syntax::Json, game_data(&app).join(MARKER))),
        ];
        found.into_iter().filter_map(|(kind, number)| Some((kind, number?))).collect()
    }

    fn back_up(&self, list: &BuildList) -> Result<(), String> {
        let next = Build { version: list.id.version.to_string(), number: Some(list.id.build) };
        let goes_to = self.folder_of(list);
        if let Some(made) = backup::before_update(&self.app, &next, goes_to == self.app)? {
            ssx_core::eprintln!("note: your saves and settings were copied to {}/{}", backup::BACKUPS_DIR, made.name);
        }
        if list.line == Line::Dev { dev::make(&self.normal, &next, &|_| {}) } else { Ok(()) }
    }
}

fn game_data(app: &Path) -> PathBuf {
    let settings = ssx_assets::settings_file::read_object(&app.join(SETTINGS)).unwrap_or_default();
    let named = settings.get("game_data").and_then(|value| value.as_str()).map(PathBuf::from);
    named.unwrap_or_else(|| app.join(app_folder::copy_in::GAME_DATA))
}

#[cfg(test)]
mod tests {
    use ssx_update::testkit::disk::Scratch;
    use ssx_update::testkit::tree::{Build as TestBuild, write};

    use super::*;

    fn list(version: &str, build: u16) -> BuildList {
        TestBuild::new(version, build, &[("project-avalanche", b"launcher", "core")]).list
    }

    #[test]
    fn the_formats_and_the_copies_are_those_of_the_builds_folder() {
        let scratch = Scratch::new("player");
        let app = scratch.path().join("app");
        let id = "00000000000000a1";
        let files = [
            ("settings.json", r#"{"fxaa": false}"#),
            ("mods.toml", "format = 2\n"),
            ("Profiles/profiles.toml", "format = 1\n"),
            ("GameData/setup.json", r#"{"format": 2}"#),
        ];
        for (name, text) in files {
            write(&app.join(name), text.as_bytes(), false);
        }
        write(&app.join("Profiles").join(id).join("ssxvprofile.mods.toml"), b"format = 3\n", false);
        let player = Player::at(&app);
        let (release, dev_build) = (list("0.5.1", 221), list("0.6.0-dev", 230));
        let numbers = |player: &Player, list: &BuildList| player.data(list).into_values().collect::<Vec<_>>();
        let all = BTreeMap::from([(Data::Profiles, 3), (Data::Settings, 1), (Data::Mods, 2), (Data::GameData, 2)]);
        assert_eq!(player.data(&release), all);
        assert_eq!(player.data(&dev_build), all, "what its copy will hold");
        assert!(player.copy_for(&release).is_none() && player.copy_for(&dev_build).unwrap() > 0);
        player.back_up(&dev_build).unwrap();
        assert_eq!(backup::list(&app).len(), 1);
        assert!(dev::is_copy(&app.join("Dev")) && player.copy_for(&dev_build).is_none());
        write(&app.join("Dev/mods.toml"), b"format = 7\n", false);
        assert_eq!(player.data(&dev_build)[&Data::Mods], 7);
        assert_eq!(numbers(&player, &release), all.into_values().collect::<Vec<_>>());
        assert_eq!(player.data(&dev_build)[&Data::GameData], 2, "the same game data");
        assert_eq!(copied_from(&app.join("Dev")), Some(app.clone()));
        let on_dev = Player { app: app.join("Dev"), normal: app.clone() };
        on_dev.back_up(&release).unwrap();
        assert_eq!((backup::list(&app).len(), backup::list(&app.join("Dev")).len()), (1, 1));
        assert!(
            Player { app: scratch.path().join("new"), normal: scratch.path().join("new") }.data(&release).is_empty()
        );
    }
}
