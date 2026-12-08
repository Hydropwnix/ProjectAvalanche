use std::sync::atomic::{AtomicBool, Ordering};

// PORT(choice): whether the controller last pressed is a PlayStation one (Sony's USB vendor id), for the mods' own
// menus to name its buttons; the console had one controller of its own and no such question.
static PLAYSTATION: AtomicBool = AtomicBool::new(false);

pub const SONY: u16 = 0x054c;

pub fn set_playstation(on: bool) {
    PLAYSTATION.store(on, Ordering::Relaxed);
}

pub fn playstation() -> bool {
    PLAYSTATION.load(Ordering::Relaxed)
}
