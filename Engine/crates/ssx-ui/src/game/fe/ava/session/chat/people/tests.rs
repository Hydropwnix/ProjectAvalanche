use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::session::SessionUser;
use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::{AccountName, EntityId, Online};

use super::super::channels::Channel;
use super::super::{self as chat, Line, QUICK_CLOSE, QUICK_OPEN};
use super::*;
use crate::game::fe::ActionParam;
use crate::game::fe::ava::session::chat::LineRef;
use crate::game::fe::ava::social::tests::kept;
use crate::game::liveevents::cache::EventCache;
use crate::game::loc::Language;
use crate::game::ridernet::{Link, RiderNet, Session as SignedIn, SignInFailure};
use crate::game::values::UiValues;
use ssx_ridernet_proto::social::{Address, Say, SendRequest};

mod joins;
mod riders;

const NOW: u32 = 10_000;

struct Fake {
    net: Scripted,
    me: SessionUser,
}

impl RiderNet for Fake {
    fn online(&mut self) -> &mut dyn Online {
        &mut self.net
    }
    fn entered(&mut self) -> SignedIn {
        SignedIn::SignedIn { name: "ann".into() }
    }
    fn can_sign_in(&self) -> bool {
        true
    }
    fn begin_sign_in(&mut self) -> Result<(), SignInFailure> {
        Ok(())
    }
    fn poll_sign_in(&mut self) -> Option<Result<SignedIn, SignInFailure>> {
        None
    }
    fn cancel_sign_in(&mut self) {}
    fn link(&self) -> Link {
        Link::Connected
    }
    fn me(&self) -> Option<&SessionUser> {
        Some(&self.me)
    }
    fn connect(&mut self) {}
    fn frame(&mut self) {}
}

struct Game {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    nav: Vec<String>,
    cache: EventCache,
    net: Fake,
}

fn person(id: u64) -> Person {
    Person { entity: EntityId::new(id).expect("an id"), name: AccountName::try_from(format!("P{id}")).expect("a name") }
}

fn event(n: u32) -> EventId {
    EventId::new(n).expect("an id")
}

impl Game {
    fn new() -> Game {
        let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
        let mut loc = Localization::empty(Language::English);
        for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
            loc.add_port_string(&key, &text).expect("a port string");
        }
        let social = &mut fe.ava.social;
        (social.on, social.global, social.friends, social.whispers) = (true, true, true, true);
        social.keep(kept(1, Channel::Global, 8, 0.0, None));
        social.keep(kept(2, Channel::Global, 9, 1.0, None));
        social.keep(kept(3, Channel::Global, 8, 2.0, Some(7)));
        social.card(crate::game::liveevents::tests::event_data(7, 1, NOW + 3_600));
        chat::offer(&mut fe);
        fe.ava.session.chat.up = true;
        let me = SessionUser { id: person(5).entity, name: AccountName::try_from("ann".to_owned()).expect("a name") };
        let net = Fake { net: Scripted::new(), me };
        Game { fe, values: UiValues::new(), loc, nav: Vec::new(), cache: EventCache::default(), net }
    }

    fn call<R>(&mut self, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
        f(
            &mut self.fe,
            &mut FeEnv {
                values: &mut self.values,
                loc: &mut self.loc,
                nav_events: &mut self.nav,
                nav_idle: true,
                ridernet: &mut self.net,
                live_events: (&mut self.cache, NOW),
                geocache: &crate::game::geocache::GeoCache::new(0),
            },
        )
    }

    fn popup(&mut self, number: u64) -> Vec<Choice> {
        assert!(self.call(|fe, env| open_line(fe, env, LineId::RiderNet(number))));
        assert_eq!(self.nav.last().map(String::as_str), Some(QUICK_OPEN));
        chat::quick_activate(&mut self.fe);
        self.choices()
    }

    fn choices(&self) -> Vec<Choice> {
        match &self.fe.ava.session.quick.mode {
            Some(Mode::Player(_, choices)) => choices.clone(),
            other => panic!("no popup: {other:?}"),
        }
    }

    fn pick(&mut self, n: usize) {
        let param = ActionParam { number: n as f64, ..ActionParam::default() };
        self.call(|fe, env| chat::quick_action(fe, env, "A_AvaQuickChat", &param));
        if self.nav.last().is_some_and(|e| e == QUICK_CLOSE) {
            self.nav.clear();
            chat::quick_deactivate(&mut self.fe);
        }
    }

    fn choose(&mut self, choice: Choice) {
        let at = self.choices().iter().position(|c| *c == choice);
        self.pick(at.unwrap_or_else(|| panic!("{choice:?} is not there")));
    }

    fn out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.fe.ava.social.out)
    }

    fn rows(&mut self) -> (String, String, Vec<ListRow>) {
        let mode = self.fe.ava.session.quick.mode.clone().expect("a list");
        made(&self.fe, &mut self.loc, &mode)
    }
}

