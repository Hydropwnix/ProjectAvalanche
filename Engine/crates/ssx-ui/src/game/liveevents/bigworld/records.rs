//! The replication owner's records of the players notification 0x65 names (`GhostController+0x1C0`, the 0x3C-byte
//! object 0x82539BC0; X36 §3.1–§3.4): one 0x18B0-byte record per player, its two sample stores (`GMPY`, `POSI`) of
//! four samples each (`Replication_ReceiveSample` 0x82539608), the position read at the session's query time
//! (`Replication_UpdatePositions` 0x82539C78) and the 1500 ms test that asks for a silent stream again or refuses it.

use std::net::SocketAddrV4;

use ssx_assets::ghosts::playback::{Held, Receipt, WINDOW_ENTRIES, Window, pick};
use ssx_ridernet_proto::bigworld::Bigd;
use ssx_ridernet_proto::bigworld::packet::{GMPY_BYTES, POSI_BYTES};

/// The records the owner holds at most: `GhostManager_Config` +0x00 = 0x1E (0x824BB984 `li r8,0x1e`, 0x824BB998),
/// which the owner's constructor reserves (0x82539C18 `lwz r4,0x0(r5)`, 0x82539C1C → 0x8253B4D0); the creation
/// 0x8253A050 makes none once the vector is full (0x8253A0A8…0x8253A0CC). The owner holds the loaded ghosts' records too
/// ([`Owner::set_others`]).
pub const CAPACITY: usize = 30;
/// A record's silence before the owner acts on it: `li r11,0x5DC` at 0x82539D7C, the signed `now − record+0x1890`
/// above it (0x82539D80…0x82539D9C).
pub const SILENT_MS: i32 = 1500;

/// Record+0x1878 bit 0x01: the record follows the session's clock and wants a stream (set at the creation from
/// player-data+0x28, 0x8253A154…0x8253A16C; 1 for a notified player, 0x824B6524).
pub const FLAG_STREAMED: u64 = 0x01;
/// Bit 0x02: the record is kept although marked (the spawner's, cleared by 0x82501990 at 0x82501ACC…0x82501AE4).
pub const FLAG_KEPT: u64 = 0x02;
/// Bits 0x08 and 0x10: the record is refused and goes (0x82539260: `ori 0x8`, `ori 0x10`, 0x825392B8 / 0x825392BC).
pub const FLAG_REFUSED: u64 = 0x08;
pub const FLAG_GONE: u64 = 0x10;
/// Bit 0x20: a store took a sample that left it holding more than one (0x8253970C…0x8253971C).
pub const FLAG_FED: u64 = 0x20;
/// Bit 0x40: the `GMPY` store holds more than one sample (0x82539760…0x825397A8).
pub const FLAG_GMPY_HELD: u64 = 0x40;

/// The two record kinds a packet carries, by their index in it (`0x824B5490`…`0x824B54D0`; the getter 0x824B63B0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// Index 0, `0x504F5349`: the rider's position, three floats (`GhostChannelPosi_Record` 0x824BE4C8).
    Posi,
    /// Index 1, `0x474D5059`: the rider's 0xF0-byte pose block (0x82AC5B90).
    Gmpy,
}

impl Tag {
    /// The kind of a packet's record `index` (0x824B5490…0x824B54D0: any other index has tag 0, which no store has).
    pub const fn of(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Posi),
            1 => Some(Self::Gmpy),
            _ => None,
        }
    }

    /// The bytes the sender's record object writes: `POSI` 12 (0x824BE554 `li r8,0xc`), `GMPY` 0xF0 (`[0x82167490]`,
    /// 0x82AC5BA0).
    pub const fn size(self) -> usize {
        match self {
            Self::Posi => POSI_BYTES,
            Self::Gmpy => GMPY_BYTES,
        }
    }
}

/// One per-tag store (0x4C4 bytes: the window of four 0x12C-byte samples, the tag at +0x4C0) with the payloads its
/// samples copied (0x8287D748 at 0x825396D4: the record's bytes verbatim).
#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub tag: Tag,
    window: Window,
    payloads: Vec<(usize, Vec<u8>)>,
    next: usize,
}

