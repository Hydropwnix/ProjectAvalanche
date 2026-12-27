use ssx_ridernet_proto::association::{
    AddUsersToList, FriendList, FriendLists, GetListForUser, GetLists, ListMember, ListMembers, ListUpdate,
    ListUpdateType, MemberUpdate, UpdateListMembersResponse,
};
use ssx_ridernet_proto::notifications::Notification;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::useridentification::{LookupUsers, UserDataResponse};
use ssx_ridernet_proto::{AccountName, Endpoint, EntityId, Online};

use super::*;
use crate::game::loc::Language;
use crate::game::notifications::Notifications;
use crate::game::ridernet::{Link, NoRiderNet, RiderNet, Session, SignInFailure};
use crate::game::values::UiValues;

mod challenges;

const PAGE_VIEW_MODEL: &str = "activityfeedfriends";
const HOME_VIEW_MODEL: &str = "activityfeedhome";

struct Fake {
    net: Scripted,
    link: Link,
    table: Notifications,
}

impl RiderNet for Fake {
    fn online(&mut self) -> &mut dyn Online {
        &mut self.net
    }
    fn entered(&mut self) -> Session {
        Session::SignedIn { name: "ann".into() }
    }
    fn can_sign_in(&self) -> bool {
        true
    }
    fn begin_sign_in(&mut self) -> Result<(), SignInFailure> {
        Ok(())
    }
    fn poll_sign_in(&mut self) -> Option<Result<Session, SignInFailure>> {
        None
    }
    fn cancel_sign_in(&mut self) {}
    fn link(&self) -> Link {
        self.link
    }
    fn connect(&mut self) {}
    fn frame(&mut self) {}
    fn notifications(&self) -> &Notifications {
        &self.table
    }
}

struct Screen {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    nav: Vec<String>,
    events: crate::game::liveevents::cache::EventCache,
    now: u32,
}

impl Screen {
    fn new() -> Self {
        let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
        fe.ava.hub.on = true;
        fe.pads.active = Some(0);
        let mut loc = Localization::empty(Language::English);
        for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
            loc.add_port_string(&key, &text).expect("a port string");
        }
        let mut values = UiValues::new();
        values.set_int(crate::game::fe::pads::USER_CONTROLLER_ID, 0);
        values.set_int(0x22F, 2);
        Screen { fe, values, loc, nav: Vec::new(), events: Default::default(), now: 0 }
    }

    fn call<R>(&mut self, ridernet: &mut dyn RiderNet, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
        let (values, loc, nav_events) = (&mut self.values, &mut self.loc, &mut self.nav);
        f(
            &mut self.fe,
            &mut FeEnv {
                values,
                loc,
                nav_events,
                nav_idle: true,
                ridernet,
                live_events: (&mut self.events, self.now),
                geocache: &crate::game::geocache::GeoCache::new(0),
            },
        )
    }

    fn frames(&mut self, ridernet: &mut dyn RiderNet, n: usize) {
        for _ in 0..n {
            self.call(ridernet, frame);
        }
    }

    fn act(&mut self, ridernet: &mut dyn RiderNet, name: &str, number: f64) {
        let param = ActionParam { number, ..ActionParam::default() };
        self.call(ridernet, |fe, env| action(fe, env, name, &param));
    }

    fn items(&mut self) -> Vec<(Vec<String>, String, i32)> {
        let mut lib = crate::display::tests::empty_lib();
        let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
        let mut cx = vm.ctx(&mut lib, &mut player);
        let list = build(&mut self.fe, &mut cx, &mut self.loc, DP_ITEMS).expect("the items");
        let n = cx.get_member(&list, "length").unwrap_or_default();
        let n = cx.to_number(&n) as usize;
        (0..n)
            .map(|k| {
                let o = cx.get_member(&list, &k.to_string()).unwrap_or_default();
                let names = cx.enumerate(&o).iter().map(|s| s.to_string()).collect();
                let name = cx.get_member(&o, "strItem").unwrap_or_default();
                let name = cx.to_string(&name).map(|s| s.to_string()).unwrap_or_default();
                let state = cx.get_member(&o, "friendState").unwrap_or_default();
                (names, name, cx.to_number(&state) as i32)
            })
            .collect()
    }

    fn detail(&self, name: &str) -> Option<Field> {
        self.fe.friend_screen.details.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone())
    }
}

