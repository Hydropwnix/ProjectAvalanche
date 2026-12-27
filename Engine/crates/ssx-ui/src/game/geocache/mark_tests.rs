use ssx_assets::career::profile::DropState;
use ssx_assets::career::{CareerDb, DropType};
use ssx_ridernet_proto::geocache::{FriendsGeoCacheList, GeoCacheData, GetFriendsGeoCacheData};
use ssx_ridernet_proto::online::OnlineError;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{ConnectionState, Endpoint};

use super::globe_count_tests::Net;
use super::tests::{config, record};
use super::*;
use crate::game::fe::notify::{self, Data, Notification, Record};
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::loc::{Language, Localization};
use crate::game::ridernet::NoRiderNet;

const EXPLORE: u32 = 0x51;
const EXPLORE_2: u32 = 0x52;
const GE_DROP: u32 = 0x77;
const GE_DROP_2: u32 = 0x78;
const TRACK: &str = "alps0101";

fn front_end(values: &mut UiValues) -> FrontEnd {
    let event = |key, drop| {
        let mut e = crate::game::fe::globe::event_record(0, DropType::Explore, 0);
        (e.key, e.drop) = (key, drop);
        e
    };
    let ge_drop = |key| ssx_assets::career::data::Drop {
        key,
        track: TRACK.into(),
        track_key: track_key(TRACK),
        peak: String::new(),
        title: String::new(),
        selectable: true,
        difficulty: 0,
    };
    let mut fe = FrontEnd::without_data(CareerDb {
        events: vec![event(EXPLORE, GE_DROP), event(EXPLORE_2, GE_DROP_2)],
        drops: vec![ge_drop(GE_DROP), ge_drop(GE_DROP_2)],
        ..Default::default()
    });
    fe.hub_status = crate::game::signin::LOGGED_IN;
    fe.profile.drop_states.insert(crate::game::fe::menu::GROUND_TUTORIAL, DropState::Completed);
    values.set_int(crate::game::values::id::FLOW_RECEIVE_NOTIFICATIONS, 1);
    fe.construct(values, "notification");
    fe.notifications.request = 2;
    fe
}

fn placed(drop: u32, time: u32) -> Record {
    let head = Notification { kind: 0xF, ..Notification::default() };
    Record { data: Data::GeotagPlaced { drop, marked: false }, ..Record::keyed(head, time) }
}

fn tag(id: u64, drop: u32) -> GeoCacheData {
    let mut r = record(id, id + 100, 2, 0, [id as f32 * 200.0, 0.0, 0.0]);
    (r.group.track_key, r.group.drop_id) = (track_key(TRACK), drop);
    r
}

fn queued(fe: &FrontEnd) -> Vec<(u32, bool)> {
    let of = |r: &Record| match r.data {
        Data::GeotagPlaced { drop, marked } => (drop, marked),
        _ => (0, false),
    };
    fe.notifications.queued().iter().map(of).collect()
}

fn with_env(fe: &mut FrontEnd, values: &mut UiValues, g: &GeoCache, f: impl FnOnce(&mut FrontEnd, &mut FeEnv)) {
    let mut loc = Localization::empty(Language::English);
    let (mut nav, mut none, mut live) = (Vec::new(), NoRiderNet::default(), Default::default());
    let mut env = FeEnv {
        values,
        loc: &mut loc,
        nav_events: &mut nav,
        nav_idle: true,
        ridernet: &mut none,
        live_events: (&mut live, 0),
        geocache: g,
    };
    f(fe, &mut env);
}

fn update(fe: &mut FrontEnd, values: &mut UiValues, g: &GeoCache) {
    with_env(fe, values, g, notify::update);
}

fn execute(fe: &mut FrontEnd, values: &mut UiValues, g: &GeoCache) {
    with_env(fe, values, g, |fe, env| notify::action(fe, env, "A_NotificationExecute", &ActionParam::default()));
}

