use super::*;
use crate::game::fe::ava::hud_layout::input::Device;
use crate::game::fe::ava::keyboard::{LineKey, TextInput};
use crate::game::fe::ava::session::chat::{Prompts, cards, prompts};

fn share(g: &mut Game, number: u64, n: u32, channel: Channel) {
    let now = g.fe.time;
    g.fe.ava.social.keep(kept(number, channel, 8, now, Some(n)));
    g.fe.ava.social.card(crate::game::liveevents::tests::event_data(n, 1, NOW + 3_600));
    g.fe.ava.social.count_unread(channel, true);
    g.fe.ava.session.chat.dirty = true;
}

fn menus() -> Game {
    let mut g = Game::new();
    chat::set_menu(&mut g.fe, false);
    g.fe.ava.session.chat.active = true;
    g.fe.ava.session.chat.dirty = true;
    g.call(chat::update);
    g
}

fn opened() -> Game {
    let mut g = menus();
    assert!(g.call(|fe, env| chat::open_text(fe, env, true)));
    g.fe.ava.keyboard.begin();
    g.call(chat::update);
    g
}

fn key(g: &mut Game, k: TextInput) {
    g.call(|fe, env| crate::game::fe::ava::keyboard::text_input(fe, env, k));
    g.call(chat::update);
}

fn join(g: &mut Game) -> bool {
    g.call(cards::join_offered)
}

fn wanted(g: &mut Game) -> Option<EventId> {
    let event = g.fe.event_entry.wanted_event();
    g.fe.event_entry = Default::default();
    event
}

fn shown(g: &Game) -> Option<EventId> {
    g.fe.ava.session.chat.join()
}

#[test]
fn the_open_chats_newest_card_is_one_press_away() {
    let mut g = opened();
    assert_eq!(shown(&g), Some(event(7)));
    share(&mut g, 4, 8, Channel::Global);
    g.call(chat::update);
    assert_eq!(shown(&g), Some(event(8)), "the newest");
    key(&mut g, TextInput::Char('h'));
    assert!(join(&mut g));
    assert_eq!(wanted(&mut g), Some(event(8)));
    let chat = &g.fe.ava.session.chat;
    assert!(!chat.asked && !chat.again && chat.draft == "h", "{:?}", chat.draft);
}

#[test]
fn a_full_or_over_event_or_the_players_own_place_has_no_quick_join() {
    let mut g = opened();
    share(&mut g, 4, 8, Channel::Global);
    g.fe.ava.social.cards.get_mut(&event(8)).expect("a card").full = true;
    g.call(chat::update);
    assert_eq!(shown(&g), Some(event(7)), "the next one that can be joined");
    g.fe.friend_events.current = Some(event(7));
    g.call(chat::update);
    assert_eq!(shown(&g), None, "the player is at it");
    g.fe.friend_events.current = None;
    g.fe.ava.social.cards.get_mut(&event(7)).expect("a card").event.ends_at = NOW;
    g.call(chat::update);
    assert!(shown(&g).is_none() && !join(&mut g) && wanted(&mut g).is_none(), "over");
    g.fe.ava.social.cards.get_mut(&event(7)).expect("a card").event.ends_at = NOW + 60;
    g.fe.ava.social.cards.get_mut(&event(7)).expect("a card").open = false;
    g.call(chat::update);
    assert!(shown(&g).is_none() && !join(&mut g));
}

#[test]
fn a_card_over_a_closed_menu_is_offered_for_a_few_seconds() {
    let mut g = menus();
    g.fe.time = 100.0;
    g.call(chat::update);
    assert!(!prompts(&g.fe).join, "an old card is no news");
    share(&mut g, 4, 8, Channel::Global);
    g.call(chat::update);
    assert!(prompts(&g.fe).join && shown(&g).is_none(), "not on the screen: no key");
    assert!(!join(&mut g));
    g.fe.ava.session.chat.in_bar = true;
    assert_eq!(shown(&g), Some(event(8)));
    g.fe.time += 7.9;
    g.call(chat::update);
    assert!(prompts(&g.fe).join);
    g.fe.time += 0.2;
    g.call(chat::update);
    assert!(!prompts(&g.fe).join && !join(&mut g));
    share(&mut g, 5, 9, Channel::Global);
    g.fe.ava.social.lines.back_mut().expect("the card").line.own = true;
    g.call(chat::update);
    assert!(!prompts(&g.fe).join);
    share(&mut g, 6, 9, Channel::Global);
    (g.fe.ava.session.chat.menu, g.fe.ava.session.chat.beside) = (false, false);
    g.call(chat::update);
    assert!(!prompts(&g.fe).any() && !join(&mut g));
}

