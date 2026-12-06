use pulldown_cmark::Alignment;

use super::*;

const REPO: Repo<'static> = Repo { full_name: "someone/neon-board", branch: "main" };

fn find<'a>(runs: &'a [Run], needle: &str) -> &'a Run {
    runs.iter().find(|r| r.text.contains(needle)).unwrap_or_else(|| panic!("{needle}: {runs:?}"))
}

fn md(text: &str, heading_base: u8) -> Markdown {
    render(text, REPO, heading_base)
}

fn text_of(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Paragraph(runs) | Block::Heading { runs, .. } => out.extend(runs.iter().map(|r| r.text.clone())),
            Block::Code(t) => out.push(t.clone()),
            _ => {}
        }
    }
    out
}

fn paragraph(text: &str) -> Vec<Run> {
    match md(text, 2).blocks.into_iter().next() {
        Some(Block::Paragraph(runs)) => runs,
        other => panic!("no paragraph: {other:?}"),
    }
}

#[test]
fn headings_move_down_by_the_base() {
    let readme = md("# Title\n\n## Second\n\n#### Fourth\n\n##### Fifth\n", 2);
    let levels: Vec<u8> = readme
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Heading { level, .. } => Some(*level),
            _ => None,
        })
        .collect();
    assert_eq!(levels, [2, 3, 5, 6], "a README's # is the page's second level, never the first");
    let notes = md("#### Notes\n", 4);
    assert!(matches!(notes.blocks[0], Block::Heading { level: 6, .. }), "notes move down three");
    assert_eq!(text_of(&md("# Title\n", 2).blocks), ["Title"]);
}

#[test]
fn inline_styles_are_kept() {
    let runs = paragraph("plain **bold** *italic* ~~gone~~ `code`");
    let plain = find(&runs, "plain");
    assert!(!plain.format.bold && !plain.format.code && !plain.format.italic);
    assert!(find(&runs, "bold").format.bold);
    assert!(find(&runs, "italic").format.italic);
    assert!(find(&runs, "gone").format.strike);
    assert!(find(&runs, "code").format.code);
}

#[test]
fn links_are_resolved_and_limited_as_the_site_resolves_them() {
    let runs = paragraph(
        "[web](https://example.com/a) [plain](http://example.com/b) [mail](mailto:me@example.com) \
         [rel](../../issues) [hash](#top) [js](javascript:alert(1)) [data](data:text/html,x)",
    );
    let link = |t: &str| find(&runs, t).link.clone();
    assert_eq!(link("web").as_deref(), Some("https://example.com/a"));
    assert!(runs.iter().any(|r| r.text.contains("hash") && r.link.is_none()), "the text between links is no link");
    assert_eq!(runs.iter().filter(|r| r.link.as_deref() == Some("http://example.com/b")).count(), 1);
    assert_eq!(runs.iter().filter(|r| r.link.as_deref() == Some("mailto:me@example.com")).count(), 1);
    assert_eq!(
        runs.iter().filter(|r| r.link.as_deref() == Some("https://github.com/someone/neon-board/issues")).count(),
        1
    );
    for plain in ["hash", "js", "data"] {
        assert!(runs.iter().any(|r| r.text.contains(plain) && r.link.is_none()), "{plain} is plain text: {runs:?}");
    }
    assert!(
        !runs.iter().any(|r| r.link.as_deref().is_some_and(|l| l.contains("javascript") || l.starts_with("data:")))
    );
}

#[test]
fn images_become_links_to_the_image_and_are_never_fetched() {
    let runs = paragraph("![The board](media/board.png) and ![data](data:image/png;base64,xx) and ![](empty.png)");
    let image = runs.iter().find(|r| r.text.starts_with("Image: The board")).expect("an image text");
    assert_eq!(image.link.as_deref(), Some("https://github.com/someone/neon-board/raw/main/media/board.png"));
    assert!(find(&runs, "Image: data").link.is_none(), "an image that cannot be linked stays its text");
    assert!(runs.iter().any(|r| r.text == "Image"), "no alt: Image");
}

