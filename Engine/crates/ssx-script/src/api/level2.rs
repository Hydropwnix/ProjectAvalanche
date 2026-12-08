use mlua::Lua;
use ssx_content::user::FileKind;
use ssx_content::{ContentId, Kind};

use super::{ApiError, Args, Ctx, Need, Param, Ret, Sides, Spec, Ty};
use crate::host::game::state::{
    MAX_PROFILE_ITEMS, MAX_PROFILE_RIDERS, MEDIA_ACTIONS, MediaCommand, MusicOrder, OrderClass, STATES, SongId,
};
use crate::host::game::{record, text};
use crate::value::NetValue;

const fn spec(name: &'static str, params: &'static [Param], returns: &'static [Ty], call: super::Imp) -> Spec {
    Spec { name, sides: Sides::Client, api: 2, params, rest: None, returns, needs: Need::None, call }
}

const fn p(name: &'static str, ty: Ty) -> Param {
    Param { name, ty }
}

const B: &[Ty] = &[Ty::Bool];
const SECONDS: Ty = Ty::Number { min: 0.0, max: 1.0e5 };
const FADE: Ty = Ty::Number { min: 0.0, max: 60.0 };
const PIXELS: Ty = Ty::Int { min: 0, max: 1 << 20 };
const STAGE: Ty = Ty::Number { min: -1.0e7, max: 1.0e7 };

pub const RECORDS: &[(&str, &[(&str, Ty)])] = &[
    (
        "GameState",
        &[
            ("state", Ty::Enum(STATES)),
            ("view", Ty::Opt(&Ty::Str { max: 64 })),
            ("session", Ty::Bool),
            ("event", Ty::Opt(&Ty::Str { max: 32 })),
        ],
    ),
    (
        "Screen",
        &[
            ("width", PIXELS),
            ("height", PIXELS),
            ("stageX", STAGE),
            ("stageY", STAGE),
            ("stageWidth", STAGE),
            ("stageHeight", STAGE),
        ],
    ),
    ("Point", &[("x", STAGE), ("y", STAGE)]),
    (
        "RiderProfile",
        &[
            ("id", Ty::Str { max: 256 }),
            ("name", Ty::Str { max: 128 }),
            ("xp", Ty::Number { min: -1.0e15, max: 1.0e15 }),
            ("level", Ty::Int { min: 0, max: 1000 }),
        ],
    ),
    (
        "Profile",
        &[
            ("credits", Ty::Number { min: -1.0e15, max: 1.0e15 }),
            ("riders", Ty::List(&Ty::Record("RiderProfile"))),
            ("items", Ty::List(&Ty::Str { max: 256 })),
        ],
    ),
    ("MusicOptions", &[("from", Ty::Opt(&SECONDS)), ("fade", Ty::Opt(&FADE))]),
    (
        "MusicState",
        &[
            ("id", Ty::Str { max: 256 }),
            ("position", SECONDS),
            ("length", SECONDS),
            ("playing", Ty::Bool),
            ("volume", Ty::Number { min: 0.0, max: 1.0 }),
            ("held", Ty::Bool),
        ],
    ),
    (
        "MediaState",
        &[
            ("app", Ty::Str { max: 256 }),
            ("title", Ty::Str { max: 256 }),
            ("artist", Ty::Str { max: 256 }),
            ("album", Ty::Str { max: 256 }),
            ("playing", Ty::Bool),
            ("position", SECONDS),
            ("length", SECONDS),
            ("inGame", Ty::Bool),
            ("canSeek", Ty::Bool),
            ("controls", Ty::Bool),
        ],
    ),
];

