use eframe::egui::{self, Context, Event, Id, Key, Modifiers, RawInput, Rect, Sense, Ui, pos2, vec2};
use ssx_modindex::{
    Asset, Category, Changes, Channel, Checked, Contains, GalleryImage, Links, Media, Need, Online, Owner, Project,
    ProjectType, Repo, Version,
};

use super::Primary;
use super::list::{self, Asked, Pick, ResultsView, Shown, SideView};
use super::parts::{self, ListState};
use super::project::{self, Page};
use crate::markdown;
use crate::mods_browse::{InstalledState, ProjectState, ProjectTab};
use crate::mods_entries::{self, Entry, Query, View};
use crate::ui::css;
use crate::ui::nav::{self, Dir, Pass};
use crate::ui::settings::table::Button;
use crate::ui::theme;

const SCREEN: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1280.0, 900.0) };
const BODY: Rect = Rect { min: pos2(56.0, 200.0), max: pos2(1224.0, 860.0) };

fn ctx() -> Context {
    let ctx = Context::default();
    theme::install(&ctx);
    ctx.run_ui(RawInput::default(), |_| {}).drop_without_applying_deltas();
    ctx
}

fn entry(i: usize, kind: ProjectType) -> Entry {
    Entry {
        name: format!("neon-board-{i}"),
        repo: format!("someone/neon-board-{i}"),
        kind,
        title: format!("Neon board {i}"),
        summary: "Elise's first board in neon green, and a trick counter on the screen while you ride.".into(),
        authors: vec!["Someone".into()],
        contains: vec![Contains::Boards, Contains::Textures],
        online: Online::Looks,
        needs: Vec::new(),
        categories: vec![Category::Cosmetic],
        open: true,
        downloads: 3,
        updated: "2026-11-25T12:00:00Z".into(),
        published: "2026-10-30T12:00:00Z".into(),
        version: "1.0.0".into(),
        icon: None,
        thumb: None,
    }
}

fn list_views(n: usize, view: View) -> (SideView, ResultsView) {
    let entries: Vec<Entry> =
        (0..n).map(|i| entry(i, if i == 0 { ProjectType::Map } else { ProjectType::Mod })).collect();
    let all: Vec<&Entry> = entries.iter().collect();
    let query = Query::default();
    let side = SideView {
        counts: mods_entries::counts(&all, &all, &query),
        types: vec![(None, n), (Some(ProjectType::Mod), n - 1), (Some(ProjectType::Map), 1)],
        query,
        kind: None,
        show_more: false,
    };
    let shown = entries
        .into_iter()
        .map(|entry| Shown {
            entry,
            picture: None,
            state: InstalledState::No,
            action: Some((Button::new("Install v1.0.0"), "1.0.0".to_owned())),
        })
        .collect();
    let found = ResultsView {
        total: n + mods_entries::PAGE_SIZE,
        pages: 2,
        page: 1,
        noun: "mods".to_owned(),
        sort: mods_entries::Sort::ALL[0],
        view,
        filtered: true,
        listed: true,
        shown,
    };
    (side, found)
}

fn key(key: Key) -> Vec<Event> {
    let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    vec![event(true), event(false)]
}

fn crumb(ui: &mut Ui) {
    let rect = Rect::from_min_size(pos2(BODY.left(), BODY.top() - 40.0), vec2(90.0, 21.0));
    ui.interact(rect, Id::new("test crumb"), Sense::click());
}

struct Frame<T> {
    controls: Vec<nav::Control>,
    asked: Vec<T>,
}

fn frame<T>(ctx: &Context, events: Vec<Event>, mut draw: impl FnMut(&mut Ui) -> T) -> Frame<T> {
    let mut out = Frame { controls: Vec::new(), asked: Vec::new() };
    let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
    let output = ctx.run_ui(input, |ui| {
        out.asked.push(draw(ui));
        let layers: Vec<egui::LayerId> = ui.ctx().viewport(|v| v.this_pass.widgets.layer_ids().collect());
        out.controls =
            layers.into_iter().flat_map(|layer| nav::controls(ui.ctx(), Pass::This, layer, Rect::EVERYTHING)).collect();
    });
    output.drop_without_applying_deltas();
    out
}

fn list_frame(ctx: &Context, events: Vec<Event>, view: View) -> Frame<(Option<Pick>, Asked)> {
    let (side, found) = list_views(4, view);
    frame(ctx, events, |ui| {
        let mut q = String::new();
        list::list_page(ui, BODY, (&side, &mut q), &found, &mut ListState::default())
    })
}

