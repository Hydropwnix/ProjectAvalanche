use std::io::{Read, Seek, SeekFrom};

// PORT(choice): the tags of a song are read within 1 MiB of reads per file,
// counted as bytes read rather than as the file's first 1 MiB: an MP4's `moov` may follow its audio (FFmpeg writes it
// last unless asked), a FLAC or ID3v2 picture may precede the text; frames, boxes, blocks and pages are passed by
// seeking to the next header. The console played no player's files.
pub const MAX_READ: u64 = 1 << 20;
pub const MAX_TEXT: usize = 256;
const MAX_VALUE: usize = 1024;
pub const MAX_ITEMS: usize = 1024;

pub type Text = Option<Result<String, String>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Text,
    pub artist: Text,
}

impl Tags {
    pub fn title(&self) -> Option<&str> {
        self.title.as_ref().and_then(|t| t.as_deref().ok())
    }

    pub fn artist(&self) -> Option<&str> {
        self.artist.as_ref().and_then(|t| t.as_deref().ok())
    }

    fn done(&self) -> bool {
        self.title.is_some() && self.artist.is_some()
    }

    fn wants(&self, field: Field) -> bool {
        match field {
            Field::Title => self.title.is_none(),
            Field::Artist => self.artist.is_none(),
        }
    }

    fn set(&mut self, field: Field, text: Result<String, String>) {
        let slot = match field {
            Field::Title => &mut self.title,
            Field::Artist => &mut self.artist,
        };
        if slot.is_none() {
            *slot = Some(text.and_then(checked));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Title,
    Artist,
}

pub trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

struct File<'a> {
    f: &'a mut dyn Source,
    len: u64,
    left: u64,
}

impl File<'_> {
    fn read_at(&mut self, at: u64, n: usize) -> Result<Vec<u8>, String> {
        if at.checked_add(n as u64).is_none_or(|end| end > self.len) {
            return Err(format!("{n} bytes at byte {at} run past the file's end ({} bytes)", self.len));
        }
        if n as u64 > self.left {
            return Err(format!("the tags need more than {MAX_READ} bytes read"));
        }
        self.left -= n as u64;
        let io = |e: std::io::Error| format!("the file cannot be read ({})", e.kind());
        self.f.seek(SeekFrom::Start(at)).map_err(io)?;
        let mut out = vec![0; n];
        self.f.read_exact(&mut out).map_err(io)?;
        Ok(out)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub tags: Result<Tags, String>,
    pub bytes: u64,
}

pub fn read(f: &mut dyn Source, len: u64, extension: &str) -> Reading {
    let mut file = File { f, len, left: MAX_READ };
    let mut tags = Tags::default();
    let walked = match extension.to_ascii_lowercase().as_str() {
        "mp3" => id3v2(&mut file, &mut tags),
        "m4a" => mp4(&mut file, &mut tags),
        "ogg" => ogg(&mut file, &mut tags),
        "flac" => flac(&mut file, &mut tags),
        _ => Ok(()),
    };
    let bytes = MAX_READ - file.left;
    let tags = match walked {
        Err(why) if tags == Tags::default() => Err(why),
        _ => Ok(tags),
    };
    Reading { tags, bytes }
}

fn checked(text: String) -> Result<String, String> {
    crate::strings::check_line(&text, MAX_TEXT, MAX_TEXT)?;
    Ok(text)
}

fn utf8(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|e| {
        let at = e.utf8_error().valid_up_to();
        format!("a cut or invalid UTF-8 sequence at byte {at}")
    })
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn utf16(bytes: &[u8], big: bool) -> Result<String, String> {
    let (units, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err("a cut UTF-16 sequence (an odd number of bytes)".into());
    }
    let units = units.iter().map(|&u| if big { u16::from_be_bytes(u) } else { u16::from_le_bytes(u) });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|e| format!("an unpaired UTF-16 surrogate {:#06x}", e.unpaired_surrogate()))
}

fn u32be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn too_long() -> String {
    format!("a text longer than {MAX_TEXT} bytes")
}

trait Region {
    fn len(&self) -> u64;
    fn get(&mut self, at: u64, n: usize) -> Result<Vec<u8>, String>;
}

struct InFile<'a, 'b> {
    file: &'a mut File<'b>,
    start: u64,
    len: u64,
}

impl Region for InFile<'_, '_> {
    fn len(&self) -> u64 {
        self.len
    }

