//! A port addition: whether the controller last pressed is a PlayStation one (its button pictures the
//! PlayStation's: the game's menus' and HUD's, and the mods' menus' through `isPlayStationController`).
use std::sync::atomic::{AtomicBool, Ordering};

static PLAYSTATION: AtomicBool = AtomicBool::new(false);

pub fn set_playstation(on: bool) {
    PLAYSTATION.store(on, Ordering::Relaxed);
}

pub fn playstation() -> bool {
    PLAYSTATION.load(Ordering::Relaxed)
}
