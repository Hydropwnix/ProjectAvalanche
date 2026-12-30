use ssx_assets::content::mods::ModFolder;

use super::{DLC_EMPTY, INSTALL, LOAD_LINK, MODS_EMPTY, below_mods};
use crate::app::Launcher;
use crate::ui::content::{Body, Empty, Line, Row, Section, Summary};
use crate::ui::settings::table::Button;
use crate::ui::{ContentTab, ModsView};

pub const MOD: &str = "mod:";
pub const DLC: &str = "dlc:";
pub const TU: &str = "tu:";
pub const DLC_SKIPPED: &str = "dlc-skipped:";
pub const TU_SKIPPED: &str = "tu-skipped:";

pub fn shown(text: &str, max: usize) -> String {
    ssx_core::text::shown_max(&text.replace(['\n', '\t'], " "), max).to_string()
}

pub fn title_of(row: &ModFolder) -> String {
    match &row.package {
        Ok(m) if m.resource.title.is_empty() => shown(&m.resource.name, 256),
        Ok(m) => shown(&m.resource.title, 256),
        Err(_) => shown(&row.folder, 256),
    }
}

// PORT(choice): a package's tile shows the first letters of the first two words of its title (one word: its first two
// letters), upper case; the approved mockup's tiles show two letters ("AN" for Alaska Night Rails, "RS" for Retro Suits
// Pack, "HM" for Hydro's Enhanced Menus) and a package has no picture of its own. A folder still as the mod index
// installed it shows its project's icon instead (kept in LauncherCache/mod-icons by the install, read back with its
// SHA-256 and size checked; `mod_picture`). The console had no launcher.
pub fn tile(title: &str) -> String {
    let words: Vec<&str> = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let letters: String = match words.as_slice() {
        [] => String::new(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl Launcher {
    pub(super) fn content_body(&self) -> Body {
        match (self.content_tab, self.mods_view) {
            (ContentTab::Browse, _) => Body::Browse,
            (ContentTab::Installed, ModsView::Mount) => self.load_report(),
            (ContentTab::Installed, ModsView::Installed) => self.mods_body(),
            (ContentTab::Dlc, _) => self.dlc_body(),
        }
    }

    fn mods_notice(&self) -> Option<Summary> {
        let s = self.mods.snapshot.as_ref()?;
        let r = s.report.as_ref()?;
        let link = LOAD_LINK.to_owned();
        if let Some(e) = &r.list_error {
            let text = format!("mods.toml cannot be read: {}", shown(e, 512));
            return Some(Summary { warn: true, bold: "No mod loads.".into(), text, link });
        }
        let Some(first) = r.skipped.first() else {
            if s.rows.is_empty() {
                return None;
            }
            return Some(Summary { warn: false, bold: String::new(), text: load_summary(r), link });
        };
        let bold = match r.skipped.len() {
            1 => "1 mod is skipped.".to_owned(),
            n => format!("{n} mods are skipped."),
        };
        let name =
            s.rows.iter().find(|row| row.folder == first.folder).map_or_else(|| shown(&first.folder, 256), title_of);
        let reason = below_mods(&self.app_dir, &first.reason);
        let more = match r.skipped.len() {
            1 => String::new(),
            n => format!(" And {} more.", n - 1),
        };
        let text = format!("{name}: {}.{more}", shown(reason.trim_end_matches('.'), 512));
        Some(Summary { warn: true, bold, text, link })
    }

    fn mods_body(&self) -> Body {
        let mut lines = Vec::new();
        if let Some((ok, text)) = &self.mods.message {
            lines.push(message(*ok, text));
        }
        if let Some((ok, text)) = &self.browse.message {
            lines.push(message(*ok, text));
        }
        if self.browse.job.is_some() {
            lines.push(Line::Text(crate::ui::browse::install_line(&self.browse)));
            lines.push(Line::Progress(self.browse.progress().fraction));
        }
        if self.mods.install.is_some() {
            lines.push(Line::Text("Installing and checking\u{2026}".into()));
        }
        let Some(s) = &self.mods.snapshot else {
            lines.push(Line::Text("Reading the mods folder\u{2026}".into()));
            return Body::Rows { notice: None, lines, rows: Vec::new(), empty: None, after: Vec::new() };
        };
        if let Err(e) = &s.list {
            let then = match s.newer {
                true => format!("no change here is saved. {}", crate::backup::HINT),
                false => "a change here rewrites it.".to_owned(),
            };
            lines.push(Line::Warn(
                "mods.toml cannot be read.".into(),
                format!("{}. The game loads no mod until it can; {then}", shown(e, 512)),
            ));
        }
        let installing = self.mods.install.is_some() || self.browse.job.is_some();
        let rows = s.rows.iter().map(|row| self.mod_row(s, row, installing)).collect();
        let mut after = Vec::new();
        if self.mods.remarks.count > crate::mod_list::INLINE_REMARKS {
            after.push(Line::Text(format!(
                "The install's check had {}:",
                count(self.mods.remarks.count, "remark", "remarks")
            )));
            after.extend(self.mods.remarks.kept.iter().map(|r| Line::Text(shown(r, 1024))));
            let rest = self.mods.remarks.count.saturating_sub(self.mods.remarks.kept.len());
            if rest > 0 {
                after.push(Line::Text(format!("\u{2026} and {rest} more")));
            }
        }
        if let Some(note) = &s.record_note {
            after.push(Line::Warn(
                "No update is offered.".into(),
                format!("Where the installed mods came from cannot be read: {}", shown(note, 512)),
            ));
        } else if !s.records.is_empty() && self.browse.index().is_none() {
            after.push(Line::Text(
                "Some installed mods came from the mod index: open Browse mods to check for updates.".into(),
            ));
        }
        let mut empty_text = MODS_EMPTY.to_owned();
        if let Some(hint) = crate::words::tools_hint(&self.program_missing) {
            empty_text = format!("{empty_text} {hint}");
        }
        if self.updates.as_ref().is_some_and(|u| u.lacks_part("tools")) {
            empty_text += " The mod tools aren't part of this installation: Settings, Updates adds them.";
        }
        let empty =
            Empty { text: empty_text, buttons: vec![Button::new("Browse mods").primary(), Button::new(INSTALL)] };
        Body::Rows { notice: self.mods_notice(), lines, rows, empty: Some(empty), after }
    }
}

fn message(ok: bool, text: &str) -> Line {
    match ok {
        true => Line::Text(shown(text, 2048)),
        false => Line::Warn(String::new(), shown(text, 2048)),
    }
}

const MAX_LINES: usize = 40;

fn capped(lines: impl Iterator<Item = (String, bool)>) -> Vec<(String, bool)> {
    let all: Vec<(String, bool)> = lines.collect();
    let n = all.len();
    let mut lines: Vec<(String, bool)> = all.into_iter().take(MAX_LINES).collect();
    if n > MAX_LINES {
        lines
            .push((format!("\u{2026} and {} more (all of them in the game's log at its start)", n - MAX_LINES), false));
    }
    lines
}

fn section(label: &str, lines: impl Iterator<Item = (String, bool)>) -> Section {
    Section { label: label.to_owned(), lines: capped(lines) }
}

impl Launcher {
    fn mod_row(&self, s: &crate::mod_list::Snapshot, row: &ModFolder, installing: bool) -> Row {
        let title = title_of(row);
        let skipped = row
            .enabled
            .then(|| s.report.as_ref().and_then(|r| r.skipped.iter().find(|k| k.folder == row.folder)))
            .flatten()
            .map(|k| below_mods(&self.app_dir, &k.reason));
        let update = self.mod_update(s, row);
        let (by, version, ty, rest) = match &row.package {
            Ok(m) => {
                let r = &m.resource;
                let by = if r.authors.is_empty() {
                    String::new()
                } else {
                    format!("by {}", shown(&r.authors.join(", "), 256))
                };
                let mut kinds = std::collections::BTreeMap::new();
                for id in m.content_ids() {
                    *kinds.entry(id.kind()).or_insert(0usize) += 1;
                }
                let rest: String = kinds.iter().map(|(k, n)| format!(" \u{b7} {k} \u{d7}{n}")).collect();
                (by, r.version.to_string(), kind_name(r.kind).to_owned(), rest)
            }
            Err(_) => (String::new(), String::new(), "Cannot be used".to_owned(), String::new()),
        };
        let warn = match (&row.package, skipped, update) {
            (Err(e), _, _) => shown(&below_mods(&self.app_dir, e), 512),
            (_, Some(reason), _) => format!("skipped: {}", shown(&reason, 512)),
            (_, None, Some((_, version))) => format!("version {} in the mod index", shown(&version, 64)),
            _ if !row.listed => "new: off until switched on".to_owned(),
            _ => String::new(),
        };
        Row {
            id: format!("{MOD}{}", row.folder),
            tile: tile(&title),
            picture: self.mod_picture(s, row),
            title,
            by,
            version,
            ty,
            rest,
            warn,
            switch: Some(row.enabled),
            enabled: !installing && (row.package.is_ok() || row.enabled),
        }
    }
}

pub fn kind_name(kind: ssx_content::manifest::PackageType) -> &'static str {
    use ssx_content::manifest::PackageType as T;
    match kind {
        T::Mod => "Mod",
        T::Map => "Map",
        T::Gamemode => "Gamemode",
        T::Script => "Script",
        T::Library => "Library",
    }
}

impl Launcher {
    fn load_report(&self) -> Body {
        let back = "\u{2190} Installed mods".to_owned();
        let Some(s) = &self.mods.snapshot else {
            return Body::Report {
                back,
                summary: Line::Text("Working out what the game will load\u{2026}".into()),
                sections: Vec::new(),
            };
        };
        let Some(r) = &s.report else {
            let summary =
                Line::Text("No mod is installed or listed: the game starts with your disc's content only.".into());
            return Body::Report { back, summary, sections: Vec::new() };
        };
        let problems = !r.skipped.is_empty() || !r.registry.conflicts.is_empty() || r.list_error.is_some();
        let summary = match problems {
            true => Line::Warn(String::new(), load_summary(r)),
            false => Line::Text(load_summary(r)),
        };
        let mut sections = Vec::new();
        if !s.base {
            sections.push(section(
                "Game data",
                std::iter::once((
                    "Set up the game data to see which of the game's textures the mods replace.".to_owned(),
                    false,
                )),
            ));
        }
        if !r.skipped.is_empty() {
            let lines = r.skipped.iter().map(|k| {
                (format!("{}: {}", shown(&k.folder, 256), shown(&below_mods(&self.app_dir, &k.reason), 1024)), true)
            });
            sections.push(section("Skipped at the start", lines));
        }
        if !r.blocklists.is_empty() {
            sections.push(section("Blocklists followed", r.blocklists.iter().map(|b| (shown(b, 512), false))));
        }
        if !r.registry.conflicts.is_empty() {
            let lines = r.registry.conflicts.iter().map(|c| {
                (format!("{}: {} wins over {}", c.id, shown(&c.winner, 256), shown(&c.losers.join(", "), 1024)), true)
            });
            sections.push(section("Conflicts (one id from several mods)", lines));
        }
        if !s.unknown.is_empty() {
            let mut lines =
                vec![("A typo, or an id of another version: the game uses these files nowhere.".to_owned(), false)];
            lines.extend(capped(s.unknown.iter().map(|(p, id)| (format!("{}: {id}", shown(p, 256)), true))));
            sections.push(Section { label: "Ids nothing below them has".into(), lines });
        }
        let mine: Vec<_> =
            r.registry.overrides.iter().filter(|o| o.winner.0 == ssx_content::Layer::ClientMods).collect();
        if !mine.is_empty() {
            let mut lines = Vec::new();
            for m in &r.mounted {
                let ids: Vec<String> = mine.iter().filter(|o| o.winner.1 == m.name).map(|o| o.id.to_string()).collect();
                if ids.is_empty() {
                    continue;
                }
                lines.push((format!("{} \u{2014} {}", shown(&m.name, 256), count(ids.len(), "id", "ids")), false));
                lines.extend(capped(ids.into_iter().map(|id| (format!("    {id}"), false))));
            }
            sections.push(Section { label: "Replaced in the game".into(), lines });
        }
        let idle = r.mounted.iter().flat_map(|m| {
            let kinds: Vec<String> = m.idle.iter().map(|(k, n)| format!("{k} \u{d7}{n}")).collect();
            let mut out = Vec::new();
            if !kinds.is_empty() {
                out.push((format!("{}: {} \u{2014} not read from mods in this version", shown(&m.name, 256), kinds.join(", ")), false));
            }
            if m.scripts > 0 {
                out.push((format!("{}: client scripts ({} patterns) \u{2014} run in single player; in a network session only where its server allows client scripts", shown(&m.name, 256), m.scripts), false));
            }
            out
        });
        let idle = section("No effect yet", idle);
        if !idle.lines.is_empty() {
            sections.push(idle);
        }
        if !r.registry.dangling_patches.is_empty() {
            let lines = r
                .registry
                .dangling_patches
                .iter()
                .map(|d| (format!("{} patches {}", shown(&d.source, 256), d.id), true));
            sections.push(section("Patches of ids nobody provides", lines));
        }
        let worked = format!("In {:.2} s, as the game does at its start.", s.seconds);
        sections.push(Section { label: "Worked out".into(), lines: vec![(worked, false)] });
        Body::Report { back, summary, sections }
    }

    fn dlc_body(&self) -> Body {
        let mut lines = Vec::new();
        for (msg, busy, what) in [
            (&self.dlc.message, self.dlc.install.is_some(), "DLC"),
            (&self.tu.message, self.tu.install.is_some(), "title update"),
        ] {
            if let Some((ok, text)) = msg {
                lines.push(message(*ok, text));
            }
            if busy {
                lines.push(Line::Text(format!("Installing and extracting the {what}\u{2026}")));
            }
        }
        if !self.data_ready {
            lines.push(Line::Text("Set the game data up first: its vault schema decodes the packages.".into()));
        }
        let mut rows = Vec::new();
        let busy = self.dlc.install.is_some() || self.tu.install.is_some();
        match &self.dlc.snapshot {
            None => lines.push(Line::Text("Reading the DLC folder\u{2026}".into())),
            Some(s) => {
                if let Some(e) = &s.set.list_error {
                    lines.push(Line::Warn(
                        "dlc.toml cannot be read.".into(),
                        format!("{}. No listed package loads until it can.", shown(e, 512)),
                    ));
                }
                rows.extend(s.set.packages.iter().map(|p| dlc_row(p, busy)));
                let skipped = s.set.skipped.iter().filter(|k| k.folder != ssx_assets::content::dlc::LIST_FILE);
                rows.extend(skipped.map(|k| skipped_row(DLC_SKIPPED, &k.folder, &k.reason, busy)));
            }
        }
        match &self.tu.snapshot {
            None => lines.push(Line::Text("Reading the title updates' folder\u{2026}".into())),
            Some(s) => {
                if let Some(e) = &s.set.list_error {
                    lines.push(Line::Warn(
                        "tu.toml cannot be read.".into(),
                        format!("{}. No update applies until it can.", shown(e, 512)),
                    ));
                }
                let applied = s.set.mounted().map(|m| m.folder.clone());
                rows.extend(
                    s.set.entries.iter().map(|e| tu_row(e, applied.as_deref() == Some(e.folder.as_str()), busy)),
                );
                let skipped = s.set.skipped.iter().filter(|k| k.folder != ssx_assets::content::title_update::LIST_FILE);
                rows.extend(skipped.map(|k| skipped_row(TU_SKIPPED, &k.folder, &k.reason, busy)));
            }
        }
        let empty =
            Empty { text: DLC_EMPTY.to_owned(), buttons: vec![Button::new(INSTALL).enabled(self.data_ready && !busy)] };
        Body::Rows { notice: None, lines, rows, empty: Some(empty), after: Vec::new() }
    }
}

pub fn load_summary(r: &ssx_assets::content::mods::ModsReport) -> String {
    if let Some(e) = &r.list_error {
        return format!("No mod loads: mods.toml cannot be read ({}).", shown(e, 512));
    }
    let mut s = format!("The game loads {}", count(r.mounted.len(), "mod", "mods"));
    if !r.skipped.is_empty() {
        s += &format!(", skips {}", count(r.skipped.len(), "package", "packages"));
    }
    let c = r.registry.conflicts.len();
    if c > 0 {
        s += &format!("; {} between mods", count(c, "conflict", "conflicts"));
    }
    s + "."
}

fn dlc_row(p: &ssx_assets::content::dlc::DlcEntry, busy: bool) -> Row {
    let title = shown(p.display_name(), 256);
    let version = p.content_version.map_or_else(String::new, |v| v.to_string());
    let mount = p.mount_version().map_or_else(|| "-".to_owned(), |v| v.to_string());
    let warn = match (&p.damaged, p.ready) {
        (Some(why), _) => format!("damaged, not loaded: {why}"),
        (None, false) => "its data folder is missing: install it again".to_owned(),
        (None, true) => String::new(),
    };
    Row {
        id: format!("{DLC}{}", p.folder),
        tile: "DLC".into(),
        picture: None,
        title,
        by: String::new(),
        version,
        ty: "DLC".into(),
        rest: format!(" \u{b7} mountversion {mount}"),
        warn,
        switch: Some(p.enabled),
        enabled: !busy,
    }
}

fn tu_row(e: &ssx_assets::content::title_update::TuEntry, applied: bool, busy: bool) -> Row {
    let three = e.target_version == ssx_assets::content::title_update::REQUIRED_VERSION;
    let state = match (applied, three) {
        (true, true) => " \u{b7} applied: the game always runs as 3.02",
        (false, true) => " \u{b7} not applied",
        (_, false) => " \u{b7} not used: the game always runs as 3.02",
    };
    Row {
        id: format!("{TU}{}", e.folder),
        tile: "TU".into(),
        picture: None,
        title: shown(e.display_name(), 256),
        by: String::new(),
        version: e.version_text(),
        ty: "Title update".into(),
        rest: format!(" \u{b7} {}{state}", e.build_date),
        warn: if e.ready { String::new() } else { "its extracted data is missing: install it again".to_owned() },
        switch: None,
        enabled: !busy,
    }
}

fn skipped_row(kind: &str, folder: &str, reason: &str, busy: bool) -> Row {
    Row {
        id: format!("{kind}{folder}"),
        tile: "?".into(),
        picture: None,
        title: shown(folder, 256),
        by: String::new(),
        version: String::new(),
        ty: "Skipped".into(),
        rest: String::new(),
        warn: shown(reason, 512),
        switch: None,
        enabled: !busy,
    }
}

#[cfg(test)]
mod tests {
    use ssx_assets::content::title_update::{BuildDate, TuEntry};

    fn update(build_date: BuildDate) -> TuEntry {
        TuEntry {
            folder: "tu00000002_00000000".into(),
            root: std::path::PathBuf::from("Title Updates/tu00000002_00000000"),
            name: String::new(),
            enabled: true,
            target_version: 0x0302,
            id: [0; 32],
            identity: None,
            build_date,
            has_patch: true,
            members: 1,
            bytes: 1,
            ready: true,
        }
    }

    #[test]
    fn a_title_updates_row_names_its_build_date_once() {
        let row = super::tu_row(&update(BuildDate::Known("2012-02-01".into())), true, false);
        assert_eq!(row.rest, " \u{b7} built 2012-02-01 \u{b7} applied: the game always runs as 3.02");
        assert_eq!((row.ty.as_str(), row.version.as_str(), row.switch), ("Title update", "3.02", None));
        let row = super::tu_row(&update(BuildDate::NotInHeader), false, false);
        assert_eq!(row.rest, " \u{b7} no build date in its header \u{b7} not applied");
        let one =
            ssx_assets::content::title_update::TuEntry { target_version: 0x0102, ..update(BuildDate::NotInHeader) };
        let row = super::tu_row(&one, false, false);
        assert_eq!(
            (row.rest.as_str(), row.switch),
            (" \u{b7} no build date in its header \u{b7} not used: the game always runs as 3.02", None)
        );
    }
}
