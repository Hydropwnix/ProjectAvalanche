use std::collections::{BTreeSet, VecDeque};

use super::*;
use crate::game::fe::ava::chat_settings::RideLines;

mod riders;
mod sizes;

fn line(name: &str, text: &str, from: Option<u8>, at: f64) -> Line {
    let channel = (!name.is_empty()).then_some(Channel::Server);
    Line {
        channel,
        name: name.into(),
        text: text.into(),
        from: from.map(|b| [b; 8]),
        who: None,
        own: false,
        at,
        room: None,
        masked: None,
        riders: None,
    }
}

pub(super) fn said(fe: &FrontEnd, loc: &mut Localization) -> Vec<String> {
    let items = items(loc, &fe.ava.session.chat.shown);
    items.into_iter().map(|i| crate::text::isolate::strip(&i.body).to_string()).collect()
}

fn riding(lines: &VecDeque<Line>, muted: &BTreeSet<[u8; 8]>, count: usize, now: f64) -> Vec<Row> {
    let lines = read(lines, muted);
    rows::visible(&lines, View::Ride(RideLines::Off), (count, 10.0), 0, now, rows::How { times: false, filter: true })
}

fn read<'a>(lines: &'a VecDeque<Line>, muted: &BTreeSet<[u8; 8]>) -> Vec<rows::Kept<'a>> {
    lines.iter().filter(|l| l.from.is_none_or(|k| !muted.contains(&k))).map(|l| (l, None)).collect()
}

fn open(lines: &VecDeque<Line>, count: usize, back: usize, now: f64) -> Vec<Row> {
    let view = View::Open(Some(Channel::Server));
    rows::visible(
        &read(lines, &BTreeSet::new()),
        view,
        (count, f64::INFINITY),
        back,
        now,
        rows::How { times: false, filter: true },
    )
}

#[test]
fn rows_are_the_newest_lines_of_players_not_muted_while_young() {
    let mut lines = VecDeque::new();
    for k in 0..8u8 {
        lines.push_back(line(&format!("P{k}"), &format!("line {k}"), Some(k % 3), f64::from(k)));
    }
    lines.push_back(line("Server", "restart soon", None, 8.0));
    let none = BTreeSet::new();
    let names = |rows: &[Row]| rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    let rows = riding(&lines, &none, 6, 9.0);
    assert_eq!(names(&rows), ["P3", "P4", "P5", "P6", "P7", "Server"], "the newest six, oldest first");
    let muted: BTreeSet<[u8; 8]> = [[1u8; 8]].into();
    assert_eq!(names(&riding(&lines, &muted, 6, 9.0)), ["P0", "P2", "P3", "P5", "P6", "Server"]);
    let rows = riding(&lines, &none, 6, 15.5);
    assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["line 6", "line 7", "restart soon"]);
    assert!(rows.iter().all(|r| r.by != By::Notice), "the players' and the server's lines are no notices");
    assert!(riding(&lines, &none, 6, 100.0).is_empty());
    let all = |back| names(&open(&lines, ROWS, back, 100.0));
    assert_eq!(all(0).len(), ROWS);
    assert_eq!((all(2).len(), all(2).last().cloned(), all(20)), (7, Some("P6".into()), vec![]));
}

#[test]
fn every_quick_line_has_its_string() {
    assert_eq!(QUICK_KEYS.len(), usize::from(QUICK_LINES));
    let strings: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../../../../../../../assets/fe/strings/eng_us.json")).expect("strings");
    for k in QUICK_KEYS.iter().chain(&["TXT_AVA_QUICK_TYPE", "TXT_AVA_QUICK_TITLE"]) {
        let text = strings.get(*k).unwrap_or_else(|| panic!("{k}"));
        assert!(ssx_net_proto::chat::chat_text(text).is_ok(), "{k}: {text:?} keeps the wire's rule");
    }
}

