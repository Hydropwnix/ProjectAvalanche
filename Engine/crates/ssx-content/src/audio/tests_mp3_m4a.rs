use std::sync::Arc;

use super::*;

fn mp3_header(rate_index: u8, mono: bool) -> [u8; 4] {
    [0xFF, 0xFB, 0x90 | (rate_index << 2), if mono { 0xC4 } else { 0x44 }]
}

fn mp3_len(rate_index: u8) -> usize {
    144 * 128_000 / [44_100, 48_000][rate_index as usize]
}

fn mp3_frame(rate_index: u8, mono: bool) -> Vec<u8> {
    let mut f = vec![0; mp3_len(rate_index)];
    f[..4].copy_from_slice(&mp3_header(rate_index, mono));
    f
}

fn info_frame(count: u32, lame: bool, crc_ok: bool) -> Vec<u8> {
    let mut f = mp3_frame(0, false);
    let off = 4 + 32;
    f[off..off + 4].copy_from_slice(b"Info");
    f[off + 4..off + 8].copy_from_slice(&1u32.to_be_bytes());
    f[off + 8..off + 12].copy_from_slice(&count.to_be_bytes());
    if lame {
        let at = off + 12;
        f[at..at + 4].copy_from_slice(b"LAME");
        let trim: u32 = (576 << 12) | 1000;
        f[at + 21..at + 24].copy_from_slice(&trim.to_be_bytes()[1..]);
        let crc = super::mp3::crc16(&f[..at + 34]);
        let crc = if crc_ok { crc } else { crc ^ 1 };
        f[at + 34..at + 36].copy_from_slice(&crc.to_be_bytes());
    }
    f
}

fn mp3(count: u32, frames: usize, lame: bool) -> Vec<u8> {
    let mut b = info_frame(count, lame, true);
    for _ in 0..frames {
        b.extend(mp3_frame(0, false));
    }
    b
}

fn refused(name: &str, file: Vec<u8>) -> String {
    match decode_file(name, Arc::from(file), &Limits::music()) {
        Ok(p) => panic!("{name} decoded to {} frames", p.frames()),
        Err(e) => e.message,
    }
}

#[test]
fn an_mp3_decodes_to_what_its_info_frame_states() {
    for (lame, trimmed) in [(false, 0), (true, 529 + 576 + 1000 - 529)] {
        let file = mp3(40, 40, lame);
        let info = walk("song.mp3", &file).expect("walks");
        assert_eq!((info.format, info.channels, info.rate), (Format::Mp3, 2, 44_100));
        assert_eq!(info.frames, 40 * 1152 - trimmed);
        let pcm = decode_file("song.mp3", Arc::from(file.clone()), &Limits::music()).expect("decodes");
        assert_eq!(pcm.frames() as u64, info.frames);
        let mut tagged = b"ID3\x04\x00\x00\x00\x00\x00\x05hello".to_vec();
        tagged.extend(&file);
        tagged.extend(b"TAG");
        tagged.extend([0; 125]);
        assert_eq!(walk("t.mp3", &tagged).expect("walks").frames, info.frames);
        let read = &mut |o: u64, l: u64| Ok(tagged[o as usize..(o + l) as usize].to_vec());
        let head = probe_head("t.mp3", tagged.len() as u64, read, &Limits::music()).expect("its head");
        assert_eq!(head.frames, info.frames);
    }
}

