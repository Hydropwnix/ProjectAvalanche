use std::collections::BTreeMap;

use super::{Checked, Severity};
use crate::id::ContentId;
use crate::manifest::MANIFEST_FILE;
use crate::movie::{self, Limits, Walked};
use crate::path::PackageTree;

#[derive(Default)]
pub struct MovieFiles {
    pub movies: BTreeMap<ContentId, (String, Walked)>,
}

// PORT(choice): `mod check` warns about a package that replaces the boot movie or the attract movie: with the port's
// front-end layer the game starts with the Project Avalanche intro and its boot asks for neither (the restart's launch
// data, round paintro3; the coordinator's decision of 2026-12-27), so such a replacement is never seen but with the
// test switch `--classic-front-end`. The console's boot logo plays `boot_movie_eng` at every start (0x8260DBD0) and
// `intromovie` after 30 s on the start screen (0x8260DAD8).
const NOT_SHOWN: [(&str, &str); 2] =
    [("boot_movie_eng", "the boot movie"), ("intromovie", "the start screen's attract movie")];

pub(super) fn check_entry(c: &mut Checked, tree: &PackageTree, id: &ContentId, f: &str, at: (usize, usize)) {
    if id.namespace() == "ssx"
        && let Some((_, what)) = NOT_SHOWN.iter().find(|(name, _)| id.path() == *name)
    {
        let message = format!(
            "{id}: not shown: {what} is never played: Project Avalanche starts with its own intro (only the test \
             switch `avalanche-game --classic-front-end` plays the disc's boot)"
        );
        c.push(Severity::Warning, MANIFEST_FILE, at, message);
    }
    if !f.to_ascii_lowercase().ends_with(".webm") {
        c.push(
            Severity::Error,
            MANIFEST_FILE,
            at,
            format!("{id}: {f}: a movie is WebM (.webm: AV1 video, Vorbis audio)"),
        );
        return;
    }
    let limits = Limits::default();
    let walked = tree
        .open_read(f, limits.max_file_bytes)
        .map_err(|e| e.to_string())
        .and_then(|(file, len)| movie::walk(file, len, &limits).map_err(|e| e.to_string()));
    match walked {
        Ok(w) => {
            let i = &w.info;
            let audio = i.audio.as_ref().map_or("no sound".to_string(), |a| {
                format!("Vorbis, {} channels at {} Hz, {} packets", a.channels, a.rate, w.audio_packets)
            });
            let message = format!(
                "{id}: WebM: AV1 {} × {}, {:.3} s, {} pictures ({} key frames; the largest unit {} bytes); {audio}",
                i.video.width,
                i.video.height,
                i.duration_seconds(),
                w.pictures,
                w.keyframes,
                w.largest_video_block
            );
            c.push(Severity::Note, f, (0, 0), message);
            c.movies.movies.insert(id.clone(), (f.to_string(), w));
        }
        Err(e) => c.push(Severity::Error, MANIFEST_FILE, at, format!("{id}: {f}: {e}")),
    }
}
