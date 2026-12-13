use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSpan {
    pub start: Duration,
    pub end: Duration,
    pub step: Duration,
}

impl FrameSpan {
    fn longer_than_a_step(self) -> bool {
        self.end.saturating_sub(self.start) > self.step
    }
}

// PORT(choice): a poll reads of each button a state the button had while its frame's input came in: the state the
// frame left, after the frame's states that no poll has read and that may have lasted a whole step (the state the frame
// ended, begun more than a step before the frame's end; the states inside a frame longer than a step), one per poll; a
// state that ended before the poll's frame is not read later. The console has no events: each 30 Hz step polls the pads
// once (`XamInputGetState` through 0x8317ACD8; 0x82BD6CF0 at 0x823D2FE8 in `FSGameSimulationBE_Step`, at 0x823D4D7C /
// 0x823D4E54 in the front end's frame state 0x823D4C80) on its own thread at a period of wall time (0x83047120,
// 0x83046C48; at most one catch-up step, 0x83046CE8) and takes the edges against the last poll (0x82BD6F50, the UI
// manager's pad handler 0x82576760), so it sees the state at the poll's moment: a press of a step or longer always, a
// shorter one when the poll falls in it, a turbo at the poll's beat. The port's input comes once a drawn frame (Bevy
// 0.20's key and pad events carry no time) and its polls run in bursts at the frames' starts, so a poll's moment is
// only known to lie in its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poll {
    read: bool,
    now: bool,
    seen: bool,
    since: Duration,
    next: bool,
    due: u8,
}

impl Poll {
    pub fn at(state: bool, at: Duration) -> Self {
        Poll { read: state, now: state, seen: true, since: at, next: state, due: 0 }
    }

    pub fn read(&self) -> bool {
        self.read
    }

    pub fn state(&self) -> bool {
        self.now
    }

    pub fn observe(&mut self, now: bool, pressed: bool, released: bool, span: FrameSpan) {
        let start = self.now;
        let flips: u8 = match (start != now, pressed && released) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        };
        if flips == 0 {
            self.due = 0;
            return;
        }
        let ended = !self.seen && span.end.saturating_sub(self.since) > span.step;
        let inside = if span.longer_than_a_step() { flips - 1 } else { 0 };
        (self.next, self.due) = if ended { (start, 1 + inside) } else { (!start, inside) };
        (self.now, self.seen, self.since) = (now, false, span.start);
    }

    pub fn changed(&mut self, now: bool, span: FrameSpan) {
        if now != self.now {
            (self.now, self.seen, self.since) = (now, false, span.start);
        }
    }

    pub fn step(&mut self) -> bool {
        if self.due > 0 && self.next == self.read {
            (self.next, self.due) = (!self.next, self.due - 1);
        }
        if self.due > 0 {
            (self.read, self.next, self.due) = (self.next, !self.next, self.due - 1);
        } else {
            (self.read, self.seen) = (self.now, true);
        }
        self.read
    }
}

impl Default for Poll {
    fn default() -> Self {
        Poll::at(false, Duration::ZERO)
    }
}
