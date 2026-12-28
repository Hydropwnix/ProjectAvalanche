use ssx_ridernet_proto::association::{ListMember, MemberId};
use ssx_ridernet_proto::chat::Room;
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::social::{Person, ReportRequest, Why};

use super::rows::{self, LineId, View};
use super::{DP_QUICK, DP_QUICK_INDEX, DP_QUICK_ITEMS, QUICK_CLOSE, QUICK_OPEN};
use crate::game::fe::ava::social::{Out, Partner};
use crate::game::fe::ava::spoken;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::loc::Localization;

// PORT(choice): 8, what the list shows without scrolling; an older line is picked in the chat itself. The console had
// no text chat.
const PICKED: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
    pub name: String,
    pub key: [u8; 8],
    pub person: Option<Person>,
    pub own: bool,
    pub said: Option<(Option<Room>, u64)>,
    pub text: String,
    pub card: Option<EventId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Join(EventId),
    Profile,
    Befriend,
    Asked,
    Friends,
    Invite(EventId),
    Whisper,
    Mute,
    Unmute,
    Block,
    Unblock,
    Report,
}

impl Choice {
    fn key(self) -> &'static str {
        match self {
            Choice::Join(_) => "TXT_AVA_PLAYER_JOIN",
            Choice::Profile => "TXT_AVA_PLAYER_PROFILE",
            Choice::Befriend => "TXT_AVA_PLAYER_BEFRIEND",
            Choice::Asked => "TXT_AVA_PLAYER_ASKED",
            Choice::Friends => "TXT_AVA_PLAYER_FRIENDS",
            Choice::Invite(_) => "TXT_AVA_PLAYER_INVITE",
            Choice::Whisper => "TXT_AVA_PLAYER_WHISPER",
            Choice::Mute => "TXT_AVA_PLAYER_MUTE",
            Choice::Unmute => "TXT_AVA_PLAYER_UNMUTE",
            Choice::Block => "TXT_AVA_PLAYER_BLOCK",
            Choice::Unblock => "TXT_AVA_PLAYER_UNBLOCK",
            Choice::Report => "TXT_AVA_PLAYER_REPORT",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Lines { lines: Vec<Subject>, report: bool },
    Player(Subject, Vec<Choice>),
    Block(Subject),
    Reasons(Subject),
    Reported { of: Subject, done: bool },
    Blocked(Vec<ListMember>),
}

pub type ListRow = (String, bool);

fn subjects(fe: &FrontEnd) -> Vec<(LineId, Subject)> {
    let channel = fe.ava.session.chat.channels.current().map(|o| o.channel);
    let filter = fe.ava.options.kept.chat.word_filter;
    let lines = rows::of_view(rows::read(fe), View::Open(channel));
    let subject = |&(l, info): &rows::Kept<'_>| {
        let (id, key) = (rows::id(l, info)?, l.from?);
        let said = match (info, l.room) {
            (Some(i), _) => Some((None, i.number)),
            (None, Some((line, typed))) => typed.then_some((Some(line.room), line.line)),
            (None, None) => None,
        };
        let card = info.and_then(|i| i.card);
        Some((
            id,
            Subject {
                name: if l.own { String::new() } else { l.name.clone() },
                key,
                person: l.who.clone(),
                own: l.own,
                said: said.filter(|_| !l.own),
                text: l.shown(filter).to_string(),
                card,
            },
        ))
    };
    lines.iter().rev().filter_map(subject).collect()
}

pub fn names(fe: &FrontEnd) -> Vec<String> {
    let session = fe.ava.session.chat.lines.iter();
    let lines = session.chain(fe.ava.social.lines.iter().map(|k| &k.line)).filter_map(|l| l.who.as_ref());
    let friends = fe.friends.lists.friends.iter().flat_map(|l| l.iter());
    lines.map(|p| p.name.as_str().to_string()).chain(friends.map(|m| m.name.as_str().to_string())).collect()
}

pub fn open_line(fe: &mut FrontEnd, env: &mut FeEnv, id: LineId) -> bool {
    let Some((_, subject)) = subjects(fe).into_iter().find(|(k, _)| *k == id) else { return false };
    open_player(fe, env, subject);
    true
}