fn reached(all: &[nav::Control], area: Rect) -> usize {
    let mut reached: Vec<Id> = nav::first(all.iter().copied(), area).into_iter().collect();
    let mut at = 0;
    while at < reached.len() {
        let id = reached[at];
        at += 1;
        let Some(&from) = all.iter().find(|c| c.id == id) else { continue };
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            if let Some(to) = nav::next(from, dir, all.iter().copied().filter(|c| c.id != id))
                && !reached.contains(&to)
            {
                reached.push(to);
            }
        }
    }
    reached.len()
}

fn assert_all_reached(name: &str, all: &[nav::Control], area: Rect) {
    assert!(all.len() >= 2, "{name}: only {} controls laid out", all.len());
    let n = reached(all, area);
    assert_eq!(n, all.len(), "{name}: only {n} of the {} controls can be reached from the first", all.len());
}

#[test]
fn the_page_takes_the_keys_and_enter_presses_its_controls() {
    let ctx = ctx();
    let first = list_frame(&ctx, Vec::new(), View::List);
    let all = &first.controls;
    assert!(all.len() >= 20, "{} controls: {all:?}", all.len());
    let start = nav::first(all.iter().copied(), BODY).expect("the page has a first control");
    let at = all.iter().find(|c| c.id == start).expect("found").rect;
    let top = all.iter().map(|c| c.rect.top()).reduce(f32::min).expect("controls");
    assert!((at.top() - top).abs() < 0.5, "the first control is the page's topmost");
    let map = Id::new(("mods type", Some(ProjectType::Map)));
    ctx.memory_mut(|m| m.request_focus(map));
    list_frame(&ctx, Vec::new(), View::List);
    assert_eq!(ctx.memory(|m| m.focused()), Some(map), "the type took the keys");
    let pressed = list_frame(&ctx, key(Key::Enter), View::List);
    assert!(
        pressed.asked.iter().any(|(p, _)| matches!(p, Some(Pick::Kind(Some(ProjectType::Map))))),
        "Enter did not press the type"
    );
    let row = Id::new(("mod-row", "neon-board-1")).with("open");
    ctx.memory_mut(|m| m.request_focus(row));
    list_frame(&ctx, Vec::new(), View::List);
    assert_eq!(ctx.memory(|m| m.focused()), Some(row), "the row took the keys");
    let opened = list_frame(&ctx, key(Key::Enter), View::List);
    assert!(
        opened.asked.iter().any(|(_, a)| a.open.as_deref() == Some("neon-board-1")),
        "Enter did not open the row's page"
    );
}

fn version(v: &str, channel: Channel) -> Version {
    Version {
        version: v.into(),
        channel,
        api: 1,
        date: "2026-11-25T12:00:00Z".into(),
        asset: Asset {
            url: format!("https://github.com/someone/neon-board/releases/download/v{v}/neon-board.zip"),
            size: 1828,
            sha256: [7; 32],
        },
        contains: vec![Contains::Boards],
        online: Online::Ride,
        needs: vec![Need::ClientScripts],
        requires: Vec::new(),
        changes: Changes { replaces: 1, adds: 0, patches: 0 },
        checked: Checked { with: "0.4.0".into(), warnings: 0 },
        downloads: 12,
    }
}

fn a_project() -> Project {
    let shot = |i: usize| GalleryImage {
        image: Media { file: format!("{}.webp", format!("a{i}").repeat(32)), width: 1600, height: 900 },
        thumb: Media { file: format!("{}.webp", format!("b{i}").repeat(32)), width: 640, height: 360 },
        caption: format!("Sam, picture {}", i + 1),
    };
    Project {
        name: "neon-board".into(),
        kind: ProjectType::Mod,
        title: "Neon board".into(),
        summary: "Elise's first board in neon green.".into(),
        description: "A board.\n\nIn neon.".into(),
        authors: vec!["Someone".into()],
        repo: Repo { id: 1, full_name: "someone/neon-board".into(), default_branch: "main".into() },
        owner: Owner { login: "polarpixel".into(), id: 2 },
        categories: vec![Category::Cosmetic],
        licence: Some("MIT".into()),
        downloads: 30,
        published: "2026-10-30T12:00:00Z".into(),
        updated: "2026-11-25T12:00:00Z".into(),
        icon: None,
        gallery: (0..3).map(shot).collect(),
        links: Links::default(),
        versions: vec![version("1.1.0", Channel::Beta), version("1.0.0", Channel::Release)],
    }
}

