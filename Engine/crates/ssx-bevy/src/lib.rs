//! The game on Bevy as one package (pull request #185): its features, forwarded to the layers (`shader-check`, `net`,
//! `scripts`, `preview-server`), and the tests that check the layers together (`tests/`: every shader set
//! composed, the source tree's rules across the layers' folders, no source tree read at run time). The code is in the
//! layers, bottom up: `ssx-bevy-core` (shared types, the level's scope and schedules, the game's camera projection),
//! `ssx-bevy-render` (terrain, objects, lighting, sky, post, shadows, the materials), `ssx-bevy-ui` (the Scaleform
//! player's GPU side, the globe, movies), `ssx-bevy-audio` (music, sound effects, speech), `ssx-bevy-world` (the ride,
//! the riders, the cameras, the particles, the model views) and `ssx-bevy-shell` (the front end, the levels, the game's
//! HUD flow, the hot reload); `ssx-bevy-net` and `ssx-bevy-script` above them. The programs name the layers.
