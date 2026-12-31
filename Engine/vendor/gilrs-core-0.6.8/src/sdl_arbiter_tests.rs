// Project Avalanche patch T31: tests of `crate::sdl_arbiter` (every platform, without SDL or WGI).

use std::time::{Duration, Instant};

use super::*;

const DUALSENSE: Id = Id { vendor: 0x054c, product: 0x0ce6 };
const SWITCH_PRO: Id = Id { vendor: 0x057e, product: 0x2009 };
const JOY_CONS: [Id; 2] = [Id { vendor: 0x057e, product: 0x2006 }, Id { vendor: 0x057e, product: 0x2007 }];

fn controller(key: &'static str, id: Id) -> Controller<&'static str, &'static str> {
    Controller { key, id, controller: key }
}

/// The arbiter and a clock: `at` seconds after the start.
struct Case {
    arbiter: Arbiter<&'static str, &'static str>,
    start: Instant,
}

impl Case {
    fn new() -> Self {
        let listed = [[DUALSENSE, SWITCH_PRO], JOY_CONS].concat();
        Case { arbiter: Arbiter::new(listed), start: Instant::now() }
    }

    fn at(&self, seconds: f32) -> Instant {
        self.start + Duration::from_secs_f32(seconds)
    }

    fn lists(&mut self, seconds: f32, seen: &[Controller<&'static str, &'static str>]) -> Vec<Change<&'static str>> {
        self.arbiter.wgi_lists(self.at(seconds), seen)
    }

    fn looked(&mut self, began: f32) {
        self.arbiter.sdl_looked(self.at(began));
    }
}

#[test]
fn a_pad_sdl_reads_is_never_offered_by_wgi() {
    let mut case = Case::new();
    let seen = [controller("pad", DUALSENSE)];
    assert!(case.arbiter.is_listed(DUALSENSE));
    assert!(!case.arbiter.is_listed(Id { vendor: 0x045e, product: 0x028e }));
    assert_eq!(case.lists(0.0, &seen), []);
    assert_eq!(case.arbiter.sdl_opened(1, vec![DUALSENSE]), [""; 0]);
    for second in 1..20 {
        case.looked(second as f32);
        assert_eq!(case.lists(second as f32, &seen), []);
        assert!(!case.arbiter.offers(&"pad"));
    }
    // Switched off: SDL and WGI both lose it, in either order.
    let gone = case.at(20.0);
    case.arbiter.sdl_closed(gone, 1);
    assert_eq!(case.lists(20.0, &[]), []);
    // And back.
    assert_eq!(case.lists(30.0, &seen), []);
    assert_eq!(case.arbiter.sdl_opened(2, vec![DUALSENSE]), [""; 0]);
    case.looked(40.0);
    assert_eq!(case.lists(40.0, &seen), []);
}

#[test]
fn a_pad_sdl_cannot_open_is_wgis_after_the_grace() {
    let mut case = Case::new();
    let seen = [controller("pad", DUALSENSE)];
    assert_eq!(case.lists(10.0, &seen), []);
    // A look that began before the grace was over says nothing, however long it took.
    case.looked(11.9);
    assert_eq!(case.lists(15.0, &seen), []);
    case.looked(12.0);
    assert_eq!(case.lists(15.0, &seen), [Change::Connected("pad")]);
    assert!(case.arbiter.offers(&"pad"));
    // Once.
    case.looked(16.0);
    assert_eq!(case.lists(16.0, &seen), []);
    // WGI loses it: its own Disconnected.
    assert_eq!(case.lists(17.0, &[]), [Change::Disconnected("pad")]);
    assert_eq!(case.lists(18.0, &[]), []);
}

#[test]
fn a_look_of_before_the_controller_came_does_not_count() {
    let mut case = Case::new();
    case.looked(100.0);
    // The controller came after the look had begun: no time has passed for it, and none is negative.
    assert_eq!(case.lists(100.5, &[controller("pad", DUALSENSE)]), []);
}

#[test]
fn sdl_takes_a_pad_back_from_wgi() {
    let mut case = Case::new();
    let seen = [controller("pad", DUALSENSE), controller("other", SWITCH_PRO)];
    case.lists(0.0, &seen);
    case.looked(2.0);
    assert_eq!(case.lists(2.0, &seen), [Change::Connected("pad"), Change::Connected("other")]);
    // The program that held the DualSense for itself has ended.
    assert_eq!(case.arbiter.sdl_opened(7, vec![DUALSENSE]), ["pad"]);
    assert!(!case.arbiter.offers(&"pad"));
    assert!(case.arbiter.offers(&"other"));
    case.looked(5.0);
    assert_eq!(case.lists(5.0, &seen), []);
    // SDL loses it while WGI still lists it: SDL has its time again, then WGI offers it.
    let closed = case.at(6.0);
    case.arbiter.sdl_closed(closed, 7);
    case.looked(7.0);
    assert_eq!(case.lists(7.0, &seen), []);
    case.looked(8.0);
    assert_eq!(case.lists(8.0, &seen), [Change::Connected("pad")]);
}

#[test]
fn without_sdl_every_listed_controller_is_wgis_at_once() {
    let mut case = Case::new();
    let seen = [controller("pad", DUALSENSE), controller("other", SWITCH_PRO)];
    assert_eq!(case.lists(0.0, &seen), []);
    case.arbiter.sdl_opened(1, vec![DUALSENSE]);
    case.arbiter.sdl_ended();
    assert_eq!(case.lists(0.1, &seen), [Change::Connected("pad"), Change::Connected("other")]);
    // A late report of SDL's thread changes nothing.
    case.looked(1.0);
    assert_eq!(
        case.lists(1.0, &[controller("new", SWITCH_PRO), seen[0].clone()]),
        [Change::Disconnected("other"), Change::Connected("new")]
    );
}

#[test]
fn of_two_equal_pads_neither_is_read_twice() {
    let mut case = Case::new();
    let seen = [controller("one", DUALSENSE), controller("two", DUALSENSE)];
    case.lists(0.0, &seen);
    case.arbiter.sdl_opened(1, vec![DUALSENSE]);
    case.looked(5.0);
    assert_eq!(case.lists(5.0, &seen), []);
    case.arbiter.sdl_opened(2, vec![DUALSENSE]);
    // One goes: the other is still SDL's.
    let gone = case.at(6.0);
    case.arbiter.sdl_closed(gone, 1);
    case.looked(10.0);
    assert_eq!(case.lists(10.0, &seen[1..]), []);
    // An unknown number closes nothing.
    case.arbiter.sdl_closed(gone, 99);
    assert_eq!(case.lists(10.1, &seen[1..]), []);
}

#[test]
fn a_pair_of_joy_cons_covers_both_of_wgis() {
    let mut case = Case::new();
    let seen = [controller("left", JOY_CONS[0]), controller("right", JOY_CONS[1])];
    case.lists(0.0, &seen);
    // SDL opens the left one, then the right one makes them a pair: the single one closes, the pair opens.
    case.arbiter.sdl_opened(1, vec![JOY_CONS[0]]);
    let paired = case.at(1.0);
    case.arbiter.sdl_closed(paired, 1);
    case.arbiter.sdl_opened(2, JOY_CONS.to_vec());
    case.looked(9.0);
    assert_eq!(case.lists(9.0, &seen), []);
}
