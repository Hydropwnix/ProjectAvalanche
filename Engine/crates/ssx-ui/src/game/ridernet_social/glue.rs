use ssx_ridernet_proto::association::MemberId;
use ssx_ridernet_proto::chat::{Body, MAX_LINE_CHARS, Muted};
use ssx_ridernet_proto::social::{GlobalRoom, OpenRequest, Said, SocialLine, To};

use super::Told;
use crate::game::GameUi;
use crate::game::fe::ava::session::chat::channels::Channel;
use crate::game::fe::ava::session::chat::{self, Line, QUICK_KEYS, account_key, cards, people};
use crate::game::fe::ava::social::{Info, Kept, Out, Partner};
use crate::game::fe::ava::{bounded, spoken};
use crate::game::fe::frame_state::FrameState;
use crate::game::fe::screens::id;
use crate::game::fe::{FrontEnd, busy};
use crate::game::friends::manage::{Action, Outcome};
use crate::game::loc::Localization;

// PORT(choice): the game's own for a friend's news, `notification_friendupdate_show` (id 32 of the front end's sounds,
// the table 0x837F3A48), for a whisper alone: a busy Global room makes no sound. The console had no text chat.
const WHISPER_SOUND: i32 = 32;
const SOUND_EVERY_S: f64 = 3.0;

pub(crate) fn muted_text(fe: &FrontEnd, loc: &mut Localization, muted: &Muted) -> String {
    let text = match muted.until.and_then(|t| u64::try_from(t).ok()) {
        Some(t) => {
            let until = ssx_net_proto::operator::Expiry::after(t, Some(0)).describe();
            loc.format("TXT_AVA_RNCHAT_MUTED", &[&until])
        }
        None => loc.text("TXT_AVA_RNCHAT_MUTED_FOREVER"),
    };
    if muted.reason.is_empty() {
        return text;
    }
    format!("{text}: {}", bounded(&muted.reason, ssx_net_proto::chat::MAX_CHAT_CHARS, fe.ava.glyphs.as_ref()))
}

fn receive(fe: &mut FrontEnd, loc: &mut Localization, line: SocialLine, me: ssx_ridernet_proto::EntityId, new: bool) {
    let own = line.from.entity == me;
    let glyphs = fe.ava.glyphs.as_ref();
    let shown = |name: &str| spoken(name, glyphs);
    let (channel, partner) = match &line.to {
        To::Global => (Channel::Global, None),
        To::Friends => (Channel::Friends, None),
        To::Whisper(to) => (Channel::Whisper, Some(if own { to.clone() } else { line.from.clone() })),
    };
    let name = match &partner {
        Some(to) if own => loc.format("TXT_AVA_CHAT_TO", &[&shown(to.name.as_str())]),
        _ => shown(line.from.name.as_str()),
    };
    let partner_name = partner.as_ref().map(|p| shown(p.name.as_str()));
    let (text, card) = match line.said {
        Said::Line(Body::Text(t)) => (bounded(&t, MAX_LINE_CHARS, glyphs), None),
        Said::Line(Body::Quick(i)) => (QUICK_KEYS.get(usize::from(i)).map(|k| loc.text(k)).unwrap_or_default(), None),
        Said::Card(event) => {
            let drop = cards::drop(fe, loc, &event);
            (loc.format("TXT_AVA_CARD_LINE", &[&drop]), Some(event))
        }
    };
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if new { 0.0 } else { (unix - line.at as f64).max(0.0) };
    let key = account_key(line.from.entity);
    let at = fe.time - age;
    let kept = Kept {
        info: Info { number: line.line, partner: partner.clone(), card: card.as_ref().map(|c| c.event) },
        line: Line {
            channel: Some(channel),
            name,
            text,
            from: Some(key),
            who: Some(line.from),
            own,
            at,
            room: None,
            masked: None,
            riders: None,
        },
    };
    let hidden = fe.ava.social.hides(&key);
    let writes_whisper = fe.ava.session.chat.asked
        && fe.ava.session.chat.channels.current().is_some_and(|o| o.channel == Channel::Whisper);
    let social = &mut fe.ava.social;
    if !social.keep(kept) {
        return;
    }
    let shared = card.is_some();
    if let Some(event) = card {
        social.card(*event);
    }
    if let (Some(who), Some(name)) = (partner, partner_name)
        && !hidden
    {
        let to = Partner { member: MemberId::Entity(who.entity), name };
        let same = social.partner.as_ref().is_none_or(|p| match &p.member {
            MemberId::Entity(id) => *id == who.entity,
            MemberId::Name(n) => n.as_str().to_lowercase() == who.name.as_str().to_lowercase(),
        });
        if same || !writes_whisper && !own {
            social.partner = Some(to);
        }
    }
    if new && !own && !hidden {
        social.count_unread(channel, shared);
        if channel == Channel::Whisper && fe.time - fe.ava.social.sounded >= SOUND_EVERY_S {
            fe.ava.social.sounded = fe.time;
            fe.play_sound(WHISPER_SOUND);
        }
    }
    fe.ava.session.chat.dirty = true;
}

