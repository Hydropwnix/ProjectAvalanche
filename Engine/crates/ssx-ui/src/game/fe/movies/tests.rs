use super::*;
use crate::game::fe::frame_state::FrameState;

fn with_env<R>(fe: &mut FrontEnd, f: impl FnOnce(&mut FrontEnd, &mut FeEnv) -> R) -> R {
    let mut values = crate::game::values::UiValues::new();
    let mut loc = crate::game::loc::Localization::empty(crate::game::loc::Language::English);
    let mut cache = crate::game::liveevents::cache::EventCache::default();
    let mut nav = Vec::new();
    let mut ridernet = crate::game::ridernet::NoRiderNet::default();
    let mut env = FeEnv {
        values: &mut values,
        loc: &mut loc,
        nav_events: &mut nav,
        nav_idle: true,
        ridernet: &mut ridernet,
        live_events: (&mut cache, 0),
        geocache: &crate::game::geocache::GeoCache::new(0),
    };
    f(fe, &mut env)
}

fn finish(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.movie_seen = true;
    fe.movie_finished(env);
}

fn front_end() -> FrontEnd {
    let mut fe = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    fe.frame_state = FrameState::FrontEnd;
    fe
}

#[test]
fn the_render_loops_period_is_the_rates_in_single_precision() {
    let mut r = RenderLoop::default();
    assert_eq!((r.hz, r.period_ns()), (RENDER_HZ, 16_666_668));
    r.set_rate(MOVIE_HZ);
    assert_eq!((r.hz, r.period_ns()), (MOVIE_HZ, 33_366_700));
}

#[test]
fn the_render_loop_steps_when_due_and_twice_at_most_after_a_stall() {
    let mut r = RenderLoop::default();
    let steps: Vec<u32> = (0..4).map(|_| r.advance(0.01)).collect();
    assert_eq!(steps, [0, 1, 0, 1], "10 ms frames: the time past each step carried");
    let mut r = RenderLoop::default();
    let steps: u32 = (0..100).map(|_| r.advance(0.01)).sum();
    assert_eq!(steps, 59, "a second: 59 periods of 16 666 668 ns");
    let mut r = RenderLoop::default();
    assert_eq!(r.advance(0.5), 2, "a stall: two steps");
    assert_eq!(r.advance(0.0), 0, "and nothing owed after them");
    r.set_rate(MOVIE_HZ);
    let steps: u32 = (0..100).map(|_| r.advance(0.01)).sum();
    assert_eq!(steps, 29, "29.97 Hz under a movie: 29 periods of 33 366 700 ns in a second");
}

#[test]
fn queueing_sets_the_movies_rate_and_the_empty_queue_restores_the_saved_one() {
    let mut fe = front_end();
    fe.queue_movie(MovieRequest::new("a", "boot"));
    assert_eq!((fe.render.hz, fe.render.saved_hz), (MOVIE_HZ, RENDER_HZ));
    with_env(&mut fe, finish);
    assert!(!fe.movie_queued());
    assert_eq!(fe.render.hz, RENDER_HZ, "restored");
    fe.queue_movie(MovieRequest::new("b", "attract"));
    fe.queue_movie(MovieRequest::new("c", "attract"));
    assert_eq!(fe.render.saved_hz, MOVIE_HZ, "the second queueing saved the movies' rate");
    with_env(&mut fe, |fe, env| {
        finish(fe, env);
        assert_eq!(fe.render.hz, MOVIE_HZ, "one still queued");
        finish(fe, env);
    });
    assert!(!fe.movie_queued());
    assert_eq!(fe.render.hz, MOVIE_HZ, "the saved rate was the movies'");
}

#[test]
fn the_skip_countdown_counts_render_steps() {
    let mut fe = front_end();
    fe.queue_movie(MovieRequest::new("a", "attract"));
    fe.skip_movie(MOVIE_SKIP_FROM_FRAME);
    let step = 1.0 / f64::from(MOVIE_HZ);
    for _ in 0..3 {
        fe.render_frame(step);
    }
    assert!(!fe.movie_stop, "three steps: the countdown at 0");
    fe.render_frame(step);
    assert!(fe.movie_stop, "the fourth: the stop");

    let mut fe = front_end();
    fe.queue_movie(MovieRequest::new("a", "attract"));
    fe.skip_movie(MOVIE_SKIP_FROM_FRAME);
    fe.frame_state = FrameState::Loading;
    for _ in 0..8 {
        fe.render_frame(step);
    }
    assert_eq!(fe.movie_skip, 3, "the loading state's render step has no movie manager update");
    fe.frame_state = FrameState::FrontEnd;
    fe.render.switching = true;
    fe.render_frame(step);
    assert_eq!(fe.movie_skip, 3, "a switch's step runs no state");
    fe.render_frame(step);
    assert_eq!(fe.movie_skip, 2);
}