fn a_page(tab: ProjectTab) -> Page {
    let project = a_project();
    let repo = markdown::Repo { full_name: "someone/neon-board", branch: "main" };
    let readme = "# Neon board\n\nRide it, then [open an issue](https://example.com) or read `notes.txt`.\n\n\
                  - one\n- two\n\n```\ncode line\n```\n";
    let state = ProjectState {
        name: project.name.clone(),
        tab,
        lightbox: None,
        readme: Some(markdown::render(readme, repo, 2)),
        notes: vec![("1.0.0".into(), markdown::render("Fixed the [board](https://example.com).", repo, 4))],
        opener: None,
        lightbox_opened: false,
    };
    Page {
        state,
        installed: InstalledState::Version("1.0.0".into()),
        primary: Some(Primary { label: "Installed 1.0.0".into(), enabled: false, version: "1.0.0".into() }),
        follow: Channel::Release,
        tabs: vec![ProjectTab::Overview, ProjectTab::Gallery, ProjectTab::Versions, ProjectTab::Changelog],
        site_note: None,
        icon: None,
        thumbs: vec![None; project.gallery.len()],
        requires: Vec::new(),
        required_by: vec![("trick-counter".into(), "Trick counter".into())],
        project,
    }
}

fn page_frame(ctx: &Context, events: Vec<Event>, tab: ProjectTab) -> Frame<project::Asked> {
    let page = a_page(tab);
    frame(ctx, events, |ui| {
        crumb(ui);
        project::page_body(ui, BODY, &page)
    })
}

fn lightbox_frames(ctx: &Context) -> [Frame<project::LightboxOut>; 2] {
    let p = a_project();
    let sizing = frame(ctx, Vec::new(), |ui| project::lightbox(ui.ctx(), &p, 0, None, true));
    [sizing, frame(ctx, Vec::new(), |ui| project::lightbox(ui.ctx(), &p, 0, None, true))]
}

#[test]
fn every_control_of_the_pages_is_reachable_from_the_first() {
    let ctx = ctx();
    for view in [View::List, View::Gallery] {
        let f = list_frame(&ctx, Vec::new(), view);
        assert_all_reached(&format!("the list, {view:?}"), &f.controls, BODY);
    }
    for tab in [ProjectTab::Overview, ProjectTab::Gallery, ProjectTab::Versions, ProjectTab::Changelog] {
        let f = page_frame(&ctx, Vec::new(), tab);
        assert_all_reached(&format!("a project's page, {tab:?}"), &f.controls, BODY);
    }
    let [sizing, f] = lightbox_frames(&ctx);
    assert!(sizing.asked.iter().all(|o| !o.took), "nothing takes the keys in the sizing pass");
    assert!(f.asked.iter().any(|o| o.took), "the large picture's Close took the keys");
    let close = Id::new("mods lightbox close");
    assert_eq!(ctx.memory(|m| m.focused()), Some(close));
    assert_eq!(f.controls.len(), 4, "Previous, Next, Open in browser and Close: {:?}", f.controls);
    assert_all_reached("the large picture view", &f.controls, Rect::EVERYTHING);
}

fn dumped_page(ctx: &Context, tab: ProjectTab) -> Vec<css::Element> {
    css::start_dump(ctx);
    let page = a_page(tab);
    let input = RawInput { screen_rect: Some(SCREEN), ..Default::default() };
    let mut elements = Vec::new();
    let output = ctx.run_ui(input, |ui| {
        css::begin_frame(ui.ctx());
        project::page_body(ui, BODY, &page);
        elements = css::dumped(ui.ctx(), pos2(0.0, 0.0));
    });
    output.drop_without_applying_deltas();
    elements
}

#[test]
fn an_installed_projects_channel_line_reads_its_label_before_its_choice() {
    let ctx = ctx();
    let elements = dumped_page(&ctx, ProjectTab::Overview);
    let find = |path: &str, text: Option<&str>| {
        elements.iter().find(|e| e.path == path && text.is_none_or(|t| e.text.as_deref() == Some(t))).unwrap_or_else(
            || panic!("no {path} {text:?} in {:?}", elements.iter().map(|e| &e.path).collect::<Vec<_>>()),
        )
    };
    let label = find("project.follow", Some("Updates follow"));
    let release = find("seg.span.on", Some("Release"));
    assert!(label.x + label.w + 8.0 <= release.x + 0.5, "the label {label:?} is clear of the choice {release:?}");
    let (label_mid, choice_mid) = (label.y + label.h / 2.0, release.y + release.h / 2.0);
    assert!((label_mid - choice_mid).abs() <= 1.0, "on one line: {label:?} {release:?}");
    assert!(label.x >= BODY.left() && release.x + release.w <= BODY.right());
}