impl Store {
    fn new(tag: Tag) -> Self {
        Self { tag, window: Window::default(), payloads: Vec::with_capacity(WINDOW_ENTRIES), next: 0 }
    }

    /// The held samples in their order: each one's time and payload.
    pub fn samples(&self) -> impl Iterator<Item = (f32, &[u8])> + '_ {
        self.window.held().filter_map(|h| {
            let bytes = self.payloads.iter().find(|(id, _)| *id == h.sample)?;
            Some((h.time, bytes.1.as_slice()))
        })
    }

    pub fn count(&self) -> usize {
        self.window.count()
    }

    /// `FUN_825392E8` step 3 for this store: emptied (end = begin, 0x825393A0).
    fn clear(&mut self) {
        self.window.clear();
        self.payloads.clear();
    }

    /// 0x82539660…0x825396F8: the window's verdict on a sample at `time`; a taken one keeps its payload.
    fn receive(&mut self, time: f32, payload: &[u8]) -> Receipt {
        let id = self.next;
        let receipt = self.window.receive(time, Held { time, stream: self.tag as usize, sample: id });
        if receipt == Receipt::Accepted {
            self.next = self.next.wrapping_add(1);
            self.payloads.push((id, payload.to_vec()));
            let window = &self.window;
            self.payloads.retain(|(k, _)| window.held().any(|h| h.sample == *k));
        }
        receipt
    }
}

/// A record (0x18B0 bytes; X36 §3.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// +0x000 and +0x1860: the record's key, the controller's counter +0x1E4 raised for each notified player
    /// (0x824B64D8…0x824B6504).
    pub key: u32,
    /// +0x1864: the notification's `SNDR`, the player's stream id; the id of the command 4 pairs and of command 5.
    pub sender: u32,
    /// +0x1868: (`BIGD` word 2 << 32) | word 3 (0x824B64E8…0x824B6520), the key the stream predicate looks up.
    pub user: u64,
    /// +0x188C: `BIGD` word 1 (0x8253A17C).
    pub word: u32,
    /// The rider's level, from 1, when its game told it.
    pub level: Option<u8>,
    /// The player's name and flags as 0x82539528 copies them into record+0x17F4 (`BIGD` +0x10, +0x25;
    /// 0x824B656C…0x824B65A4).
    pub name: Vec<u8>,
    pub name_flags: u8,
    /// +0x1878.
    pub flags: u64,
    /// +0x1850: the position the last read wrote (zero from the creation, 0x8253A0FC).
    pub position: [f32; 3],
    /// +0x1890: the tick of the creation and of every stored sample (0x8253A178, 0x82539724).
    pub last: u32,
    /// +0x1898: the stream mask, bit `i` the record index `i` taken (1 from the creation, 0x8253A128).
    pub mask: u32,
    /// +0x18A0 / +0x18A4: the address the last packet came from (0x825398B4…0x82539908).
    pub source: Option<SocketAddrV4>,
    /// +0x10: the stores, `GMPY` first (the notification's first post, 0x824B652C) then `POSI` (0x824B6544).
    pub stores: Vec<Store>,
}

impl Record {
    pub fn store(&self, tag: Tag) -> Option<&Store> {
        self.stores.iter().find(|s| s.tag == tag)
    }

    fn store_mut(&mut self, tag: Tag) -> Option<&mut Store> {
        self.stores.iter_mut().find(|s| s.tag == tag)
    }

    /// `FUN_825392E8(owner, key, GMPY)`: bit 0x20 cleared (0x82539340…0x82539350), the `GMPY` store emptied
    /// (0x825393A0), the record object's +0x10 (the spawner entry's clear) and bit 0x40 cleared (0x825393E0).
    fn reset_gmpy(&mut self) {
        self.flags &= !FLAG_FED;
        if let Some(s) = self.store_mut(Tag::Gmpy) {
            s.clear();
        }
        self.flags &= !FLAG_GMPY_HELD;
    }
}