#[test]
fn a_notice_names_the_mods_switched_off() {
    let names: Vec<String> = ["speed", "<b>x</b>", "c", "d", "e"].iter().map(|s| s.to_string()).collect();
    let shown = |n: &str| crate::game::fe::ava::bounded(n, MOD_NAME_CHARS, None);
    let wrap = crate::text::isolate::wrap;
    assert_eq!(mods_named(&names[..1], shown, None), wrap("speed"));
    let listed = format!("{}, {}, {}, +2 more", wrap("speed"), wrap("?b?x?/b?"), wrap("c"));
    assert_eq!(mods_named(&names, shown, Some("+2 more".into())), listed);
    let long = "m".repeat(64);
    assert_eq!(mods_named(&[long], shown, None).chars().count(), MOD_NAME_CHARS + 2);
    let strings: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../../../../../../../assets/fe/strings/eng_us.json")).expect("strings");
    for k in ["TXT_AVA_CHAT_MODS_OFF", "TXT_AVA_CHAT_MODS_SIM_OFF", "TXT_AVA_CHAT_MODS_MORE"] {
        let text = strings.get(k).unwrap_or_else(|| panic!("{k}"));
        assert_eq!(text.matches("%1s").count(), 1, "{k}: {text:?}");
        assert!(!text.contains("%2"), "{k}: {text:?}");
    }
}

#[test]
fn the_chat_layer_is_on_its_own_layer() {
    let text = include_str!("../../../../../../../../assets/fe/views/ava_chat.json");
    assert_eq!(crate::author::Layout::parse("ava_chat.json", text).expect("the layout").layer, LAYER);
}

#[test]
fn the_launchs_notice_is_said_once_when_the_level_shows_the_layer() {
    let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    fe.ava.session.begin("loopback", Some(4));
    fe.ava.session.launch_notice = Some("a 4% chance of survival".into());
    let none = BTreeSet::new();
    assert!(riding(&fe.ava.session.chat.lines, &none, 4, 12.0).is_empty(), "nothing before the level shows it");
    level_shown(&mut fe, 30.0);
    let rows = riding(&fe.ava.session.chat.lines, &none, 4, 39.5);
    let notice = Row { text: "a 4% chance of survival".into(), ..row(By::Notice, "") };
    assert_eq!(rows, [notice], "a notice row, no sender");
    assert!(riding(&fe.ava.session.chat.lines, &none, 4, 40.5).is_empty(), "gone after its ten seconds");
    level_shown(&mut fe, 60.0);
    let s = &mut fe.ava.session;
    assert_eq!(s.chat.lines.len(), 1, "said once");
    s.launch_notice = Some("again".into());
    s.end();
    assert_eq!(s.launch_notice, None, "a session's end drops it");
}

fn row(by: By, name: &str) -> Row {
    Row {
        id: None,
        channel: None,
        name: name.into(),
        text: String::new(),
        by,
        alpha: 100,
        time: String::new(),
        card: None,
        riders: None,
    }
}

#[test]
fn a_room_s_lines_are_kept_once_in_order() {
    use ssx_ridernet_proto::chat::Room;
    use ssx_ridernet_proto::liveevents::EventId;
    let room = Room { event: EventId::new(7).expect("an id"), heat: None };
    let mut s = crate::game::fe::ava::session::Session { ridernet: true, ..Default::default() };
    let of = |number: u64, from: u8, others: bool| Line {
        room: Some((LineRef { room, line: number }, others)),
        ..line("P", &format!("line {number}"), Some(from), 0.0)
    };
    s.chat.keep_room(of(5, 1, true));
    s.chat.notice("a notice".into(), 0.0);
    for number in [3, 5, 4, 6] {
        s.chat.keep_room(of(number, 1, number != 4));
    }
    let texts =
        |s: &crate::game::fe::ava::session::Session| s.chat.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&s), ["line 3", "line 4", "line 5", "a notice", "line 6"]);
    s.chat.remove_room(5);
    assert_eq!(texts(&s), ["line 3", "line 4", "a notice", "line 6"]);
    for number in 10..120 {
        s.chat.keep_room(of(number, 2, true));
    }
    assert_eq!(s.chat.lines.len(), KEPT);
    s.toggle_mute([2; 8]);
    s.leave_room();
    assert!(s.chat.lines.is_empty() && !s.muted(&[2; 8]), "the next event's room begins with nothing of it");
}