    fn get(&mut self, at: u64, n: usize) -> Result<Vec<u8>, String> {
        if at.checked_add(n as u64).is_none_or(|end| end > self.len) {
            return Err(format!("{n} bytes at byte {at} run past their container's end ({} bytes)", self.len));
        }
        self.file.read_at(self.start + at, n)
    }
}

impl Region for Vec<u8> {
    fn len(&self) -> u64 {
        self.as_slice().len() as u64
    }

    fn get(&mut self, at: u64, n: usize) -> Result<Vec<u8>, String> {
        usize::try_from(at)
            .ok()
            .and_then(|at| self.as_slice().get(at..at.checked_add(n)?))
            .map(<[u8]>::to_vec)
            .ok_or_else(|| format!("{n} bytes at byte {at} run past the tag's end"))
    }
}

fn synchsafe(b: &[u8]) -> Result<u64, String> {
    if b.iter().any(|&x| x >= 0x80) {
        return Err("a size that is not synchsafe (a byte of 0x80 or more)".into());
    }
    Ok(b.iter().fold(0u64, |s, &x| s << 7 | u64::from(x)))
}

fn resync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut after_ff = false;
    for &x in b {
        if !(after_ff && x == 0) {
            out.push(x);
        }
        after_ff = x == 0xFF;
    }
    out
}

fn id3v2(file: &mut File, tags: &mut Tags) -> Result<(), String> {
    if file.len < 10 {
        return Ok(());
    }
    let h = file.read_at(0, 10)?;
    if &h[..3] != b"ID3" {
        return Ok(());
    }
    let (major, flags) = (h[3], h[5]);
    if !(2..=4).contains(&major) || h[4] == 0xFF {
        return Err(format!("an ID3v2 tag of the unknown version 2.{major}.{}", h[4]));
    }
    let size = synchsafe(&h[6..10])?;
    if 10 + size > file.len {
        return Err(format!("the ID3v2 tag states {size} bytes, past the file's end"));
    }
    if major == 2 && flags & 0x40 != 0 {
        return Err("a compressed ID3v2.2 tag (the version defines no scheme)".into());
    }
    let extended = major >= 3 && flags & 0x40 != 0;
    if major < 4 && flags & 0x80 != 0 {
        let n = size.min(file.left);
        let mut body = resync(&file.read_at(10, usize::try_from(n).map_err(|_| "a tag too large to read")?)?);
        return frames(&mut body, major, extended, false, n < size, tags);
    }
    let mut body = InFile { file, start: 10, len: size };
    frames(&mut body, major, extended, major == 4 && flags & 0x80 != 0, false, tags)
}

fn frames(
    r: &mut dyn Region,
    major: u8,
    extended: bool,
    all_unsync: bool,
    cut: bool,
    tags: &mut Tags,
) -> Result<(), String> {
    let budget = || format!("the tags need more than {MAX_READ} bytes read");
    let mut at = 0u64;
    if extended {
        let e = r.get(0, 4)?;
        at = if major == 3 { 4 + u64::from(u32be(&e)) } else { synchsafe(&e)?.max(4) };
    }
    let (id_len, head) = if major == 2 { (3, 6u64) } else { (4, 10u64) };
    for _ in 0..MAX_ITEMS {
        if tags.done() {
            return Ok(());
        }
        if at + head > r.len() {
            return if cut { Err(budget()) } else { Ok(()) };
        }
        let h = r.get(at, head as usize)?;
        if h[0] == 0 {
            return Ok(());
        }
        let id = &h[..id_len];
        if !id.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
            return Err(format!("no ID3v2 frame at byte {} of the tag", at + 10));
        }
        let size = match major {
            2 => u64::from(h[3]) << 16 | u64::from(h[4]) << 8 | u64::from(h[5]),
            3 => u64::from(u32be(&h[4..8])),
            _ => synchsafe(&h[4..8])?,
        };
        let body = at + head;
        if body + size > r.len() && cut {
            return Err(budget());
        }
        if body + size > r.len() {
            let name = String::from_utf8_lossy(id);
            return Err(format!("the frame {name} states {size} bytes, past the tag's end"));
        }
        let field = match id {
            b"TT2" | b"TIT2" => Some(Field::Title),
            b"TP1" | b"TPE1" => Some(Field::Artist),
            _ => None,
        };
        if let Some(field) = field.filter(|f| tags.wants(*f)) {
            let format = if major == 2 { 0 } else { h[9] };
            tags.set(field, frame_text(r, body, size, major, format, all_unsync));
        }
        at = body + size;
    }
    Ok(())
}

