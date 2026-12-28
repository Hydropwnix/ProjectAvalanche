use super::Place::{Busy, Menu, Run, Server};
use super::Service::{Connected, Connecting, Off};
use super::*;

fn event(id: u32) -> EventId {
    EventId::new(id).unwrap()
}

fn code() -> LinkCode {
    LinkCode::read("0123456789abcdef").unwrap()
}

#[test]
fn a_link_leads_to_the_events_screen() {
    let mut e = Entry::default();
    assert!(e.idle() && e.update(1.0, Menu, Connected).is_none());
    assert!(e.want(Wanted::Link(code())));
    assert_eq!(e.update(1000.0, Busy, Off), None, "the boot does not count");
    assert_eq!(e.update(5.0, Menu, Connecting), None);
    assert_eq!(e.update(0.1, Menu, Connected), Some(Step::Open(code())));
    assert_eq!(e.update(0.1, Menu, Connected), None, "asked once");
    assert_eq!(e.opened(Ok(event(7))), None);
    assert_eq!(e.update(0.1, Busy, Connected), None);
    assert_eq!(e.update(0.1, Menu, Connected), Some(Step::Go(event(7))));
    assert!(e.idle());
}

#[test]
fn a_refusal_is_said() {
    for why in [Refused::Over, Refused::Friends(Network::Friends), Refused::Failed] {
        let mut e = Entry::default();
        e.want(Wanted::Link(code()));
        assert!(matches!(e.update(0.1, Menu, Connected), Some(Step::Open(_))));
        assert_eq!(e.opened(Err(why)), Some(Step::Say(why)));
        assert!(e.idle() && e.opened(Ok(event(1))).is_none() && e.idle(), "a late answer opens nothing");
    }
    let mut e = Entry::default();
    e.want(Wanted::Link(code()));
    assert_eq!(e.update(SERVICE_WAIT_S - 1.0, Menu, Off), None);
    assert_eq!(e.update(2.0, Menu, Off), Some(Step::Say(Refused::Offline)));
    assert!(e.idle());
}

#[test]
fn a_run_and_a_server_are_left_only_on_a_yes() {
    for place in [Run, Server] {
        let mut e = Entry::default();
        e.want(Wanted::Event(event(7)));
        assert_eq!(e.update(0.1, place, Connected), Some(Step::Ask(place, event(7))));
        assert_eq!(e.update(60.0, place, Connected), None, "asked once");
        assert!(!e.want(Wanted::Event(event(8))), "not while asking");
        assert_eq!(e.answered(false), None);
        assert!(e.idle());

        e.want(Wanted::Event(event(7)));
        e.update(0.1, place, Connected);
        assert_eq!(e.answered(true), Some(Step::Leave(place)));
        assert_eq!(e.answered(true), None);
        assert_eq!(e.update(0.1, place, Connected), None);
        assert_eq!(e.update(9.0, Busy, Connected), None);
        assert_eq!(e.update(0.1, Menu, Connected), Some(Step::Go(event(7))));
        assert!(e.idle());
    }
}

#[test]
fn a_leave_that_does_not_end_is_given_up() {
    let mut e = Entry::default();
    e.want(Wanted::Event(event(7)));
    e.update(0.1, Run, Connected);
    e.answered(true);
    assert_eq!(e.update(LEAVE_WAIT_S, Busy, Connected), None);
    assert!(e.idle() && e.update(0.1, Menu, Connected).is_none());

    e.want(Wanted::Event(event(7)));
    e.update(0.1, Run, Connected);
    e.answered(true);
    assert_eq!(e.update(0.1, Menu, Connecting), None);
    assert_eq!(e.update(0.1, Menu, Connected), Some(Step::Go(event(7))));
}

#[test]
fn a_newer_link_takes_the_place_of_a_waiting_one() {
    let mut e = Entry::default();
    e.want(Wanted::Link(code()));
    e.update(0.1, Menu, Connected);
    assert!(e.want(Wanted::Event(event(9))));
    assert_eq!(e.opened(Ok(event(7))), None);
    assert_eq!(e.update(0.1, Menu, Connected), Some(Step::Go(event(9))));
}