#[test]
fn a_popup_and_a_movie_keep_the_key() {
    let mut g = opened();
    g.fe.popups.stack.push(Default::default());
    assert!(!join(&mut g) && wanted(&mut g).is_none());
    g.fe.popups.stack.clear();
    let movie = crate::game::fe::MovieRequest { name: "SF_1".into(), by: "drop", can_stop: true };
    g.fe.movie_queue.push_back(movie);
    assert!(!join(&mut g) && wanted(&mut g).is_none());
    g.fe.movie_queue.clear();
    assert!(join(&mut g));
}

#[test]
fn enter_on_a_picked_card_joins_and_right_opens_its_player() {
    let mut g = opened();
    key(&mut g, TextInput::Line(LineKey::Up));
    assert!(g.fe.ava.session.chat.picked.is_some() && g.fe.ava.keyboard.picking);
    key(&mut g, TextInput::Enter);
    assert_eq!(wanted(&mut g), Some(event(7)));
    assert!(g.fe.ava.session.quick.mode.is_none() && !g.fe.ava.session.chat.again);

    let mut g = opened();
    key(&mut g, TextInput::Line(LineKey::Up));
    key(&mut g, TextInput::Right);
    g.call(chat::update);
    let want = [Choice::Join(event(7)), Choice::Profile];
    assert_eq!(g.choices()[..2], want);
    assert!(g.choices().contains(&Choice::Mute) && g.choices().contains(&Choice::Report));
    assert!(wanted(&mut g).is_none());
    g.fe.ava.session.quick.active = true;
    g.call(chat::update);
    assert_eq!(shown(&g), Some(event(7)));
    assert!(join(&mut g));
    assert_eq!(wanted(&mut g), Some(event(7)));
    assert!(g.fe.ava.session.quick.mode.is_none() && !g.fe.ava.session.chat.asked);

    let mut g = opened();
    g.fe.ava.social.cards.get_mut(&event(7)).expect("a card").full = true;
    key(&mut g, TextInput::Line(LineKey::Up));
    key(&mut g, TextInput::Enter);
    g.call(chat::update);
    assert!(g.choices().contains(&Choice::Mute) && wanted(&mut g).is_none(), "full: the popup");
}

#[test]
fn a_picked_card_says_what_enter_does() {
    let mut g = opened();
    share(&mut g, 4, 8, Channel::Global);
    share(&mut g, 5, 9, Channel::Global);
    g.call(chat::update);
    let says = |g: &Game| g.fe.ava.session.chat.shown.picked_joins;
    for _ in 0..2 {
        key(&mut g, TextInput::Line(LineKey::Up));
        assert!(says(&g));
    }
    key(&mut g, TextInput::Line(LineKey::Up));
    let chat = &g.fe.ava.session.chat;
    assert!(!chat.shown.cards.contains_key(&event(7)) && says(&g), "the oldest, one line");
    key(&mut g, TextInput::Enter);
    assert_eq!(wanted(&mut g), Some(event(7)));

    let mut g = opened();
    g.fe.friend_events.current = Some(event(7));
    key(&mut g, TextInput::Line(LineKey::Up));
    assert!(!says(&g));
    assert_eq!(g.fe.ava.session.chat.shown.cards[&event(7)].state, cards::State::Here);
    key(&mut g, TextInput::Enter);
    g.call(chat::update);
    assert!(wanted(&mut g).is_none() && !g.choices().contains(&Choice::Join(event(7))));
    assert!(g.choices().contains(&Choice::Mute));

    let mut g = opened();
    let own = g.fe.ava.social.lines.iter_mut().filter(|k| k.info.card.is_some());
    own.for_each(|k| k.line.own = true);
    g.fe.ava.session.chat.dirty = true;
    g.call(chat::update);
    let pickable = |g: &Game| g.fe.ava.session.chat.shown.rows.iter().any(|r| r.card.is_some() && r.id.is_some());
    assert!(pickable(&g), "the own event from elsewhere");
    g.fe.friend_events.current = Some(event(7));
    g.call(chat::update);
    assert!(!pickable(&g), "at it");
}

#[test]
fn right_is_the_carets_without_a_picked_line() {
    let mut g = opened();
    for k in [TextInput::Char('a'), TextInput::Left, TextInput::Right, TextInput::Char('b')] {
        key(&mut g, k);
    }
    assert_eq!(g.fe.ava.keyboard.text.iter().collect::<String>(), "ab");
    key(&mut g, TextInput::Line(LineKey::Up));
    key(&mut g, TextInput::Char('c'));
    assert!(!g.fe.ava.keyboard.picking);
    for k in [TextInput::Left, TextInput::Right, TextInput::Char('d')] {
        key(&mut g, k);
    }
    assert_eq!(g.fe.ava.keyboard.text.iter().collect::<String>(), "abcd");
    assert!(g.fe.ava.session.chat.asked && g.fe.ava.session.quick.mode.is_none());
}