impl GameUi {
    pub(crate) fn ridernet_social_frame(&mut self) {
        let ridernet = self.ridernet.get();
        let me = ridernet.me().map(|m| m.id);
        let notifications = ridernet.notifications().clone();
        let Some(fe) = self.fe.as_mut() else { return };
        if self.ridernet_social.account != me {
            self.ridernet_social.account = me;
            fe.ava.social.clear();
            fe.ava.session.chat.dirty = true;
        }
        let kept = &fe.ava.options.kept;
        let wanted = (me.is_some() && kept.ridernet_chat).then(|| OpenRequest {
            global: kept.chat.global,
            friends: true,
            whispers: kept.chat.whispers.into(),
        });
        let clock = self.ridernet_chat_clock;
        let told = self.ridernet_social.frame(ridernet.online(), &notifications, me.is_some(), wanted, clock);
        for item in told {
            self.ridernet_told(item);
        }
        self.ridernet_social_out();
    }

    fn ridernet_told(&mut self, item: Told) {
        let (Some(fe), Some(me)) = (self.fe.as_mut(), self.ridernet_social.account) else { return };
        let (loc, now) = (&mut self.loc, fe.time);
        let mut key = None;
        let refused = matches!(
            item,
            Told::TooFast(_)
                | Told::Busy(_)
                | Told::Cooldown(_)
                | Told::Muted(_)
                | Told::Off
                | Told::NoEvent
                | Told::NotSent
        );
        match item {
            Told::Room(room) => {
                let there = room == GlobalRoom::In;
                if fe.ava.social.global && !there {
                    fe.ava.social.leave_global();
                }
                let whispers = fe.ava.options.kept.chat.whispers;
                let social = &mut fe.ava.social;
                (social.on, social.global, social.friends) = (true, there, true);
                social.whispers = whispers != crate::game::fe::ava::chat_settings::WhispersFrom::Off;
                let full = room == GlobalRoom::Full;
                if full && !social.full {
                    key = Some("TXT_AVA_CHAT_GLOBAL_FULL");
                }
                social.full = full;
                fe.ava.session.chat.dirty = true;
            }
            Told::Closed => {
                fe.ava.social.close();
                fe.ava.session.chat.dirty = true;
            }
            Told::Line(line) => {
                let card = matches!(&line.said, Said::Card(e) if Some(e.event) == fe.ava.social.posting);
                if card && line.from.entity == me {
                    cards::posted(fe, loc, None);
                }
                receive(fe, loc, line, me, true);
            }
            Told::Recent(line) => receive(fe, loc, line, me, false),
            Told::Removed(line) => {
                fe.ava.social.remove(line);
                fe.ava.session.chat.dirty = true;
            }
            Told::TooFast(ms) => chat::flood(fe, loc, &[Channel::Global, Channel::Friends, Channel::Whisper], ms),
            Told::Busy(ms) => {
                let text = loc.format("TXT_AVA_RNCHAT_BUSY", &[&ms.div_ceil(1000).max(1).to_string()]);
                fe.ava.session.chat.notice(text, now);
            }
            Told::Cooldown(ms) => {
                let wait = f64::from(ms) / 1000.0;
                fe.ava.social.share_from = now + wait;
                let text = loc.format("TXT_AVA_CARD_AGAIN", &[&cards::wait_text(wait)]);
                fe.ava.session.chat.notice(text, now);
            }
            Told::Muted(muted) => {
                let text = muted_text(fe, loc, &muted);
                fe.ava.session.chat.notice(text, now);
            }
            Told::Off => key = Some("TXT_AVA_RNCHAT_OFF"),
            Told::NotReached => key = Some("TXT_AVA_CHAT_NOT_REACHED"),
            Told::NoEvent => key = Some("TXT_AVA_CARD_NONE"),
            Told::NotSent => key = Some("TXT_AVA_RNCHAT_NOT_SENT"),
            Told::Cards(asked, answer) => {
                fe.ava.social.cards_answered(&asked, answer);
                fe.ava.session.chat.dirty = true;
            }
            Told::Blocks(list) => {
                fe.ava.social.blocked = list.blocked;
                fe.ava.session.chat.dirty = true;
                self.fe_call(people::blocked_changed);
            }
            Told::Blocked(who) => Self::name_notice(fe, loc, "TXT_AVA_PLAYER_BLOCKED", who.name.as_str()),
            Told::Unblocked(who) => Self::name_notice(fe, loc, "TXT_AVA_PLAYER_UNBLOCKED", who.name.as_str()),
            Told::BlockFull => key = Some("TXT_AVA_PLAYER_BLOCK_FULL"),
            Told::BlockFailed => key = Some("TXT_AVA_PLAYER_BLOCK_FAILED"),
            Told::Asked(who, end) => {
                if end.is_ok() {
                    fe.ava.social.asked.insert(who.entity);
                }
                let outcome = Outcome { action: Action::Request(MemberId::Entity(who.entity)), end };
                let name = spoken(who.name.as_str(), fe.ava.glyphs.as_ref());
                let text = crate::game::fe::ridernet::friend_card::described(&outcome, &name, loc);
                fe.ava.session.chat.notice(text, now);
            }
            Told::Reported(who) => {
                fe.ava.social.muted.insert(account_key(who.entity));
                fe.ava.session.chat.dirty = true;
                let name = who.name.as_str().to_string();
                Self::name_notice(fe, loc, "TXT_AVA_RNCHAT_REPORTED", &name);
                self.fe_call(|fe, env| {
                    people::reported(fe, env, true);
                });
            }
            Told::ReportGone | Told::ReportLimit | Told::ReportFailed => {
                key = Some(match item {
                    Told::ReportGone => "TXT_AVA_RNCHAT_REPORT_GONE",
                    Told::ReportLimit => "TXT_AVA_RNCHAT_REPORT_LIMIT",
                    _ => "TXT_AVA_REPORT_FAILED",
                });
                self.fe_call(|fe, env| {
                    people::reported(fe, env, false);
                });
            }
        }
        if let (Some(key), Some(fe)) = (key, self.fe.as_mut()) {
            let text = self.loc.text(key);
            fe.ava.session.chat.notice(text, now);
        }
        if let Some(fe) = self.fe.as_mut().filter(|_| refused) {
            let why = fe.ava.session.chat.lines.back().map(|l| l.text.clone());
            cards::posted(fe, &mut self.loc, Some(why.as_deref().unwrap_or_default()));
        }
    }

