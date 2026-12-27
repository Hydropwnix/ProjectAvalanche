use super::Entry;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards {
    slots: Vec<Entry>,
    len: usize,
}

impl Cards {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn get(&self, index: usize) -> Option<&Entry> {
        self.cards().get(index)
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Entry> {
        self.cards().iter()
    }

    fn cards(&self) -> &[Entry] {
        &self.slots[..self.len.min(self.slots.len())]
    }

    pub fn slot_id(&self, index: usize) -> Option<u32> {
        self.slots.get(index).map(|e| e.id)
    }

    pub fn reserve(&mut self, count: usize) {
        if count <= self.slots.len() {
            return;
        }
        self.slots = self.buffer(count);
    }

    pub fn push(&mut self, card: Entry) {
        if self.len == self.slots.len() {
            let grown = if self.len == 0 { 1 } else { self.len.saturating_mul(2) };
            self.slots = self.buffer(grown);
        }
        if let Some(slot) = self.slots.get_mut(self.len) {
            *slot = card;
            self.len += 1;
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    fn buffer(&self, capacity: usize) -> Vec<Entry> {
        let mut slots = Vec::with_capacity(capacity);
        slots.extend_from_slice(self.cards());
        slots.resize_with(capacity, unwritten);
        slots
    }
}

// TODO(guess): its words are a card with the id 0 and empty texts. The console's buffer comes from heap 0x2D
// (`Sys::STL`) through 0x82563220 → 0x82361FD8 (`EASTL`), whose allocators hand the block back with no memset, dcbz
// or zero loop on it, so its slots hold whatever the block held before, a value of the run. The id 0 is one no
// candidate can have (the counter 0x837F40A4 starts at 1 and wraps to 1, 0x82478934 / 0x82478948), and a fresh
// card's own (0x823A1940 `stw r4,0x4cc(r5)` with r4 = 0). Settle: measure in Xenia what the word read at
// 0x825D040C holds with an empty list (every Explore drop played), as rnh2hrec1's heap word at TU2 0x824366D4.
fn unwritten() -> Entry {
    Entry {
        id: 0,
        title: String::new(),
        body: String::new(),
        drop_body: String::new(),
        title_icon: String::new(),
        picture: String::new(),
        friend: 0,
        gamertag: String::new(),
    }
}
