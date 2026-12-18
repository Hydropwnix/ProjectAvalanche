pub const SLOTS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot<C> {
    call: Option<C>,
    due: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimerQueue<C> {
    slots: [Slot<C>; SLOTS],
}

impl<C: Copy> Default for TimerQueue<C> {
    fn default() -> Self {
        Self { slots: [Slot { call: None, due: 0.0 }; SLOTS] }
    }
}

impl<C: Copy> TimerQueue<C> {
    pub fn queue(&mut self, delay: f32, call: C, now: f32) -> bool {
        match self.slots.iter_mut().find(|s| s.due <= 0.0) {
            Some(s) => {
                *s = Slot { call: Some(call), due: now + delay };
                true
            }
            None => false,
        }
    }

    pub fn cancel(&mut self, matches: impl Fn(&C) -> bool) {
        for s in &mut self.slots {
            if s.call.as_ref().is_some_and(&matches) {
                *s = Slot { call: None, due: 0.0 };
            }
        }
    }

    pub fn clear(&mut self) {
        self.slots = [Slot { call: None, due: 0.0 }; SLOTS];
    }

    pub fn due(&mut self, now: f32) -> Vec<C> {
        let mut out = Vec::new();
        for s in &mut self.slots {
            if let Some(c) = s.call.filter(|_| s.due <= now) {
                out.push(c);
                *s = Slot { call: None, due: 0.0 };
            }
        }
        out
    }

    pub fn pending(&self) -> impl Iterator<Item = &C> {
        self.slots.iter().filter_map(|s| s.call.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_queue_drops_the_call() {
        let mut q = TimerQueue::default();
        for k in 0..SLOTS as u32 {
            assert!(q.queue(1.0, k, 0.5));
        }
        assert!(!q.queue(1.0, 99, 0.5));
        assert_eq!(q.pending().copied().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        q.cancel(|&c| c == 1);
        assert!(q.queue(2.0, 7, 0.5));
        assert_eq!(q.pending().copied().collect::<Vec<_>>(), [0, 7, 2, 3, 4]);
    }

    #[test]
    fn the_due_calls_run_in_slot_order() {
        let mut q = TimerQueue::default();
        q.queue(3.0, 'a', 0.0);
        q.queue(1.0, 'b', 0.0);
        q.queue(2.0, 'c', 0.0);
        assert!(q.due(0.999).is_empty());
        assert_eq!(q.due(2.0), ['b', 'c']);
        assert_eq!(q.due(5.0), ['a']);
        assert!(q.due(9.0).is_empty());
        q.queue(1.0, 'd', 0.0);
        q.clear();
        assert_eq!(q.pending().count(), 0);
    }
}
