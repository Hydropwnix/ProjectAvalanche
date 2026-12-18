use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::prelude::{Fixed, Time};

use super::{Clock, Recording, frame_duration, sidecar_of};

fn steps_per_frame(frame: Duration, frames: u32) -> Vec<u32> {
    let step = Time::<Fixed>::from_hz(f64::from(ssx_physics::SIM_HZ)).timestep();
    let mut acc = Duration::ZERO;
    (0..frames)
        .map(|_| {
            acc += frame;
            let mut n = 0;
            while acc >= step {
                acc -= step;
                n += 1;
            }
            n
        })
        .collect()
}

#[test]
fn the_fixed_clock_runs_a_whole_step_every_second_frame() {
    let at60 = steps_per_frame(frame_duration(60), 216_000);
    assert!(at60.iter().enumerate().all(|(i, &n)| n == u32::from(i % 2 == 1)), "60 fps");
    let at30 = steps_per_frame(frame_duration(30), 108_000);
    assert!(at30.iter().all(|&n| n == 1), "30 fps");
    assert_eq!(frame_duration(60), Duration::from_nanos(16_666_667));
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ssx-record-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_options_are_read_strictly() {
    let dir = temp_dir("options");
    let video = dir.join("take.mkv");
    let r = Recording::from_options(Some(video.clone()), 60, 12, 30.0, Clock::Real, None).unwrap().unwrap();
    assert_eq!(r.map, dir.join("take.mkv.frames.tsv"));
    assert_eq!(r.video.as_ref().map(|v| (v.fps, v.crf, v.from_s, v.clock)), Some((60, 12, 30.0, Clock::Real)));
    assert_eq!(Recording::from_options(None, 60, 12, 0.0, Clock::Fixed, None), Ok(None), "nothing asked");
    let map_only =
        Recording::from_options(None, 60, 12, 0.0, Clock::Fixed, Some(dir.join("sound.tsv"))).unwrap().unwrap();
    assert!(map_only.video.is_none());
    assert!(!r.fixed_clock() && !map_only.fixed_clock());
    let fixed = Recording::from_options(Some(dir.join("fixed.mkv")), 30, 12, 0.0, Clock::Fixed, None).unwrap().unwrap();
    assert!(fixed.fixed_clock());

    let refused = |v: Option<PathBuf>, fps, crf, from: f64, map: Option<PathBuf>| {
        Recording::from_options(v, fps, crf, from, Clock::Fixed, map).unwrap_err()
    };
    assert!(refused(Some(video.clone()), 45, 12, 0.0, None).starts_with("--record-fps 45"));
    assert!(refused(Some(video.clone()), 60, 52, 0.0, None).starts_with("--record-crf 52"));
    for from in [f64::NAN, -1.0, f64::INFINITY, 86_401.0] {
        assert!(refused(Some(video.clone()), 60, 12, from, None).starts_with("--record-from"), "{from}");
    }
    assert!(refused(Some(video.clone()), 60, 12, 0.0, Some(video.clone())).contains("the video's own file"));
    assert!(refused(Some(dir.join("none/take.mkv")), 60, 12, 0.0, None).contains("no folder"));
    std::fs::write(&video, b"x").unwrap();
    assert!(refused(Some(video.clone()), 60, 12, 0.0, None).contains("exists"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_sidecar_sits_beside_the_video() {
    assert_eq!(sidecar_of(Path::new("/r/a.mkv")), PathBuf::from("/r/a.mkv.frames.tsv"));
}
