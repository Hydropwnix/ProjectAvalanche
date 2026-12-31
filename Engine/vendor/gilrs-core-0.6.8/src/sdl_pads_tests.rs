// Project Avalanche patch T31: tests of `crate::sdl_pads` (every platform, without SDL).

use std::time::Duration;

use super::*;

#[test]
fn the_list_has_the_pads_that_change_their_report_and_no_others() {
    for pad in PADS {
        assert_eq!(PADS.iter().filter(|p| **p == pad).count(), 1, "{pad:04x?} twice");
        assert!(matches!(pad.vendor, SONY | NINTENDO | HORI | PDP), "{pad:04x?}");
    }
    // Xbox pads, Steam's virtual pad, a wired Switch pad, a third-party PlayStation pad and the unnamed stay WGI's.
    for (vendor, product) in
        [(0x045e, 0x028e), (0x045e, 0x0b13), (0x28de, 0x11ff), (HORI, 0x00c1), (HORI, 0x0055), (0, 0)]
    {
        assert!(!PADS.contains(&id(vendor, product)), "{vendor:04x}:{product:04x}");
    }
}

#[test]
fn an_excluded_pad_is_not_sdls_either() {
    assert_eq!(listed(&|_, _| false), PADS);
    assert_eq!(listed(&|_, _| true), []);
    // Steam's list while it reads a DualSense itself.
    let without = listed(&|vendor, product| (vendor, product) == (SONY, 0x0ce6));
    assert_eq!(without.len(), PADS.len() - 1);
    assert!(!without.contains(&id(SONY, 0x0ce6)));
}

#[test]
fn the_list_is_written_as_sdl_reads_one() {
    assert_eq!(device_list(&[]), "");
    assert_eq!(device_list(&[id(SONY, 0x0ce6)]), "0x054c/0x0ce6");
    assert_eq!(device_list(&[id(SONY, 0x0ce6), id(PDP, 0x018b)]), "0x054c/0x0ce6,0x0e6f/0x018b");
}

#[test]
fn a_hid_path_names_the_vendor_and_product() {
    let usb = r"\\?\hid#vid_054c&pid_0ce6&mi_03#8&2ca6a0b2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let bluetooth = r"\\?\HID#{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6#8&1&0#{4d1e55b2}";
    let low_energy = r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&02057e_pid&2009_rev&0001#9&1";
    assert_eq!(id_of_path(usb), Some(id(SONY, 0x0ce6)));
    assert_eq!(id_of_path(bluetooth), Some(id(SONY, 0x0ce6)));
    assert_eq!(id_of_path(low_energy), Some(id(NINTENDO, 0x2009)));
    // Not a path of Windows', cut short, without digits, other alphabets: no id and no panic.
    for path in [
        "",
        "nintendo_joycons_combined",
        "vid",
        "vid_",
        "vid_054",
        "vid_054c",
        "vid_054c&pid",
        "vid_054c&pid_0c",
        "vid_xyzw&pid_0ce6",
        "vid=054c&pid=0ce6",
        "pid_0ce6",
        "vidéé&pid_0ce6",
        "vid_054cé&pid_é",
        "ⅤⅠD_054c",
    ] {
        assert_eq!(id_of_path(path), None, "{path}");
    }
}

#[test]
fn wgis_twin_of_an_sdl_pad_is_found_by_every_id_it_may_have() {
    let usb = r"\\?\hid#vid_054c&pid_0ce6&mi_03#8&1#{4d1e55b2}";
    assert!(ids_of(SONY, 0x0ce6, Some(usb)).iter().all(|i| *i == id(SONY, 0x0ce6)));
    assert_eq!(ids_of(SONY, 0x0ce6, None), [id(SONY, 0x0ce6)]);
    // A Joy-Con that calls itself a Switch Pro on the bus.
    let kinvoca = r"\\?\hid#{00001124}_vid&0002057e_pid&2009#8&1";
    assert_eq!(ids_of(NINTENDO, 0x2006, Some(kinvoca)), [JOY_CON_LEFT, SWITCH_PRO]);
    let pair = ids_of(NINTENDO, 0x2008, Some("nintendo_joycons_combined"));
    for single in [JOY_CON_LEFT, JOY_CON_RIGHT, JOY_CON_GRIP] {
        assert!(pair.contains(&single), "{single:04x?}");
    }
}

