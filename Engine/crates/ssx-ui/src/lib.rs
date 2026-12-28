//! The game's side of the port's Scaleform GFx player (`Docs/research/ui.md` §5; the player is `ssx-gfx`): the native
//! bridge ([`game`]: the HUD, the front end, the port's screens) and the player's file sources over the data folder
//! ([`sources`]: the extracted archives, the packages' movies, the content registry).

pub mod game;
pub mod sources;

// The player's modules under the paths the game's code names them by (`crate::avm1`, `crate::display`, …), as when the
// player was this crate's (pull request #184 moved it to `ssx-gfx`): a crate-private import, not a re-export; other
// crates name `ssx_gfx`.
use ssx_gfx::{author, avm1, display, fallback, fs, geom, image, library, render, text};