#[test]
fn the_drawer_stays_open_after_a_line() {
    let mut g = Game::new();
    (g.fe.ava.session.chat.menu, g.fe.ava.session.chat.active) = (true, true);
    assert!(g.call(|fe, env| chat::open_text(fe, env, true)));
    g.fe.ava.keyboard.begin();
    for c in "hi all".chars() {
        assert!(g.fe.ava.keyboard.insert(c));
    }
    g.fe.ava.keyboard.finish(true);
    for _ in 0..2 {
        g.call(chat::update);
        assert!(g.fe.ava.session.chat.again && !g.fe.ava.session.chat.asked);
    }
    assert_eq!(g.out().len(), 1, "sent once");
    g.fe.ava.keyboard.end();
    g.call(chat::update);
    assert!(g.fe.ava.session.chat.asked && !g.fe.ava.session.chat.again, "open for the next one");
    g.fe.ava.keyboard.begin();
    g.fe.ava.keyboard.finish(true);
    g.fe.ava.keyboard.end();
    g.call(chat::update);
    assert!(!g.fe.ava.session.chat.asked && !g.fe.ava.session.chat.again);
}

#[test]
fn a_players_popup_has_the_friendly_rows_first() {
    let mut g = Game::new();
    let want = [Choice::Profile, Choice::Befriend, Choice::Whisper, Choice::Mute, Choice::Block, Choice::Report];
    assert_eq!(g.popup(2), want);
    let (title, quote, rows) = g.rows();
    assert_eq!((title.as_str(), quote.as_str()), ("P9", "line 2"));
    let texts: Vec<&str> = rows.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(texts, ["View Profile", "Add Friend", "Whisper", "Mute", "Block\u{2026}", "Report\u{2026}"]);
    assert!(!format!("{:?}", (title, quote, rows)).contains(" 9"), "no id anywhere");
    g.choose(Choice::Befriend);
    assert_eq!(g.out(), [Out::Befriend(person(9))]);
    g.fe.ava.social.asked.insert(person(9).entity);
    assert_eq!(g.popup(2)[1], Choice::Asked);
    assert_eq!(g.rows().2[1], ("Friend Request Sent".to_string(), false));
    g.pick(1);
    assert!(g.out().is_empty());
    g.choose(Choice::Profile);
    assert_eq!(g.out(), [Out::Page(person(9))]);
}

