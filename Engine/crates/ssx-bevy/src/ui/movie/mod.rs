mod clock;
mod vp6;
mod webm;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use bevy::prelude::{Assets, Handle, Image};
use ssx_assets::content::GameContent;
use ssx_assets::content::fmv::Fmv;
use ssx_assets::sfx::movie::MovieAudio;

use vp6::Vp6Movie;
pub use vp6::movie_language;
use webm::WebmMovie;

// PORT(choice): a voice waits this long for its first block before the movie runs on its stopwatch (an app without an
// output never runs the voice; while the output runs the voice starts within one output pull, ~21 ms).
const VOICE_WAIT: f64 = 0.5;

enum Inner {
    Disc(Vp6Movie),
    Package(Box<WebmMovie>),
}

pub struct MoviePlayback {
    pub name: String,
    pub image: Handle<Image>,
    pub fps: f64,
    pub frames: usize,
    pub time: f64,
    inner: Inner,
}

impl MoviePlayback {
    pub fn open(name: &str, paths: &[PathBuf], images: &mut Assets<Image>) -> Result<Self> {
        Self::open_lang(name, paths, images, None)
    }

    pub fn open_lang(name: &str, paths: &[PathBuf], images: &mut Assets<Image>, lang: Option<[u8; 2]>) -> Result<Self> {
        Ok(Self::disc(name, Vp6Movie::open_lang(name, paths, images, lang)?))
    }

    pub fn open_fmv(
        name: &str,
        fmv: &Fmv,
        content: &GameContent,
        images: &mut Assets<Image>,
        lang: Option<[u8; 2]>,
    ) -> Result<Self> {
        match fmv {
            Fmv::Disc(path) => Self::open_lang(name, std::slice::from_ref(path), images, lang),
            Fmv::Package { .. } => {
                let m = WebmMovie::open(fmv, content, images)?;
                let image = m.image.clone();
                Ok(Self {
                    name: name.to_string(),
                    image,
                    fps: 0.0,
                    frames: 0,
                    time: 0.0,
                    inner: Inner::Package(Box::new(m)),
                })
            }
        }
    }

    fn disc(name: &str, m: Vp6Movie) -> Self {
        let (image, fps, frames) = (m.image.clone(), m.fps, m.frames);
        Self { name: name.to_string(), image, fps, frames, time: 0.0, inner: Inner::Disc(m) }
    }

    pub fn describe(&self) -> String {
        match &self.inner {
            Inner::Disc(_) => format!("{} frames at {:.2} fps", self.frames, self.fps),
            Inner::Package(m) => m.describe(),
        }
    }

    pub fn frame(&self) -> i32 {
        match &self.inner {
            Inner::Disc(_) => (self.time * self.fps) as i32,
            Inner::Package(m) => m.frame().map_or(0, |f| i32::try_from(f).unwrap_or(i32::MAX)),
        }
    }

    pub fn audio(&self) -> Option<Arc<MovieAudio>> {
        match &self.inner {
            Inner::Disc(m) => m.audio(),
            Inner::Package(m) => m.audio(),
        }
    }

    pub fn advance(&mut self, dt: f64, images: &mut Assets<Image>) -> bool {
        let over = match &mut self.inner {
            Inner::Disc(m) => m.advance(dt, images),
            Inner::Package(m) => m.advance(dt, images),
        };
        self.time = match &self.inner {
            Inner::Disc(m) => m.time,
            Inner::Package(m) => m.time,
        };
        over
    }

    pub fn failure(&self) -> Option<(&ssx_content::ContentId, &str, &str)> {
        match &self.inner {
            Inner::Package(m) => m.failure.as_deref().zip(m.id.as_ref()).map(|(f, id)| (id, m.source.as_str(), f)),
            Inner::Disc(_) => None,
        }
    }

    pub fn picture_counts(&self) -> Option<String> {
        match &self.inner {
            Inner::Package(m) => Some(m.picture_counts()),
            Inner::Disc(_) => None,
        }
    }
}

pub struct LoopingMovie(Box<WebmMovie>);

pub struct LoopingStart(webm::Started);

impl LoopingMovie {
    pub fn start(fmv: &Fmv, content: &GameContent) -> Result<LoopingStart> {
        WebmMovie::start_looping(fmv, content).map(LoopingStart)
    }

    pub fn show(start: LoopingStart, images: &mut Assets<Image>) -> Self {
        Self(Box::new(WebmMovie::looping(start.0, images)))
    }

    pub fn picture(&self) -> Option<&Handle<Image>> {
        self.0.frame().map(|_| &self.0.image)
    }

    pub fn advance(&mut self, dt: f64, images: &mut Assets<Image>) -> bool {
        self.0.advance(dt, images)
    }

