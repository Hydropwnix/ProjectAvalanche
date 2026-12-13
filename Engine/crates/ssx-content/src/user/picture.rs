use crate::texture::{self, Limits, TextureSettings};

// PORT(choice): a picked picture larger than the texture caps' 4 096 a side is taken when it is at most 16 384 a side
// and 256 MiB as RGBA8 (67 million pixels: an 8K picture, a 50-megapixel photo; the texture caps' decoded bytes, for
// level 0 alone), both checked from its header before it is decoded. It is scaled to
// 4 096 on its longer side, the other side in proportion rounded to the nearest pixel (at least 1), each texel the
// area-weighted mean of the texels it covers in stored values (`texture::mips::reduce`, the rule of the mips the
// port makes for every picture), and written as an 8-bit PNG (RGB when every texel is opaque, else RGBA): the port
// has a PNG encoder (png 0.18) and no JPEG encoder, and a lossless copy adds no loss of its own. The console had no
// player files.
pub const MAX_SOURCE_SIDE: u32 = 16_384;
pub const MAX_SOURCE_DECODED: u64 = 256 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    AsItIs { width: u32, height: u32 },
    Scaled { png: Vec<u8>, width: u32, height: u32, from: (u32, u32) },
}

pub fn source_limits() -> Limits {
    Limits { max_side: MAX_SOURCE_SIDE, max_decoded_bytes: MAX_SOURCE_DECODED, ..Limits::default() }
}

pub fn take(name: &str, bytes: &[u8]) -> Result<Taken, String> {
    let caps = Limits::default();
    let (width, height) = texture::picture_size(name, bytes).map_err(|e| e.message)?;
    if width <= caps.max_side && height <= caps.max_side {
        let t = texture::decode_file(name, bytes, &TextureSettings::default(), &caps).map_err(|e| e.message)?;
        return Ok(Taken::AsItIs { width: t.width(), height: t.height() });
    }
    let source = source_limits();
    texture::check_level0(name, width, height, &source).map_err(|e| e.message)?;
    let level = texture::decode_picture(name, bytes, &source).map_err(|e| e.message)?;
    if (level.width, level.height) != (width, height) {
        return Err(format!(
            "the picture decodes to {}×{}, its header states {width}×{height}",
            level.width, level.height
        ));
    }
    let image = level.images.into_iter().next().ok_or("the picture decodes to no image")?;
    let (w, h) = scaled_size(width, height, caps.max_side);
    let rgba = texture::mips::reduce(&image, width, height, w, h);
    drop(image);
    let png = encode_png(w, h, &rgba)?;
    Ok(Taken::Scaled { png, width: w, height: h, from: (width, height) })
}

pub fn scaled_size(width: u32, height: u32, max: u32) -> (u32, u32) {
    let scale = |short: u32, long: u32| {
        let s = (u64::from(short) * u64::from(max) + u64::from(long) / 2) / u64::from(long.max(1));
        u32::try_from(s).unwrap_or(max).clamp(1, max)
    };
    if width >= height { (max, scale(height, width)) } else { (scale(width, height), max) }
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let fail = |e: png::EncodingError| format!("the scaled copy cannot be written as PNG: {e}");
    let texels = rgba.as_chunks::<4>().0;
    let opaque = texels.iter().all(|t| t[3] == 255);
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().map_err(fail)?;
    if opaque {
        let rgb: Vec<u8> = texels.iter().flat_map(|t| [t[0], t[1], t[2]]).collect();
        w.write_image_data(&rgb).map_err(fail)?;
    } else {
        w.write_image_data(rgba).map_err(fail)?;
    }
    w.finish().map_err(fail)?;
    Ok(out)
}

#[cfg(test)]
mod tests;
