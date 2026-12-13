use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use ssx_core::text::{Text, shown_max};

use crate::glob::{Budget, Pattern};
use crate::id::{ContentId, Kind};
use crate::limits::{MAX_FILE_BYTES, MAX_PACKAGE_BYTES, MAX_RECORD_BYTES};
use crate::manifest::{DEFAULT_ABILITIES, MANIFEST_FILE, Manifest};
use crate::package::{FileProblem, parse_record_at};
use crate::path::{EntryKind, PackageTree};
use crate::texture::settings::SETTINGS_FILE;
use crate::texture::{self, FolderSettings, Shape, TextureKind};
use crate::zip::INDEX_FILE;

mod anim;
pub use anim::AnimFiles;
mod trick;
pub use trick::TrickFiles;
mod gamemode;
pub use gamemode::GamemodeFiles;
mod audio;
mod content;
mod m4;
mod m6;
mod maps;
pub mod marker;
mod movie;
pub use maps::{MapFiles, map_findings};
pub mod names;
mod rider;
pub use audio::AudioFiles;
pub use content::{ModelFile, Reference, locate_key, model_findings, object_collision_fit, object_model_fit};
pub use m4::{M4Files, Particles};
pub use m6::M6Files;
pub use movie::MovieFiles;
pub use names::{Names, Naming, Role};
pub use rider::{RiderEntryFile, RiderFiles, rider_model_findings};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: Text,
    pub id: Option<ContentId>,
}

