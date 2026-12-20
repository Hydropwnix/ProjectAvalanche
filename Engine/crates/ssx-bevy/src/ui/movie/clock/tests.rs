use super::*;

const RATE: f64 = 48_000.0;
const PICTURE: f64 = 1.0 / 60.0;

struct Run {
    frames: Vec<(f64, f64)>,
}

impl Run {
    fn new(seconds: f64, fps: f64, jitter: f64, pull: f64, voice_start: f64, speed: f64) -> Self {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let mut frames = Vec::new();
        let n = (seconds * fps) as usize;
        for i in 1..=n {
            let at = i as f64 / fps + jitter * rand();
            let since = (at - voice_start) * speed;
            let taken = ((since * RATE / pull).floor() + 1.0) * pull;
            frames.push((at, if since < 0.0 { f64::NAN } else { taken / RATE }));
        }
        Run { frames }
    }

    fn times(&self, mut clock: impl FnMut(f64, f64) -> f64) -> Vec<f64> {
        let mut last = 0.0;
        self.frames
            .iter()
            .map(|&(at, voice)| {
                let dt = at - last;
                last = at;
                if voice.is_nan() { 0.0 } else { clock(dt, voice.min(at)) }
            })
            .collect()
    }
}

fn passes(times: &[f64], from: usize) -> u64 {
    let due = |t: f64| (t / PICTURE).floor() as i64;
    times.windows(2).skip(from).map(|w| (due(w[1]) - due(w[0]) - 1).max(0) as u64).sum()
}

#[test]
fn a_voice_in_bursts_passes_no_picture_over() {
    for (pull, start) in [(2048.0, 0.05), (2048.0, 0.071), (512.0, 0.03), (480.0, 0.02), (1024.0, 0.09)] {
        let run = Run::new(10.0, 60.0, 0.0005, pull, start, 1.0);
        let raw = run.times(|_, v| v);
        let mut c = VoiceClock::default();
        let mut cadence = Cadence::default();
        let mut picked = Vec::new();
        let smooth = run.times(|dt, v| {
            let t = c.step(dt, v);
            picked.push(cadence.pick(t, c.period(), Some(PICTURE)));
            t
        });
        let burst = pull / RATE;
        if burst > PICTURE {
            assert!(passes(&raw, 0) > 50, "pull {pull}: the voice's own time passes {} over", passes(&raw, 0));
        }
        assert!(passes(&picked, 0) <= 1, "pull {pull} start {start}: {}", passes(&picked, 0));
        assert_eq!(passes(&picked, 180), 0, "pull {pull} start {start}");
        assert!(cadence.max_abs <= (STEP_SLACK + 0.1) * PICTURE, "pull {pull}: {}", cadence.max_abs);
        for (i, (&(at, voice), t)) in run.frames.iter().zip(&smooth).enumerate().skip(60) {
            assert!((t - voice.min(at)).abs() <= burst / 2.0 + 0.004, "pull {pull}, frame {i}: {t:.4} {voice:.4}");
        }
        assert!(c.sync.max_abs <= burst + 0.01, "pull {pull}: {:?}", c.sync);
        assert_eq!(c.sync.resyncs, 0);
    }
}

#[test]
fn the_clock_moves_by_the_steady_period() {
    let run = Run::new(3.0, 60.0, 0.0008, 2048.0, 0.04, 1.0);
    let mut c = VoiceClock::default();
    let t = run.times(|dt, v| c.step(dt, v));
    for w in t.windows(2).skip(90) {
        let step = w[1] - w[0];
        assert!((step - PICTURE).abs() < PICTURE * SLEW_MAX + 0.0003, "a step of {step:.5} s");
    }
}

#[test]
fn a_drifting_voice_is_followed() {
    let run = Run::new(20.0, 60.0, 0.0005, 2048.0, 0.05, 1.002);
    let mut c = VoiceClock::default();
    let t = run.times(|dt, v| c.step(dt, v));
    let (at, voice) = *run.frames.last().expect("frames");
    assert!((t.last().expect("times") - voice.min(at)).abs() < 0.045, "{:?}", c.sync);
    assert_eq!(c.sync.resyncs, 0);
}

