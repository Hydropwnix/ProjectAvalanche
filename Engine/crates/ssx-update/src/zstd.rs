use std::io::{self, Read, Write};

use ruzstd::decoding::StreamingDecoder;
use sha2::{Digest as _, Sha256};

use crate::types::Hash;

const MAX_WINDOW: u64 = 64 << 20;
const HEADER: usize = 18;
const MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

struct Header {
    window: u64,
    content: Option<u64>,
}

fn header(bytes: &[u8]) -> Result<Header, &'static str> {
    const SHORT: &str = "cut short";
    if bytes.get(..4) != Some(&MAGIC) {
        return Err("no zstd frame");
    }
    let descriptor = *bytes.get(4).ok_or(SHORT)?;
    let (size_flag, single, reserved, dictionary) =
        (descriptor >> 6, descriptor & 0x20 != 0, descriptor & 0x08 != 0, descriptor & 0x03 != 0);
    if reserved || dictionary {
        return Err("a dictionary, or a bit no format 1 frame has");
    }
    let mut at = 5;
    let mut window = 0;
    if !single {
        let byte = u64::from(*bytes.get(at).ok_or(SHORT)?);
        let base = 1u64 << (10 + (byte >> 3));
        window = base + base / 8 * (byte & 7);
        at += 1;
    }
    let (length, add) = match (size_flag, single) {
        (0, false) => (0, 0),
        (0, true) => (1, 0),
        (1, _) => (2, 256),
        (2, _) => (4, 0),
        _ => (8, 0),
    };
    let mut content = None;
    if length > 0 {
        let field = bytes.get(at..at + length).ok_or(SHORT)?;
        let size = field.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
        content = Some(size.checked_add(add).ok_or("a size that is none")?);
    }
    if single {
        window = content.unwrap_or(0);
    }
    Ok(Header { window, content })
}

pub fn unpack(
    mut from: impl Read,
    to: &mut impl Write,
    size: u64,
    hash: &Hash,
    stop: impl Fn() -> bool,
) -> io::Result<()> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_owned());
    let mut first = Vec::with_capacity(HEADER);
    from.by_ref().take(HEADER as u64).read_to_end(&mut first)?;
    let header = header(&first).map_err(bad)?;
    if header.window > MAX_WINDOW {
        return Err(bad("a window of more than 64 MiB"));
    }
    if header.content.is_some_and(|content| content != size) {
        return Err(bad("a frame of another size than the file's"));
    }
    let mut decoder = StreamingDecoder::new(io::Cursor::new(first).chain(from)).map_err(|e| bad(&e.to_string()))?;
    let (mut left, mut digest, mut buffer) = (size, Sha256::new(), vec![0; 256 * 1024]);
    loop {
        if stop() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let read = decoder.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        left = left.checked_sub(read as u64).ok_or_else(|| bad("more bytes than the file has"))?;
        digest.update(&buffer[..read]);
        to.write_all(&buffer[..read])?;
    }
    if left > 0 {
        return Err(bad("fewer bytes than the file has"));
    }
    if decoder.into_inner().read(&mut buffer[..1])? > 0 {
        return Err(bad("something after the frame"));
    }
    if Hash(digest.finalize().into()) != *hash {
        return Err(bad("other bytes than the file's"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::docs::packed;

    fn text() -> Vec<u8> {
        (0..40_000u32).flat_map(|n| (n / 7).to_le_bytes()).collect()
    }

    fn opened(object: &[u8], size: u64, hash: &Hash) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let done = unpack(object, &mut out, size, hash, || false);
        assert!(out.len() as u64 <= size, "never more than the file");
        done.map(|()| out).map_err(|e| e.to_string())
    }

    #[test]
    fn a_frame_is_the_file_or_nothing() {
        let file = text();
        let (object, hash, size) = (packed(&file), Hash::of(&file), file.len() as u64);
        assert_eq!(opened(&object, size, &hash).as_deref(), Ok(&file[..]));
        assert_eq!(opened(&packed(b""), 0, &Hash::of(b"")).as_deref(), Ok(&[][..]));
        let says = |object: &[u8], size: u64, hash: &Hash, why: &str| {
            let said = opened(object, size, hash).unwrap_err();
            assert!(said.contains(why), "{why}: {said}");
        };
        says(&object, size, &Hash::of(b""), "other bytes");
        assert!(opened(&object, size - 1, &hash).is_err() && opened(&object, size + 1, &hash).is_err());
        says(&[&object[..], b"\0"].concat(), size, &hash, "after the frame");
        says(&[&object[..], &object[..]].concat(), size, &hash, "after the frame");
        says(&[&[0x50, 0x2A, 0x4D, 0x18, 0, 0, 0, 0], &object[..]].concat(), size, &hash, "no zstd frame");
        says(b"\x1f\x8b\x08", size, &hash, "no zstd frame");
        says(b"", size, &hash, "no zstd frame");
        for end in (4..object.len()).step_by(97).chain([object.len() - 1]) {
            assert!(opened(&object[..end], size, &hash).is_err(), "cut at {end}");
        }
        let stopped = unpack(&object[..], &mut Vec::new(), size, &hash, || true).unwrap_err();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn the_header_is_read_before_the_decoder() {
        let with = |bytes: &[u8]| header(&[&MAGIC[..], bytes].concat()).map(|h| (h.window, h.content));
        assert_eq!(with(&[0x00, 0x00]), Ok((1024, None)));
        assert_eq!(with(&[0x00, 16 << 3]), Ok((MAX_WINDOW, None)));
        assert_eq!(with(&[0x00, 16 << 3 | 1]), Ok((MAX_WINDOW / 8 * 9, None)));
        assert_eq!(with(&[0x00, 0xff]).map(|h| h.0), Ok((1 << 41) / 8 * 15));
        assert_eq!(with(&[0x20, 9]), Ok((9, Some(9))));
        assert_eq!(with(&[0x60, 0, 1]), Ok((512, Some(512))));
        assert_eq!(with(&[0xa0, 0, 0, 0, 8]), Ok((128 << 20, Some(128 << 20))));
        assert_eq!(with(&[0xe0, 255, 255, 255, 255, 255, 255, 255, 255]), Ok((u64::MAX, Some(u64::MAX))));
        for bad in [&[0x01u8, 0, 0][..], &[0x03, 0, 0, 0, 0, 0], &[0x08, 0], &[0xe0, 1, 2], &[0x00], &[]] {
            assert!(with(bad).is_err(), "{bad:?}");
        }
        let large = [&MAGIC[..], &[0x00, 17 << 3], &[0; 40]].concat();
        assert!(opened(&large, 1, &Hash::of(b"")).unwrap_err().contains("64 MiB"));
        let single = [&MAGIC[..], &[0xa0, 0, 0, 0, 8], &[0; 40]].concat();
        assert!(opened(&single, 128 << 20, &Hash::of(b"")).unwrap_err().contains("64 MiB"));
    }
}
