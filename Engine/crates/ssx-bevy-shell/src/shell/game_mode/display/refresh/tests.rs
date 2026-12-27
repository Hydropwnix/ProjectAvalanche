use std::time::Duration;

use bevy::prelude::Entity;
use bevy::window::{MonitorSelection, WindowMode as BevyMode};
use ssx_assets::display::{VideoMode, WindowMode};

use super::{POLL, Resolved, Source, choose, due, placed_rate};

fn placed(effective: WindowMode, video: Option<VideoMode>) -> Resolved {
    Resolved {
        mode: BevyMode::BorderlessFullscreen(MonitorSelection::Primary),
        position: None,
        monitor: Some(Entity::PLACEHOLDER),
        effective,
        video,
        notes: Vec::new(),
    }
}

#[test]
fn the_window_is_asked_every_frame_until_it_has_a_monitor() {
    let at = |ms| Duration::from_millis(ms);
    assert!(due(false, false, None, at(0)));
    assert!(due(false, false, Some(at(10)), at(11)));
    assert!(!due(false, true, Some(at(10)), at(11)));
    assert!(!due(false, true, Some(at(10)), at(10) + POLL - at(1)));
    assert!(due(false, true, Some(at(10)), at(10) + POLL));
    assert!(due(true, true, Some(at(10)), at(11)));
    assert!(!due(false, true, Some(at(10)), at(9)));
}

#[test]
fn the_placements_rate_stands_in_until_the_window_reports() {
    assert_eq!(choose(None, None), None);
    assert_eq!(choose(None, Some(Some(60_000))), Some((Some(60_000), Source::Placed)));
    assert_eq!(choose(None, Some(None)), Some((None, Source::Placed)));
    assert_eq!(choose(Some(Some(143_856)), Some(Some(60_000))), Some((Some(143_856), Source::Window)));
    assert_eq!(choose(Some(None), Some(Some(60_000))), Some((None, Source::Window)));
}

#[test]
fn the_placements_rate_is_the_exclusive_modes_else_the_monitors() {
    let mode = VideoMode { width: 2560, height: 1080, refresh_mhz: 59_940 };
    assert_eq!(placed_rate(&placed(WindowMode::Exclusive, Some(mode)), Some(144_000)), Some(59_940));
    assert_eq!(placed_rate(&placed(WindowMode::Exclusive, None), Some(144_000)), Some(144_000));
    assert_eq!(placed_rate(&placed(WindowMode::Borderless, None), Some(60_000)), Some(60_000));
    assert_eq!(placed_rate(&placed(WindowMode::Windowed, None), None), None);
}