#[test]
fn a_line_fades_in_its_last_half_second() {
    let lines = VecDeque::from([line("P", "hi", Some(1), 0.0)]);
    let alpha = |now: f64| riding(&lines, &BTreeSet::new(), 1, now).first().map(|r| r.alpha);
    assert_eq!([alpha(0.0), alpha(9.5), alpha(9.75), alpha(9.96)], [Some(100), Some(100), Some(50), Some(10)]);
    assert_eq!(alpha(10.0), None);
    let always = open(&lines, 1, 0, 1e9);
    assert_eq!(always.first().map(|r| r.alpha), Some(100));
}

#[test]
fn a_row_is_one_run_and_its_text_no_markup() {
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    let row = |by, name: &str| Row {
        channel: Some(Channel::Event),
        text: "a & <b>".into(),
        alpha: 70,
        ..self::row(by, name)
    };
    let rows = vec![row(By::Player([1; 8]), "<b>P"), row(By::Own, "Seventeen letters"), row(By::Notice, "")];
    let shown = Shown { rows, ..Shown::default() };
    let made = items(&mut loc, &shown);
    let [other, own, notice] = made.as_slice() else { panic!("{made:?}") };
    assert!(other.head.ends_with("&lt;b&gt;P:</font> ") && other.head.contains(OTHER), "{other:?}");
    assert_eq!((other.body.as_str(), other.alpha, other.lines, other.strip), ("a & <b>", 70, RIDE_LINES, 80));
    assert!(own.head.contains("Seventeen letter\u{2026}:") && own.head.contains(OWN), "{own:?}");
    assert_eq!((notice.bar, notice.head.contains('[')), ("mcNotice", false));
    for i in &made {
        let html = format!("{}{}", i.head, i.tail);
        assert_eq!(html.matches("<font").count(), html.matches("</font>").count(), "{html}");
    }
    let foot =
        |left| Foot::Entry { channel: Some(Channel::Event), text: "hi_".into(), left, empty: false, picks: false };
    for (left, counted) in [(41, None), (40, Some(NOTICE)), (10, Some(WARNING))] {
        let shown = Shown { open: true, foot: foot(left), ..shown.clone() };
        let made = items(&mut loc, &shown);
        assert!(made.iter().all(|i| i.strip == 0 && i.lines == 0));
        let entry = made.last().expect("the entry");
        assert_eq!((entry.foot, entry.entry, entry.bar, entry.body.as_str()), (true, true, "mcRide", "hi_"));
        assert_eq!(counted.is_some_and(|c| entry.tail.contains(c)), counted.is_some(), "{entry:?}");
        assert_eq!(entry.tail.contains(&left.to_string()), counted.is_some());
    }
}

#[test]
fn a_cut_name_keeps_its_isolate() {
    let spoken = |t: &str| crate::game::fe::ava::spoken(t, None);
    assert_eq!(short_name(&spoken("Sixteen letters!")), spoken("Sixteen letters!"));
    let cut = short_name(&spoken("Seventeen letters"));
    assert_eq!(crate::text::isolate::strip(&cut), "Seventeen letter\u{2026}");
    assert!(cut.ends_with(crate::text::isolate::CLOSE), "{cut:?}");
}

#[test]
fn a_player_s_text_is_drawn_as_typed() {
    use crate::text::{CharFormat, HtmlOptions, ParaFormat, isolate, read_html};
    let plain = CharFormat {
        face: None,
        size: 360.0,
        color: [1.0; 4],
        letter_spacing: 0.0,
        kerning: false,
        bold: false,
        italic: false,
        underline: false,
        url: None,
        image: None,
    };
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    let typed = [
        "<b>x</b> & <3",
        "I <3 this",
        "Tom & Jerry",
        "&lt;b&gt; &amp;amp; &#60;",
        "<a href=\"http://x\">y</a> <img src='z'><br><p>",
        "</font></font><font size=\"99\">",
    ];
    for text in typed {
        let said = crate::game::fe::ava::spoken(text, None);
        assert_eq!(isolate::strip(&said), text, "every character of it is in the fonts");
        let row = Row { channel: Some(Channel::Event), text: said.clone(), ..self::row(By::Own, &said) };
        let shown = Shown { rows: vec![row], ..Shown::default() };
        let made = items(&mut loc, &shown);
        let html = crate::game::port::feed::row_html(made[0].size.into(), &made[0].head, &made[0].body, &made[0].tail);
        let opts = HtmlOptions { multiline: true, ..HtmlOptions::default() };
        let read = read_html(&html, &plain, &ParaFormat::default(), &opts);
        let [line] = read.paragraphs.as_slice() else { panic!("{html}: {read:?}") };
        let drawn: String = line.runs.iter().map(|r| isolate::strip(&r.text)).collect();
        assert!(drawn.ends_with(&format!(" {}: {text}", short_name(text))), "{text}: {drawn}");
        for r in &line.runs {
            let f = &r.format;
            assert!(!f.bold && !f.italic && !f.underline && f.url.is_none() && f.image.is_none(), "{r:?}");
            assert_eq!(f.size, 20.0 * f32::from(shown.settings.text_size.points()), "the setting's size: {r:?}");
        }
    }
}