fn frame_text(
    r: &mut dyn Region,
    body: u64,
    size: u64,
    major: u8,
    format: u8,
    all_unsync: bool,
) -> Result<String, String> {
    let (extra, compressed, encrypted, unsync) = match major {
        3 => (u64::from(format & 0x20 != 0), format & 0x80 != 0, format & 0x40 != 0, false),
        4 => (
            u64::from(format & 0x40 != 0) + 4 * u64::from(format & 0x01 != 0),
            format & 0x08 != 0,
            format & 0x04 != 0,
            all_unsync || format & 0x02 != 0,
        ),
        _ => (0, false, false, false),
    };
    if compressed || encrypted {
        return Err(format!("the frame is {}", if compressed { "compressed" } else { "encrypted" }));
    }
    let stored = size.checked_sub(extra).ok_or("a frame shorter than its extra bytes")?;
    let n = stored.min(MAX_VALUE as u64) as usize;
    let data = r.get(body + extra, n)?;
    let data = if unsync { resync(&data) } else { data };
    id3_text(&data, n as u64 == stored)
}

fn id3_text(data: &[u8], whole: bool) -> Result<String, String> {
    let (&encoding, rest) = data.split_first().ok_or("an empty text frame")?;
    match encoding {
        0 | 3 => {
            let value = match rest.iter().position(|&b| b == 0) {
                Some(end) => &rest[..end],
                None if whole => rest,
                None => return Err(too_long()),
            };
            if encoding == 0 { Ok(latin1(value)) } else { utf8(value.to_vec()) }
        }
        1 | 2 => {
            let (units, _) = rest.as_chunks::<2>();
            let value = match units.iter().position(|u| *u == [0, 0]) {
                Some(end) => &rest[..2 * end],
                None if whole => rest,
                None => return Err(too_long()),
            };
            if encoding == 2 {
                return utf16(value, true);
            }
            match value {
                [0xFE, 0xFF, text @ ..] => utf16(text, true),
                [0xFF, 0xFE, text @ ..] => utf16(text, false),
                _ => Err("UTF-16 text without its byte-order mark".into()),
            }
        }
        other => Err(format!("the unknown text encoding {other}")),
    }
}

#[derive(Clone, Copy, Debug)]
struct Bx {
    kind: [u8; 4],
    body: u64,
    end: u64,
}

struct Boxes {
    at: u64,
    end: u64,
    seen: usize,
    top: bool,
}

impl Boxes {
    fn file(file: &File) -> Self {
        Boxes { at: 0, end: file.len, seen: 0, top: true }
    }

    fn of(parent: Bx, skip: u64) -> Self {
        Boxes { at: parent.body.saturating_add(skip).min(parent.end), end: parent.end, seen: 0, top: false }
    }

    fn next(&mut self, file: &mut File) -> Result<Option<Bx>, String> {
        if self.at >= self.end {
            return Ok(None);
        }
        self.seen += 1;
        if self.seen > MAX_ITEMS {
            return Err(format!("more than {MAX_ITEMS} boxes in one box"));
        }
        let at = self.at;
        if self.end - at < 8 {
            return Err(format!("a box header cut short at byte {at}"));
        }
        let h = file.read_at(at, 8)?;
        let kind = [h[4], h[5], h[6], h[7]];
        let (head, size) = match u32be(&h) {
            0 if self.top => (8, self.end - at),
            0 => return Err(format!("a box to the file's end inside another at byte {at}")),
            1 if self.end - at >= 16 => {
                let l = file.read_at(at + 8, 8)?;
                (16, u64::from_be_bytes([l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7]]))
            }
            1 => return Err(format!("a box header cut short at byte {at}")),
            n => (8, u64::from(n)),
        };
        if size < head || size > self.end - at {
            let name = kind.escape_ascii();
            return Err(format!("the box {name} at byte {at} states {size} bytes, outside its parent"));
        }
        self.at = at + size;
        Ok(Some(Bx { kind, body: at + head, end: at + size }))
    }

    fn find(&mut self, file: &mut File, kind: &[u8; 4]) -> Result<Option<Bx>, String> {
        while let Some(b) = self.next(file)? {
            if b.kind == *kind {
                return Ok(Some(b));
            }
        }
        Ok(None)
    }
}

