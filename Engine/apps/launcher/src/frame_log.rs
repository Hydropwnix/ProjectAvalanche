// PORT(choice): a test option of the launcher, as --layout-dump and --screenshot; the frame's CPU time is eframe's own
// measure. The console had no launcher.

use std::fs::File;
use std::io::{LineWriter, Write};
use std::path::Path;
use std::time::Instant;

pub const MAX_LINES: u64 = 1_000_000;

pub struct FrameLog {
    out: LineWriter<File>,
    start: Instant,
    lines: u64,
}

impl FrameLog {
    pub fn create(path: &Path) -> std::io::Result<Self> {
        let mut out = LineWriter::new(File::create(path)?);
        writeln!(out, "# ms cpu_ms frame")?;
        Ok(Self { out, start: Instant::now(), lines: 0 })
    }

    pub fn frame(&mut self, frame: u64, cpu: Option<f32>) {
        if self.lines >= MAX_LINES {
            return;
        }
        self.lines += 1;
        let ms = self.start.elapsed().as_secs_f64() * 1000.0;
        let cpu = cpu.map_or_else(|| "-".to_owned(), |s| format!("{:.3}", f64::from(s) * 1000.0));
        if let Err(e) = writeln!(self.out, "{ms:.3} {cpu} {frame}") {
            ssx_core::eprintln!("error: --frame-log: {e}");
            self.lines = MAX_LINES;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_one_line_and_the_lines_end() {
        let dir = std::env::temp_dir().join(format!("pa-frame-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("frames.txt");
        let mut log = FrameLog::create(&path).unwrap();
        log.frame(1, None);
        log.frame(2, Some(0.0025));
        log.lines = MAX_LINES;
        log.frame(3, Some(0.001));
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(lines[1].ends_with(" - 1") && lines[2].ends_with(" 2.500 2"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
