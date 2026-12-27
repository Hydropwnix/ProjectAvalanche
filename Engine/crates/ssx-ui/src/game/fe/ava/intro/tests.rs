use std::sync::Arc;

use super::*;
use crate::game::fe::MovieRequest;
use crate::game::fe::menus::boot::{ATTRACT_MOVIE, BOOT_MOVIE, ESRB_READY};
use crate::game::loc::{Language, Localization};
use crate::game::values::UiValues;

const STEP: f64 = 1.0 / 30.0;
const COMPOSED_END_S: f64 = player::ORIGINAL_END as f64 / player::RATE as f64;
const CONTROLLER: u16 = 0x229;
const NOTICE_S: f64 = 1.0;

struct Boot {
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    nav: Vec<String>,
    notice_at: Option<f64>,
}

impl Boot {
    fn bare(title_update: bool) -> Self {
        let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
        fe.boot = boot::BootFlow::of(title_update);
        let (values, loc) = (UiValues::new(), Localization::empty(Language::English));
        Boot { fe, values, loc, nav: Vec::new(), notice_at: Some(NOTICE_S) }
    }

    fn port(title_update: bool) -> Self {
        let mut b = Self::bare(title_update);
        turn_on(&mut b.fe, &mut b.values);
        b.call(boot::activate);
        b
    }

    fn new() -> Self {
        let b = Self::port(false);
        assert!(b.listening(), "the start screen listens");
        b
    }

    fn classic() -> Self {
        let mut b = Self::bare(false);
        boot::set_launch_data(&mut b.values);
        b.call(boot::activate);
        assert!(b.listening(), "the start screen listens");
        b
    }

    fn listening(&self) -> bool {
        !self.fe.boot.attract_off && self.fe.boot.handle_input
    }

    fn call<R>(&mut self, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
        let (values, loc, nav_events) = (&mut self.values, &mut self.loc, &mut self.nav);
        let ridernet = &mut crate::game::ridernet::NoRiderNet::default();
        f(
            &mut self.fe,
            &mut FeEnv {
                values,
                loc,
                nav_events,
                nav_idle: true,
                ridernet,
                live_events: (&mut Default::default(), 0),
                geocache: &crate::game::geocache::GeoCache::new(0),
            },
        )
    }

    fn step(&mut self, menu_up: bool) {
        self.fe.time += STEP;
        let held = self.fe.movie_queued();
        self.call(|fe, env| {
            if !held {
                boot::update(fe, env, STEP);
            }
            update(fe, env, STEP, menu_up);
        });
        if let (Some(e), Some(at)) = (self.fe.boot.esrb.as_mut(), self.notice_at)
            && !e.played
            && !held
            && self.fe.time + 1e-9 >= at
        {
            e.bound = true;
            self.notice_at = None;
            self.call(|fe, env| fe.action(env, "bootflow", "A_BootESRBStart", &ActionParam::number(0.0)));
        }
        if let Some(i) = self.nav.iter().position(|e| e == "go_to_title_screen") {
            self.nav.remove(i);
            self.call(boot::activate);
        }
    }

    fn attract_asked(&self) -> bool {
        self.fe.log.iter().any(|l| l.contains(&format!("FLOW_PlayMovie {ATTRACT_MOVIE}")))
    }

    fn movie_asked(&self) -> bool {
        self.fe.log.iter().any(|l| l.contains("FLOW_PlayMovie"))
    }

    fn started(&self) -> bool {
        boot::flow_started(&self.values)
    }

    fn until_started(&mut self, max: usize) -> f64 {
        for n in 1..=max {
            self.step(false);
            if self.started() {
                return n as f64 * STEP;
            }
        }
        panic!("no start within {max} updates: {:?}", self.fe.log);
    }
}

impl Boot {
    fn run(&mut self, menu_at: f64, max: f64) -> Run {
        let mut run = Run::default();
        let mut t = 0.0;
        while self.fe.ava.intro.phase() != Phase::Done {
            self.step(t + 1e-9 >= menu_at);
            t += STEP;
            let phase = self.fe.ava.intro.phase();
            if run.start.is_none() && self.started() {
                run.start = Some(t);
            }
            if run.ready.is_none() && self.fe.ava.intro.is_loaded() {
                run.ready = Some(t);
            }
            if matches!(phase, Phase::Fading(_)) {
                run.fade.get_or_insert(t);
                run.alphas.push(self.fe.ava.intro.alpha());
            }
            if self.fe.ava.intro.holds_music() {
                run.music_held = t;
            }
            assert!(t < max, "the intro still covers at {t:.2} s: {:?}", self.fe.log);
        }
        run.end = t;
        run
    }
}

