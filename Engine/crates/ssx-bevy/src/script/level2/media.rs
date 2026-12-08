// The Enhanced Menus game update: another app's music (the Spotify app, the Qobuz app, YouTube in a browser, any player
// that shows in Windows' media flyout, and the music apps that don't but make sound): what it plays, read on a thread
// of its own every 400 ms; its controls pressed for the scripts (media.getState, media.control, media.seek); and, while
// a script listens (media.listen), its sound taken in and played through the game's music (app_audio). Off Windows
// there is none (nil to the scripts).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use ssx_script::host::game::state::{MediaCommand, MediaView};

use crate::audio::music::GameAudio;
use crate::audio::music::script_song::LiveSong;

// (the app's sound faded in and out over this long, as the player's songs)
const LISTEN_FADE: f32 = 0.6;

enum Msg {
    Press(MediaCommand),
    Listen(Option<Sender<Vec<f32>>>),
}

#[derive(Default)]
pub(in crate::script) struct Media {
    shared: Arc<Mutex<Option<MediaView>>>,
    tx: Option<Sender<Msg>>,
    started: bool,
    listening: Option<f32>,
}

static STARTED: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

/// At the game's end: the app's sound let go and its volume put back before the process ends (waits up to a second).
pub(crate) fn let_go() {
    if !STARTED.load(Ordering::SeqCst) {
        return;
    }
    QUIT.store(true, Ordering::SeqCst);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while !DONE.load(Ordering::SeqCst) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

impl Media {
    pub(in crate::script) fn frame(&mut self) -> Option<MediaView> {
        if !self.started {
            self.started = true;
            self.start();
        }
        self.shared.lock().ok().and_then(|m| m.clone())
    }

    pub(in crate::script) fn take(&mut self, commands: Vec<MediaCommand>) {
        if let Some(tx) = &self.tx {
            for c in commands {
                let _ = tx.send(Msg::Press(c));
            }
        }
    }

    /// The app's sound through the game at this volume, or not (`media.listen`).
    pub(in crate::script) fn listen(&mut self, want: Option<f32>, audio: Option<&GameAudio>) {
        let (Some(audio), Some(tx)) = (audio, &self.tx) else { return };
        let slot = audio.player.slot.clone();
        match (self.listening, want) {
            (None, Some(v)) => {
                let (stx, srx) = std::sync::mpsc::channel();
                let live = LiveSong::new(srx, LISTEN_FADE, v);
                audio.post(move |_, _| {
                    if let Ok(mut s) = slot.lock() {
                        crate::audio::music::discard(s.live.replace(live));
                    }
                });
                let _ = tx.send(Msg::Listen(Some(stx)));
            }
            (Some(a), Some(v)) if a != v => {
                audio.post(move |_, _| {
                    if let Ok(mut s) = slot.lock()
                        && let Some(l) = s.live.as_mut()
                    {
                        l.set_volume(v);
                    }
                });
            }
            (Some(_), None) => {
                audio.post(move |_, _| {
                    if let Ok(mut s) = slot.lock()
                        && let Some(l) = s.live.as_mut()
                    {
                        l.stop(LISTEN_FADE);
                    }
                });
                let _ = tx.send(Msg::Listen(None));
            }
            _ => {}
        }
        self.listening = want;
    }

    fn start(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new().name("ssx_media_sessions".into()).spawn(move || {
            STARTED.store(true, Ordering::SeqCst);
            watch(&shared, &rx);
            DONE.store(true, Ordering::SeqCst);
        });
        match spawned {
            Ok(_) => self.tx = Some(tx),
            Err(e) => bevy::log::warn!("scripts: other apps' music: no thread ({e})"),
        }
    }
}

const LOOK: std::time::Duration = std::time::Duration::from_millis(400);

// Music apps that make sound without showing in the system's media controls: followed by their sound alone (their
// window's title as the song, the media keys as their controls).
#[cfg(windows)]
const MUSIC_APPS: &[&str] = &[
    "qobuz", "tidal", "deezer", "amazon music", "amazonmusic", "foobar2000", "musicbee", "aimp", "winamp", "vlc",
    "itunes", "applemusic", "plexamp", "roon", "audirvana", "spotify", "youtube music", "ytmdesktop", "cider",
    "mediamonkey", "dopamine", "strawberry", "clementine", "jriver", "media center", "soundcloud", "pandora",
];
// Browsers: an app the system's controls name in a way no program's name matches (Firefox's is a number) is taken to
// be the browser making sound.
#[cfg(windows)]
const BROWSERS: &[&str] = &["firefox", "chrome", "msedge", "opera", "brave", "vivaldi", "librewolf", "waterfox"];

#[cfg(windows)]
type SmtcSession = windows::Media::Control::GlobalSystemMediaTransportControlsSession;

// What the controls reach: the system's media session, or the media keys.
#[cfg(windows)]
enum Target {
    None,
    Smtc(SmtcSession),
    Keys { playing: bool },
}

#[cfg(windows)]
fn watch(shared: &Mutex<Option<MediaView>>, rx: &Receiver<Msg>) {
    use super::app_audio::{self, Capture, Ducked};
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    app_audio::com();
    let manager = match Manager::RequestAsync().and_then(|op| op.join()) {
        Ok(m) => Some(m),
        Err(e) => {
            bevy::log::info!("scripts: other apps' music: the system's media sessions can't be read ({e})");
            None
        }
    };
    let mut ducked = Ducked::default();
    ducked.recover();
    let mut listen: Option<Sender<Vec<f32>>> = None;
    let mut capture: Option<Capture> = None;
    let mut target = Target::None;
    let mut plain = Plain::default();
    // (the first look is logged either way)
    let mut was: Option<Option<(String, String)>> = None;
    loop {
        if QUIT.load(Ordering::SeqCst) {
            break;
        }
        let mut msgs = Vec::new();
        match rx.recv_timeout(LOOK) {
            Ok(m) => msgs.push(m),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        msgs.extend(rx.try_iter());
        for m in msgs {
            match m {
                Msg::Press(c) => press(&target, c),
                Msg::Listen(t) => listen = t,
            }
        }
        let all = app_audio::sessions();
        let heard = capture.as_ref().is_some_and(|c| c.heard.load(Ordering::Relaxed));
        let (now, t, sound) = pick(manager.as_ref(), &all, &mut plain, capture.as_ref().map(|c| c.pid), heard);
        target = t;
        // The app's sound through the game while a script listens: taken in, the app turned down.
        match (&listen, &sound) {
            (Some(tx), Some((pid, path))) => {
                if capture.as_ref().map(|c| c.pid) != Some(*pid) {
                    drop(capture.take());
                    capture = Capture::start(*pid, tx.clone());
                }
                ducked.only(Some(path), &all);
            }
            _ => {
                capture = None;
                if ducked.path().is_some() {
                    ducked.only(None, &all);
                }
            }
        }
        let now = now.map(|mut m| {
            m.in_game = capture.is_some();
            m
        });
        let key = now.as_ref().map(|m| (m.app.clone(), m.title.clone()));
        if was.as_ref() != Some(&key) {
            match &now {
                Some(m) => bevy::log::info!("scripts: other apps' music: {} plays {} - {}", m.app, m.artist, m.title),
                None => bevy::log::info!("scripts: other apps' music: none"),
            }
            was = Some(key);
        }
        if let Ok(mut s) = shared.lock() {
            *s = now;
        }
    }
    drop(capture);
    ducked.only(None, &app_audio::sessions());
}

#[cfg(not(windows))]
fn watch(_: &Mutex<Option<MediaView>>, _: &Receiver<Msg>) {}

// The music app followed by its sound alone (not in the system's controls): kept while its program makes sound now and
// then (paused, it stays, so it can be played again from the game).
#[cfg(windows)]
#[derive(Default)]
struct Plain {
    path: Option<String>,
    heard_at: Option<std::time::Instant>,
}

// What plays now: the view, what its controls reach, and the program whose sound it is (process, path), if found.
#[cfg(windows)]
fn pick(
    manager: Option<&windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager>,
    all: &[super::app_audio::Session],
    plain: &mut Plain,
    capturing: Option<u32>,
    heard: bool,
) -> (Option<MediaView>, Target, Option<(u32, String)>) {
    let mut smtc: Option<(MediaView, SmtcSession)> = None;
    if let Some(manager) = manager {
        let current = manager.GetCurrentSession().ok().and_then(|s| s.SourceAppUserModelId().ok());
        let mut best: Option<(i32, MediaView, SmtcSession)> = None;
        if let Ok(list) = manager.GetSessions() {
            for s in list {
                let Some(v) = read(&s) else { continue };
                let is_current = current.as_ref().is_some_and(|c| s.SourceAppUserModelId().is_ok_and(|a| a == *c));
                let score = i32::from(v.playing) * 2 + i32::from(is_current);
                if best.as_ref().is_none_or(|(b, ..)| score > *b) {
                    best = Some((score, v, s));
                }
            }
        }
        smtc = best.map(|(_, v, s)| (v, s));
    }
    // The music apps' own sound (DUCKed ones read low, so any sound counts).
    let now = std::time::Instant::now();
    let sounding = |s: &super::app_audio::Session| {
        s.active && (s.peak > 1.0e-6 || (capturing == Some(s.pid) && heard))
    };
    let music_app = all.iter().filter(|s| MUSIC_APPS.iter().any(|m| s.stem == *m) && sounding(s)).max_by(|a, b| {
        a.peak.total_cmp(&b.peak)
    });
    if let Some(s) = music_app {
        plain.path = Some(s.path.clone());
        plain.heard_at = Some(now);
    }
    if plain.path.as_ref().is_some_and(|p| !all.iter().any(|s| s.path.eq_ignore_ascii_case(p))) {
        *plain = Plain::default();
    }
    let plain_playing = plain.heard_at.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_secs(2));
    let smtc_playing = smtc.as_ref().is_some_and(|(v, _)| v.playing);
    // The system's controls name it: its program by that name (else the browser making sound).
    if let Some((v, s)) = smtc
        && (smtc_playing || !plain_playing)
        && !(plain.path.is_some() && !smtc_playing && plain_matches_none(&v.app, all))
    {
        let sound = sound_of(&v.app, all, capturing);
        return (Some(v), Target::Smtc(s), sound);
    }
    if let Some(path) = plain.path.clone() {
        let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
        let mut title = super::app_audio::window_title(&path);
        let stem = super::app_audio::stem_of(&path);
        if title.trim().eq_ignore_ascii_case(&stem) || title.trim().is_empty() {
            title = String::new();
        }
        let pid = all
            .iter()
            .filter(|s| s.path.eq_ignore_ascii_case(&path))
            .max_by(|a, b| (capturing == Some(a.pid), a.peak).partial_cmp(&(capturing == Some(b.pid), b.peak)).unwrap())
            .map(|s| s.pid);
        let view = MediaView { app: name, title, playing: plain_playing, controls: false, ..MediaView::default() };
        return (Some(view), Target::Keys { playing: plain_playing }, pid.map(|p| (p, path)));
    }
    (None, Target::None, None)
}

// (a paused app in the system's controls whose program makes no sound gives way to a music app followed by its sound)
#[cfg(windows)]
fn plain_matches_none(app: &str, all: &[super::app_audio::Session]) -> bool {
    sound_of(app, all, None).is_none()
}

// The words of an app's id in the system's controls (Spotify.exe, Chrome, SpotifyAB.SpotifyMusic_zpdne...!Spotify).
#[cfg(windows)]
fn words(app: &str) -> Vec<String> {
    let app = app.to_lowercase();
    let app = app.strip_suffix(".exe").unwrap_or(&app);
    let mut w: Vec<String> = Vec::new();
    if let Some((family, id)) = app.split_once('!') {
        w.push(family.split('_').next().unwrap_or(family).to_string());
        w.push(id.to_string());
    } else {
        w.push(app.rsplit(['\\', '/']).next().unwrap_or(app).to_string());
    }
    let parts: Vec<String> = w.iter().flat_map(|s| s.split(['.', ' ', '-'])).map(str::to_string).collect();
    w.extend(parts);
    w.retain(|s| s.len() >= 3);
    w
}

#[cfg(windows)]
fn sound_of(app: &str, all: &[super::app_audio::Session], capturing: Option<u32>) -> Option<(u32, String)> {
    let w = words(app);
    let matches = |s: &&super::app_audio::Session| {
        w.iter().any(|x| *x == s.stem || (s.stem.len() >= 4 && x.contains(&s.stem)) || s.stem.contains(x.as_str()))
    };
    fn best<'a>(c: Vec<&'a super::app_audio::Session>, capturing: Option<u32>) -> Option<&'a super::app_audio::Session> {
        let rank = |s: &super::app_audio::Session| (capturing == Some(s.pid), s.active, s.peak);
        c.into_iter().max_by(|a, b| rank(a).partial_cmp(&rank(b)).unwrap_or(std::cmp::Ordering::Equal))
    }
    let found = best(all.iter().filter(matches).collect(), capturing);
    let found = found.or_else(|| {
        best(all.iter().filter(|s| BROWSERS.contains(&s.stem.as_str()) && s.active && s.peak > 1.0e-6).collect(), capturing)
    });
    found.map(|s| (s.pid, s.path.clone()))
}