#[test]
fn hidden_shared_events_are_nowhere_and_come_back() {
    let mut g = menus();
    g.fe.time = 100.0;
    share(&mut g, 4, 8, Channel::Global);
    g.fe.ava.options.kept.chat.shared_events = false;
    g.fe.ava.session.chat.in_bar = true;
    g.call(chat::update);
    assert_eq!(prompts(&g.fe), Prompts { chat: Some(0), join: false, pad: prompts(&g.fe).pad });
    assert!(!join(&mut g));
    let numbers = |g: &Game| {
        let of = |(_, info): (&Line, Option<&crate::game::fe::ava::social::Info>)| info.map(|i| i.number);
        rows::read(&g.fe).into_iter().filter_map(of).collect::<Vec<_>>()
    };
    assert_eq!(numbers(&g), [1, 2], "the lines stay, the cards (3 and 4) go");
    share(&mut g, 5, 9, Channel::Whisper);
    share(&mut g, 6, 10, Channel::Friends);
    share(&mut g, 7, 11, Channel::Global);
    g.fe.ava.social.lines.back_mut().expect("the card").line.own = true;
    assert_eq!(numbers(&g), [1, 2, 5, 6, 7]);
    g.call(chat::update);
    assert_eq!(shown(&g), Some(event(10)), "a friend's");
    assert_eq!(prompts(&g.fe).chat, Some(2));
    g.fe.ava.options.kept.chat.shared_events = true;
    g.call(chat::update);
    assert_eq!(numbers(&g), [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(prompts(&g.fe).chat, Some(4), "with the two cards of the Global room");
}

#[test]
fn the_screens_bar_names_the_chat_where_its_key_opens_it() {
    let mut g = menus();
    g.fe.ava.social.count_unread(Channel::Global, false);
    assert_eq!(prompts(&g.fe).chat, Some(1));
    chat::set_beside(&mut g.fe, true, false);
    assert_eq!(prompts(&g.fe).chat, Some(1));
    chat::set_beside(&mut g.fe, false, false);
    assert!(!prompts(&g.fe).any(), "over a ride's HUD");
    let g = opened();
    assert_eq!((prompts(&g.fe).chat, prompts(&g.fe).join), (None, true), "open: its own keys are in the entry");
    let mut g = menus();
    g.fe.ava.session.chat.up = false;
    assert!(!prompts(&g.fe).any());
}

#[test]
fn the_prompts_follow_the_device_pressed_last() {
    let mut g = menus();
    g.fe.pads.connected = [false; 4];
    assert!(!prompts(&g.fe).pad, "no pad: the keyboard's");
    g.fe.pads.connected[1] = true;
    assert!(prompts(&g.fe).pad, "a pad and no press yet");
    for (device, pad) in [(4, false), (0, true), (4, false), (3, true)] {
        chat::pressed(&mut g.fe, Some(device));
        chat::pressed(&mut g.fe, None);
        assert_eq!(prompts(&g.fe).pad, pad, "device {device}");
    }
    chat::key_of(&mut g.fe, false);
    assert!(!prompts(&g.fe).pad && g.fe.ava.session.chat.device == Some(Device::Keyboard), "T");
}

#[test]
fn a_pads_player_reads_the_sticks_hold_and_it_opens_the_chat() {
    use crate::game::fe::ava::session::chat::{PadKey, StickClick, StickPress};
    let mut g = menus();
    g.fe.time = 100.0;
    chat::pressed(&mut g.fe, Some(0));
    g.call(chat::update);
    assert_eq!(prompts(&g.fe), Prompts { chat: Some(0), join: false, pad: true });
    assert_eq!(g.fe.ava.session.chat.pad_key(), PadKey::StickHeld);
    let hold = |seconds: f32| {
        let mut stick = StickClick::default();
        let frames = (seconds * 60.0) as usize;
        let mut out: Vec<_> = (0..frames).filter_map(|f| stick.step(true, f == 0, false, 1.0 / 60.0)).collect();
        out.extend(stick.step(false, false, false, 1.0 / 60.0));
        out
    };
    assert_eq!(hold(0.1), [StickPress::Clicked]);
    assert!(!join(&mut g) && g.fe.ava.session.quick.mode.is_none(), "no card: a click is nothing");
    assert_eq!(hold(0.5), [StickPress::Held]);
    assert!(g.call(chat::open_quick));
    g.fe.ava.session.quick.active = true;
    assert_eq!(prompts(&g.fe).chat, None, "open: the quick chat has its own bar");
}
