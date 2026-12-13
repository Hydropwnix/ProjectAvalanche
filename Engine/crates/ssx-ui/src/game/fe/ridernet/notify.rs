use std::collections::VecDeque;

use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::loc::Localization;

pub const DP: &str = "dp_notification_data";

pub const KIND_BADGE: u32 = 0x14;
pub const KIND_GEOTAG: u32 = 0xE;
pub const KIND_MUSIC: u32 = 0x17;
pub const QUEUE_MAX: usize = 25;
pub const MUSIC_DELAY: f32 = 0.5;

// PORT(choice): the port's notices show as the docks' generic notification (style 0: the gamer picture, the header, the
// body; the rider's icon as the picture, the game's generic notification icon for a display notice), non-actionable,
// taken by request 1 as types 7/0xE/0x10/0x14/0x17 are, 6 s, the generic sounds 0x1E/0x1F; a best not kept is held
// until the next dock asks (the results' DockPostGame, not the ride's dock that unloads with the switch), a display
// notice is queued at once for the dock showing or the next one; a design choice to review; the game has no such
// notice (port feature).
pub const KIND_PORT: u32 = 0x100;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notification {
    pub kind: u32,
    pub id: i32,
    pub title: String,
    pub message: String,
    pub icon: String,
}

#[derive(Clone, Debug, Default)]
pub struct Notifications {
    pub queue: VecDeque<Notification>,
    pub current: Option<Notification>,
    pub request: u32,
    pub expanded: bool,
    pub live: bool,
    next_id: i32,
    held: Vec<Notification>,
    music_timer: f32,
    selections_seen: Option<u32>,
    pub song: Option<ssx_assets::musicbox::NowPlaying>,
    pub song_card_held: bool,
}

pub fn style(kind: u32) -> i32 {
    match kind {
        10 | 0xB => 2,
        0x11 => 3,
        0x14 => 1,
        _ => 0,
    }
}

pub fn display_time(kind: u32) -> i32 {
    match kind {
        1 | 4 | 6 | 7 | 0xB | 0xC | 0xD | 0x13 | 0x15 | 0x18 => 10000,
        0x14 | 0x16 | 0x17 => 3000,
        _ => 6000,
    }
}

pub fn sounds(kind: u32) -> (i32, i32) {
    match kind {
        1 | 3 | 4 | 0x13 => (0x20, 0x21),
        8 => (0x22, 0x23),
        9..=0xB => (0x24, 0x25),
        0xE..=0x11 => (0x26, 0x27),
        0x14 => (0x1A, 0x1B),
        0x16 => (0x1C, 0x1D),
        _ => (0x1E, 0x1F),
    }
}

pub fn actionable(kind: u32) -> bool {
    matches!(kind, 2 | 3 | 4 | 6 | 8 | 9 | 10 | 0xC | 0xD | 0xF | 0x13 | 0x15)
}

impl Notifications {
    pub fn push(&mut self, mut n: Notification) {
        n.id = self.next_id;
        self.next_id += 1;
        self.queue.push_back(n);
        while self.queue.len() > QUEUE_MAX {
            self.queue.pop_front();
        }
    }

    pub fn music_selected(&mut self) {
        self.music_timer = MUSIC_DELAY;
    }

    pub fn now_playing_step(&mut self, dt: f32) -> Option<ssx_assets::musicbox::NowPlaying> {
        if self.music_timer <= 0.0 {
            return None;
        }
        self.music_timer -= dt;
        if self.music_timer > 0.0 {
            return None;
        }
        // PORT(choice): while a package holds the game's own card off (`music.hideGameCard`, it shows its own) the
        // timer's end is taken as the query's no-answer (armed again 0.5 s later, as 0x8245553C does), so the card of
        // the song then playing comes once no package holds it; the console had no packages.
        let song = self.song.clone().filter(|_| !self.song_card_held);
        self.music_timer = if song.is_some() { 0.0 } else { MUSIC_DELAY };
        song
    }

    pub fn music_selections(&mut self, count: u32) {
        if self.selections_seen.replace(count).is_some_and(|seen| seen != count) {
            self.music_selected();
        }
    }

    pub fn hold(&mut self, n: Notification) {
        self.held.push(n);
        if self.held.len() > QUEUE_MAX {
            self.held.remove(0);
        }
    }

    pub fn set_request(&mut self, n: u32) {
        self.request = n;
        if n != 0 {
            for h in std::mem::take(&mut self.held) {
                self.push(h);
            }
        }
    }

    fn take(&mut self) -> Option<Notification> {
        let all = match self.request {
            1 => false,
            2 => true,
            _ => return None,
        };
        let i = self.queue.iter().position(|n| all || matches!(n.kind, 7 | 0xE | 0x10 | 0x14 | 0x17 | KIND_PORT))?;
        self.queue.remove(i)
    }
}