#[test]
fn bare_addresses_become_links_as_gfm_makes_them() {
    let runs =
        paragraph("See https://example.com/x, www.example.org and mail me@example.com! Also (https://example.com/y).");
    let link = |t: &str| runs.iter().find(|r| r.text == t).and_then(|r| r.link.clone());
    assert_eq!(link("https://example.com/x").as_deref(), Some("https://example.com/x"), "the comma is not part");
    assert_eq!(link("www.example.org").as_deref(), Some("https://www.example.org"));
    assert_eq!(link("me@example.com").as_deref(), Some("mailto:me@example.com"), "the ! is not part");
    assert_eq!(link("https://example.com/y").as_deref(), Some("https://example.com/y"), "the ) is balanced out");
    let runs = paragraph("`https://example.com/z` [x](https://example.com/q)");
    assert!(runs.iter().find(|r| r.text == "https://example.com/z").is_some_and(|r| r.link.is_none() && r.format.code));
    assert_eq!(runs.iter().filter(|r| r.link.as_deref() == Some("https://example.com/q")).count(), 1);
}

#[test]
fn raw_html_is_shown_as_its_text() {
    let runs = paragraph("before <script>alert('x')</script> after");
    let all: String = runs.iter().map(|r| r.text.as_str()).collect();
    assert!(all.contains("<script>"), "{all}");
    assert!(runs.iter().all(|r| r.link.is_none()));
    let block = md("<div class=\"x\">\nhello\n</div>\n", 2);
    let all: String = text_of(&block.blocks).join("");
    assert!(all.contains("hello") && all.contains("<div"), "{all}");
}

#[test]
fn tables_task_lists_and_footnotes_are_read() {
    let table = md("| Version | What |\n| --- | ---: |\n| 1.2.0 | Brighter |\n", 2);
    let Some(Block::Table(t)) = table.blocks.into_iter().next() else { panic!("no table") };
    assert_eq!(t.head.len(), 2);
    assert_eq!(t.rows.len(), 1);
    assert_eq!(text_of_block(&t.rows[0][0]), "1.2.0");
    assert_eq!(t.align, [Alignment::None, Alignment::Right]);
    let list = md("- [x] done\n- [ ] not\n", 2);
    let Some(Block::List { items, .. }) = list.blocks.into_iter().next() else { panic!("no list") };
    assert_eq!(items.iter().map(|i| i.task).collect::<Vec<_>>(), [Some(true), Some(false)]);
    let ordered = md("3. three\n4. four\n", 2);
    let Some(Block::List { start, items }) = ordered.blocks.into_iter().next() else { panic!("no list") };
    assert_eq!((start, items.len()), (Some(3), 2));
    let footnotes = md("Text[^1]\n\n[^1]: A note.\n", 2);
    assert!(footnotes.blocks.iter().any(|b| matches!(b, Block::Footnote { label, .. } if label == "1")));
    let first = text_of(&footnotes.blocks);
    assert!(first.iter().any(|t| t.contains("[1]")), "{first:?}");
}

fn text_of_block(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn quotes_lists_and_code_keep_their_shape() {
    let blocks = md("> quoted\n\n- one\n- two\n\n```\ncode line\n```\n\n---\n", 2);
    assert!(matches!(blocks.blocks[0], Block::Quote(_)));
    assert!(matches!(blocks.blocks[1], Block::List { .. }));
    assert_eq!(blocks.blocks[2], Block::Code("code line\n".into()));
    assert_eq!(blocks.blocks[3], Block::Rule);
}

#[test]
fn hard_and_soft_breaks_read_as_lines_and_spaces() {
    let runs = paragraph("one\ntwo  \nthree");
    let all: String = runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(all, "one two\nthree");
}

#[test]
fn a_hostile_document_is_bounded() {
    let deep = "> ".repeat(2_000) + "deep";
    let read = md(&deep, 2);
    assert!(blocks_have_elided(&read.blocks), "past the depth cap the rest is one …");
    let mut many = String::new();
    for i in 0..100_000 {
        many.push_str(&format!("- item {i}\n"));
    }
    let read = md(&many, 2);
    assert!(read.truncated);
    assert!(count_blocks(&read.blocks) <= MAX_BLOCKS + 1);
    let odd = "\u{0}\u{1b}[31m **unclosed *nested [link]( [";
    let _ = md(odd, 2);
}

fn blocks_have_elided(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match b {
        Block::Elided => true,
        Block::Quote(inner) => blocks_have_elided(inner),
        Block::List { items, .. } => items.iter().any(|i| blocks_have_elided(&i.blocks)),
        Block::Footnote { blocks, .. } => blocks_have_elided(blocks),
        _ => false,
    })
}

fn count_blocks(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match b {
            Block::Quote(inner) => count_blocks(inner),
            Block::List { items, .. } => items.iter().map(|i| count_blocks(&i.blocks)).sum(),
            Block::Footnote { blocks, .. } => count_blocks(blocks),
            _ => 1,
        })
        .sum()
}