#[cfg(windows)]
fn read(session: &SmtcSession) -> Option<MediaView> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
    let info = session.GetPlaybackInfo().ok();
    let playing = info.as_ref().and_then(|i| i.PlaybackStatus().ok()).is_some_and(|s| s == Status::Playing);
    // (an app playing without a title still counts: the scripts show the app's name; one stopped without is none)
    if title.trim().is_empty() && !playing {
        return None;
    }
    let seekable = info
        .as_ref()
        .and_then(|i| i.Controls().ok())
        .and_then(|c| c.IsPlaybackPositionEnabled().ok())
        .unwrap_or(false);
    let (mut position, mut length) = (0.0, 0.0);
    if let Ok(t) = session.GetTimelineProperties() {
        let ticks = |v: i64| v as f64 / 1.0e7;
        let start = t.StartTime().map_or(0, |s| s.Duration);
        length = t.EndTime().map_or(0.0, |e| ticks(e.Duration - start)).max(0.0);
        position = t.Position().map_or(0.0, |p| ticks(p.Duration - start));
        // (the position is as of the app's last report: on from there while it plays)
        if playing && let Ok(at) = t.LastUpdatedTime() {
            let since = now_ticks().saturating_sub(at.UniversalTime);
            if since > 0 {
                position += ticks(since);
            }
        }
        if length > 0.0 {
            position = position.clamp(0.0, length);
        }
    }
    Some(MediaView {
        app: session.SourceAppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default(),
        title,
        artist: props.Artist().map(|s| s.to_string_lossy()).unwrap_or_default(),
        album: props.AlbumTitle().map(|s| s.to_string_lossy()).unwrap_or_default(),
        playing,
        position: position.max(0.0),
        length,
        in_game: false,
        can_seek: seekable && length > 0.0,
        controls: true,
    })
}

