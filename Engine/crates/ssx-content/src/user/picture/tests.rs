use super::*;

fn png_of(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().unwrap();
    w.write_image_data(rgba).unwrap();
    w.finish().unwrap();
    out
}

fn header_only(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    drop(e.write_header().unwrap());
    out
}

fn decoded(png: &[u8]) -> (u32, u32, png::ColorType, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    (info.width, info.height, info.color_type, buf)
}

#[test]
fn a_huge_header_is_refused_before_decoding() {
    let side = take("big.png", &header_only(20_000, 20_000)).unwrap_err();
    assert_eq!(side, "20000×20000 is larger than 16384×16384");
    let bytes = take("square.png", &header_only(16_384, 16_384)).unwrap_err();
    assert_eq!(bytes, "16384×16384 is 1073741824 bytes decoded, over the cap of 268435456");
    let data = take("wide.png", &header_only(16_384, 2)).unwrap_err();
    assert!(data.contains("PNG"), "{data}");
    let text = take("text.png", b"just some text, not a picture").unwrap_err();
    assert!(text.starts_with("named .png, but its content is"), "{text}");
    let jpeg_named_png = take("photo.png", &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16]).unwrap_err();
    assert!(jpeg_named_png.starts_with("named .png, but its content is"), "{jpeg_named_png}");
    assert_eq!(take("a.gif", b"GIF89a").unwrap_err(), "not a picture (png, jpg, jpeg)");
}

#[test]
fn a_picture_past_4096_is_scaled_down_and_written_as_png() {
    let (w, h) = (4100u32, 4u32);
    let rgba: Vec<u8> =
        (0..w * h).flat_map(|i| if i % w < w / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
    let Taken::Scaled { png, width, height, from } = take("wide.png", &png_of(w, h, &rgba)).unwrap() else {
        panic!("not scaled")
    };
    assert_eq!((width, height, from), (4096, 4, (4100, 4)));
    let (dw, dh, colour, rgb) = decoded(&png);
    assert_eq!((dw, dh, colour), (4096, 4, png::ColorType::Rgb), "opaque: written as RGB");
    assert_eq!(&rgb[..3], [255, 0, 0]);
    assert_eq!(&rgb[rgb.len() - 3..], [0, 0, 255]);
    let mut clear = rgba.clone();
    clear[3] = 0;
    let Taken::Scaled { png, .. } = take("clear.png", &png_of(w, h, &clear)).unwrap() else { panic!("not scaled") };
    assert_eq!(decoded(&png).2, png::ColorType::Rgba);
    let small = png_of(2, 2, &[9; 16]);
    assert_eq!(take("small.png", &small), Ok(Taken::AsItIs { width: 2, height: 2 }));
}

#[test]
fn the_scaled_size_keeps_the_proportion() {
    assert_eq!(scaled_size(6000, 4000, 4096), (4096, 2731));
    assert_eq!(scaled_size(4000, 6000, 4096), (2731, 4096));
    assert_eq!(scaled_size(16_384, 1, 4096), (4096, 1));
    assert_eq!(scaled_size(4097, 16, 4096), (4096, 16));
    assert_eq!(scaled_size(16_384, 16_384, 4096), (4096, 4096));
    assert_eq!(scaled_size(7680, 4320, 4096), (4096, 2304));
}