#[derive(Debug, Default)]
struct Run {
    start: Option<f64>,
    ready: Option<f64>,
    fade: Option<f64>,
    end: f64,
    music_held: f64,
    alphas: Vec<f32>,
}

const BLOCK_S: f64 = 256.0 / 48_000.0;

#[test]
fn the_intro_starts_the_boot_flow_at_one_and_a_half_seconds() {
    let mut b = Boot::new();
    b.step(false);
    assert_eq!(b.fe.ava.intro.phase(), Phase::Playing);
    assert!(b.fe.ava.intro.covers() && b.fe.ava.intro.holds_music() && b.fe.ava.intro.holds_start());
    assert_eq!(b.fe.ava.intro.alpha(), 1.0);
    let at = b.until_started(90) + STEP;
    assert!((at - AUTO_START_S).abs() <= STEP + 1e-9, "started {at:.3} s into the intro");
    assert_eq!(b.values.int(CONTROLLER), i32::from(crate::game::input::KEYBOARD_DEVICE));
    assert_eq!(b.fe.ava.intro.phase(), Phase::Started);
    for _ in 0..(40.0 / STEP) as usize {
        b.step(false);
        assert!(b.fe.ava.intro.holds_music() && b.fe.ava.intro.alpha() == 1.0);
    }
    assert!(!b.fe.ava.intro.is_loaded() && b.fe.ava.intro.phase() == Phase::Started);
    assert!(!b.attract_asked(), "no attract movie: {:?}", b.fe.log);
    assert!(b.fe.log.iter().any(|l| l.contains("the Project Avalanche intro starts the boot flow")));
}

#[test]
fn the_sounds_clock_decides_and_a_lagging_one_is_not_waited_for() {
    let mut b = Boot::new();
    b.fe.ava.intro.attach(Some(Arc::default()));
    b.step(false);
    let mut fe_time = STEP;
    while !b.started() {
        b.fe.ava.intro.player_time((fe_time - 0.5).max(0.0));
        b.step(false);
        fe_time += STEP;
        assert!(fe_time < 3.0, "no start");
    }
    assert!((fe_time - (AUTO_START_S + 0.5)).abs() <= 2.0 * STEP, "started at {fe_time:.3} s of the front end's clock");

    let mut b = Boot::new();
    b.fe.ava.intro.attach(Some(Arc::default()));
    b.step(false);
    b.fe.ava.intro.player_time(0.2);
    let at = b.until_started(150) + STEP;
    assert!((at - (AUTO_START_S + PLAYER_LAG_S)).abs() <= STEP + 1e-9, "started at {at:.3} s");
    assert!(b.fe.log.iter().any(|l| l.contains("lags")));
}

#[test]
fn the_fade_follows_the_frames_clock_not_the_update() {
    let mut b = Boot::new();
    let shared: Arc<Shared> = Arc::default();
    b.fe.ava.intro.attach(Some(shared.clone()));
    let mut timeline = Timeline::default();
    let mut t = 0.0;
    while t < 5.0 {
        timeline.advance(1600, shared.is_loaded());
        shared.publish(1, &timeline);
        t = timeline.rendered() as f64 / f64::from(player::RATE);
        b.fe.ava.intro.player_time(t);
        b.step(true);
    }
    assert_eq!(
        (b.fe.ava.intro.phase(), shared.path(), b.fe.ava.intro.alpha()),
        (Phase::Ready, player::PATH_SHORT, 1.0)
    );
    b.fe.ava.intro.player_time(5.4);
    let alpha = b.fe.ava.intro.alpha();
    assert_eq!(b.fe.ava.intro.phase(), Phase::Ready);
    assert!((alpha - smoothstep((SHORT_FADE_END_S - 5.4) / SHORT_FADE_S)).abs() < 1e-6 && alpha < 0.95, "{alpha}");
}

