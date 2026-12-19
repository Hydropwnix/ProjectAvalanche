mod list;
mod parts;
mod project;
mod prose;
#[cfg(test)]
mod tests;

use eframe::egui::{Rect, Ui, pos2};
use ssx_modindex::Project;

use crate::app::Launcher;
use crate::mods_browse::{Browse, InstalledState};
use crate::ui::ContentTab;
use crate::ui::content::{self, Empty, Line};
use crate::ui::settings::table::Button;

struct Primary {
    label: String,
    enabled: bool,
    version: String,
}

fn message(ok: bool, text: &str) -> Line {
    match ok {
        true => Line::Text(parts::line(text, 2048)),
        false => Line::Warn(String::new(), parts::line(text, 2048)),
    }
}

// PORT(choice): the browser's states in the Content page's parts: an install from the index as its line and progress
// bar, a message as a line (an error as a `.notice`), the index that cannot be read as a `.notice` with its words of
// before; while there is no index, the empty list's box (`.rows` with padding 20 24: "Reading the mod index…" or the
// signature's note, then Refresh and Back to the installed mods as `.btn`s). The mockup has no Browse page. The
// console had no launcher.
impl Launcher {
    pub fn mods_browse(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        self.browse.ensure_started(&ctx);
        let mut lines = Vec::new();
        if let Some((ok, text)) = &self.browse.message {
            lines.push(message(*ok, text));
        }
        if self.browse.job.is_some() {
            lines.push(Line::Text(install_line(&self.browse)));
            lines.push(Line::Progress(self.browse.progress().fraction));
        }
        if let Some(e) = &self.browse.error {
            let text = format!("The mod index cannot be read, so no mods are shown: {e}");
            lines.push(Line::Warn(String::new(), parts::line(&text, 2048)));
        }
        if self.browse.loaded.is_some()
            && self.browse.project().is_none()
            && let Some(note) = self.browse.site_note()
        {
            let text = format!("The mods' READMEs and release notes are not shown: {note}");
            lines.push(Line::Text(parts::line(&text, 2048)));
        }
        let mut y = rect.min.y;
        for l in &lines {
            y += content::line(ui, pos2(rect.min.x, y), rect.width(), l);
        }
        let body = Rect::from_min_max(pos2(rect.min.x, y), rect.max);
        if self.browse.loaded.is_none() {
            self.browse_waiting(ui, body);
            return;
        }
        if self.browse.project().is_some() {
            self.browse_project(ui, body);
        } else {
            self.browse_list(ui, body);
        }
        self.browse_lightbox(ui);
    }

    fn browse_waiting(&mut self, ui: &mut Ui, rect: Rect) {
        let text = if self.browse.error.is_some() {
            "The index is signed; a launcher that cannot check the signature shows nothing from it rather than \
             something it cannot vouch for."
        } else if self.browse.loading() {
            "Reading the mod index\u{2026}"
        } else {
            ""
        };
        let buttons =
            vec![Button::new("Refresh").enabled(!self.browse.busy()), Button::new("Back to the installed mods")];
        let empty = Empty { text: text.to_owned(), buttons };
        match content::empty_list(ui, "mods waiting", rect.min, rect.width(), &empty).1 {
            Some((0, _)) => self.browse.refresh(ui.ctx()),
            Some(_) => self.content_tab = ContentTab::Installed,
            None => {}
        }
    }

    fn primary_action(&self, project: &Project) -> Option<Primary> {
        let record = self.mods.records().and_then(|r| r.of_project(&project.name));
        let v = self.browse.chosen_version(project, record)?;
        let too_new = v.api > ssx_content::API_LEVEL;
        let shown = parts::line(&v.version, 64);
        let (label, enabled) = match self.browse.installed_state(&self.mods, project) {
            InstalledState::Version(found) if found == v.version => (format!("Installed {shown}"), false),
            InstalledState::Version(_) | InstalledState::Update(_) => (format!("Update to {shown}"), !too_new),
            InstalledState::No => (format!("Install v{shown}"), !too_new),
        };
        Some(Primary { label, enabled, version: v.version.clone() })
    }
}

pub fn install_line(browse: &Browse) -> String {
    let p = browse.progress();
    if p.detail.is_empty() {
        "Installing from the index\u{2026}".to_string()
    } else {
        format!("Installing from the index\u{2026} {}", p.detail)
    }
}
