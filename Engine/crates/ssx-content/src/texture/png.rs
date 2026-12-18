use std::io::Cursor;

use super::{Bound, Level, Limits, TextureError};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

pub(super) fn size(bytes: &[u8], file: &str) -> Result<(u32, u32), TextureError> {
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: 1 << 20 });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let header = decoder.read_header_info().map_err(|e| TextureError::new(file, refusal(&e, bytes)))?;
    Ok((header.width, header.height))
}

fn refusal(e: &png::DecodingError, bytes: &[u8]) -> String {
    let fault = structure_fault(bytes);
    match e {
        png::DecodingError::LimitsExceeded => "PNG: decoding it needs more memory than a texture may use".into(),
        png::DecodingError::Format(f) => match fault {
            Some(Fault { text, at_start: true }) => text,
            _ => format!("PNG: the picture's data is damaged ({})", plain(&f.to_string())),
        },
        png::DecodingError::IoError(_) => fault.map_or_else(|| "PNG: the file is cut short".into(), |f| f.text),
        other => format!("PNG: {other}"),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Fault {
    pub text: String,
    pub at_start: bool,
}

pub(super) fn structure_fault(bytes: &[u8]) -> Option<Fault> {
    let start = |text: String| Some(Fault { text, at_start: true });
    let later = |text: String| Some(Fault { text, at_start: false });
    if !bytes.starts_with(&SIGNATURE) {
        let what = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "a JPEG picture under a PNG name: name it .jpg, or save it as PNG"
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            "a GIF picture under a PNG name: save it as PNG"
        } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "a WebP picture under a PNG name: save it as PNG"
        } else if bytes.starts_with(b"DDS ") {
            "a DDS texture under a PNG name: name it .dds"
        } else {
            "not a PNG picture (its first bytes are not a PNG's): save it as PNG"
        };
        return start(format!("PNG: {what}"));
    }
    let (mut at, mut idat) = (SIGNATURE.len(), false);
    loop {
        let Some(head) = bytes.get(at..at + 8) else {
            let how = if at == bytes.len() { "it ends before its last chunk (IEND)" } else { "it ends inside a chunk" };
            return later(format!("PNG: the file is cut short: {how}"));
        };
        let (len, name) = (u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize, &head[4..8]);
        if !name.iter().all(u8::is_ascii_alphabetic) {
            let text = format!("PNG: the file is damaged: no chunk starts at byte {at}");
            return if at == SIGNATURE.len() { start(text) } else { later(text) };
        }
        let name = String::from_utf8_lossy(name);
        if at == SIGNATURE.len() && name != "IHDR" {
            return start(format!("PNG: the file is damaged: its first chunk is {name}, not the header (IHDR)"));
        }
        let left = bytes.len() - (at + 8);
        if len > left.saturating_sub(4) {
            let needs = len.saturating_add(4);
            return later(format!("PNG: the file is cut short: its {name} chunk needs {needs} bytes, {left} are left"));
        }
        match &*name {
            "IDAT" => idat = true,
            "IEND" if !idat => return later("PNG: the file holds no image data (no IDAT chunk)".into()),
            "IEND" => return None,
            _ => {}
        }
        at += 12 + len;
    }
}

fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("ChunkType { type: ") {
        out.push_str(&rest[..i]);
        let after = &rest[i + "ChunkType { type: ".len()..];
        let name_end = after.find(',').unwrap_or(after.len());
        out.push_str(&after[..name_end]);
        rest = after.find('}').map_or("", |j| &after[j + 1..]);
    }
    out.push_str(rest);
    if out.starts_with("CRC error:")
        && let Some(chunk) = out.split("while decoding ").nth(1).and_then(|r| r.split(' ').next())
    {
        return format!("its {chunk} chunk's checksum does not match its data");
    }
    let out = match out.find("Corrupt deflate stream.") {
        Some(i) => format!("{}the compressed image data is corrupt", &out[..i]),
        None => out,
    };
    out.trim_end_matches('.').to_string()
}

