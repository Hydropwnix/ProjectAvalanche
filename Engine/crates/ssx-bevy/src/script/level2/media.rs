// The Enhanced Menus game update: another app's music through the system's media controls (the Spotify app, the Qobuz
// app, YouTube in a browser, any player that shows in Windows' media flyout): what it plays, read on a thread of its
// own every 400 ms, and its controls pressed for the scripts (media.getState, media.control, media.seek). The game
// never plays that music itself: the app does. Off Windows there is none (nil to the scripts).

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use ssx_script::host::game::state::{MediaCommand, MediaView};

#[derive(Default)]
pub(in crate::script) struct Media {
    shared: Arc<Mutex<Option<MediaView>>>,
    tx: Option<Sender<MediaCommand>>,
    started: bool,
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
                let _ = tx.send(c);
            }
        }
    }

    fn start(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new().name("ssx_media_sessions".into()).spawn(move || watch(&shared, &rx));
        match spawned {
            Ok(_) => self.tx = Some(tx),
            Err(e) => bevy::log::warn!("scripts: other apps' music: no thread ({e})"),
        }
    }
}

const LOOK: std::time::Duration = std::time::Duration::from_millis(400);

#[cfg(windows)]
fn watch(shared: &Mutex<Option<MediaView>>, rx: &Receiver<MediaCommand>) {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    let manager = match Manager::RequestAsync().and_then(|op| op.join()) {
        Ok(m) => m,
        Err(e) => {
            bevy::log::info!("scripts: other apps' music: the system's media sessions can't be read ({e})");
            return;
        }
    };
    // (the first look is logged either way)
    let mut was: Option<Option<(String, String)>> = None;
    loop {
        match rx.recv_timeout(LOOK) {
            Ok(c) => {
                press(&manager, c);
                // (more presses waiting go at once; the state is read again right after)
                while let Ok(c) = rx.try_recv() {
                    press(&manager, c);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        let now = read(&manager);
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
}

#[cfg(not(windows))]
fn watch(_: &Mutex<Option<MediaView>>, _: &Receiver<MediaCommand>) {}

#[cfg(windows)]
fn read(manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager) -> Option<MediaView> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
    let session = manager.GetCurrentSession().ok()?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
    let playing = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Status::Playing);
    // (an app playing without a title still counts: the scripts show the app's name; one stopped without is none)
    if title.trim().is_empty() && !playing {
        return None;
    }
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
fn press(manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager, c: MediaCommand) {
    let Ok(session) = manager.GetCurrentSession() else { return };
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
