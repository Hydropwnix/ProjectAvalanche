use ssx_ridernet_proto::liveevents::{
    EventData, GetPresentationInformation, Presentation, PublicEvents, QueryPublicEvents, ScoreId,
};
use ssx_ridernet_proto::online::OnlineError;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{DropKey, Endpoint};

use super::super::LiveEvents;
use super::super::cache::EventCache;
use super::super::cache::presentation::{Images, MAX_PRESENTATIONS, Presentations};
use super::super::enter::request;
use super::hostile::{known, tick};
use super::manager::record;

fn asks(online: &Scripted) -> usize {
    online.sent().iter().filter(|s| s.path == GetPresentationInformation::PATH).count()
}

fn answer(id: &str) -> Presentation {
    Presentation { id: id.into(), icon: format!("{id}_icon"), billboard: format!("{id}_bb") }
}

#[test]
fn a_presentation_is_asked_until_it_is_mapped() {
    let mut online = Scripted::new();
    let mut p = Presentations::default();
    online.answer::<GetPresentationInformation>(&answer("default"), 0).expect("scripted");
    p.ask(&mut online, "default");
    let asked = online.sent_request::<GetPresentationInformation>(0).expect("asked").expect("read");
    assert_eq!(asked.id, "default");
    p.ask(&mut online, "default");
    assert_eq!(asks(&online), 1, "under way: not asked again");
    p.ask(&mut online, "other");
    assert_eq!(asks(&online), 2, "another id is asked beside it");
    assert!(p.poll(&mut online, std::iter::empty()));
    let images = p.get("default").expect("mapped");
    assert_eq!((images.icon.as_str(), images.billboard.as_str()), ("default_icon", "default_bb"));
    p.ask(&mut online, "default");
    assert_eq!(asks(&online), 2, "mapped: not asked again");
}

#[test]
fn every_event_of_a_list_waits_for_the_one_request_under_way() {
    for (what, polls) in [("the same frame", 1), ("frames later", 5)] {
        let (mut online, mut cache, mut messages) = (Scripted::new(), EventCache::default(), Vec::new());
        let mut drops = known();
        let named = |i| EventData { presentation: "default".into(), ..record(i, i, ScoreId::Time, 0, 0, u32::MAX) };
        let list = PublicEvents { events: (1..=153).map(named).collect() };
        online.answer::<GetPresentationInformation>(&answer("default"), polls).expect("scripted");
        online.answer::<QueryPublicEvents>(&list, 0).expect("scripted");
        cache.presentations.ask(&mut online, "default");
        cache.want((1..=153).map(DropKey));
        let mut mapped_with_the_list = None;
        for _ in 0..8 {
            tick(&mut cache, &mut online, &mut drops, &mut messages, 1_000_000, 0.016);
            if !cache.entries.is_empty() && mapped_with_the_list.is_none() {
                mapped_with_the_list = Some(cache.presentations.get("default").is_some());
            }
        }
        assert_eq!(cache.entries.len(), 153, "{what}");
        assert_eq!(mapped_with_the_list, Some(polls == 1), "{what}: the case the test names");
        assert_eq!(asks(&online), 1, "{what}");
        assert!(cache.presentations.get("default").is_some(), "{what}");
        assert!(cache.presentations.notes.is_empty(), "{what}: {:?}", cache.presentations.notes);
    }
}

#[test]
fn an_error_ends_the_wait() {
    let mut online = Scripted::new();
    let mut p = Presentations::default();
    online.fail(GetPresentationInformation::PATH, OnlineError::TimedOut, 0);
    p.ask(&mut online, "default");
    p.ask(&mut online, "default");
    assert!(!p.poll(&mut online, std::iter::empty()));
    online.answer::<GetPresentationInformation>(&answer("default"), 0).expect("scripted");
    p.ask(&mut online, "default");
    assert_eq!(asks(&online), 2);
    assert!(p.poll(&mut online, std::iter::empty()) && p.get("default").is_some());
}

#[test]
fn a_presentation_without_pictures_is_mapped() {
    let mut online = Scripted::new();
    let mut p = Presentations::default();
    let none = Presentation { id: "default".into(), icon: String::new(), billboard: String::new() };
    online.answer::<GetPresentationInformation>(&none, 0).expect("scripted");
    p.ask(&mut online, "default");
    assert!(p.poll(&mut online, std::iter::empty()));
    assert_eq!(p.get("default"), Some(&Images::default()));
    p.ask(&mut online, "default");
    assert!(online.sent_request::<GetPresentationInformation>(1).is_none(), "mapped: not asked again");
    assert!(p.notes.is_empty(), "{:?}", p.notes);
}

#[test]
fn the_cache_s_reset_empties_the_records() {
    let mut online = Scripted::new();
    let mut cache = super::super::cache::EventCache::default();
    online.answer::<GetPresentationInformation>(&answer("default"), 0).expect("scripted");
    cache.presentations.ask(&mut online, "default");
    assert!(cache.presentations.poll(&mut online, std::iter::empty()));
    let mut records = super::super::drops::Records::explore([1]);
    cache.reset(&mut records);
    assert!(cache.presentations.get("default").is_none());
    cache.presentations.ask(&mut online, "default");
    assert!(online.sent_request::<GetPresentationInformation>(1).is_some(), "asked again after the reset");
}