/// A sample a store took: what the record object's +8 gets (0x82539728…0x8253975C) — the `GMPY` handler hands it to
/// the spawner's entry of the record's key (0x824BE230), `POSI`'s is the no-op 0x8284F750.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub key: u32,
    pub tag: Tag,
    pub time: f32,
    pub payload: Vec<u8>,
}

/// What the owner's per-frame pass asks of the session for a silent record (0x82539938).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Command 4 with the pair `{SNDR, 1}` (0x82539A44).
    Stream(u32),
    /// Command 5 for `SNDR` (0x825399AC → 0x824B5678 → 0x8289F558).
    Refuse(u32),
}

/// The replication owner.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// The record vector, sorted by key (0x824B9D88's binary search).
    records: Vec<Record>,
    /// +0x18: `{SNDR, key}` pairs, sorted by `SNDR` (0x828AFB78's lower bound; the insert 0x82C0FC50).
    map: Vec<(u32, u32)>,
    /// The controller's counter +0x1E4.
    counter: u32,
    /// The records the loaded ghosts hold in the same vector.
    others: usize,
    /// The keys whose `GMPY` store 0x825392E8 reset since [`Self::take_gmpy_resets`]: its record object's +0x10 clears
    /// the ring of the spawner's entry the record holds (the handler 0x824BE230's clear).
    gmpy_resets: Vec<u32>,
}

impl Default for Owner {
    fn default() -> Self {
        Self {
            records: Vec::with_capacity(CAPACITY),
            map: Vec::with_capacity(CAPACITY),
            counter: 0,
            others: 0,
            gmpy_resets: Vec::new(),
        }
    }
}

impl Owner {
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    pub fn record(&self, key: u32) -> Option<&Record> {
        self.find(key).map(|i| &self.records[i])
    }

    /// The record key a stream id maps to (+0x18; 0x82539588).
    pub fn key_of(&self, sender: u32) -> Option<u32> {
        self.map.binary_search_by_key(&sender, |&(s, _)| s).ok().map(|i| self.map[i].1)
    }

    /// The records the loaded ghosts hold in the owner's vector, which a notified player's record shares
    /// ([`CAPACITY`]).
    pub fn set_others(&mut self, others: usize) {
        self.others = others;
    }

    /// Every record and mapping gone (0x82539A58 / 0x82539B88: the record vector's and the map's ends set to their
    /// beginnings), and with the records the `GMPY` resets not yet taken; the counter stays (the controller's +0x1E4).
    pub fn clear(&mut self) {
        self.records.clear();
        self.map.clear();
        self.gmpy_resets.clear();
    }

    fn find(&self, key: u32) -> Option<usize> {
        self.records.binary_search_by_key(&key, |r| r.key).ok()
    }

    /// The notification's validator 0x824B6430 (the provider's slot +0x18) for the record `SNDR` = `sender` with the
    /// data `bigd` (exactly 0x28 bytes, 0x824B648C: the type's): its tag, byte +0x24 and u16 +0x22 pass ([`Bigd::passes`],
    /// 0x824B64A4 / 0x824B64B0 / 0x824B64C0); then a new key from the counter, the record made with its `GMPY` store and
    /// its `POSI` store (0x8253A050 at 0x824B652C and 0x824B6544) and the name copied (0x82539528 at 0x824B65A4). True
    /// when the data passed (the handler then holds the id, else it refuses it), whether or not the owner had room.
    pub fn add(&mut self, sender: u32, bigd: &Bigd, now: u32) -> bool {
        if !bigd.passes() {
            return false;
        }
        self.counter = self.counter.wrapping_add(1);
        let key = self.counter;
        self.post(key, Tag::Gmpy, sender, bigd, now);
        self.post(key, Tag::Posi, sender, bigd, now);
        // 0x82539528 looks the key up and writes the name into the record found (the console's write past the vector's
        // end when there is none is not the port's: nothing is written then)
        if let Some(i) = self.find(key) {
            let r = &mut self.records[i];
            r.name = bigd.name().to_vec();
            r.name_flags = bigd.flags();
        }
        true
    }

