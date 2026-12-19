use super::super::SettingsTab;
use super::table::{Key, Tables};

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub section: SettingsTab,
    pub key: Key,
    pub name: String,
    pub desc: String,
}

// PORT(choice): at most 8 matches listed, the rest counted (the approved mockup, app.js `search()`: `hits.slice(0, 8)`
// and "N more."). The console had no launcher.
pub const SHOWN: usize = 8;

pub fn words(query: &str) -> Vec<String> {
    query.trim().to_lowercase().split_whitespace().map(str::to_owned).collect()
}

fn at_word(hay: &str, word: &str) -> bool {
    hay.match_indices(word).any(|(at, _)| hay[..at].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric()))
}

pub fn find(tables: &Tables, query: &str) -> Vec<Hit> {
    let words = words(query);
    if words.is_empty() {
        return Vec::new();
    }
    let q = query.trim().to_lowercase();
    let mut ranked: Vec<(u8, Hit)> = Vec::new();
    for (section, table) in tables {
        for row in table.rows().filter(|r| !r.name.is_empty()) {
            let name = row.name.to_lowercase();
            let hay = [row.name.as_str(), row.desc.as_str(), row.words, section.name()].join(" ").to_lowercase();
            if !words.iter().all(|w| hay.contains(w.as_str())) {
                continue;
            }
            let rank = if name.starts_with(&q) {
                0
            } else if words.iter().any(|w| name.contains(w.as_str())) {
                1
            } else if words.iter().all(|w| at_word(&hay, w)) {
                2
            } else {
                3
            };
            let hit = Hit { section: *section, key: row.key, name: row.name.clone(), desc: row.desc.clone() };
            ranked.push((rank, hit));
        }
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, hit)| hit).collect()
}

pub fn counts(hits: &[Hit], section: SettingsTab) -> usize {
    hits.iter().filter(|h| h.section == section).count()
}

pub fn marks(name: &str, words: &[String]) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let spells = |from: usize, word: &str| {
        let mut rest = word;
        for &(at, c) in &chars[from..] {
            if rest.is_empty() {
                return Some(at);
            }
            let lower: String = c.to_lowercase().collect();
            rest = rest.strip_prefix(lower.as_str())?;
        }
        rest.is_empty().then_some(name.len())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&(start, _)) = chars.get(i) {
        match words.iter().filter(|w| !w.is_empty()).find_map(|w| spells(i, w)) {
            Some(end) => {
                out.push(start..end);
                i = chars.iter().position(|(at, _)| *at >= end).unwrap_or(chars.len());
            }
            None => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::table::{Control, Group, Row, Table};
    use super::*;

    fn tables() -> Tables {
        let row = |key, name: &str, desc: &str, words| Row::new(key, name, desc, Control::None).words(words);
        vec![
            (
                SettingsTab::Graphics,
                Table::new(
                    "",
                    vec![Group::new(
                        "",
                        vec![row(Key::TextureFiltering, "Texture filtering", "Sharper ground", "anisotropic af")],
                    )],
                ),
            ),
            (
                SettingsTab::GameData,
                Table::new(
                    "",
                    vec![Group::new("", vec![row(Key::DiscImage, "Disc image", "Checked", "iso path file location")])],
                ),
            ),
        ]
    }

    #[test]
    fn a_word_start_ranks_before_a_word_inside() {
        let hits = find(&tables(), "iso");
        let keys: Vec<Key> = hits.iter().map(|h| h.key).collect();
        assert_eq!(keys, [Key::DiscImage, Key::TextureFiltering]);
        assert_eq!(counts(&hits, SettingsTab::Graphics), 1);
    }

    #[test]
    fn every_word_must_be_found() {
        assert_eq!(find(&tables(), "disc nothing").len(), 0);
        assert_eq!(find(&tables(), "  DISC  image ").len(), 1);
        assert!(find(&tables(), "   ").is_empty());
    }

    #[test]
    fn marks_cover_each_word_in_the_name() {
        assert_eq!(marks("Texture filtering", &words("filt tex")), [0..3, 8..12]);
        assert!(marks("Disc image", &words("zz")).is_empty());
    }
}
