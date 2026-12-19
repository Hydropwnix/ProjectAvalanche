use ssx_assets::display::{DisplayList, DisplaySettings, WindowMode, hz_text};
use ssx_assets::port_options::{Fps, FrameLimit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Limit(FrameLimit),
    Custom,
}

pub fn choices() -> Vec<Choice> {
    FrameLimit::standard().map(Choice::Limit).chain([Choice::Custom]).collect()
}

pub fn expected_refresh(list: Option<&DisplayList>, display: &DisplaySettings) -> Result<Option<u32>, ()> {
    let list = list.ok_or(())?;
    if display.mode == WindowMode::Exclusive
        && list.backend.exclusive()
        && let Some(v) = display.video_mode
    {
        return Ok(Some(v.refresh_mhz));
    }
    Ok(list.find(display.monitor.as_deref()).and_then(|m| m.refresh_mhz))
}

pub fn choice_label(c: Choice, refresh: Result<Option<u32>, ()>, custom: Option<Fps>) -> String {
    match c {
        Choice::Limit(FrameLimit::Off) => "Off (as fast as VSync lets it)".into(),
        Choice::Limit(FrameLimit::RefreshRate) => match refresh {
            Ok(Some(mhz)) => format!("Refresh rate ({} Hz)", hz_text(mhz)),
            Ok(None) => "Refresh rate (not reported: no limit)".into(),
            Err(()) => "Refresh rate (the game's monitor)".into(),
        },
        Choice::Limit(FrameLimit::Fps(f)) => format!("{} fps", f.get()),
        Choice::Custom => match custom {
            Some(f) => format!("Custom ({} fps)", f.get()),
            None => "Custom".into(),
        },
    }
}

pub fn parse_custom(text: &str) -> Result<Fps, String> {
    let range = format!("a whole number from {} to {}", Fps::MIN, Fps::MAX);
    if text.is_empty() {
        return Err(format!("Type {range}."));
    }
    match text.parse::<FrameLimit>().ok().and_then(FrameLimit::cap) {
        Some(f) => Ok(f),
        None => Err(format!("{} is not {range} frames a second.", ssx_core::text::quoted_max(text, 8))),
    }
}

pub fn pace_note(vsync: bool, limit: FrameLimit) -> &'static str {
    match (vsync, limit) {
        (true, FrameLimit::Off) => "VSync on, no limit: a frame every refresh of the display, as fast as it refreshes.",
        (true, FrameLimit::RefreshRate) => {
            "VSync on with the refresh rate as the limit: each frame waits for the limit and then for the display's \
             refresh; the frames come less evenly than with the limit off, which gives the same rate."
        }
        (true, FrameLimit::Fps(_)) => {
            "VSync on with a limit: each frame waits for the limit and then for the display's refresh. Below the \
             refresh rate a limit saves power; one that does not divide the refresh rate (60 fps on 144 Hz) shows \
             its frames for an uneven number of refreshes. At or above the refresh rate a limit saves nothing, and \
             at the refresh rate itself the frames come less evenly than without it: leave it off then."
        }
        (false, FrameLimit::Off) => "VSync off, no limit: as many frames as the machine draws; the picture may tear.",
        (false, FrameLimit::RefreshRate) => {
            "VSync off with the refresh rate as the limit: about one frame a refresh without the display's wait (the \
             least delay at the display's rate); the picture may tear. It follows the monitor the window is on."
        }
        (false, FrameLimit::Fps(_)) => {
            "VSync off with a limit: the limit alone sets the pace, without the display's wait; the picture may \
             tear. It saves power and heat."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_assets::display::{Backend, MonitorInfo, VideoMode};

    fn monitor(name: &str, refresh_mhz: Option<u32>, primary: bool) -> MonitorInfo {
        MonitorInfo {
            name: Some(name.into()),
            position: (0, 0),
            size: (2560, 1440),
            scale_permille: 1000,
            refresh_mhz,
            primary,
            modes: vec![VideoMode { width: 1920, height: 1080, refresh_mhz: 59_940 }],
        }
    }

    #[test]
    fn the_custom_field_is_checked_as_typed() {
        for good in ["10", "75", "165", "180", "999", "1000"] {
            assert_eq!(parse_custom(good).map(Fps::get), Ok(good.parse().unwrap()), "{good}");
        }
        for bad in ["", "0", "9", "1001", "-60", "+60", "060", "60.5", "6e1", "abc", " 60", "NaN", "refresh", "off"] {
            let why = parse_custom(bad).unwrap_err();
            assert!(why.contains("from 10 to 1000"), "{bad}: {why}");
        }
        assert!(!parse_custom("\u{1b}[2J").unwrap_err().contains('\u{1b}'));
    }

    #[test]
    fn the_refresh_rate_entry_names_the_monitors_rate() {
        let list = DisplayList {
            backend: Backend::X11,
            monitors: vec![monitor("DP-1", Some(180_000), true), monitor("HDMI-1", None, false)],
        };
        let mut d = DisplaySettings::default();
        let label = |r| choice_label(Choice::Limit(FrameLimit::RefreshRate), r, None);
        assert_eq!(label(expected_refresh(Some(&list), &d)), "Refresh rate (180 Hz)");
        d.monitor = Some("HDMI-1".into());
        assert_eq!(label(expected_refresh(Some(&list), &d)), "Refresh rate (not reported: no limit)");
        d = d.with_mode(WindowMode::Exclusive);
        d.video_mode = Some(VideoMode { width: 1920, height: 1080, refresh_mhz: 59_940 });
        assert_eq!(label(expected_refresh(Some(&list), &d)), "Refresh rate (59.94 Hz)");
        assert_eq!(label(expected_refresh(None, &d)), "Refresh rate (the game's monitor)");
        assert_eq!(choice_label(Choice::Custom, Ok(None), Fps::new(165)), "Custom (165 fps)");
        assert_eq!(choice_label(Choice::Custom, Ok(None), None), "Custom");
        assert_eq!(choices().len(), 7);
    }
}
