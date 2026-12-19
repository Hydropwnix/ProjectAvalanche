use ssx_install::place::Kind;

use crate::app::Launcher;
use crate::folder_words;
use crate::setup_flow::gb;

impl Launcher {
    pub(crate) fn data_folder_words(&self) -> Option<Result<(String, Vec<&'static str>), String>> {
        let folder = self.settings.game_data();
        match &self.data_place.verdict {
            Some((at, Ok(place))) if *at == folder => {
                let warnings = place.warnings.iter().map(|w| folder_words::warning(*w)).collect();
                Some(Ok((format!("About 4.7 GB. {} free on this drive.", gb(place.free)), warnings)))
            }
            Some((at, Err(refusal))) if *at == folder => Some(Err(folder_words::refusal(refusal, Kind::GameData))),
            _ => None,
        }
    }

    pub(crate) fn data_folder_refused(&self) -> bool {
        let folder = self.settings.game_data();
        matches!(&self.data_place.verdict, Some((at, Err(_))) if *at == folder)
    }

    pub(crate) fn viewer_closed(&self) -> bool {
        !self.running()
    }

    pub(crate) fn other_image(&self) -> bool {
        matches!((&self.check, &self.data_disc), (Some(Ok(c)), Some(disc)) if *disc != c.fingerprint)
    }

    pub(crate) fn image_for_unmarked(&self) -> bool {
        matches!(self.check, Some(Ok(_)))
            && matches!(self.data_state, ssx_assets::folder::State::Complete { marked: false, .. })
    }

    pub(crate) fn image_check_text(&self) -> (Option<Result<String, String>>, Option<&'static str>) {
        let check = self.check.as_ref().map(|check| match check {
            Ok(c) => Ok(format!(
                "SSX (2012), Xbox 360 image ({:?} layout, {} files): {} archives, {} movies, {} to read",
                c.layout,
                c.files,
                c.archives.len(),
                c.movies.len(),
                gb(c.archive_bytes() + c.movie_bytes())
            )),
            Err(e) => Err(e.clone()),
        });
        let note = if self.other_image() && self.job.is_none() {
            Some(
                "This image is not the one the folder was set up from: every file that differs from it is written again.",
            )
        } else if self.image_for_unmarked() && self.job.is_none() {
            Some(
                "The folder has no setup marker: Extract compares every file with this image, keeps what matches and \
                 writes the marker.",
            )
        } else {
            None
        };
        (check, note)
    }
}