#[test]
fn each_sdl_button_and_axis_has_its_own_code() {
    assert_eq!(button(0), Some(nec::BTN_SOUTH));
    assert_eq!(button(3), Some(nec::BTN_NORTH));
    assert_eq!(button(5), Some(nec::BTN_MODE));
    assert_eq!(button(14), Some(nec::BTN_DPAD_RIGHT));
    // The microphone's, the paddles, the touchpad's and what no gamepad has (SDL_GAMEPAD_BUTTON_INVALID as a byte).
    for unknown in 15..=u8::MAX {
        assert_eq!(button(unknown), None);
    }
    assert_eq!(axis(1), Some(nec::AXIS_LSTICKY));
    assert_eq!(axis(4), Some(nec::AXIS_LT2));
    for unknown in 6..=u8::MAX {
        assert_eq!(axis(unknown), None);
    }
    for (i, (_, code)) in BUTTONS.iter().enumerate() {
        assert!(BUTTONS[..i].iter().all(|(_, other)| other != code), "{code}");
    }
    for (i, (_, code)) in AXES.iter().enumerate() {
        assert!(AXES[..i].iter().all(|(_, other)| other != code), "{code}");
    }
}

#[test]
fn the_axes_have_sdls_ranges() {
    let range = |code| axis_info(code).map(|a| (a.min, a.max));
    assert_eq!(range(nec::AXIS_LSTICKX), Some((-32768, 32767)));
    assert_eq!(range(nec::AXIS_RSTICKY), Some((-32768, 32767)));
    assert_eq!(range(nec::AXIS_LT2), Some((0, 32767)));
    assert_eq!(range(nec::AXIS_RT2), Some((0, 32767)));
    assert_eq!(range(nec::AXIS_DPADX), None);
    assert_eq!(range(nec::BTN_SOUTH), None);
}

#[test]
fn the_battery_is_read_as_sdl_gives_it() {
    assert_eq!(power(1, 40), PowerInfo::Discharging(40));
    assert_eq!(power(3, 100), PowerInfo::Charging(100));
    assert_eq!(power(4, 100), PowerInfo::Charged);
    assert_eq!(power(2, -1), PowerInfo::Wired);
    // An error, not known, a state SDL does not have, a level that is none.
    for (state, percent) in [(-1, 50), (0, 50), (5, 50), (1, -1), (1, 101), (3, 256 + 40), (1, i32::MIN)] {
        assert_eq!(power(state, percent), PowerInfo::Unknown, "{state} {percent}");
    }
}

fn pad(instance: u32, key: &str, product: u16) -> Pad {
    Pad::new(instance, key.into(), "pad".into(), id(SONY, product), true)
}

#[test]
fn the_motors_get_the_newest_request_once() {
    let pad = pad(1, "a", 0x0ce6);
    assert!(pad.rumbles, "{}", pad.name);
    assert_eq!(pad.take_rumble(), None);
    pad.rumble(1, 2, Duration::from_millis(100));
    pad.rumble(19_625, 12_233, Duration::from_millis(100));
    assert_eq!(pad.take_rumble(), Some(Rumble { strong: 19_625, weak: 12_233, milliseconds: 100 }));
    assert_eq!(pad.take_rumble(), None);
    pad.rumble(0, 0, Duration::MAX);
    assert_eq!(pad.take_rumble().map(|r| r.milliseconds), Some(u32::MAX));
    pad.rumble(1, 1, Duration::ZERO);
    assert_eq!(pad.take_rumble().map(|r| r.milliseconds), Some(1));
    assert_eq!(pad.power(), PowerInfo::Unknown);
    pad.set_power(PowerInfo::Discharging(7));
    assert_eq!(pad.power(), PowerInfo::Discharging(7));
}

#[test]
fn a_gamepad_that_comes_back_keeps_its_number() {
    let first = pad(1, "aa-bb", 0x0ce6);
    // The list: a WGI controller, the gone gamepad.
    let list = [None, Some((&first, false))];
    assert_eq!(position(list, &pad(2, "aa-bb", 0x0ce6)), Some(1));
    assert_eq!(position(list, &pad(2, "cc-dd", 0x0ce6)), None);
    assert_eq!(position(list, &pad(2, "aa-bb", 0x0df2)), None);
    // Its events find it by the connection, connected or not.
    assert_eq!(position(list, &first), Some(1));
    // Clones that all give one serial number: a second connected gamepad gets an entry of its own.
    let connected = [Some((&first, true))];
    assert_eq!(position(connected, &pad(2, "aa-bb", 0x0ce6)), None);
}

#[test]
fn a_pads_serial_number_stays_out_of_the_log() {
    let shown = format!("{:?}", pad(3, "a0:ab:51:00:00:01", 0x0ce6));
    assert!(shown.contains("instance: 3") && shown.contains("name: \"pad\""), "{shown}");
    assert!(!shown.contains("a0:ab:51"), "{shown}");
}
