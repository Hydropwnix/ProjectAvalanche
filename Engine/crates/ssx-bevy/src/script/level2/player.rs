use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError};

use ssx_assets::content::GameContent;
use ssx_assets::content::audio::AudioScope;
use ssx_assets::content::audio::stream::{FrameSource, MUSIC_RATE, MusicStream, Positioned, file_source};
use ssx_content::ContentId;
use ssx_content::user::{FileKind, UserFolder, UserId};
use ssx_script::host::game::state::{MusicOrder, SongId, SongSource, SongView};

use crate::audio::music::GameAudio;
use crate::audio::music::script_song::{HELD, PLAYING, ScriptSong};

struct Opened {
    src: Box<dyn FrameSource>,
    at: u64,
    length: f64,
    /// The song's own level on the music bus (`script_song_trim`; 1 for a seek, which keeps the song's).
    trim: f32,
}

#[derive(Clone)]
enum Want {
    Play { package: String, id: SongId, from: f64, fade: f32 },
    Seek { serial: u64, id: SongId, seconds: f64 },
}

type Opening = (Want, Mutex<Receiver<Result<Opened, String>>>);

struct Current {
    package: String,
    id: SongId,
    serial: u64,
    length: f64,
    volume: f32,
}

#[derive(Default)]
pub(in crate::script) struct Player {
    current: Option<Current>,
    opening: Option<Opening>,
    wanted: Option<Want>,
    serial: u64,
    ended: u64,
    root: Option<PathBuf>,
}

impl Player {
    pub(in crate::script) fn take(
        &mut self,
        orders: Vec<MusicOrder>,
        audio: Option<&GameAudio>,
        content: &std::sync::Arc<GameContent>,
    ) {
        for o in orders {
            match o {
                MusicOrder::Play { package, id, from, fade } => {
                    if let SongSource::User(u) = id.source()
                        && u.package() != package
                    {
                        bevy::log::warn!("scripts: [{package}] music: {id}: another package's file");
                        continue;
                    }
                    self.want(Want::Play { package, id, from, fade }, content);
                }
                MusicOrder::Seek { package, seconds } => {
                    let Some(c) = self.current.as_ref().filter(|c| c.package == package) else { continue };
                    let w = Want::Seek { serial: c.serial, id: c.id.clone(), seconds };
                    self.want(w, content);
                }
                MusicOrder::Pause { package } => self.on_song(&package, audio, |s| s.pause(true)),
                MusicOrder::Resume { package } => self.on_song(&package, audio, |s| s.pause(false)),
                MusicOrder::Volume { package, volume } => {
                    if let Some(c) = self.current.as_mut().filter(|c| c.package == package) {
                        c.volume = volume;
                    }
                    self.on_song(&package, audio, move |s| s.set_volume(volume));
                }
                MusicOrder::Stop { package, fade } => self.stop(&package, fade, audio),
            }
        }
    }

    fn want(&mut self, w: Want, content: &std::sync::Arc<GameContent>) {
        if self.opening.is_some() {
            self.wanted = Some(w);
            return;
        }
        self.open(w, content);
    }

