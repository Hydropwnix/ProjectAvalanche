//! The port's audio (`Docs/research/audio.md`): the game's sound effects engine — the banks (AEMS), the buses and
//! their plug-ins, the DSP, the speech, the output and its mixer thread — the soundtrack — Pathfinder's scores, the
//! licensed music box, the remixes — and what a scope takes from packages' sounds and music ([`content`]). Out of
//! `ssx-assets` since pull request #184; the disc's sound and music ids, the saves' audio settings and the song table
//! stayed there.

mod audio;
pub mod content;
mod soundtrack;

pub use audio::{
    sfx, sfx_aems, sfx_avalanche, sfx_bus, sfx_dsp, sfx_dsp_remix, sfx_game, sfx_mixer, sfx_override, sfx_queue,
    sfx_stream, sfx_tuna,
};
pub use soundtrack::{
    music, music_script, musicbox, pathfinder, pathfinder_events, remix, remix_runtime, score, track_override,
};