pub fn open_lines(fe: &mut FrontEnd, env: &mut FeEnv, report: bool) {
    let all = subjects(fe).into_iter().map(|(_, s)| s);
    let lines: Vec<Subject> = all.filter(|s| !report || s.said.is_some()).take(PICKED).collect();
    if lines.is_empty() {
        let key = if report { "TXT_AVA_RNCHAT_REPORT_NONE" } else { "TXT_AVA_CHAT_PICK_NONE" };
        close(fe, env);
        let (now, text) = (fe.time, env.loc.text(key));
        fe.ava.session.chat.notice(text, now);
        return;
    }
    show(fe, env, Mode::Lines { lines, report });
}

pub fn open_blocked(fe: &mut FrontEnd, env: &mut FeEnv) {
    let blocked = fe.ava.social.blocked.clone();
    show(fe, env, Mode::Blocked(blocked));
}

fn open_player(fe: &mut FrontEnd, env: &mut FeEnv, of: Subject) {
    let choices = choices(fe, env, &of);
    show(fe, env, Mode::Player(of, choices));
}

fn show(fe: &mut FrontEnd, env: &mut FeEnv, mode: Mode) {
    fe.ava.session.quick.mode = Some(mode);
    if fe.ava.session.quick.active {
        fe.publish.extend([DP_QUICK.into(), DP_QUICK_ITEMS.into(), DP_QUICK_INDEX.into()]);
    } else {
        env.nav_events.push(QUICK_OPEN.into());
    }
}

fn close(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.ava.session.quick.active {
        env.nav_events.push(QUICK_CLOSE.into());
    }
}

fn invitation(fe: &FrontEnd, env: &FeEnv, friend: bool) -> Option<EventId> {
    let (cache, now) = (&*env.live_events.0, env.live_events.1);
    let me = env.ridernet.me()?;
    let current = fe.friend_events.current.and_then(|event| cache.get(event));
    let made = cache.entries.iter().filter(|e| e.name == me.name.as_str());
    let open = |e: &&crate::game::liveevents::cache::Entry| now < e.ends_at && (friend || e.open_to_all());
    current.into_iter().chain(made).find(open).map(|e| e.event)
}

// PORT(choice): the order View Profile, Add Friend, Invite, Whisper, Mute, Block, Report, the safe ones first and the
// focus never on Block or Report; a row that does not apply is left out, but a friendship keeps its row and says how it
// stands. A shared event's Join is the first row of its line's popup, where the focus starts. A dedicated server's
// player has no RiderNet account the port knows of, so only Mute applies. The console had no text chat.
fn choices(fe: &FrontEnd, env: &FeEnv, of: &Subject) -> Vec<Choice> {
    let social = &fe.ava.social;
    let mut out: Vec<Choice> = of
        .card
        .filter(|c| social.cards.get(c).is_some_and(|c| c.open && !c.full))
        .map(Choice::Join)
        .into_iter()
        .collect();
    if of.own {
        return out;
    }
    if let Some(who) = &of.person {
        let id = who.entity.get();
        let friend = fe.friends.lists.is_friend(id);
        let blocked = social.blocks(who.entity);
        out.push(Choice::Profile);
        let sent = fe.friends.manage.sent.iter().flatten().any(|m| m.entity == who.entity);
        out.push(match (friend, sent || social.asked.contains(&who.entity)) {
            (true, _) => Choice::Friends,
            (false, true) => Choice::Asked,
            (false, false) => Choice::Befriend,
        });
        if !blocked && social.on {
            out.extend(invitation(fe, env, friend).map(Choice::Invite));
            if social.whispers {
                out.push(Choice::Whisper);
            }
        }
        out.push(mute(fe, of));
        out.push(if blocked { Choice::Unblock } else { Choice::Block });
    } else {
        out.push(mute(fe, of));
    }
    out.extend(of.said.map(|_| Choice::Report));
    out
}

