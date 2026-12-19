use eframe::egui;
use ssx_assets::display::{Backend, DEFAULT_WINDOW, DisplayList, VideoMode, WindowMode};
use ssx_assets::port_options::{FrameLimit, PerfOverlay};

use super::frame_limit::{self, Choice};
use super::{choice_of, picked, select, switched};
use crate::app::Launcher;
use crate::ui::settings::table::{Button, Control, Group, Input, Key, Row, Table};
use crate::ui::widgets;

// PORT(choice): the Display section's words, the approved mockup's app.js `S.GAME.Display` (its lead, the groups
// "Window" and "Frame rate", the rows' names and lines, the modes "Window", "Borderless" and "Fullscreen" for exclusive
// fullscreen), with the launcher's rows the mockup does not show: Resolution (exclusive fullscreen's mode), Monitors
// (the list and "Find monitors again"), Custom limit and Performance overlay. The console had no launcher.
const LEAD: &str = "The game's window. Changes apply the next time the game starts.";

fn mode_label(m: WindowMode) -> &'static str {
    match m {
        WindowMode::Windowed => "Window",
        WindowMode::Borderless => "Borderless",
        WindowMode::Exclusive => "Fullscreen",
    }
}

fn video_label(v: &VideoMode) -> String {
    format!("{} × {} at {} Hz", v.width, v.height, v.hz())
}

fn no_exclusive(backend: Backend) -> String {
    format!(
        "Fullscreen (exclusive) is not available on {}: the game starts as borderless fullscreen, at the desktop's \
         resolution.",
        backend.name()
    )
}

fn perf_overlay_label(p: PerfOverlay) -> &'static str {
    match p {
        PerfOverlay::Off => "Off",
        PerfOverlay::Fps => "FPS",
        PerfOverlay::FrameTime => "FPS and frame time",
        PerfOverlay::Detailed => "Detailed",
    }
}

// PORT(choice): seven 16:9 window sizes from 3840 x 2160 down to 960 x 540, plus 1024 x 768, as the Display page before
// the redesign offered them; a PC window. The console drew to the TV.
const WINDOW_SIZES: [(u32, u32); 7] =
    [(3840, 2160), (2560, 1440), (1920, 1080), (1600, 900), (1280, 720), (1024, 768), (960, 540)];

// PORT(choice): six render heights, 2160 to 540 lines, as the Display page before the redesign offered them. The
// console's renderer had its own fixed size.
const RENDER_HEIGHTS: [u32; 6] = [2160, 1440, 1080, 900, 720, 540];

fn window_sizes(kept: Option<(u32, u32)>) -> Vec<Option<(u32, u32)>> {
    let mut all: Vec<_> = std::iter::once(None).chain(WINDOW_SIZES.into_iter().map(Some)).collect();
    if let Some(size) = kept.filter(|s| !WINDOW_SIZES.contains(s)) {
        all.push(Some(size));
    }
    all
}

fn window_size_label(size: &Option<(u32, u32)>) -> String {
    match *size {
        None => format!("The game's ({} × {})", DEFAULT_WINDOW.0, DEFAULT_WINDOW.1),
        Some((w, h)) if WINDOW_SIZES.contains(&(w, h)) => format!("{w} × {h}"),
        Some((w, h)) => format!("{w} × {h} (as you left it)"),
    }
}

fn render_heights(kept: Option<u32>) -> Vec<Option<u32>> {
    let mut all: Vec<_> = std::iter::once(None).chain(RENDER_HEIGHTS.into_iter().map(Some)).collect();
    if let Some(h) = kept.filter(|h| !RENDER_HEIGHTS.contains(h)) {
        all.push(Some(h));
    }
    all
}

fn render_height_label(height: &Option<u32>) -> String {
    match *height {
        None => "The window's".to_string(),
        Some(h) if RENDER_HEIGHTS.contains(&h) => format!("{h}p"),
        Some(h) => format!("{h}p (as you left it)"),
    }
}