#[test]
fn a_held_voice_is_waited_for_and_one_ahead_jumped_to() {
    let mut c = VoiceClock::default();
    let mut voice = 0.0;
    let mut t = 0.0;
    let mut most = 0.0f64;
    for i in 0..300 {
        if !(60..120).contains(&i) {
            voice += PICTURE;
        }
        t = c.step(PICTURE, voice);
        most = most.max(t);
        assert!((t - voice).abs() <= RESYNC_S + PICTURE, "frame {i}: clock {t:.3}, voice {voice:.3}");
        if (110..120).contains(&i) {
            assert!(t <= most, "frame {i}: the held clock moved on");
        }
    }
    assert_eq!(c.sync.resyncs, 1);
    assert!((t - voice).abs() < 0.01, "clock {t:.3}, voice {voice:.3}");
    let before = t;
    t = c.step(PICTURE, voice + 0.5);
    assert!((t - (voice + 0.5)).abs() < 1e-9, "{before:.3} → {t:.3}");
    assert_eq!(c.sync.resyncs, 2);
}

#[test]
fn a_long_frame_counts_in_full() {
    let mut c = VoiceClock::default();
    let mut voice = 0.0;
    for _ in 0..60 {
        voice += PICTURE;
        c.step(PICTURE, voice);
    }
    let before = c.step(PICTURE, voice + PICTURE);
    let after = c.step(0.1, voice + PICTURE + 0.1);
    assert!((after - before - 0.1).abs() < 0.006, "{before:.4} → {after:.4}");
    assert_eq!(c.step(0.0, voice + PICTURE + 0.1), after);
    assert_eq!(c.step(f64::NAN, voice + PICTURE + 0.1), after);
}

#[test]
fn after_the_voice_the_clock_runs_on() {
    let mut c = VoiceClock::default();
    let mut t = 0.0;
    for i in 1..=30 {
        t = c.step(PICTURE, i as f64 * PICTURE);
    }
    let next = c.run(PICTURE);
    assert!((next - t - PICTURE).abs() < 1e-9);
    assert_eq!(VoiceClock::default().run(PICTURE), PICTURE);
}