pub fn post_badge(fe: &mut FrontEnd, loc: &mut Localization, b: &ssx_assets::career::profile::BadgeText) {
    let n = Notification {
        kind: KIND_BADGE,
        id: 0,
        title: loc.text(&b.title),
        message: loc.text(&b.description),
        icon: b.icon.clone(),
    };
    fe.note(format!("notification: badge {} ({})", b.name, n.title));
    fe.notifications.push(n);
}

pub const GEOTAG_ICON: &str = "assets\\notificationIcons\\notification_geotag.dds";

pub const GENERIC_ICON: &str = "assets\\notificationIcons\\generic.dds";

pub fn ride_icons(rules: &ssx_assets::career::profile::Rules) -> Vec<String> {
    let own = [GEOTAG_ICON.to_string(), GENERIC_ICON.to_string(), MUSIC_ICON.to_string()];
    rules.badge_texts.values().map(|b| b.icon.clone()).chain(own).collect()
}

pub fn post_geotag(fe: &mut FrontEnd, loc: &mut Localization, value: i64, collected: usize, total: usize) {
    let title = loc.text("TXT_NOTIFY_GEOTAG_COLLECTED_TITLE");
    let money = loc.currency(value, true);
    let count = loc.int(collected as i64);
    let of = loc.int(total as i64);
    let message = loc.format("TXT_NOTIFY_GEOTAG_OFFLINE_COLLECTED_BODY", &[&money, &count, &of]);
    let n = Notification { kind: KIND_GEOTAG, id: 0, title, message, icon: GEOTAG_ICON.into() };
    fe.note(format!("notification: geotag collected ({value} credits, {collected} of {total})"));
    fe.notifications.push(n);
}

pub fn post_best_not_kept(
    fe: &mut FrontEnd,
    loc: &mut Localization,
    why: ssx_assets::career::profile::BestNotKept,
    icon: &str,
) {
    use ssx_assets::career::profile::BestNotKept;
    let body = match why {
        BestNotKept::ModStateFull => "TXT_AVA_BEST_NOT_KEPT_FULL",
        BestNotKept::NoEventId => "TXT_AVA_BEST_NOT_KEPT_NO_ID",
    };
    let n = Notification {
        kind: KIND_PORT,
        id: 0,
        title: loc.text("TXT_AVA_BEST_NOT_KEPT_TITLE"),
        message: loc.text(body),
        icon: icon.to_string(),
    };
    fe.note(format!("notification: best not kept ({why:?}), held for the next dock that asks"));
    fe.notifications.hold(n);
}

pub fn post_display_fallback(fe: &mut FrontEnd, loc: &mut Localization, to_window: bool) {
    let body = if to_window { "TXT_AVA_DISPLAY_TO_WINDOW" } else { "TXT_AVA_DISPLAY_TO_BORDERLESS" };
    let n = Notification {
        kind: KIND_PORT,
        id: 0,
        title: loc.text("TXT_AVA_DISPLAY_FALLBACK_TITLE"),
        message: loc.text(body),
        icon: GENERIC_ICON.into(),
    };
    fe.note(format!("notification: a display mode taken out (a window instead: {to_window})"));
    fe.notifications.push(n);
}

pub const KIND_HINT: u32 = 0x18;

pub fn post_hint(fe: &mut FrontEnd, loc: &mut Localization, r: &crate::game::fe::hint::Record) {
    let page = r.pages.first().cloned().unwrap_or_default();
    let n = Notification {
        kind: KIND_HINT,
        id: 0,
        title: loc.text(&r.title),
        message: loc.text(&page.body),
        icon: page.images[0].clone(),
    };
    fe.note(format!("notification: tutorial hint {:#010x} ({})", r.key, n.title));
    fe.notifications.push(n);
}

pub const MUSIC_ICON: &str = "assets\\notificationIcons\\music.dds";

fn info_text(text: &str, size: usize) -> String {
    let mut out = String::new();
    for c in text.chars().take(0x7F) {
        let unit = u32::from(c) & 0xFFFF;
        if unit == 0 {
            break;
        }
        // PORT(choice): a unit in U+D800…U+DFFF (a character past U+FFFF whose low 16 bits fall there) becomes
        // U+FFFD; a Rust string holds no lone surrogate. The console wrote the unit's three-byte form (0x82FEE774).
        let c = char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER);
        if out.len() + c.len_utf8() >= size {
            break;
        }
        out.push(c);
    }
    out
}

