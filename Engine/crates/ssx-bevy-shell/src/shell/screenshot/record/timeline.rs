#[derive(Clone, Debug, PartialEq)]
pub enum Placed<T> {
    Shown(T),
    Repeated(T),
    Dropped(T),
}

#[derive(Debug)]
pub struct Timeline<T> {
    fps: f64,
    t0: Option<f64>,
    frames: u64,
    pending: Option<(T, bool)>,
}

impl<T: Clone> Timeline<T> {
    pub fn new(fps: u32) -> Self {
        Self { fps: f64::from(fps), t0: None, frames: 0, pending: None }
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    fn frame_at(&self, t0: f64, t: f64) -> u64 {
        let k = ((t - t0) * self.fps).round();
        if k.is_finite() && k > 0.0 { k as u64 } else { 0 }
    }

    pub fn push(&mut self, t: f64, picture: T) -> Vec<Placed<T>> {
        let t0 = *self.t0.get_or_insert(t);
        let at = self.frame_at(t0, t);
        let mut placed = Vec::new();
        if let Some((before, mut shown)) = self.pending.take() {
            while self.frames < at {
                placed.push(if shown { Placed::Repeated(before.clone()) } else { Placed::Shown(before.clone()) });
                shown = true;
                self.frames += 1;
            }
            if !shown {
                placed.push(Placed::Dropped(before));
            }
        }
        self.pending = Some((picture, false));
        placed
    }

    pub fn finish(&mut self) -> Option<Placed<T>> {
        match self.pending.take() {
            Some((picture, false)) => {
                self.frames += 1;
                Some(Placed::Shown(picture))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Placed, Timeline};

    #[test]
    fn pictures_fall_on_the_nearest_frame() {
        let mut t = Timeline::new(60);
        let mut out = Vec::new();
        for (time, name) in [(10.0, 'a'), (10.0166, 'b'), (10.05, 'c'), (10.055, 'd'), (10.07, 'e')] {
            out.extend(t.push(time, name));
        }
        out.extend(t.finish());
        assert_eq!(
            out,
            [
                Placed::Shown('a'),
                Placed::Shown('b'),
                Placed::Repeated('b'),
                Placed::Dropped('c'),
                Placed::Shown('d'),
                Placed::Shown('e'),
            ]
        );
        assert_eq!(t.frames(), 5);
        assert_eq!(t.finish(), None, "finished once");
    }

    #[test]
    fn a_time_before_the_first_falls_on_the_next_frame() {
        let mut t = Timeline::new(30);
        assert!(t.push(5.0, 1).is_empty());
        assert_eq!(t.push(4.0, 2), [Placed::Dropped(1)]);
        assert_eq!(t.push(f64::NAN, 3), [Placed::Dropped(2)]);
        assert_eq!(t.push(5.1, 4), [Placed::Shown(3), Placed::Repeated(3), Placed::Repeated(3)]);
        assert_eq!(t.finish(), Some(Placed::Shown(4)));
        assert_eq!(t.frames(), 4);
    }
}