fn monitors(list: Option<&DisplayList>, chosen: Option<&str>) -> Vec<Option<String>> {
    let mut all = vec![None];
    all.extend(list.map(|l| l.monitors.as_slice()).unwrap_or_default().iter().filter_map(|m| m.name.clone()).map(Some));
    if let Some(name) = chosen.filter(|n| !all.iter().any(|m| m.as_deref() == Some(*n))) {
        all.push(Some(name.to_owned()));
    }
    all
}

fn monitor_label(list: Option<&DisplayList>, monitor: &Option<String>) -> String {
    match monitor.as_deref() {
        None => match list.and_then(|l| l.find(None)) {
            Some(m) => format!("Primary monitor ({} × {})", m.size.0, m.size.1),
            None => "Primary monitor".to_string(),
        },
        Some(name) => match list.and_then(|l| l.monitors.iter().find(|m| m.name.as_deref() == Some(name))) {
            Some(m) => widgets::shown(&m.label()),
            None => format!("{} (not connected)", widgets::shown(name)),
        },
    }
}

impl Launcher {
    fn display_list(&self) -> Option<DisplayList> {
        self.displays.list.as_ref().and_then(|l| l.as_ref().ok()).cloned()
    }

    fn limit_custom(&self) -> bool {
        self.redesign.limit_custom || self.settings.frame_limit.is_custom()
    }

    pub(super) fn display_table(&mut self, ctx: &egui::Context) -> Table {
        self.displays.ask(ctx, false);
        let list = self.display_list();
        let exclusive = list.as_ref().is_none_or(|l| l.backend.exclusive());
        let s = &self.settings.display;
        let modes: Vec<WindowMode> =
            WindowMode::ALL.into_iter().filter(|m| *m != WindowMode::Exclusive || exclusive).collect();
        let mode_desc = match list.as_ref().filter(|_| !exclusive) {
            Some(l) => no_exclusive(l.backend),
            None => "How the game's window sits on the screen".to_owned(),
        };
        let mode = Row::new(Key::Mode, "Mode", mode_desc, choice_of(&modes, &s.mode, |m| mode_label(*m).to_owned()))
            .words("fullscreen borderless windowed");
        let all = monitors(list.as_ref(), s.monitor.as_deref());
        let monitor = Row::new(
            Key::Monitor,
            "Monitor",
            "Where the game opens",
            select(
                all.iter().map(|m| monitor_label(list.as_ref(), m)).collect(),
                all.iter().position(|m| *m == s.monitor),
            ),
        );
        let exclusive_chosen = s.fullscreen == WindowMode::Exclusive && exclusive;
        let found = list.as_ref().and_then(|l| l.find(s.monitor.as_deref()));
        let videos: Vec<Option<VideoMode>> = std::iter::once(None)
            .chain(found.map(|m| m.modes.as_slice()).unwrap_or_default().iter().copied().map(Some))
            .collect();
        let video_name = |v: &Option<VideoMode>| match v {
            None => "The monitor's current mode".to_string(),
            Some(v) if found.is_some_and(|m| m.modes.contains(v)) => video_label(v),
            Some(v) => format!("{} (not listed: the current one)", video_label(v)),
        };
        let mut video_all = videos.clone();
        if let Some(v) = s.video_mode.filter(|v| !videos.contains(&Some(*v))) {
            video_all.push(Some(v));
        }
        let video = Row::new(
            Key::Resolution,
            "Resolution",
            "The monitor's mode in Fullscreen",
            select(video_all.iter().map(video_name).collect(), video_all.iter().position(|v| *v == s.video_mode)),
        )
        .words("refresh rate hz exclusive")
        .enabled(exclusive_chosen);
        let sizes = window_sizes(s.window);
        let size = Row::new(
            Key::WindowSize,
            "Window size",
            "The size of the window in Window mode",
            select(sizes.iter().map(window_size_label).collect(), sizes.iter().position(|v| *v == s.window)),
        )
        .words("resolution");
        let heights = render_heights(s.render_height);
        let render = Row::new(
            Key::RenderResolution,
            "Render resolution",
            "Drawn at the window's size, or a fixed one",
            select(
                heights.iter().map(render_height_label).collect(),
                heights.iter().position(|v| *v == s.render_height),
            ),
        )
        .words("resolution");
        let listed = match (&self.displays.list, self.displays.asking()) {
            (_, true) => "Asking the game for the monitors\u{2026}".to_owned(),
            (Some(Err(e)), false) => format!("Not listed: {} (the game uses the primary one)", widgets::shown(e)),
            (Some(Ok(l)), false) => format!("{} monitor(s) on {}", l.monitors.len(), l.backend.name()),
            (None, false) => "As the game lists them".to_owned(),
        };
        let find = Row::new(
            Key::FindMonitors,
            "Monitors",
            listed,
            Control::Buttons(vec![Button::new("Find monitors again").enabled(!self.displays.asking())]),
        );
        let window = Group::new("Window", vec![mode, monitor, video, size, render, find]);
        Table::new(LEAD, vec![window, self.frame_rate_group(list.as_ref())]).notice(
            (!self.settings.display_notes.is_empty())
                .then(|| self.settings.display_notes.iter().map(|n| widgets::shown(n)).collect::<Vec<_>>().join(" ")),
        )
    }

