use ssx_assets::display::WindowMode;

pub const SURFACE_WAIT: u32 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TakenOut {
    pub exclusive: bool,
    pub borderless: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Retry(WindowMode),
    TakeOut(WindowMode),
}

// PORT(choice): a window surface that failed is made again once in the same mode (after `SETTLE`, 1 s: a display's
// video mode change kept a player's window from answering for 0.8 s); a second failure in that mode before any new
// surface has passed its first frame takes the mode out for the session: exclusive fullscreen → borderless fullscreen
// on the same monitor → a window. A window's second failure stops the renderer and ends the game in order (the
// error's line, the writers first). `settings.json` keeps the player's mode (the next start tries it again); the
// Options offer only what is left; the player is told in the docks when a mode is taken out. The console had one
// display and no window.
#[derive(Debug, Default)]
pub struct SurfaceSteps {
    pub taken: TakenOut,
    retried: Option<WindowMode>,
    answering: bool,
    passed: u32,
    due: Option<f64>,
    pub notice: Option<WindowMode>,
}

impl SurfaceSteps {
    pub fn saw_passed(&mut self, passed: u32) -> bool {
        if passed != self.passed {
            self.passed = passed;
            self.retried = None;
            self.answering = false;
        }
        self.passed > 0
    }

    pub fn failed(&mut self, mode: WindowMode, now: f64) -> Step {
        self.due = Some(now);
        self.answering = true;
        if self.retried != Some(mode) || mode == WindowMode::Windowed {
            self.retried = Some(mode);
            return Step::Retry(mode);
        }
        match mode {
            WindowMode::Exclusive => self.taken.exclusive = true,
            WindowMode::Borderless => self.taken.borderless = true,
            WindowMode::Windowed => {}
        }
        self.retried = None;
        self.notice = Some(mode);
        Step::TakeOut(mode)
    }

    pub fn open(&self, mode: WindowMode) -> bool {
        !(mode == WindowMode::Windowed && self.retried == Some(WindowMode::Windowed))
    }

    pub fn ask_due(&mut self, now: f64, changed_at: f64, settle: f64) -> bool {
        let Some(at) = self.due else { return false };
        if now - at.max(changed_at) < settle {
            return false;
        }
        self.due = None;
        true
    }

    pub fn answering(&self) -> bool {
        self.answering
    }
}