// Now in Windows' time (100 ns since 1601), as the sessions' DateTime.
#[cfg(windows)]
fn now_ticks() -> i64 {
    const UNIX_AT: i64 = 116_444_736_000_000_000;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    UNIX_AT + i64::try_from(since.as_nanos() / 100).unwrap_or(0)
}

#[cfg(windows)]
fn press(target: &Target, c: MediaCommand) {
    match target {
        Target::None => {}
        Target::Keys { playing } => {
            // (VK_MEDIA_PLAY_PAUSE, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PREV_TRACK: the keys only toggle)
            let vk = match c {
                MediaCommand::Play if *playing => return,
                MediaCommand::Pause if !*playing => return,
                MediaCommand::Play | MediaCommand::Pause | MediaCommand::Toggle => 0xB3,
                MediaCommand::Next => 0xB0,
                MediaCommand::Previous => 0xB1,
                MediaCommand::Seek(_) => return,
            };
            super::app_audio::media_key(vk);
        }
        Target::Smtc(session) => {
            let op = match c {
                MediaCommand::Play => session.TryPlayAsync(),
                MediaCommand::Pause => session.TryPauseAsync(),
                MediaCommand::Toggle => session.TryTogglePlayPauseAsync(),
                MediaCommand::Next => session.TrySkipNextAsync(),
                MediaCommand::Previous => session.TrySkipPreviousAsync(),
                MediaCommand::Seek(s) => {
                    let start = session.GetTimelineProperties().and_then(|t| t.StartTime()).map_or(0, |t| t.Duration);
                    session.TryChangePlaybackPositionAsync(start + (s * 1.0e7) as i64)
                }
            };
            if let Err(e) = op.and_then(|op| op.join()) {
                bevy::log::info!("scripts: other apps' music: {c:?} not taken ({e})");
            }
        }
    }
}
