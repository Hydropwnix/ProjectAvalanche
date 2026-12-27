use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub const COLUMNS: &str = "video_frame\trepeated\tapp_frame\tclock_s\twall_ms\tride\tstep\taudio_pulled\taudio_queued";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub video_frame: Option<u64>,
    pub repeated: bool,
    pub app_frame: u64,
    pub clock_s: f64,
    pub wall_ms: f64,
    pub ride: u32,
    pub step: Option<u64>,
    pub audio_pulled: u64,
    pub audio_queued: u64,
}

impl Row {
    pub fn line(&self) -> String {
        let video = self.video_frame.map_or_else(|| "-".to_string(), |v| v.to_string());
        let step = self.step.map_or_else(|| "-".to_string(), |s| s.to_string());
        format!(
            "{video}\t{}\t{}\t{:.6}\t{:.1}\t{}\t{step}\t{}\t{}",
            u8::from(self.repeated),
            self.app_frame,
            self.clock_s,
            self.wall_ms,
            self.ride,
            self.audio_pulled,
            self.audio_queued
        )
    }
}

pub struct MapWriter {
    out: BufWriter<File>,
    rows: u64,
}

impl MapWriter {
    pub fn create(path: &Path) -> Result<Self, String> {
        let file = File::options()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("the recording's sidecar {}: {e}", path.display()))?;
        let mut out = BufWriter::new(file);
        writeln!(out, "{COLUMNS}").map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { out, rows: 0 })
    }

    pub fn write(&mut self, row: &Row) -> Result<(), String> {
        writeln!(self.out, "{}", row.line()).map_err(|e| format!("the recording's sidecar: {e}"))?;
        self.rows += 1;
        if self.rows.is_multiple_of(60) {
            self.out.flush().map_err(|e| format!("the recording's sidecar: {e}"))?;
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        self.out.flush().map_err(|e| format!("the recording's sidecar: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_has_every_column() {
        let row = Row {
            video_frame: Some(3),
            repeated: true,
            app_frame: 903,
            clock_s: 15.05,
            wall_ms: 41_000.75,
            ride: 1,
            step: Some(120),
            audio_pulled: 960_000,
            audio_queued: 2048,
        };
        assert_eq!(row.line(), "3\t1\t903\t15.050000\t41000.8\t1\t120\t960000\t2048");
        assert_eq!(row.line().split('\t').count(), COLUMNS.split('\t').count());
        let none = Row { app_frame: 1, ..Row::default() };
        assert_eq!(none.line(), "-\t0\t1\t0.000000\t0.0\t0\t-\t0\t0");
    }

    #[test]
    fn an_existing_sidecar_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("ssx-record-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("take.frames.tsv");
        let mut w = MapWriter::create(&path).unwrap();
        w.write(&Row::default()).unwrap();
        w.finish().unwrap();
        assert!(MapWriter::create(&path).is_err());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().next(), Some(COLUMNS));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
