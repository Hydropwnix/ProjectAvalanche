use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError};

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::{
    Assets, Camera, Camera2d, ClearColorConfig, Color, Entity, Image, Msaa, Query, Sprite, Transform, Vec2, Vec3,
    Visibility, World, default, error, info,
};
use bevy::render::view::Tonemapping;
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ava::intro::{FADE_S, Phase};

use crate::audio::music::frontend::FrontEndAudio;
use crate::ui::movie::{IntroMovie, IntroStart};

const MOVIE: &[u8] = include_bytes!("../../../../../assets/branding/project-avalanche-intro.webm");
const NAME: &str = "the Project Avalanche intro";
const LAYER: usize = 8;
const ORDER: isize = 2;
const VOICE_TAIL_S: f64 = 1.0;

enum State {
    Idle,
    Starting(Mutex<Receiver<anyhow::Result<IntroStart>>>),
    Playing { movie: Box<IntroMovie>, ended: bool },
    Gone,
}

pub(super) struct IntroView {
    camera: Entity,
    picture: Entity,
    bars: [Entity; 2],
    state: State,
    faded: bool,
    gone_for: f64,
}

pub(super) struct Draw<'a, 'w, 's> {
    pub images: &'a mut Assets<Image>,
    pub sprites: &'a mut Query<'w, 's, (&'static mut Sprite, &'static mut Visibility)>,
    pub cameras: &'a mut Query<'w, 's, &'static mut Camera>,
    pub transforms: &'a mut Query<'w, 's, &'static mut Transform>,
    pub window: Vec2,
}

impl IntroView {
    pub(super) fn spawn(world: &mut World) -> Self {
        let layer = RenderLayers::layer(LAYER);
        let mut sprite = |color: Color| {
            world
                .spawn((Sprite { color, custom_size: Some(Vec2::ONE), ..default() }, Visibility::Hidden, layer.clone()))
                .id()
        };
        let picture = sprite(Color::WHITE);
        let bars = [sprite(Color::BLACK), sprite(Color::BLACK)];
        let camera = world
            .spawn((
                Camera2d,
                Camera { order: ORDER, clear_color: ClearColorConfig::None, is_active: false, ..default() },
                Tonemapping::None,
                Msaa::Off,
                layer,
            ))
            .id();
        Self { camera, picture, bars, state: State::Idle, faded: false, gone_for: 0.0 }
    }

    pub(super) fn frame(&mut self, ui: &mut GameUi, dt: f64, draw: &mut Draw, audio: Option<&mut FrontEndAudio>) {
        let Some(fe) = ui.fe.as_mut() else { return };
        let fe_time = fe.time;
        let intro = &mut fe.ava.intro;
        let (covers, alpha, phase) = (intro.covers(), intro.alpha(), intro.phase());
        self.gone_for = if covers { 0.0 } else { self.gone_for + dt.max(0.0) };
        match &mut self.state {
            State::Idle if covers => {
                if let Err(why) = self.start() {
                    failed(intro, &why, 0.0);
                }
            }
            State::Idle | State::Gone => {}
            State::Starting(rx) => {
                let got = rx.get_mut().map_or(Err(TryRecvError::Disconnected), |rx| rx.try_recv());
                match got {
                    Err(TryRecvError::Empty) => {}
                    Ok(Ok(_)) if !covers => self.state = State::Gone,
                    Ok(Ok(start)) => {
                        let movie = IntroMovie::show(start, draw.images);
                        info!("shell: {NAME} plays ({}) at {fe_time:.2} s of the front end's clock", movie.describe());
                        if let (Some(a), Some(feed)) = (audio, movie.audio()) {
                            a.intro_audio(feed);
                        }
                        self.state = State::Playing { movie: Box::new(movie), ended: false };
                    }
                    Ok(Err(e)) => {
                        let why = format!("{e:#}");
                        failed(intro, &why, 0.0);
                        self.state = State::Gone;
                    }
                    Err(TryRecvError::Disconnected) => {
                        failed(intro, "its worker ended without an answer", 0.0);
                        self.state = State::Gone;
                    }
                }
            }
            State::Playing { movie, ended } => {
                if !*ended {
                    let had_picture = movie.picture().is_some();
                    let over = movie.advance(dt, draw.images);
                    if !had_picture && movie.picture().is_some() {
                        info!("shell: {NAME}'s first picture at {fe_time:.2} s of the front end's clock");
                    }
                    if let Some(why) = movie.failure().map(str::to_string) {
                        failed(intro, &why, movie.time());
                        if movie.picture().is_some() {
                            info!("shell: {NAME}: {}", movie.picture_counts());
                        }
                        *ended = true;
                    } else if over {
                        info!("shell: {NAME} ended at {:.2} s: {}", movie.time(), movie.picture_counts());
                        *ended = true;
                    } else if movie.picture().is_some() {
                        intro.player_time(movie.time());
                    }
                }
                if matches!(phase, Phase::Fading(_)) && !self.faded {
                    self.faded = true;
                    if let Some(a) = movie.audio() {
                        a.fade_out(FADE_S as f32);
                    }
                }
                let voice_over = movie.audio().is_none_or(|a| !a.attached() || a.is_over());
                if !covers && (voice_over || self.gone_for >= VOICE_TAIL_S) {
                    if !*ended {
                        info!("shell: {NAME} given way at {:.2} s: {}", movie.time(), movie.picture_counts());
                    }
                    self.state = State::Gone;
                }
            }
        }
        self.show(covers, alpha, draw);
    }

