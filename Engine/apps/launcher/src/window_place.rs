use winit::dpi::PhysicalPosition;
use winit::window::Window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Area {
    fn overlap(&self, other: &Area) -> u64 {
        let span = |a: i32, al: u32, b: i32, bl: u32| {
            let start = i64::from(a).max(i64::from(b));
            let end = (i64::from(a) + i64::from(al)).min(i64::from(b) + i64::from(bl));
            u64::try_from(end - start).unwrap_or(0)
        };
        span(self.x, self.w, other.x, other.w) * span(self.y, self.h, other.y, other.h)
    }
}

// PORT(choice): a remembered position is taken on the monitor the window would overlap most there, moved so that the
// whole window is on it (a window larger than the monitor keeps its top left at the monitor's); a position on no
// monitor of now (one unplugged since) is not taken and the system places the window. egui-winit 0.36 clamps eframe's
// own saved positions the same way on Windows (`window_settings.rs` `clamp_pos_to_monitors`), where a window off every
// monitor cannot be reached. The console had no launcher.
pub fn placed(at: [i32; 2], size: [u32; 2], monitors: &[Area]) -> Option<[i32; 2]> {
    let window = Area { x: at[0], y: at[1], w: size[0], h: size[1] };
    let (_, on) = monitors.iter().map(|m| (m.overlap(&window), m)).filter(|(o, _)| *o > 0).max_by_key(|(o, _)| *o)?;
    let inside = |v: i32, start: i32, room: u32, length: u32| {
        let last = i64::from(start) + i64::from(room) - i64::from(length);
        let v = i64::from(v).min(last).max(i64::from(start));
        i32::try_from(v).unwrap_or(start)
    };
    Some([inside(at[0], on.x, on.w, size[0]), inside(at[1], on.y, on.h, size[1])])
}

pub fn restore(window: &Window, at: [i32; 2], maximized: bool) {
    let size = window.outer_size();
    let monitors: Vec<Area> = window
        .available_monitors()
        .map(|m| {
            let (p, s) = (m.position(), m.size());
            Area { x: p.x, y: p.y, w: s.width, h: s.height }
        })
        .collect();
    if let Some([x, y]) = placed(at, [size.width, size.height], &monitors) {
        window.set_outer_position(PhysicalPosition::new(x, y));
        if maximized {
            window.set_maximized(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Area = Area { x: 0, y: 0, w: 1920, h: 1080 };
    const RIGHT: Area = Area { x: 1920, y: -200, w: 2560, h: 1440 };

    #[test]
    fn a_window_on_a_monitor_opens_where_it_was_left() {
        assert_eq!(placed([300, 120], [1280, 800], &[LEFT, RIGHT]), Some([300, 120]));
        assert_eq!(placed([2400, -100], [1280, 800], &[LEFT, RIGHT]), Some([2400, -100]));
    }

    #[test]
    fn a_window_over_an_edge_moves_onto_the_monitor_it_overlaps_most() {
        assert_eq!(placed([1800, 900], [1280, 800], &[LEFT, RIGHT]), Some([1920, 440]));
        assert_eq!(placed([-500, 100], [1280, 800], &[LEFT, RIGHT]), Some([0, 100]));
        assert_eq!(placed([100, 100], [2000, 1200], &[LEFT]), Some([0, 0]));
    }

    #[test]
    fn a_window_on_no_monitor_of_now_is_placed_by_the_system() {
        assert_eq!(placed([2400, 100], [1280, 800], &[LEFT]), None);
        assert_eq!(placed([300, 120], [1280, 800], &[]), None);
        assert_eq!(placed([i32::MAX, i32::MIN], [u32::MAX, u32::MAX], &[LEFT]), None);
        assert_eq!(placed([i32::MIN, i32::MIN], [u32::MAX, u32::MAX], &[LEFT]), Some([0, 0]));
    }
}
