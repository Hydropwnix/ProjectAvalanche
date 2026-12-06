use ssx_modindex::{Category, Channel, Contains, Media, Need, Online, Owner, Project, ProjectType, Repo, Version};

use super::*;

fn entry(name: &str, title: &str, summary: &str, downloads: u64) -> Entry {
    Entry {
        name: name.into(),
        repo: format!("someone/{name}"),
        kind: ProjectType::Mod,
        title: title.into(),
        summary: summary.into(),
        authors: vec!["Someone".into()],
        contains: Vec::new(),
        online: Online::Looks,
        needs: Vec::new(),
        categories: Vec::new(),
        open: true,
        downloads,
        updated: "2026-11-25T12:00:00Z".into(),
        published: "2026-10-30T12:00:00Z".into(),
        version: "1.0.0".into(),
        icon: None,
        thumb: None,
    }
}

#[test]
fn the_score_weighs_title_name_author_and_the_rest_as_the_site_does() {
    let e = entry("neon-board", "Neon board", "Elise's first board in neon green.", 10);
    assert_eq!(score(&e, ""), 1, "no words: every entry");
    assert_eq!(score(&e, "  "), 1, "whitespace only: every entry");
    assert_eq!(score(&e, "neon"), 13);
    assert_eq!(score(&e, "board"), 10);
    assert_eq!(score(&e, "someone"), 3, "the author");
    assert_eq!(score(&e, "elise"), 1, "the summary, through the rest");
    assert_eq!(score(&e, "neon elise"), 14, "every word must be found, their scores summed");
    assert_eq!(score(&e, "neon nothing"), 0, "one word missing: no hit");
    let mut map = entry("whiteout-ridge", "Whiteout Ridge", "", 1);
    map.kind = ProjectType::Map;
    assert_eq!(score(&map, "map"), 1, "the type's word is in the rest");
    map.contains = vec![Contains::Markers];
    assert_eq!(score(&map, "markers"), 1, "a contents label is");
}

#[test]
fn the_filters_combine_as_the_groups_say() {
    let mut e = entry("a", "A", "", 1);
    e.contains = vec![Contains::Boards, Contains::Textures];
    e.categories = vec![Category::Cosmetic];
    e.needs = vec![Need::ClientScripts];
    e.online = Online::Ride;
    e.open = false;
    let mut q = Query::default();
    assert!(passes(&e, &q, None), "an empty query passes everything");
    q.contains = vec![Contains::Boards];
    assert!(passes(&e, &q, None));
    q.contains.push(Contains::Scripts);
    assert!(!passes(&e, &q, None), "every selected content is needed");
    assert!(passes(&e, &q, Some(Group::Contains)), "skipped for its own count");
    q = Query { categories: vec![Category::Cosmetic, Category::Fun], ..Query::default() };
    assert!(!passes(&e, &q, None), "every category");
    q = Query { without: vec![Need::ClientScripts], ..Query::default() };
    assert!(!passes(&e, &q, None), "a left-out need refuses it");
    q = Query { online: Some(Online::Looks), ..Query::default() };
    assert!(!passes(&e, &q, None));
    q = Query { open: true, ..Query::default() };
    assert!(!passes(&e, &q, None), "no open licence");
    assert!(passes(&e, &q, Some(Group::Open)));
}