#[test]
fn ready_by_the_split_the_composed_seven_seconds_play() {
    let mut b = Boot::new();
    let run = b.run(0.0, 10.0);
    let (start, ready, fade) = (run.start.unwrap(), run.ready.unwrap(), run.fade.unwrap());
    assert!((start - AUTO_START_S).abs() <= STEP + 1e-9 && (ready - start).abs() <= STEP + 1e-9, "{run:?}");
    assert!((fade - (SHORT_FADE_END_S - SHORT_FADE_S)).abs() <= STEP + BLOCK_S, "{run:?}");
    assert!((run.end - COMPOSED_END_S).abs() <= STEP + BLOCK_S, "{run:?}");
    assert!(run.alphas.windows(2).all(|w| w[1] <= w[0]) && run.alphas[0] > 0.99, "{:?}", run.alphas);
    assert!((run.music_held - (fade - STEP)).abs() <= 1e-9, "{run:?}");
    assert_eq!(b.fe.ava.intro.sound().path(), player::PATH_SHORT);
    assert!(!b.fe.ava.intro.covers() && b.fe.ava.intro.alpha() == 0.0);
}

#[test]
fn a_longer_boot_holds_the_sound_and_releases_it() {
    for (menu_at, release_from) in [(4.0, 5.5), (20.0, 20.0), (61.0, 61.0)] {
        let mut b = Boot::new();
        let run = b.run(menu_at, 80.0);
        let fade = run.fade.unwrap();
        assert!((fade - release_from).abs() <= 2.0 * STEP + BLOCK_S, "{menu_at}: {run:?}");
        assert!((run.end - (fade + 1.5)).abs() <= 2.0 * STEP + BLOCK_S, "{menu_at}: {run:?}");
        assert!(run.alphas.windows(2).all(|w| w[1] <= w[0]), "{menu_at}: {:?}", run.alphas);
        assert_eq!(b.fe.ava.intro.sound().path(), player::PATH_LONG);
        assert!(b.fe.log.iter().any(|l| l.contains("the long mix's release")), "{:?}", b.fe.log);
    }
}

#[test]
fn a_failed_picture_starts_at_once_and_gives_way_with_the_menu() {
    let mut b = Boot::new();
    b.step(false);
    b.fe.ava.intro.player_failed("no device");
    b.fe.ava.intro.player_failed("a second reason is not kept");
    b.step(false);
    assert!(b.started() && b.fe.ava.intro.phase() == Phase::Started);
    assert!(!b.fe.ava.intro.holds_music());
    assert!(b.fe.log.iter().any(|l| l.contains("cannot be drawn (no device)")));
    b.step(true);
    assert_eq!(b.fe.ava.intro.phase(), Phase::Fading(Fade::Plain { t: 0.0, from: 1.0 }));
    let mut n = 0;
    while b.fe.ava.intro.phase() != Phase::Done {
        b.step(true);
        n += 1;
    }
    assert_eq!(n, (FADE_S / STEP).round() as usize);
}

#[test]
fn without_a_menu_the_game_is_called_ready_after_the_hold() {
    let mut b = Boot::new();
    let run = b.run(f64::INFINITY, 130.0);
    let (start, ready) = (run.start.unwrap(), run.ready.unwrap());
    assert!((ready - start - HOLD_LIMIT_S).abs() <= STEP + 1e-9, "{run:?}");
    assert!((run.end - ready - 1.5).abs() <= 2.0 * STEP + BLOCK_S, "{run:?}");
    assert!(run.end < LONGEST_S);
}

#[test]
fn a_stalled_sound_is_not_followed_for_ever() {
    let mut b = Boot::new();
    b.fe.ava.intro.attach(Some(Arc::default()));
    let run = b.run(0.0, 30.0);
    let ready = run.ready.unwrap();
    assert!((run.fade.unwrap() - ready - DONE_WAIT_S).abs() <= STEP + 1e-9, "{run:?}");
    assert!((run.end - run.fade.unwrap() - FADE_S).abs() <= STEP + 1e-9, "{run:?}");
    let later: Arc<Shared> = Arc::default();
    b.fe.ava.intro.attach(Some(later.clone()));
    assert!(later.is_loaded());
}