    // PORT(choice): the frame limit is a choice among off, the refresh rate, 30/60/120/144 and a custom whole value (10
    // to 1000) in a stepper under it, its typed value checked when the field is left (a value refused leaves the limit
    // as it was and says why); the custom value is kept beside the choice (`frame_limit_custom`). The console had no
    // frame limit.
    fn frame_rate_group(&self, list: Option<&DisplayList>) -> Group {
        let s = &self.settings;
        let refresh = frame_limit::expected_refresh(list, &s.display);
        let vsync = Row::new(
            Key::VSync,
            "VSync",
            "Waits for the screen: no tearing, a little more input delay",
            Control::Switch(s.vsync),
        )
        .words("tearing fps frame rate");
        let all = frame_limit::choices();
        let now = if self.limit_custom() { Choice::Custom } else { Choice::Limit(s.frame_limit) };
        let labels = all.iter().map(|c| frame_limit::choice_label(*c, refresh, s.frame_limit_custom)).collect();
        let limit = Row::new(
            Key::FrameLimit,
            "Frame limit",
            "The most frames a second the game draws",
            select(labels, all.iter().position(|c| *c == now)),
        )
        .words("fps cap frame rate");
        let mut rows = vec![vsync, limit];
        if now == Choice::Custom {
            let refused = self.redesign.settings.refused.as_ref().filter(|(k, _)| *k == Key::CustomLimit);
            let desc = match refused {
                Some((_, why)) => why.clone(),
                None => frame_limit::pace_note(s.vsync, s.frame_limit).to_owned(),
            };
            let value =
                s.frame_limit_custom.map_or(i64::from(ssx_assets::port_options::Fps::MIN), |f| i64::from(f.get()));
            let (min, max) =
                (i64::from(ssx_assets::port_options::Fps::MIN), i64::from(ssx_assets::port_options::Fps::MAX));
            rows.push(
                Row::new(Key::CustomLimit, "Custom limit", desc, Control::Stepper { value, min, max }).words("fps"),
            );
        }
        let overlay = Row::new(
            Key::PerfOverlay,
            "Performance overlay",
            "Frames a second and frame times in a corner of the game; the Home key steps through them",
            choice_of(&PerfOverlay::ALL, &s.perf_overlay, |p| perf_overlay_label(*p).to_owned()),
        )
        .words("fps counter frame time");
        rows.push(overlay);
        Group::new("Frame rate", rows)
    }
}

