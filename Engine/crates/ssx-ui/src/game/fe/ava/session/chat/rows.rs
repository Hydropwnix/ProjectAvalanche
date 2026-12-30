use ssx_ridernet_proto::liveevents::EventId;

use super::channels::Channel;
use super::{By, FADE_SECONDS, Line};
use crate::game::event_riders::said::Said;
use crate::game::fe::FrontEnd;
use crate::game::fe::ava::chat_settings::RideLines;
use crate::game::fe::ava::social::Info;

// PORT(choice): one in 3 s and half of the four rows at most, so that a busy room neither runs over the ride nor
// pushes the riders' own lines away. The console had no text chat.
const GLOBAL_EVERY_S: f64 = 3.0;
const GLOBAL_ROWS: usize = 2;
// PORT(choice): half of the four at most, as the Global lines: they never fill what the riders write in. The console
// had no text chat.
const RIDERS_ROWS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineId {
    RiderNet(u64),
    Server(u64, [u8; 8]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Option<LineId>,
    pub name: String,
    pub text: String,
    pub channel: Option<Channel>,
    pub by: By,
    pub alpha: u8,
    pub time: String,
    pub card: Option<EventId>,
    pub riders: Option<Said>,
}

pub type Kept<'a> = (&'a Line, Option<&'a Info>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Open(Option<Channel>),
    Ride(RideLines),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    pub times: bool,
    pub filter: bool,
}

pub fn read(fe: &FrontEnd) -> Vec<Kept<'_>> {
    let (session, social) = (&fe.ava.session, &fe.ava.social);
    let (events, joins) = (fe.ava.options.kept.chat.shared_events, fe.ava.options.kept.chat.joins);
    let hides = |k: &[u8; 8]| session.muted(k) || social.hides(k);
    let hidden = |l: &Line| match &l.riders {
        Some(said) => !joins || !said.tells(hides),
        None => l.from.is_some_and(|k| hides(&k)),
    };
    let mut number = 0;
    let ride = session.chat.lines.iter().map(|l| {
        number = l.room.as_ref().map_or(number, |(line, _)| line.line);
        (number, (l, None))
    });
    let others = social.lines.iter().map(|k| (k.info.number, (&k.line, Some(&k.info))));
    let mut lines: Vec<(u64, Kept<'_>)> = ride.chain(others).collect();
    lines.retain(|&(_, (l, info))| !hidden(l) && (events || !shared_with_all(l, info)));
    lines.sort_by(|(m, (a, _)), (n, (b, _))| a.at.total_cmp(&b.at).then(m.cmp(n)));
    lines.into_iter().map(|(_, kept)| kept).collect()
}

fn shared_with_all(l: &Line, info: Option<&Info>) -> bool {
    l.channel == Some(Channel::Global) && !l.own && info.is_some_and(|i| i.card.is_some())
}

// PORT(choice): a tab shows its channel's lines alone, the port's notices and the whispers in every one, so a whisper
// is read whichever is open. The console had no text chat.
pub fn belongs(of: Option<Channel>, channel: Option<Channel>) -> bool {
    match (of, channel) {
        (None | Some(Channel::Whisper), _) => true,
        (Some(of), Some(on)) => of == on || of.is_ride() && on.is_ride(),
        (Some(_), None) => false,
    }
}

pub fn of_view<'a>(lines: Vec<Kept<'a>>, view: View) -> Vec<Kept<'a>> {
    let mut said = f64::NEG_INFINITY;
    let keep = |(l, _): &Kept<'_>| match view {
        View::Open(channel) => belongs(l.channel, channel),
        View::Ride(let_in) => match l.channel {
            Some(Channel::Friends) => let_in != RideLines::Off,
            Some(Channel::Global) => {
                let shown = let_in == RideLines::All && l.at - said >= GLOBAL_EVERY_S;
                said = if shown { l.at } else { said };
                shown
            }
            _ => true,
        },
    };
    lines.into_iter().filter(keep).collect()
}

pub fn visible(
    lines: &[Kept<'_>],
    view: View,
    (count, seconds): (usize, f64),
    back: usize,
    now: f64,
    how: How,
) -> Vec<Row> {
    let alpha = |l: &Line| ((seconds - (now - l.at)) / FADE_SECONDS * 10.0).ceil().clamp(0.0, 10.0) as u8 * 10;
    let (mut global, mut riders) = (0, 0);
    let mut rows: Vec<Row> = lines
        .iter()
        .rev()
        .filter(|(l, _)| {
            let (rows, most) = match (view, l.channel) {
                (View::Ride(_), _) if l.riders.is_some() => (&mut riders, RIDERS_ROWS),
                (View::Ride(_), Some(Channel::Global)) => (&mut global, GLOBAL_ROWS),
                _ => return true,
            };
            *rows += 1;
            *rows <= most
        })
        .skip(back)
        .take(count)
        .filter(|(l, _)| now - l.at < seconds)
        .map(|&(l, info)| Row {
            id: id(l, info),
            channel: l.channel,
            name: l.name.clone(),
            text: l.shown(how.filter).to_string(),
            by: by(l),
            alpha: alpha(l),
            time: if how.times { time_of_day(now - l.at) } else { String::new() },
            card: info.and_then(|i| i.card),
            riders: l.riders.clone(),
        })
        .collect();
    rows.reverse();
    rows
}

fn by(l: &Line) -> By {
    match l.from {
        _ if l.own => By::Own,
        Some(key) => By::Player(key),
        None if l.name.is_empty() => By::Notice,
        None => By::Server,
    }
}

pub fn id(l: &Line, info: Option<&Info>) -> Option<LineId> {
    let from = l.from?;
    if l.own && info.is_none_or(|i| i.card.is_none()) {
        return None;
    }
    Some(match (info, l.room) {
        (Some(i), _) => LineId::RiderNet(i.number),
        (None, Some((line, _))) => LineId::RiderNet(line.line),
        (None, None) => LineId::Server(l.at.to_bits(), from),
    })
}

pub fn time_of_day(age: f64) -> String {
    let age = if age.is_finite() { age.clamp(0.0, 1e7) as i64 } else { 0 };
    let then = chrono::Local::now().checked_sub_signed(chrono::TimeDelta::seconds(age));
    then.map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}
