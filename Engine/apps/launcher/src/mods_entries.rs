use ssx_modindex::{Category, Contains, Index, Media, Need, Online, Project, ProjectType, Version};

pub const OPEN_LICENCES: [&str; 20] = [
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "MPL-2.0",
    "GPL-2.0",
    "GPL-3.0",
    "LGPL-2.1",
    "LGPL-3.0",
    "AGPL-3.0",
    "Unlicense",
    "0BSD",
    "Zlib",
    "CC0-1.0",
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "EUPL-1.2",
    "BSL-1.0",
    "OFL-1.1",
];

pub const PAGE_SIZE: usize = 20;
pub const SHORT: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub repo: String,
    pub kind: ProjectType,
    pub title: String,
    pub summary: String,
    pub authors: Vec<String>,
    pub contains: Vec<Contains>,
    pub online: Online,
    pub needs: Vec<Need>,
    pub categories: Vec<Category>,
    pub open: bool,
    pub downloads: u64,
    pub updated: String,
    pub published: String,
    pub version: String,
    pub icon: Option<Media>,
    pub thumb: Option<Media>,
}

pub fn latest(p: &Project) -> Option<&Version> {
    p.newest(ssx_modindex::Channel::Release).or_else(|| p.versions.first())
}

pub fn newer_beta(p: &Project) -> Option<&Version> {
    let latest = latest(p)?;
    let newer = p.versions.iter().find(|v| v.channel == ssx_modindex::Channel::Beta && v.date > latest.date)?;
    (newer != latest).then_some(newer)
}

impl Entry {
    pub fn of(p: &Project) -> Self {
        let v = latest(p);
        let authors = if p.authors.is_empty() {
            vec![p.owner.login.clone()]
        } else {
            p.authors.iter().take(8).cloned().collect()
        };
        Entry {
            name: p.name.clone(),
            repo: p.repo.full_name.clone(),
            kind: p.kind,
            title: p.title.clone(),
            summary: p.summary.clone(),
            authors,
            contains: v.map(|v| v.contains.clone()).unwrap_or_default(),
            online: v.map(|v| v.online).unwrap_or(Online::Looks),
            needs: v.map(|v| v.needs.clone()).unwrap_or_default(),
            categories: p.categories.clone(),
            open: p.licence.as_deref().is_some_and(|l| OPEN_LICENCES.contains(&l)),
            downloads: p.downloads,
            updated: p.updated.clone(),
            published: p.published.clone(),
            version: v.map(|v| v.version.clone()).unwrap_or_default(),
            icon: p.icon.clone(),
            thumb: p.gallery.first().map(|g| g.thumb.clone()),
        }
    }
}

pub fn entries(index: &Index) -> Vec<Entry> {
    index.projects.iter().map(Entry::of).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    Relevance,
    #[default]
    Downloads,
    Updated,
    Newest,
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::Relevance, Self::Downloads, Self::Updated, Self::Newest];

    pub fn label(self) -> &'static str {
        match self {
            Self::Relevance => "Relevance",
            Self::Downloads => "Downloads",
            Self::Updated => "Recently updated",
            Self::Newest => "Newest",
        }
    }

    pub fn order(self) -> &'static str {
        match self {
            Self::Relevance => "best match first",
            Self::Downloads => "most downloaded first",
            Self::Updated => "recently updated first",
            Self::Newest => "newest first",
        }
    }

    pub fn used(chosen: Option<Self>, query: &Query) -> Self {
        chosen.unwrap_or(if query.q.is_empty() { Self::Downloads } else { Self::Relevance })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    List,
    Gallery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Contains,
    Categories,
    Without,
    Online,
    Open,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub q: String,
    pub contains: Vec<Contains>,
    pub online: Option<Online>,
    pub without: Vec<Need>,
    pub categories: Vec<Category>,
    pub open: bool,
}

impl Query {
    pub fn filtered(&self) -> bool {
        !self.q.is_empty()
            || !self.contains.is_empty()
            || self.online.is_some()
            || !self.without.is_empty()
            || !self.categories.is_empty()
            || self.open
    }

    pub fn clear(&mut self) {
        *self = Query::default();
    }
}

