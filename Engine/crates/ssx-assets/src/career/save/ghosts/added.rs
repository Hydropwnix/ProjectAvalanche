use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use ssx_content::id::MAX_ID_LEN;
use ssx_content::{ContentId, Kind};
use ssx_files::newer::Syntax;
use ssx_formats::save::ghosts::MAX_SLOT_CONTAINER;

pub const MAGIC: [u8; 8] = *b"SSXMGHST";
pub const VERSION: u32 = 1;
// PORT(choice): an added event's own ghost has a slot of this file's own table of 256 slots, the console group's slot
// count (`ssx_formats::save::ghosts::SLOTS`), and the file at most 4096 rows (a best without a ghost is a row of at
// most 272 bytes); when every slot holds another event's ghost the best is kept without a ghost (slot none), as the
// console's keep 0x825190E8 writes GHOSTID −1 when its allocation 0x824BFD68 finds no free slot. Rows of events whose
// package is gone are kept (the player's), so a full table stays full until the player clears it. The console has no
// packages: its 256 slots are the disc's drops'.
pub const SLOTS: usize = ssx_formats::save::ghosts::SLOTS;
pub const MAX_ROWS: usize = 4096;
const HEADER: usize = 16;
const ROW_FIXED: usize = 2 + 4 + 2 + 4 + 4;
pub const MAX_FILE_LEN: usize = HEADER + MAX_ROWS * (ROW_FIXED + MAX_ID_LEN) + SLOTS * MAX_SLOT_CONTAINER;
const NO_SLOT: u16 = 0xFFFF;