#[test]
fn a_pads_ways_into_the_chat() {
    let mut s = crate::game::fe::ava::session::Session::default();
    assert_eq!((s.chat.pad_key(), s.pad_types()), (PadKey::DpadLeft, false));
    s.chat.waiting = true;
    assert_eq!((s.chat.pad_key(), s.pad_types()), (PadKey::DpadLeft, true));
    s.chat.dpad_taken = true;
    assert_eq!(s.chat.pad_key(), PadKey::StickHeld);
    (s.chat.waiting, s.chat.dpad_taken, s.chat.beside) = (false, false, true);
    assert_eq!((s.chat.pad_key(), s.pad_types(), s.chat.stands()), (PadKey::StickHeld, true, true));
    s.chat.narrow = true;
    assert!(s.pad_types() && !s.chat.stands(), "4:3: the panel comes when it is opened");
}

#[test]
fn lines_go_to_the_channel_written_to() {
    let mut chat = Chat::default();
    assert!(chat.channels.offer(&[Channel::Server]) && !chat.channels.offer(&[Channel::Server]));
    assert!(!chat.channels.several() && chat.channels.tabs().is_empty());
    chat.send(ChatOut::Quick(1));
    assert!(chat.channels.offer(&[Channel::Server, Channel::Event]) && chat.channels.several());
    chat.channels.switch(false);
    assert_eq!(chat.channels.tabs(), [(Channel::Server, false), (Channel::Event, true)]);
    chat.channels.get_mut(Channel::Event).expect("offered").hold_until = 5.0;
    assert!(chat.on_ridernet());
    chat.send(ChatOut::Quick(2));
    assert_eq!(chat.take_out(&[Channel::Event, Channel::Heat]), [(Channel::Event, ChatOut::Quick(2))]);
    assert_eq!(chat.take_out(&[Channel::Server]), [(Channel::Server, ChatOut::Quick(1))]);
    chat.channels.offer(&[Channel::Event]);
    assert_eq!(chat.channels.current().map(|o| (o.channel, o.hold_until)), Some((Channel::Event, 5.0)));
    chat.channels.offer(&[Channel::Heat]);
    assert_eq!(chat.channels.current().map(|o| (o.channel, o.hold_until)), Some((Channel::Heat, 0.0)));
    chat.channels.offer(&[]);
    chat.send(ChatOut::Quick(3));
    assert!(chat.take_out(&[Channel::Event, Channel::Heat]).is_empty(), "no channel, nothing sent");
}