pub(super) fn decode(bytes: &[u8], file: &str, limits: &Limits, bound: Bound) -> Result<Level, TextureError> {
    let fail = |e: &dyn std::fmt::Display| TextureError::new(file, format!("PNG: {e}"));
    let refused = |e: &png::DecodingError| TextureError::new(file, refusal(e, bytes));
    let cap = usize::try_from(limits.max_decoded_bytes.saturating_mul(2)).unwrap_or(usize::MAX);
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: cap });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let header = decoder.read_header_info().map_err(|e| refused(&e))?;
    let (width, height) = (header.width, header.height);
    bound.check(file, width, height, limits)?;
    let mut reader = decoder.read_info().map_err(|e| refused(&e))?;
    let size = reader.output_buffer_size().ok_or_else(|| fail(&"the image does not fit in memory"))?;
    let (colour, depth) = reader.output_color_type();
    if depth != png::BitDepth::Eight {
        return Err(fail(&format!("{depth:?} channels after the 8-bit conversion")));
    }
    let channels = match colour {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(fail(&"a palette left after the expansion")),
    };
    if size as u64 != u64::from(width) * u64::from(height) * channels {
        return Err(fail(&format!("{size} bytes for {width}×{height} × {channels} channels")));
    }
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(|e| refused(&e))?;
    if (info.width, info.height) != (width, height) {
        let (w, h) = (info.width, info.height);
        return Err(fail(&format!("the first frame is {w}×{h}, the image {width}×{height}")));
    }
    let rgba: Vec<u8> = match channels {
        1 => buf.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        2 => buf.as_chunks::<2>().0.iter().flat_map(|&[v, a]| [v, v, v, a]).collect(),
        3 => buf.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        _ => buf,
    };
    Ok(Level { width, height, images: vec![rgba] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&[200; 16]).unwrap();
        out
    }

    fn message(bytes: &[u8]) -> String {
        decode(bytes, "x.png", &Limits::default(), Bound::Chain).err().map(|e| e.message).unwrap_or_default()
    }

    #[test]
    fn a_refused_png_is_told_in_a_sentence() {
        let good = picture();
        assert!(decode(&good, "x.png", &Limits::default(), Bound::Chain).is_ok());
        assert_eq!(structure_fault(&good), None);
        let mut both = good.clone();
        let idat_at = both.windows(4).position(|w| w == b"IDAT").unwrap();
        both[idat_at + 6] ^= 0xFF;
        both.splice(both.len() - 12..both.len() - 8, *b"\0\0\0\x01");
        let first = message(&both);
        assert!(first.starts_with("PNG: the picture's data is damaged (") && !first.contains("IEND"), "{}", first);
        let mut text = SIGNATURE.to_vec();
        text.extend_from_slice(b"\0\0\0\x04real text, not a picture");
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpeg.extend_from_slice(&good[4..]);
        let cut = good[..good.len() - 20].to_vec();
        let mut no_end = good.clone();
        no_end.truncate(good.len() - 12);
        let mut crc = good.clone();
        let idat = crc.windows(4).position(|w| w == b"IDAT").unwrap();
        crc[idat + 6] ^= 0xFF;
        let cases: [(&[u8], &str); 4] = [
            (&text, "PNG: the file is damaged: its first chunk is real, not the header (IHDR)"),
            (&jpeg, "PNG: a JPEG picture under a PNG name: name it .jpg, or save it as PNG"),
            (&cut, "PNG: the file is cut short: its IDAT chunk needs"),
            (&crc, "PNG: the picture's data is damaged ("),
        ];
        for (bytes, start) in cases {
            let m = message(bytes);
            assert!(m.starts_with(start), "{m}");
            assert!(!m.contains('{') && !m.contains("ChunkType"), "{m}");
        }
        let end = structure_fault(&no_end).map(|f| f.text);
        assert_eq!(end.as_deref(), Some("PNG: the file is cut short: it ends before its last chunk (IEND)"));
        let crc_text = "CRC error: expected 0x1 have 0x2 while decoding ChunkType { type: IDAT, critical: true, private: \
                        false, reserved: false, safecopy: false } chunk.";
        assert_eq!(plain(crc_text), "its IDAT chunk's checksum does not match its data");
        let order = "Chunk ChunkType { type: PLTE, critical: true, private: false, reserved: false, safecopy: false } is \
                     invalid after IDAT chunk.";
        assert_eq!(plain(order), "Chunk PLTE is invalid after IDAT chunk");
    }
}
