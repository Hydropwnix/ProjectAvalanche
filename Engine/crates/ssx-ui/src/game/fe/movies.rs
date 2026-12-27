use super::*;

impl FrontEnd {
    pub fn queue_movie(&mut self, m: MovieRequest) {
        self.render.saved_hz = self.render.hz;
        self.render.set_rate(MOVIE_HZ);
        if self.movie.is_none() {
            self.movie = Some(m);
            (self.movie_seen, self.movie_end) = (false, false);
            self.movie_serial += 1;
        } else {
            self.movie_queue.push_back(m);
        }
        self.movie_skip = -1;
    }

    pub fn movie_queued(&self) -> bool {
        self.movie.is_some() || !self.movie_queue.is_empty()
    }

    pub fn skip_movie(&mut self, frame: i32) {
        if !self.movie_queued() {
            return;
        }
        if 1 + self.movie_queue.len() != 1 {
            self.stop_movie();
        } else if frame >= MOVIE_SKIP_FROM_FRAME && self.movie_skip < 0 {
            self.note(format!("movie skip at frame {frame}: the stop in 3 render steps (0x823F94F0)"));
            self.movie_skip = 3;
        } else if frame < MOVIE_SKIP_FROM_FRAME {
            self.note(format!("movie skip at frame {frame}: not before frame {MOVIE_SKIP_FROM_FRAME}"));
        }
    }

    pub(super) fn stop_movie(&mut self) {
        match self.movie.as_ref().map(|m| (m.can_stop, m.name.clone())) {
            Some((true, name)) => {
                self.note(format!("movie {name}: stopped"));
                self.movie_stop = true;
            }
            Some((false, name)) => self.note(format!("movie {name}: a stop is asked, it cannot stop")),
            None => {}
        }
    }

    pub fn render_frame(&mut self, dt: f64) {
        for _ in 0..self.render.advance(dt) {
            if std::mem::take(&mut self.render.switching) {
                continue;
            }
            if self.frame_state != frame_state::FrameState::Loading {
                self.movie_update();
            }
        }
    }

    pub(super) fn movie_update(&mut self) {
        if self.movie.is_some() && self.movie_skip >= 0 {
            if self.movie_skip == 0 {
                self.stop_movie();
            }
            self.movie_skip -= 1;
        }
    }

    pub fn movie_finished(&mut self, env: &mut FeEnv) {
        if self.movie.is_some() && !self.movie_seen {
            self.movie_end = true;
            return;
        }
        let Some(m) = self.movie.take() else { return };
        self.note(format!("movie {} over", m.name));
        self.movie = self.movie_queue.pop_front();
        if self.movie.is_none() {
            self.render.set_rate(self.render.saved_hz);
        }
        (self.movie_skip, self.movie_stop) = (-1, false);
        (self.movie_seen, self.movie_end) = (false, false);
        self.movie_serial += 1;
        if m.by == "prelaunch" && m.name == progression::FINAL_TRACK_MOVIE {
            progression::load_to_final_track(self, env);
        }
        self.movie_finished_latch = true;
    }
}

pub const MOVIE_HZ: f32 = 29.97;
pub const RENDER_HZ: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderLoop {
    pub hz: f32,
    period_ns: i64,
    carry_ns: i64,
    since_ns: i64,
    pub saved_hz: f32,
    pub switching: bool,
}

impl Default for RenderLoop {
    fn default() -> Self {
        let mut r =
            RenderLoop { hz: 0.0, period_ns: 0, carry_ns: 0, since_ns: 0, saved_hz: RENDER_HZ, switching: false };
        r.set_rate(RENDER_HZ);
        r
    }
}

impl RenderLoop {
    pub fn set_rate(&mut self, hz: f32) {
        self.hz = hz;
        self.period_ns = (1.0e9_f32 / hz + 0.5_f32) as i64;
    }

    pub fn period_ns(&self) -> i64 {
        self.period_ns
    }

    pub fn advance(&mut self, dt: f64) -> u32 {
        self.since_ns = self.since_ns.saturating_add((dt.max(0.0) * 1.0e9) as i64);
        let mut steps = 0;
        while self.period_ns > 0 && self.carry_ns.saturating_add(self.since_ns) >= self.period_ns {
            let carry = self.carry_ns.saturating_sub(self.period_ns).saturating_add(self.since_ns);
            self.carry_ns = carry.min(self.period_ns);
            self.since_ns = 0;
            steps += 1;
        }
        steps
    }
}

#[cfg(test)]
mod tests;
