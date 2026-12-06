#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct M4aInfo {
    pub channels: u16,
    pub rate: u32,
    pub frames: u64,
}

const MAX_CHILDREN: usize = 1024;
const MAX_SAMPLES: u64 = 1 << 20;
const MAX_PACKET: u32 = 8192;
pub(super) const MAX_MOOV: u64 = 40 << 20;
const PACKET_FRAMES: u64 = 1024;
const RATES: [u32; 13] =
    [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];

#[derive(Clone, Copy)]
struct Bx {
    kind: [u8; 4],
    start: usize,
    body: usize,
    end: usize,
}

impl Bx {
    fn name(&self) -> String {
        self.kind.iter().map(|&c| if c.is_ascii_graphic() { c as char } else { '?' }).collect()
    }
}

fn children(b: &[u8], start: usize, end: usize) -> Result<Vec<Bx>, String> {
    let mut out = Vec::new();
    let mut at = start;
    while at < end {
        if out.len() == MAX_CHILDREN {
            return Err(format!("more than {MAX_CHILDREN} boxes at byte {start}"));
        }
        let h = b
            .get(at..at + 8)
            .filter(|_| at + 8 <= end)
            .ok_or_else(|| format!("a box header cut short at byte {at}"))?;
        let size = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
        let kind = [h[4], h[5], h[6], h[7]];
        let (body, size) = match size {
            0 if end == b.len() => (at + 8, (end - at) as u64),
            0 => return Err(format!("a box to the file's end inside another at byte {at}")),
            1 => {
                let l = b.get(at + 8..at + 16).ok_or_else(|| format!("a large box header cut short at byte {at}"))?;
                (at + 16, u64::from_be_bytes([l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7]]))
            }
            s => (at + 8, s),
        };
        let stop = usize::try_from(size).ok().and_then(|s| at.checked_add(s)).filter(|&e| e <= end && e >= body);
        let stop = stop.ok_or_else(|| {
            format!(
                "the box {} at byte {at} states {size} bytes, past its parent's end",
                String::from_utf8_lossy(&kind)
            )
        })?;
        out.push(Bx { kind, start: at, body, end: stop });
        at = stop;
    }
    Ok(out)
}

fn one(b: &[u8], parent: &Bx, kind: &[u8; 4], skip: usize) -> Result<Bx, String> {
    let all: Vec<Bx> = children(b, parent.body + skip, parent.end)?.into_iter().filter(|c| &c.kind == kind).collect();
    match all[..] {
        [c] => Ok(c),
        _ => {
            Err(format!("{} holds {} {} boxes (one expected)", parent.name(), all.len(), String::from_utf8_lossy(kind)))
        }
    }
}

fn u32_at(b: &[u8], at: usize, end: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .filter(|_| at + 4 <= end)
        .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
        .ok_or_else(|| format!("a field cut short at byte {at}"))
}

fn table(b: &[u8], x: &Bx, skip: usize, width: usize) -> Result<(usize, usize), String> {
    let count = u32_at(b, x.body + 4 + skip, x.end)? as usize;
    let first = x.body + 8 + skip;
    if (x.end - first) / width < count || count as u64 > MAX_SAMPLES {
        return Err(format!("{} states {count} entries its {} bytes cannot hold", x.name(), x.end - x.body));
    }
    Ok((first, count))
}

fn descriptor(b: &[u8], at: usize, end: usize, tag: u8) -> Result<(usize, usize), String> {
    if at >= end || b.get(at) != Some(&tag) {
        return Err(format!("the esds lacks its descriptor {tag:#x}"));
    }
    let (mut len, mut k) = (0usize, at + 1);
    for i in 0..4 {
        let c = *b.get(k).filter(|_| k < end).ok_or("an esds descriptor cut short")?;
        len = len << 7 | usize::from(c & 0x7F);
        k += 1;
        if c & 0x80 == 0 {
            break;
        }
        if i == 3 {
            return Err("an esds descriptor's length runs past four bytes".into());
        }
    }
    let stop = k.checked_add(len).filter(|&e| e <= end).ok_or("an esds descriptor past its box's end")?;
    Ok((k, stop))
}