impl Launcher {
    pub(super) fn apply_display(&mut self, ctx: &egui::Context, key: Key, input: &Input) -> bool {
        let list = self.display_list();
        let exclusive = list.as_ref().is_none_or(|l| l.backend.exclusive());
        let s = &mut self.settings;
        match key {
            Key::Mode => {
                let modes: Vec<WindowMode> =
                    WindowMode::ALL.into_iter().filter(|m| *m != WindowMode::Exclusive || exclusive).collect();
                if let Some(m) = picked(input, &modes) {
                    s.display = s.display.with_mode(m);
                }
            }
            Key::Monitor => {
                if let Some(m) = picked(input, &monitors(list.as_ref(), s.display.monitor.as_deref())) {
                    s.display.monitor = m;
                }
            }
            Key::Resolution => {
                let found = list.as_ref().and_then(|l| l.find(s.display.monitor.as_deref()));
                let mut all: Vec<Option<VideoMode>> = std::iter::once(None)
                    .chain(found.map(|m| m.modes.as_slice()).unwrap_or_default().iter().copied().map(Some))
                    .collect();
                if let Some(v) = s.display.video_mode.filter(|v| !all.contains(&Some(*v))) {
                    all.push(Some(v));
                }
                if let Some(v) = picked(input, &all) {
                    s.display.video_mode = v;
                }
            }
            Key::WindowSize => {
                if let Some(v) = picked(input, &window_sizes(s.display.window)) {
                    s.display.window = v;
                }
            }
            Key::RenderResolution => {
                if let Some(v) = picked(input, &render_heights(s.display.render_height)) {
                    s.display.render_height = v;
                }
            }
            Key::FindMonitors => self.displays.ask(ctx, true),
            Key::VSync => s.vsync = switched(input).unwrap_or(s.vsync),
            Key::FrameLimit => match picked(input, &frame_limit::choices()) {
                Some(Choice::Limit(l)) => {
                    s.frame_limit = l;
                    self.redesign.limit_custom = false;
                }
                Some(Choice::Custom) => {
                    if let Some(f) = s.frame_limit_custom {
                        s.frame_limit = FrameLimit::Fps(f);
                    }
                    self.redesign.limit_custom = true;
                }
                None => {}
            },
            Key::CustomLimit => {
                let typed = match input {
                    Input::Step(v) => v.to_string(),
                    Input::Text(t) => t.clone(),
                    _ => return true,
                };
                match frame_limit::parse_custom(&typed) {
                    Ok(f) => {
                        s.frame_limit = FrameLimit::Fps(f);
                        s.frame_limit_custom = Some(f);
                        self.redesign.settings.refused = None;
                    }
                    Err(why) => {
                        let refresh = frame_limit::expected_refresh(list.as_ref(), &s.display);
                        let stays = frame_limit::choice_label(Choice::Limit(s.frame_limit), refresh, None);
                        self.redesign.settings.refused = Some((key, format!("{why} The frame limit stays {stays}.")));
                    }
                }
            }
            Key::PerfOverlay => s.perf_overlay = picked(input, &PerfOverlay::ALL).unwrap_or(s.perf_overlay),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_size_or_height_stays_choosable() {
        assert_eq!(window_sizes(None).len(), 1 + WINDOW_SIZES.len());
        assert_eq!(window_sizes(Some((1920, 1080))).len(), 1 + WINDOW_SIZES.len());
        let kept = window_sizes(Some((1234, 777)));
        assert_eq!(kept.last(), Some(&Some((1234, 777))));
        assert_eq!(window_size_label(&Some((1234, 777))), "1234 × 777 (as you left it)");
        assert_eq!(window_size_label(&None), "The game's (1600 × 900)");
        assert_eq!(render_heights(Some(1000)).last(), Some(&Some(1000)));
        assert_eq!(render_height_label(&None), "The window's");
        assert_eq!(monitors(None, Some("DP-9")), [None, Some("DP-9".to_owned())]);
        assert_eq!(monitor_label(None, &Some("DP-9".to_owned())), "DP-9 (not connected)");
        assert_eq!(monitor_label(None, &None), "Primary monitor");
    }
}