fn member(id: u64, name: &str) -> ListMember {
    ListMember {
        entity: EntityId::new(id).expect("an id"),
        name: AccountName::try_from(name.to_owned()).expect("a name"),
    }
}

const ROW_FIELDS: [&str; 15] = [
    "strItem",
    "assetUrl",
    "bFocusable",
    "bEnabled",
    "numChallenges",
    "numNewChallenges",
    "isHidden",
    "friendState",
    "itemId",
    "eventAdvanceParam",
    "eventHighlight",
    "eventHighlightParam",
    "eventBack",
    "eventViewProfile",
    "eventViewProfileParam",
];

#[test]
fn offline_the_provider_stays_as_the_front_end_had_it() {
    let mut s = Screen::new();
    let mut none = NoRiderNet::default();
    s.frames(&mut none, 3);
    s.call(&mut none, |fe, env| fe.activate(env, "activityfeedfriend", PAGE_VIEW_MODEL));
    assert!(!s.fe.friend_screen.active, "no session that connected: the front end's earlier objects");
    s.act(&mut none, "A_ActivityFeedFriendSetup", 0.0);
    s.act(&mut none, "A_ActivityFeedFriendViewProfile", 0.0);
    s.act(&mut none, "A_ActivityFeedFriendBack", 0.0);
    assert!(s.fe.publish.is_empty() && s.nav.is_empty(), "{:?} {:?}", s.fe.publish, s.nav);
    let mut lib = crate::display::tests::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    for dp in [DP_ITEMS, DP_DETAILS, DP_HEADING, DP_INDEX, DP_CHALLENGES, DP_CHALLENGE_INDEX, DP_LOCKED, DP_ONLINE] {
        assert!(build(&mut s.fe, &mut cx, &mut s.loc, dp).is_none(), "{dp}");
    }
    assert!(s.fe.friends.lists.friends.is_none() && s.fe.friends.records.is_empty());
}

fn answer_sync(net: &mut Scripted, lists: &FriendLists) {
    net.answer::<GetLists>(lists, 0).expect("an answer");
    if !lists.friends.is_empty() {
        net.answer::<LookupUsers>(&UserDataResponse { users: Vec::new() }, 0).expect("an answer");
    }
}

fn connected() -> (Screen, Fake) {
    let lists = FriendLists { friends: vec![member(30, "zed"), member(10, "ann")], pending: vec![member(50, "pia")] };
    connected_on(Screen::new(), &lists, &[member(70, "sam")], PAGE_VIEW_MODEL, (10.0, 3.0))
}

fn connected_on(
    mut s: Screen,
    lists: &FriendLists,
    sent: &[ListMember],
    view_model: &str,
    (max, unselectable): (f64, f64),
) -> (Screen, Fake) {
    let mut fake = Fake { net: Scripted::new(), link: Link::Connected, table: Notifications::default() };
    answer_sync(&mut fake.net, lists);
    s.frames(&mut fake, 1);
    s.fe.friends.start_sign_in(&mut fake.net);
    s.frames(&mut fake, 3);
    assert!(s.fe.friends.signed_in());
    if s.fe.ava.hub.on {
        fake.net.answer::<GetListForUser>(&ListMembers { members: sent.to_vec() }, 0).expect("an answer");
    }
    s.call(&mut fake, |fe, env| fe.activate(env, "activityfeedfriend", view_model));
    assert!(s.fe.friend_screen.active);
    s.frames(&mut fake, 2);
    let param = ActionParam {
        fields: [("maxData".to_string(), max), ("unselectableData".to_string(), unselectable)].into(),
        ..ActionParam::default()
    };
    s.call(&mut fake, |fe, env| action(fe, env, "A_ActivityFeedFriendSetup", &param));
    (s, fake)
}

fn named(s: &mut Screen) -> Vec<(String, i32)> {
    s.items().into_iter().map(|(_, n, st)| (n, st)).collect()
}