fn mute(fe: &FrontEnd, of: &Subject) -> Choice {
    let muted = fe.ava.session.muted(&of.key) || fe.ava.social.muted.contains(&of.key);
    if muted { Choice::Unmute } else { Choice::Mute }
}

pub fn pick(fe: &mut FrontEnd, env: &mut FeEnv, n: usize) {
    let Some(mode) = fe.ava.session.quick.mode.clone() else { return };
    match mode {
        Mode::Lines { lines, report } => match lines.into_iter().nth(n) {
            Some(of) if report => show(fe, env, Mode::Reasons(of)),
            Some(of) => open_player(fe, env, of),
            None => close(fe, env),
        },
        Mode::Player(of, choices) => match choices.get(n) {
            Some(&choice) => chosen(fe, env, of, choice),
            None => close(fe, env),
        },
        Mode::Block(of) => {
            if n == 0
                && let Some(who) = of.person.clone()
            {
                fe.ava.social.out.push(Out::Block(who, true));
            }
            close(fe, env);
        }
        Mode::Reasons(of) => {
            let (Some(&why), Some((room, line)), Some(who)) = (Why::ALL.get(n), of.said, of.person.clone()) else {
                return close(fe, env);
            };
            fe.ava.social.out.push(Out::Report(ReportRequest { room, line, why }, who));
            show(fe, env, Mode::Reported { of, done: false });
        }
        Mode::Reported { of, done } => {
            let blocks = done && n == 0 && of.person.as_ref().is_some_and(|p| !fe.ava.social.blocks(p.entity));
            if blocks { show(fe, env, Mode::Block(of)) } else { close(fe, env) }
        }
        Mode::Blocked(list) => {
            if let Some(m) = list.into_iter().nth(n) {
                fe.ava.social.out.push(Out::Block(Person { entity: m.entity, name: m.name }, false));
            }
        }
    }
}

fn chosen(fe: &mut FrontEnd, env: &mut FeEnv, of: Subject, choice: Choice) {
    fe.note(format!("chat: the popup's {choice:?}"));
    let social = &mut fe.ava.social;
    match (choice, of.person.clone()) {
        (Choice::Join(event), _) => {
            close(fe, env);
            fe.ava.session.chat.again = false;
            super::cards::quick_join(fe, event);
        }
        (Choice::Profile, Some(who)) => {
            social.out.push(Out::Page(who));
            close(fe, env);
        }
        (Choice::Befriend, Some(who)) => {
            social.out.push(Out::Befriend(who));
            close(fe, env);
        }
        (Choice::Invite(event), Some(who)) => {
            super::cards::invite(fe, event, &who);
            close(fe, env);
        }
        (Choice::Whisper, Some(who)) => {
            let partner = Partner { member: MemberId::Entity(who.entity), name: of.name };
            close(fe, env);
            super::whisper_to(fe, partner);
            fe.ava.session.chat.again = true;
        }
        (Choice::Mute | Choice::Unmute, person) => {
            let was = fe.ava.session.muted(&of.key);
            if person.is_none() || was {
                fe.ava.session.toggle_mute(of.key);
            }
            if person.is_some() && (!was || fe.ava.social.muted.contains(&of.key)) {
                fe.ava.social.toggle_mute(of.key);
            }
            fe.ava.session.chat.dirty = true;
            let key = if choice == Choice::Mute { "TXT_AVA_PLAYER_MUTED" } else { "TXT_AVA_PLAYER_UNMUTED" };
            let (now, text) = (fe.time, env.loc.format(key, &[&of.name]));
            fe.ava.session.chat.notice(text, now);
            close(fe, env);
        }
        (Choice::Block, Some(_)) => show(fe, env, Mode::Block(of)),
        (Choice::Unblock, Some(who)) => {
            social.out.push(Out::Block(who, false));
            close(fe, env);
        }
        (Choice::Report, Some(_)) => show(fe, env, Mode::Reasons(of)),
        _ => {}
    }
}

pub fn back(fe: &mut FrontEnd, env: &mut FeEnv) -> bool {
    match fe.ava.session.quick.mode.clone() {
        Some(Mode::Block(of) | Mode::Reasons(of)) => open_player(fe, env, of),
        _ => return false,
    }
    true
}