#[test]
fn a_creators_words_stay_in_their_box() {
    let ctx = ctx();
    let ty = css::Type::sans(400, 14.0).line(21.0).anywhere();
    let lines = css::lines(&ctx, "Elise's first board in neon green, and a trick counter on the screen.", &ty, 200.0);
    assert!(lines.len() > 1, "the summary did not wrap: {lines:?}");
    for word in ["board", "counter", "screen"] {
        assert!(lines.iter().any(|l| l.contains(word)), "{word:?} was split across lines: {lines:?}");
    }
    let long = "supercalifragilisticexpialidocious".repeat(4);
    let broken = css::lines(&ctx, &long, &ty, 80.0);
    assert!(broken.len() > 1, "a word wider than its box is broken: {broken:?}");
    for l in &broken {
        assert!(css::width(&ctx, l, &ty) <= 80.0, "{l:?} is wider than its box");
    }
    assert_eq!(broken.concat(), long, "nothing is lost");
    assert_eq!(css::lines(&ctx, &long, &css::Type::sans(400, 14.0), 80.0), std::slice::from_ref(&long));
    let mut page = a_page(ProjectTab::Overview);
    page.project.links.wiki = Some(format!("https://example.com/{}", "w".repeat(120)));
    css::start_dump(&ctx);
    let input = RawInput { screen_rect: Some(SCREEN), ..Default::default() };
    let mut elements = Vec::new();
    let output = ctx.run_ui(input, |ui| {
        css::begin_frame(ui.ctx());
        project::page_body(ui, BODY, &page);
        elements = css::dumped(ui.ctx(), pos2(0.0, 0.0));
    });
    output.drop_without_applying_deltas();
    let link = elements
        .iter()
        .find(|e| e.path == "field.link" && e.text.as_deref().is_some_and(|t| t.contains("www")))
        .expect("the wiki's link is drawn");
    let panel = elements
        .iter()
        .filter(|e| e.path == "panel")
        .find(|p| p.x <= link.x && link.y >= p.y && link.y <= p.y + p.h)
        .expect("the link is in a panel");
    assert!(link.x + link.w <= panel.x + panel.w, "the link {link:?} leaves its panel {panel:?}");
}

#[test]
fn a_rows_long_words_stay_in_the_row_and_its_type_line_wraps() {
    let ctx = ctx();
    let by = format!("by {}", ["Polar Pixel", "Mika R.", "Edge Carver", "Nori"].repeat(8).join(", "));
    let warn = format!("damaged, not loaded: {}", "data/xenon/attribdb/dlc_paid_mnt_eddie.vlt ".repeat(5));
    let button = Button::new("Install v1.2.0");
    let text = crate::ui::parts::RowText {
        tile: "NB",
        picture: None,
        title: "Neon board with a title long enough to give way",
        by: &by,
        version: "1.2.0",
        ty: "Mod",
        rest: " \u{b7} Boards \u{b7} Textures \u{b7} Scripts \u{b7} Looks only \u{b7} 12,340 downloads",
        warn: &warn,
        switch: None,
        enabled: true,
        action: Some(&button),
        more: true,
        open: true,
    };
    let width = 600.0;
    let h = crate::ui::parts::row_h(&ctx, true, width, &text);
    assert!(h > 64.0, "the row grows with its wrapped type line: {h}");
    let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(width, h));
    css::start_dump(&ctx);
    let input = RawInput { screen_rect: Some(SCREEN), ..Default::default() };
    let mut elements = Vec::new();
    let output = ctx.run_ui(input, |ui| {
        css::begin_frame(ui.ctx());
        crate::ui::parts::row(ui, Id::new("row"), rect, true, &text);
        elements = css::dumped(ui.ctx(), pos2(0.0, 0.0));
    });
    output.drop_without_applying_deltas();
    let find = |path: &str| elements.iter().find(|e| e.path == path).unwrap_or_else(|| panic!("{path} is drawn"));
    let t = find("t");
    for path in ["t.b", "t.by", "t.v", "t.div"] {
        let e = find(path);
        assert!(e.x >= t.x && e.x + e.w <= t.x + t.w + 0.5, "{path} {e:?} leaves the text's box {t:?}");
        assert!(e.y >= rect.min.y && e.y + e.h <= rect.max.y, "{path} {e:?} leaves the row {rect:?}");
    }
    assert!(find("t.div").h > 2.0 * 15.0, "the type line wraps onto several lines: {:?}", find("t.div"));
    let title = find("t.b");
    assert!(
        (t.w / 2.0 - 28.0..=t.w / 2.0 + 0.5).contains(&title.w),
        "the title keeps half the box: {title:?} in {t:?}"
    );
}