#[test]
fn a_blocked_player_is_asked_about_once_and_can_be_let_back() {
    let mut g = Game::new();
    g.popup(2);
    g.choose(Choice::Block);
    let (title, note, rows) = g.rows();
    assert_eq!(title, "Block P9?");
    assert_eq!(note, "You will not see each other's messages, and invites and friend requests stop.");
    assert_eq!(rows.len(), 2);
    g.call(|fe, env| chat::quick_action(fe, env, "A_AvaQuickChatClose", &ActionParam::default()));
    assert!(g.choices().contains(&Choice::Block) && g.out().is_empty());
    g.choose(Choice::Block);
    g.pick(1);
    assert!(g.out().is_empty() && g.fe.ava.session.quick.mode.is_none(), "cancelled");
    g.popup(2);
    g.choose(Choice::Block);
    g.pick(0);
    assert_eq!(g.out(), [Out::Block(person(9), true)]);
    g.fe.ava.social.blocked.push(ListMember { entity: person(9).entity, name: person(9).name });
    assert!(!g.call(|fe, env| open_line(fe, env, LineId::RiderNet(2))), "their lines are gone");
    g.call(open_blocked);
    chat::quick_activate(&mut g.fe);
    assert_eq!(g.rows().2, [("P9".to_string(), true)].map(|(t, on)| (crate::game::fe::ava::spoken(&t, None), on)));
    g.pick(0);
    assert_eq!(g.out(), [Out::Block(person(9), false)]);
    g.fe.ava.social.blocked.clear();
    g.call(blocked_changed);
    assert_eq!((g.rows().1.as_str(), g.rows().2.len()), ("You have blocked nobody.", 0));
}

#[test]
fn a_report_has_a_reason_and_offers_the_block() {
    let mut g = Game::new();
    g.popup(2);
    g.choose(Choice::Report);
    assert_eq!(g.rows().2.len(), Why::ALL.len());
    g.pick(1);
    let request = ReportRequest { room: None, line: 2, why: Why::ALL[1] };
    assert_eq!(g.out(), [Out::Report(request, person(9))]);
    assert_eq!(g.rows().1, "Sending your report\u{2026}");
    assert!(g.call(|fe, env| reported(fe, env, true)) && !g.call(|fe, env| reported(fe, env, true)), "once");
    assert_eq!((g.rows().1.as_str(), g.rows().2.len()), ("Thank you. The moderators will look at it.", 2));
    g.pick(0);
    assert!(matches!(g.fe.ava.session.quick.mode, Some(Mode::Block(_))));
    g.pick(1);
    g.popup(2);
    g.choose(Choice::Report);
    g.pick(0);
    g.nav.clear();
    assert!(g.call(|fe, env| reported(fe, env, false)));
    assert_eq!(g.nav, [QUICK_CLOSE]);
}

#[test]
fn a_whisper_goes_to_the_player_of_the_popup() {
    let mut g = Game::new();
    g.popup(2);
    g.choose(Choice::Whisper);
    let current = |g: &Game| g.fe.ava.session.chat.channels.current().map(|o| o.channel);
    assert_eq!(current(&g), Some(Channel::Whisper));
    assert!(g.fe.ava.session.chat.again, "the entry comes on it");
    g.call(|fe, env| chat::send_text(fe, env, "  hello  "));
    let to = Address::Whisper(MemberId::Entity(person(9).entity));
    let body = |t: &str| Say::Line(ssx_ridernet_proto::chat::Body::Text(t.into()));
    assert_eq!(g.out(), [Out::Say(SendRequest { to: to.clone(), say: body("hello") })]);
    g.call(|fe, env| chat::send_text(fe, env, "/w p8 hi"));
    let by_name = Address::Whisper(MemberId::Name(AccountName::try_from("p8".to_string()).expect("a name")));
    assert_eq!(g.out(), [Out::Say(SendRequest { to: by_name, say: body("hi") })]);
    g.call(|fe, env| chat::send_text(fe, env, "/wp8 hi"));
    assert!(g.out().is_empty());
    g.call(|fe, env| chat::send_text(fe, env, "/g all"));
    assert_eq!(g.out(), [Out::Say(SendRequest { to: Address::Global, say: body("all") })]);
    g.fe.ava.social.whispers = false;
    assert!(!g.popup(2).contains(&Choice::Whisper));
    g.call(|fe, env| chat::send_text(fe, env, "/w P8 hi"));
    assert!(g.out().is_empty());
}

