use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::window::PresentMode;
use bevy::winit::{UpdateMode, WinitSettings};
use ssx_assets::port_options::{FrameLimit, refresh_period};

use super::WindowHidden;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unfocused {
    #[default]
    Game,
    Continuous,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FramePace {
    pub limit: FrameLimit,
    pub unfocused: Unfocused,
    pub refresh_mhz: Option<u32>,
}

const UNFOCUSED_WAIT: Duration = Duration::from_nanos(1_000_000_000 / 60);

impl FramePace {
    pub fn period(self) -> Option<Duration> {
        self.limit.period(self.refresh_mhz)
    }

    pub fn describe(self) -> String {
        match (self.limit, self.period()) {
            (FrameLimit::Off, _) => "off".into(),
            (FrameLimit::RefreshRate, None) => "the refresh rate (none reported: no cap)".into(),
            (FrameLimit::RefreshRate, Some(p)) => {
                let hz = self.refresh_mhz.map_or_else(String::new, ssx_assets::display::hz_text);
                format!("the refresh rate, {hz} Hz ({} ns a frame)", p.as_nanos())
            }
            (FrameLimit::Fps(f), _) => format!("{} a second", f.get()),
        }
    }

    pub fn settings(self) -> WinitSettings {
        let Some(period) = self.period() else {
            return match self.unfocused {
                Unfocused::Game => WinitSettings::game(),
                Unfocused::Continuous => WinitSettings::continuous(),
            };
        };
        // PORT(choice): the cap waits in winit's own wait between two updates (`UpdateMode::Reactive`: bevy_winit
        // 0.20's `ControlFlow::WaitUntil` at the last update's scheduled start plus the period, so the frames keep a
        // fixed grid that does not drift with each frame's length; a frame that ends past its successor's start starts
        // that one at once and the grid from there). The wait is the OS's high-resolution one: on Linux winit's
        // calloop waits in `polling`'s epoll with a timerfd (nanoseconds), on Windows winit 0.30.13's
        // `wait_for_messages_impl` in `MsgWaitForMultipleObjectsEx` on a waitable timer made with
        // `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`. Placed there, after the last update's extract, the render thread draws
        // that frame while the main thread waits, and the keys and pads that arrive during the wait are in the next
        // update (winit hands Bevy the events before it); no event ends the wait early (`react_to_*` false), so the cap
        // holds while the mouse moves. Unfocused the cap or Bevy's 60 a second, the lower. The console had no cap.
        let capped = |wait: Duration| UpdateMode::Reactive {
            wait,
            react_to_device_events: false,
            react_to_user_events: false,
            react_to_window_events: false,
        };
        let unfocused = match self.unfocused {
            Unfocused::Game => capped(period.max(UNFOCUSED_WAIT)),
            Unfocused::Continuous => capped(period),
        };
        WinitSettings { focused_mode: capped(period), unfocused_mode: unfocused }
    }
}

pub fn apply_pace(
    pace: Res<FramePace>,
    mut hidden: ResMut<WindowHidden>,
    mut settings: ResMut<WinitSettings>,
    mut applied: Local<Option<(FrameLimit, Option<Duration>, Unfocused)>>,
) {
    if !pace.is_changed() {
        return;
    }
    let now = (pace.limit, pace.period(), pace.unfocused);
    if applied.replace(now) == Some(now) {
        return;
    }
    let to = pace.settings();
    info!("shell: frame limit {} (focused {:?}, unfocused {:?})", pace.describe(), to.focused_mode, to.unfocused_mode);
    restore(&pace, &mut hidden, &mut settings);
}

fn restore(pace: &FramePace, hidden: &mut WindowHidden, settings: &mut WinitSettings) {
    let to = pace.settings();
    if !hidden.restore_to(&to) {
        *settings = to;
    }
}

#[derive(Resource, Default)]
pub struct PhaseLock {
    sin: f64,
    cos: f64,
    frames: u32,
    moved: bool,
    settle: u32,
    last: Option<Instant>,
    held: bool,
}

impl PhaseLock {
    fn clear_readings(&mut self) {
        (self.sin, self.cos, self.frames) = (0.0, 0.0, 0);
    }
}

const PHASE_FRAMES: u32 = 16;
const PHASE_SPREAD: f64 = 0.1;
const SAME_RATE_NS: u128 = 1_000;

fn one_step_a_frame(period: Duration, step: Duration) -> bool {
    period.as_nanos().abs_diff(step.as_nanos()) <= SAME_RATE_NS
}

fn phase_turns(period: Duration, overstep: Duration) -> f64 {
    let p = period.as_nanos().max(1);
    (overstep.as_nanos() % p) as f64 / p as f64
}

fn moved_wait(wait: Duration, turns: f64) -> Option<Duration> {
    let off = turns - 0.5;
    (off.abs() > 0.25).then(|| wait.mul_f64(1.0 - off))
}

fn waits_for_refresh(mode: PresentMode) -> bool {
    match mode {
        PresentMode::Fifo | PresentMode::FifoRelaxed | PresentMode::AutoVsync => true,
        PresentMode::Mailbox | PresentMode::Immediate | PresentMode::AutoNoVsync => false,
    }
}

fn cap_paces(vsync: bool, wait: Duration, refresh_mhz: Option<u32>) -> bool {
    !vsync
        || refresh_mhz
            .and_then(refresh_period)
            .is_none_or(|refresh| wait.saturating_sub(refresh).saturating_mul(PHASE_FRAMES) >= refresh)
}

pub fn lock_phase(
    pace: Res<FramePace>,
    mut hidden: ResMut<WindowHidden>,
    (fixed, virt, strategy): (Res<Time<Fixed>>, Res<Time<Virtual>>, Res<TimeUpdateStrategy>),
    windows: Query<&Window>,
    mut lock: ResMut<PhaseLock>,
    mut settings: ResMut<WinitSettings>,
) {
    if lock.moved {
        lock.moved = false;
        restore(&pace, &mut hidden, &mut settings);
    }
    let settling = lock.settle > 0;
    if settling {
        lock.settle -= 1;
    }
    let now = Instant::now();
    let gap = lock.last.replace(now).map(|last| now - last);
    let focused = windows.iter().any(|w| w.focused);
    let mode = if focused { settings.focused_mode } else { settings.unfocused_mode };
    let wait = match mode {
        UpdateMode::Reactive { wait, .. } => Some(wait),
        UpdateMode::Continuous => None,
    };
    // PORT(choice): under a cap, the grid is kept half a frame away from the fixed steps' boundaries. Bevy 0.20 times
    // `Time<Real>` by the instant the render world sends after each frame (bevy_render 0.20 `send_time`), so the
    // fixed steps a frame runs depend on when the frame before it finished rendering, which depends on the steps that
    // frame ran: with the boundary inside that spread, the frames at 30 a second fell into running 0 and 2 ride steps
    // by turns for the whole run (alps, 1920 x 1080, Mailbox: 48 % of the updates 8 ms longer or shorter than the one
    // before; the presents' sd 11.2 ms and the frame p99 53.6 ms against 3.6 and 42.5 in a run with one step each).
    // Where a frame is one step long (a cap of 30), a circular mean of the boundary's place in the frame over 16
    // updates that lies within a quarter frame of the updates makes one wait up to half a frame longer or shorter
    // (bevy_winit 0.20 starts its grid anew when the update mode changes), restored at the next update. Measured with
    // it: no cycle in nine 30 s windows (FIFO, Immediate, Mailbox; alps, Mount Eddie, heli: 0–1.1 % of the updates
    // 8 ms longer or shorter than the one before), the presents' sd 3.4–4.1 ms; 14–15 moves a run, 1 inside the
    // windows (FIFO, alps: one frame 41.7 ms long).
    // Not while hidden, paused, at another speed or on a manual clock; after a stall (updates more than 1.25 waits
    // apart) the readings start anew. Not while the display holds the frames: with VSync (the window asks for FIFO,
    // which every surface has, or FIFO relaxed) a frame ends when the render thread has the next swap-chain image
    // (`render::swap_chain`'s acquire after the present, then bevy_render's `send_time`), and with the queue full that
    // image waits for the display's flip, so a moved wait waits for the same refresh or skips one and the boundary
    // stays where the display puts it. A full queue drains by the time a frame leaves the display to spare; the lock
    // reads only where that adds up to a refresh within 16 frames (at a cap of 30: a monitor above 31.875 Hz, so 60 Hz
    // and faster), not at 30, 29.97 or 25 Hz. Measured at 30 Hz with VSync and the refresh rate's cap (a private kwin
    // --virtual, alps, 30 s windows): before, 11–99 moves a run (up to 50 inside the window, up to 100 new grids), and
    // moves that drained the queue left the frames spread as without VSync, frame p99 33.6–43.9 ms, 1 % low 21.8–29.7
    // fps (seven runs); after, no move, every frame held by the display, p99 33.60–33.65 ms, 1 % low 29.5–29.7 (seven
    // runs), as with VSync alone (33.60–35.34, 28.0–29.7). A monitor that reports no rate is taken as one with
    // refreshes to spare, the lock as on the 60 Hz monitors it was measured on. Without VSync (mailbox, immediate,
    // `AutoNoVsync`) the cap ends the frames; a surface with neither mailbox nor immediate configures `AutoNoVsync` as
    // FIFO, and a driver can force VSync, which the main world does not see (Bevy 0.20 keeps the configured mode in
    // the render world's `SurfaceData`, a private field): there the lock reads as before. The steps and the ride's
    // clock are not touched. The console had no cap.
    let vsync = windows.iter().any(|w| waits_for_refresh(w.present_mode));
    let reading = wait.filter(|&w| {
        !settling
            && !hidden.hidden
            && pace.period().is_some()
            && matches!(*strategy, TimeUpdateStrategy::Automatic)
            && !virt.is_paused()
            && (virt.relative_speed_f64() - 1.0).abs() < 1e-9
            && gap.is_some_and(|g| g <= w.mul_f64(1.25))
            && one_step_a_frame(w, fixed.timestep())
    });
    let held = reading.is_some_and(|w| !cap_paces(vsync, w, pace.refresh_mhz));
    if let Some(w) = reading
        && held != lock.held
    {
        lock.held = held;
        let hz = pace
            .refresh_mhz
            .map_or_else(|| "no rate reported".to_string(), |r| format!("{} Hz", ssx_assets::display::hz_text(r)));
        if held {
            info!(
                "shell: the frame grid's phase lock is off: VSync shows each frame at the display's refresh ({hz}), \
                 which leaves a frame of {w:?} no refresh to spare: the display ends the frames"
            );
        } else {
            info!(
                "shell: the frame grid's phase lock is on: the cap ends the frames (VSync {vsync}, {hz}, \
                 a frame of {w:?})"
            );
        }
    }
    let Some(wait) = reading.filter(|_| !held) else {
        lock.clear_readings();
        return;
    };
    let angle = std::f64::consts::TAU * phase_turns(wait, fixed.overstep());
    lock.sin += angle.sin();
    lock.cos += angle.cos();
    lock.frames += 1;
    if lock.frames < PHASE_FRAMES {
        return;
    }
    let (sin, cos, n) = (lock.sin, lock.cos, f64::from(lock.frames));
    lock.clear_readings();
    if sin.hypot(cos) / n < PHASE_SPREAD {
        return;
    }
    let turns = sin.atan2(cos).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
    let Some(moved) = moved_wait(wait, turns) else { return };
    let UpdateMode::Reactive { react_to_device_events, react_to_user_events, react_to_window_events, .. } = mode else {
        return;
    };
    let moved =
        UpdateMode::Reactive { wait: moved, react_to_device_events, react_to_user_events, react_to_window_events };
    if focused {
        settings.focused_mode = moved;
    } else {
        settings.unfocused_mode = moved;
    }
    (lock.moved, lock.settle) = (true, 2);
    debug!("shell: the frame grid moved: the fixed steps' boundary at {turns:.2} of a frame, {wait:?} → {moved:?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fps(n: u32) -> FrameLimit {
        FrameLimit::at(n).expect("a cap")
    }

    #[test]
    fn the_cap_waits_without_waking_on_events_and_off_is_bevys_own() {
        let off = FramePace::default().settings();
        let game = WinitSettings::game();
        assert_eq!((off.focused_mode, off.unfocused_mode), (game.focused_mode, game.unfocused_mode));
        let bench = FramePace { unfocused: Unfocused::Continuous, ..default() }.settings();
        assert_eq!((bench.focused_mode, bench.unfocused_mode), (UpdateMode::Continuous, UpdateMode::Continuous));
        let at = |limit, unfocused| FramePace { limit, unfocused, refresh_mhz: Some(60_000) }.settings();
        let reactive = |ns: u64| UpdateMode::Reactive {
            wait: Duration::from_nanos(ns),
            react_to_device_events: false,
            react_to_user_events: false,
            react_to_window_events: false,
        };
        let s = at(fps(30), Unfocused::Game);
        assert_eq!((s.focused_mode, s.unfocused_mode), (reactive(33_333_333), reactive(33_333_333)));
        let s = at(fps(144), Unfocused::Game);
        assert_eq!((s.focused_mode, s.unfocused_mode), (reactive(6_944_444), reactive(16_666_666)));
        let s = at(fps(144), Unfocused::Continuous);
        assert_eq!(s.unfocused_mode, reactive(6_944_444));
    }

    fn step() -> Duration {
        Time::<Fixed>::from_hz(f64::from(ssx_physics::SIM_HZ)).timestep()
    }

    #[test]
    fn a_frame_is_one_step_long_at_30_only() {
        let period = |l: FrameLimit| l.period(None).expect("a cap");
        assert!(one_step_a_frame(period(fps(30)), step()));
        for l in [fps(60), fps(120), fps(144)] {
            assert!(!one_step_a_frame(period(l), step()), "{l:?}");
        }
        assert!(!one_step_a_frame(UNFOCUSED_WAIT, step()));
        assert!(!one_step_a_frame(Duration::ZERO, step()));
    }

    #[test]
    fn a_moved_wait_puts_the_boundary_half_a_frame_from_the_updates() {
        for l in [fps(30), fps(60), fps(120)] {
            let wait = l.period(None).expect("a cap");
            for i in 0..100 {
                let turns = f64::from(i) / 100.0;
                match moved_wait(wait, turns) {
                    Some(m) => {
                        let after =
                            (turns + (m.as_secs_f64() - wait.as_secs_f64()) / wait.as_secs_f64()).rem_euclid(1.0);
                        assert!((after - 0.5).abs() < 1e-6, "{l:?} {turns}: {after}");
                        assert!(m >= wait.mul_f64(0.5) && m <= wait.mul_f64(1.5), "{l:?} {turns}: {m:?}");
                    }
                    None => assert!((turns - 0.5).abs() <= 0.25, "{l:?} {turns}"),
                }
            }
        }
    }

    fn world(limit: FrameLimit, overstep: Duration) -> World {
        world_at(FramePace { limit, unfocused: Unfocused::Game, refresh_mhz: None }, overstep)
    }

    fn world_at(pace: FramePace, overstep: Duration) -> World {
        world_presenting(pace, overstep, PresentMode::Immediate)
    }

    fn world_presenting(pace: FramePace, overstep: Duration, present_mode: PresentMode) -> World {
        let mut world = World::new();
        let mut fixed = Time::<Fixed>::from_hz(f64::from(ssx_physics::SIM_HZ));
        fixed.accumulate_overstep(overstep);
        world.insert_resource(pace.settings());
        world.insert_resource(pace);
        world.insert_resource(fixed);
        world.insert_resource(Time::<Virtual>::default());
        world.insert_resource(TimeUpdateStrategy::default());
        world.insert_resource(WindowHidden::default());
        world.init_resource::<PhaseLock>();
        world.spawn(Window { focused: true, present_mode, ..default() });
        world
    }

    fn set_overstep(world: &mut World, overstep: Duration) {
        let mut fixed = world.resource_mut::<Time<Fixed>>();
        let now = fixed.overstep();
        fixed.discard_overstep(now);
        fixed.accumulate_overstep(overstep);
    }

    fn modes(world: &World) -> (UpdateMode, UpdateMode) {
        let s = world.resource::<WinitSettings>();
        (s.focused_mode, s.unfocused_mode)
    }

    fn focused_wait(world: &World) -> Duration {
        match world.resource::<WinitSettings>().focused_mode {
            UpdateMode::Reactive { wait, .. } => wait,
            UpdateMode::Continuous => Duration::ZERO,
        }
    }

    fn run(world: &mut World, updates: u32) {
        use bevy::ecs::system::RunSystemOnce;
        for _ in 0..updates {
            world.run_system_once(lock_phase).expect("the lock runs");
        }
    }

    #[test]
    fn a_boundary_at_the_updates_moves_the_grid_once_and_the_wait_is_restored() {
        let wait = fps(30).period(None).expect("a cap");
        let mut w = world(fps(30), Duration::from_millis(1));
        run(&mut w, PHASE_FRAMES);
        assert_eq!(focused_wait(&w), wait);
        run(&mut w, 1);
        let moved = focused_wait(&w);
        let expected = wait.mul_f64(1.5) - Duration::from_millis(1);
        assert!(moved.abs_diff(expected) < Duration::from_micros(1), "{moved:?} against {expected:?}");
        run(&mut w, 1);
        assert_eq!(focused_wait(&w), wait);
        let pace = w.resource::<FramePace>().settings();
        assert_eq!(modes(&w), (pace.focused_mode, pace.unfocused_mode));
        set_overstep(&mut w, wait / 2);
        run(&mut w, 3 * PHASE_FRAMES);
        assert_eq!(focused_wait(&w), wait);
    }

    #[test]
    fn frames_on_both_sides_of_the_boundary_read_as_at_it() {
        let wait = fps(30).period(None).expect("a cap");
        let mut w = world(fps(30), Duration::ZERO);
        run(&mut w, 1);
        for i in 0..PHASE_FRAMES {
            let off = if i % 2 == 0 { Duration::from_millis(2) } else { wait - Duration::from_millis(2) };
            set_overstep(&mut w, off);
            run(&mut w, 1);
        }
        let moved = focused_wait(&w);
        assert!(moved > wait.mul_f64(1.4) || moved < wait.mul_f64(0.6), "{moved:?}");
    }

    #[test]
    fn no_move_while_hidden_paused_uncapped_or_above_30() {
        let check = |mut w: World| {
            let before = modes(&w);
            run(&mut w, 4 * PHASE_FRAMES);
            assert_eq!(modes(&w), before);
        };
        let at = Duration::from_millis(1);
        let mut hidden = world(fps(30), at);
        hidden.resource_mut::<WindowHidden>().hidden = true;
        check(hidden);
        let mut paused = world(fps(30), at);
        paused.resource_mut::<Time<Virtual>>().pause();
        check(paused);
        let mut manual = world(fps(30), at);
        manual.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(33)));
        check(manual);
        check(world(FrameLimit::Off, at));
        for l in [fps(60), fps(120), fps(144)] {
            check(world(l, at));
        }
    }

    #[test]
    fn the_refresh_rate_cap_follows_the_reported_rate() {
        let pace = |mhz| FramePace { limit: FrameLimit::RefreshRate, unfocused: Unfocused::Game, refresh_mhz: mhz };
        let focused = |p: FramePace| p.settings().focused_mode;
        let reactive = |ns: u64| UpdateMode::Reactive {
            wait: Duration::from_nanos(ns),
            react_to_device_events: false,
            react_to_user_events: false,
            react_to_window_events: false,
        };
        assert_eq!(focused(pace(Some(59_940))), reactive(16_683_350));
        assert_eq!(focused(pace(Some(180_000))), reactive(5_555_556));
        assert_eq!(pace(Some(180_000)).settings().unfocused_mode, reactive(16_666_666));
        let none = pace(None).settings();
        let game = WinitSettings::game();
        assert_eq!((none.focused_mode, none.unfocused_mode), (game.focused_mode, game.unfocused_mode));
        assert_eq!(pace(None).describe(), "the refresh rate (none reported: no cap)");
        assert_eq!(pace(Some(59_940)).describe(), "the refresh rate, 59.94 Hz (16683350 ns a frame)");
        let typed = FramePace { limit: fps(165), unfocused: Unfocused::Game, refresh_mhz: Some(59_940) };
        assert_eq!(focused(typed), reactive(6_060_606));
    }

    #[test]
    fn a_30_hz_refresh_rate_locks_the_phase_as_a_cap_of_30() {
        let at = |mhz| FramePace { limit: FrameLimit::RefreshRate, unfocused: Unfocused::Game, refresh_mhz: mhz };
        let wait = at(Some(30_000)).period().expect("a cap");
        assert!(one_step_a_frame(wait, step()));
        let mut w = world_at(at(Some(30_000)), Duration::from_millis(1));
        run(&mut w, PHASE_FRAMES + 1);
        let moved = focused_wait(&w);
        assert!(moved.abs_diff(wait.mul_f64(1.5) - Duration::from_millis(1)) < Duration::from_micros(1), "{moved:?}");
        for mhz in [Some(59_940), Some(29_970), None] {
            let mut w = world_at(at(mhz), Duration::from_millis(1));
            let before = modes(&w);
            run(&mut w, 4 * PHASE_FRAMES);
            assert_eq!(modes(&w), before, "{mhz:?}");
        }
    }

    #[test]
    fn a_new_refresh_rate_changes_the_modes_of_the_refresh_rate_cap_only() {
        use bevy::ecs::system::RunSystemOnce;
        for (limit, moves) in [(FrameLimit::RefreshRate, true), (fps(60), false), (FrameLimit::Off, false)] {
            let mut w =
                world_at(FramePace { limit, unfocused: Unfocused::Game, refresh_mhz: Some(60_000) }, Duration::ZERO);
            w.run_system_once(apply_pace).expect("the pace applies");
            let before = modes(&w);
            w.resource_mut::<FramePace>().refresh_mhz = Some(143_860);
            w.run_system_once(apply_pace).expect("the pace applies");
            assert_eq!(modes(&w) != before, moves, "{limit:?}");
        }
    }

    #[test]
    fn vsync_is_fifo_fifo_relaxed_and_auto_vsync() {
        use PresentMode::*;
        for (mode, vsync) in [
            (Fifo, true),
            (FifoRelaxed, true),
            (AutoVsync, true),
            (Mailbox, false),
            (Immediate, false),
            (AutoNoVsync, false),
        ] {
            assert_eq!(waits_for_refresh(mode), vsync, "{mode:?}");
        }
    }

    #[test]
    fn the_cap_paces_without_vsync_and_with_vsync_where_the_display_has_refreshes_to_spare() {
        let wait = fps(30).period(None).expect("a cap");
        for mhz in [None, Some(25_000), Some(29_970), Some(30_000), Some(60_000), Some(144_000)] {
            assert!(cap_paces(false, wait, mhz), "{mhz:?}");
        }
        for mhz in [10_000, 24_000, 25_000, 29_970, 30_000, 31_000, 31_875] {
            assert!(!cap_paces(true, wait, Some(mhz)), "{mhz}");
        }
        let faster =
            [31_876, 32_000, 48_000, 50_000, 59_940, 60_000, 90_000, 119_880, 120_000, 143_856, 144_000, 1_000_000];
        for mhz in faster {
            assert!(cap_paces(true, wait, Some(mhz)), "{mhz}");
        }
        assert!(cap_paces(true, wait, None));
        assert!(cap_paces(true, wait, Some(5_000)));
    }

    #[test]
    fn vsync_at_30_hz_keeps_the_grid() {
        let at = FramePace { limit: FrameLimit::RefreshRate, unfocused: Unfocused::Game, refresh_mhz: Some(30_000) };
        let wait = at.period().expect("a cap");
        for mode in [
            PresentMode::Fifo,
            PresentMode::FifoRelaxed,
            PresentMode::AutoVsync,
            PresentMode::Mailbox,
            PresentMode::Immediate,
            PresentMode::AutoNoVsync,
        ] {
            let held = waits_for_refresh(mode);
            let mut w = world_presenting(at, Duration::from_millis(1), mode);
            let before = modes(&w);
            run(&mut w, PHASE_FRAMES + 1);
            assert_eq!(focused_wait(&w) == wait, held, "{mode:?}");
            if held {
                run(&mut w, 4 * PHASE_FRAMES);
                assert_eq!(modes(&w), before, "{mode:?}");
            }
            assert_eq!(w.resource::<PhaseLock>().held, held, "{mode:?}");
        }
    }

    #[test]
    fn a_cap_of_30_under_vsync_locks_on_a_faster_monitor_only() {
        let wait = fps(30).period(None).expect("a cap");
        let at = |mhz| FramePace { limit: fps(30), unfocused: Unfocused::Game, refresh_mhz: Some(mhz) };
        let mut w = world_presenting(at(29_970), Duration::from_millis(1), PresentMode::Fifo);
        run(&mut w, 4 * PHASE_FRAMES);
        assert_eq!(focused_wait(&w), wait);
        assert!(w.resource::<PhaseLock>().held);
        w.resource_mut::<FramePace>().refresh_mhz = Some(60_000);
        run(&mut w, PHASE_FRAMES);
        assert!(!w.resource::<PhaseLock>().held);
        let moved = focused_wait(&w);
        assert!(moved.abs_diff(wait.mul_f64(1.5) - Duration::from_millis(1)) < Duration::from_micros(1), "{moved:?}");
        run(&mut w, 1);
        assert_eq!(focused_wait(&w), wait);
        w.resource_mut::<FramePace>().refresh_mhz = Some(29_970);
        run(&mut w, 2);
        let before = modes(&w);
        run(&mut w, 4 * PHASE_FRAMES);
        assert_eq!(modes(&w), before);
        assert!(w.resource::<PhaseLock>().held);
    }
}
