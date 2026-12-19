use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetWindowLongPtrW, HTMAXBUTTON, SWP_NOSIZE, SetWindowLongPtrW,
    WINDOWPOS, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
    WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_WINDOWPOSCHANGED, WNDPROC,
};
use winit::platform::windows::{Color, CornerPreference, WindowExtWindows};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

struct Snap {
    previous: isize,
    ctx: egui::Context,
    button: Mutex<Option<[i32; 4]>>,
    hovered: AtomicBool,
    pressed: AtomicBool,
    clicked: AtomicBool,
    moving: AtomicBool,
}

static SNAP: OnceLock<Snap> = OnceLock::new();

// PORT(choice): on Windows 11 the window's corners are rounded by the system (`DWMWA_WINDOW_CORNER_PREFERENCE`
// `DWMWCP_ROUND`, an 8 px radius at 100 %, none while maximized or snapped) and its border drawn by the system in the
// mockup's colour (styles.css `.win`: `border: 1px solid #3a4148; border-radius: 8px`); Windows 10 has square corners
// for every window and ignores both. The console had no launcher.
const BORDER: Color = Color::from_rgb(0x3a, 0x41, 0x48);

pub fn install(window: &winit::window::Window, ctx: &egui::Context) {
    window.set_corner_preference(CornerPreference::Round);
    window.set_border_color(Some(BORDER));
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = handle.hwnd.get() as HWND;
    if SNAP.get().is_some() {
        return;
    }
    let previous = unsafe { GetWindowLongPtrW(hwnd, GWLP_WNDPROC) };
    if previous == 0 {
        return;
    }
    let snap = Snap {
        previous,
        ctx: ctx.clone(),
        button: Mutex::new(None),
        hovered: AtomicBool::new(false),
        pressed: AtomicBool::new(false),
        clicked: AtomicBool::new(false),
        moving: AtomicBool::new(false),
    };
    if SNAP.set(snap).is_err() {
        return;
    }
    let wrapper: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = procedure;
    unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, wrapper as usize as isize) };
}

pub fn maximize_button(button: Option<[i32; 4]>) -> (bool, bool) {
    let Some(snap) = SNAP.get() else { return (false, false) };
    if let Ok(mut place) = snap.button.lock() {
        *place = button;
    }
    let hovered = button.is_some() && snap.hovered.load(Ordering::Relaxed);
    (hovered, snap.clicked.swap(false, Ordering::Relaxed))
}

fn point(lparam: LPARAM) -> POINT {
    let low = (lparam & 0xFFFF) as u16 as i16;
    let high = ((lparam >> 16) & 0xFFFF) as u16 as i16;
    POINT { x: i32::from(low), y: i32::from(high) }
}

fn on_button(snap: &Snap, hwnd: HWND, at: POINT) -> bool {
    let Some([left, top, right, bottom]) = snap.button.lock().ok().and_then(|b| *b) else { return false };
    let mut client = at;
    if unsafe { ScreenToClient(hwnd, &mut client) } == 0 {
        return false;
    }
    (left..right).contains(&client.x) && (top..bottom).contains(&client.y)
}

// PORT(choice): while the system's modal move loop runs (the title bar's drag: winit's `drag_window` posts
// `WM_NCLBUTTONDOWN` `HTCAPTION`; the system menu's Move), a `WM_WINDOWPOSCHANGED` that only moved the window
// (`SWP_NOSIZE`) goes to `DefWindowProcW` (which sends `WM_MOVE` as before) instead of winit's procedure, so winit sends
// no `WindowEvent::Moved` for it (winit 0.30.13 sends one for each such message, `event_loop.rs` `WM_WINDOWPOSCHANGED`).
// egui-winit 0.36.2 asks for a frame at every `Moved` (`lib.rs`: `repaint: true`), eframe 0.36.2 turns it into
// `request_redraw` (`run.rs` `check_redraw_requests`), and the `WM_PAINT` that follows is handled inside the move loop:
// the launcher's whole frame (a median of 2.0 to 2.5 ms of CPU, measured on Linux) and its present, which waits for the
// display's refresh (wgpu's Fifo, `PresentMode::AutoVsync`, two frames ahead), so the window followed the pointer at
// most once a refresh and late (the players' report on build 7: "When i drag and drop the Launcher its a bit laggy").
// The desktop's compositor shows a moved window from its last picture, so nothing has to be drawn for a move; the
// launcher reads its place from the window at its next frame (egui-winit `update_viewport_info` each frame), one of
// which is asked for when the loop ends. A step that changes the size (a snap, a monitor of another scale, an edge
// dragged) is winit's as before. The console had no launcher.
fn only_moved(moving: bool, flags: u32) -> bool {
    moving && flags & SWP_NOSIZE != 0
}

fn set(flag: &AtomicBool, ctx: &egui::Context, on: bool) {
    if flag.swap(on, Ordering::Relaxed) != on {
        ctx.request_repaint();
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(snap) = SNAP.get() else { return 0 };
    let on = wparam == HTMAXBUTTON as WPARAM;
    match msg {
        WM_NCHITTEST if on_button(snap, hwnd, point(lparam)) => return HTMAXBUTTON as LRESULT,
        WM_NCMOUSEMOVE if on => {
            if !snap.hovered.load(Ordering::Relaxed) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe { TrackMouseEvent(&mut track) };
            }
            set(&snap.hovered, &snap.ctx, true);
        }
        WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
            set(&snap.hovered, &snap.ctx, false);
            snap.pressed.store(false, Ordering::Relaxed);
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on => {
            snap.pressed.store(true, Ordering::Relaxed);
            return 0;
        }
        WM_NCLBUTTONUP if on => {
            if snap.pressed.swap(false, Ordering::Relaxed) {
                snap.clicked.store(true, Ordering::Relaxed);
                snap.ctx.request_repaint();
            }
            return 0;
        }
        WM_NCLBUTTONUP => snap.pressed.store(false, Ordering::Relaxed),
        WM_ENTERSIZEMOVE => snap.moving.store(true, Ordering::Relaxed),
        WM_EXITSIZEMOVE => {
            snap.moving.store(false, Ordering::Relaxed);
            snap.ctx.request_repaint();
        }
        WM_WINDOWPOSCHANGED if lparam != 0 => {
            let flags = unsafe { (*(lparam as *const WINDOWPOS)).flags };
            if only_moved(snap.moving.load(Ordering::Relaxed), flags) {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
        _ => {}
    }
    let previous = unsafe { std::mem::transmute::<isize, WNDPROC>(snap.previous) };
    unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_move_loops_pure_move_skips_winit() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER};
        assert!(only_moved(true, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE));
        assert!(!only_moved(true, SWP_NOZORDER | SWP_NOACTIVATE));
        assert!(!only_moved(false, SWP_NOSIZE | SWP_NOZORDER));
    }

    #[test]
    fn a_messages_point_is_two_signed_words() {
        let at = point(((-5i32 as u16 as isize) << 16) | (1280 & 0xFFFF));
        assert_eq!((at.x, at.y), (1280, -5));
        let at = point((300 << 16) | (-1920i32 as u16 as isize));
        assert_eq!((at.x, at.y), (-1920, 300));
    }
}
