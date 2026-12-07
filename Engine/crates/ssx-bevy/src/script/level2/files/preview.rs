//! The Enhanced Menus game update: a still of a package's video, kept beside it as a picture of the package's own
//! (`<video>-preview`, a PNG at most 384 wide) so a menu row can show what the video is (a row's picture is a texture
//! or a picture, never a video). Made with ffmpeg, when it's installed, when a video is picked and when one is in use
//! (one picked before this update); none without it. Runs on a thread of its own (the game keeps going).

use std::path::Path;

use ssx_content::user::{FileKind, UserFolder, name_from};

/// The name of the still kept for the video `movie`.
pub(super) fn name_of(movie: &str) -> String {
    name_from(&format!("{movie}-preview"))
}

/// Makes the still of the package's video `movie` when it has none: true when one was made.
pub(super) fn ensure(root: &Path, package: &str, movie: &str) -> Result<bool, String> {
    let folder = UserFolder::open(root, package)?;
    let name = name_of(movie);
    if folder.list(FileKind::Image)?.find(&name).is_some() {
        return Ok(false);
    }
    let file = folder.list(FileKind::Movie)?.find(movie).map(|f| f.file.clone()).ok_or("no such video")?;
    let video = folder.path(Some(FileKind::Movie)).join(file);
    let still = super::convert::still(&video)?;
    let taken = super::check::take_as(root, package, FileKind::Image, &still, "png", name);
    let _ = std::fs::remove_file(&still);
    taken.map(|_| true)
}
