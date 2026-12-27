//! The licensed songs' table `music_musicboxsonginfo.bin` (`MBSI`, AudioFramework `MusicBoxModule`,
//! `Docs/research/audio.md` §6.5): its records and their reader. Below the audio crate since pull request #184 moved the
//! music box into `ssx-audio`: the saves' in-game music list (`sfx::store`), the catalogue and the disc's music index
//! read it too.

use anyhow::{Context, Result, bail};
use ssx_formats::reader::Reader;

/// The first id a package's song gets (the disc's sample ids are 0x91…0xBC).
pub const FIRST_PACKAGE_SONG: u32 = 0xF000_0000;

/// One `MBSI` record (0x24 bytes, `audio.md` §6.5): sample id, six u32, the key / value strings; kept as is in the song
/// map `[0x8391AFF0]` (0x83112758, 0x83111DE0).
#[derive(Clone, Debug)]
pub struct Song {
    pub id: u32,
    pub unk: [u32; 6],
    pub info: Vec<(String, String)>,
}

impl Song {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.info.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn flag(&self, key: &str) -> bool {
        self.get(key) == Some("True")
    }
    pub fn label(&self) -> String {
        format!("{} - {}", self.get("Artist").unwrap_or("?"), self.get("Title").unwrap_or("?"))
    }

    /// The record's +0xC: the song's level (1 on the disc; written 0 / 1 from `InGameMusic`, read by 0x83111830).
    pub fn level(&self) -> u32 {
        self.unk[2]
    }

    /// The record's +0x14: the song's weight in the pick (0x83114088); weight 0 is no candidate (0x83112758).
    pub fn weight(&self) -> u32 {
        self.unk[4]
    }

    /// The record's +0x10: the weight a level without a race type gives back (0x83111AF8).
    pub fn default_weight(&self) -> u32 {
        self.unk[3]
    }
}

fn cstr(d: &[u8], o: usize) -> Result<String> {
    let s = d.get(o..).context("string offset past the end")?;
    let end = s.iter().position(|&b| b == 0).context("unterminated string")?;
    Ok(String::from_utf8_lossy(&s[..end]).into_owned())
}

/// `MBSI` (version 2.2): header, then `count` records of 0x24 bytes from `first`; each record's string pairs at its
/// table offset (`audio.md` §6.5). The header's fifth word is the record **count** (36 on the disc, 3 in Mount Eddie's
/// set), the sixth the first record's offset; the record size is fixed.
pub fn parse_song_info(d: &[u8]) -> Result<Vec<Song>> {
    let mut r = Reader::be(d);
    r.expect(b"MBSI")?;
    let mut h = [0u32; 6];
    for x in &mut h {
        *x = r.u32()?;
    }
    let (count, first) = (h[4] as usize, h[5] as usize);
    const RECORD: usize = 0x24;
    first
        .checked_add(count.checked_mul(RECORD).context("MBSI count")?)
        .filter(|&e| e <= d.len())
        .context("MBSI records past the end")?;
    let mut songs = Vec::with_capacity(count);
    for i in 0..count {
        let o = first + i * RECORD;
        r.seek(o)?;
        let id = r.u32()?;
        let mut unk = [0u32; 6];
        for x in &mut unk {
            *x = r.u32()?;
        }
        let (pairs, table) = (r.u32()? as usize, r.u32()? as usize);
        if pairs > 64 {
            bail!("MBSI record {id:#x}: {pairs} string pairs");
        }
        let mut info = Vec::with_capacity(pairs);
        for p in 0..pairs {
            r.seek(table.checked_add(8 * p).context("MBSI string table")?)?;
            let (k, v) = (r.u32()? as usize, r.u32()? as usize);
            info.push((cstr(d, k)?, cstr(d, v)?));
        }
        songs.push(Song { id, unk, info });
    }
    Ok(songs)
}
