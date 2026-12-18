use std::time::Duration;

use bevy::prelude::*;
use bevy::window::{Monitor, PrimaryWindow, WindowMoved, WindowResized, WindowScaleFactorChanged};
use ssx_assets::display::{Backend, hz_text};
use ssx_assets::port_options::REFRESH_CAP_MHZ;

use super::DisplayState;
use super::resolve::Resolved;
use crate::game_mode::{FramePace, GameUiRes};

#[cfg(windows)]
mod exact;
#[cfg(any(windows, test))]
mod rational;
#[cfg(test)]
mod tests;

const POLL: Duration = Duration::from_millis(500);

type Reading = Option<Option<u32>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Window,
    Placed,
}

#[derive(Default)]
pub(super) struct Follow {
    asked_at: Option<Duration>,
    found: bool,
    #[cfg(not(windows))]
    reading: Reading,
    taken: Option<(Option<u32>, Source)>,
    #[cfg(windows)]
    reader: Option<exact::Reader>,
}

type Moves<'w, 's> = (
    MessageReader<'w, 's, WindowMoved>,
    MessageReader<'w, 's, WindowResized>,
    MessageReader<'w, 's, WindowScaleFactorChanged>,
);

// PORT(choice): the refresh-rate cap follows the monitor the window is on (winit 0.30.13's `current_monitor`: on Wayland
// the first output the surface entered, its current mode's rate in millihertz from wl_output; on X11 the monitor of the
// window's last configure event, re-read from winit's monitor list, which a RandR change empties, so a new mode counts
// from the next ask; on Windows `MonitorFromWindow`, its rate from the display configuration's rational
// `QueryDisplayConfig` path rate — 60000/1001 is 59.94 Hz where `EnumDisplaySettingsExW`, winit's, says 59 — read on a
// thread of its own), asked every 0.5 s and at once at a move, a resize or a scale change; a rate outside 10–1000 Hz
// or none reported is no cap. bevy_winit 0.20 creates the window before the app's first update (`resumed`, then
// `about_to_wait`'s update), but the window knows its monitor later: on Wayland the compositor sends
// `wl_surface.enter` only once the surface shows a buffer (winit's `surface_enter` handler is empty, no event follows;
// on KWin 6.8.1 at about the fifth frame, 0.32–0.41 s after the first, whose pipelines compile), on Windows the display
// configuration's answer takes its thread a moment. Until then the window's monitor is asked every frame and the cap
// takes the rate of the monitor the display placed the window on (the exclusive video mode's rate, else Bevy's
// `Monitor` of the placement: on Windows its whole hertz, winit's), so the cap holds from the first frame (before:
// uncapped for 0.50 s, 29 and 71 frames in it). The console drew to one display at its own fixed rate.
pub(super) fn follow_refresh(
    _main_thread: bevy::ecs::system::NonSendMarker,
    windows: Query<Entity, With<PrimaryWindow>>,
    (mut moved, mut resized, mut scaled): Moves,
    (time, state, monitors): (Res<Time<Real>>, Res<DisplayState>, Query<&Monitor>),
    pace: Option<ResMut<FramePace>>,
    ui: Option<ResMut<GameUiRes>>,
    mut follow: Local<Follow>,
) {
    let Ok(entity) = windows.single() else { return };
    let event = moved.read().count() + resized.read().count() + scaled.read().count() > 0;
    let now = time.elapsed();
    let reading = if due(event, follow.found, follow.asked_at, now) {
        follow.asked_at = Some(now);
        ask(entity, state.backend, &mut follow)
    } else {
        latest(&follow)
    };
    let placed = match reading {
        Some(_) => None,
        None => state.applied.as_ref().map(|r| {
            let monitor = r.monitor.and_then(|m| monitors.get(m).ok());
            placed_rate(r, monitor.and_then(|m| m.refresh_rate_millihertz))
        }),
    };
    let Some((reported, source)) = choose(reading, placed) else { return };
    let rate = reported.filter(|r| REFRESH_CAP_MHZ.contains(r));
    if follow.taken != Some((rate, source)) {
        log_rate(rate, reported, source);
        follow.taken = Some((rate, source));
    }
    if let Some(mut pace) = pace
        && pace.refresh_mhz != rate
    {
        pace.refresh_mhz = rate;
    }
    if let Some(fe) = ui.and_then(|u| u.into_inner().fe.as_mut()) {
        ssx_ui::game::fe::ava::options::tell_refresh(fe, rate);
    }
}

fn due(event: bool, found: bool, asked_at: Option<Duration>, now: Duration) -> bool {
    event || !found || asked_at.is_none_or(|t| now.saturating_sub(t) >= POLL)
}

fn placed_rate(placed: &Resolved, monitor_mhz: Option<u32>) -> Option<u32> {
    placed.video.map(|v| v.refresh_mhz).or(monitor_mhz)
}

fn choose(reading: Reading, placed: Option<Option<u32>>) -> Option<(Option<u32>, Source)> {
    match (reading, placed) {
        (Some(r), _) => Some((r, Source::Window)),
        (None, Some(p)) => Some((p, Source::Placed)),
        (None, None) => None,
    }
}

fn log_rate(rate: Option<u32>, reported: Option<u32>, source: Source) {
    let from = match source {
        Source::Window => "the window's monitor",
        Source::Placed => "the window has not reported its monitor yet; the monitor it was placed on",
    };
    match (rate, reported) {
        (Some(r), _) => info!("display: {from} refreshes at {} Hz", hz_text(r)),
        (None, Some(r)) => {
            info!("display: {from} reports {} Hz, outside the frame limiter's 10–1000 Hz: no refresh rate", hz_text(r))
        }
        (None, None) => info!("display: {from} reports no refresh rate"),
    }
}

fn ask(entity: Entity, backend: Option<Backend>, follow: &mut Follow) -> Reading {
    bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
        let window = windows.get_window(entity);
        let Some((window, current)) = window.and_then(|w| w.current_monitor().map(|m| (w, m))) else {
            follow.found = false;
            #[cfg(not(windows))]
            {
                follow.reading = None;
            }
            return None;
        };
        follow.found = true;
        #[cfg(windows)]
        {
            let _ = (backend, window);
            use winit::platform::windows::MonitorHandleExtWindows;
            let reader = follow.reader.get_or_insert_with(exact::Reader::start);
            reader.ask(current.hmonitor());
            reader.latest()
        }
        #[cfg(not(windows))]
        {
            let monitor = match backend {
                Some(Backend::X11) => window.available_monitors().find(|m| *m == current).unwrap_or(current),
                _ => current,
            };
            follow.reading = Some(monitor.refresh_rate_millihertz());
            follow.reading
        }
    })
}

pub(super) fn monitor_refresh_mhz(monitor: &winit::monitor::MonitorHandle) -> Option<u32> {
    #[cfg(windows)]
    {
        use winit::platform::windows::MonitorHandleExtWindows;
        exact::read(monitor.hmonitor())
    }
    #[cfg(not(windows))]
    {
        monitor.refresh_rate_millihertz()
    }
}

fn latest(follow: &Follow) -> Reading {
    #[cfg(windows)]
    {
        follow.reader.as_ref().and_then(exact::Reader::latest)
    }
    #[cfg(not(windows))]
    {
        follow.reading
    }
}
