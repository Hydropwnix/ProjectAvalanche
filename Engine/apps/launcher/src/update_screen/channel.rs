use eframe::egui;
use ssx_update::types::Channel;

use crate::app::Launcher;
use crate::ui::settings::table::Button;
use crate::updater::{Goal, Kind, Work, words};

// PORT(choice): the channel's dialog with the approved mockup's words (index.html `#chandialog`: "Switch to <channel>?",
// Cancel, Switch and download) and its text from the updater's facts in place of app.js's samples: the download and
// space (`words::weight`), the warnings (data the other build cannot read: `words::warnings`), the channel's line
// (`words::about`), and the version kept on disk for Settings, Updates' way back. The old updater has no channels:
// its dialog says so. The console had no launcher.
const KEPT: &str = "The version you have now stays on disk: Settings, Updates takes you back to it.";

// PORT(choice): the dialog of a `--state` run says the approved mockup's sample words (app.js: Release's line, `CH`'s
// texts for Release candidate and Dev), for checks without hands against the mockup's `chan=` references; test
// tooling, never shown without `--state`. The console had no launcher.
const SAMPLE_TEXTS: [&str; 3] = [
    "Downloads the tested version (about 110 MB). Your Release saves and settings are used again.",
    "Downloads about 118 MB (sample). The launcher says first what the other build cannot read. The build you have now \
     stays on disk, so you can switch back to Release from this picker without a download.",
    "Downloads about 131 MB (sample). Dev builds can break things, so Dev uses its own copy of your data: what you do \
     there does not change your Release saves. You can go back to Release at any time from this picker.",
];
const NO_CHANNELS: &str = "This version follows the project's latest release on GitHub: its updater has no channels.";

impl Launcher {
    pub fn ask_channel(&mut self, ctx: &egui::Context, i: usize) {
        let Some(channel) = Channel::ALL.get(i).copied() else { return };
        self.redesign.channel_ask = Some(i);
        self.redesign.pop = None;
        if self.redesign.forced.is_some() {
            return;
        }
        if let Some(u) = &mut self.updates {
            u.pick = Some(channel);
            u.look(ctx, Goal::News(Some(channel)));
        }
    }

    pub(super) fn channel_dialog(&mut self, ctx: &egui::Context) {
        let Some(i) = self.redesign.channel_ask else { return };
        let Some(channel) = Channel::ALL.get(i).copied() else {
            self.redesign.channel_ask = None;
            return;
        };
        let name = words::channel(channel);
        let title = format!("Switch to {name}?");
        let cancel = egui::Id::new("channel cancel");
        let go = egui::Id::new("channel go");
        if self.redesign.forced.is_some() {
            let text = SAMPLE_TEXTS.get(i).copied().unwrap_or_default();
            let buttons = [(Button::new("Cancel"), cancel), (Button::new("Switch and download").primary(), go)];
            let out = crate::ui::dialog::show(ctx, egui::Id::new("channel dialog"), &title, text, &buttons, |_, _| ());
            if out.clicked.is_some() || out.closed {
                self.redesign.channel_ask = None;
            }
            return;
        }
        let Some(updates) = &self.updates else {
            let buttons = [(Button::new("Close"), cancel)];
            let out =
                crate::ui::dialog::show(ctx, egui::Id::new("channel dialog"), &title, NO_CHANNELS, &buttons, |_, _| ());
            if out.clicked.is_some() || out.closed {
                self.redesign.channel_ask = None;
            }
            return;
        };
        let looking = matches!(updates.work, Work::Looking { .. });
        let step = updates.looked.as_ref().and_then(|l| l.step.clone()).filter(|s| s.target.channel == Some(channel));
        let (text, ready) = match (&step, looking) {
            (_, true) => (format!("Asking what {name} has\u{2026}"), None),
            (Some(step), false) if step.kind == Kind::Switch || step.kind == Kind::Update => {
                let mut parts = vec![words::weight(step)];
                parts.extend(words::warnings(step));
                parts.push(words::about(channel).to_owned());
                parts.push(KEPT.to_owned());
                (parts.join(" "), Some(step.download))
            }
            (_, false) => {
                let told = updates.told.as_ref().map(|t| t.text.clone());
                let news = updates.looked.as_ref().and_then(|l| words::news(l, crate::updater::pc())).map(|t| t.text);
                (told.or(news).unwrap_or_else(|| format!("{name} has nothing to switch to.")), None)
            }
        };
        let label = match ready {
            Some(0) => "Switch",
            _ => "Switch and download",
        };
        let buttons = [(Button::new("Cancel"), cancel), (Button::new(label).primary().enabled(ready.is_some()), go)];
        let out = crate::ui::dialog::show(ctx, egui::Id::new("channel dialog"), &title, &text, &buttons, |_, _| ());
        match (out.clicked, out.closed) {
            (Some(1), _) => {
                self.redesign.channel_ask = None;
                if let Some(u) = &mut self.updates {
                    u.prepare(ctx);
                }
                if self.page != crate::ui::Page::Play {
                    self.show_update();
                }
            }
            (Some(_), _) | (None, true) => {
                self.redesign.channel_ask = None;
                if let Some(u) = &mut self.updates {
                    u.pick = None;
                }
            }
            (None, false) => {}
        }
    }
}