pub fn score(e: &Entry, q: &str) -> u64 {
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(str::to_string).collect();
    if words.is_empty() {
        return 1;
    }
    let title = e.title.to_lowercase();
    let name = e.name.to_lowercase();
    let authors = e.authors.join(" ").to_lowercase();
    let mut rest = vec![e.summary.clone()];
    rest.extend(e.categories.iter().map(|c| category_label(*c).to_string()));
    rest.extend(e.contains.iter().map(|c| contains_label(*c).to_string()));
    rest.push(type_info(e.kind).0.to_string());
    let rest = rest.join(" ").to_lowercase();
    let mut total = 0;
    for w in &words {
        let mut s = 0;
        if title.starts_with(w.as_str()) {
            s += 8;
        } else if title.contains(w.as_str()) {
            s += 5;
        }
        if name.contains(w.as_str()) {
            s += 4;
        }
        if authors.contains(w.as_str()) {
            s += 3;
        }
        if rest.contains(w.as_str()) {
            s += 1;
        }
        if s == 0 {
            return 0;
        }
        total += s;
    }
    total
}

pub fn passes(e: &Entry, q: &Query, skip: Option<Group>) -> bool {
    if skip != Some(Group::Contains) && !q.contains.iter().all(|c| e.contains.contains(c)) {
        return false;
    }
    if skip != Some(Group::Categories) && !q.categories.iter().all(|c| e.categories.contains(c)) {
        return false;
    }
    if skip != Some(Group::Without) && q.without.iter().any(|n| e.needs.contains(n)) {
        return false;
    }
    if skip != Some(Group::Online) && q.online.is_some_and(|o| e.online != o) {
        return false;
    }
    if skip != Some(Group::Open) && q.open && !e.open {
        return false;
    }
    true
}

pub fn sort_hits(hits: &mut [(usize, u64)], entries: &[Entry], sort: Sort) {
    hits.sort_by(|&(a, sa), &(b, sb)| {
        let (ea, eb) = (&entries[a], &entries[b]);
        let by = match sort {
            Sort::Relevance => sb.cmp(&sa).then_with(|| eb.downloads.cmp(&ea.downloads)),
            Sort::Downloads => eb.downloads.cmp(&ea.downloads),
            Sort::Updated => eb.updated.cmp(&ea.updated),
            Sort::Newest => eb.published.cmp(&ea.published),
        };
        by.then_with(|| ea.name.cmp(&eb.name))
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageItem {
    Number(usize),
    Gap,
}

pub fn page_list(page: usize, count: usize) -> Vec<PageItem> {
    let mut out = Vec::new();
    for n in 1..=count {
        if n == 1 || n == count || n.abs_diff(page) <= 1 {
            out.push(PageItem::Number(n));
        } else if out.last() != Some(&PageItem::Gap) {
            out.push(PageItem::Gap);
        }
    }
    out
}

pub fn fmt_count(n: u64) -> String {
    if n >= 1_000_000 {
        let millions = n as f64 / 1_000_000.0;
        let text = if n >= 10_000_000 { format!("{millions:.0}M") } else { format!("{millions:.1}M") };
        return text.replace(".0M", "M");
    }
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn fmt_date(iso: &str) -> String {
    let (year, month, day) = (iso.get(0..4), iso.get(5..7), iso.get(8..10));
    let (Some(year), Some(month), Some(day)) = (year, month, day) else { return iso.to_string() };
    let month = month.parse::<usize>().ok().and_then(|m| MONTHS.get(m.saturating_sub(1)));
    let day = day.parse::<u32>().unwrap_or(0);
    match month {
        Some(month) => format!("{day} {month} {year}"),
        None => iso.to_string(),
    }
}

pub fn by_line(authors: &[String]) -> String {
    match authors.len() {
        0 => String::new(),
        1 => authors[0].clone(),
        2 => format!("{} and {}", authors[0], authors[1]),
        n => format!("{}, {} and {} more", authors[0], authors[1], n - 2),
    }
}

pub fn type_info(t: ProjectType) -> (&'static str, &'static str, Option<&'static str>) {
    match t {
        ProjectType::Mod => ("Mod", "Mods", None),
        ProjectType::Map => ("Map", "Maps", Some("maps")),
        ProjectType::Gamemode => ("Gamemode", "Gamemodes", Some("gamemodes")),
        ProjectType::Script => ("Script", "Scripts", Some("scripts")),
        ProjectType::Library => ("Library", "Libraries", Some("libraries")),
    }
}

pub fn type_tabs() -> Vec<(ProjectType, &'static str)> {
    ProjectType::ALL.iter().filter_map(|&t| type_info(t).2.map(|_| (t, type_info(t).1))).collect()
}

fn contains_label(c: Contains) -> &'static str {
    match c {
        Contains::Riders => "Riders",
        Contains::Boards => "Boards",
        Contains::Gear => "Gear",
        Contains::Textures => "Textures",
        Contains::Props => "Props and models",
        Contains::Animations => "Animations",
        Contains::Tricks => "Tricks",
        Contains::Maps => "Maps",
        Contains::Gamemodes => "Gamemodes",
        Contains::Events => "Events and drops",
        Contains::Tuning => "Ride tuning",
        Contains::Skies => "Skies and lighting",
        Contains::Postfx => "Post-FX",
        Contains::Particles => "Particles",
        Contains::Sounds => "Sounds",
        Contains::Music => "Music",
        Contains::Movies => "Movies",
        Contains::Menus => "Menus",
        Contains::Fonts => "Fonts",
        Contains::Translations => "Translations",
        Contains::Markers => "Markers",
        Contains::Scripts => "Scripts",
    }
}

fn need_label(n: Need) -> &'static str {
    match n {
        Need::ClientScripts => "Client scripts",
        Need::ShaderCode => "Shader code",
        Need::Actionscript => "ActionScript menus",
    }
}

fn online_label(o: Online) -> &'static str {
    match o {
        Online::Looks => "Looks only",
        Online::Ride => "Changes the ride",
    }
}

fn category_label(c: Category) -> &'static str {
    match c {
        Category::Cosmetic => "Cosmetic",
        Category::Overhaul => "Overhaul",
        Category::QualityOfLife => "Quality of life",
        Category::Realism => "Realism",
        Category::Fun => "Fun",
        Category::Competitive => "Competitive",
        Category::Soundtrack => "Soundtrack",
        Category::Translation => "Translation",
        Category::Accessibility => "Accessibility",
        Category::Utility => "Utility",
    }
}