#[test]
fn the_home_s_rivals_panel_lists_the_port_s_rows_for_an_account_without_friends() {
    let none = FriendLists { friends: vec![], pending: vec![] };
    let (mut s, _fake) = connected_on(Screen::new(), &none, &[], HOME_VIEW_MODEL, (3.0, 0.0));
    assert_eq!(named(&mut s), [("Add a Rival".to_string(), 1)], "the panel enabled: one row");
    let (mut s, _fake) = connected_on(Screen::new(), &none, &[member(70, "sam")], HOME_VIEW_MODEL, (3.0, 0.0));
    assert_eq!(named(&mut s), [("sam".to_string(), 2), ("Add a Rival".to_string(), 1)]);
    let mut off = Screen::new();
    off.fe.ava.hub.on = false;
    let (mut s, _fake) = connected_on(off, &none, &[], HOME_VIEW_MODEL, (3.0, 0.0));
    assert!(named(&mut s).is_empty());
    assert!(s.fe.friend_screen.port_rows.is_empty());
}

#[test]
fn with_friends_the_home_lists_the_records_first() {
    let lists = FriendLists { friends: vec![member(30, "zed"), member(10, "ann")], pending: vec![member(50, "pia")] };
    let sent = [member(70, "sam")];
    let (mut s, _fake) = connected_on(Screen::new(), &lists, &sent, HOME_VIEW_MODEL, (3.0, 0.0));
    assert_eq!(named(&mut s), [("ann".to_string(), 0), ("zed".to_string(), 0), ("pia".to_string(), 2)]);
    let one = FriendLists { friends: vec![member(10, "ann")], pending: vec![] };
    let (mut s, _fake) = connected_on(Screen::new(), &one, &sent, HOME_VIEW_MODEL, (3.0, 0.0));
    let home = named(&mut s);
    assert_eq!(home, [("ann".to_string(), 0), ("sam".to_string(), 2), ("Add a Rival".to_string(), 1)]);
    let (mut s, _fake) = connected_on(Screen::new(), &one, &sent, PAGE_VIEW_MODEL, (10.0, 3.0));
    assert_eq!(named(&mut s), home, "the friends page's rows");
}

#[test]
fn the_rows_are_the_records_and_the_ports_rows_with_the_builders_fields() {
    let (mut s, _fake) = connected();
    let items = s.items();
    let got: Vec<(&str, i32)> = items.iter().map(|(_, n, st)| (n.as_str(), *st)).collect();
    assert_eq!(got, [("ann", 0), ("zed", 0), ("pia", 2), ("sam", 2), ("Add a Rival", 1)]);
    let with = |extra: &[&str]| ROW_FIELDS.iter().chain(extra).map(|f| f.to_string()).collect::<Vec<_>>();
    assert_eq!(items[0].0, with(&["eventAdvance", "eventHideShow"]), "a friend's row (state 0)");
    assert_eq!(items[2].0, with(&["eventAdvance"]), "a request's row (state 2): its card with the port's layer");
    assert_eq!(items[3].0, with(&["eventAdvance"]), "the port's sent request (state 2)");
    assert_eq!(items[4].0, with(&["eventAdvance"]), "a player to add (state 1)");
    s.act(&mut quiet(), "A_ActivityFeedFriendHighlightItem", 2.0);
    let mut lib = crate::display::tests::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    build(&mut s.fe, &mut cx, &mut s.loc, DP_DETAILS).expect("the details");
    let pia = "pia sent you a friend request. Press A to accept or decline it.";
    assert_eq!(s.detail("description"), Some(Field::Text(pia.into())), "the port's text names the button");
    assert_eq!(s.detail("strOnline"), Some(Field::Text("TXT_ONLINE_STATUS_0".into())), "no presence (+0xC9)");
    s.act(&mut quiet(), "A_ActivityFeedFriendHighlightItem", 3.0);
    build(&mut s.fe, &mut cx, &mut s.loc, DP_DETAILS).expect("the details");
    let sam = "Friend request sent. It waits for an answer. Press A to withdraw it.";
    assert_eq!(s.detail("description"), Some(Field::Text(sam.into())));
    s.act(&mut quiet(), "A_ActivityFeedFriendHighlightItem", 40.0);
    build(&mut s.fe, &mut cx, &mut s.loc, DP_DETAILS).expect("the details");
    assert_eq!(s.detail("strItem"), Some(Field::Text("sam".into())));
}

