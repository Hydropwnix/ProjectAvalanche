use super::GhostReplay;

const VELOCITY_TICKS_PER_SECOND: f32 = 60.0;

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn length3(v: [f32; 3]) -> f32 {
    v.iter().map(|c| c * c).sum::<f32>().sqrt()
}

impl GhostReplay {
    pub fn trajectory_position(&self, t: f32) -> [f32; 3] {
        let (a, b, u) = self.bracket(t);
        match (self.poses.get(a), self.poses.get(b)) {
            (Some(p), Some(q)) if self.poses.len() == self.times.len() => {
                super::lerp3(p.trajectory_position, q.trajectory_position, u)
            }
            _ => self.position(t),
        }
    }

    // PORT(choice): with the switch `smooth_trails` on, the trail's path between two samples (0.366 s apart, 11.6 m at
    // the median speed of 31.8 m/s, over the 727 disc replays) is the cubic through both samples' trajectory points
    // along both recorded velocities, where the rider itself is drawn on the straight line between them as the console
    // draws it. With every second sample held out (164 043 samples of the 727 replays), the cubic misses the held-out
    // point by 0.26 m (median; 3.2 m at the 99th percentile), the straight line by 1.33 m (6.1 m). A velocity that does
    // not fit the samples (a replay written without velocities) gives way to the neighbours' slope, and no tangent is
    // longer than twice the chord, so the curve makes no loop where a rider crashes. The console's trail sampled the
    // straight line.
    pub fn trail_position(&self, t: f32) -> [f32; 3] {
        let (a, b, u) = self.bracket(t);
        if a == b || self.poses.len() != self.times.len() || self.jumps(a) {
            return self.trajectory_position(t);
        }
        let h = self.times[b] - self.times[a];
        let (p0, p1) = (self.poses[a].trajectory_position, self.poses[b].trajectory_position);
        let (m0, m1) = (self.trail_tangent(a, a, h), self.trail_tangent(b, a, h));
        let (u2, u3) = (u * u, u * u * u);
        std::array::from_fn(|k| {
            (2.0 * u3 - 3.0 * u2 + 1.0) * p0[k]
                + (u3 - 2.0 * u2 + u) * m0[k]
                + (3.0 * u2 - 2.0 * u3) * p1[k]
                + (u3 - u2) * m1[k]
        })
    }

    pub fn jumped_between(&self, from: f32, to: f32) -> bool {
        let (first, last) = (self.times.partition_point(|&x| x <= from), self.times.partition_point(|&x| x < to));
        (first.max(1)..=last.min(self.times.len().saturating_sub(1))).any(|b| self.jumps(b - 1))
    }

    fn jumps(&self, a: usize) -> bool {
        let (Some(from), Some(to)) = (self.poses.get(a), self.poses.get(a + 1)) else { return false };
        let (Some(t0), Some(t1)) = (self.times.get(a), self.times.get(a + 1)) else { return false };
        let speed = length3(from.velocity).max(length3(to.velocity)) * VELOCITY_TICKS_PER_SECOND;
        let span = length3(sub3(to.trajectory_position, from.trajectory_position));
        speed > 0.0 && span > (1.6 * speed + 12.0) * (t1 - t0)
    }

    fn trail_tangent(&self, at: usize, segment: usize, h: f32) -> [f32; 3] {
        let p = |i: usize| self.poses[i].trajectory_position;
        let chord = length3(sub3(p(segment + 1), p(segment)));
        let (mut before, mut after) = (at.saturating_sub(1), (at + 1).min(self.poses.len() - 1));
        if before < at && self.jumps(before) {
            before = at;
        }
        if after > at && self.jumps(at) {
            after = at;
        }
        let slope = sub3(p(after), p(before)).map(|d| d / (self.times[after] - self.times[before]).max(f32::EPSILON));
        let velocity = self.poses[at].velocity.map(|v| v * VELOCITY_TICKS_PER_SECOND);
        let off = length3(sub3(velocity, slope));
        let v = if off < length3(slope).max(5.0) { velocity } else { slope };
        let m = v.map(|x| x * h);
        let most = (2.0 * chord / length3(m).max(f32::EPSILON)).min(1.0);
        m.map(|x| x * most)
    }
}

#[cfg(test)]
mod tests;