#[test]
fn mp3_files_are_held_to_their_frames() {
    let good = mp3(40, 40, true);
    let cut = good[..good.len() - 100].to_vec();
    assert!(refused("cut.mp3", cut).contains("cut short"));
    assert!(refused("count.mp3", mp3(41, 40, true)).contains("states 41 MPEG frames, the file holds 40"));
    let mut joined = mp3(40, 40, false);
    joined.extend(mp3(40, 40, false));
    assert!(
        refused("joined.mp3", joined).contains("an Xing, Info or VBRI header at byte 17097, after the first frame")
    );
    let mut changed = mp3(40, 39, true);
    changed.extend(mp3_frame(1, false));
    assert!(refused("rate.mp3", changed).contains("changes the version, rate or channels"));
    let mut mono = mp3(40, 39, true);
    mono.extend(mp3_frame(0, true));
    assert!(refused("mono.mp3", mono).contains("changes the version, rate or channels"));
    let mut crc = info_frame(40, true, false);
    crc.extend(mp3(40, 40, false)[mp3_len(0)..].iter());
    assert!(refused("crc.mp3", crc).contains("CRC does not match"));
    let mut tag = b"ID3\x04\x00\x00\x7F\x7F\x7F\x7F".to_vec();
    tag.extend(&good);
    assert!(refused("tag.mp3", tag).contains("ID3v2 tag past the file's end"));
    let mut reserved = good.clone();
    reserved[2] |= 0x0C;
    assert!(refused("reserved.mp3", reserved).contains("reserved sample rate"));
    let mut free = good;
    free[2] &= 0x0F;
    assert!(refused("free.mp3", free).contains("free-format"));
}

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    b.extend(kind);
    b.extend(body);
    b
}

fn full(kind: &[u8; 4], rest: &[u8]) -> Vec<u8> {
    let mut body = vec![0; 4];
    body.extend(rest);
    bx(kind, &body)
}

#[derive(Clone)]
struct M4a {
    asc: [u8; 2],
    packets: u32,
    timed: u32,
    offset_past: u32,
    first: &'static [u8; 4],
}

impl Default for M4a {
    fn default() -> Self {
        M4a { asc: [0x12, 0x10], packets: 30, timed: 30, offset_past: 0, first: b"ftyp" }
    }
}

