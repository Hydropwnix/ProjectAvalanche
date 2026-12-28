//! The materials of what the world draws, kept with the renderer so that the shell's shader check and the
//! materials' pipelines build without the world (pull request #185): the riders' ([`character`]) and the ghosts'
//! ([`ghost`]), the helicopter's translucent parts ([`heli`]), the snowballs' ([`snow`]) and the player's shadow test
//! ([`shadow_query`]). Each keeps its shader's embedded path from before the split (`ssx_bevy/rider/…`,
//! `ssx_bevy/ride/…`, `ssx_bevy/particles/…`).

pub mod character;
pub mod ghost;
pub mod heli;
pub mod shadow_query;
pub mod snow;
