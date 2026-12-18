use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

// PORT(choice): 16 levels of quotes, lists and footnotes (the site renders any depth an HTML browser takes); the console
// had no Markdown and no mod browser.
pub const MAX_DEPTH: usize = 16;
// PORT(choice): 4 000 blocks a README or a release's notes; the site renders the whole document in a browser.
pub const MAX_BLOCKS: usize = 4_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Format {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub format: Format,
    pub link: Option<String>,
}

impl Run {
    fn plain(text: impl Into<String>) -> Self {
        Run { text: text.into(), format: Format::default(), link: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub head: Vec<Vec<Run>>,
    pub rows: Vec<Vec<Vec<Run>>>,
    pub align: Vec<Alignment>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading { level: u8, runs: Vec<Run> },
    Paragraph(Vec<Run>),
    Code(String),
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Item> },
    Rule,
    Table(Table),
    Footnote { label: String, blocks: Vec<Block> },
    Elided,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Markdown {
    pub blocks: Vec<Block>,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Repo<'a> {
    pub full_name: &'a str,
    pub branch: &'a str,
}

impl Repo<'_> {
    fn blob(&self) -> String {
        format!("https://github.com/{}/blob/{}/", self.full_name, self.branch)
    }

    fn raw(&self) -> String {
        format!("https://github.com/{}/raw/{}/", self.full_name, self.branch)
    }
}

pub fn render(md: &str, repo: Repo<'_>, heading_base: u8) -> Markdown {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_GFM);
    let events: Vec<Event<'static>> = Parser::new_ext(md, options).map(|e| e.into_static()).collect();
    let mut reader = Reader { events, at: 0, heading_base, blob: repo.blob(), raw: repo.raw(), truncated: false };
    let blocks = reader.read_blocks(0);
    Markdown { blocks, truncated: reader.truncated }
}

fn resolve(href: &str, base: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let url = url::Url::parse(base).ok()?.join(href).ok()?;
    match url.scheme() {
        "https" | "http" | "mailto" => Some(url.as_str().to_string()),
        _ => None,
    }
}

struct Reader {
    events: Vec<Event<'static>>,
    at: usize,
    heading_base: u8,
    blob: String,
    raw: String,
    truncated: bool,
}

impl Reader {
    fn peek(&self) -> Option<Event<'static>> {
        self.events.get(self.at).cloned()
    }

