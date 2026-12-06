use super::ReadRange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mp3Info {
    pub channels: u16,
    pub rate: u32,
    pub frames: u64,
    pub audio: (usize, usize),
}

const MAX_MPEG_FRAMES: u64 = 1 << 20;

const WINDOW: usize = 1 << 20;

const VBRI_AT: usize = 4 + 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    lsf: bool,
    rate: u32,
    channels: u16,
    crc: bool,
    len: usize,
}

impl Header {
    fn spf(&self) -> u64 {
        if self.lsf { 576 } else { 1152 }
    }

    fn side_info(&self) -> usize {
        match (self.lsf, self.channels) {
            (false, 1) => 17,
            (false, _) => 32,
            (true, 1) => 9,
            (true, _) => 17,
        }
    }

    fn header_len(&self) -> usize {
        if self.crc { 6 } else { 4 }
    }
}

fn header(h: &[u8], at: usize) -> Result<Header, String> {
    let h = h.get(..4).ok_or_else(|| format!("a frame header cut short at byte {at}"))?;
    let w = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
    if w >> 21 != 0x7FF {
        return Err(format!("no MPEG frame sync at byte {at}"));
    }
    let (version, layer) = ((w >> 19) & 3, (w >> 17) & 3);
    if version == 1 {
        return Err(format!("the reserved MPEG version at byte {at}"));
    }
    if layer != 1 {
        return Err(format!("a frame at byte {at} is not Layer III (MP3)"));
    }
    let lsf = version != 3;
    let (bi, ri) = ((w >> 12) & 0xF, (w >> 10) & 3);
    const MPEG1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const MPEG2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let kbps = match bi {
        0 => return Err(format!("a free-format frame at byte {at} (not taken)")),
        15 => return Err(format!("the invalid bitrate index 15 at byte {at}")),
        i if lsf => MPEG2[i as usize],
        i => MPEG1[i as usize],
    };
    let rate = match (version, ri) {
        (_, 3) => return Err(format!("the reserved sample rate index at byte {at}")),
        (3, i) => [44_100, 48_000, 32_000][i as usize],
        (2, i) => [22_050, 24_000, 16_000][i as usize],
        (_, i) => [11_025, 12_000, 8_000][i as usize],
    };
    if w & 3 == 2 {
        return Err(format!("the reserved emphasis at byte {at}"));
    }
    let padding = ((w >> 9) & 1) as usize;
    let channels = if (w >> 6) & 3 == 3 { 1 } else { 2 };
    let k = if lsf { 72 } else { 144 };
    let len = (k * kbps * 1000 / rate) as usize + padding;
    Ok(Header { lsf, rate, channels, crc: (w >> 16) & 1 == 0, len })
}

pub(super) fn id3v2_len(b: &[u8]) -> Result<usize, String> {
    if !b.starts_with(b"ID3") {
        return Ok(0);
    }
    let h = b.get(..10).ok_or("an ID3v2 header cut short")?;
    if !(2..=4).contains(&h[3]) || h[4] == 0xFF || h[6..10].iter().any(|&x| x >= 0x80) {
        return Err("an ID3v2 header of no known version or a bad size".into());
    }
    let size = h[6..10].iter().fold(0usize, |s, &x| s << 7 | usize::from(x));
    Ok(10 + size + if h[5] & 0x10 != 0 { 10 } else { 0 })
}

fn audio_end(tail: &[u8], size: usize, start: usize) -> Result<usize, String> {
    let from = size
        .checked_sub(tail.len())
        .filter(|&f| f <= size.saturating_sub(160))
        .ok_or("its last 160 bytes not given")?;
    let at = |o: usize, n: usize| o.checked_sub(from).and_then(|o| tail.get(o..o + n));
    let mut end = size;
    if end >= start + 128 && at(end - 128, 3).is_some_and(|t| t == b"TAG") {
        end -= 128;
    }
    if end >= start + 32 && at(end - 32, 8).is_some_and(|t| t == b"APETAGEX") {
        let f = at(end - 32, 32).ok_or("an APE tag footer cut short")?;
        let le = |o: usize| u32::from_le_bytes([f[o], f[o + 1], f[o + 2], f[o + 3]]) as usize;
        let (version, tag_size, flags) = (le(8), le(12), le(20));
        if version != 1000 && version != 2000 {
            return Err(format!("an APE tag of version {version}"));
        }
        let whole = tag_size.checked_add(if flags & 0x8000_0000 != 0 { 32 } else { 0 });
        end = whole
            .and_then(|w| end.checked_sub(w))
            .filter(|&e| e >= start)
            .ok_or("an APE tag larger than the file before it")?;
    }
    Ok(end)
}

