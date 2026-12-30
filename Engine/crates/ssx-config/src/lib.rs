//! The port's shared settings, out of `ssx-assets` since pull request #184: the launcher, the game's shell and its
//! Options share them.

// the game window's display settings and monitors (round display1)
pub mod display;
// an event link handed to the running game (round rnjoin1)
pub mod handover;
// the packages' menus' keys and recent colours (API level 2, modui1): settings.json's `mod_keys`, `mod_colours`
#[cfg(feature = "content")]
pub mod mod_menus;
// what the player was told the client mods can do (API level 2, modapi1): settings.json's `mods_told`
#[cfg(feature = "content")]
pub mod mods_told;
// the port's options of the game's flow (range movies, PR #72): the launcher, the game's flags and its Options
pub mod port_options;
// the launcher's settings.json, written by the launcher and the game one writer at a time (round display1)
pub mod settings_file;
