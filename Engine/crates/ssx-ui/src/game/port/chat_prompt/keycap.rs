use crate::image::ImageData;

pub(super) const SIDE: u32 = 72;
const RING: [f32; 3] = [27.0, 81.0, 96.0];
const LETTER: [f32; 3] = [33.0, 117.0, 140.0];

type Strokes = &'static [[f32; 4]];

fn strokes(c: char) -> Option<(Strokes, f32)> {
    Some(match c {
        'T' => (&[[0.0, 0.0, 1.0, 0.0], [0.5, 0.0, 0.5, 1.0]], 0.75),
        'F' => (&[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.48, 0.85, 0.48]], 0.55),
        '1' => (&[[0.0, 0.22, 0.6, 0.0], [0.6, 0.0, 0.6, 1.0]], 0.5),
        _ => return None,
    })
}

fn from_line(p: (f32, f32), [x0, y0, x1, y1]: [f32; 4]) -> f32 {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let t = (((p.0 - x0) * dx + (p.1 - y0) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (p.0 - x0 - t * dx).hypot(p.1 - y0 - t * dy)
}

// PORT(choice): key caps for the PC's keys in the disc's own icon style (its 36-pixel icons: a ring 2.6 pixels wide, 24
// across, letters 10 high of 1.7 pixels); the disc has pictures of a pad's buttons alone, the console had no keyboard
// prompts.
pub(super) fn picture(name: &str) -> Option<ImageData> {
    let scale = SIDE as f32 / 36.0;
    let (middle, half, corner, ring) = (18.0 * scale, 12.0 * scale, 4.0 * scale, 2.6 * scale);
    let (high, pen, gap) = (9.0 * scale, 1.7 * scale, 2.6 * scale);
    let letters = name.chars().map(strokes).collect::<Option<Vec<_>>>()?;
    let wide = letters.iter().map(|(_, w)| w * high).sum::<f32>() + gap * letters.len().saturating_sub(1) as f32;
    let (mut lines, mut x) = (Vec::new(), middle - wide / 2.0);
    for (strokes, w) in letters {
        let top = middle - high / 2.0;
        lines.extend(
            strokes
                .iter()
                .map(|[x0, y0, x1, y1]| [x + x0 * w * high, top + y0 * high, x + x1 * w * high, top + y1 * high]),
        );
        x += w * high + gap;
    }
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for py in 0..SIDE {
        for px in 0..SIDE {
            let p = (px as f32 + 0.5, py as f32 + 0.5);
            let (qx, qy) = ((p.0 - middle).abs() - half + corner, (p.1 - middle).abs() - half + corner);
            let edge = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let on_ring = (0.5 - (edge + ring / 2.0).abs() + ring / 2.0).clamp(0.0, 1.0);
            let near = lines.iter().map(|l| from_line(p, *l)).fold(f32::INFINITY, f32::min);
            let on_letter = (0.5 - near + pen / 2.0).clamp(0.0, 1.0);
            let (colour, alpha) = if on_letter > on_ring { (LETTER, on_letter) } else { (RING, on_ring) };
            rgba.extend(colour.map(|c| c as u8));
            rgba.push((alpha * 255.0).round() as u8);
        }
    }
    Some(ImageData { width: SIDE, height: SIDE, rgba, source: format!("the key {name}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_cap_is_a_ring_with_its_name_in_the_middle() {
        let t = picture("T").expect("T");
        let at = |x: u32, y: u32| &t.rgba[((y * SIDE + x) * 4) as usize..][..4];
        assert_eq!(t.rgba.len(), (SIDE * SIDE * 4) as usize);
        assert_eq!(at(36, 13), [27, 81, 96, 255], "the ring");
        assert_eq!(at(36, 40), [33, 117, 140, 255], "the letter's stem");
        assert_eq!((at(4, 36)[3], at(68, 36)[3], at(36, 5)[3], at(20, 50)[3]), (0, 0, 0, 0), "nothing beside them");
        assert_eq!(at(13, 13)[3], 0, "the corners are round");
        assert!((0..SIDE).all(|y| (0..SIDE).all(|x| at(x, y)[3] == at(SIDE - 1 - x, y)[3])), "T is the same mirrored");
    }

    #[test]
    fn the_chats_keys_have_pictures() {
        for name in ["T", crate::game::fe::ava::session::chat::JOIN_KEY] {
            assert!(picture(name).is_some(), "{name}");
        }
        assert!(picture("Ä").is_none());
    }
}