fn chosen(frames: usize, period: f64, picture: f64, phase: f64, cadence: bool) -> (Vec<i64>, f64, u64, u64) {
    let mut c = VoiceClock::default();
    let mut k = Cadence::default();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut out = Vec::new();
    let mut last = 0.0;
    for i in 1..=frames {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let at = i as f64 * period + 0.0005 * ((seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0);
        let t = c.run(at - last) + if i == 1 { phase } else { 0.0 };
        if i == 1 {
            c = VoiceClock { t: Some(t), ..c };
        }
        last = at;
        let pick = if cadence { k.pick(t, c.period(), Some(picture)) } else { at + phase };
        out.push((pick / picture).floor() as i64);
    }
    (out, k.max_abs, k.on, k.back)
}

fn passed_and_repeated(shown: &[i64], from: usize) -> (i64, i64) {
    let steps: Vec<i64> = shown.windows(2).skip(from).map(|w| w[1] - w[0]).collect();
    (steps.iter().map(|d| (d - 1).max(0)).sum(), steps.iter().filter(|&&d| d == 0).count() as i64)
}

#[test]
fn frames_in_step_fall_midway() {
    let (plain, ..) = chosen(600, PICTURE, PICTURE, 0.0002, false);
    let (stepped, most, on, back) = chosen(600, PICTURE, PICTURE, 0.0002, true);
    assert!(passed_and_repeated(&plain, 60).0 > 10, "{:?}", passed_and_repeated(&plain, 60));
    assert_eq!(passed_and_repeated(&stepped, 1), (0, 0));
    assert!(most <= 0.5 * PICTURE + 1e-9 && on == 0 && back == 0, "offset {most}, {on} on, {back} back");
}

#[test]
fn half_rate_pictures_take_two_frames_each() {
    let (shown, ..) = chosen(600, PICTURE, 2.0 * PICTURE, 0.0002, true);
    let mut runs = Vec::new();
    let mut n = 1;
    for w in shown.windows(2) {
        if w[1] == w[0] {
            n += 1;
        } else {
            runs.push(n);
            n = 1;
        }
    }
    assert!(runs.iter().skip(1).all(|&r| r == 2), "{runs:?}");
}

#[test]
fn a_slower_display_passes_a_picture_now_and_then() {
    let (shown, most, on, back) = chosen(3000, 1.001 / 60.0, PICTURE, 0.008, true);
    let (passed, repeated) = passed_and_repeated(&shown, 1);
    assert!((2..=3).contains(&passed) && repeated == 0, "{passed} passed, {repeated} repeated");
    assert_eq!((on, back), (passed as u64, 0));
    assert!(most <= (STEP_SLACK + 0.1) * PICTURE, "offset {most}");
}

#[test]
fn out_of_step_frames_keep_the_clock() {
    let (_, most, ..) = chosen(600, 1.0 / 144.0, PICTURE, 0.0002, true);
    assert_eq!(most, 0.0);
}

#[test]
fn a_long_frame_moves_the_pictures_on_by_its_length() {
    let mut k = Cadence::default();
    let mut t = 0.1;
    let mut picks = Vec::new();
    for dt in [PICTURE; 10].into_iter().chain([3.0 * PICTURE]).chain([PICTURE; 10]) {
        t += dt;
        picks.push(k.pick(t, Some(PICTURE), Some(PICTURE)));
    }
    for (i, &q) in picks.iter().enumerate() {
        let place = (q / PICTURE).rem_euclid(1.0);
        assert!((place - 0.5).abs() < 1e-6, "frame {i}: place {place}");
    }
    let moves: Vec<i64> = picks.windows(2).map(|w| ((w[1] - w[0]) / PICTURE).round() as i64).collect();
    assert_eq!(moves.iter().filter(|&&m| m != 1).count(), 1, "{moves:?}");
    assert_eq!(moves.iter().sum::<i64>(), 22, "{moves:?}");
    assert_eq!((k.on, k.back), (2, 0));
}

#[test]
fn a_late_frame_and_an_early_one_show_a_picture_each() {
    for phase in 0..20 {
        let mut k = Cadence::default();
        let mut t = 1.0 + f64::from(phase) / 20.0 * PICTURE;
        let mut picks = vec![k.pick(t, Some(PICTURE), Some(PICTURE))];
        for dt in [PICTURE; 30].into_iter().chain([0.0242, 0.0090]).chain([PICTURE; 30]) {
            t += dt;
            picks.push(k.pick(t, Some(PICTURE), Some(PICTURE)));
        }
        let moves: Vec<i64> = picks.windows(2).map(|w| ((w[1] - w[0]) / PICTURE).round() as i64).collect();
        assert!(moves.iter().all(|&m| m == 1), "phase {phase}: {moves:?}");
    }
}

#[test]
fn unsteady_first_frames_do_not_set_the_period() {
    let mut c = VoiceClock::default();
    for dt in [0.0083, 0.0273, 0.0178, 0.0075, 0.0059, 0.0179] {
        c.run(dt);
    }
    for _ in 0..8 {
        c.run(PICTURE);
    }
    let p = c.period().unwrap();
    assert!((p - PICTURE).abs() < 0.1 * PICTURE, "period {p} after 8 frames");
    for _ in 0..52 {
        c.run(PICTURE);
    }
    let p = c.period().unwrap();
    assert!((p - PICTURE).abs() < 1e-4, "period {p} after 60 frames");
    let before = c.run(0.0);
    let moved = c.run(PICTURE + 0.0008) - before;
    let p = c.period().unwrap();
    assert!((moved - p).abs() < 1e-12 && (p - PICTURE).abs() < 1e-4, "a jittered frame moves by the period");
}