#[test]
fn the_keys_stay_on_a_section_turned_on() {
    let ctx = ctx();
    let gallery = Id::new("mods sections").with(1);
    for _ in 0..2 {
        frame(&ctx, Vec::new(), |ui| {
            crumb(ui);
            ui.ctx().memory_mut(|m| m.request_focus(gallery));
            project::page_body(ui, BODY, &a_page(ProjectTab::Overview))
        });
    }
    assert_eq!(ctx.memory(|m| m.focused()), Some(gallery), "the part had the keys");
    let mut kept = Vec::new();
    for _ in 0..2 {
        let f = frame(&ctx, Vec::new(), |ui| {
            crumb(ui);
            let before = ui.ctx().memory(|m| m.focused());
            let asked = project::page_body(ui, BODY, &a_page(ProjectTab::Gallery));
            kept.push(nav::keep(ui.ctx(), before));
            asked
        });
        assert!(f.controls.iter().any(|c| c.id == gallery), "the chosen part takes the keys");
    }
    assert_eq!(kept.last(), Some(&nav::Kept::As), "nothing parked: the focus stayed");
    assert_eq!(ctx.memory(|m| m.focused()), Some(gallery), "the section's part kept the keys");
    let f = page_frame(&ctx, Vec::new(), ProjectTab::Gallery);
    let at = *f.controls.iter().find(|c| c.id == gallery).expect("the chosen part is a control");
    let others = f.controls.iter().copied().filter(|c| c.id != gallery);
    let next = nav::next(at, Dir::Down, others).expect("a control under the sections");
    let below = f.controls.iter().find(|c| c.id == next).map(|c| c.rect).expect("it is drawn");
    let at = at.rect;
    assert!(below.top() > at.bottom() && below.top() < at.bottom() + 120.0, "{below:?} is not just under {at:?}");
}

#[test]
fn every_part_of_a_seg_takes_the_keys_and_the_chosen_one_changes_nothing() {
    let ctx = ctx();
    let id = Id::new("test seg");
    let draw = |ui: &mut Ui| parts::seg(ui, id, pos2(300.0, 300.0), &["One", "Two", "Three"], Some(0));
    for (part, picked) in [(0, None), (1, Some(1)), (2, Some(2))] {
        for _ in 0..2 {
            frame(&ctx, Vec::new(), |ui| {
                ui.ctx().memory_mut(|m| m.request_focus(id.with(part)));
                draw(ui)
            });
        }
        let f = frame(&ctx, key(Key::Enter), draw);
        assert_eq!(f.asked.first().copied().flatten(), picked, "Enter on part {part}");
        assert_eq!(ctx.memory(|m| m.focused()), Some(id.with(part)), "part {part} kept the keys");
        let parts: Vec<Id> = f.controls.iter().map(|c| c.id).collect();
        assert_eq!(parts, vec![id.with(0), id.with(1), id.with(2)], "every part is a control");
    }
    let last = frame(&ctx, Vec::new(), draw).controls[2].rect;
    let (beside, under) = (Id::new("beside the bar"), Id::new("under the last part"));
    let f = frame(&ctx, Vec::new(), |ui| {
        let bar = draw(ui);
        ui.interact(Rect::from_min_max(pos2(50.0, 345.0), pos2(200.0, 375.0)), beside, Sense::click());
        ui.interact(Rect::from_min_max(pos2(last.left(), 390.0), pos2(last.right(), 420.0)), under, Sense::click());
        bar
    });
    let at = |i: usize| *f.controls.iter().find(|c| c.id == id.with(i)).expect("drawn");
    let others = |i: usize| f.controls.iter().copied().filter(move |c| c.id != id.with(i));
    assert_eq!(nav::next(at(0), Dir::Right, others(0)), Some(id.with(1)));
    assert_eq!(nav::next(at(2), Dir::Left, others(2)), Some(id.with(1)));
    assert!(at(0).row.contains_rect(at(2).rect), "the parts' row is the bar: {:?}", at(0).row);
    for part in 0..3 {
        assert_eq!(nav::next(at(part), Dir::Down, others(part)), Some(under), "Down from part {part}");
    }
}