    fn next(&mut self) -> Option<Event<'static>> {
        let ev = self.peek()?;
        self.at += 1;
        Some(ev)
    }

    fn read_blocks(&mut self, depth: usize) -> Vec<Block> {
        let mut out = Vec::new();
        while let Some(ev) = self.next() {
            if out.len() >= MAX_BLOCKS {
                self.truncate();
                break;
            }
            match ev {
                Event::Start(Tag::Paragraph) => {
                    let runs = self.read_inlines(&[TagEnd::Paragraph]);
                    self.take_any_end();
                    out.push(Block::Paragraph(runs));
                }
                Event::Start(Tag::Heading { level, .. }) => {
                    let runs = self.read_inlines(&[TagEnd::Heading(level)]);
                    self.take_any_end();
                    out.push(Block::Heading { level: shift(level, self.heading_base), runs });
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    let mut text = String::new();
                    while let Some(inner) = self.next() {
                        match inner {
                            Event::Text(t) | Event::Code(t) => text.push_str(&t),
                            Event::End(TagEnd::CodeBlock) => break,
                            _ => {}
                        }
                    }
                    out.push(Block::Code(text));
                }
                Event::Start(Tag::HtmlBlock) => {
                    let mut text = String::new();
                    while let Some(inner) = self.next() {
                        match inner {
                            Event::Html(t) => text.push_str(&t),
                            Event::End(TagEnd::HtmlBlock) => break,
                            _ => {}
                        }
                    }
                    let text = text.trim_end();
                    if !text.is_empty() {
                        out.push(Block::Paragraph(vec![Run::plain(text)]));
                    }
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    let blocks = self.container(depth);
                    self.take_any_end();
                    out.push(Block::Quote(blocks));
                }
                Event::Start(Tag::List(start)) => out.push(self.read_list(start, depth)),
                Event::Start(Tag::Table(align)) => out.push(Block::Table(self.read_table(align))),
                Event::Start(Tag::FootnoteDefinition(label)) => {
                    let blocks = self.container(depth);
                    self.take_any_end();
                    out.push(Block::Footnote { label: label.to_string(), blocks });
                }
                Event::Rule => out.push(Block::Rule),
                Event::End(_) => return out,
                _ => {
                    self.at -= 1;
                    let runs = self.read_inlines(&[TagEnd::Item, TagEnd::List(false), TagEnd::List(true)]);
                    out.push(Block::Paragraph(runs));
                    if self.peek().is_some_and(|e| matches!(e, Event::End(TagEnd::Item | TagEnd::List(_)))) {
                        return out;
                    }
                }
            }
        }
        out
    }

    fn container(&mut self, depth: usize) -> Vec<Block> {
        if depth >= MAX_DEPTH {
            self.skip_container();
            return vec![Block::Elided];
        }
        self.read_blocks(depth + 1)
    }

    fn take_any_end(&mut self) -> bool {
        if matches!(self.peek(), Some(Event::End(_))) {
            self.at += 1;
            return true;
        }
        false
    }

    fn skip_container(&mut self) {
        let mut open = 0usize;
        while let Some(ev) = self.next() {
            match ev {
                Event::Start(_) => open += 1,
                Event::End(_) if open == 0 => return,
                Event::End(_) => open = open.saturating_sub(1),
                _ => {}
            }
        }
    }

    fn truncate(&mut self) {
        self.truncated = true;
        self.at = self.events.len();
    }

    fn read_list(&mut self, start: Option<u64>, depth: usize) -> Block {
        if depth >= MAX_DEPTH {
            self.skip_container();
            self.take_any_end();
            return Block::Elided;
        }
        let mut items: Vec<Item> = Vec::new();
        while let Some(ev) = self.next() {
            match ev {
                Event::Start(Tag::Item) => {
                    let task = match self.peek() {
                        Some(Event::TaskListMarker(done)) => {
                            self.at += 1;
                            Some(done)
                        }
                        _ => None,
                    };
                    let blocks = self.read_blocks(depth + 1);
                    self.take_any_end();
                    if items.len() >= MAX_BLOCKS {
                        self.truncated = true;
                        self.skip_container();
                        self.take_any_end();
                        break;
                    }
                    items.push(Item { task, blocks });
                }
                Event::End(TagEnd::List(_)) => break,
                _ => {}
            }
        }
        Block::List { start, items }
    }

    fn read_table(&mut self, align: Vec<Alignment>) -> Table {
        let mut table = Table { head: Vec::new(), rows: Vec::new(), align };
        let mut row: Vec<Vec<Run>> = Vec::new();
        while let Some(ev) = self.next() {
            match ev {
                Event::Start(Tag::TableHead | Tag::TableRow) => row.clear(),
                Event::Start(Tag::TableCell) => {
                    let runs = self.read_inlines(&[TagEnd::TableCell]);
                    self.take_any_end();
                    row.push(runs);
                }
                Event::End(TagEnd::TableHead) => table.head = std::mem::take(&mut row),
                Event::End(TagEnd::TableRow) => {
                    if table.rows.len() >= MAX_BLOCKS {
                        self.truncated = true;
                        self.skip_container();
                        self.take_any_end();
                        break;
                    }
                    table.rows.push(std::mem::take(&mut row));
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        table
    }

    fn read_inlines(&mut self, stop: &[TagEnd]) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        let mut format = Format::default();
        let mut link: Option<String> = None;
        let mut merge = true;
        while let Some(ev) = self.peek() {
            match ev {
                Event::End(end) if stop.contains(&end) => break,
                Event::Start(tag) => match tag {
                    Tag::Emphasis => {
                        self.at += 1;
                        format.italic = true;
                    }
                    Tag::Strong => {
                        self.at += 1;
                        format.bold = true;
                    }
                    Tag::Strikethrough => {
                        self.at += 1;
                        format.strike = true;
                    }
                    Tag::Link { dest_url, .. } => {
                        self.at += 1;
                        link = resolve(&dest_url, &self.blob);
                    }
                    Tag::Image { dest_url, .. } => {
                        self.at += 1;
                        let mut alt = String::new();
                        while let Some(inner) = self.next() {
                            match inner {
                                Event::End(TagEnd::Image) => break,
                                Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) => alt.push_str(&t),
                                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                                _ => {}
                            }
                        }
                        let label =
                            if alt.trim().is_empty() { "Image".to_string() } else { format!("Image: {}", alt.trim()) };
                        runs.push(Run { text: label, format, link: resolve(&dest_url, &self.raw) });
                        merge = false;
                    }
                    _ => {
                        self.at += 1;
                    }
                },
                Event::End(end) => {
                    match end {
                        TagEnd::Emphasis => format.italic = false,
                        TagEnd::Strong => format.bold = false,
                        TagEnd::Strikethrough => format.strike = false,
                        TagEnd::Link => link = None,
                        _ => {}
                    }
                    self.at += 1;
                }
                Event::Text(text) => {
                    self.at += 1;
                    merge = push_text(&mut runs, &text, format, link.as_deref(), merge);
                }
                Event::Code(code) => {
                    self.at += 1;
                    runs.push(Run {
                        text: code.to_string(),
                        format: Format { code: true, ..format },
                        link: link.clone(),
                    });
                    merge = false;
                }
                Event::Html(html) | Event::InlineHtml(html) => {
                    self.at += 1;
                    merge = push_text(&mut runs, &html, format, link.as_deref(), merge);
                }
                Event::SoftBreak => {
                    self.at += 1;
                    merge = push_text(&mut runs, " ", format, link.as_deref(), merge);
                }
                Event::HardBreak => {
                    self.at += 1;
                    merge = push_text(&mut runs, "\n", format, link.as_deref(), merge);
                }
                Event::Rule => {
                    self.at += 1;
                }
                Event::TaskListMarker(done) => {
                    self.at += 1;
                    merge = push_text(&mut runs, if done { "[x] " } else { "[ ] " }, format, link.as_deref(), merge);
                }
                Event::FootnoteReference(label) => {
                    self.at += 1;
                    runs.push(Run {
                        text: format!("[{label}]"),
                        format: Format { code: false, ..format },
                        link: link.clone(),
                    });
                    merge = false;
                }
                Event::InlineMath(text) | Event::DisplayMath(text) => {
                    self.at += 1;
                    merge = push_text(&mut runs, &text, format, link.as_deref(), merge);
                }
            }
        }
        runs
    }
}