#[test]
fn a_view_has_its_channels_lines() {
    let at = |channel, at: f64| Line { channel, ..line("P", &format!("{at}"), Some(1), at) };
    let mut lines = VecDeque::new();
    for k in 0..5 {
        lines.push_back(at(Some(Channel::Global), f64::from(k)));
    }
    lines.push_back(at(Some(Channel::Event), 5.0));
    lines.push_back(at(Some(Channel::Friends), 6.0));
    lines.push_back(at(Some(Channel::Whisper), 7.0));
    lines.push_back(at(None, 8.0));
    let of = |view| {
        let kept = rows::of_view(read(&lines, &BTreeSet::new()), view);
        kept.iter().map(|(l, _)| l.at as u32).collect::<Vec<_>>()
    };
    assert_eq!(of(View::Open(Some(Channel::Global))), [0, 1, 2, 3, 4, 7, 8]);
    assert_eq!(of(View::Open(Some(Channel::Heat))), [5, 7, 8], "the ride's lines are one channel's");
    assert_eq!(of(View::Open(Some(Channel::Friends))), [6, 7, 8]);
    assert_eq!(of(View::Ride(RideLines::Off)), [5, 7, 8]);
    assert_eq!(of(View::Ride(RideLines::Friends)), [5, 6, 7, 8]);
    assert_eq!(of(View::Ride(RideLines::All)), [0, 3, 5, 6, 7, 8], "a Global line every three seconds");
    let view = View::Ride(RideLines::All);
    let busy: Vec<Line> = (0..9).map(|k| at(Some(Channel::Global), f64::from(k) * 3.0)).collect();
    let mut kept: Vec<rows::Kept<'_>> = busy.iter().map(|l| (l, None)).collect();
    kept.insert(0, (&lines[5], None));
    let shown = rows::visible(&kept, view, (IDLE_ROWS, 1e9), 0, 30.0, rows::How::default());
    assert_eq!(shown.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["5", "21", "24"]);
}

#[test]
fn a_typed_line_is_a_line_or_a_command() {
    use commands::read;
    let name = |n: &str| ssx_ridernet_proto::AccountName::try_from(n.to_string()).ok();
    let known = ["Big Elise", "Big", "Ann"];
    assert_eq!(read("hello / there", &known), Command::Line("hello / there"));
    assert_eq!(read("/g  hi you", &known), Command::To(Channel::Global, "hi you"));
    assert_eq!(read("/F", &known), Command::To(Channel::Friends, ""));
    assert_eq!(read("/s go", &known), Command::To(Channel::Server, "go"));
    assert_eq!(read("/r ok", &known), Command::Whisper(None, "ok"));
    assert_eq!(read("/w Zoe hi you", &known), Command::Whisper(name("Zoe"), "hi you"));
    assert_eq!(read("/w big elise hi", &known), Command::Whisper(name("big elise"), "hi"), "a name with a space");
    assert_eq!(read("/w big eli hi", &known), Command::Whisper(name("big"), "eli hi"));
    assert_eq!(read("/w \"A B\" hi", &known), Command::Whisper(name("A B"), "hi"));
    assert_eq!(read("/w Annie", &known), Command::Whisper(name("Annie"), ""), "no other's name begins a word");
    for (text, want) in [("/event", Command::Event), ("/report", Command::Report)] {
        assert_eq!(read(text, &known), want);
    }
    for text in ["/", "/wAnn hi", "/w", "/event now", "/report x", "/what", "/ g hi", "/w \"\" hi"] {
        assert_eq!(read(text, &known), Command::Unknown, "{text}");
    }
    assert_eq!(read("/w \u{e9}\u{e9} hi", &["abc"]), Command::Whisper(name("\u{e9}\u{e9}"), "hi"));
}

#[test]
fn the_drawer_has_tabs_and_closed_it_is_nothing() {
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    for closed in [Shown { menu: true, ..Shown::default() }, Shown { beside: true, ..Shown::default() }] {
        assert!(items(&mut loc, &closed).is_empty(), "{closed:?}");
    }
    let tabs = vec![(Channel::Global, true, 0), (Channel::Friends, false, 3), (Channel::Whisper, false, 0)];
    let open = Shown { menu: true, open: true, tabs, partner: "<b>x".into(), ..Shown::default() };
    let head = items(&mut loc, &open).remove(0).head;
    assert!(head.contains(Channel::Global.colour()) && head.contains(">3</font>"), "{head}");
    assert!(!head.contains("<b>"), "{head}");
}