fn audio_config(b: &[u8], esds: &Bx) -> Result<(u32, u16), String> {
    let (es, es_end) = descriptor(b, esds.body + 4, esds.end, 0x03)?;
    let flags = *b.get(es + 2).ok_or("an esds cut short")?;
    let mut at = es + 3 + if flags & 0x80 != 0 { 2 } else { 0 } + if flags & 0x20 != 0 { 2 } else { 0 };
    if flags & 0x40 != 0 {
        at += 1 + usize::from(*b.get(at).ok_or("an esds cut short")?);
    }
    let (dc, dc_end) = descriptor(b, at, es_end, 0x04)?;
    if b.get(dc) != Some(&0x40) {
        return Err("its stream is not MPEG-4 audio (object type indication 0x40)".into());
    }
    let (asc, asc_end) = descriptor(b, dc + 13, dc_end, 0x05)?;
    let c = b.get(asc..asc_end).filter(|c| c.len() >= 2).ok_or("an AudioSpecificConfig cut short")?;
    let bits = u32::from_be_bytes([c[0], c[1], *c.get(2).unwrap_or(&0), *c.get(3).unwrap_or(&0)]);
    let aot = bits >> 27;
    if aot != 2 {
        return Err(format!("AAC of object type {aot}: only AAC-LC (2) is taken"));
    }
    let sfi = (bits >> 23) & 0xF;
    let rate =
        *RATES.get(sfi as usize).ok_or_else(|| format!("the sampling frequency index {sfi} (no explicit rates)"))?;
    let channels = ((bits >> 19) & 0xF) as u16;
    if !(1..=2).contains(&channels) {
        return Err(format!("the channel configuration {channels} (mono or stereo taken)"));
    }
    if (bits >> 16) & 7 != 0 {
        return Err("a frame length of 960, a core coder or an extension flag (not taken)".into());
    }
    Ok((rate, channels))
}

pub(super) fn top_level(kind: &[u8; 4]) -> Result<bool, String> {
    match kind {
        b"moof" | b"mvex" | b"sidx" => Err("a fragmented MP4 (not taken)".into()),
        b"mdat" => Ok(true),
        b"ftyp" | b"moov" | b"free" | b"skip" | b"wide" | b"uuid" | b"udta" | b"meta" | b"pdin" => Ok(false),
        k => Err(format!("an unknown top-level box {}", String::from_utf8_lossy(k))),
    }
}

pub(super) fn walk(b: &[u8]) -> Result<M4aInfo, String> {
    let top = children(b, 0, b.len())?;
    if top.first().map(|x| &x.kind) != Some(b"ftyp") {
        return Err("its first box is not ftyp".into());
    }
    let mut mdat = Vec::new();
    for x in &top {
        if top_level(&x.kind).map_err(|e| format!("{e} at byte {}", x.start))? {
            mdat.push((x.body as u64, x.end as u64));
        }
    }
    let moov: Vec<&Bx> = top.iter().filter(|x| &x.kind == b"moov").collect();
    let [moov] = moov[..] else { return Err(format!("{} moov boxes (one expected)", moov.len())) };
    if (moov.end - moov.start) as u64 > MAX_MOOV {
        return Err(format!("a moov box of {} bytes (at most {MAX_MOOV})", moov.end - moov.start));
    }
    walk_moov(&b[moov.start..moov.end], &mdat)
}