    /// 0x8253A050 for a notified player (player-data+0x28 = 1): the record of `key`, made when there is none and the
    /// vector has room (0x8253A0A8…0x8253A0CC; the position zero, the mask 1, `SNDR` → key in the map, overwriting an
    /// earlier pair of the same `SNDR`, 0x82C0FC50; bit 0x01; +0x1890 the tick; +0x188C `BIGD` word 1), then a store of
    /// `tag` appended (0x8253A18C…).
    fn post(&mut self, key: u32, tag: Tag, sender: u32, bigd: &Bigd, now: u32) {
        let i = match self.records.binary_search_by_key(&key, |r| r.key) {
            Ok(i) => i,
            Err(at) => {
                if self.records.len() + self.others >= CAPACITY {
                    return;
                }
                match self.map.binary_search_by_key(&sender, |&(s, _)| s) {
                    Ok(m) => self.map[m].1 = key,
                    Err(m) => self.map.insert(m, (sender, key)),
                }
                let record = Record {
                    key,
                    sender,
                    user: bigd.user(),
                    word: bigd.word(),
                    level: bigd.level(),
                    name: Vec::new(),
                    name_flags: 0,
                    flags: FLAG_STREAMED,
                    position: [0.0; 3],
                    last: now,
                    mask: 1,
                    source: None,
                    stores: Vec::with_capacity(2),
                };
                self.records.insert(at, record);
                at
            }
        };
        self.records[i].stores.push(Store::new(tag));
    }
}

impl Owner {
    /// The provider's receiver 0x824B5450 → `0x82539848` for record `index` of a packet from `sender`: the stream id
    /// mapped to its key (none: dropped, 0x824B548C), the record found (none: dropped, 0x825398A0), the source address
    /// kept, then only a record index whose bit the mask has (0x825398CC…0x8253990C) stored at `time`
    /// ([`Self::store`]). What a store took, for the record object's +8.
    pub fn receive(
        &mut self,
        sender: u32,
        index: usize,
        payload: &[u8],
        time: f32,
        source: SocketAddrV4,
        now: u32,
    ) -> Option<Taken> {
        let key = self.key_of(sender)?;
        let i = self.find(key)?;
        let record = &mut self.records[i];
        record.source = Some(source);
        // `slw r5,r10,r28`: a shift of 32 or more gives 0
        let bit = u32::try_from(index).ok().and_then(|n| 1u32.checked_shl(n)).unwrap_or(0);
        if record.mask & bit == 0 {
            return None;
        }
        Self::store(record, Tag::of(index)?, payload, time, now)
    }

    /// `Replication_ReceiveSample` 0x82539608: the store of the tag (none: nothing, 0x825397AC), its window's verdict;
    /// a taken sample raises bit 0x20 at a count above 1 (0x8253970C) and sets +0x1890 to the tick (0x82539724); a
    /// `GMPY` store's count sets or clears bit 0x40, taken or not (0x82539760…0x825397A8).
    fn store(record: &mut Record, tag: Tag, payload: &[u8], time: f32, now: u32) -> Option<Taken> {
        let s = record.store_mut(tag)?;
        // PORT(choice): a record whose length is not its kind's (12 for `POSI`, 0xF0 for `GMPY`) is dropped. The console
        // copied any length into the sample (0x8287D748 at 0x825396D4) and the `GMPY` handler into its 0x100-byte ring
        // entry (0x82C650F4), so a short `POSI` was read with the entry's earlier bytes and a long one ran past the entry;
        // the game's own sender writes exactly these lengths (0x824BE554, 0x82AC5BA0).
        if payload.len() != tag.size() {
            return None;
        }
        let receipt = s.receive(time, payload);
        let count = s.count();
        let mut taken = None;
        if receipt == Receipt::Accepted {
            if count > 1 {
                record.flags |= FLAG_FED;
            }
            record.last = now;
            taken = Some(Taken { key: record.key, tag, time, payload: payload.to_vec() });
        }
        if tag == Tag::Gmpy {
            if count > 1 {
                record.flags |= FLAG_GMPY_HELD;
            } else {
                record.flags &= !FLAG_GMPY_HELD;
            }
        }
        taken
    }

