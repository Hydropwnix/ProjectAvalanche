use std::io::{Cursor, Read, Seek, SeekFrom};

use super::*;

struct Counting {
    inner: Cursor<Vec<u8>>,
    read: u64,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

impl Seek for Counting {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

fn tags_of(bytes: Vec<u8>, extension: &str) -> (Result<Tags, String>, u64) {
    let len = bytes.len() as u64;
    let mut f = Counting { inner: Cursor::new(bytes), read: 0 };
    let t = read(&mut f, len, extension);
    assert_eq!(t.bytes, f.read, "the bytes the reading states are the bytes it read");
    (t.tags, f.read)
}

fn kept(t: &Result<Tags, String>) -> (Option<&str>, Option<&str>) {
    let t = t.as_ref().expect("tags read");
    (t.title(), t.artist())
}

fn synchsafe_bytes(n: usize) -> [u8; 4] {
    [(n >> 21) as u8 & 0x7F, (n >> 14) as u8 & 0x7F, (n >> 7) as u8 & 0x7F, n as u8 & 0x7F]
}

fn id3(major: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![b'I', b'D', b'3', major, 0, flags];
    out.extend(synchsafe_bytes(body.len()));
    out.extend(body);
    out.extend([0xFF, 0xFB, 0x90, 0x00]);
    out
}

fn frame2(id: &[u8; 3], data: &[u8]) -> Vec<u8> {
    let n = data.len();
    let mut out = id.to_vec();
    out.extend([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    out.extend(data);
    out
}

fn frame3(id: &[u8; 4], format: u8, data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend([0, format]);
    out.extend(data);
    out
}

fn frame4(id: &[u8; 4], format: u8, data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend(synchsafe_bytes(data.len()));
    out.extend([0, format]);
    out.extend(data);
    out
}

fn text(encoding: u8, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![encoding];
    out.extend(bytes);
    out
}

fn utf16le_bom(s: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    out.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    out
}

fn utf16be(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

fn unsync(b: &[u8]) -> Vec<u8> {
    b.iter().flat_map(|&x| if x == 0xFF { vec![0xFF, 0x00] } else { vec![x] }).collect()
}

#[test]
fn id3v2_3_reads_latin1_and_utf16_with_its_mark() {
    let mut body = frame3(b"TIT2", 0, &text(0, b"Caf\xe9 del Mar"));
    body.extend(frame3(b"TPE1", 0, &text(1, &utf16le_bom("Ünïcødé ✓\0"))));
    body.extend([0; 64]);
    let (t, _) = tags_of(id3(3, 0, &body), "mp3");
    assert_eq!(kept(&t), (Some("Café del Mar"), Some("Ünïcødé ✓")));
    let body = frame3(b"TIT2", 0, &text(1, &[[0xFE, 0xFF].as_slice(), &utf16be("Big")].concat()));
    assert_eq!(kept(&tags_of(id3(3, 0, &body), "MP3").0), (Some("Big"), None));
}

#[test]
fn id3v2_4_takes_the_first_value_and_undoes_a_frames_unsynchronisation() {
    let stored = unsync(&text(0, b"a\xFFb"));
    let mut data = vec![7u8];
    data.extend(synchsafe_bytes(4));
    data.extend(&stored);
    let mut body = frame4(b"TIT2", 0x40 | 0x02 | 0x01, &data);
    body.extend(frame4(b"TPE1", 0, &text(3, "Première\0Second".as_bytes())));
    assert_eq!(kept(&tags_of(id3(4, 0, &body), "mp3").0), (Some("aÿb"), Some("Première")));
    let body = frame4(b"TPE1", 0, &text(2, &utf16be("Ohne")));
    assert_eq!(kept(&tags_of(id3(4, 0, &body), "mp3").0), (None, Some("Ohne")));
}

#[test]
fn id3v2_2_and_a_whole_tag_unsynchronised_are_read() {
    let mut body = frame2(b"TT2", &text(0, b"Old"));
    body.extend(frame2(b"TP1", &text(0, b"Timer")));
    assert_eq!(kept(&tags_of(id3(2, 0, &body), "mp3").0), (Some("Old"), Some("Timer")));
    let mut frames = frame3(b"TIT2", 0, &text(0, b"\xFF\xFF title"));
    frames.extend(frame3(b"TPE1", 0, &text(0, b"Sync")));
    assert_eq!(kept(&tags_of(id3(3, 0x80, &unsync(&frames)), "mp3").0), (Some("ÿÿ title"), Some("Sync")));
    let mut ext3 = vec![0, 0, 0, 6, 0, 0, 0, 0, 0, 0];
    ext3.extend(frame3(b"TIT2", 0, &text(0, b"Ext3")));
    assert_eq!(kept(&tags_of(id3(3, 0x40, &ext3), "mp3").0), (Some("Ext3"), None));
    let mut ext4 = vec![0, 0, 0, 6, 1, 0];
    ext4.extend(frame4(b"TIT2", 0, &text(3, b"Ext4")));
    assert_eq!(kept(&tags_of(id3(4, 0x40, &ext4), "mp3").0), (Some("Ext4"), None));
}

#[test]
fn a_picture_before_the_title_is_passed_by_seeking() {
    let mut body = frame3(b"APIC", 0, &vec![0x55; 2 << 20]);
    body.extend(frame3(b"TIT2", 0, &text(0, b"After the picture")));
    let (t, read) = tags_of(id3(3, 0, &body), "mp3");
    assert_eq!(kept(&t), (Some("After the picture"), None));
    assert!(read < 4096, "{read} bytes read");
    let mut frames = frame3(b"TXXX", 0, &vec![0x20; 3 << 19]);
    frames.extend(frame3(b"TIT2", 0, &text(0, b"Too far")));
    let (t, read) = tags_of(id3(3, 0x80, &frames), "mp3");
    assert_eq!(t, Err(format!("the tags need more than {MAX_READ} bytes read")));
    assert!(read <= MAX_READ + 10, "{read}");
}

fn dropped(data: &[u8], format: u8) -> String {
    let (t, _) = tags_of(id3(4, 0, &frame4(b"TIT2", format, data)), "mp3");
    let t = t.expect("the structure is sound");
    assert_eq!(t.title(), None);
    t.title.expect("a title frame").expect_err("dropped")
}

#[test]
fn a_text_outside_the_rule_is_dropped_with_its_reason() {
    let long = "x".repeat(MAX_TEXT + 1);
    let cases: [(Vec<u8>, u8, &str); 12] = [
        (text(0, b"bell\x07"), 0, "control or format character U+0007"),
        (text(3, "evil\u{202E}txt".as_bytes()), 0, "control or format character U+202E"),
        (text(3, "zero\u{200B}width".as_bytes()), 0, "U+200B"),
        (text(3, b"two\nlines"), 0, "U+000A"),
        (text(3, b"cut \xE2\x82"), 0, "a cut or invalid UTF-8 sequence at byte 4"),
        (text(2, &[0xD8, 0x00, 0x00, 0x41]), 0, "an unpaired UTF-16 surrogate 0xd800"),
        (text(1, &utf16be("no mark")), 0, "without its byte-order mark"),
        (text(3, long.as_bytes()), 0, "at most 256 characters and 256 bytes (257, 257)"),
        (text(3, &[b"y".repeat(MAX_VALUE + 8), vec![0]].concat()), 0, "a text longer than 256 bytes"),
        (text(3, b"<b>bold</b>"), 0, "a markup tag at byte 0"),
        (text(3, b"   "), 0, "not blank"),
        (text(9, b"what"), 0, "the unknown text encoding 9"),
    ];
    for (data, format, why) in cases {
        let got = dropped(&data, format);
        assert!(got.contains(why), "{got:?} lacks {why:?}");
    }
    assert_eq!(dropped(&text(0, b"zlib"), 0x08 | 0x01), "the frame is compressed");
    assert_eq!(dropped(&text(0, b"secret"), 0x04), "the frame is encrypted");
    let max = "é".repeat(MAX_TEXT / 2);
    assert_eq!(kept(&tags_of(id3(4, 0, &frame4(b"TIT2", 0, &text(3, max.as_bytes()))), "mp3").0).0, Some(&*max));
    assert_eq!(kept(&tags_of(id3(4, 0, &frame4(b"TIT2", 0, &text(3, b"<3 a < b"))), "mp3").0).0, Some("<3 a < b"));
}

#[test]
fn a_damaged_id3v2_structure_is_refused_and_what_came_before_kept() {
    assert_eq!(tags_of(vec![0xFF, 0xFB, 0x90, 0x00, 0, 0, 0, 0, 0, 0, 0], "mp3").0, Ok(Tags::default()));
    let mut past = id3(3, 0, &frame3(b"TIT2", 0, &text(0, b"x")));
    past.truncate(14);
    assert!(tags_of(past, "mp3").0.unwrap_err().contains("past the file's end"));
    let mut header = id3(4, 0, &[]);
    header[6] = 0x80;
    assert!(tags_of(header, "mp3").0.unwrap_err().contains("not synchsafe"));
    let mut version = id3(5, 0, &[]);
    version[3] = 5;
    assert!(tags_of(version, "mp3").0.unwrap_err().contains("unknown version 2.5.0"));
    let mut over = frame3(b"TPE1", 0, &text(0, b"artist"));
    over[7] = 200;
    assert!(tags_of(id3(3, 0, &over), "mp3").0.unwrap_err().contains("the frame TPE1 states 200 bytes"));
    let mut body = frame3(b"TIT2", 0, &text(0, b"First"));
    body.extend(&over);
    assert_eq!(kept(&tags_of(id3(3, 0, &body), "mp3").0), (Some("First"), None));
    let mut junk = frame3(b"TIT2", 0, &text(0, b"Kept"));
    junk.extend(b"ab\x01\x02\0\0\0\x04\0\0abcd");
    assert_eq!(kept(&tags_of(id3(3, 0, &junk), "mp3").0), (Some("Kept"), None));
    let mut two = frame3(b"TIT2", 0, &text(0, b"One"));
    two.extend(frame3(b"TIT2", 0, &text(0, b"Two")));
    assert_eq!(kept(&tags_of(id3(3, 0, &two), "mp3").0).0, Some("One"));
    let (t, read) = tags_of(id3(3, 0, &frame3(b"TIT2", 0, &text(0, &vec![b'z'; 1 << 20]))), "mp3");
    assert_eq!(t.unwrap().title, Some(Err("a text longer than 256 bytes".into())));
    assert!(read < 2 * MAX_VALUE as u64, "{read}");
}

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(body);
    out
}

fn full(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    bx(kind, &[&[0u8; 4][..], body].concat())
}

fn data(ty: u32, value: &[u8]) -> Vec<u8> {
    bx(b"data", &[&ty.to_be_bytes()[..], &[0; 4], value].concat())
}

fn hdlr(handler: &[u8; 4]) -> Vec<u8> {
    full(b"hdlr", &[&[0u8; 4][..], handler, &[0; 13]].concat())
}

fn m4a(handler: &[u8; 4], items: &[u8], quicktime: bool) -> Vec<u8> {
    let meta_body = [hdlr(handler), bx(b"ilst", items)].concat();
    let meta = if quicktime { bx(b"meta", &meta_body) } else { full(b"meta", &meta_body) };
    let moov = bx(b"moov", &[full(b"mvhd", &[0; 96]), bx(b"trak", &[0; 64]), bx(b"udta", &meta)].concat());
    let mut out = bx(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    let audio = 3usize << 19;
    out.extend(1u32.to_be_bytes());
    out.extend(b"mdat");
    out.extend(((audio + 16) as u64).to_be_bytes());
    out.extend(vec![0x21; audio]);
    out.extend(moov);
    out
}

const NAM: [u8; 4] = [0xA9, b'n', b'a', b'm'];
const ART: [u8; 4] = [0xA9, b'A', b'R', b'T'];

#[test]
fn mp4_items_after_the_audio_are_read_by_seeking() {
    let items = [bx(&NAM, &data(1, "Ölmühle".as_bytes())), bx(&ART, &data(2, &utf16be("Ensemble")))].concat();
    let (t, read) = tags_of(m4a(b"mdir", &items, false), "m4a");
    assert_eq!(kept(&t), (Some("Ölmühle"), Some("Ensemble")));
    assert!(read < 2048, "{read} bytes read");
    assert_eq!(kept(&tags_of(m4a(b"mdir", &items, true), "m4a").0), (Some("Ölmühle"), Some("Ensemble")));
    assert_eq!(tags_of(m4a(b"mdta", &items, false), "m4a").0, Ok(Tags::default()));
    let other = [bx(b"trkn", &data(0, &[0; 8])), bx(&NAM, &data(21, &[1, 2])), bx(&ART, &data(1, &[b'a'; 2000]))];
    let t = tags_of(m4a(b"mdir", &other.concat(), false), "m4a").0.unwrap();
    assert_eq!(t.title, Some(Err("a data box of the type 21, not text".into())));
    assert_eq!(t.artist, Some(Err("a text longer than 256 bytes".into())));
}

#[test]
fn a_damaged_mp4_is_refused() {
    let good = m4a(b"mdir", &bx(&NAM, &data(1, b"T")), false);
    let mut not_first = good.clone();
    not_first[4..8].copy_from_slice(b"free");
    assert!(tags_of(not_first, "m4a").0.unwrap_err().contains("its first box is not ftyp"));
    let text = b"not an MP4 file, a text renamed".to_vec();
    assert_eq!(tags_of(text, "m4a").0.unwrap_err(), "not an MP4 file (its first box is not ftyp)");
    let items = bx(&NAM, &[&[0, 0, 0x10, 0][..], b"\x1b[2J", &[0; 12]].concat());
    let why = tags_of(m4a(b"mdir", &items, false), "m4a").0.unwrap_err();
    assert!(why.contains("the box \\x1b[2J at byte") && !why.contains('\x1b'), "{why}");
    let mut long = good.clone();
    let moov = long.windows(4).position(|w| w == b"moov").unwrap() - 4;
    long[moov..moov + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(tags_of(long, "m4a").0.unwrap_err().contains("the box moov at byte"));
    let items = bx(&NAM, &[&[0, 0, 0x10, 0][..], b"data", &[0; 12]].concat());
    assert!(tags_of(m4a(b"mdir", &items, false), "m4a").0.unwrap_err().contains("the box data at byte"));
    let items = bx(&NAM, &[&[0, 0, 0, 0][..], b"data"].concat());
    assert!(tags_of(m4a(b"mdir", &items, false), "m4a").0.unwrap_err().contains("to the file's end inside"));
    let many: Vec<u8> = (0..=MAX_ITEMS).flat_map(|_| bx(b"free", &[])).collect();
    assert!(tags_of(m4a(b"mdir", &many, false), "m4a").0.unwrap_err().contains("more than 1024 boxes"));
    let bare = bx(b"ftyp", b"M4A \0\0\0\0");
    assert_eq!(tags_of(bare, "m4a").0, Ok(Tags::default()));
}

fn vorbis_comments(list: &[&[u8]]) -> Vec<u8> {
    let mut out = 7u32.to_le_bytes().to_vec();
    out.extend(b"crafted");
    out.extend((list.len() as u32).to_le_bytes());
    for c in list {
        out.extend((c.len() as u32).to_le_bytes());
        out.extend(*c);
    }
    out
}

fn page(serial: u32, kind: u8, sequence: u32, lacing: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = b"OggS\0".to_vec();
    out.push(kind);
    out.extend(0u64.to_le_bytes());
    out.extend(serial.to_le_bytes());
    out.extend(sequence.to_le_bytes());
    out.extend([0; 4]);
    out.push(lacing.len() as u8);
    out.extend(lacing);
    out.extend(body);
    out
}

fn laced(serial: u32, sequence: &mut u32, packet: &[u8], per_page: usize, first: u8) -> Vec<u8> {
    let mut lacing: Vec<u8> = vec![255; packet.len() / 255];
    lacing.push((packet.len() % 255) as u8);
    let mut out = Vec::new();
    let (mut at, mut kind) = (0usize, first);
    for chunk in lacing.chunks(per_page) {
        let n: usize = chunk.iter().map(|&v| usize::from(v)).sum();
        out.extend(page(serial, kind, *sequence, chunk, &packet[at..at + n]));
        (at, kind, *sequence) = (at + n, 1, *sequence + 1);
    }
    out
}

fn ogg_file(comment: &[u8], per_page: usize) -> Vec<u8> {
    let mut seq = 0;
    let mut id = b"\x01vorbis".to_vec();
    id.extend([0; 23]);
    let mut out = laced(77, &mut seq, &id, 255, 2);
    let mut header = b"\x03vorbis".to_vec();
    header.extend(comment);
    header.push(1);
    out.extend(laced(77, &mut seq, &header, per_page, 0));
    out.extend(laced(77, &mut seq, &[0x42; 600], 255, 4));
    out
}

#[test]
fn ogg_vorbis_comments_spanning_pages_are_read() {
    let picture = [b"METADATA_BLOCK_PICTURE=".as_slice(), &vec![b'A'; 300_000]].concat();
    let comment = vorbis_comments(&[&picture, b"title=Lied", "ARTIST=Gruppe ☃".as_bytes(), b"TITLE=Second"]);
    let (t, read) = tags_of(ogg_file(&comment, 255), "ogg");
    assert_eq!(kept(&t), (Some("Lied"), Some("Gruppe ☃")));
    assert!(read < 8192, "{read} bytes read");
    let mut seq = 0;
    let mut id = b"\x01vorbis".to_vec();
    id.extend([0; 23]);
    let mut file = laced(9, &mut seq, &id, 255, 2);
    let mut header = b"\x03vorbis".to_vec();
    header.extend(vorbis_comments(&[&[b'x'; 700], b"TITLE=Woven"]));
    let pages = laced(9, &mut seq, &header, 1, 0);
    let split = pages.windows(4).skip(1).position(|w| w == b"OggS").unwrap() + 1;
    file.extend(&pages[..split]);
    file.extend(page(4, 2, 0, &[5], b"other"));
    file.extend(&pages[split..]);
    assert_eq!(kept(&tags_of(file, "ogg").0), (Some("Woven"), None));
}

#[test]
fn a_damaged_ogg_is_refused() {
    assert!(tags_of(b"RIFF....WAVE".repeat(4), "ogg").0.unwrap_err().contains("no page beginning a stream"));
    let mut seq = 0;
    let opus = laced(1, &mut seq, b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0", 255, 2);
    assert_eq!(tags_of(opus, "ogg").0, Ok(Tags::default()));
    let mut comment = vorbis_comments(&[b"TITLE=x"]);
    let at = comment.len() - 11;
    comment[at..at + 4].copy_from_slice(&5000u32.to_le_bytes());
    assert!(tags_of(ogg_file(&comment, 255), "ogg").0.unwrap_err().contains("an Ogg packet ends early"));
    let mut file = ogg_file(&vorbis_comments(&[&[b'q'; 600], b"TITLE=t"]), 2);
    let second = file.windows(4).enumerate().filter(|(_, w)| *w == b"OggS").nth(2).unwrap().0;
    file[second + 5] = 0;
    assert!(tags_of(file, "ogg").0.unwrap_err().contains("marked wrongly"));
    let mut cut = ogg_file(&vorbis_comments(&[b"TITLE=t"]), 255);
    cut.truncate(70);
    assert!(tags_of(cut, "ogg").0.unwrap_err().contains("past the file's end"));
    let mut many = vorbis_comments(&[b"TITLE=Kept"]);
    let count = 4 + 7;
    many[count..count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(kept(&tags_of(ogg_file(&many, 255), "ogg").0), (Some("Kept"), None));
}

fn flac_file(blocks: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    out.extend([0, 0, 0, 34]);
    out.extend([0x11; 34]);
    for (i, (kind, body)) in blocks.iter().enumerate() {
        let last = if i + 1 == blocks.len() { 0x80 } else { 0 };
        out.push(kind | last);
        out.extend(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend(body);
    }
    out.extend([0xFF, 0xF8, 0, 0]);
    out
}

#[test]
fn flac_comments_after_a_picture_are_read() {
    let comment = vorbis_comments(&[b"Artist=Chor", b"tItLe=Messe"]);
    let (t, read) = tags_of(flac_file(&[(6, vec![0x33; 2 << 20]), (1, vec![0; 100]), (4, comment)]), "flac");
    assert_eq!(kept(&t), (Some("Messe"), Some("Chor")));
    assert!(read < 1024, "{read} bytes read");
    assert_eq!(tags_of(flac_file(&[(1, vec![0; 8])]), "flac").0, Ok(Tags::default()));
    assert!(tags_of(b"ID3\x03\0\0\0\0\0\0fLaC".to_vec(), "flac").0.unwrap_err().contains("no fLaC"));
    let mut past = flac_file(&[(4, vorbis_comments(&[b"TITLE=x"]))]);
    past.truncate(50);
    assert!(tags_of(past, "flac").0.unwrap_err().contains("past the file's end"));
    let mut over = vorbis_comments(&[b"TITLE=x"]);
    let at = over.len() - 11;
    over[at..at + 4].copy_from_slice(&64u32.to_le_bytes());
    assert!(tags_of(flac_file(&[(4, over)]), "flac").0.unwrap_err().contains("past their container's end"));
    assert_eq!(tags_of(b"RIFF".to_vec(), "wav").0, Ok(Tags::default()));
}
