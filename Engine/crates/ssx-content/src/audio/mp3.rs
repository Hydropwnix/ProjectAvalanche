//! A port addition for mods: an MP3's (MPEG-1, -2 or -2.5 audio, layer III) channels, rate and length, from its frames'
//! headers. Its length is measured as its decoder gives it back: its frames of audio (not its Xing/Info frame, which
//! holds none), less the encoder's delay and padding a LAME tag states (what a gapless decoder leaves out). A decoder's
//! own trimming can differ from that by a few hundred frames, so an MP3's length is taken as near, not exact (`Format::
//! exact_length`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mp3Info {
    pub channels: u16,
    pub rate: u32,
    pub frames: u64,
}

/// A stream's first bytes: an ID3v2 tag's, or an MPEG audio layer III frame's.
pub(super) fn starts(b: &[u8]) -> bool {
    b.starts_with(b"ID3") || header(b, 0).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    /// 1 MPEG-1, 2 MPEG-2, 25 MPEG-2.5.
    version: u8,
    rate: u32,
    channels: u16,
    /// Its bytes, header included.
    len: usize,
    /// Its samples a channel.
    samples: u64,
}

const BITRATES_1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const BITRATES_2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// A layer III frame's header at `at`, if there's a whole valid one (not free format).
fn header(b: &[u8], at: usize) -> Option<Header> {
    let h = b.get(at..at + 4)?;
    if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = match (h[1] >> 3) & 3 {
        3 => 1,
        2 => 2,
        0 => 25,
        _ => return None,
    };
    // (layer III only)
    if (h[1] >> 1) & 3 != 1 {
        return None;
    }
    let bitrate_index = usize::from(h[2] >> 4);
    let rate_index = usize::from((h[2] >> 2) & 3);
    if bitrate_index == 0 || bitrate_index == 15 || rate_index == 3 {
        return None;
    }
    let base = [44_100, 48_000, 32_000][rate_index];
    let rate = match version {
        1 => base,
        2 => base / 2,
        _ => base / 4,
    };
    let kbps = if version == 1 { BITRATES_1[bitrate_index] } else { BITRATES_2[bitrate_index] };
    let padding = u32::from((h[2] >> 1) & 1);
    let per = if version == 1 { 144 } else { 72 };
    let len = (per * kbps * 1000 / rate + padding) as usize;
    let channels = if h[3] >> 6 == 3 { 1 } else { 2 };
    let samples = if version == 1 { 1152 } else { 576 };
    (len > 4).then_some(Header { version, rate, channels, len, samples })
}

/// Its ID3v2 tag's bytes at its start (0 if it has none).
fn id3_len(b: &[u8]) -> usize {
    if b.len() < 10 || !b.starts_with(b"ID3") {
        return 0;
    }
    let size = b[6..10].iter().fold(0usize, |s, &x| (s << 7) | usize::from(x & 0x7F));
    10 + size + if b[5] & 0x10 != 0 { 10 } else { 0 }
}

/// Where a frame's Xing/Info (or VBRI) header would be: after its side information.
fn xing_at(h: &Header) -> usize {
    match (h.version == 1, h.channels == 1) {
        (true, false) => 36,
        (true, true) | (false, false) => 21,
        (false, true) => 13,
    }
}

/// A first frame that's a Xing/Info or VBRI header (no audio), and the encoder's delay and padding its LAME tag
/// states, if it has one.
fn info_frame(b: &[u8], at: usize, h: &Header) -> Option<Option<(u64, u64)>> {
    let frame = b.get(at..at + h.len)?;
    let x = xing_at(h);
    if frame.get(36..40) == Some(b"VBRI") {
        return Some(None);
    }
    let tag = frame.get(x..x + 4)?;
    if tag != b"Xing" && tag != b"Info" {
        return None;
    }
    // (its fields, each there if its flag says so: frames, bytes, a 100-byte TOC, a quality; then the LAME tag)
    let flags = u32::from_be_bytes(frame.get(x + 4..x + 8)?.try_into().ok()?);
    let mut o = x + 8;
    for (bit, len) in [(1, 4), (2, 4), (4, 100), (8, 4)] {
        if flags & bit != 0 {
            o += len;
        }
    }
    let tagged = |l: &&[u8]| [&b"LAME"[..], b"Lavc", b"Lavf"].iter().any(|t| l.starts_with(t));
    let lame = frame.get(o..o + 24).filter(tagged);
    Some(lame.map(|l| {
        let (a, b2, c) = (u64::from(l[21]), u64::from(l[22]), u64::from(l[23]));
        ((a << 4) | (b2 >> 4), ((b2 & 0xF) << 8) | c)
    }))
}