pub(super) fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |mut crc, &x| {
        crc ^= u16::from(x);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 };
        }
        crc
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    Xing { count: Option<u64>, delay: u64, padding: u64 },
    Vbri { count: u64 },
}

fn tag(f: &[u8], h: &Header) -> Result<Option<Tag>, String> {
    if let Some(t) = xing(f, h)? {
        return Ok(Some(t));
    }
    let zeros = f.get(h.header_len()..VBRI_AT).is_some_and(|z| z.iter().all(|&x| x == 0));
    let v = f.get(VBRI_AT..VBRI_AT + 26).filter(|v| zeros && v.starts_with(b"VBRI") && v[4..6] == [0, 1]);
    Ok(v.map(|v| Tag::Vbri { count: u64::from(u32::from_be_bytes([v[14], v[15], v[16], v[17]])) }))
}

fn xing(f: &[u8], h: &Header) -> Result<Option<Tag>, String> {
    let off = 4 + h.side_info();
    let id = f.get(off..off + 4);
    if !matches!(id, Some(b"Xing") | Some(b"Info")) || f[h.header_len()..off].iter().any(|&x| x != 0) {
        return Ok(None);
    }
    let be = |o: usize| f.get(o..o + 4).map(|x| u64::from(u32::from_be_bytes([x[0], x[1], x[2], x[3]])));
    let flags = be(off + 4).ok_or("an Xing / Info header cut short")?;
    let count = if flags & 1 != 0 { Some(be(off + 8).ok_or("an Xing / Info header cut short")?) } else { None };
    let fields = [(1, 4), (2, 4), (4, 100), (8, 4)];
    let at = off + 8 + fields.iter().filter(|(bit, _)| flags & bit != 0).map(|(_, n)| n).sum::<usize>();
    let Some(ext) = f.get(at..at + 24) else { return Ok(Some(Tag::Xing { count, delay: 0, padding: 0 })) };
    let known = [b"LAME", b"Lavf", b"Lavc"].iter().any(|e| ext.starts_with(*e));
    if at + 36 <= f.len() && (h.crc || ext.starts_with(b"LAME")) {
        let stated = u16::from_be_bytes([f[at + 34], f[at + 35]]);
        if stated != 0 && stated != crc16(&f[..at + 34]) {
            return Err("its LAME tag's CRC does not match (damaged)".into());
        }
    }
    if !known {
        return Ok(Some(Tag::Xing { count, delay: 0, padding: 0 }));
    }
    let trim = u64::from(ext[21]) << 16 | u64::from(ext[22]) << 8 | u64::from(ext[23]);
    Ok(Some(Tag::Xing { count, delay: 529 + (trim >> 12), padding: (trim & 0xFFF).saturating_sub(529) }))
}

trait Source {
    fn bytes(&mut self, at: usize, len: usize) -> Result<&[u8], String>;
}

impl Source for &[u8] {
    fn bytes(&mut self, at: usize, len: usize) -> Result<&[u8], String> {
        at.checked_add(len).and_then(|e| self.get(at..e)).ok_or_else(|| format!("bytes {at}+{len} past the file's end"))
    }
}

struct Ranged<'r, 'a> {
    read: &'r mut ReadRange<'a>,
    end: usize,
    base: usize,
    window: Vec<u8>,
}

impl Source for Ranged<'_, '_> {
    fn bytes(&mut self, at: usize, len: usize) -> Result<&[u8], String> {
        let past = || format!("bytes {at}+{len} past the audio's end");
        let stop = at.checked_add(len).filter(|&s| s <= self.end).ok_or_else(past)?;
        if at < self.base || stop > self.base + self.window.len() {
            let n = WINDOW.max(len).min(self.end - at);
            self.window = (self.read)(at as u64, n as u64)?;
            self.base = at;
            if self.window.len() != n {
                return Err(format!("a read of {n} bytes at byte {at} gave {}", self.window.len()));
            }
        }
        Ok(&self.window[at - self.base..stop - self.base])
    }
}