    fn open(&mut self, w: Want, content: &std::sync::Arc<GameContent>) {
        let (id, from) = match &w {
            Want::Play { id, from, .. } => (id.clone(), *from),
            Want::Seek { id, seconds, .. } => (id.clone(), *seconds),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let content = content.clone();
        let root = self.root();
        let measure = matches!(w, Want::Play { .. });
        let spawned = std::thread::Builder::new().name("script-music-player".into()).spawn(move || {
            let _ = tx.send(open_song(&content, root.as_deref(), &id, from, measure));
        });
        match spawned {
            Ok(_) => self.opening = Some((w, Mutex::new(rx))),
            Err(e) => bevy::log::warn!("scripts: the music player: no thread to open the song ({e})"),
        }
    }

    fn root(&mut self) -> Option<PathBuf> {
        if self.root.is_none() {
            self.root = super::files::roots(None).user;
        }
        self.root.clone()
    }

    fn on_song(&self, package: &str, audio: Option<&GameAudio>, f: impl FnOnce(&mut ScriptSong) + Send + 'static) {
        let (Some(c), Some(audio)) = (self.current.as_ref().filter(|c| c.package == package), audio) else { return };
        let (slot, serial) = (audio.player.slot.clone(), c.serial);
        audio.post(move |_, _| {
            if let Ok(mut s) = slot.lock()
                && let Some(song) = s.song.as_mut().filter(|s| s.serial == serial)
            {
                f(song);
            }
        });
    }

    fn stop(&mut self, package: &str, fade: f32, audio: Option<&GameAudio>) {
        let mine = |w: &Want, current: Option<&Current>| match w {
            Want::Play { package: p, .. } => p == package,
            Want::Seek { serial, .. } => current.is_some_and(|c| c.serial == *serial && c.package == package),
        };
        if self.wanted.as_ref().is_some_and(|w| mine(w, self.current.as_ref())) {
            self.wanted = None;
        }
        if self.opening.as_ref().is_some_and(|(w, _)| mine(w, self.current.as_ref())) {
            self.opening = None;
        }
        self.on_song(package, audio, move |s| s.stop(fade));
        if self.current.as_ref().is_some_and(|c| c.package == package) {
            self.current = None;
        }
    }

    pub(in crate::script) fn clear(&mut self, audio: Option<&GameAudio>) {
        (self.current, self.opening, self.wanted) = (None, None, None);
        if let Some(audio) = audio {
            let slot = audio.player.slot.clone();
            audio.post(move |_, _| {
                if let Ok(mut s) = slot.lock() {
                    s.clear();
                }
            });
        }
    }
}

impl Player {
    pub(in crate::script) fn frame(
        &mut self,
        audio: Option<&GameAudio>,
        content: &std::sync::Arc<GameContent>,
    ) -> (Option<SongView>, Option<(String, SongId)>) {
        self.poll(audio, content);
        let Some(audio) = audio else { return (None, None) };
        let status = &audio.player.status;
        let ended = status.ended.load(Relaxed);
        let mut end = None;
        if ended != self.ended {
            self.ended = ended;
            if let Some(c) = self.current.take_if(|c| c.serial == ended) {
                end = Some((c.package, c.id));
            }
        }
        let song = self.current.as_ref().map(|c| {
            let reported = status.serial.load(Relaxed) == c.serial;
            let flags = if reported { status.flags.load(Relaxed) } else { 0 };
            let position = if reported { status.position.load(Relaxed) as f64 / f64::from(MUSIC_RATE) } else { 0.0 };
            SongView {
                package: c.package.clone(),
                id: c.id.clone(),
                position: position.min(c.length),
                length: c.length,
                playing: flags & PLAYING != 0,
                volume: c.volume,
                held: flags & HELD != 0,
            }
        });
        (song, end)
    }

    fn poll(&mut self, audio: Option<&GameAudio>, content: &std::sync::Arc<GameContent>) {
        let Some((want, rx)) = &self.opening else { return };
        let got = match rx.lock().map(|r| r.try_recv()) {
            Ok(Ok(g)) => g,
            Ok(Err(TryRecvError::Empty)) => return,
            _ => Err("the song's opener ended without it".to_string()),
        };
        let want = want.clone();
        self.opening = None;
        match (got, audio) {
            (Ok(o), Some(audio)) => self.start(want, o, audio),
            (Ok(_), None) => bevy::log::warn!("scripts: the music player: the game's audio does not run"),
            (Err(e), _) => {
                let (package, id) = match &want {
                    Want::Play { package, id, .. } => (package.as_str(), id),
                    Want::Seek { id, .. } => ("", id),
                };
                bevy::log::warn!("scripts: [{package}] music: {id}: {e}");
            }
        }
        if let Some(w) = self.wanted.take() {
            self.open(w, content);
        }
    }

    fn start(&mut self, want: Want, o: Opened, audio: &GameAudio) {
        let (slot, status) = (audio.player.slot.clone(), audio.player.status.clone());
        match want {
            Want::Play { package, id, fade, .. } => {
                self.serial += 1;
                let serial = self.serial;
                let stream = MusicStream::play(id.to_string(), o.src);
                let (at, trim) = (o.at, o.trim);
                audio.post(move |_, _| {
                    if let Ok(mut s) = slot.lock() {
                        s.play(ScriptSong::new(serial, stream, at, fade, status).with_trim(trim), fade);
                    }
                });
                bevy::log::info!("scripts: [{package}] music: {id} plays");
                self.current = Some(Current { package, id, serial, length: o.length, volume: 1.0 });
            }
            Want::Seek { serial, id, .. } => {
                if self.current.as_ref().is_none_or(|c| c.serial != serial) {
                    return;
                }
                let stream = MusicStream::play(id.to_string(), o.src);
                let at = o.at;
                audio.post(move |_, _| {
                    if let Ok(mut s) = slot.lock()
                        && let Some(song) = s.song.as_mut().filter(|s| s.serial == serial)
                    {
                        song.seek(stream, at);
                    }
                });
            }
        }
    }
}

fn open_song(
    content: &std::sync::Arc<GameContent>,
    root: Option<&Path>,
    id: &SongId,
    from: f64,
    measure: bool,
) -> Result<Opened, String> {
    let source = |id: &SongId| match id.source() {
        SongSource::Content(id) => content_song(content, id),
        SongSource::User(id) => user_song(root, id),
    };
    let src = source(id)?;
    let trim = if measure { song_trim(id, || source(id)) } else { 1.0 };
    let (rate, frames) = (src.rate(), src.frames());
    if rate == 0 {
        return Err("a song at 0 Hz".into());
    }
    let p = Positioned::new(src, from)?;
    let at = (u128::from(p.at()) * u128::from(MUSIC_RATE) / u128::from(rate)) as u64;
    Ok(Opened { src: Box::new(p), at, length: frames as f64 / f64::from(rate), trim })
}

/// A song's level on the music bus (`script_song_trim`), measured once a run (a second decode of the song, read
/// faster than it plays) and kept by its id; 1 (the bus's fixed gain) if it can't be.
fn song_trim(id: &SongId, open: impl FnOnce() -> Result<Box<dyn FrameSource>, String>) -> f32 {
    static TRIMS: Mutex<Option<std::collections::HashMap<String, f32>>> = Mutex::new(None);
    let key = id.to_string();
    if let Some(t) = TRIMS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&key).copied())) {
        return t;
    }
    let t0 = std::time::Instant::now();
    let Ok(mut src) = open() else { return 1.0 };
    // (a quarter of an hour at most)
    let limit = u64::from(src.rate()) * 900;
    let level = ssx_assets::musicbox::MUSIC_SUBMIX_LEVEL;
    let trim = ssx_assets::sfx_bus::script_song_trim(src.as_mut(), level, limit).unwrap_or(1.0).clamp(0.1, 4.0);
    bevy::log::info!(
        "scripts: music: {key}: its level {:+.1} dB from the music bus's fixed gain (measured in {:.2} s)",
        20.0 * trim.log10(),
        t0.elapsed().as_secs_f32()
    );
    if let Ok(mut m) = TRIMS.lock() {
        m.get_or_insert_with(Default::default).insert(key, trim);
    }
    trim
}