#[test]
fn a_card_joins_first_and_an_own_one_only_joins() {
    let mut g = Game::new();
    assert_eq!(g.popup(3)[..2], [Choice::Join(event(7)), Choice::Profile]);
    g.fe.ava.social.cards.get_mut(&event(7)).expect("a card").full = true;
    assert_eq!(g.popup(3)[0], Choice::Profile, "full");
    let mut own = kept(4, Channel::Global, 5, 3.0, Some(7));
    own.line.own = true;
    g.fe.ava.social.keep(own);
    g.fe.ava.social.card(crate::game::liveevents::tests::event_data(7, 1, NOW + 3_600));
    g.fe.ava.social.cards.get_mut(&event(7)).expect("a card").full = false;
    assert_eq!(g.popup(4), [Choice::Join(event(7))]);
    assert_eq!(g.rows().0, "YOUR EVENT");
    let mut own = kept(5, Channel::Global, 5, 4.0, None);
    own.line.own = true;
    g.fe.ava.social.keep(own);
    assert!(!g.fe.ava.session.chat.lines.iter().any(|l| l.own));
    let line = &g.fe.ava.social.lines[4];
    assert_eq!(rows::id(&line.line, Some(&line.info)), None);
}

#[test]
fn only_an_own_public_event_is_shared_and_not_twice_at_once() {
    use crate::game::liveevents::cache::Entry;
    let mut g = Game::new();
    let mine = Entry { name: "ann".into(), degs: 3, ends_at: NOW + 60, created: true, ..Entry::new(event(20)) };
    let share = |g: &mut Game| g.call(super::super::cards::share);
    assert!(!share(&mut g) && g.out().is_empty(), "none to share");
    g.cache.entries.push(Entry { degs: 0, ..mine.clone() });
    assert!(!share(&mut g) && g.out().is_empty(), "open to friends alone");
    g.cache.entries[0] = mine;
    assert!(share(&mut g));
    let say = |to| Out::Say(SendRequest { to, say: Say::Event(event(20)) });
    assert_eq!(g.out(), [say(Address::Global)]);
    let popup = g.popup(2);
    assert!(popup.contains(&Choice::Invite(event(20))), "{popup:?}");
    g.cache.entries[0].degs = 0;
    chat::quick_deactivate(&mut g.fe);
    let popup = g.popup(2);
    assert!(!popup.iter().any(|c| matches!(c, Choice::Invite(_))), "friends only, and P9 is none: {popup:?}");
    g.cache.entries[0].degs = 3;
    chat::quick_deactivate(&mut g.fe);
    g.popup(2);
    g.choose(Choice::Invite(event(20)));
    assert_eq!(g.out(), [say(Address::Whisper(MemberId::Entity(person(9).entity)))]);
    g.fe.ava.social.share_from = g.fe.time + 84.0;
    assert!(!share(&mut g) && g.out().is_empty());
    let last = g.fe.ava.session.chat.lines.back().map(|l| l.text.clone());
    assert_eq!(last.as_deref(), Some("You can share an event again in 1:24"));
}

#[test]
fn a_ride_s_players_have_their_own_popups() {
    let mut g = Game::new();
    g.fe.ava.session.begin("loopback", Some(4));
    chat::offer(&mut g.fe);
    let line = |room, who| Line {
        channel: Some(Channel::Server),
        name: "Rival".into(),
        text: "hi".into(),
        masked: None,
        from: Some([3; 8]),
        who,
        own: false,
        at: 5.0,
        room,
        riders: None,
    };
    g.fe.ava.session.chat.lines.push_back(line(None, None));
    let id = LineId::Server(5.0f64.to_bits(), [3; 8]);
    assert!(g.call(|fe, env| open_line(fe, env, id)));
    chat::quick_activate(&mut g.fe);
    assert_eq!(g.choices(), [Choice::Mute]);
    g.choose(Choice::Mute);
    assert!(g.fe.ava.session.muted(&[3; 8]) && !g.call(|fe, env| open_line(fe, env, id)));
    g.fe.ava.session.end();
    (g.fe.ava.session.ridernet, g.fe.ava.session.chat.up) = (true, true);
    chat::offer(&mut g.fe);
    g.fe.ava.session.chat.channels.first();
    let room = Room { event: event(7), heat: Some(2) };
    g.fe.ava.session.chat.lines.push_back(Line {
        channel: Some(Channel::Event),
        ..line(Some((LineRef { room, line: 77 }, true)), Some(person(9)))
    });
    assert!(g.popup(77).contains(&Choice::Report));
    g.choose(Choice::Report);
    g.pick(0);
    let request = ReportRequest { room: Some(room), line: 77, why: Why::ALL[0] };
    assert_eq!(g.out(), [Out::Report(request, person(9))]);
}

