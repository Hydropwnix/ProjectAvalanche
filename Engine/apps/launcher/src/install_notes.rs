use std::path::Path;

use ssx_assets::app_folder::{AppFolder, Source};
use ssx_core::layout::Layout;
use ssx_install::{listed, note};
use ssx_update::disk::Real;

pub fn at_start(folder: &AppFolder) {
    let Ok(layout) = Layout::this() else { return };
    let root = layout.root();
    match listed::bring_up_to_date(&listed::key(), root, ssx_core::build::VERSION, listed::program_bytes(root)) {
        Ok(_) => {}
        Err(e) => ssx_core::eprintln!("note: the entry under \"Installed apps\" was not brought up to date: {e}"),
    }
    let player = folder.dev_copy_of.as_deref().unwrap_or(&folder.path);
    if !folder.recomplauncher
        && leaves_a_note(folder.source, ssx_core::build::this().number(), root)
        && let Err(e) = note::write(player, root, &Real)
    {
        ssx_core::eprintln!("note: {}: {e}", player.join(note::FILE).display());
    }
}

// PORT(choice): the note installed-at.json in the player's folder names the install folder of a published build that
// uses the system's per-user folder; Setup offers that folder. A console game was installed by its dashboard.
fn leaves_a_note(source: Source, number: Option<u16>, root: &Path) -> bool {
    source == Source::System && number.is_some() && root.is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_published_build_in_the_players_folder_leaves_a_note() {
        let root = std::env::temp_dir();
        assert!(leaves_a_note(Source::System, Some(216), &root));
        assert!(!leaves_a_note(Source::System, None, &root), "a local build");
        for source in [Source::Home, Source::Portable, Source::RecompLauncherEnv, Source::RecompLauncherFolder] {
            assert!(!leaves_a_note(source, Some(216), &root), "{source:?}");
        }
        assert!(!leaves_a_note(Source::System, Some(216), Path::new("relative")));
    }
}