fn content_song(content: &std::sync::Arc<GameContent>, id: &ContentId) -> Result<Box<dyn FrameSource>, String> {
    let plan = content.music_plan(&AudioScope::MusicMenu);
    let disc = id.path().strip_prefix("licensed/").filter(|_| id.namespace() == ssx_content::BASE_NAMESPACE);
    let src: Box<dyn FrameSource> = match disc {
        Some(n) => {
            let n = n.parse::<u32>().map_err(|_| "not a licensed song".to_string())?;
            match plan.music.licensed.get(&n) {
                Some(t) => file_source(&t.file)?,
                None => {
                    let mb = ssx_assets::musicbox::MusicBox::load(content.big_root()).map_err(|e| format!("{e:#}"))?;
                    Box::new(mb.song_frames(n).map_err(|e| format!("{e:#}"))?)
                }
            }
        }
        None => {
            let t = plan.music.added.iter().find(|t| t.key.as_ref() == Some(id));
            let t = t.ok_or("not a song the music menu's list takes (a playlist's songs are <playlist>/<n>)")?;
            file_source(&t.file)?
        }
    };
    Ok(src)
}

fn user_song(root: Option<&Path>, id: &UserId) -> Result<Box<dyn FrameSource>, String> {
    if id.kind() != FileKind::Audio {
        return Err("not an audio file".into());
    }
    let root = root.ok_or("no user folders here")?;
    let folder = UserFolder::open(root, id.package())?;
    let listing = folder.list(FileKind::Audio)?;
    let file = listing.find(id.name()).ok_or("no such file")?;
    let limits = ssx_content::audio::Limits::music();
    let bytes = folder.read(FileKind::Audio, &file.file, limits.max_file_bytes)?;
    let decoder = ssx_content::audio::Decoder::open(&file.file, bytes.into(), &limits).map_err(|e| e.to_string())?;
    Ok(Box::new(decoder))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(frames: u32) -> Vec<u8> {
        let data = frames * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&32_000u32.to_le_bytes());
        b.extend_from_slice(&64_000u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data.to_le_bytes());
        b.resize(b.len() + data as usize, 0);
        b
    }

    #[test]
    fn a_user_song_is_opened_from_its_folder_by_the_music_decoder() {
        let root = std::env::temp_dir().join(format!("ssx-user-songs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let audio = root.join("dj").join("audio");
        std::fs::create_dir_all(&audio).unwrap();
        std::fs::write(audio.join("tone.wav"), wav(16_000)).unwrap();
        std::fs::write(audio.join("fake.mp3"), b"a text file renamed to .mp3, not an MPEG stream").unwrap();
        let id = |kind, name: &str| UserId::new("dj", kind, name).unwrap();
        let src = user_song(Some(&root), &id(FileKind::Audio, "tone")).unwrap();
        assert_eq!((src.rate(), src.channels(), src.frames()), (32_000, 1, 16_000));
        let refused = [
            (Some(root.as_path()), id(FileKind::Audio, "fake"), "fake.mp3"),
            (Some(root.as_path()), id(FileKind::Audio, "gone"), "no such file"),
            (Some(root.as_path()), id(FileKind::Image, "tone"), "not an audio file"),
            (None, id(FileKind::Audio, "tone"), "no user folders"),
        ];
        for (root, id, why) in refused {
            let e = user_song(root, &id).err().unwrap_or_default();
            assert!(e.contains(why), "{id}: {e} ({why})");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