fn record_text(text: &str, max: usize) -> String {
    use crate::text::isolate;
    let (mut out, mut bytes, mut open) = (String::new(), 0, 0usize);
    for c in text.chars() {
        if isolate::is_mark(c) {
            open = if c == isolate::OPEN { open + 1 } else { open.saturating_sub(1) };
            out.push(c);
            continue;
        }
        // PORT(choice): the cut keeps whole characters (a Rust string holds no partial one); the console's cut at the
        // byte (0x8239E980) could keep the first bytes of a character the text field then shows as it may.
        if bytes + c.len_utf8() > max {
            break;
        }
        bytes += c.len_utf8();
        out.push(c);
    }
    out.extend(std::iter::repeat_n(isolate::CLOSE, open));
    out
}

pub fn song_notification(
    loc: &mut Localization,
    glyphs: Option<&std::collections::BTreeSet<char>>,
    song: &ssx_assets::musicbox::NowPlaying,
) -> Notification {
    let artist = crate::game::fe::ava::shown(&info_text(&song.artist, 0x32), glyphs);
    let title = crate::game::fe::ava::shown(&info_text(&song.title, 0xFA), glyphs);
    Notification {
        kind: KIND_MUSIC,
        id: 0,
        title: record_text(&loc.format("TXT_NOTIFICATON_SONG_ARTIST", &[&artist]), 0x31),
        message: record_text(&loc.format("TXT_NOTIFICATION_SONG_TITLE", &[&title]), 0xF9),
        icon: MUSIC_ICON.into(),
    }
}

pub fn now_playing_update(fe: &mut FrontEnd, loc: &mut Localization, dt: f32) {
    if let Some(song) = fe.notifications.now_playing_step(dt) {
        let n = song_notification(loc, fe.ava.glyphs.as_ref(), &song);
        fe.note(format!("notification: now playing {:#x} ({} - {})", song.id, song.artist, song.title));
        fe.notifications.push(n);
    }
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    if !fe.notifications.live
        || env.values.int(crate::game::values::id::FLOW_RECEIVE_NOTIFICATIONS) != 1
        || fe.notifications.current.is_some()
    {
        return;
    }
    if let Some(n) = fe.notifications.take() {
        fe.note(format!("notification {} published (type {:#x})", n.id, n.kind));
        fe.notifications.current = Some(n);
        fe.publish.push(DP.into());
    }
}