#[test]
fn without_a_start_screen_the_game_is_called_ready_after_its_wait() {
    let mut b = Boot::port(true);
    b.notice_at = None;
    let mut t = 0.0;
    while b.fe.ava.intro.phase() == Phase::Playing {
        b.step(false);
        t += STEP;
        assert!(t < TITLE_WAIT_S + 1.0, "it never gave way");
    }
    assert!((t - TITLE_WAIT_S).abs() <= STEP + 1e-9, "called ready after {t:.3} s");
    assert!(b.fe.ava.intro.phase() == Phase::Ready && !b.started());
    b.notice_at = Some(b.fe.time + STEP);
    for _ in 0..(31.0 / STEP) as usize {
        b.step(false);
    }
    assert!(b.listening() && !b.started() && b.fe.ava.intro.phase() == Phase::Done, "{:?}", b.fe.log);
    assert!(!b.movie_asked(), "{:?}", b.fe.log);
}

#[test]
fn the_menus_sound_waits_for_the_hand_over() {
    let mut b = Boot::new();
    b.step(false);
    b.fe.play_sound(MENU_READY);
    assert_eq!(std::mem::take(&mut b.fe.ui_sounds), vec![MENU_READY], "before the start");
    b.until_started(90);
    b.fe.play_sound(MENU_READY);
    b.fe.play_sound(48);
    assert_eq!(std::mem::take(&mut b.fe.ui_sounds), vec![48], "held under the intro");
    while !matches!(b.fe.ava.intro.phase(), Phase::Fading(_)) {
        assert!(b.fe.ui_sounds.is_empty(), "played before the hand-over");
        b.step(true);
        if b.fe.ava.intro.phase() == Phase::Ready {
            b.fe.play_sound(MENU_READY);
        }
    }
    assert_eq!(std::mem::take(&mut b.fe.ui_sounds), vec![MENU_READY], "at the hand-over, once");
    b.fe.play_sound(MENU_READY);
    assert_eq!(std::mem::take(&mut b.fe.ui_sounds), vec![MENU_READY], "from the hand-over on");

    let mut b = Boot::classic();
    b.step(false);
    b.fe.play_sound(MENU_READY);
    assert_eq!(b.fe.ui_sounds, vec![MENU_READY]);
}

#[test]
fn the_intro_begins_at_the_turn_on_or_after_a_queued_movie() {
    let mut b = Boot::bare(true);
    turn_on(&mut b.fe, &mut b.values);
    assert!(b.fe.ava.intro.phase() == Phase::Playing && b.fe.ava.intro.covers(), "begun at the turn-on");
    assert!(!b.fe.movie_queued() && b.fe.updates == 0);

    let mut b = Boot::bare(false);
    b.fe.queue_movie(MovieRequest::new("ssx:movie/test", "test"));
    turn_on(&mut b.fe, &mut b.values);
    b.call(boot::activate);
    assert!(b.fe.ava.intro.phase() == Phase::Waiting && !b.fe.ava.intro.covers());
    for _ in 0..10 {
        b.step(false);
    }
    assert_eq!(b.fe.ava.intro.phase(), Phase::Waiting, "the queued movie plays first");
    b.call(|fe, env| {
        fe.movie_seen = true;
        fe.movie_finished(env);
    });
    assert!(!b.fe.movie_queued() && !b.movie_asked(), "no boot movie after it: {:?}", b.fe.log);
    b.step(false);
    assert_eq!(b.fe.ava.intro.phase(), Phase::Playing);
    let at = b.until_started(90);
    assert!((at - AUTO_START_S).abs() <= 1e-9, "started {at:.3} s into the intro");

    let mut b = Boot::bare(false);
    b.fe.queue_movie(MovieRequest::new("ssx:movie/test", "test"));
    turn_on(&mut b.fe, &mut b.values);
    b.call(boot::activate);
    b.call(|fe, env| fe.action(env, "bootflow", "A_BootStart", &ActionParam::number(0.0)));
    b.call(|fe, env| {
        fe.movie_seen = true;
        fe.movie_finished(env);
    });
    b.step(false);
    assert_eq!(b.fe.ava.intro.phase(), Phase::Done);
    assert!(!b.fe.ava.intro.covers());
}