impl M4a {
    fn build(&self) -> Vec<u8> {
        let ftyp = bx(self.first, b"M4A \0\0\0\0M4A isom");
        let packet = 10u32;
        let mdat = bx(b"mdat", &vec![0x21; (packet * self.packets) as usize]);
        let mdat_body = (ftyp.len() + 8) as u32;
        let mut asc = vec![0x05, 2];
        asc.extend(self.asc);
        let mut dc = vec![0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        dc.extend(&asc);
        let mut es = vec![0, 1, 0, 0x04, dc.len() as u8];
        es.extend(&dc);
        let mut esds_body = vec![0x03, es.len() as u8];
        esds_body.extend(&es);
        let mut mp4a = vec![0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 16, 0, 0, 0, 0, 0xAC, 0x44, 0, 0];
        mp4a.extend(full(b"esds", &esds_body));
        let mut stsd = 1u32.to_be_bytes().to_vec();
        stsd.extend(bx(b"mp4a", &mp4a));
        let mut stts = 1u32.to_be_bytes().to_vec();
        stts.extend(self.timed.to_be_bytes());
        stts.extend(1024u32.to_be_bytes());
        let mut stsc = 1u32.to_be_bytes().to_vec();
        for v in [1, self.packets, 1] {
            stsc.extend(v.to_be_bytes());
        }
        let mut stsz = 0u32.to_be_bytes().to_vec();
        stsz.extend(self.packets.to_be_bytes());
        for _ in 0..self.packets {
            stsz.extend(packet.to_be_bytes());
        }
        let mut stco = 1u32.to_be_bytes().to_vec();
        stco.extend((mdat_body + self.offset_past).to_be_bytes());
        let stbl = [full(b"stsd", &stsd), full(b"stts", &stts), full(b"stsc", &stsc)]
            .into_iter()
            .chain([full(b"stsz", &stsz), full(b"stco", &stco)])
            .flatten()
            .collect::<Vec<u8>>();
        let mut hdlr = vec![0; 4];
        hdlr.extend(b"soun");
        hdlr.extend([0; 13]);
        let mut mdia = full(b"hdlr", &hdlr);
        mdia.extend(bx(b"minf", &bx(b"stbl", &stbl)));
        let moov = bx(b"moov", &bx(b"trak", &bx(b"mdia", &mdia)));
        [ftyp, mdat, moov].concat()
    }
}

fn walked(m: &M4a) -> Result<AudioInfo, String> {
    walk("song.m4a", &m.build()).map_err(|e| e.message)
}

#[test]
fn an_mp4s_boxes_state_its_aac_packets() {
    let file = M4a::default().build();
    let info = walk("song.m4a", &file).expect("walks");
    assert_eq!((info.format, info.channels, info.rate, info.frames), (Format::M4a, 2, 44_100, 30 * 1024));
    let read = &mut |o: u64, l: u64| Ok(file[o as usize..(o + l) as usize].to_vec());
    let head = probe_head("song.m4a", file.len() as u64, read, &Limits::music()).expect("its head");
    assert_eq!(head.frames, info.frames);
}

#[test]
fn mp4_files_are_held_to_their_boxes() {
    let m = M4a::default();
    let err = |m: M4a| walked(&m).expect_err("refused");
    assert!(err(M4a { asc: [0x12, 0x38], ..m.clone() }).contains("channel configuration 7"));
    assert!(err(M4a { asc: [0x17, 0x90], ..m.clone() }).contains("sampling frequency index 15"));
    assert!(err(M4a { asc: [0x2A, 0x10], ..m.clone() }).contains("only AAC-LC"));
    assert!(err(M4a { timed: 31, ..m.clone() }).contains("stts times 31 samples"));
    assert!(err(M4a { offset_past: 5, ..m.clone() }).contains("outside every mdat"));
    assert!(err(M4a { first: b"free", ..m.clone() }).contains("named AAC (M4A), but its content is"));
    let good = m.build();
    let cut = walk("cut.m4a", &good[..good.len() - 9]).expect_err("cut").message;
    assert!(cut.contains("past its parent's end"), "{cut}");
    let mut two = good.clone();
    two.extend(bx(b"moov", &[]));
    assert!(walk("two.m4a", &two).expect_err("two").message.contains("2 moov boxes"));
    let mut frag = good.clone();
    frag.extend(bx(b"moof", &[]));
    assert!(walk("frag.m4a", &frag).expect_err("frag").message.contains("fragmented"));
    let at = good.windows(4).position(|w| w == b"stsz").expect("stsz") + 12;
    let mut many = good;
    many[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(walk("many.m4a", &many).expect_err("many").message.contains("entries its"));
}

#[test]
fn a_huge_moov_is_refused_before_it_is_read() {
    let ftyp = bx(b"ftyp", b"M4A \0\0\0\0");
    let moov_len = (41u64 << 20) as u32;
    let size = ftyp.len() as u64 + u64::from(moov_len);
    let mut reads = 0u64;
    let read = &mut |o: u64, l: u64| {
        reads += l;
        let mut out = vec![0; l as usize];
        for (i, x) in out.iter_mut().enumerate() {
            let at = (o as usize) + i;
            *x = match at.checked_sub(ftyp.len()) {
                None => ftyp[at],
                Some(k) if k < 4 => moov_len.to_be_bytes()[k],
                Some(k) if k < 8 => b"moov"[k - 4],
                Some(_) => 0,
            };
        }
        Ok(out)
    };
    let e = probe_head("huge.m4a", size, read, &Limits::music()).expect_err("refused").message;
    assert!(e.contains("a moov box of 42991616 bytes"), "{e}");
    assert!(reads <= 4096 + 32, "{reads} bytes read");
}

fn frame_of(h: [u8; 4], len: usize) -> Vec<u8> {
    let mut f = vec![0; len];
    f[..4].copy_from_slice(&h);
    f
}

fn measured(name: &str, file: &[u8]) -> (AudioInfo, u64, u64) {
    let info = walk(name, file).expect("walks");
    let read = &mut |o: u64, l: u64| Ok(file[o as usize..(o + l) as usize].to_vec());
    let head = probe_head(name, file.len() as u64, read, &Limits::music()).expect("its head");
    let pcm = decode_file(name, Arc::from(file), &Limits::music()).expect("decodes");
    (info, head.frames, pcm.frames() as u64)
}

#[test]
fn a_cbr_mp3_without_a_header_is_as_long_as_its_frames() {
    let mpeg2 = frame_of([0xFF, 0xF3, 0x80, 0x44], 72 * 64_000 / 22_050);
    for (frame, rate, spf) in [(mp3_frame(0, false), 44_100, 1152), (mpeg2, 22_050, 576)] {
        let mut file = b"ID3\x04\x00\x00\x00\x00\x00\x05hello".to_vec();
        for _ in 0..50 {
            file.extend(&frame);
        }
        file.extend(b"TAG");
        file.extend([0; 125]);
        let (info, head, decoded) = measured("cbr.mp3", &file);
        assert_eq!((info.channels, info.rate, info.frames), (2, rate, 50 * spf));
        assert_eq!((head, decoded), (info.frames, info.frames));
    }
}

#[test]
fn a_vbr_mp3_without_a_header_is_read_to_its_end() {
    let at = |index: u8, kbps: usize| frame_of([0xFF, 0xFB, index << 4, 0x44], 144 * kbps * 1000 / 44_100);
    let mut file = Vec::new();
    for k in 0..80 {
        file.extend(match k {
            0..20 => at(14, 320),
            _ if k % 2 == 0 => at(5, 64),
            _ => at(1, 32),
        });
    }
    let (info, head, decoded) = measured("vbr.mp3", &file);
    assert_eq!((info.frames, head, decoded), (80 * 1152, 80 * 1152, 80 * 1152));
}

#[test]
fn a_vbri_header_and_an_xing_header_without_a_count_are_read_as_symphonia_reads_them() {
    let vbri = |count: u32| {
        let mut f = mp3_frame(0, false);
        f[36..40].copy_from_slice(b"VBRI");
        f[40..42].copy_from_slice(&1u16.to_be_bytes());
        f[50..54].copy_from_slice(&count.to_be_bytes());
        f.extend(mp3(40, 40, false)[mp3_len(0)..].iter());
        f
    };
    let (info, head, decoded) = measured("vbri.mp3", &vbri(40));
    assert_eq!((info.frames, head, decoded), (40 * 1152, 40 * 1152, 40 * 1152));
    assert!(refused("vbri41.mp3", vbri(41)).contains("its VBRI header states 41 MPEG frames, the file holds 40"));
    let mut xing = mp3_frame(0, false);
    xing[36..40].copy_from_slice(b"Xing");
    xing[44..48].copy_from_slice(b"LAME");
    xing[44 + 21..44 + 24].copy_from_slice(&((576u32 << 12) | 1000).to_be_bytes()[1..]);
    xing.extend(mp3(40, 40, false)[mp3_len(0)..].iter());
    let (info, head, decoded) = measured("xing.mp3", &xing);
    assert_eq!((info.frames, head, decoded), (40 * 1152 - 529 - 576, 40 * 1152 - 529 - 576, 40 * 1152 - 529 - 576));
}

#[test]
fn hostile_mp3s_without_a_header_are_refused_within_their_bounds() {
    let mut garbage = Vec::new();
    for k in 0..20 {
        garbage.extend(mp3_frame(0, false));
        if k == 9 {
            garbage.extend(b"junk!!!");
        }
    }
    assert!(refused("garbage.mp3", garbage).contains("no MPEG frame sync at byte 4170"));
    assert!(refused("ff.mp3", vec![0xFF; 4096]).contains("is not Layer III"));
    let endless: Vec<u8> = (0..(1 << 20) + 1).flat_map(|_| frame_of([0xFF, 0xF3, 0x14, 0xC4], 24)).collect();
    let e = walk("endless.mp3", &endless).expect_err("refused").message;
    assert!(e.contains("more than 1048576 MPEG frames"), "{e}");
    let mut reads = 0;
    let read = &mut |o: u64, l: u64| {
        reads += 1;
        Ok(endless[o as usize..(o + l) as usize].to_vec())
    };
    let e = probe_head("endless.mp3", endless.len() as u64, read, &Limits::music()).expect_err("refused").message;
    assert!(e.contains("more than 1048576 MPEG frames"), "{e}");
    assert!(reads <= 4 + endless.len().div_ceil(1 << 20), "{reads} reads");
}
