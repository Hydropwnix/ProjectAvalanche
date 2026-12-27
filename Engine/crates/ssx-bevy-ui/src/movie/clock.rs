const FRAME_JITTER: f64 = 0.25;
const RECENT: usize = 31;
const PERIOD_NEAR: f64 = 0.1;
const ERROR_TAU_S: f64 = 0.2;
const GAIN: f64 = 2.0;
const SLEW_MAX: f64 = 0.05;
pub const RESYNC_S: f64 = 0.2;

#[derive(Clone, Copy, Debug, Default)]
pub struct Sync {
    pub frames: u64,
    sum: f64,
    sum_abs: f64,
    pub max_abs: f64,
    pub resyncs: u64,
}

impl Sync {
    pub fn add(&mut self, d: f64) {
        self.frames += 1;
        self.sum += d;
        self.sum_abs += d.abs();
        self.max_abs = self.max_abs.max(d.abs());
    }

    pub fn mean(&self) -> f64 {
        if self.frames == 0 { 0.0 } else { self.sum / self.frames as f64 }
    }

    pub fn mean_abs(&self) -> f64 {
        if self.frames == 0 { 0.0 } else { self.sum_abs / self.frames as f64 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct VoiceClock {
    t: Option<f64>,
    period: Option<f64>,
    recent: [f64; RECENT],
    recent_at: usize,
    recent_len: usize,
    error: f64,
    voice: f64,
    still: f64,
    held: bool,
    pub sync: Sync,
}

impl VoiceClock {
    pub fn period(&self) -> Option<f64> {
        self.period
    }

    pub fn voice(&self) -> f64 {
        self.voice
    }

    pub fn is_steady(&self, dt: f64) -> bool {
        self.period.is_some_and(|p| (dt - p).abs() <= FRAME_JITTER * p)
    }

    fn frame_time(&mut self, dt: f64) -> f64 {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if dt > 0.0 {
            self.recent[self.recent_at] = dt;
            self.recent_at = (self.recent_at + 1) % RECENT;
            self.recent_len = (self.recent_len + 1).min(RECENT);
            let mut sorted = self.recent;
            let filled = &mut sorted[..self.recent_len];
            filled.sort_by(f64::total_cmp);
            let median = filled[self.recent_len / 2];
            let near = filled.iter().filter(|&&d| (d - median).abs() <= PERIOD_NEAR * median);
            let (sum, n) = near.fold((0.0, 0u32), |(s, n), d| (s + d, n + 1));
            self.period = Some(sum / f64::from(n));
        }
        match self.period {
            Some(p) if self.is_steady(dt) => p,
            _ => dt,
        }
    }

    pub fn step(&mut self, dt: f64, voice: f64) -> f64 {
        let ft = self.frame_time(dt);
        let Some(t) = self.t else {
            self.t = Some(voice);
            self.voice = voice;
            self.error = 0.0;
            return voice;
        };
        if voice == self.voice {
            self.still += ft;
        } else {
            self.voice = voice;
            self.still = 0.0;
        }
        let mut t = t;
        let e = voice - (t + ft);
        if self.still > RESYNC_S {
            self.held = true;
        } else if self.held || e.abs() > RESYNC_S {
            self.held = false;
            t = voice;
            self.error = 0.0;
            self.sync.resyncs += 1;
        } else {
            t += ft;
            let k = if ft > 0.0 { 1.0 - (-ft / ERROR_TAU_S).exp() } else { 0.0 };
            self.error += k * (e - self.error);
            t += (GAIN * self.error).clamp(-SLEW_MAX, SLEW_MAX) * ft;
        }
        self.sync.add(t - voice);
        self.t = Some(t);
        t
    }

    pub fn run(&mut self, dt: f64) -> f64 {
        let ft = self.frame_time(dt);
        let t = self.t.map_or(ft, |t| t + ft);
        self.t = Some(t);
        t
    }
}

const STEP_IN: f64 = 0.01;
const STEP_OUT: f64 = 0.02;
const STEP_SMOOTH: f64 = 0.5;
const STEP_SLACK: f64 = 1.0;

#[derive(Clone, Debug, Default)]
pub struct Cadence {
    per_picture: Option<f64>,
    at: Option<f64>,
    off: f64,
    pub max_abs: f64,
    pub on: u64,
    pub back: u64,
}

impl Cadence {
    pub fn pick(&mut self, t: f64, frame: Option<f64>, picture: Option<f64>) -> f64 {
        let (Some(f), Some(p)) = (frame, picture) else {
            return self.out_of_step(t);
        };
        if !(f > 0.0 && p > 0.0 && t.is_finite()) {
            return self.out_of_step(t);
        }
        let ratio = p / f;
        let m = ratio.round();
        let tol = if self.per_picture == Some(m) { STEP_OUT } else { STEP_IN };
        if !(m >= 1.0 && (ratio - m).abs() <= tol * m) {
            return self.out_of_step(t);
        }
        if self.per_picture != Some(m) {
            self.per_picture = Some(m);
            self.at = None;
        }
        let share = p / m;
        let at = match self.at {
            Some(a) => {
                let mut a = a + share;
                self.off += STEP_SMOOTH * ((t - a) - self.off);
                if self.off.abs() > STEP_SLACK * share {
                    let k = ((t - a) / share).round();
                    a += k * share;
                    if k > 0.0 {
                        self.on = self.on.saturating_add(k as u64);
                    } else {
                        self.back = self.back.saturating_add((-k) as u64);
                    }
                    self.off = t - a;
                }
                a
            }
            None => {
                let a = (t / share).round() * share;
                self.off = t - a;
                a
            }
        };
        self.at = Some(at);
        self.max_abs = self.max_abs.max((at - t).abs());
        at + 0.5 * share
    }

    fn out_of_step(&mut self, t: f64) -> f64 {
        self.per_picture = None;
        self.at = None;
        t
    }
}

#[cfg(test)]
mod tests;