#[test]
fn the_filter_masks_what_is_shown_and_keeps_what_came() {
    use ssx_ridernet_proto::chat::Room;
    use ssx_ridernet_proto::liveevents::EventId;
    let room = Room { event: EventId::new(7).expect("an id"), heat: None };
    let mut s = crate::game::fe::ava::session::Session { ridernet: true, ..Default::default() };
    let said = crate::text::isolate::wrap("fuck, nice line");
    s.chat.keep(line("Slut", &said, Some(1), 0.0));
    s.chat.keep(line("Server", "f.u.c.k off", None, 0.0));
    s.chat.keep_room(Line { room: Some((LineRef { room, line: 1 }, true)), ..line("P", "Du Arschloch", Some(2), 0.0) });
    s.chat.notice("fuck".into(), 0.0);
    let texts = |filter| {
        let rows = rows::visible(
            &read(&s.chat.lines, &s.muted),
            View::Open(Some(Channel::Server)),
            (ROWS, 10.0),
            0,
            1.0,
            rows::How { times: false, filter },
        );
        rows.into_iter().map(|r| r.text).collect::<Vec<_>>()
    };
    assert_eq!(texts(true), [&*crate::text::isolate::wrap("****, nice line"), "******* off", "Du *********", "fuck"]);
    assert_eq!(texts(false), [&*said, "f.u.c.k off", "Du Arschloch", "fuck"]);
    assert_eq!((&*s.chat.lines[0].text, &*s.chat.lines[0].name), (&*said, "Slut"));
}

#[test]
fn the_ports_own_texts_pass_the_filter() {
    for language in crate::game::loc::Language::ALL {
        for (key, text) in crate::game::port::builtin_strings_in(language).expect("the strings") {
            assert_eq!(word_filter::mask(&text), text, "{language:?} {key}");
        }
    }
}

#[test]
fn the_drawer_stands_over_the_events_box() {
    let view = include_str!("../../../../../../../../assets/fe/views/ava_feedevents.json");
    let view: serde_json::Value = serde_json::from_str(view).expect("the view");
    let children = |k: usize| view["symbols"][k]["children"].as_array().expect("children");
    let y = |k: usize, name: &str| {
        let child = children(k).iter().find(|c| c["instance"] == name).expect("the clip");
        child["y"].as_f64().expect("its place")
    };
    let top = y(1, "mcBox") + y(0, "mcPanel").min(y(0, "mcHomePanel"));
    assert!(BOTTOM_MENU_OVER_EVENTS + 6.0 < top, "{top}");
    const { assert!(TOP_MENU < BOTTOM_MENU_OVER_EVENTS && BOTTOM_MENU_OVER_EVENTS < BOTTOM_MENU) };
}

#[test]
fn the_empty_entry_names_the_picking_key_and_the_picked_lines_keys() {
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
        loc.add_port_string(&key, &text).expect("a port string");
    }
    let event = ssx_ridernet_proto::liveevents::EventId::new(7).expect("an id");
    let id = LineId::RiderNet(1);
    let mut hint = |picks, menu, picked: Option<Row>, picked_joins| {
        let foot = Foot::Entry { channel: Some(Channel::Global), text: "_".into(), left: 200, empty: true, picks };
        let shown = Shown {
            open: true,
            menu,
            picked: picked.as_ref().and_then(|r| r.id),
            picked_joins,
            rows: picked.into_iter().collect(),
            foot,
            ..Shown::default()
        };
        crate::text::isolate::strip(&items(&mut loc, &shown).pop().expect("the entry").tail)
    };
    assert!(!hint(false, true, None, false).contains("Up"), "no line to pick, no key for it");
    assert!(hint(true, true, None, false).contains("Up picks a line, Tab: channel, Esc closes"));
    assert!(hint(true, false, None, false).contains("Enter sends, Up picks a line, Esc closes"));
    let line = |by, card: bool| Some(Row { id: Some(id), card: card.then_some(event), ..row(by, "P") });
    let other = By::Player([1; 8]);
    assert!(hint(true, true, line(other, false), false).contains("Enter opens this message"));
    assert!(hint(true, true, line(other, true), true).contains("Enter: Quick Join, Right: player"));
    assert!(hint(true, true, line(other, true), false).contains("Enter opens this message"));
    let own = hint(true, true, line(By::Own, true), true);
    assert!(own.contains("Enter: Quick Join") && !own.contains("Right"), "{own:?}");
}

