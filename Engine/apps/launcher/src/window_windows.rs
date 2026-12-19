use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWLP_WNDPROC, GetWindowLongPtrW, HTMAXBUTTON, SetWindowLongPtrW, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WNDPROC,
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
        _ => {}
    }
    let previous = unsafe { std::mem::transmute::<isize, WNDPROC>(snap.previous) };
    unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_messages_point_is_two_signed_words() {
        let at = point(((-5i32 as u16 as isize) << 16) | (1280 & 0xFFFF));
        assert_eq!((at.x, at.y), (1280, -5));
        let at = point((300 << 16) | (-1920i32 as u16 as isize));
        assert_eq!((at.x, at.y), (-1920, 300));
    }
}