pub static SPECS: &[Spec] = &[
    spec("game.getState", &[], &[Ty::Record("GameState")], get_state),
    spec("getScreen", &[], &[Ty::Opt(&Ty::Record("Screen"))], get_screen),
    spec("getCursor", &[], &[Ty::Opt(&Ty::Record("Point"))], get_cursor),
    spec("career.getProfile", &[], &[Ty::Opt(&Ty::Record("Profile"))], get_profile),
    spec(
        "music.play",
        &[p("id", Ty::Str { max: ssx_content::id::MAX_ID_LEN }), p("options", Ty::Opt(&Ty::Record("MusicOptions")))],
        B,
        music_play,
    ),
    spec("music.pause", &[], B, music_pause),
    spec("music.resume", &[], B, music_resume),
    spec("music.stop", &[p("fade", Ty::Opt(&FADE))], B, music_stop),
    spec("music.seek", &[p("seconds", SECONDS)], B, music_seek),
    spec("music.setVolume", &[p("volume", Ty::Number { min: 0.0, max: 1.0 })], B, music_volume),
    spec("music.getState", &[], &[Ty::Opt(&Ty::Record("MusicState"))], music_state),
    spec("music.hideGameCard", &[p("on", Ty::Bool)], B, hide_game_card),
    spec("draw.toFront", &[], B, to_front),
    spec("media.getState", &[], &[Ty::Opt(&Ty::Record("MediaState"))], media_state),
    spec("media.control", &[p("action", Ty::Enum(MEDIA_ACTIONS))], B, media_control),
    spec("media.seek", &[p("seconds", SECONDS)], B, media_seek),
    spec("music.quietGame", &[p("on", Ty::Bool)], B, quiet_game),
    spec("media.listen", &[p("on", Ty::Bool), p("volume", Ty::Opt(&Ty::Number { min: 0.0, max: 1.0 }))], B, media_listen),
    spec("captureMenuKeys", &[p("on", Ty::Bool)], B, capture_menu_keys),
    spec("isPlayStationController", &[], B, is_playstation_controller),
];

// The Enhanced Menus game update: what another app plays through the system's media controls (Spotify, Qobuz,
// YouTube in a browser...), and its controls pressed. Nil when no app plays anything (or off Windows).
fn media_state(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let Some(m) = w.game.frame.media.as_ref() else { return Ok(vec![Ret::Nil]) };
    let cut = |s: &str| -> String {
        let mut end = s.len().min(256);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].to_string()
    };
    let v = record(vec![
        ("app", Some(text(&cut(&m.app)))),
        ("title", Some(text(&cut(&m.title)))),
        ("artist", Some(text(&cut(&m.artist)))),
        ("album", Some(text(&cut(&m.album)))),
        ("playing", Some(NetValue::Bool(m.playing))),
        ("position", num(m.position.clamp(0.0, 1.0e5))),
        ("length", num(m.length.clamp(0.0, 1.0e5))),
        ("inGame", Some(NetValue::Bool(m.in_game))),
        ("canSeek", Some(NetValue::Bool(m.can_seek))),
        ("controls", Some(NetValue::Bool(m.controls))),
    ]);
    Ok(vec![Ret::Value(v)])
}

const MAX_MEDIA_PRESSES: usize = 8;

fn media_press(ctx: &Ctx, c: MediaCommand) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    if w.game.frame.media.is_none() || w.game.orders.media.len() >= MAX_MEDIA_PRESSES {
        return Ok(vec![Ret::Bool(false)]);
    }
    w.game.orders.media.push(c);
    Ok(vec![Ret::Bool(true)])
}

fn media_control(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let c = match a.str(0).ok_or("no action")? {
        "play" => MediaCommand::Play,
        "pause" => MediaCommand::Pause,
        "toggle" => MediaCommand::Toggle,
        "next" => MediaCommand::Next,
        "previous" => MediaCommand::Previous,
        other => return Err(format!("{other}: play, pause, toggle, next or previous").into()),
    };
    media_press(ctx, c)
}

fn media_seek(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let s = in_range("seconds", a.num(0).unwrap_or(0.0), 0.0, 1.0e5)?;
    media_press(ctx, MediaCommand::Seek(s))
}

// The Enhanced Menus game update: while on, the app playing (media.getState) is heard through the game: its sound
// taken in and played as the music player's song (the game's music volume, its filters, the game's own music faded
// under it), the app itself turned down to near silence meanwhile and put back after. Let go when the package stops.
fn media_listen(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let on = a.bool(0).ok_or("no on")?;
    let volume = a.num(1).unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    let host = ctx.host()?;
    let mut w = host.lock();
    if on {
        w.game.listen.insert(ctx.package.clone(), volume);
    } else {
        w.game.listen.remove(&ctx.package);
    }
    Ok(vec![Ret::Bool(true)])
}

// The Enhanced Menus game update: while on, the game's own music (the menus' and a ride's) is faded out, as under a
// song of the package's own: another app's music plays instead. Let go when the package stops.
fn quiet_game(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let on = a.bool(0).ok_or("no on")?;
    let host = ctx.host()?;
    let mut w = host.lock();
    if on {
        w.game.quiet.insert(ctx.package.clone());
    } else {
        w.game.quiet.remove(&ctx.package);
    }
    Ok(vec![Ret::Bool(true)])
}