#[test]
fn the_port_s_rows_show_no_online_status() {
    let (mut s, _fake) = connected();
    let mut lib = crate::display::tests::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    for (row, name, online) in [(2.0, "pia", "TXT_ONLINE_STATUS_0"), (3.0, "sam", ""), (4.0, "Add a Rival", "")] {
        s.act(&mut quiet(), "A_ActivityFeedFriendHighlightItem", row);
        build(&mut s.fe, &mut cx, &mut s.loc, DP_DETAILS).expect("the details");
        assert_eq!(s.detail("strItem"), Some(Field::Text(name.into())));
        assert_eq!(s.detail("strOnline"), Some(Field::Text(online.into())), "{name}");
    }
}

fn quiet() -> NoRiderNet {
    NoRiderNet::default()
}

#[test]
fn a_request_s_card_accepts_and_its_close_syncs_and_refreshes() {
    let (mut s, mut fake) = connected();
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 2.0);
    assert_eq!(s.nav, ["ava_friends_card_pending"], "pia's request");
    assert!(s.fe.friends.card, "+0x1FF8 set");
    s.nav.clear();
    let accepted = UpdateListMembersResponse { added: vec![member(50, "pia")], removed: vec![] };
    fake.net.answer::<AddUsersToList>(&accepted, 0).expect("an answer");
    s.call(&mut fake, |fe, env| fe.nav_action(env, super::super::friend_card::ACCEPT, &[]));
    let sent =
        fake.net.sent_request::<AddUsersToList>(fake.net.sent().len() - 1).expect("the accept").expect("decodes");
    assert_eq!(sent.list, FriendList::Friends);
    s.frames(&mut fake, 2);
    assert_eq!(s.nav, ["ava_friends_message"]);
    assert!(s.values.str(crate::game::fe::popup::POPUP_BODY).contains("You and pia are friends now."));
    s.nav.clear();
    let came = ListUpdate {
        list: FriendList::Friends,
        updates: vec![MemberUpdate { update: ListUpdateType::Add, member: member(50, "pia") }],
    };
    let syncs = |fake: &Fake| fake.net.sent().iter().filter(|r| r.path == GetLists::PATH).count();
    let before = syncs(&fake);
    assert!(fake.table.dispatch(Notification::ListMembersUpdated(came)));
    s.frames(&mut fake, 1);
    assert_eq!(syncs(&fake), before, "held off while the card is up");
    let lists = FriendLists { friends: vec![member(30, "zed"), member(10, "ann"), member(50, "pia")], pending: vec![] };
    answer_sync(&mut fake.net, &lists);
    fake.net.answer::<GetListForUser>(&ListMembers { members: vec![member(70, "sam")] }, 0).expect("an answer");
    s.call(&mut fake, |fe, env| fe.nav_action(env, super::super::friend_card::DONE, &[]));
    assert_eq!(syncs(&fake), before + 1);
    s.frames(&mut fake, 3);
    assert!(!s.fe.friends.card);
    let got: Vec<(String, i32)> = s.items().into_iter().map(|(_, n, st)| (n, st)).collect();
    assert_eq!(got[..3], [("ann".into(), 0), ("zed".into(), 0), ("pia".into(), 0)]);
    assert!(s.fe.log.iter().any(|l| l.contains("notification: 1 new friend(s)")), "{:#?}", s.fe.log);
}

#[test]
fn the_card_needs_the_online_status_2_and_the_back_saves_then_goes_home() {
    let (mut s, mut fake) = connected();
    s.values.set_int(0x22F, 1);
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 0.0);
    assert!(s.nav.is_empty() && !s.fe.friends.card, "0x82385650 acts only with UI 0x22F = 2");
    s.act(&mut fake, "A_ActivityFeedFriendBack", 0.0);
    assert_eq!(s.fe.friend_screen.save_mode, 2);
    let nothing = ssx_ridernet_proto::activityfeed::WhileOut::default();
    fake.net.answer::<ssx_ridernet_proto::activityfeed::PeekWhileOut>(&nothing, 0).expect("an answer");
    fake.net.answer::<ssx_ridernet_proto::activityfeed::Withdraw>(&nothing, 0).expect("an answer");
    for _ in 0..600 {
        s.call(&mut fake, crate::game::fe::savemgr::update);
        if s.fe.savemgr.take_write().is_some() {
            s.fe.savemgr.written(true);
        }
        if !s.nav.is_empty() {
            break;
        }
    }
    assert_eq!(s.nav, ["go_to_activity_feed_home"]);
}