fn frames(src: &mut impl Source, start: usize, end: usize) -> Result<Mp3Info, String> {
    let (mut at, mut first, mut walked, mut stated) = (start, None::<Header>, 0u64, None);
    while at < end {
        let h = header(src.bytes(at, (end - at).min(4))?, at)?;
        let f = *first.get_or_insert(h);
        if (h.lsf, h.rate, h.channels) != (f.lsf, f.rate, f.channels) {
            return Err(format!("the frame at byte {at} changes the version, rate or channels"));
        }
        let next = at
            .checked_add(h.len)
            .filter(|&n| n <= end)
            .ok_or_else(|| format!("the frame at byte {at} is cut short"))?;
        match tag(src.bytes(at, h.len)?, &h)? {
            Some(t) if at == start => stated = Some(t),
            Some(_) => return Err(format!("an Xing, Info or VBRI header at byte {at}, after the first frame")),
            None => walked += 1,
        }
        if walked > MAX_MPEG_FRAMES {
            return Err(format!("more than {MAX_MPEG_FRAMES} MPEG frames"));
        }
        at = next;
    }
    let first = first.ok_or("no MPEG frames")?;
    let frames = length(walked, &first, stated)?;
    Ok(Mp3Info { channels: first.channels, rate: first.rate, frames, audio: (start, end) })
}

fn length(walked: u64, h: &Header, stated: Option<Tag>) -> Result<u64, String> {
    let (count, trim) = match stated {
        None => (None, 0),
        Some(Tag::Xing { count: Some(c), delay, padding }) => (Some(("Xing / Info", c)), delay + padding),
        Some(Tag::Xing { count: None, delay, .. }) => (None, delay),
        Some(Tag::Vbri { count }) => (Some(("VBRI", count)), 0),
    };
    if let Some((kind, c)) = count
        && c != walked
    {
        return Err(format!("its {kind} header states {c} MPEG frames, the file holds {walked}"));
    }
    // PORT(choice): an MP3's length is the frames walked (at most 1 048 576) times 1 152 or 576 samples less what
    // symphonia 0.6.1's reader trims, the reader never cutting at a length it estimates (its source is unseekable); a
    // file no header of which states its length is walked whole by 1 MiB ranged reads before it is loaded; the
    // console's music was its own EALayer3 streams, no MP3.
    let total = (walked * h.spf()).checked_sub(trim).filter(|&n| n > 0);
    total.ok_or_else(|| "no audio frames after its LAME tag's trim".into())
}

pub(super) fn walk(b: &[u8]) -> Result<Mp3Info, String> {
    let (start, end) = audio_range(b)?;
    let mut src = b;
    frames(&mut src, start, end)
}

pub(super) fn stated(f: &[u8]) -> Result<Option<(u16, u32, u64)>, String> {
    let h = header(f, 0)?;
    let frame = f.get(..h.len).ok_or("the first frame is cut short")?;
    let t = tag(frame, &h)?;
    let count = match t {
        Some(Tag::Xing { count: Some(c), .. } | Tag::Vbri { count: c }) => c,
        _ => return Ok(None),
    };
    Ok(Some((h.channels, h.rate, length(count, &h, t)?)))
}

pub(super) fn walk_ranged(size: u64, read: &mut ReadRange<'_>) -> Result<(u16, u32, u64), String> {
    let size = usize::try_from(size).map_err(|_| "too large for this machine")?;
    let start = id3v2_len(&read(0, size.min(10) as u64)?)?;
    if start >= size {
        return Err("an ID3v2 tag past the file's end, or no audio after it".into());
    }
    let tail = read((size - size.min(160)) as u64, size.min(160) as u64)?;
    let end = audio_end(&tail, size, start)?;
    let m = frames(&mut Ranged { read, end, base: 0, window: Vec::new() }, start, end)?;
    Ok((m.channels, m.rate, m.frames))
}

pub(super) fn audio_range(b: &[u8]) -> Result<(usize, usize), String> {
    let start = id3v2_len(b)?;
    if start >= b.len() {
        return Err("an ID3v2 tag past the file's end, or no audio after it".into());
    }
    Ok((start, audio_end(b, b.len(), start)?))
}