    fn name_notice(fe: &mut FrontEnd, loc: &mut Localization, key: &str, name: &str) {
        let text = loc.format(key, &[&spoken(name, fe.ava.glyphs.as_ref())]);
        let now = fe.time;
        fe.ava.session.chat.notice(text, now);
    }

    fn ridernet_social_out(&mut self) {
        let Some(fe) = self.fe.as_mut() else { return };
        let out = std::mem::take(&mut fe.ava.social.out);
        let due = if fe.ava.session.chat.is_open() { fe.ava.social.cards_due(fe.time) } else { Vec::new() };
        let ridernet = self.ridernet.get();
        let mut told = Vec::new();
        for out in out {
            let (sent, failed) = match out {
                Out::Say(request) => (self.ridernet_social.say(ridernet.online(), &request), Told::NotSent),
                Out::Report(request, who) => {
                    (self.ridernet_social.report(ridernet.online(), &request, who), Told::ReportFailed)
                }
                Out::Block(who, on) => (self.ridernet_social.block(ridernet.online(), who, on), Told::BlockFailed),
                Out::Befriend(who) => (self.ridernet_social.befriend(ridernet.online(), who), Told::NotSent),
                Out::Page(who) => {
                    ridernet.open_page(&ssx_core::ridernet::player_page(who.name.as_str()));
                    continue;
                }
            };
            told.extend((!sent).then_some(failed));
        }
        if !due.is_empty() {
            self.ridernet_social.read_cards(ridernet.online(), due);
        }
        for item in told {
            self.ridernet_told(item);
        }
    }

    // PORT(choice): in every menu but the start screen, "While You Were Away", the reconnect screen and the loading
    // screen, whose pictures and questions are the whole screen. The console had no text chat.
    pub(crate) fn chat_in_menus(&self, up: bool) -> bool {
        let Some(fe) = self.fe.as_ref() else { return false };
        let bare = matches!(fe.screen, 0 | id::BOOT | id::WELCOME_HUB | id::FE_RECONNECT | id::LOADING);
        let settled = up || !self.nav.busy() && !self.views_loading();
        fe.frame_state == FrameState::FrontEnd
            && fe.busy.counts[busy::LEVEL] == 0
            && fe.launch.is_none()
            && !fe.in_drop
            && !bare
            && !fe.movie_queued()
            && !fe.ava.intro.covers()
            && !fe.ava.name_prompt.waiting()
            && settled
    }
}