    fn start(&mut self) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new().name("ssx_intro_movie".into()).spawn(move || {
            let _ = tx.send(IntroMovie::start(NAME, MOVIE));
        });
        match spawned {
            Ok(_) => {
                self.state = State::Starting(Mutex::new(rx));
                Ok(())
            }
            Err(e) => {
                self.state = State::Gone;
                Err(format!("no worker thread for it ({e})"))
            }
        }
    }

    fn show(&self, covers: bool, alpha: f32, draw: &mut Draw) {
        let picture = match &self.state {
            State::Playing { movie, .. } => movie.picture().cloned(),
            _ => None,
        };
        let shown = covers && alpha > 0.0 && !matches!(self.state, State::Gone);
        let w = draw.window;
        let size =
            picture.as_ref().and_then(|p| draw.images.get(p)).map(Image::size_f32).filter(|s| s.x > 0.0 && s.y > 0.0);
        let whole = size.map(|s| s * (w.x / s.x).min(w.y / s.y));
        let bars: [Option<(Vec2, Vec2)>; 2] = match whole {
            None => [Some((w, Vec2::ZERO)), None],
            Some(p) if w.x - p.x >= 1.0 => {
                let bar = Vec2::new((w.x - p.x) / 2.0, w.y);
                let dx = (p.x + bar.x) / 2.0;
                [Some((bar, Vec2::new(-dx, 0.0))), Some((bar, Vec2::new(dx, 0.0)))]
            }
            Some(p) if w.y - p.y >= 1.0 => {
                let bar = Vec2::new(w.x, (w.y - p.y) / 2.0);
                let dy = (p.y + bar.y) / 2.0;
                [Some((bar, Vec2::new(0.0, -dy))), Some((bar, Vec2::new(0.0, dy)))]
            }
            Some(_) => [None, None],
        };
        if let Ok((mut sprite, mut v)) = draw.sprites.get_mut(self.picture) {
            let visible = shown && picture.is_some();
            if let (Some(image), Some(whole)) = (picture, whole) {
                if sprite.image != image {
                    sprite.image = image;
                }
                sprite.custom_size = Some(whole);
            }
            sprite.color = Color::srgba(1.0, 1.0, 1.0, alpha);
            *v = if visible { Visibility::Visible } else { Visibility::Hidden };
        }
        for (entity, bar) in self.bars.iter().zip(bars) {
            if let Ok((mut sprite, mut v)) = draw.sprites.get_mut(*entity) {
                sprite.color = Color::srgba(0.0, 0.0, 0.0, alpha);
                if let Some((size, _)) = bar {
                    sprite.custom_size = Some(size);
                }
                *v = if shown && bar.is_some() { Visibility::Visible } else { Visibility::Hidden };
            }
            if let (Some((_, at)), Ok(mut t)) = (bar, draw.transforms.get_mut(*entity)) {
                t.translation = Vec3::new(at.x, at.y, 0.0);
            }
        }
        if let Ok(mut c) = draw.cameras.get_mut(self.camera) {
            c.is_active = shown;
        }
    }
}

fn failed(intro: &mut ssx_ui::game::fe::ava::intro::Intro, why: &str, at: f64) {
    error!("shell: {NAME} stopped at {at:.2} s: {why}; the game goes on without it");
    intro.player_failed(why);
}