#[test]
fn quick_join_takes_the_one_way_in_with_the_card_s_record() {
    use crate::game::fe::ridernet::event_entry::{Place, front};
    let mut g = Game::new();
    g.popup(3);
    g.choose(Choice::Join(event(7)));
    assert!(!g.fe.event_entry.idle() && !g.fe.ava.session.chat.again && g.cache.get(event(7)).is_none());
    g.fe.event_entry.place = Some(Err("the keyboard"));
    g.call(|fe, env| front::frame(fe, env, 0.1));
    assert!(!g.cache.opening());
    g.fe.event_entry.place = Some(Ok(Place::Menu));
    g.call(|fe, env| front::frame(fe, env, 0.1));
    assert!(g.cache.opening(), "the list is given the card's event");
    let record = g.fe.ava.social.cards[&event(7)].event.clone();
    assert!(!front::want_record(&mut g.fe, record));
}

#[test]
fn the_drop_screen_posts_the_own_public_event_and_says_so() {
    use crate::game::fe::popup::POPUP_BODY;
    use crate::game::fe::ridernet::event_entry::{Place, front};
    use crate::game::fe::ridernet::event_share;
    use crate::game::fe::screens::id;
    use crate::game::liveevents::cache::Entry;
    let mut g = Game::new();
    g.fe.screen = id::GLOBAL_DROP;
    g.fe.friend_events.current = Some(event(20));
    let mine = Entry { name: "ann".into(), degs: 3, ends_at: NOW + 60, created: true, ..Entry::new(event(20)) };
    g.cache.entries.push(mine.clone());
    let offered = |g: &mut Game| {
        g.call(|fe, env| event_share::frame(fe, env, 0.1));
        g.fe.event_share.posts
    };
    let press = |g: &mut Game| {
        g.call(|fe, env| event_share::action(fe, env, "A_AvaPostEvent"));
        g.out().len()
    };
    let said = |g: &mut Game| {
        g.fe.event_entry.place = Some(Ok(Place::Menu));
        g.call(|fe, env| front::frame(fe, env, 0.1));
        assert_eq!(g.nav.pop().as_deref(), Some(front::MESSAGE));
        let body = g.values.str(POPUP_BODY).to_string();
        g.call(|fe, env| front::nav_action(fe, env, "do_ava_join_message"));
        body
    };
    assert!(offered(&mut g));
    for other in [Entry { degs: 0, ..mine.clone() }, Entry { name: "bob".into(), ..mine.clone() }] {
        g.cache.entries[0] = other;
        assert!(!offered(&mut g));
        assert_eq!(press(&mut g), 0);
    }
    g.cache.entries[0] = mine;
    g.fe.ava.social.on = false;
    assert!(!offered(&mut g), "the chat is off");
    g.fe.ava.social.on = true;
    assert_eq!((press(&mut g), press(&mut g)), (1, 0), "one at a time");
    chat::cards::posted(&mut g.fe, &mut g.loc, None);
    assert_eq!(said(&mut g), "Your event is in the chat now. Players can join it from there.");
    g.fe.ava.social.share_from = g.fe.time + 84.0;
    assert_eq!(press(&mut g), 0);
    assert_eq!(said(&mut g), "You can share an event again in 1:24");
    chat::cards::posted(&mut g.fe, &mut g.loc, Some("no"));
    assert!(g.fe.event_entry.idle());
}
