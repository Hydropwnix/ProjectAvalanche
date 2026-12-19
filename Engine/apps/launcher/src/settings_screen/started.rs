use std::time::SystemTime;

use eframe::egui;

use crate::app::Launcher;
use crate::command;
use crate::jobs::{BenchmarkRun, Program, newest_report};
use crate::ui::theme;

impl Launcher {
    pub(crate) fn started_words(&self) -> Option<(egui::Color32, String)> {
        let name = self.started.name();
        if let Some(e) = &self.launch_error {
            return Some((theme::ERROR, e.clone()));
        }
        let (pid, status) = self.viewer.as_ref().map(|v| (v.pid, v.status()))?;
        Some(match status {
            None => (theme::CYAN_SOFT, format!("{name} running (process {pid}).")),
            Some(s) if s == "exited normally" => (theme::GOOD, format!("{name} {s}.")),
            Some(s) => (theme::ERROR, format!("{name} {s}. See its output under Troubleshooting.")),
        })
    }

    pub(crate) fn look_for_report(&mut self) {
        let ended = self.started == Program::Benchmark && self.viewer.is_some() && !self.running();
        if ended && !self.benchmark.looked {
            self.benchmark.looked = true;
            self.benchmark.report = self.benchmark.started.and_then(|t| newest_report(&command::benchmark_dir(), t));
        }
    }

    pub(crate) fn run_benchmark(&mut self, ctx: &egui::Context) {
        let inv = command::benchmark(&self.settings, &self.settings.big_root());
        self.benchmark = BenchmarkRun { started: Some(SystemTime::now()), ..BenchmarkRun::default() };
        self.start(ctx, &inv, Program::Benchmark);
    }
}