// The Enhanced Menus game update, for a mod's own menu: from now on the package's draws go over every other
// package's (the menu opened last on top, even as another slides out under it), until another is brought to the front.
fn to_front(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    host.lock().game.front = Some(ctx.package.clone());
    Ok(vec![Ret::Bool(true)])
}

// The Enhanced Menus game update, for a mod with its own "now playing" card: while on, the game posts no song
// notification of its own (in the menus or in a run). Let go when the package stops.
fn hide_game_card(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let on = a.bool(0).ok_or("no on")?;
    let host = ctx.host()?;
    let mut w = host.lock();
    if on {
        w.game.song_card.insert(ctx.package.clone());
    } else {
        w.game.song_card.remove(&ctx.package);
    }
    Ok(vec![Ret::Bool(true)])
}

// The Enhanced Menus game update, for a mod's own menu: while on, the game doesn't see the menu keys (the arrows,
// Enter, Backspace, the letters and the space bar; the gamepad's D-pad, left stick, A, B and the right stick's click)
// or the mouse's clicks and wheel; the package still gets them as keys (onClientKey). Let go when the package stops.
fn capture_menu_keys(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let on = a.bool(0).ok_or("no on")?;
    let host = ctx.host()?;
    let mut w = host.lock();
    if on {
        w.game.capture.insert(ctx.package.clone());
    } else {
        w.game.capture.remove(&ctx.package);
    }
    Ok(vec![Ret::Bool(true)])
}

// The Enhanced Menus game update: the controller last pressed is a PlayStation one (Sony's, or the Xbox one Steam or
// DS4Windows make of it), so a mod's menu can name its buttons as the game's menus do.
fn is_playstation_controller(_: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    Ok(vec![Ret::Bool(ssx_core::pad_style::playstation())])
}

fn num(n: f64) -> Option<NetValue> {
    Some(NetValue::Number(n))
}

fn get_state(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let s = &w.game.frame.shell;
    let v = record(vec![
        ("state", Some(text(s.state))),
        ("view", s.view.as_deref().map(text)),
        ("session", Some(NetValue::Bool(s.session))),
        ("event", s.event.as_deref().map(text)),
    ]);
    Ok(vec![Ret::Value(v)])
}

fn get_screen(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let Some(s) = w.game.frame.screen else { return Ok(vec![Ret::Nil]) };
    let f = |x: f32| num(f64::from(x));
    let v = record(vec![
        ("width", num(f64::from(s.width))),
        ("height", num(f64::from(s.height))),
        ("stageX", f(s.stage[0])),
        ("stageY", f(s.stage[1])),
        ("stageWidth", f(s.stage[2])),
        ("stageHeight", f(s.stage[3])),
    ]);
    Ok(vec![Ret::Value(v)])
}

fn get_cursor(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let Some([x, y]) = w.game.frame.cursor else { return Ok(vec![Ret::Nil]) };
    Ok(vec![Ret::Value(record(vec![("x", num(f64::from(x))), ("y", num(f64::from(y)))]))])
}

fn list(items: impl Iterator<Item = NetValue>) -> NetValue {
    NetValue::Table(items.enumerate().map(|(i, v)| (NetValue::Number((i + 1) as f64), v)).collect())
}

fn get_profile(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let profile = host.lock().game.frame.profile.clone();
    let Some(pr) = profile else { return Ok(vec![Ret::Nil]) };
    let riders = pr.riders.iter().take(MAX_PROFILE_RIDERS).map(|r| {
        record(vec![
            ("id", Some(text(r.id.as_str()))),
            ("name", Some(text(&crate::env::cap(&r.name, 128)))),
            ("xp", num(r.xp as f64)),
            ("level", num(r.level.clamp(0, 1000) as f64)),
        ])
    });
    let items = pr.items.iter().take(MAX_PROFILE_ITEMS).map(|id| text(id.as_str()));
    let v =
        record(vec![("credits", num(pr.credits as f64)), ("riders", Some(list(riders))), ("items", Some(list(items)))]);
    Ok(vec![Ret::Value(v)])
}

fn order(ctx: &Ctx, class: OrderClass, owner: bool, o: MusicOrder) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let mut w = host.lock();
    if owner && w.game.level2.music_owner.as_deref() != Some(ctx.package.as_str()) {
        return Ok(vec![Ret::Bool(false)]);
    }
    let now = w.now;
    w.game.level2.orders.take(&ctx.package, class, now)?;
    if matches!(o, MusicOrder::Play { .. }) {
        w.game.level2.music_owner = Some(ctx.package.clone());
    }
    if matches!(o, MusicOrder::Stop { .. }) {
        w.game.level2.music_owner = None;
    }
    w.game.orders.music_player.push(o);
    Ok(vec![Ret::Bool(true)])
}

