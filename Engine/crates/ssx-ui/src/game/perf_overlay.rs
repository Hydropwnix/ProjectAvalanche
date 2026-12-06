use std::fmt::Write as _;

use ssx_assets::port_options::{FrameLimit, PerfOverlay};

use crate::game::fe::ava::port_settings::frame_limit_label;
use crate::game::loc::Localization;

pub const CAPACITY: usize = 10_000;
pub const SHORT_MS: f32 = 1_000.0;
pub const LONG_MS: f32 = 10_000.0;
pub const MAX_LINE: usize = 96;

pub struct FrameRing {
    times: Box<[f32]>,
    head: usize,
    len: usize,
    scratch: Vec<f32>,
}

impl Default for FrameRing {
    fn default() -> Self {
        FrameRing {
            times: vec![0.0; CAPACITY].into_boxed_slice(),
            head: 0,
            len: 0,
            scratch: Vec::with_capacity(CAPACITY),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameStats {
    pub fps: f32,
    pub mean_ms: f32,
    pub low_fps: f32,
    pub worst_ms: f32,
    pub frames: u32,
    pub span_ms: f32,
}

impl FrameRing {
    pub fn clear(&mut self) {
        (self.head, self.len) = (0, 0);
    }

    pub fn push(&mut self, ms: f32) {
        if !(ms.is_finite() && ms > 0.0) {
            return;
        }
        self.times[self.head] = ms;
        self.head = (self.head + 1) % CAPACITY;
        self.len = (self.len + 1).min(CAPACITY);
    }

    fn newest_first(&self) -> impl Iterator<Item = f32> + '_ {
        (1..=self.len).map(move |back| self.times[(self.head + CAPACITY - back) % CAPACITY])
    }

    pub fn stats(&mut self) -> Option<FrameStats> {
        if self.len == 0 {
            return None;
        }
        let (mut n, mut sum) = (0u32, 0.0f32);
        for t in self.newest_first() {
            n += 1;
            sum += t;
            if sum >= SHORT_MS {
                break;
            }
        }
        let mean_ms = sum / n as f32;
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        let mut span = 0.0f32;
        for t in self.newest_first() {
            scratch.push(t);
            span += t;
            if span >= LONG_MS {
                break;
            }
        }
        let k = scratch.len().div_ceil(100).max(1);
        scratch.select_nth_unstable_by(k - 1, |a, b| b.total_cmp(a));
        let low_ms = scratch[..k].iter().sum::<f32>() / k as f32;
        let worst_ms = scratch[..k].iter().copied().fold(0.0, f32::max);
        let frames = scratch.len() as u32;
        self.scratch = scratch;
        Some(FrameStats { fps: 1000.0 / mean_ms, mean_ms, low_fps: 1000.0 / low_ms, worst_ms, frames, span_ms: span })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GpuTime {
    Unavailable,
    Waiting,
    Ms(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuUse {
    pub threads_busy: f32,
    pub threads: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readings {
    pub frames: Option<FrameStats>,
    pub gpu: GpuTime,
    pub cpu: Option<CpuUse>,
    pub memory: Option<u64>,
    pub limit: FrameLimit,
    pub refresh_mhz: Option<u32>,
    pub vsync: bool,
}

pub fn text(level: PerfOverlay, r: &Readings, loc: &mut Localization, out: &mut String) {
    out.clear();
    if level == PerfOverlay::Off {
        return;
    }
    let dash = "–";
    let (fps, ms) = match r.frames {
        Some(f) => (loc.int(f.fps.round() as i64), loc.number(f64::from(f.mean_ms), 1)),
        None => (dash.to_string(), dash.to_string()),
    };
    if level == PerfOverlay::Fps {
        line(out, &loc.format("TXT_AVA_PERF_FPS", &[&fps]));
        return;
    }
    line(out, &loc.format("TXT_AVA_PERF_FPS_MS", &[&fps, &ms]));
    if level == PerfOverlay::FrameTime {
        return;
    }
    let (low, worst) = match r.frames {
        Some(f) => (loc.int(f.low_fps.round() as i64), loc.number(f64::from(f.worst_ms), 1)),
        None => (dash.to_string(), dash.to_string()),
    };
    line(out, &loc.format("TXT_AVA_PERF_LOW", &[&loc.percent(1), &low, &worst]));
    let gpu = match r.gpu {
        GpuTime::Unavailable => loc.text("TXT_AVA_PERF_GPU_NONE"),
        GpuTime::Waiting => loc.format("TXT_AVA_PERF_GPU", &[dash]),
        GpuTime::Ms(ms) => loc.format("TXT_AVA_PERF_GPU", &[&loc.number(f64::from(ms), 1)]),
    };
    line(out, &gpu);
    let cpu = match r.cpu {
        Some(c) => {
            let share = (100.0 * c.threads_busy / c.threads.max(1) as f32).round() as i64;
            let busy = loc.number(f64::from(c.threads_busy), 1);
            loc.format("TXT_AVA_PERF_CPU", &[&loc.percent(share), &busy, &loc.int(i64::from(c.threads))])
        }
        None => loc.text("TXT_AVA_PERF_CPU_NONE"),
    };
    line(out, &cpu);
    let memory = match r.memory {
        Some(bytes) => loc.format("TXT_AVA_PERF_MEMORY", &[&loc.int((bytes >> 20) as i64)]),
        None => loc.text("TXT_AVA_PERF_MEMORY_NONE"),
    };
    line(out, &memory);
    let limit = frame_limit_label(r.limit, r.refresh_mhz, loc);
    let vsync = loc.text(if r.vsync { "TXT_ON" } else { "TXT_OFF" });
    line(out, &loc.format("TXT_AVA_PERF_LIMIT", &[&limit, &vsync]));
}

fn line(out: &mut String, text: &str) {
    if !out.is_empty() {
        out.push('\n');
    }
    for c in text.chars().filter(|c| !c.is_control()).take(MAX_LINE) {
        let _ = out.write_char(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::loc::Language;

    fn loc(language: Language) -> Localization {
        let mut loc = Localization::empty(language);
        let strings: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(include_str!("../../../../assets/fe/strings/eng_us.json")).unwrap();
        for (k, v) in
            strings.iter().filter(|(k, _)| k.starts_with("TXT_AVA_PERF_") || k.starts_with("TXT_AVA_OPT_FRAME"))
        {
            loc.add_port_string(k, v.as_str().unwrap()).unwrap();
        }
        for (k, v) in [("TXT_ON", "On"), ("TXT_OFF", "Off")] {
            loc.add_port_string(k, v).unwrap();
        }
        loc
    }

    #[test]
    fn the_rings_statistics() {
        let mut ring = FrameRing::default();
        assert_eq!(ring.stats(), None);
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            ring.push(bad);
        }
        assert_eq!(ring.stats(), None);
        for i in 0..500 {
            ring.push(if i % 100 == 10 { 50.0 } else { 1000.0 / 60.0 });
        }
        let s = ring.stats().unwrap();
        assert_eq!(s.frames, 500);
        assert!((s.fps - 60.0).abs() < 0.1 && (s.mean_ms - 16.667).abs() < 0.01, "{s:?}");
        assert!((s.low_fps - 20.0).abs() < 1e-3 && s.worst_ms == 50.0, "{s:?}");
        let mut ring = FrameRing::default();
        ring.push(500.0);
        for _ in 0..1000 {
            ring.push(10.0);
        }
        let s = ring.stats().unwrap();
        assert!(s.worst_ms == 10.0 && s.frames == 1000 && s.span_ms == 10_000.0, "{s:?}");
        for _ in 0..CAPACITY + 5 {
            ring.push(1.0);
        }
        let s = ring.stats().unwrap();
        assert!(s.frames as usize == CAPACITY && s.worst_ms == 1.0 && (s.fps - 1000.0).abs() < 0.5, "{s:?}");
        ring.clear();
        assert_eq!(ring.stats(), None);
    }

    fn readings() -> Readings {
        Readings {
            frames: Some(FrameStats {
                fps: 143.7,
                mean_ms: 6.96,
                low_fps: 98.2,
                worst_ms: 14.27,
                frames: 1437,
                span_ms: 10_000.0,
            }),
            gpu: GpuTime::Ms(4.04),
            cpu: Some(CpuUse { threads_busy: 2.34, threads: 16 }),
            memory: Some(1_976 << 20),
            limit: FrameLimit::RefreshRate,
            refresh_mhz: Some(143_856),
            vsync: false,
        }
    }

    #[test]
    fn the_levels_lines() {
        let mut loc = loc(Language::English);
        let mut out = String::new();
        let r = readings();
        text(PerfOverlay::Off, &r, &mut loc, &mut out);
        assert_eq!(out, "");
        text(PerfOverlay::Fps, &r, &mut loc, &mut out);
        assert_eq!(out, "144 FPS");
        text(PerfOverlay::FrameTime, &r, &mut loc, &mut out);
        assert_eq!(out, "144 FPS · 7.0 ms");
        text(PerfOverlay::Detailed, &r, &mut loc, &mut out);
        assert_eq!(
            out,
            "144 FPS · 7.0 ms\n1% low 98 FPS · worst 14.3 ms\nGPU 4.0 ms\nCPU 15% (2.3 of 16 threads)\n\
             Memory 1,976 MB\nFrame limit Refresh Rate (143.856 Hz) · VSync Off"
        );
        let none =
            Readings { frames: None, gpu: GpuTime::Unavailable, cpu: None, memory: None, refresh_mhz: None, ..r };
        text(PerfOverlay::Detailed, &none, &mut loc, &mut out);
        assert_eq!(
            out,
            "– FPS · – ms\n1% low – FPS · worst – ms\nGPU: not available (no timestamp queries on this adapter)\n\
             CPU: not available on this system\nMemory: not available on this system\n\
             Frame limit Refresh Rate (Not Reported) · VSync Off"
        );
        text(PerfOverlay::Detailed, &Readings { gpu: GpuTime::Waiting, ..r }, &mut loc, &mut out);
        assert!(out.contains("\nGPU – ms\n"), "{out}");
    }

    #[test]
    fn the_numbers_follow_the_language_and_lines_are_bounded() {
        let mut loc = loc(Language::German);
        let mut out = String::new();
        text(PerfOverlay::FrameTime, &readings(), &mut loc, &mut out);
        assert_eq!(out, "144 FPS · 7,0 ms");
        let mut hostile = Localization::empty(Language::English);
        hostile.add_port_string("TXT_AVA_PERF_FPS", &format!("%1s\u{1b}[2J\n{}", "x".repeat(500))).unwrap();
        text(PerfOverlay::Fps, &readings(), &mut hostile, &mut out);
        assert!(!out.chars().any(char::is_control) && out.chars().count() == MAX_LINE, "{out:?}");
    }
}