#[test]
fn the_port_layer_asks_for_no_boot_or_attract_movie() {
    for title_update in [false, true] {
        let mut b = Boot::port(title_update);
        assert!(!b.fe.movie_queued() && !b.movie_asked(), "{title_update}: {:?}", b.fe.log);
        assert_eq!(b.fe.publish.iter().any(|p| p == ESRB_READY), title_update, "{:?}", b.fe.publish);
        for _ in 0..(40.0 / STEP) as usize {
            b.step(true);
            assert!(!b.fe.movie_queued(), "{title_update}: {:?}", b.fe.log);
        }
        assert!(b.started() && b.fe.ava.intro.phase() == Phase::Done, "{title_update}: {:?}", b.fe.log);
        assert!(!b.movie_asked(), "{title_update}: {:?}", b.fe.log);
    }
}

#[test]
fn the_start_waits_for_the_start_screen_under_the_intro() {
    let mut b = Boot::port(true);
    let notice_up = b.fe.boot.esrb.as_ref().is_some_and(|e| !e.played);
    assert!(notice_up && !b.fe.ava.intro.title && b.fe.ava.intro.phase() == Phase::Playing);
    let at = b.until_started(90);
    assert!((at - AUTO_START_S).abs() <= 1e-9, "started {at:.3} s into the intro");
    let log = b.fe.log.join("\n");
    assert!(log.contains("the ESRB notice is done") && log.contains("the start screen listens 1.03 s"), "{log}");

    let mut b = Boot::port(true);
    b.notice_at = Some(2.0);
    let at = b.until_started(120);
    assert!((at - (2.0 + 2.0 * STEP)).abs() <= 1e-9, "started {at:.3} s into the intro");
}

#[test]
fn without_the_port_layer_the_boot_is_the_discs() {
    let mut b = Boot::bare(false);
    b.call(boot::activate);
    assert!(b.fe.movie_queued() && b.fe.movie.as_ref().is_some_and(|m| m.name == BOOT_MOVIE && !m.can_stop));
    assert_eq!(b.fe.ava.intro.phase(), Phase::Waiting);
    let mut b = Boot::classic();
    for _ in 0..(31.0 / STEP) as usize {
        b.step(true);
    }
    assert!(!b.started() && !b.fe.ava.intro.covers() && b.fe.ava.intro.phase() == Phase::Waiting);
    assert!(b.attract_asked(), "{:?}", b.fe.log);
}

#[test]
fn the_hidden_prompt_is_not_heard() {
    let mut b = Boot::new();
    b.step(false);
    assert_eq!(b.fe.ava.intro.phase(), Phase::Playing);
    b.fe.play_sound(PRESS_START_SHOW);
    b.fe.play_sound(48);
    assert_eq!(std::mem::take(&mut b.fe.ui_sounds), vec![48]);
    b.until_started(90);
    b.fe.play_sound(PRESS_START_SHOW);
    assert_eq!(std::mem::take(&mut b.fe.ui_sounds), vec![PRESS_START_SHOW]);

    let mut b = Boot::classic();
    b.step(false);
    b.fe.play_sound(PRESS_START_SHOW);
    assert_eq!(b.fe.ui_sounds, vec![PRESS_START_SHOW]);
}

#[test]
fn a_test_runs_moment_of_readiness_takes_the_menus_place() {
    let mut b = Boot::new();
    b.fe.ava.intro.ready_at(3.0);
    let run = b.run(6.0, 12.0);
    let ready = run.ready.unwrap();
    assert!((ready - 3.0).abs() <= STEP + BLOCK_S, "{run:?}");
    assert!((run.end - COMPOSED_END_S).abs() <= STEP + BLOCK_S, "{run:?}");
    assert_eq!(b.fe.ava.intro.sound().path(), player::PATH_SHORT);
    let mut b = Boot::new();
    b.fe.ava.intro.ready_at(58.5);
    let run = b.run(4.0, 70.0);
    let (ready, fade) = (run.ready.unwrap(), run.fade.unwrap());
    assert!((ready - 58.5).abs() <= STEP + BLOCK_S && (fade - 58.5).abs() <= 2.0 * STEP + BLOCK_S, "{run:?}");
    assert!((run.end - (fade + 1.5)).abs() <= 2.0 * STEP + BLOCK_S, "{run:?}");
    assert_eq!(b.fe.ava.intro.sound().path(), player::PATH_LONG);
    assert!(b.fe.log.iter().any(|l| l.contains("the test run's 58.50 s")), "{:?}", b.fe.log);
}