impl Severity {
    pub fn word(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = self.severity.word();
        let file = if self.file.is_empty() { "(package)" } else { &self.file };
        let file = shown_max(file, ssx_core::text::PATH_CHARS);
        let line = match self.line {
            0 => Text::new(format_args!("{file}: {what}: {}", self.message)),
            l => Text::new(format_args!("{file}:{l}:{}: {what}: {}", self.column, self.message)),
        };
        f.write_str(&line)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureFile {
    pub file: String,
    pub shape: Shape,
    pub kind: Option<TextureKind>,
    pub width: u32,
    pub height: u32,
    pub levels: Vec<(u32, u32)>,
}

#[derive(Default)]
pub struct Checked {
    pub findings: Vec<Finding>,
    pub manifest: Option<Manifest>,
    pub tree: Option<PackageTree>,
    pub textures: BTreeMap<ContentId, TextureFile>,
    pub models: BTreeMap<ContentId, ModelFile>,
    pub objects: BTreeMap<ContentId, (String, crate::object::ObjectDef)>,
    pub materials: BTreeMap<ContentId, (String, crate::material::MaterialDef)>,
    pub references: Vec<Reference>,
    pub m4: M4Files,
    pub audio: AudioFiles,
    pub riders: RiderFiles,
    pub m6: M6Files,
    pub markers: marker::MarkerFiles,
    pub movies: MovieFiles,
    pub maps: MapFiles,
    pub anims: AnimFiles,
    pub tricks: TrickFiles,
    pub gamemodes: GamemodeFiles,
    pub names: Names,
    entry: Option<ContentId>,
}

impl Checked {
    pub fn errors(&self) -> usize {
        self.findings.iter().filter(|f| f.severity == Severity::Error).count()
    }

    pub fn push(&mut self, severity: Severity, file: &str, at: (usize, usize), message: impl Into<Text>) {
        let id = self.entry.clone();
        self.add(severity, file, at, message.into(), id);
    }

    pub fn push_for(
        &mut self,
        id: &ContentId,
        severity: Severity,
        file: &str,
        at: (usize, usize),
        message: impl Into<Text>,
    ) {
        self.add(severity, file, at, message.into(), Some(id.clone()));
    }

    pub fn within<R>(&mut self, id: &ContentId, check: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.entry.replace(id.clone());
        let r = check(self);
        self.entry = outer;
        r
    }

    fn add(
        &mut self,
        severity: Severity,
        file: &str,
        (line, column): (usize, usize),
        message: Text,
        id: Option<ContentId>,
    ) {
        self.findings.push(Finding { severity, file: file.to_string(), line, column, message, id });
    }
}

const MAX_UNREFERENCED_SHOWN: usize = 100;
const PATTERN_BUDGET: u64 = 50_000_000;

fn locate_key_in(tree: &PackageTree, file: &str, key: &str) -> (usize, usize) {
    tree.read(file, MAX_RECORD_BYTES)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .map_or((0, 0), |t| locate_key(&t, key))
}

fn permission_notes(c: &mut Checked, m: &Manifest) {
    let declared = m.permissions.declarations();
    let has_scripts = !(m.scripts.client.is_empty() && m.scripts.shared.is_empty());
    if has_scripts {
        let message = format!("abilities without a declaration (the player is told): {DEFAULT_ABILITIES}");
        c.push(Severity::Note, MANIFEST_FILE, m.positions.scripts, message);
    }
    if !declared.is_empty() {
        let message = format!(
            "[permissions]: the player is told it {}; a client mod only (a server refuses a package that declares them)",
            crate::manifest::permissions::list_words(
                &declared.abilities().iter().map(String::as_str).collect::<Vec<_>>()
            )
        );
        c.push(Severity::Note, MANIFEST_FILE, m.positions.permissions, message);
    }
    if let Some(page) = &m.settings_ui {
        let message = format!("[settings.ui]: a settings page of {} controls", page.controls.len());
        c.push(Severity::Note, MANIFEST_FILE, (0, 0), message);
    }
    if !m.actions.is_empty() {
        let keys: Vec<&str> = m.actions.iter().filter_map(|a| a.key.as_deref()).collect();
        let suggested = if keys.is_empty() { "none".to_string() } else { keys.join(", ") };
        let message = format!(
            "[actions]: {} actions the player binds on the Controls page (keys suggested: {suggested})",
            m.actions.len()
        );
        c.push(Severity::Note, MANIFEST_FILE, m.positions.actions, message);
        if !has_scripts {
            let message = "[actions]: no client script hears them (scripts.client or scripts.shared)";
            c.push(Severity::Warning, MANIFEST_FILE, m.positions.actions, message.to_string());
        }
    }
}

pub fn check_package(root: &Path, limits: &texture::Limits) -> Checked {
    let mut c = Checked::default();
    let tree = match PackageTree::open(root) {
        Ok(t) => t,
        Err(e) => {
            c.push(Severity::Error, "", (0, 0), e.to_string());
            return c;
        }
    };
    check_tree(&mut c, &tree);
    let settings = folder_settings(&mut c, &tree);
    rule_names(&mut c.names, &tree, &settings);
    match tree.kind(MANIFEST_FILE) {
        Some(EntryKind::File) => match tree.read(MANIFEST_FILE, crate::limits::MAX_MANIFEST_BYTES as u64) {
            Ok(bytes) => match Manifest::parse_bytes(&bytes, Path::new(MANIFEST_FILE)) {
                Ok(m) => c.manifest = Some(m),
                Err(e) => {
                    for d in e.diagnostics {
                        c.push(Severity::Error, MANIFEST_FILE, (d.line, d.column), d.message);
                    }
                }
            },
            Err(e) => c.push(Severity::Error, MANIFEST_FILE, (0, 0), e.to_string()),
        },
        _ => c.push(Severity::Error, "", (0, 0), format!("no {MANIFEST_FILE} at the package's root")),
    }
    if let Some(m) = c.manifest.clone() {
        check_manifest_files(&mut c, &tree, &m, &settings, limits);
    }
    c.findings.sort_by(|a, b| (&a.file, a.line, a.column, a.severity).cmp(&(&b.file, b.line, b.column, b.severity)));
    c.tree = Some(tree);
    c
}

pub fn tree_problems(tree: &PackageTree) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in &tree.unnamed_names {
        out.push((String::new(), format!("{}: {UNNAMEABLE}", ssx_core::text::quoted(name))));
    }
    if tree.unnamed > tree.unnamed_names.len() {
        out.push((String::new(), format!("{} more such names", tree.unnamed - tree.unnamed_names.len())));
    }
    let mut total = 0u64;
    for (path, kind) in tree.entries() {
        match kind {
            EntryKind::Link => out.push((path.to_string(), "a link (packages hold files and folders only)".into())),
            EntryKind::Other => out.push((path.to_string(), "a device, FIFO or socket".into())),
            EntryKind::Folder => {}
            EntryKind::File => {
                let size = tree.size(path).unwrap_or(0);
                total = total.saturating_add(size);
                if size > MAX_FILE_BYTES {
                    out.push((path.to_string(), format!("{size} bytes (a file is at most {MAX_FILE_BYTES})")));
                }
            }
        }
    }
    if tree.kind(INDEX_FILE).is_some() {
        let message = format!("{INDEX_FILE} is the packed archive's content index: the name is reserved");
        out.push((INDEX_FILE.to_string(), message));
    }
    if total > MAX_PACKAGE_BYTES {
        out.push((String::new(), format!("{total} bytes in all (a package is at most {MAX_PACKAGE_BYTES})")));
    }
    out
}

pub const UNNAMEABLE: &str = "a name packages cannot use (A-Z a-z 0-9 _ . + - only)";

pub fn case_problems(tree: &PackageTree) -> Vec<(String, String)> {
    crate::path::case_clashes(tree.entries().map(|(p, _)| p))
        .into_iter()
        .map(|clash| {
            let message = format!(
                "{} and {} differ only in case: one folder or file on Windows and macOS (`mod pack` refuses it); give \
                 them one spelling",
                ssx_core::text::quoted(clash.part),
                ssx_core::text::quoted(clash.earlier)
            );
            (clash.path.to_string(), message)
        })
        .collect()
}

fn check_tree(c: &mut Checked, tree: &PackageTree) {
    for (path, message) in tree_problems(tree).into_iter().chain(case_problems(tree)) {
        c.push(Severity::Error, &path, (0, 0), message);
    }
}

fn folder_settings(c: &mut Checked, tree: &PackageTree) -> BTreeMap<String, Arc<FolderSettings>> {
    let mut out = BTreeMap::new();
    let files: Vec<String> = tree
        .entries()
        .filter(|(p, k)| *k == EntryKind::File && (*p == SETTINGS_FILE || p.ends_with(&format!("/{SETTINGS_FILE}"))))
        .map(|(p, _)| p.to_string())
        .collect();
    for rel in files {
        let dir = rel.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        let parsed = tree
            .read(&rel, MAX_RECORD_BYTES)
            .map_err(|e| FileProblem::whole(&rel, e.to_string()))
            .and_then(|b| FolderSettings::parse_at(&b, &rel));
        match parsed {
            Ok(s) => {
                for (name, _) in s.files() {
                    let path = if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
                    if tree.kind(&path) != Some(EntryKind::File) {
                        let message = format!(
                            "[{}]: this folder has no file of that name (case-sensitive)",
                            ssx_core::text::quoted(name)
                        );
                        c.push(Severity::Error, &rel, s.position(name), message);
                    }
                }
                out.insert(dir, Arc::new(s));
            }
            Err(p) => c.push(Severity::Error, &p.file, (p.line, p.column), p.message),
        }
    }
    out
}

fn check_manifest_files(
    c: &mut Checked,
    tree: &PackageTree,
    m: &Manifest,
    settings: &BTreeMap<String, Arc<FolderSettings>>,
    limits: &texture::Limits,
) {
    let mut named = std::mem::take(&mut c.names);
    let present = |c: &mut Checked, at: (usize, usize), id: &dyn fmt::Display, f: &str| -> bool {
        match tree.kind(f) {
            Some(EntryKind::File) => true,
            None => {
                let message = format!(
                    "{id}: names {}, which the package does not have (names are case-sensitive)",
                    ssx_core::text::quoted(f)
                );
                c.push(Severity::Error, MANIFEST_FILE, at, message);
                false
            }
            Some(_) => {
                c.push(
                    Severity::Error,
                    MANIFEST_FILE,
                    at,
                    format!("{id}: {} is not a regular file", ssx_core::text::quoted(f)),
                );
                false
            }
        }
    };
    let mut idle: BTreeMap<Kind, usize> = BTreeMap::new();
    for (id, entry) in m.add.iter().chain(&m.overrides) {
        let at = m.positions.entries.get(id).copied().unwrap_or((0, 0));
        c.within(id, |c| {
            if crate::package::is_rider_kind(id.kind()) {
                let mut all = true;
                for f in entry.files() {
                    named.add(f, Naming::entry(id, at));
                    all &= present(c, at, id, f);
                }
                if all {
                    rider::check_entry(c, tree, id, entry, at, m.add.contains_key(id));
                }
                return;
            }
            for f in entry.files() {
                named.add(f, Naming::entry(id, at));
                if !present(c, at, id, f) {
                    continue;
                }
                match id.kind() {
                    Kind::Texture => check_texture(c, tree, id, f, at, settings, limits),
                    Kind::Model => content::check_model(c, tree, id, f, at, limits, &mut named),
                    Kind::Object | Kind::Material => content::check_toml_record(c, tree, id, f),
                    Kind::Sky | Kind::Lighting | Kind::Postfx | Kind::Particles => {
                        m4::check_entry(c, tree, id, f, at, false, &mut named)
                    }
                    Kind::Sound | Kind::Music => {
                        let own = m.resource.name.clone();
                        audio::check_entry(c, tree, id, f, at, &own, &mut named)
                    }
                    Kind::Ui | Kind::Font => m6::check_entry(c, tree, m, id, f, at),
                    Kind::Marker => marker::check_entry(c, tree, m, id, f, at),
                    Kind::Movie => movie::check_entry(c, tree, id, f, at),
                    Kind::Map => maps::check_entry(c, tree, m, id, f, at, &mut named),
                    Kind::Anim => anim::check_entry(c, tree, id, f, &mut named),
                    Kind::Trick => trick::check_entry(c, tree, m, id, f),
                    Kind::Gamemode => gamemode::check_entry(c, tree, m, id, f),
                    Kind::Ghost => check_ghost(c, tree, id, f, at),
                    _ if f.to_ascii_lowercase().ends_with(".toml") => check_record(c, tree, f),
                    _ => {}
                }
            }
        });
        if crate::package::is_rider_kind(id.kind()) {
            continue;
        }
        if !id.read_from_packages() {
            *idle.entry(id.kind()).or_default() += 1;
        }
    }
    content::cross_check(c, tree, m);
    m6::check_package(c, tree, m, &mut named);
    trick::cross_check(c, tree);
    for (kind, n) in idle {
        let message = format!(
            "{n} {kind} entr{}: the game does not read this kind from packages; only the files' presence and records \
             are checked",
            if n == 1 { "y" } else { "ies" },
        );
        c.push(Severity::Note, MANIFEST_FILE, (0, 0), message);
    }
    for (id, f) in &m.patches {
        let at = m.positions.patches.get(id).copied().unwrap_or((0, 0));
        named.add(f.clone(), Naming::patch(id, at));
        c.within(id, |c| {
            if !present(c, at, id, f) {
                return;
            }
            match id.kind() {
                Kind::Lighting | Kind::Postfx | Kind::Particles => {
                    m4::check_entry(c, tree, id, f, at, true, &mut named)
                }
                k if crate::package::is_rider_kind(k) => rider::check_patch(c, tree, id, f),
                _ => check_record(c, tree, f),
            }
        });
    }
    m4::check_shaders(c, tree, m, &mut named);
    let checked_patches = |k: Kind| {
        matches!(
            k,
            Kind::Lighting
                | Kind::Postfx
                | Kind::Particles
                | Kind::Tuning
                | Kind::Scoring
                | Kind::Camera
                | Kind::Event
                | Kind::Drop
                | Kind::Store
                | Kind::Peak
                | Kind::Range
                | Kind::GeDrop
                | Kind::Vault(_)
        ) || crate::package::is_rider_kind(k)
    };
    if m.patches.keys().any(|id| !checked_patches(id.kind())) {
        let message = "patches of kinds other than lighting, postfx, particles, characters, gear, boards, tuning, \
                       scoring, camera, events, drops, the store, peaks, ranges, ge_drops and the vault classes' records are \
                       checked as TOML only";
        c.push(Severity::Note, MANIFEST_FILE, (0, 0), message);
    }
    let files: Vec<&str> = tree.entries().filter(|(_, k)| *k == EntryKind::File).map(|(p, _)| p).collect();
    let mut budget = Budget(PATTERN_BUDGET);
    let s = &m.scripts;
    let f = &m.files;
    let groups = [
        ("scripts.client", &s.client, m.positions.scripts),
        ("scripts.server", &s.server, m.positions.scripts),
        ("scripts.shared", &s.shared, m.positions.scripts),
        ("files.include", &f.include, m.positions.files),
        ("files.lazy", &f.lazy, m.positions.files),
        ("files.server_only", &f.server_only, m.positions.files),
        ("shaders.files", &m.shaders.files, m.positions.shaders),
        ("actionscript.files", &m.actionscript.files, m.positions.actionscript),
    ];
    for (section, patterns, at) in groups {
        for text in patterns.iter() {
            let pattern = match Pattern::parse(text) {
                Ok(p) => p,
                Err(e) => {
                    c.push(Severity::Error, MANIFEST_FILE, at, format!("[{section}] {e}"));
                    continue;
                }
            };
            let mut hit = false;
            for file in &files {
                match pattern.matches(file, &mut budget) {
                    Ok(true) => {
                        hit = true;
                        named.add(*file, Naming::pattern(section, at));
                    }
                    Ok(false) => {}
                    Err(e) => {
                        c.push(
                            Severity::Error,
                            MANIFEST_FILE,
                            at,
                            format!("[{section}] {}: {e}", ssx_core::text::quoted(text)),
                        );
                        c.names = named;
                        return;
                    }
                }
            }
            if !hit {
                c.push(
                    Severity::Warning,
                    MANIFEST_FILE,
                    at,
                    format!("[{section}] {} matches no file", ssx_core::text::quoted(text)),
                );
            }
        }
    }
    if !(s.client.is_empty() && s.server.is_empty() && s.shared.is_empty()) {
        let message = "scripts: each side's Luau files are compiled and their `require`s resolved when the scripts are \
                       loaded";
        c.push(Severity::Note, MANIFEST_FILE, m.positions.scripts, message);
    }
    permission_notes(c, m);
    let unnamed: Vec<&str> = files.iter().copied().filter(|f| !named.contains(f)).collect();
    for f in unnamed.iter().take(MAX_UNREFERENCED_SHOWN) {
        c.push(Severity::Warning, f, (0, 0), UNNAMED);
    }
    if unnamed.len() > MAX_UNREFERENCED_SHOWN {
        let message = format!("{} more files named by nothing", unnamed.len() - MAX_UNREFERENCED_SHOWN);
        c.push(Severity::Warning, "", (0, 0), message);
    }
    c.names = named;
}

pub const UNNAMED: &str = "named by no entry, pattern or textures.toml (packed anyway)";

fn root_document(f: &str) -> bool {
    if f.contains('/') {
        return false;
    }
    let (stem, ext) = f.rsplit_once('.').map_or((f, None), |(s, e)| (s, Some(e)));
    let ext_ok = ext.is_none_or(|e| e.eq_ignore_ascii_case("txt") || e.eq_ignore_ascii_case("md"));
    const NAMES: [&str; 7] = ["README", "LICENSE", "LICENCE", "COPYING", "NOTICE", "CREDITS", "CHANGELOG"];
    ext_ok && NAMES.iter().any(|n| stem.eq_ignore_ascii_case(n))
}

fn rule_names(names: &mut Names, tree: &PackageTree, settings: &BTreeMap<String, Arc<FolderSettings>>) {
    names.add(MANIFEST_FILE, Naming::rule(names::MANIFEST));
    for dir in settings.keys() {
        let file = if dir.is_empty() { SETTINGS_FILE.to_string() } else { format!("{dir}/{SETTINGS_FILE}") };
        names.add(file, Naming::rule(names::TEXTURE_SETTINGS));
    }
    for (f, _) in tree.entries().filter(|(_, k)| *k == EntryKind::File) {
        if f == INDEX_FILE {
            names.add(f, Naming::rule(names::INDEX));
        } else if root_document(f) {
            names.add(f, Naming::rule(names::DOCUMENT));
        } else if f.ends_with(".d.luau") {
            names.add(f, Naming::rule(names::DEFINITIONS));
        }
    }
}

fn check_texture(
    c: &mut Checked,
    tree: &PackageTree,
    id: &ContentId,
    f: &str,
    at: (usize, usize),
    settings: &BTreeMap<String, Arc<FolderSettings>>,
    limits: &texture::Limits,
) {
    let (dir, name) = f.rsplit_once('/').unwrap_or(("", f));
    let s = settings.get(dir).map(|s| s.of(name)).unwrap_or_default();
    let decoded = tree
        .read(f, limits.max_file_bytes)
        .map_err(|e| e.to_string())
        .and_then(|bytes| texture::decode_file(f, &bytes, &s, limits).map_err(|e| e.to_string()));
    match decoded {
        Ok(t) => {
            let file = TextureFile {
                file: f.to_string(),
                shape: t.shape,
                kind: t.kind,
                width: t.width(),
                height: t.height(),
                levels: t.levels.iter().map(|l| (l.width, l.height)).collect(),
            };
            c.textures.insert(id.clone(), file);
        }
        Err(e) => c.push(Severity::Error, MANIFEST_FILE, at, format!("{id}: {e}")),
    }
}

fn check_ghost(c: &mut Checked, tree: &PackageTree, id: &ContentId, f: &str, at: (usize, usize)) {
    match crate::package::read_ghost(tree, f) {
        Ok(g) => {
            let samples: Vec<String> = g
                .streams
                .iter()
                .map(|s| format!("{} {}", ssx_core::text::quoted(&String::from_utf8_lossy(&s.tag)), s.count))
                .collect();
            let message = format!(
                "{id}: a ghost replay of {}, score {}, build {}: {}",
                ssx_core::text::quoted(&g.header.gamertag),
                g.header.score,
                g.header.build,
                samples.join(", ")
            );
            c.push(Severity::Note, MANIFEST_FILE, at, message);
        }
        Err(e) => c.push(Severity::Error, MANIFEST_FILE, at, format!("{id}: {e}")),
    }
}

fn check_record(c: &mut Checked, tree: &PackageTree, f: &str) {
    match tree.read(f, MAX_RECORD_BYTES).map_err(|e| (0, 0, e.to_string())).and_then(|b| parse_record_at(&b)) {
        Ok(_) => {}
        Err((line, column, message)) => c.push(Severity::Error, f, (line, column), message),
    }
}

#[cfg(test)]
mod id_tests;
#[cfg(test)]
mod tests;