    /// `Replication_UpdatePositions` 0x82539C78 at the session's clock `query` (the manager's slot +0x14, 0x824B61E8):
    /// each record in order — one marked gone and not kept is removed after the pass (0x82539CC0…0x82539D30,
    /// 0x82539F3C…0x8253A004); one that wants a stream and went more than [`SILENT_MS`] without a sample is acted on
    /// ([`Self::silent`]) and not read; else its position read from the `POSI` store ([`pick`], the config's tag
    /// `*(owner+0x30)+8` = `POSI`, 0x824BB988). `refuse` is 3.02's head-to-head byte (TU2 0x825048D4); `wanted` the
    /// predicate's lookup of a record's +0x1868 in the manager's +0x58 (0x824B6620 → 0x824BA8F0). The removed keys
    /// come back with what the session is to send.
    pub fn update(
        &mut self,
        query: f32,
        now: u32,
        refuse: bool,
        wanted: &dyn Fn(u64) -> bool,
        asks: &mut Vec<Ask>,
    ) -> Vec<u32> {
        let mut gone = Vec::new();
        let mut silent = Vec::new();
        for r in &mut self.records {
            if r.flags & FLAG_GONE != 0 && r.flags & FLAG_KEPT == 0 {
                gone.push(r.key);
                continue;
            }
            if r.flags & FLAG_STREAMED != 0 && (now.wrapping_sub(r.last) as i32) > SILENT_MS {
                silent.push(r.key);
                continue;
            }
            // a notified player's record has bit 0x01, so it reads at the session's clock (0x82539DB0…0x82539DC0)
            let Some(posi) = r.stores.iter().find(|s| s.tag == Tag::Posi) else { continue };
            let mut times = [0.0f32; WINDOW_ENTRIES];
            let mut points = [[0.0f32; 3]; WINDOW_ENTRIES];
            let mut n = 0;
            for (time, payload) in posi.samples() {
                times[n] = time;
                points[n] = floats(payload);
                n += 1;
            }
            if let Some(p) = pick(&times[..n], query).and_then(|p| p.position(&points[..n])) {
                r.position = p;
            }
        }
        for key in silent {
            self.silent(key, refuse, wanted, asks);
        }
        self.records.retain(|r| !gone.contains(&r.key));
        gone
    }

    /// 0x82539938 (3.02's TU2 0x82504440 with its third argument): the map's pair whose key is `key` (none: nothing,
    /// 0x82539978); the predicate 0x824B65C8 (the record's bit 0x01 and its +0x1868 among the manager's +0x58). False,
    /// or 3.02's flag (TU2 0x825044A4…0x825044AC): the record marked (0x82539260), command 5 for the pair's `SNDR`
    /// (0x825399A4…0x825399AC) and the pair shifted out (0x825399B0…0x825399E8). True: the `GMPY` store reset
    /// (0x825392E8 at 0x825399FC), and with a mask above 1 command 4 `{SNDR, 1}` (0x82539A44) and the mask 1
    /// (0x82539A48).
    fn silent(&mut self, key: u32, refuse: bool, wanted: &dyn Fn(u64) -> bool, asks: &mut Vec<Ask>) {
        let Some(m) = self.map.iter().position(|&(_, k)| k == key) else { return };
        let sender = self.map[m].0;
        let Some(i) = self.find(key) else { return };
        let r = &mut self.records[i];
        let wants = r.flags & FLAG_STREAMED != 0 && wanted(r.user);
        if !wants || refuse {
            r.flags |= FLAG_REFUSED | FLAG_GONE;
            asks.push(Ask::Refuse(sender));
            self.map.remove(m);
            return;
        }
        r.reset_gmpy();
        if !self.gmpy_resets.contains(&key) {
            self.gmpy_resets.push(key);
        }
        if r.mask > 1 {
            asks.push(Ask::Stream(sender));
            r.mask = 1;
        }
    }