fn push_text(runs: &mut Vec<Run>, text: &str, format: Format, link: Option<&str>, merge: bool) -> bool {
    if link.is_some() || format.code {
        if merge
            && let Some(last) = runs.last_mut()
            && last.format == format
            && last.link.as_deref() == link
        {
            last.text.push_str(text);
            return true;
        }
        runs.push(Run { text: text.to_string(), format, link: link.map(str::to_string) });
        return true;
    }
    let mut merged = merge;
    for (piece, href) in linkify(text) {
        match runs.last_mut() {
            Some(last) if merged && last.format == format && last.link.as_deref() == href.as_deref() => {
                last.text.push_str(&piece)
            }
            _ => {
                runs.push(Run { text: piece, format, link: href });
                merged = true;
            }
        }
    }
    merged
}

fn linkify(text: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let Some((start, end, kind)) = find_literal(rest) else {
            out.push((rest.to_string(), None));
            break;
        };
        if start > 0 {
            out.push((rest[..start].to_string(), None));
        }
        let word = &rest[start..end];
        let href = match kind {
            Literal::Url => word.to_string(),
            Literal::Www => format!("https://{word}"),
            Literal::Email => format!("mailto:{word}"),
        };
        out.push((word.to_string(), Some(href)));
        rest = &rest[end..];
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Literal {
    Url,
    Www,
    Email,
}

fn prefix_len(text: &str, kind: Literal) -> usize {
    match kind {
        Literal::Url if text.starts_with("https://") => 8,
        Literal::Url => 7,
        Literal::Www => 4,
        Literal::Email => 0,
    }
}

fn find_literal(text: &str) -> Option<(usize, usize, Literal)> {
    let mut best: Option<(usize, usize, Literal)> = None;
    for (needle, kind) in [("https://", Literal::Url), ("http://", Literal::Url), ("www.", Literal::Www)] {
        if let Some(at) = text.find(needle)
            && is_boundary(&text[..at])
        {
            let end = at + literal_end(&text[at..]);
            if end > at + prefix_len(&text[at..], kind) {
                best = match best {
                    Some((b, _, _)) if b <= at => best,
                    _ => Some((at, end, kind)),
                };
            }
        }
    }
    for (at, _) in text.match_indices('@') {
        let start = text[..at]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
            .last()
            .map_or(at, |(i, _)| i);
        if start == at || !is_boundary(&text[..start]) {
            continue;
        }
        let domain = &text[at + 1..];
        let end = domain
            .char_indices()
            .take_while(|&(_, c)| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
            .last()
            .map_or(0, |(i, c)| i + c.len_utf8());
        let domain = &domain[..end];
        if domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') {
            match best {
                Some((b, _, _)) if b <= start => {}
                _ => best = Some((start, at + 1 + end, Literal::Email)),
            }
        }
    }
    best
}

fn is_boundary(before: &str) -> bool {
    before.chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '/' | '@' | '.' | '_' | '-')))
}

fn literal_end(text: &str) -> usize {
    let mut end = text.find([' ', '<', '\n', '\t']).unwrap_or(text.len());
    loop {
        let trimmed = &text[..end];
        let Some(last) = trimmed.chars().next_back() else { break };
        let cut = match last {
            '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~' => true,
            ')' => !balanced(trimmed, '(', ')'),
            ']' => !balanced(trimmed, '[', ']'),
            ';' => entity_before(trimmed),
            _ => false,
        };
        if !cut {
            break;
        }
        end -= last.len_utf8();
    }
    end
}

fn balanced(text: &str, open: char, close: char) -> bool {
    text.chars().filter(|c| *c == open).count() == text.chars().filter(|c| *c == close).count()
}

fn entity_before(text: &str) -> bool {
    let Some(amp) = text.rfind('&') else { return false };
    let Some(entity) = text.get(amp + 1..text.len().saturating_sub(1)) else { return false };
    !entity.is_empty() && entity.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
}

fn shift(level: HeadingLevel, heading_base: u8) -> u8 {
    let n = level as u8;
    let shift = heading_base.saturating_sub(1);
    n.saturating_add(shift).min(6)
}

#[cfg(test)]
mod tests;
