use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Order<T> {
    next: u64,
    waiting: BTreeMap<u64, T>,
    started: bool,
    skipped: u64,
    missing: u64,
    late: u64,
}

impl<T> Default for Order<T> {
    fn default() -> Self {
        Self { next: 0, waiting: BTreeMap::new(), started: false, skipped: 0, missing: 0, late: 0 }
    }
}

impl<T> Order<T> {
    pub fn push(&mut self, seq: u64, frame: T) -> Vec<(u64, Option<T>)> {
        if seq < self.next {
            self.late += 1;
            return Vec::new();
        }
        self.waiting.insert(seq, frame);
        self.due()
    }

    pub fn give_up(&mut self) -> Vec<(u64, Option<T>)> {
        let mut due = Vec::new();
        if self.started {
            due.push((self.next, None));
            self.missing += 1;
        } else {
            self.skipped += 1;
        }
        self.next += 1;
        due.extend(self.due());
        due
    }

    fn due(&mut self) -> Vec<(u64, Option<T>)> {
        let mut due = Vec::new();
        while let Some(frame) = self.waiting.remove(&self.next) {
            due.push((self.next, Some(frame)));
            self.started = true;
            self.next += 1;
        }
        due
    }

    pub fn next(&self) -> u64 {
        self.next
    }

    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    pub fn missing(&self) -> u64 {
        self.missing
    }

    pub fn late(&self) -> u64 {
        self.late
    }

    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seqs(v: Vec<(u64, Option<char>)>) -> Vec<(u64, bool)> {
        v.into_iter().map(|(s, f)| (s, f.is_some())).collect()
    }

    #[test]
    fn out_of_order_frames_are_handed_on_in_order() {
        let mut o = Order::default();
        assert!(o.push(1, 'b').is_empty());
        assert_eq!(seqs(o.push(0, 'a')), [(0, true), (1, true)]);
        assert!(o.push(3, 'd').is_empty());
        assert_eq!(seqs(o.push(2, 'c')), [(2, true), (3, true)]);
        assert_eq!((o.next(), o.waiting(), o.skipped(), o.missing()), (4, 0, 0, 0));
    }

    #[test]
    fn the_first_frames_without_a_picture_are_skipped() {
        let mut o = Order::default();
        assert!(o.push(2, 'c').is_empty());
        assert!(o.give_up().is_empty());
        assert_eq!(seqs(o.give_up()), [(2, true)]);
        assert_eq!((o.next(), o.skipped(), o.missing()), (3, 2, 0));
        assert!(o.push(1, 'z').is_empty());
        assert_eq!(o.late(), 1);
    }

    #[test]
    fn a_missing_frame_after_the_start_keeps_its_place() {
        let mut o = Order::default();
        assert_eq!(seqs(o.push(0, 'a')), [(0, true)]);
        assert!(o.push(2, 'c').is_empty());
        assert!(o.push(3, 'd').is_empty());
        assert_eq!(seqs(o.give_up()), [(1, false), (2, true), (3, true)]);
        assert_eq!((o.next(), o.missing(), o.waiting()), (4, 1, 0));
        assert!(o.push(1, 'l').is_empty());
        assert_eq!(o.late(), 1);
    }
}
