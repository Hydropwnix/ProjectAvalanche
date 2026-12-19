use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use ssx_assets::app_folder::backup;
use ssx_assets::folder;
use ssx_assets::setup::{self, DiscCheck};
use ssx_core::output::{Keep, Stream};

use crate::settings::Settings;

// PORT(choice): 0 set up, 1 the setup stopped, 2 the command line (the launcher's own code for it), 3 the app folder, 4
// no --game and not set up, 5 not the disc, 6 another setup in the folder: one code per thing a script or
// RecompLauncher does something different about. The console had no setup step.
pub mod exit {
    pub const SET_UP: i32 = 0;
    pub const FAILED: i32 = 1;
    pub const COMMAND_LINE: i32 = 2;
    pub const APP_FOLDER: i32 = 3;
    pub const NEEDS_DISC: i32 = 4;
    pub const NOT_THE_DISC: i32 = 5;
    pub const BUSY: i32 = 6;
}

pub const EXIT_CODES: [(i32, &str); 7] = [
    (exit::SET_UP, "the game data is set up"),
    (exit::FAILED, "the setup stopped (the reason on stderr; it resumes)"),
    (exit::COMMAND_LINE, "the command line was refused"),
    (exit::APP_FOLDER, "the app folder cannot be used"),
    (exit::NEEDS_DISC, "no --game, and the game data is not set up"),
    (exit::NOT_THE_DISC, "the image cannot be read or is not the SSX (2012) disc"),
    (exit::BUSY, "another setup writes into the game data folder"),
];

pub fn run(game: Option<&Path>) -> i32 {
    let mut out = Progress::new();
    let app = match ssx_assets::app_folder::checked() {
        Ok(app) => app,
        Err(e) => {
            ssx_core::eprintln!("error: {e}");
            return exit::APP_FOLDER;
        }
    };
    match backup::before_start(&app.path) {
        Ok(backup::Before::Made(made)) => ssx_core::eprintln!("note: {}", crate::backup::made_line(&made)),
        Ok(_) => {}
        Err(stopped) => {
            ssx_core::eprintln!("error: your saves and settings could not be copied to a backup first: {stopped}");
            return exit::FAILED;
        }
    }
    let settings = Settings::load();
    for note in &settings.notes {
        ssx_core::eprintln!("note: {note}");
    }
    let data = settings.game_data();
    let Some(iso) = game else {
        let state = folder::state(&data);
        if state.is_complete() {
            out.line(1.0, "The game data is set up");
            return exit::SET_UP;
        }
        ssx_core::eprintln!(
            "error: the game data in {}: {state}. --prepare --game <the SSX (2012) disc image> sets it up",
            data.display()
        );
        return exit::NEEDS_DISC;
    };
    out.line(0.0, "Checking the disc image");
    let check = match setup::inspect(iso) {
        Ok(check) => check,
        Err(e) => {
            ssx_core::eprintln!("error: {e:#}");
            return exit::NOT_THE_DISC;
        }
    };
    if set_up_from(&data, &check) {
        remember(iso);
        out.line(1.0, "The game data is set up already");
        return exit::SET_UP;
    }
    let cancel = AtomicBool::new(false);
    let result = setup::run(iso, &data, &cancel, &mut |p| {
        let fraction = if p.bytes_total == 0 { 0.0 } else { p.bytes_done as f64 / p.bytes_total as f64 };
        out.step(fraction, &p.archive, p.files_done, p.files_total);
    });
    match result {
        Ok(summary) => {
            let state = folder::state(&data);
            if !state.is_complete() {
                ssx_core::eprintln!("error: the setup ended, and the game data is not complete: {state}");
                return exit::FAILED;
            }
            remember(iso);
            let line = format!(
                "The game data is set up: {} files written, {} kept",
                summary.members_written + summary.movies_written,
                summary.members_kept + summary.movies_kept
            );
            out.line(1.0, &line);
            exit::SET_UP
        }
        Err(e) if e.is::<setup::Busy>() => {
            ssx_core::eprintln!("error: {e}");
            exit::BUSY
        }
        Err(e) => {
            ssx_core::eprintln!("error: the setup stopped: {e:#}");
            exit::FAILED
        }
    }
}

fn set_up_from(data: &Path, check: &DiscCheck) -> bool {
    let Some(marker) = setup::read_marker(data) else { return false };
    marker["fingerprint"].as_str() == Some(check.fingerprint.as_str())
        && marker["iso_size"].as_u64() == Some(check.image_size)
        && folder::state(data).is_complete()
}

fn remember(iso: &Path) {
    let Some(text) = iso.to_str() else {
        ssx_core::eprintln!("note: the image's path is not UTF-8: Repair will ask for the image again");
        return;
    };
    let result = ssx_assets::settings_file::update_object(&Settings::path(), |m| {
        m.insert("iso".to_owned(), serde_json::Value::String(text.to_owned()));
        Ok(())
    });
    if let Err(e) = result {
        ssx_core::eprintln!("note: the image was not remembered for Repair: {e}");
    }
}

struct Progress {
    last: Option<(f64, Instant)>,
    archive: String,
    closed: bool,
}

// PORT(choice): a progress line when the setup has come 0.5 % further, at a new archive or after 2 s, so a 4.7 GB
// setup says at most about 200 lines plus one a 2 s; the console read its disc itself and had no setup step.
const STEP: f64 = 0.005;
const QUIET: Duration = Duration::from_secs(2);

impl Progress {
    fn new() -> Self {
        Progress { last: None, archive: String::new(), closed: false }
    }

    fn step(&mut self, fraction: f64, archive: &str, files: usize, total: usize) {
        let due = match self.last {
            None => true,
            Some((at, when)) => fraction - at >= STEP || when.elapsed() >= QUIET || archive != self.archive,
        };
        if due {
            self.archive = archive.to_owned();
            self.line(fraction.min(0.999), &format!("Extracting {archive}: {files} of {total} files"));
        }
    }

    fn line(&mut self, fraction: f64, text: &str) {
        self.last = Some((fraction, Instant::now()));
        if self.closed {
            return;
        }
        let text = ssx_core::text::shown(text).to_string();
        let bytes = format!("progress {fraction:.3} {text}\n").into_bytes();
        if ssx_core::output::line(Stream::Out, Keep::Always, bytes).is_err() {
            self.closed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_once() {
        let codes: std::collections::BTreeSet<_> = EXIT_CODES.iter().map(|(c, _)| *c).collect();
        assert_eq!(codes.into_iter().collect::<Vec<_>>(), (0..=6).collect::<Vec<_>>());
    }

    #[test]
    fn progress_lines_come_at_each_step_and_archive() {
        let mut p = Progress::new();
        p.closed = true;
        p.step(0.0, "data0", 0, 10);
        let first = p.last.unwrap().1;
        p.step(0.001, "data0", 1, 10);
        assert_eq!(p.last.unwrap().1, first, "less than a step: no line");
        p.step(0.006, "data0", 2, 10);
        assert_eq!(p.last.unwrap().0, 0.006);
        p.step(0.007, "data1", 2, 10);
        assert_eq!((p.last.unwrap().0, p.archive.as_str()), (0.007, "data1"));
        p.step(1.0, "data1", 10, 10);
        assert!(p.last.unwrap().0 < 1.0, "1 is said only when the folder is set up");
    }
}