fn answered(g: &mut GeoCache, fe: &mut FrontEnd, net: &mut Net, values: &mut UiValues) {
    let mut profile = ssx_assets::career::Profile::new();
    g.ask_friends(&mut Parts { online: &mut net.online, values, profile: &mut profile, connected: true });
    let (mut loc, events) = (Localization::empty(Language::English), Default::default());
    glue::frame(g, Some(fe), net, values, &mut loc, 0.1, &events);
}

#[test]
fn a_placed_geotag_s_notice_waits_for_the_friends_answer() {
    let mut values = UiValues::new();
    let mut fe = front_end(&mut values);
    let mut net = Net { online: Scripted::new(), inner: NoRiderNet::default() };
    net.online.set_state(ConnectionState::Online);
    let mut g = GeoCache::new(15);
    g.config = Some(Config::accept(config(), 15).expect("kept"));
    g.dirty = false;
    for (drop, time) in [(EXPLORE, 1), (EXPLORE_2, 2), (EXPLORE, 3)] {
        notify::add(&mut fe, placed(drop, time));
    }
    update(&mut fe, &mut values, &g);
    assert!(fe.notifications.current.is_none(), "0x82459800 gives the byte 0");
    assert_eq!(queued(&fe), [(EXPLORE, false), (EXPLORE_2, false), (EXPLORE, false)], "kept (0x82459C60)");

    net.online.fail(GetFriendsGeoCacheData::PATH, OnlineError::TimedOut, 0);
    answered(&mut g, &mut fe, &mut net, &mut values);
    assert!(fe.log.iter().any(|l| l.contains("no friends' tags")), "{:#?}", fe.log);
    assert_eq!(queued(&fe), [(EXPLORE, false), (EXPLORE_2, false), (EXPLORE, false)], "an error: no mark (0x824436B0)");
    update(&mut fe, &mut values, &g);
    assert!(fe.notifications.current.is_none());

    let answer = FriendsGeoCacheList { records: vec![tag(31, GE_DROP)] };
    net.online.answer::<GetFriendsGeoCacheData>(&answer, 0).expect("scripted");
    answered(&mut g, &mut fe, &mut net, &mut values);
    assert_eq!(g.friends_on_drop(track_key(TRACK), GE_DROP), 1);
    assert_eq!(queued(&fe), [(EXPLORE, true), (EXPLORE_2, true), (EXPLORE, true)], "all set (0x82451B50)");
    assert!(fe.log.iter().any(|l| l.contains("set 3 placed geotag notices")), "{:#?}", fe.log);

    fe.notifications.request = 1;
    update(&mut fe, &mut values, &g);
    assert!(fe.notifications.current.is_none(), "request 1: type 0xF not asked (0x82459F10)");
    assert_eq!(queued(&fe), [(EXPLORE, true), (EXPLORE, true)], "the drop without a tag unlinked (0x82459E20)");
    fe.notifications.request = 2;
    update(&mut fe, &mut values, &g);
    let shown = fe.notifications.current.as_ref().map(|r| r.data.clone());
    assert_eq!(shown, Some(Data::GeotagPlaced { drop: EXPLORE, marked: true }));
    assert_eq!(queued(&fe), [(EXPLORE, true)], "the head shown and unlinked");
    execute(&mut fe, &mut values, &g);
    let screen =
        format!("{:?}", notify::Executed::Screen { screen: crate::game::fe::screens::id::EXPLORE_DROP, drop: EXPLORE });
    assert!(fe.log.iter().any(|l| l.contains("executed (type 0xf)") && l.ends_with(&screen)), "{:#?}", fe.log);

    update(&mut fe, &mut values, &g);
    assert!(fe.notifications.current.is_some() && fe.notifications.queued().is_empty());
    g.friends.clear();
    execute(&mut fe, &mut values, &g);
    assert!(fe.log.last().is_some_and(|l| l.contains("executed (type 0xf): Refused")), "{:#?}", fe.log);
    assert!(fe.notifications.current.is_none());
}