#[test]
fn the_sorts_and_their_ties_are_the_sites() {
    let mut list =
        vec![entry("b", "B", "", 10), entry("a", "A", "", 10), entry("c", "C", "", 30), entry("d", "D", "", 5)];
    for e in &mut list {
        e.updated = match e.name.as_str() {
            "a" => "2026-11-01T12:00:00Z",
            "b" => "2026-11-25T12:00:00Z",
            "c" => "2026-11-25T12:00:00Z",
            _ => "2026-11-20T12:00:00Z",
        }
        .into();
        e.published = match e.name.as_str() {
            "a" => "2026-10-30T12:00:00Z",
            "b" => "2026-10-30T12:00:00Z",
            "c" => "2026-12-01T12:00:00Z",
            _ => "2026-11-15T12:00:00Z",
        }
        .into();
    }
    let names = |sort: Sort| {
        let mut hits: Vec<(usize, u64)> = list.iter().enumerate().map(|(i, _)| (i, 1)).collect();
        sort_hits(&mut hits, &list, sort);
        hits.iter().map(|&(i, _)| list[i].name.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(names(Sort::Downloads), ["c", "a", "b", "d"], "downloads, the name breaking the tie");
    assert_eq!(names(Sort::Updated), ["b", "c", "d", "a"], "newest update first, the name breaking the tie");
    assert_eq!(names(Sort::Newest), ["c", "d", "a", "b"], "by publication, the name breaking the tie");
    let mut hits: Vec<(usize, u64)> = vec![(0, 3), (1, 9), (2, 3), (3, 1)];
    sort_hits(&mut hits, &list, Sort::Relevance);
    assert_eq!(hits.iter().map(|&(i, _)| list[i].name.as_str()).collect::<Vec<_>>(), ["a", "c", "b", "d"]);
}

#[test]
fn the_pager_lists_the_first_the_last_and_the_neighbours() {
    let show = |page: usize, count: usize| {
        page_list(page, count)
            .into_iter()
            .map(|i| match i {
                PageItem::Number(n) => n.to_string(),
                PageItem::Gap => "…".to_string(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(show(1, 1), ["1"]);
    assert_eq!(show(1, 3), ["1", "2", "3"]);
    assert_eq!(show(1, 10), ["1", "2", "…", "10"]);
    assert_eq!(show(5, 10), ["1", "…", "4", "5", "6", "…", "10"]);
    assert_eq!(show(10, 10), ["1", "…", "9", "10"]);
    assert_eq!(show(2, 4), ["1", "2", "3", "4"]);
}

#[test]
fn the_counts_dates_authors_and_tags_read_as_the_site_writes_them() {
    assert_eq!(fmt_count(0), "0");
    assert_eq!(fmt_count(999), "999");
    assert_eq!(fmt_count(1000), "1,000");
    assert_eq!(fmt_count(12_340), "12,340");
    assert_eq!(fmt_count(1_000_000), "1M");
    assert_eq!(fmt_count(1_500_000), "1.5M");
    assert_eq!(fmt_count(9_900_000), "9.9M");
    assert_eq!(fmt_count(10_000_000), "10M");
    assert_eq!(fmt_date("2026-11-25T12:00:00Z"), "25 Nov 2026");
    assert_eq!(fmt_date("2026-01-02T23:59:59.999Z"), "2 Jan 2026");
    assert_eq!(fmt_date("not a date"), "not a date");
    let a = |list: &[&str]| by_line(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(a(&[]), "");
    assert_eq!(a(&["Polar Pixel"]), "Polar Pixel");
    assert_eq!(a(&["Jakub", "Ola"]), "Jakub and Ola");
    assert_eq!(a(&["A", "B", "C", "D"]), "A, B and 2 more");
    let mut map = entry("whiteout-ridge", "Whiteout Ridge", "", 1);
    map.kind = ProjectType::Map;
    map.contains = vec![Contains::Maps, Contains::Markers, Contains::Textures, Contains::Skies];
    map.online = Online::Ride;
    assert_eq!(
        tags(&map, 3),
        ["Map", "Markers", "Textures", "Skies and lighting", "Changes the ride"],
        "maps is left out for a map"
    );
    assert_eq!(tags(&map, 2), ["Map", "Markers", "Textures", "+1", "Changes the ride"]);
    let mut mod_ = entry("x", "X", "", 1);
    mod_.contains = vec![Contains::Boards, Contains::Textures, Contains::Scripts];
    assert_eq!(tags(&mod_, 3), ["Boards", "Textures", "Scripts", "Looks only"], "no type for a mod");
}

fn version(v: &str, channel: Channel, date: &str, downloads: u64) -> Version {
    Version {
        version: v.into(),
        channel,
        api: 1,
        date: date.into(),
        asset: ssx_modindex::Asset {
            url: format!("https://github.com/someone/x/releases/download/v{v}/x.zip"),
            size: 1828,
            sha256: [7; 32],
        },
        contains: vec![Contains::Boards],
        online: Online::Ride,
        needs: vec![Need::ClientScripts],
        requires: Vec::new(),
        changes: ssx_modindex::Changes { replaces: 1, adds: 0, patches: 0 },
        checked: ssx_modindex::Checked { with: "0.4.0".into(), warnings: 0 },
        downloads,
    }
}

fn project(authors: Vec<&str>, licence: Option<&str>, versions: Vec<Version>) -> Project {
    Project {
        name: "neon-board".into(),
        kind: ProjectType::Library,
        title: "Neon board".into(),
        summary: "s".into(),
        description: String::new(),
        authors: authors.into_iter().map(str::to_string).collect(),
        repo: Repo { id: 1, full_name: "someone/neon-board".into(), default_branch: "main".into() },
        owner: Owner { login: "polarpixel".into(), id: 2 },
        categories: vec![Category::Cosmetic],
        licence: licence.map(str::to_string),
        downloads: 30,
        published: "2026-10-30T12:00:00Z".into(),
        updated: "2026-11-25T12:00:00Z".into(),
        icon: None,
        gallery: vec![ssx_modindex::GalleryImage {
            image: Media { file: format!("{}.webp", "aa".repeat(32)), width: 1600, height: 847 },
            thumb: Media { file: format!("{}.webp", "bb".repeat(32)), width: 640, height: 339 },
            caption: "c".into(),
        }],
        links: ssx_modindex::Links::default(),
        versions,
    }
}

#[test]
fn an_entry_is_built_as_the_sites_entry_function_builds_it() {
    let p = project(
        (1..=10).map(|i| format!("author {i}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>(),
        Some("MIT"),
        vec![
            version("1.2.0", Channel::Release, "2026-11-25T12:00:00Z", 100),
            version("1.3.0", Channel::Beta, "2026-11-27T12:00:00Z", 10),
            version("1.0.0", Channel::Release, "2026-10-30T12:00:00Z", 50),
        ],
    );
    let e = Entry::of(&p);
    assert_eq!((e.version.as_str(), e.downloads), ("1.2.0", 30), "the latest release, not the newer beta");
    assert_eq!(e.authors.len(), 8, "eight authors at most");
    assert_eq!((e.open, e.kind, e.online), (true, ProjectType::Library, Online::Ride));
    assert_eq!(e.thumb.as_ref().map(|m| m.width), Some(640));
    assert_eq!(latest(&p).map(|v| v.version.as_str()), Some("1.2.0"));
    assert_eq!(newer_beta(&p).map(|v| v.version.as_str()), Some("1.3.0"));
    let p = project(vec![], Some("Proprietary"), vec![version("1.0.0", Channel::Beta, "2026-10-30T12:00:00Z", 1)]);
    let e = Entry::of(&p);
    assert_eq!(e.authors, ["polarpixel"]);
    assert!(!e.open);
    assert_eq!(e.version, "1.0.0", "no release: the newest version");
}

#[test]
fn the_filter_counts_skip_their_own_group_and_hide_empty_options() {
    let mut a = entry("a", "A", "", 1);
    a.contains = vec![Contains::Boards, Contains::Textures];
    a.categories = vec![Category::Cosmetic];
    a.needs = vec![Need::ClientScripts];
    let mut b = entry("b", "B", "", 2);
    b.contains = vec![Contains::Boards];
    b.categories = vec![Category::Fun];
    b.online = Online::Ride;
    b.open = false;
    let list = [a, b];
    let refs: Vec<&Entry> = list.iter().collect();
    let all = counts(&refs, &refs, &Query::default());
    assert_eq!(
        all.contains.iter().map(|c| (c.value, c.count)).collect::<Vec<_>>(),
        [(Contains::Boards, 2), (Contains::Textures, 1)]
    );
    assert_eq!(
        all.categories.iter().map(|c| (c.value, c.count)).collect::<Vec<_>>(),
        [(Category::Cosmetic, 1), (Category::Fun, 1)]
    );
    assert_eq!(
        all.online.iter().map(|c| (c.value, c.count)).collect::<Vec<_>>(),
        [(Online::Looks, 1), (Online::Ride, 1)]
    );
    assert_eq!(all.without.iter().map(|c| c.count).collect::<Vec<_>>(), [1, 0, 0]);
    assert_eq!(all.open, 1);
    let query = Query { contains: vec![Contains::Boards], ..Query::default() };
    let filtered = counts(&refs, &refs, &query);
    assert_eq!(
        filtered.contains.iter().map(|c| (c.value, c.count)).collect::<Vec<_>>(),
        [(Contains::Boards, 2), (Contains::Textures, 1)]
    );
    assert_eq!(filtered.categories.iter().map(|c| c.count).collect::<Vec<_>>(), [1, 1]);
    let query = Query { online: Some(Online::Ride), ..Query::default() };
    let by_online = counts(&refs, &refs, &query);
    assert_eq!(
        by_online.categories.iter().map(|c| c.count).collect::<Vec<_>>(),
        [0, 1],
        "shown dimmed, as the script leaves them"
    );
}

#[test]
fn the_sort_in_use_follows_the_search() {
    let none = Query::default();
    let searched = Query { q: "neon".into(), ..Query::default() };
    assert_eq!(Sort::used(None, &none), Sort::Downloads);
    assert_eq!(Sort::used(None, &searched), Sort::Relevance, "a shared search sorts by relevance");
    assert_eq!(Sort::used(Some(Sort::Newest), &searched), Sort::Newest, "a chosen sort stays");
}