// PORT(choice): a music player's fade is at most 10 s (the game's own music fades take 0.5 s for the music menu's
// preview, 1 s for a level's licensed song, 2.8 s for the front end's at the gameplay start); the console has no
// scripts' music player.
pub(crate) const MAX_FADE: f64 = 10.0;

fn in_range(what: &str, v: f64, lo: f64, hi: f64) -> Result<f64, ApiError> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err(ApiError::Refused(format!("{what} {v}: a number from {lo} to {hi}")))
    }
}

fn max_place() -> f64 {
    ssx_content::audio::Limits::music().max_seconds
}

fn song_named(ctx: &Ctx, text: &str) -> Result<SongId, ApiError> {
    let user = text.split_once(':').is_some_and(|(_, rest)| rest.split('/').next() == Some(ssx_content::user::USER));
    if user {
        return Ok(super::files::listed_user_id(ctx, text, FileKind::Audio)?.into());
    }
    let id = text.parse::<ContentId>().map_err(|e| ApiError::Refused(e.to_string()))?;
    if id.kind() != Kind::Music {
        return Err(format!("{id} is not a music id").into());
    }
    {
        let host = ctx.host()?;
        let w = host.lock();
        let playlist_song = id
            .path()
            .rsplit_once('/')
            .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0'))
            .and_then(|(parent, _)| ContentId::new(id.namespace(), Kind::Music, parent).ok())
            .is_some_and(|p| w.game.catalog.ids.contains_key(&p));
        if !w.game.catalog.ids.contains_key(&id) && !playlist_song {
            return Err(format!("{id}: no source provides it").into());
        }
    }
    Ok(id.into())
}

fn music_play(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let id = song_named(ctx, a.str(0).ok_or("no id")?)?;
    let from = match a.field(1, "from") {
        Some(super::Arg::Num(n)) => in_range("from", *n, 0.0, max_place())?,
        _ => 0.0,
    };
    let fade = match a.field(1, "fade") {
        Some(super::Arg::Num(n)) => in_range("fade", *n, 0.0, MAX_FADE)? as f32,
        _ => 0.0,
    };
    order(ctx, OrderClass::Play, false, MusicOrder::Play { package: ctx.package.clone(), id, from, fade })
}

fn music_pause(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    order(ctx, OrderClass::Control, true, MusicOrder::Pause { package: ctx.package.clone() })
}

fn music_resume(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    order(ctx, OrderClass::Control, true, MusicOrder::Resume { package: ctx.package.clone() })
}

fn music_stop(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let fade = in_range("fade", a.num(0).unwrap_or(0.0), 0.0, MAX_FADE)? as f32;
    order(ctx, OrderClass::Control, true, MusicOrder::Stop { package: ctx.package.clone(), fade })
}

fn music_seek(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let seconds = in_range("seconds", a.num(0).unwrap_or(0.0), 0.0, max_place())?;
    order(ctx, OrderClass::Seek, true, MusicOrder::Seek { package: ctx.package.clone(), seconds })
}

fn music_volume(ctx: &Ctx, _: &Lua, a: Args) -> Result<Vec<Ret>, ApiError> {
    let volume = in_range("volume", a.num(0).unwrap_or(1.0), 0.0, 1.0)? as f32;
    order(ctx, OrderClass::Control, true, MusicOrder::Volume { package: ctx.package.clone(), volume })
}

fn music_state(ctx: &Ctx, _: &Lua, _: Args) -> Result<Vec<Ret>, ApiError> {
    let host = ctx.host()?;
    let w = host.lock();
    let Some(s) = w.game.frame.song.as_ref().filter(|s| s.package == ctx.package) else { return Ok(vec![Ret::Nil]) };
    let v = record(vec![
        ("id", Some(text(s.id.as_str()))),
        ("position", num(s.position.clamp(0.0, 1.0e5))),
        ("length", num(s.length.clamp(0.0, 1.0e5))),
        ("playing", Some(NetValue::Bool(s.playing))),
        ("volume", num(f64::from(s.volume.clamp(0.0, 1.0)))),
        ("held", Some(NetValue::Bool(s.held))),
    ]);
    Ok(vec![Ret::Value(v)])
}