#[test]
fn leaving_the_screen_closes_its_card_as_the_guide_s_close() {
    let (mut s, mut fake) = connected();
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 0.0);
    assert_eq!(s.nav, ["ava_friends_card_friend"], "ann's card");
    let lists = FriendLists { friends: vec![member(30, "zed"), member(10, "ann")], pending: vec![member(50, "pia")] };
    answer_sync(&mut fake.net, &lists);
    s.call(&mut fake, |fe, env| fe.deactivate(env, "activityfeedfriend", PAGE_VIEW_MODEL));
    assert!(!s.fe.friend_screen.active && s.fe.friend_screen.card.stage == super::super::friend_card::Stage::Idle);
    s.frames(&mut fake, 3);
    assert!(!s.fe.friends.card, "the close's sync ended the card (0x82383868 clears +0x1FF8)");
}

#[test]
fn every_hide_and_show_posts_the_wall_menu_s_refresh() {
    let (mut s, mut fake) = connected();
    let refreshes = |s: &Screen| {
        s.fe.game_actions
            .iter()
            .filter(|(name, param)| name == crate::game::fe::wallmenu::REFRESH && *param == ActionParam::default())
            .count()
    };
    s.act(&mut fake, "A_ActivityFeedFriendHideShowItem", 0.0);
    assert_eq!(refreshes(&s), 1);
    s.act(&mut fake, "A_ActivityFeedFriendHideShowItem", 0.0);
    assert_eq!(refreshes(&s), 2, "again on the second hide-and-show (0x8261B8D4 skips only the hide work)");
}

#[test]
fn the_hide_and_show_and_the_card_s_sync_re_post_the_globe_s_node() {
    let (mut s, mut fake) = connected();
    let reposts = |s: &Screen| s.fe.log.iter().filter(|l| l.contains("SelectedGlobeNodeMessage {3,")).count();
    s.act(&mut fake, "A_ActivityFeedFriendHideShowItem", 0.0);
    assert_eq!(reposts(&s), 0, "off the globe's screens");
    s.fe.screen = crate::game::fe::screens::id::EXPLORE_DROP;
    s.act(&mut fake, "A_ActivityFeedFriendHideShowItem", 0.0);
    assert_eq!(reposts(&s), 1);
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 0.0);
    assert_eq!(s.nav, ["ava_friends_card_friend"], "ann's card");
    let lists = FriendLists { friends: vec![member(30, "zed"), member(10, "ann")], pending: vec![member(50, "pia")] };
    answer_sync(&mut fake.net, &lists);
    s.call(&mut fake, |fe, env| fe.deactivate(env, "activityfeedfriend", PAGE_VIEW_MODEL));
    s.frames(&mut fake, 3);
    assert!(!s.fe.friends.card);
    assert_eq!(reposts(&s), 2, "{:#?}", s.fe.log);
}

fn advance(s: &mut Screen, row: usize) -> Option<(String, f64)> {
    let mut lib = crate::display::tests::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    let list = build(&mut s.fe, &mut cx, &mut s.loc, DP_ITEMS).expect("the items");
    let o = cx.get_member(&list, &row.to_string()).unwrap_or_default();
    let event = cx.get_member(&o, "eventAdvance").unwrap_or_default();
    if matches!(event, Value::Undefined) {
        return None;
    }
    let event = cx.to_string(&event).map(|e| e.to_string()).unwrap_or_default();
    let param = cx.get_member(&o, "eventAdvanceParam").unwrap_or_default();
    Some((event, cx.to_number(&param)))
}