    pub fn failure(&self) -> Option<(&ssx_content::ContentId, &str, &str)> {
        self.0.failure.as_deref().zip(self.0.id.as_ref()).map(|(f, id)| (id, self.0.source.as_str(), f))
    }

    pub fn source(&self) -> &str {
        &self.0.source
    }

    pub fn describe(&self) -> String {
        self.0.describe()
    }

    pub fn picture_counts(&self) -> String {
        self.0.picture_counts()
    }
}

pub struct SilentMovie {
    name: String,
    looping: bool,
    inner: Silent,
    disc: Option<PathBuf>,
    passes: u64,
}

enum Silent {
    Disc(Vp6Movie),
    Package(Box<WebmMovie>),
}

pub enum SilentStart {
    Package(Box<webm::Started>),
    Disc(PathBuf),
}

impl SilentMovie {
    pub fn start(fmv: &Fmv, content: &GameContent, looping: bool) -> Result<SilentStart> {
        match fmv {
            Fmv::Disc(path) => Ok(SilentStart::Disc(path.clone())),
            Fmv::Package { .. } => {
                WebmMovie::start_silent(fmv, content, looping).map(|s| SilentStart::Package(Box::new(s)))
            }
        }
    }

    pub fn show(name: &str, start: SilentStart, looping: bool, images: &mut Assets<Image>) -> Result<Self> {
        let (inner, disc) = match start {
            SilentStart::Package(s) => (Silent::Package(Box::new(WebmMovie::silent(*s, images))), None),
            SilentStart::Disc(path) => {
                let m = Vp6Movie::open_with(name, std::slice::from_ref(&path), images, None)?;
                (Silent::Disc(m), Some(path))
            }
        };
        Ok(Self { name: name.to_string(), looping, inner, disc, passes: 0 })
    }

    pub fn image(&self) -> &Handle<Image> {
        match &self.inner {
            Silent::Disc(m) => &m.image,
            Silent::Package(m) => &m.image,
        }
    }

    pub fn has_picture(&self) -> bool {
        match &self.inner {
            Silent::Disc(m) => m.shown.is_some(),
            Silent::Package(m) => m.frame().is_some(),
        }
    }

    pub fn advance(&mut self, dt: f64, images: &mut Assets<Image>) -> bool {
        let over = match &mut self.inner {
            Silent::Disc(m) => m.advance(dt, images),
            Silent::Package(m) => m.advance(dt, images),
        };
        if !over || !self.looping || self.failure().is_some() {
            return over;
        }
        let Some(path) = self.disc.clone() else { return over };
        match Vp6Movie::open_with(&self.name, std::slice::from_ref(&path), images, None) {
            Ok(m) => {
                self.inner = Silent::Disc(m);
                self.passes += 1;
                false
            }
            Err(e) => {
                bevy::log::warn!("movie {}: not opened again for its next pass: {e:#}", self.name);
                true
            }
        }
    }

    pub fn failure(&self) -> Option<&str> {
        match &self.inner {
            Silent::Package(m) => m.failure.as_deref(),
            Silent::Disc(_) => None,
        }
    }

    pub fn describe(&self) -> String {
        let looping = if self.looping { format!(", looping (pass {})", self.passes + 1) } else { String::new() };
        match &self.inner {
            Silent::Disc(m) => format!("{}: VP6 {} frames at {:.2} fps, silent{looping}", self.name, m.frames, m.fps),
            Silent::Package(m) => format!("{}, silent{looping}", m.describe()),
        }
    }
}

pub struct IntroMovie(Box<WebmMovie>);

pub struct IntroStart(webm::Started);

impl IntroMovie {
    pub fn start(name: &str, bytes: &'static [u8]) -> Result<IntroStart> {
        WebmMovie::start_embedded(name, bytes).map(IntroStart)
    }

    pub fn show(start: IntroStart, images: &mut Assets<Image>) -> Self {
        Self(Box::new(WebmMovie::embedded(start.0, images)))
    }

    pub fn advance(&mut self, dt: f64, images: &mut Assets<Image>) -> bool {
        self.0.advance(dt, images)
    }

    pub fn picture(&self) -> Option<&Handle<Image>> {
        self.0.frame().map(|_| &self.0.image)
    }

    pub fn time(&self) -> f64 {
        self.0.time
    }

    pub fn audio(&self) -> Option<Arc<MovieAudio>> {
        self.0.audio()
    }

    pub fn failure(&self) -> Option<&str> {
        self.0.failure.as_deref()
    }

    pub fn describe(&self) -> String {
        self.0.describe()
    }

    pub fn picture_counts(&self) -> String {
        self.0.picture_counts()
    }
}