fn mp4(file: &mut File, tags: &mut Tags) -> Result<(), String> {
    if file.len < 8 || file.read_at(0, 8)?[4..8] != *b"ftyp" {
        return Err("not an MP4 file (its first box is not ftyp)".into());
    }
    let mut top = Boxes::file(file);
    top.next(file)?;
    let Some(moov) = top.find(file, b"moov")? else { return Ok(()) };
    let mut metas = Vec::new();
    let mut inside = Boxes::of(moov, 0);
    while let Some(b) = inside.next(file)? {
        match &b.kind {
            b"udta" => {
                if let Some(m) = Boxes::of(b, 0).find(file, b"meta")? {
                    metas.insert(0, m);
                }
            }
            b"meta" => metas.push(b),
            _ => {}
        }
    }
    for meta in metas {
        items(file, meta, tags)?;
        if tags.done() {
            break;
        }
    }
    Ok(())
}

fn items(file: &mut File, meta: Bx, tags: &mut Tags) -> Result<(), String> {
    if meta.end - meta.body < 8 {
        return Ok(());
    }
    let peek = file.read_at(meta.body, 8)?;
    let mut kids = Boxes::of(meta, if &peek[4..8] == b"hdlr" { 0 } else { 4 });
    let (mut mdir, mut ilst) = (false, None);
    while let Some(b) = kids.next(file)? {
        match &b.kind {
            b"hdlr" if b.end - b.body >= 12 => mdir = file.read_at(b.body + 8, 4)? == b"mdir",
            b"ilst" => ilst = Some(b),
            _ => {}
        }
    }
    let Some(ilst) = ilst.filter(|_| mdir) else { return Ok(()) };
    let mut list = Boxes::of(ilst, 0);
    while let Some(item) = list.next(file)? {
        let field = match &item.kind {
            [0xA9, b'n', b'a', b'm'] => Field::Title,
            [0xA9, b'A', b'R', b'T'] => Field::Artist,
            _ => continue,
        };
        if !tags.wants(field) {
            continue;
        }
        let text = match Boxes::of(item, 0).find(file, b"data")? {
            Some(data) => data_text(file, data),
            None => Err("an item without a data box".into()),
        };
        tags.set(field, text);
        if tags.done() {
            break;
        }
    }
    Ok(())
}

fn data_text(file: &mut File, data: Bx) -> Result<String, String> {
    let len = data.end - data.body;
    if len < 8 {
        return Err("a data box cut short".into());
    }
    let ty = u32be(&file.read_at(data.body, 4)?);
    if len - 8 > MAX_VALUE as u64 {
        return Err(too_long());
    }
    let value = file.read_at(data.body + 8, (len - 8) as usize)?;
    match ty {
        1 => utf8(value),
        2 => utf16(&value, true),
        other => Err(format!("a data box of the type {other}, not text")),
    }
}

trait Stream {
    fn take(&mut self, n: usize) -> Result<Vec<u8>, String>;
    fn pass(&mut self, n: u64) -> Result<(), String>;
}

impl Stream for InFile<'_, '_> {
    fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let out = self.get(0, n)?;
        self.pass(n as u64)?;
        Ok(out)
    }

    fn pass(&mut self, n: u64) -> Result<(), String> {
        if n > self.len {
            return Err(format!("{n} bytes more than the {} left", self.len));
        }
        (self.start, self.len) = (self.start + n, self.len - n);
        Ok(())
    }
}

fn comments(s: &mut dyn Stream, tags: &mut Tags) -> Result<(), String> {
    let vendor = u32le(&s.take(4)?);
    s.pass(u64::from(vendor))?;
    let count = u32le(&s.take(4)?);
    for _ in 0..(count as usize).min(MAX_ITEMS) {
        let len = u64::from(u32le(&s.take(4)?));
        let head = len.min(("ARTIST=".len() + MAX_VALUE) as u64);
        let c = s.take(head as usize)?;
        s.pass(len - head)?;
        let Some(eq) = c.iter().position(|&b| b == b'=') else { continue };
        let field = match &c[..eq] {
            n if n.eq_ignore_ascii_case(b"TITLE") => Field::Title,
            n if n.eq_ignore_ascii_case(b"ARTIST") => Field::Artist,
            _ => continue,
        };
        if !tags.wants(field) {
            continue;
        }
        tags.set(field, if head < len { Err(too_long()) } else { utf8(c[eq + 1..].to_vec()) });
        if tags.done() {
            break;
        }
    }
    Ok(())
}