#[test]
fn a_on_a_received_request_opens_its_card_and_its_accept_makes_them_friends() {
    let (mut s, mut fake) = connected();
    let (event, param) = advance(&mut s, 2).expect("A on the request's row raises an action");
    assert_eq!((event.as_str(), param), ("A_ActivityFeedFriendViewProfile", 2.0));
    s.act(&mut fake, &event, param);
    assert_eq!(s.nav, ["ava_friends_card_pending"], "pia's request: Accept, Decline, Back");
    assert!(s.fe.log.iter().any(|l| l.ends_with("friends: the card of pia (ava_friends_card_pending)")));
    s.nav.clear();
    let accepted = UpdateListMembersResponse { added: vec![member(50, "pia")], removed: vec![] };
    fake.net.answer::<AddUsersToList>(&accepted, 0).expect("an answer");
    s.call(&mut fake, |fe, env| fe.nav_action(env, super::super::friend_card::ACCEPT, &[]));
    let at = fake.net.sent().len() - 1;
    let sent = fake.net.sent_request::<AddUsersToList>(at).expect("the accept").expect("decodes");
    let pia = EntityId::new(50).expect("an id");
    assert_eq!(
        (sent.list, sent.members),
        (FriendList::Friends, vec![ssx_ridernet_proto::association::MemberId::Entity(pia)])
    );
    s.frames(&mut fake, 2);
    assert_eq!(s.nav, ["ava_friends_message"]);
    s.nav.clear();
    let lists = FriendLists { friends: vec![member(30, "zed"), member(10, "ann"), member(50, "pia")], pending: vec![] };
    answer_sync(&mut fake.net, &lists);
    fake.net.answer::<GetListForUser>(&ListMembers { members: vec![member(70, "sam")] }, 0).expect("an answer");
    s.call(&mut fake, |fe, env| fe.nav_action(env, super::super::friend_card::DONE, &[]));
    s.frames(&mut fake, 3);
    assert_eq!(
        named(&mut s)[..3],
        [("ann".into(), 0), ("zed".into(), 0), ("pia".into(), 0)],
        "refreshed in place (0x82470790)"
    );
}

#[test]
fn a_on_a_sent_request_opens_its_card_and_without_the_layer_a_request_row_stays_the_console_s() {
    let (mut s, mut fake) = connected();
    let (event, param) = advance(&mut s, 3).expect("A on the sent request's row raises an action");
    assert_eq!((event.as_str(), param), ("A_ActivityFeedFriendViewProfile", 3.0));
    s.act(&mut fake, &event, param);
    assert_eq!(s.nav, ["ava_friends_card_sent"], "sam's request: Withdraw Request, Back");
    assert_eq!(advance(&mut s, 0).map(|(e, _)| e).as_deref(), Some("A_ActivityFeedFriendSelectItem"), "a friend");
    assert_eq!(advance(&mut s, 4).map(|(e, _)| e).as_deref(), Some("A_ActivityFeedFriendAddFriendItem"), "Add");
    let mut off = Screen::new();
    off.fe.ava.hub.on = false;
    let lists = FriendLists { friends: vec![member(10, "ann")], pending: vec![member(50, "pia")] };
    let (mut s, _fake) = connected_on(off, &lists, &[], PAGE_VIEW_MODEL, (10.0, 3.0));
    assert_eq!(named(&mut s), [("ann".to_string(), 0), ("pia".to_string(), 2)]);
    assert_eq!(advance(&mut s, 1), None, "the console's state-2 row");
    s.act(&mut quiet(), "A_ActivityFeedFriendHighlightItem", 1.0);
    let mut lib = crate::display::tests::empty_lib();
    let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
    let mut cx = vm.ctx(&mut lib, &mut player);
    build(&mut s.fe, &mut cx, &mut s.loc, DP_DETAILS).expect("the details");
    assert_eq!(s.detail("description"), Some(Field::Text("TXT_FRIEND_REQUEST_PENDING".into())));
}

#[test]
fn a_refused_card_names_its_gate() {
    let (mut s, mut fake) = connected();
    let refusals =
        |s: &Screen| s.fe.log.iter().filter(|l| l.contains("friends: no card of")).cloned().collect::<Vec<_>>();
    s.values.set_int(0x22F, 1);
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 2.0);
    assert!(s.nav.is_empty());
    assert!(
        refusals(&s)[0].ends_with("friends: no card of pia (row 2): USER_onlinestatus is 1, not 2"),
        "{:?}",
        refusals(&s)
    );
    s.values.set_int(0x22F, 2);
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 2.0);
    assert_eq!(s.nav, ["ava_friends_card_pending"]);
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 0.0);
    assert!(
        refusals(&s)[1].ends_with("friends: no card of ann (row 0): a card is in progress (Open)"),
        "{:?}",
        refusals(&s)
    );
    s.fe.ava.hub.on = false;
    s.act(&mut fake, "A_ActivityFeedFriendViewProfile", 0.0);
    assert!(
        refusals(&s)[2].ends_with("friends: no card of ann (row 0): the port's layer is off"),
        "{:?}",
        refusals(&s)
    );
}