    /// The ghost updater's mask store for the record `key` (`FUN_824FDF60`: 1 at 0x824FE0D4 / 0x824FE390, 3 at
    /// 0x824FE2C4 / 0x824FE444) with its command 4 pair `{record+0x1864, mask}`.
    pub fn set_mask(&mut self, key: u32, mask: u32) -> Option<StreamPair> {
        let i = self.find(key)?;
        let r = &mut self.records[i];
        r.mask = mask;
        Some(StreamPair { player: r.sender, mask })
    }
}

/// A command 4 pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamPair {
    pub player: u32,
    pub mask: u32,
}

/// A `POSI` payload's three floats, big-endian as the console's memory holds them (0x82539E90…0x82539E9C read +0, +4,
/// +8 of the sample; a store holds only 12-byte `POSI` payloads, [`Owner::receive`]).
fn floats(payload: &[u8]) -> [f32; 3] {
    let word = |i: usize| payload.get(4 * i..4 * i + 4).and_then(|b| <[u8; 4]>::try_from(b).ok()).unwrap_or_default();
    std::array::from_fn(|i| f32::from_be_bytes(word(i)))
}

/// The `POSI` payload of a position: its three floats big-endian (the record object's +4…+0xC, 0x824BE564…0x824BE56C).
pub fn posi_payload(p: [f32; 3]) -> [u8; POSI_BYTES] {
    let mut b = [0u8; POSI_BYTES];
    for (chunk, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(p) {
        *chunk = v.to_be_bytes();
    }
    b
}

/// A `GMPY` payload's pose block (0xF0 bytes, `ssx_formats::ghost::PoseBlock`); `None` for one of another length.
pub fn pose_block(payload: &[u8]) -> Option<ssx_formats::ghost::PoseBlock> {
    if payload.len() != GMPY_BYTES {
        return None;
    }
    ssx_formats::ghost::PoseBlock::parse(payload).ok()
}

/// The spawner's side of the owner (`ssx_physics::session::bots::spawner`): what its pass reads and writes.
impl Owner {
    /// The keys whose `GMPY` store was reset since the last call, in their order (each once).
    pub fn take_gmpy_resets(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.gmpy_resets)
    }

    /// 0x825392E8 for the record `key` from the stream masks (0x824FE0E8, 0x824FE3A4): bits 0x20 and 0x40 cleared, the
    /// `GMPY` store emptied.
    pub fn reset_gmpy_of(&mut self, key: u32) {
        let Some(i) = self.find(key) else { return };
        self.records[i].reset_gmpy();
        if !self.gmpy_resets.contains(&key) {
            self.gmpy_resets.push(key);
        }
    }

    /// The far drop's 0x82539938 (3.02's TU2 0x82504440 with its flag 0, 0x824FDB54 / TU2 0x824C8628).
    pub fn far_silent(&mut self, key: u32, wanted: &dyn Fn(u64) -> bool, asks: &mut Vec<Ask>) {
        self.silent(key, false, wanted, asks);
    }

    /// The spawner's bits of the record `key` (`bits` within `mask`) as its pass left them.
    pub fn set_spawner_flags(&mut self, key: u32, bits: u64, mask: u64) {
        if let Some(i) = self.find(key) {
            let r = &mut self.records[i];
            r.flags = (r.flags & !mask) | (bits & mask);
        }
    }
}

impl Owner {
    /// 3.02's TU2 0x82504440 with its flag set, from the heat's left members (TU2 0x8247EFC4): the reject branch.
    pub fn refuse(&mut self, key: u32, asks: &mut Vec<Ask>) {
        self.silent(key, true, &|_| false, asks);
    }
}