#[test]
fn a_cards_last_line_says_what_can_be_done() {
    let mut loc = Localization::empty(crate::game::loc::Language::English);
    for (key, text) in crate::game::port::builtin_strings().expect("the port's strings") {
        loc.add_port_string(&key, &text).expect("a port string");
    }
    let mut last = |state, key| {
        let card = cards::Card { drop: "Drop".into(), facts: ["one".into(), "two".into()], state };
        let lines = cards::markup(&mut loc, &card, key, [TEXT, NOTICE, BUTTON]);
        let last = lines.rsplit("<br>").next().expect("a line");
        last.split(['<', '>']).nth(2).expect("its text").to_string()
    };
    assert_eq!(last(cards::State::Open, Some("F1")), "[ Quick Join (F1) ]");
    assert_eq!(last(cards::State::Open, None), "[ Quick Join ]");
    assert_eq!(last(cards::State::Here, None), "two");
    assert_eq!(last(cards::State::Full, Some("F1")), "This event is full");
    assert_eq!(last(cards::State::Over, None), "This event is over");
}

#[test]
fn a_click_of_the_stick_is_quick_join_and_holding_it_the_chat() {
    let play = |frames: &[(bool, bool, bool)], dt: f32| {
        let mut stick = StickClick::default();
        frames.iter().filter_map(|&(down, went, tilted)| stick.step(down, went, tilted, dt)).collect::<Vec<_>>()
    };
    let (press, hold, up) = ((true, true, false), (true, false, false), (false, false, false));
    let held = |n: usize| [vec![press], vec![hold; n], vec![up; 3]].concat();
    let frame = 1.0 / 60.0;
    assert_eq!(play(&held(6), frame), [StickPress::Clicked]);
    assert_eq!(play(&held(18), frame), [], "0.3 s: let go too soon for the chat, too late for a click");
    assert_eq!(play(&held(40), frame), [StickPress::Held], "once, and no click at its end");
    assert_eq!(play(&[(false, true, false), up], frame), [StickPress::Clicked]);
    assert_eq!(play(&[press, (true, false, true), hold, up], frame), [], "the stick steered");
    let (tilted_press, tilted_hold) = ((true, true, true), (true, false, true));
    assert_eq!(play(&[tilted_press, tilted_hold], 0.5), [], "a spin's click held is no chat");
    assert_eq!(play(&[press, tilted_hold, hold, hold], 0.2), [], "tilted on the way: no chat until it is let go");
    let again = [vec![tilted_press, tilted_hold, up], vec![press], vec![hold; 30]].concat();
    assert_eq!(play(&again, frame), [StickPress::Held], "let go after a spin, then held upright: the chat");
    assert_eq!(play(&[up; 5], frame), []);
}

#[test]
fn the_closed_lines_room_is_the_views_at_every_text_size() {
    use crate::game::fe::ava::chat_settings::{Choice, TextSize};
    let view: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../../../assets/fe/views/ava_chat.json")).expect("the view");
    let symbols = view["symbols"].as_array().expect("symbols");
    let row = symbols.iter().find(|s| s["name"] == "AvaChatLine").expect("the row")["children"].as_array().unwrap();
    let field = row.iter().find(|c| c["instance"] == "txtLine").expect("its text");
    let left = field["x"].as_f64().unwrap() + 2.0;
    assert_eq!(field["text"]["width"].as_f64().unwrap() + 2.0 * left, LINE_WIDTH);
    let feed = &view["logic"]["feeds"][0];
    assert_eq!((feed["gap"].as_f64(), feed["bottom"].as_f64()), (Some(ROW_GAP), Some(BOTTOM)));
    assert_eq!(feed["panel"]["margin"].as_f64(), Some(PANEL_MARGIN));

    let measured = [(TextSize::Small, 206.5), (TextSize::Normal, 230.0), (TextSize::Large, 270.6)];
    for (size, _, _) in TextSize::ALL {
        for banner in ["", "Round 2"] {
            let mut shown = Shown { banner: banner.into(), ..Shown::default() };
            shown.settings.text_size = *size;
            let (lines, panel) = (shown.lines(), shown.panel());
            assert_eq!(f64::from(lines.y1), BOTTOM);
            assert!(lines.y0 >= panel.y0 && lines.y1 <= panel.y1, "{size:?}, {banner:?}: {lines:?} in {panel:?}");
            if let Some((_, high)) = measured.iter().find(|(s, _)| s == size && banner.is_empty()) {
                assert!((f64::from(lines.y1 - lines.y0) - high).abs() < 2.5, "{size:?}: {lines:?}, measured {high}");
            }
        }
    }
}