pub(super) fn walk_moov(m: &[u8], mdat: &[(u64, u64)]) -> Result<M4aInfo, String> {
    let b = m;
    let moov = *children(b, 0, b.len())?.first().filter(|x| &x.kind == b"moov").ok_or("no moov box")?;
    if children(b, moov.body, moov.end)?.iter().any(|c| &c.kind == b"mvex") {
        return Err("a fragmented MP4 (not taken)".into());
    }
    let trak = one(b, &moov, b"trak", 0)?;
    let mdia = one(b, &trak, b"mdia", 0)?;
    let hdlr = one(b, &mdia, b"hdlr", 0)?;
    if b.get(hdlr.body + 8..hdlr.body + 12) != Some(b"soun") {
        return Err("its one track is not a sound track".into());
    }
    let stbl = one(b, &one(b, &mdia, b"minf", 0)?, b"stbl", 0)?;
    let stsd = one(b, &stbl, b"stsd", 0)?;
    if u32_at(b, stsd.body + 4, stsd.end)? != 1 {
        return Err("stsd states other than one sample entry".into());
    }
    let mp4a = one(b, &stsd, b"mp4a", 8)?;
    let version = u32_at(b, mp4a.body + 8, mp4a.end)? >> 16;
    let skip = match version {
        0 => 28,
        1 => 44,
        v => return Err(format!("an mp4a sample entry of version {v}")),
    };
    let (rate, channels) = audio_config(b, &one(b, &mp4a, b"esds", skip)?)?;
    let stsz = one(b, &stbl, b"stsz", 0)?;
    let fixed = u32_at(b, stsz.body + 4, stsz.end)?;
    let (sizes_at, samples) =
        if fixed == 0 { table(b, &stsz, 4, 4)? } else { (0, u32_at(b, stsz.body + 8, stsz.end)? as usize) };
    if samples == 0 || samples as u64 > MAX_SAMPLES {
        return Err(format!("{samples} samples (1 to {MAX_SAMPLES} taken)"));
    }
    let stts = one(b, &stbl, b"stts", 0)?;
    let (tts, n) = table(b, &stts, 0, 8)?;
    let timed: u64 = (0..n).map(|i| u64::from(u32_at(b, tts + 8 * i, stts.end).unwrap_or(0))).sum();
    if timed != samples as u64 {
        return Err(format!("stts times {timed} samples, stsz sizes {samples}"));
    }
    let wide = children(b, stbl.body, stbl.end)?.iter().any(|c| &c.kind == b"co64");
    let co = one(b, &stbl, if wide { b"co64" } else { b"stco" }, 0)?;
    let (offsets, chunks) = table(b, &co, 0, if wide { 8 } else { 4 })?;
    let stsc = one(b, &stbl, b"stsc", 0)?;
    let (runs, nruns) = table(b, &stsc, 0, 12)?;
    let size = |i: usize| if fixed != 0 { Ok(fixed) } else { u32_at(b, sizes_at + 4 * i, stsz.end) };
    let mut sample = 0usize;
    for r in 0..nruns {
        let first = u32_at(b, runs + 12 * r, stsc.end)? as usize;
        let per = u32_at(b, runs + 12 * r + 4, stsc.end)? as usize;
        let next = if r + 1 < nruns { u32_at(b, runs + 12 * (r + 1), stsc.end)? as usize } else { chunks + 1 };
        if first == 0
            || (r == 0 && first != 1)
            || next <= first
            || next > chunks + 1
            || per == 0
            || u32_at(b, runs + 12 * r + 8, stsc.end)? != 1
        {
            return Err(format!("stsc's run {r} does not follow on its chunks"));
        }
        for chunk in first - 1..next - 1 {
            let mut at = if wide {
                let x = b.get(offsets + 8 * chunk..offsets + 8 * chunk + 8).ok_or("co64 cut short")?;
                u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]])
            } else {
                u64::from(u32_at(b, offsets + 4 * chunk, co.end)?)
            };
            for _ in 0..per {
                if sample == samples {
                    return Err("the chunks hold more samples than stsz sizes".into());
                }
                let len = size(sample)?;
                if len == 0 || len > MAX_PACKET {
                    return Err(format!("sample {sample} of {len} bytes (1 to {MAX_PACKET})"));
                }
                let stop = at.saturating_add(u64::from(len));
                if !mdat.iter().any(|&(s, e)| at >= s && stop <= e) {
                    return Err(format!("sample {sample} lies outside every mdat"));
                }
                (at, sample) = (stop, sample + 1);
            }
        }
    }
    if sample != samples {
        return Err(format!("the chunks hold {sample} samples, stsz sizes {samples}"));
    }
    Ok(M4aInfo { channels, rate, frames: samples as u64 * PACKET_FRAMES })
}