fn flac(file: &mut File, tags: &mut Tags) -> Result<(), String> {
    if file.len < 4 || file.read_at(0, 4)? != b"fLaC" {
        return Err("not a FLAC file (no fLaC at its start)".into());
    }
    let mut at = 4u64;
    for _ in 0..MAX_ITEMS {
        if file.len - at < 4 {
            return Err(format!("a metadata block's header cut short at byte {at}"));
        }
        let h = file.read_at(at, 4)?;
        let (last, kind) = (h[0] & 0x80 != 0, h[0] & 0x7F);
        let size = u64::from(h[1]) << 16 | u64::from(h[2]) << 8 | u64::from(h[3]);
        if at + 4 + size > file.len {
            return Err(format!("the metadata block at byte {at} states {size} bytes, past the file's end"));
        }
        if kind == 4 {
            return comments(&mut InFile { file, start: at + 4, len: size }, tags);
        }
        if last {
            return Ok(());
        }
        at += 4 + size;
    }
    Ok(())
}

struct Ogg<'a, 'b> {
    file: &'a mut File<'b>,
    serial: u32,
    next_page: u64,
    lacing: Vec<u8>,
    seg: usize,
    at: u64,
    left: u64,
    open: bool,
    fresh: bool,
    pages: usize,
}

impl Ogg<'_, '_> {
    fn page(&mut self) -> Result<u8, String> {
        loop {
            self.pages += 1;
            if self.pages > MAX_ITEMS {
                return Err(format!("more than {MAX_ITEMS} pages before the comment header's end"));
            }
            let at = self.next_page;
            let h = self.file.read_at(at, 27)?;
            if &h[..4] != b"OggS" || h[4] != 0 {
                return Err(format!("no Ogg page at byte {at}"));
            }
            let lacing = self.file.read_at(at + 27, usize::from(h[26]))?;
            let body = at + 27 + lacing.len() as u64;
            self.next_page = body + lacing.iter().map(|&v| u64::from(v)).sum::<u64>();
            if self.next_page > self.file.len {
                return Err(format!("the Ogg page at byte {at} runs past the file's end"));
            }
            if u32le(&h[14..18]) == self.serial {
                (self.lacing, self.seg, self.at, self.left) = (lacing, 0, body, 0);
                return Ok(h[5]);
            }
        }
    }

    fn begin(&mut self) {
        (self.open, self.fresh) = (true, true);
    }

    fn more(&mut self) -> Result<bool, String> {
        while self.left == 0 {
            if !self.open {
                return Ok(false);
            }
            if self.seg == self.lacing.len() {
                let continued = self.page()? & 1 != 0;
                if continued == self.fresh {
                    return Err(format!("an Ogg page at byte {} is marked wrongly as continued or not", self.at));
                }
                continue;
            }
            let v = self.lacing[self.seg];
            (self.seg, self.left, self.open, self.fresh) = (self.seg + 1, u64::from(v), v == 255, false);
        }
        Ok(true)
    }

    fn finish(&mut self) -> Result<(), String> {
        while self.more()? {
            (self.at, self.left) = (self.at + self.left, 0);
        }
        Ok(())
    }
}

impl Stream for Ogg<'_, '_> {
    fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(n.min(MAX_VALUE * 2));
        while out.len() < n {
            if !self.more()? {
                return Err("an Ogg packet ends early".into());
            }
            let k = self.left.min((n - out.len()) as u64);
            out.extend(self.file.read_at(self.at, k as usize)?);
            (self.at, self.left) = (self.at + k, self.left - k);
        }
        Ok(out)
    }

    fn pass(&mut self, mut n: u64) -> Result<(), String> {
        while n > 0 {
            if !self.more()? {
                return Err("an Ogg packet ends early".into());
            }
            let k = self.left.min(n);
            (self.at, self.left, n) = (self.at + k, self.left - k, n - k);
        }
        Ok(())
    }
}

fn ogg(file: &mut File, tags: &mut Tags) -> Result<(), String> {
    if file.len < 27 {
        return Err("not an Ogg file (shorter than a page's header)".into());
    }
    let h = file.read_at(0, 27)?;
    if &h[..4] != b"OggS" || h[5] & 0x02 == 0 {
        return Err("not an Ogg file (no page beginning a stream at its start)".into());
    }
    let mut s = Ogg {
        file,
        serial: u32le(&h[14..18]),
        next_page: 0,
        lacing: Vec::new(),
        seg: 0,
        at: 0,
        left: 0,
        open: false,
        fresh: true,
        pages: 0,
    };
    s.begin();
    if s.take(7)? != b"\x01vorbis" {
        return Ok(());
    }
    s.finish()?;
    s.begin();
    if s.take(7)? != b"\x03vorbis" {
        return Err("the second Ogg packet is not a Vorbis comment header".into());
    }
    comments(&mut s, tags)
}

#[cfg(test)]
mod tests;