#[test]
fn a_request_from_before_the_reset_holds_back_no_new_one() {
    let mut online = Scripted::new();
    let mut p = Presentations::default();
    online.fail(GetPresentationInformation::PATH, OnlineError::TimedOut, 3);
    p.ask(&mut online, "default");
    p.clear_records();
    online.answer::<GetPresentationInformation>(&answer("default"), 0).expect("scripted");
    p.ask(&mut online, "default");
    p.ask(&mut online, "default");
    assert_eq!(asks(&online), 2, "one of the new sign-in's own");
    assert!(p.poll(&mut online, std::iter::empty()));
    for _ in 0..4 {
        assert!(!p.poll(&mut online, std::iter::empty()));
    }
    assert!(p.get("default").is_some(), "the old one's error takes nothing away");
}

#[test]
fn an_error_or_another_id_maps_nothing() {
    let mut online = Scripted::new();
    let mut p = Presentations::default();
    online.fail(GetPresentationInformation::PATH, OnlineError::TimedOut, 0);
    p.ask(&mut online, "a");
    assert!(!p.poll(&mut online, std::iter::empty()));
    online.answer::<GetPresentationInformation>(&answer("b"), 0).expect("scripted");
    p.ask(&mut online, "a");
    assert!(!p.poll(&mut online, std::iter::empty()));
    assert!(p.get("a").is_none() && p.get("b").is_none());
    assert_eq!(p.notes.len(), 2);
}

#[test]
fn a_full_map_keeps_the_named_ids() {
    let mut online = Scripted::new();
    let mut p = Presentations::default();
    let ids: Vec<String> = (0..MAX_PRESENTATIONS).map(|i| format!("id{i}")).collect();
    for id in &ids {
        online.answer::<GetPresentationInformation>(&answer(id), 0).expect("scripted");
        p.ask(&mut online, id);
    }
    assert!(p.poll(&mut online, std::iter::empty()));
    online.answer::<GetPresentationInformation>(&answer("new"), 0).expect("scripted");
    p.ask(&mut online, "new");
    assert!(!p.poll(&mut online, ids.iter().map(String::as_str)), "every id named: not kept");
    assert!(p.get("new").is_none());
    online.answer::<GetPresentationInformation>(&answer("new"), 0).expect("scripted");
    p.ask(&mut online, "new");
    assert!(p.poll(&mut online, ids[..10].iter().map(String::as_str)));
    assert!(p.get("new").is_some() && p.get("id3").is_some() && p.get("id10").is_none());
}

#[test]
fn the_level_s_answers_follow_the_manager() {
    let mut m = LiveEvents::default();
    assert_eq!(m.enter(), request::FAILED);
    assert_eq!(m.request_state(), request::FAILED);
    m.shown = true;
    assert_eq!(m.enter(), request::READY);
    assert!(m.in_event_level);
    assert_eq!(m.request_state(), request::READY);
    assert!(!m.spawn_ready());
}

#[test]
fn the_commit_polls_the_manager_s_request_state_in_game_mode_3() {
    use crate::game::fe::{FeEnv, FrontEnd, flow};
    use crate::game::liveevents::front::Call;
    for (answers, committed) in [(&[0][..], true), (&[1, 1, 0], true), (&[1, 2], false), (&[2], false)] {
        let events =
            vec![crate::game::liveevents::drops::record(0x1234, 0x1234, ssx_assets::career::DropType::Custom, 2, 2)];
        let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb { events, ..Default::default() });
        fe.game_mode = 3;
        let mut values = crate::game::values::UiValues::new();
        let mut loc = crate::game::loc::Localization::empty(crate::game::loc::Language::English);
        let (mut nav, mut cache) = (Vec::new(), Default::default());
        let ridernet = &mut crate::game::ridernet::NoRiderNet::default();
        let geocache = crate::game::geocache::GeoCache::new(0);
        let mut env = FeEnv {
            values: &mut values,
            loc: &mut loc,
            nav_events: &mut nav,
            nav_idle: true,
            ridernet: &mut *ridernet,
            live_events: (&mut cache, 0),
            geocache: &geocache,
        };
        flow::launch(&mut fe, &mut env, 0x1234, true);
        fe.launch = None;
        flow::loading_screen_loaded(&mut fe);
        for _ in 0..8 {
            fe.geocache_calls.clear();
            flow::load_latches(&mut fe, &mut env);
            if fe.load_latches.commit_due {
                break;
            }
        }
        assert!(fe.load_latches.commit_due, "{answers:?}: the commit due");
        let latched = Call::Post(crate::game::liveevents::disconnect::FeNotification::LoadLatched, true);
        assert_eq!(fe.live_calls, [latched, Call::Enter]);
        for &state in answers {
            fe.live_request = state;
            flow::load_latches(&mut fe, &mut env);
            if state == 1 {
                assert!(fe.load_latches.commit_due && fe.launch.is_none(), "{answers:?}: 1 waits");
            }
        }
        assert_eq!(fe.launch.is_some(), committed, "{answers:?}");
        assert!(!fe.load_latches.commit_due, "{answers:?}: the wait ended");
    }
}