/// Its frames walked from its first: their channels and rate (the first frame's; a frame unlike it, or bytes that are
/// no frame, are passed over as a decoder does) and its length.
pub(super) fn walk(b: &[u8]) -> Result<Mp3Info, String> {
    let mut at = id3_len(b);
    if at > b.len() {
        return Err("its ID3 tag states more bytes than the file has".into());
    }
    // (its first frame: within its first 64 KiB after the tag)
    let first_from = at;
    let first = loop {
        if let Some(h) = header(b, at)
            && header(b, at + h.len).is_some_and(|n| n.version == h.version && n.rate == h.rate)
        {
            break h;
        }
        at += 1;
        if at >= b.len() || at - first_from > 64 << 10 {
            return Err("no MP3 (MPEG audio layer III) frames".into());
        }
    };
    let mut trim = (0u64, 0u64);
    if let Some(lame) = info_frame(b, at, &first) {
        trim = lame.unwrap_or((0, 0));
        at += first.len;
    }
    let (mut count, mut lost) = (0u64, 0usize);
    while at + 4 <= b.len() {
        match header(b, at) {
            Some(h) if h.version == first.version && h.rate == first.rate && at + h.len <= b.len() => {
                count += 1;
                at += h.len;
            }
            Some(h) if h.version == first.version && h.rate == first.rate => {
                // (the last frame cut short: a decoder still gives it)
                count += 1;
                at += h.len;
            }
            _ => {
                // (an ID3v1 or APE tag at its end, or bytes that are no frame: passed over)
                if b[at..].starts_with(b"TAG") || b[at..].starts_with(b"APETAGEX") || b[at..].starts_with(b"LYRICS") {
                    break;
                }
                at += 1;
                lost += 1;
                if lost > 4 << 20 {
                    return Err("more than 4 MiB of bytes that are no MP3 frames".into());
                }
            }
        }
    }
    let total = count * first.samples;
    let frames = total.saturating_sub(trim.0 + trim.1).max(if count > 0 { 1 } else { 0 });
    if count == 0 {
        return Err("no MP3 frames of audio".into());
    }
    Ok(Mp3Info { channels: first.channels, rate: first.rate, frames })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A CBR MPEG-1 layer III stream of `n` frames at 128 kbit/s, 44.1 kHz, joint stereo (frames of silence).
    fn stream(n: usize, info: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let frame = |pad: bool| {
            let mut f = vec![0u8; 417 + usize::from(pad)];
            f[..4].copy_from_slice(&[0xFF, 0xFB, 0x90 | if pad { 2 } else { 0 }, 0x40]);
            f
        };
        if info {
            let mut f = frame(false);
            f[36..40].copy_from_slice(b"Info");
            f[40..44].copy_from_slice(&0x0Fu32.to_be_bytes());
            let lame = 36 + 8 + 4 + 4 + 100 + 4;
            f[lame..lame + 4].copy_from_slice(b"LAME");
            // (delay 576, padding 1000)
            f[lame + 21] = (576 >> 4) as u8;
            f[lame + 22] = (((576 & 0xF) << 4) | (1000 >> 8)) as u8;
            f[lame + 23] = (1000 & 0xFF) as u8;
            out.extend(f);
        }
        for k in 0..n {
            out.extend(frame(k % 3 == 1));
        }
        out
    }

    #[test]
    fn a_plain_stream_is_its_frames_samples() {
        let info = walk(&stream(100, false)).unwrap();
        assert_eq!(info, Mp3Info { channels: 2, rate: 44_100, frames: 100 * 1152 });
    }

    #[test]
    fn an_info_frame_holds_no_audio_and_its_lame_tag_trims() {
        let info = walk(&stream(100, true)).unwrap();
        assert_eq!(info.frames, 100 * 1152 - 576 - 1000);
    }

    #[test]
    fn its_id3_tags_are_passed_over() {
        let mut b = b"ID3\x04\x00\x00\x00\x00\x01\x00".to_vec();
        b.extend(vec![0u8; 128]);
        b.extend(stream(10, false));
        b.extend(b"TAG");
        b.extend(vec![0u8; 125]);
        assert!(starts(&b));
        assert_eq!(walk(&b).unwrap().frames, 10 * 1152);
    }

    #[test]
    fn no_frames_is_no_mp3() {
        assert!(walk(&[0u8; 4096]).is_err());
        assert!(!starts(b"OggS"));
    }
}
