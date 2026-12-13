use ssx_ui::library::Library;
use ssx_ui::render::Renderer;
use ssx_ui::render::overlay::OverlayDraw;

// PORT(choice): a placement's draw takes the pointer only when its colour's alpha after its anchor's fade is at least
// 1/255, the least step of an 8-bit colour channel: a fainter draw changes no pixel of the window's 8-bit picture by
// a whole step over any background, so a package cannot take the wheel over a screen with a draw the player cannot
// see; the console had no pointer and no packages.
pub(super) const MIN_SHOWN_ALPHA: f32 = 1.0 / 255.0;

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<[f32; 4]> {
    if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
        return None;
    }
    let (l, t, r, b) = (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
    (r > l && b > t).then_some([l, t, r - l, b - t])
}

pub(super) fn clipped(r: [f32; 4], to: [f32; 4]) -> Option<[f32; 4]> {
    let (l, t) = (r[0].max(to[0]), r[1].max(to[1]));
    let (right, bottom) = ((r[0] + r[2]).min(to[0] + to[2]), (r[1] + r[3]).min(to[1] + to[3]));
    if right > l && bottom > t { rect(l, t, right, bottom) } else { None }
}

pub(super) fn shown_box(renderer: &mut Renderer, lib: &Library, font: &str, d: &OverlayDraw) -> Option<[f32; 4]> {
    let shows = |c: &[f32; 4]| c[3].is_finite() && c[3] >= MIN_SHOWN_ALPHA;
    match d {
        OverlayDraw::Rect { x, y, w, h, color } | OverlayDraw::Image { x, y, w, h, color, .. } => {
            shows(color).then(|| rect(*x, *y, x + w, y + h)).flatten()
        }
        OverlayDraw::Text { text, x, y, size, color, align, shadow, clip } => {
            if !shows(color) {
                return None;
            }
            let b = renderer.overlay_text_box(lib, font, text, *size, *align, *shadow)?;
            let b = rect(x + b[0], y + b[1], x + b[0] + b[2], y + b[1] + b[3])?;
            match clip {
                Some([cx, cw]) => clipped(b, [*cx, b[1], *cw, b[3]]),
                None => Some(b),
            }
        }
        OverlayDraw::Mesh { .. } | OverlayDraw::Fill { .. } | OverlayDraw::Clip { .. } | OverlayDraw::Unclip => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_clipped_to_its_anchor() {
        let anchor = [100.0, 100.0, 200.0, 100.0];
        assert_eq!(clipped([0.0, 0.0, 1280.0, 720.0], anchor), Some(anchor), "a root placement's whole-stage draw");
        assert_eq!(clipped([250.0, 150.0, 100.0, 100.0], anchor), Some([250.0, 150.0, 50.0, 50.0]));
        assert_eq!(clipped([400.0, 150.0, 10.0, 10.0], anchor), None);
        assert_eq!(clipped([150.0, 0.0, 10.0, 50.0], anchor), None, "above it");
        assert_eq!(rect(10.0, 10.0, 0.0, 0.0), Some([0.0, 0.0, 10.0, 10.0]));
        assert_eq!(rect(0.0, 0.0, 0.0, 10.0), None);
        assert_eq!(rect(0.0, f32::NAN, 10.0, 10.0), None);
        assert_eq!(rect(0.0, 0.0, f32::INFINITY, 10.0), None, "the overlay draws nothing of it");
    }
}