pub fn ghosts_path(save: &Path) -> PathBuf {
    let mut name = save.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".mods.ghosts");
    save.with_file_name(name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedRow {
    pub score: u32,
    pub slot: Option<usize>,
    container: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddedGhosts {
    rows: BTreeMap<ContentId, AddedRow>,
    refused: Vec<(Vec<u8>, String)>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

struct Framed<'a> {
    bytes: &'a [u8],
    id: &'a [u8],
    score: u32,
    slot: u16,
    container: &'a [u8],
    crc: u32,
}

fn frame(b: &[u8], at: usize) -> Option<(Framed<'_>, usize)> {
    let id_len = usize::from(u16_at(b, at)?);
    if id_len > MAX_ID_LEN {
        return None;
    }
    let id = b.get(at + 2..at + 2 + id_len)?;
    let mut p = at + 2 + id_len;
    let score = u32_at(b, p)?;
    let slot = u16_at(b, p + 4)?;
    let n = u32_at(b, p + 6)? as usize;
    if n > MAX_SLOT_CONTAINER {
        return None;
    }
    p += 10;
    let container = b.get(p..p + n)?;
    let crc = u32_at(b, p + n)?;
    let end = p + n + 4;
    Some((Framed { bytes: &b[at..end], id, score, slot, container, crc }, end))
}

impl AddedGhosts {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_FILE_LEN {
            bail!("{} bytes, longer than the {MAX_FILE_LEN} of {MAX_ROWS} rows at their longest", bytes.len());
        }
        if bytes.get(..8) != Some(&MAGIC[..]) {
            bail!("not an added events' ghosts file (its first bytes)");
        }
        let version = u32_at(bytes, 8).unwrap_or(0);
        Syntax::Binary(MAGIC).check(bytes, i64::from(VERSION))?;
        if version != VERSION {
            bail!("version {version} (this game reads {VERSION})");
        }
        let count = u32_at(bytes, 12).unwrap_or(0) as usize;
        if count > MAX_ROWS {
            bail!("{count} rows (at most {MAX_ROWS})");
        }
        let mut out = AddedGhosts::default();
        let mut at = HEADER;
        for i in 0..count {
            let Some((row, end)) = frame(bytes, at) else {
                bail!(
                    "row {i} runs past the file's end or past its caps (an id of {MAX_ID_LEN} bytes, a ghost of {MAX_SLOT_CONTAINER})"
                );
            };
            at = end;
            if let Err(why) = out.admit(&row) {
                out.refused.push((row.bytes.to_vec(), format!("row {i}: {why}")));
            }
        }
        if at != bytes.len() {
            bail!("{} bytes after the last row", bytes.len() - at);
        }
        Ok(out)
    }

    fn admit(&mut self, row: &Framed<'_>) -> std::result::Result<(), String> {
        let crc_end = row.bytes.len() - 4;
        if ssx_formats::ghost::crc32(&row.bytes[..crc_end]) != row.crc {
            return Err("its CRC does not match".into());
        }
        let text = std::str::from_utf8(row.id).map_err(|_| "its id is not UTF-8".to_string())?;
        let id: ContentId = text.parse().map_err(|e| format!("{text:?}: {e}"))?;
        if id.kind() != Kind::Event || id.namespace() == ssx_content::BASE_NAMESPACE {
            return Err(format!("{id}: not an added event"));
        }
        if self.rows.contains_key(&id) {
            return Err(format!("{id}: a second row"));
        }
        let slot = match row.slot {
            NO_SLOT => None,
            s if usize::from(s) < SLOTS => Some(usize::from(s)),
            s => return Err(format!("{id}: slot {s} (the table has {SLOTS})")),
        };
        if let Some(s) = slot
            && self.rows.values().any(|r| r.slot == Some(s))
        {
            return Err(format!("{id}: slot {s} holds another event's ghost"));
        }
        if slot.is_some() == row.container.is_empty() {
            return Err(format!("{id}: a slot needs a ghost and a ghost a slot"));
        }
        let r = AddedRow { score: row.score, slot, container: row.container.to_vec() };
        self.rows.insert(id, r);
        Ok(())
    }

    pub fn write(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC);
        b.extend_from_slice(&VERSION.to_le_bytes());
        b.extend_from_slice(&((self.rows.len() + self.refused.len()) as u32).to_le_bytes());
        for (id, r) in &self.rows {
            let start = b.len();
            let text = id.to_string();
            b.extend_from_slice(&(text.len() as u16).to_le_bytes());
            b.extend_from_slice(text.as_bytes());
            b.extend_from_slice(&r.score.to_le_bytes());
            b.extend_from_slice(&r.slot.map_or(NO_SLOT, |s| s as u16).to_le_bytes());
            b.extend_from_slice(&(r.container.len() as u32).to_le_bytes());
            b.extend_from_slice(&r.container);
            let crc = ssx_formats::ghost::crc32(&b[start..]);
            b.extend_from_slice(&crc.to_le_bytes());
        }
        for (raw, _) in &self.refused {
            b.extend_from_slice(raw);
        }
        b
    }

    pub fn refused(&self) -> impl Iterator<Item = &str> {
        self.refused.iter().map(|(_, why)| why.as_str())
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, id: &ContentId) -> Option<&AddedRow> {
        self.rows.get(id)
    }

    pub fn own_slot(&self, id: &ContentId, profile_best: u32) -> Option<usize> {
        self.rows.get(id).filter(|r| r.score == profile_best).and_then(|r| r.slot)
    }

    pub fn container(&self, id: &ContentId, slot: usize) -> Option<&[u8]> {
        self.rows.get(id).filter(|r| r.slot == Some(slot) && !r.container.is_empty()).map(|r| r.container.as_slice())
    }

    fn free_slot(&self) -> Option<usize> {
        let claimed = |s: usize| {
            self.rows.values().any(|r| r.slot == Some(s))
                || self.refused.iter().any(|(raw, _)| frame(raw, 0).is_some_and(|(f, _)| usize::from(f.slot) == s))
        };
        (0..SLOTS).find(|&s| !claimed(s))
    }

    pub fn keep(&mut self, id: &ContentId, score: u32, container: Vec<u8>) -> Result<Option<usize>> {
        if container.is_empty() || container.len() > MAX_SLOT_CONTAINER {
            bail!("{id}: a ghost of {} bytes (a slot holds 1…{MAX_SLOT_CONTAINER})", container.len());
        }
        self.room_for(id)?;
        let slot = self.rows.get(id).and_then(|r| r.slot).or_else(|| self.free_slot());
        let container = if slot.is_some() { container } else { Vec::new() };
        self.rows.insert(id.clone(), AddedRow { score, slot, container });
        Ok(slot)
    }

    pub fn keep_in_memory(&mut self, id: &ContentId, score: u32) -> Result<Option<usize>> {
        self.room_for(id)?;
        let row = self.rows.entry(id.clone()).or_insert(AddedRow { score, slot: None, container: Vec::new() });
        row.score = score;
        Ok(row.slot)
    }

    fn room_for(&self, id: &ContentId) -> Result<()> {
        if !self.rows.contains_key(id) && self.rows.len() + self.refused.len() >= MAX_ROWS {
            bail!("{id}: the added events' ghosts file holds {MAX_ROWS} rows already");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