pub fn action(fe: &mut FrontEnd, action: &str, param: &ActionParam) {
    match action {
        "A_NotificationExecute" | "A_NotificationRelease" => fe.notifications.current = None,
        "A_NotificationSetRequestType" => {
            let n = param.number as u32;
            if n <= 2 {
                fe.notifications.set_request(n);
            }
        }
        "A_NotificationSetExpanded" => fe.notifications.expanded = param.number != 0.0,
        _ => {}
    }
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Value {
    let o = Value::Object(cx.new_object());
    let n = fe.notifications.current.clone().unwrap_or_default();
    let (open, close) = sounds(n.kind);
    for (k, v) in [
        ("messagetitle", Value::str(&n.title)),
        ("message", Value::str(&n.message)),
        ("iconurl", Value::str(&n.icon)),
        ("moneyLabel", Value::str("")),
        ("moneyLocalized", Value::str("")),
        ("bracketLocalized", Value::str("")),
        ("numGeotags", Value::Number(0.0)),
        ("bracket", Value::Number(0.0)),
        ("isActionable", Value::Bool(actionable(n.kind))),
        ("openSound", Value::Number(f64::from(open))),
        ("closeSound", Value::Number(f64::from(close))),
        ("style", Value::Number(f64::from(style(n.kind)))),
        ("displayTime", Value::Number(f64::from(display_time(n.kind)))),
    ] {
        let _ = cx.set_member(&o, k, v);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_notice_has_its_strings_and_icon() {
        let strings: std::collections::HashMap<String, String> =
            serde_json::from_str(include_str!("../../../../../../assets/fe/strings/eng_us.json")).expect("strings");
        for key in ["TXT_AVA_DISPLAY_FALLBACK_TITLE", "TXT_AVA_DISPLAY_TO_BORDERLESS", "TXT_AVA_DISPLAY_TO_WINDOW"] {
            assert!(strings.get(key).is_some_and(|t| !t.is_empty()), "{key}");
        }
        let icons = ride_icons(&ssx_assets::career::profile::Rules::default());
        assert!(icons.iter().any(|i| i == GENERIC_ICON) && icons.iter().any(|i| i == GEOTAG_ICON), "{icons:?}");
    }

    #[test]
    fn a_selection_posts_the_song_after_half_a_second() {
        use ssx_assets::musicbox::NowPlaying;
        let mut q = Notifications::default();
        q.music_selections(3);
        assert!(q.now_playing_step(1.0).is_none(), "the first report only sets the count");
        q.music_selections(4);
        assert!(q.now_playing_step(0.25).is_none());
        assert!(q.now_playing_step(0.25).is_none(), "no answer: armed again");
        let song = NowPlaying { id: 0x9d, title: "Houdini".into(), artist: "Foster The People".into() };
        q.song = Some(song.clone());
        assert!(q.now_playing_step(0.4).is_none());
        assert_eq!(q.now_playing_step(0.1), Some(song.clone()));
        assert!(q.now_playing_step(1.0).is_none(), "off after the post");
        q.music_selections(5);
        q.song_card_held = true;
        assert!(q.now_playing_step(0.5).is_none(), "held: no card");
        assert!(q.now_playing_step(0.5).is_none(), "held: armed again");
        q.song_card_held = false;
        assert_eq!(q.now_playing_step(0.5), Some(song.clone()), "let go: the card of the song playing");
        assert!(q.now_playing_step(1.0).is_none());

        let mut loc = Localization::empty(crate::game::loc::Language::English);
        loc.add_port_string("TXT_NOTIFICATON_SONG_ARTIST", "ARTIST:  %1s").expect("artist");
        loc.add_port_string("TXT_NOTIFICATION_SONG_TITLE", "TITLE:  %1s").expect("title");
        let strip = crate::text::isolate::strip;
        let n = song_notification(&mut loc, None, &song);
        assert_eq!((n.kind, n.icon.as_str()), (KIND_MUSIC, MUSIC_ICON));
        assert_eq!(
            (strip(&n.title), strip(&n.message)),
            ("ARTIST:  Foster The People".into(), "TITLE:  Houdini".into())
        );
        assert_eq!(
            (display_time(n.kind), sounds(n.kind), actionable(n.kind), style(n.kind)),
            (3000, (0x1E, 0x1F), false, 0)
        );
        q.request = 1;
        q.push(n);
        assert_eq!(q.take().map(|n| n.kind), Some(KIND_MUSIC), "the ride's dock takes it");
        let long = NowPlaying { id: 1, title: "x".repeat(200), artist: "a".repeat(60) };
        let n = song_notification(&mut loc, None, &long);
        assert_eq!(strip(&n.title), format!("ARTIST:  {}", "a".repeat(40)));
        assert_eq!(strip(&n.message), format!("TITLE:  {}", "x".repeat(0x7F)));
        assert_eq!(
            n.title.matches(crate::text::isolate::OPEN).count(),
            n.title.matches(crate::text::isolate::CLOSE).count()
        );
        assert_eq!(info_text(&"é".repeat(200), 0xFA), "é".repeat(124), "whole characters below 0xFA bytes");
        assert_eq!(info_text("a\u{1D800}b", 0x32), "a\u{FFFD}b", "the low 16 bits a surrogate");
        assert_eq!(info_text("a\u{10000}b", 0x32), "a", "the low 16 bits 0 end the text");
    }

    #[test]
    fn the_queue_drops_its_oldest_and_a_request_takes_its_kind() {
        let mut q = Notifications::default();
        for i in 0..30 {
            q.push(Notification { kind: if i == 29 { KIND_BADGE } else { 1 }, ..Default::default() });
        }
        assert_eq!(q.queue.len(), QUEUE_MAX);
        assert_eq!(q.queue.front().map(|n| n.id), Some(5));
        assert!(q.take().is_none(), "no request");
        q.request = 1;
        assert_eq!(q.take().map(|n| n.kind), Some(KIND_BADGE));
        assert!(q.take().is_none(), "type 1 waits for request 2");
        q.request = 2;
        assert_eq!(q.take().map(|n| n.id), Some(5));
        assert_eq!((style(KIND_BADGE), display_time(KIND_BADGE), sounds(KIND_BADGE)), (1, 3000, (26, 27)));
        assert_eq!(
            (style(KIND_GEOTAG), display_time(KIND_GEOTAG), sounds(KIND_GEOTAG), actionable(KIND_GEOTAG)),
            (0, 6000, (0x26, 0x27), false)
        );
        q.request = 1;
        q.hold(Notification { kind: KIND_PORT, ..Default::default() });
        assert!(q.take().is_none(), "held from the dock that asked before it");
        q.set_request(0);
        assert!(q.take().is_none(), "a provider's reset does not ask");
        q.set_request(1);
        assert_eq!(q.take().map(|n| n.kind), Some(KIND_PORT));
        q.queue.clear();
        for i in 0..30 {
            q.hold(Notification { kind: KIND_PORT, message: i.to_string(), ..Default::default() });
        }
        q.set_request(2);
        assert_eq!(q.queue.len(), QUEUE_MAX);
        assert_eq!(q.queue.front().map(|n| n.message.as_str()), Some("5"));
        assert_eq!(
            (style(KIND_PORT), display_time(KIND_PORT), sounds(KIND_PORT), actionable(KIND_PORT)),
            (0, 6000, (0x1E, 0x1F), false)
        );
    }
}