pub fn reported(fe: &mut FrontEnd, env: &mut FeEnv, taken: bool) -> bool {
    let Some(Mode::Reported { of, done: false }) = fe.ava.session.quick.mode.clone() else { return false };
    if taken {
        show(fe, env, Mode::Reported { of, done: true })
    } else {
        close(fe, env)
    }
    true
}

pub fn blocked_changed(fe: &mut FrontEnd, env: &mut FeEnv) {
    if matches!(fe.ava.session.quick.mode, Some(Mode::Blocked(_))) {
        open_blocked(fe, env);
    }
}

pub fn made(fe: &FrontEnd, loc: &mut Localization, mode: &Mode) -> (String, String, Vec<ListRow>) {
    let names = |m: &ListMember| spoken(m.name.as_str(), fe.ava.glyphs.as_ref());
    let on = |text: String| (text, true);
    match mode {
        Mode::Lines { lines, report } => {
            let title = if *report { "TXT_AVA_RNCHAT_REPORT_TITLE" } else { "TXT_AVA_CHAT_PICK_TITLE" };
            let line = |s: &Subject| match (s.own, s.name.is_empty()) {
                (true, _) | (_, true) => s.text.clone(),
                _ => format!("{}: {}", s.name, s.text),
            };
            (loc.text(title), String::new(), lines.iter().map(|s| on(line(s))).collect())
        }
        Mode::Player(of, choices) => {
            let state = |c: &Choice| (loc.text(c.key()), !matches!(c, Choice::Asked | Choice::Friends));
            let rows = choices.iter().map(state).collect();
            let title = if of.own { loc.text("TXT_AVA_CARD_YOURS") } else { of.name.clone() };
            (title, of.text.clone(), rows)
        }
        Mode::Block(of) => {
            let rows = vec![on(loc.text("TXT_AVA_PLAYER_BLOCK_YES")), on(loc.text("TXT_AVA_PLAYER_BLOCK_NO"))];
            let friend = of.person.as_ref().is_some_and(|p| fe.friends.lists.is_friend(p.entity.get()));
            let note = if friend { "TXT_AVA_PLAYER_BLOCK_NOTE_FRIEND" } else { "TXT_AVA_PLAYER_BLOCK_NOTE" };
            (loc.format("TXT_AVA_PLAYER_BLOCK_ASK", &[&of.name]), loc.text(note), rows)
        }
        Mode::Reasons(of) => {
            let rows = Why::ALL.iter().map(|w| on(loc.text(why_key(*w)))).collect();
            (loc.format("TXT_AVA_REPORT_WHY", &[&of.name]), of.text.clone(), rows)
        }
        Mode::Reported { of, done } => {
            let note = loc.text(if *done { "TXT_AVA_REPORT_THANKS" } else { "TXT_AVA_REPORT_SENDING" });
            let blocks = *done && of.person.as_ref().is_some_and(|p| !fe.ava.social.blocks(p.entity));
            let block = blocks.then(|| on(loc.text("TXT_AVA_PLAYER_BLOCK")));
            let rows = block.into_iter().chain([on(loc.text("TXT_AVA_QUICK_CLOSE"))]).collect();
            (loc.text("TXT_AVA_REPORT_TITLE"), note, rows)
        }
        Mode::Blocked(list) => {
            let note = if list.is_empty() { "TXT_AVA_BLOCKED_NONE" } else { "TXT_AVA_BLOCKED_NOTE" };
            (loc.text("TXT_AVA_OPTIONS_BLOCKED"), loc.text(note), list.iter().map(|m| on(names(m))).collect())
        }
    }
}

fn why_key(why: Why) -> &'static str {
    match why {
        Why::Insults => "TXT_AVA_REPORT_INSULTS",
        Why::Hate => "TXT_AVA_REPORT_HATE",
        Why::Threats => "TXT_AVA_REPORT_THREATS",
        Why::Spam => "TXT_AVA_REPORT_SPAM",
        Why::Other => "TXT_AVA_REPORT_OTHER",
    }
}

#[cfg(test)]
mod tests;