pub fn contains_options() -> Vec<(Contains, &'static str)> {
    Contains::ALL.iter().map(|&c| (c, contains_label(c))).collect()
}

pub fn need_options() -> Vec<(Need, &'static str)> {
    Need::ALL.iter().map(|&n| (n, need_label(n))).collect()
}

pub fn online_options() -> Vec<(Online, &'static str)> {
    Online::ALL.iter().map(|&o| (o, online_label(o))).collect()
}

pub fn category_options() -> Vec<(Category, &'static str)> {
    Category::ALL.iter().map(|&c| (c, category_label(c))).collect()
}

pub fn tags(e: &Entry, max: usize) -> Vec<String> {
    let mut parts = Vec::new();
    if e.kind != ProjectType::Mod {
        parts.push(type_info(e.kind).0.to_string());
    }
    let contains: Vec<&Contains> = e
        .contains
        .iter()
        .filter(|c| {
            !(e.kind == ProjectType::Map && **c == Contains::Maps)
                && !(e.kind == ProjectType::Gamemode && **c == Contains::Gamemodes)
        })
        .collect();
    for c in contains.iter().take(max) {
        parts.push(contains_label(**c).to_string());
    }
    if contains.len() > max {
        parts.push(format!("+{}", contains.len() - max));
    }
    parts.push(online_label(e.online).to_string());
    parts
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counted<T> {
    pub value: T,
    pub count: usize,
}

pub fn counts(all: &[&Entry], scored: &[&Entry], query: &Query) -> Counts {
    let count_if = |group: Group, has: &dyn Fn(&Entry) -> bool| -> usize {
        scored.iter().filter(|e| passes(e, query, Some(group)) && has(e)).count()
    };
    let has_any = |has: &dyn Fn(&Entry) -> bool| all.iter().any(|e| has(e));
    let mut contains: Vec<Counted<Contains>> = contains_options()
        .into_iter()
        .filter(|&(c, _)| has_any(&|e| e.contains.contains(&c)))
        .map(|(c, _)| Counted { value: c, count: count_if(Group::Contains, &|e| e.contains.contains(&c)) })
        .collect();
    contains.sort_by(|a, b| {
        let base = |o: &Counted<Contains>| all.iter().filter(|e| e.contains.contains(&o.value)).count();
        base(b).cmp(&base(a))
    });
    Counts {
        contains,
        online: online_options()
            .into_iter()
            .map(|(o, _)| Counted { value: o, count: count_if(Group::Online, &|e| e.online == o) })
            .collect(),
        without: need_options()
            .into_iter()
            .map(|(n, _)| Counted { value: n, count: count_if(Group::Without, &|e| e.needs.contains(&n)) })
            .collect(),
        categories: category_options()
            .into_iter()
            .filter(|&(c, _)| has_any(&|e| e.categories.contains(&c)))
            .map(|(c, _)| Counted { value: c, count: count_if(Group::Categories, &|e| e.categories.contains(&c)) })
            .collect(),
        open: count_if(Group::Open, &|e| e.open),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub contains: Vec<Counted<Contains>>,
    pub online: Vec<Counted<Online>>,
    pub without: Vec<Counted<Need>>,
    pub categories: Vec<Counted<Category>>,
    pub open: usize,
}

#[cfg(test)]
mod tests;
