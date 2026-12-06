use super::super::list::same_name;
use super::super::{FORMAT, LIST_FILE, List, MAX_LIST_BYTES, MAX_PROFILES};
use super::id;

const A: &str = "aaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbb";

fn parse(text: &str) -> Result<List, String> {
    List::parse(text.as_bytes(), LIST_FILE)
}

fn two() -> String {
    format!("format = 1\nactive = \"{B}\"\n[[profiles]]\nid = \"{A}\"\nname = \"Liam\"\n[[profiles]]\nid = \"{B}\"\n")
}

#[test]
fn a_list_reads_and_writes_back_the_same() {
    let list = parse(&two()).unwrap();
    assert_eq!(list.active, id('b'));
    assert_eq!(list.profiles.len(), 2);
    assert_eq!(list.profiles[0].name.as_deref(), Some("Liam"));
    assert_eq!(list.profiles[1].name, None, "a profile without a name yet");
    assert_eq!(list.active_entry().map(|e| &e.id), Some(&id('b')));
    let text = list.to_toml();
    assert!(text.starts_with('#'), "{text}");
    assert_eq!(parse(&text).unwrap(), list);
    assert_eq!(list.to_checked_bytes().unwrap(), text.into_bytes());
}

#[test]
fn members_this_build_does_not_know_are_kept() {
    let text = format!(
        "format = 1\nactive = \"{A}\"\nfuture = {{ x = 1 }}\n\
         [[profiles]]\nid = \"{A}\"\nname = \"Liam\"\npicture = \"p.dds\"\n"
    );
    let mut list = parse(&text).unwrap();
    list.profiles[0].name = Some("Liam R".into());
    let back: toml::Table = toml::from_str(&list.to_toml()).unwrap();
    assert_eq!(back["future"]["x"].as_integer(), Some(1));
    assert_eq!(back["profiles"][0]["picture"].as_str(), Some("p.dds"));
    assert_eq!(back["profiles"][0]["name"].as_str(), Some("Liam R"));
    list.profiles[0].name = None;
    let back: toml::Table = toml::from_str(&list.to_toml()).unwrap();
    assert!(back["profiles"][0].get("name").is_none());
}

#[test]
fn every_broken_or_foreign_list_is_refused_with_its_reason() {
    let one = |extra: &str| format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"{A}\"\n{extra}");
    let cases: Vec<(String, &str)> = vec![
        ("format = 1\nactive = ".into(), "profiles.toml:2:"),
        ("active = \"x\"".into(), "no `format`"),
        ("format = \"1\"".into(), "`format` is not a number"),
        (format!("format = 2\nactive = \"{A}\"\nprofiles = []"), "a newer version"),
        (format!("format = 0\nactive = \"{A}\"\nprofiles = []"), "reads format 1"),
        ("format = 1\nprofiles = []".into(), "no `active`"),
        ("format = 1\nactive = 7\nprofiles = []".into(), "`active` is not a text"),
        ("format = 1\nactive = \"../escape\"\nprofiles = []".into(), "is no profile id"),
        (format!("format = 1\nactive = \"{A}\""), "no `profiles`"),
        (format!("format = 1\nactive = \"{A}\"\nprofiles = 3"), "not a list of profiles"),
        (format!("format = 1\nactive = \"{A}\"\nprofiles = [1]"), "profile 1 is not a table"),
        (format!("format = 1\nactive = \"{A}\"\nprofiles = []"), "no profile"),
        (format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nname = \"x\""), "has no `id`"),
        (format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = 5"), "`id` is not a text"),
        (format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"AAAAAAAAAAAAAAAA\""), "is no profile id"),
        (format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"aaaaaaaaaaaaaaa\""), "is no profile id"),
        (format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"aaaaaaaaaaaaaaaaa\""), "is no profile id"),
        (format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"../../etc/passwd\""), "is no profile id"),
        (format!("format = 1\nactive = \"{B}\"\n[[profiles]]\nid = \"{A}\""), "not in the list"),
        (format!("{}[[profiles]]\nid = \"{A}\"\n", one("")), "listed twice"),
        (one("name = 4\n"), "`name` is not a text"),
        (one("name = \"  Liam\"\n"), "not written as the rule writes it"),
        (one("name = \"\"\n"), "the name is empty"),
        (one("name = \"Li\\u0007am\"\n"), "cannot draw"),
        (one("name = \"Liam\\u202Emaili\"\n"), "cannot draw"),
        (one("name = \"Liam\\u200B\"\n"), "cannot draw"),
        (one(&format!("name = \"{}\"\n", "x".repeat(21))), "at most 20"),
        (
            format!("{}[[profiles]]\nid = \"{B}\"\nname = \"LIAM\"\n", one("name = \"Liam\"\n")),
            "two profiles are named",
        ),
    ];
    for (text, why) in &cases {
        match parse(text) {
            Ok(l) => panic!("{text:?} read as {l:?}"),
            Err(e) => assert!(e.contains(why) && e.starts_with(LIST_FILE), "{text:?}: {e:?} (expected {why:?})"),
        }
    }
    assert!(List::parse(b"format = 1\n\xff", LIST_FILE).unwrap_err().contains("not UTF-8"));
    let big = vec![b'#'; MAX_LIST_BYTES as usize + 1];
    assert!(List::parse(&big, LIST_FILE).unwrap_err().contains("larger than"));
    let mut many = format!("format = {FORMAT}\nactive = \"{:016x}\"\n", 0);
    for i in 0..=MAX_PROFILES {
        many.push_str(&format!("[[profiles]]\nid = \"{i:016x}\"\n"));
    }
    assert!(parse(&many).unwrap_err().contains("at most 32"), "{:?}", parse(&many));
}

#[test]
fn a_list_breaking_its_rules_is_never_written() {
    let mut list = parse(&two()).unwrap();
    list.profiles[1].name = Some("liam".into());
    assert!(list.to_checked_bytes().unwrap_err().contains("two profiles are named"));
    let mut list = parse(&two()).unwrap();
    list.active = id('c');
    assert!(list.to_checked_bytes().unwrap_err().contains("not in the list"));
    let mut list = parse(&two()).unwrap();
    list.profiles.clear();
    assert!(list.to_checked_bytes().unwrap_err().contains("no profile"));
}

#[test]
fn names_alike_are_found_case_aside() {
    let list = parse(&two()).unwrap();
    assert_eq!(list.named_like("LIAM", None).map(|e| &e.id), Some(&id('a')));
    assert!(list.named_like("liam", Some(&id('a'))).is_none(), "its own name is not another's");
    assert!(list.named_like("Elise", None).is_none());
}

#[test]
fn names_differing_in_case_alone_are_the_same() {
    assert!(same_name("Elise", "eLISE"));
    assert!(same_name("ÉLISE", "élise"));
    assert!(same_name("ŒUF", "œuf"));
    assert!(!same_name("Elise", "Elise2"));
    assert!(!same_name("Elise", "Elis"));
    assert!(same_name("\u{2126}mega", "\u{03A9}mega"));
}

#[test]
fn names_the_fonts_draw_alike_are_the_same() {
    assert!(same_name("\u{00B5}ika", "\u{03BC}ika"));
    assert!(same_name("\u{03BC}IKA", "\u{00B5}ika"));
    assert!(same_name("Ma\u{00AF}x", "Ma\u{02C9}x"));
    assert!(!same_name("Ian", "lan"));
    assert!(!same_name("x\u{00B9}", "x1"));
    let list =
        parse(&format!("format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"{A}\"\nname = \"\u{00B5}ika\"\n")).unwrap();
    assert_eq!(list.named_like("\u{03BC}ika", None).map(|e| &e.id), Some(&id('a')));
    let both = format!(
        "format = 1\nactive = \"{A}\"\n[[profiles]]\nid = \"{A}\"\nname = \"\u{00B5}ika\"\n\
         [[profiles]]\nid = \"{B}\"\nname = \"\u{03BC}ika\"\n"
    );
    let e = parse(&both).unwrap_err();
    assert!(e.starts_with(LIST_FILE) && e.contains("two profiles are named"), "{e:?}");
}

#[test]
fn ids_are_sixteen_lowercase_hex_digits() {
    use super::super::ProfileId;
    assert!(ProfileId::parse("0123456789abcdef").is_some());
    for bad in ["", "0123456789ABCDEF", "0123456789abcde", "0123456789abcdefa", "0123456789abcdeg", "..\\x"] {
        assert!(ProfileId::parse(bad).is_none(), "{bad:?}");
    }
    let made: Vec<ProfileId> = (0..64).filter_map(|_| ProfileId::generate(|_| false)).collect();
    assert_eq!(made.len(), 64);
    assert!(made.iter().all(|i| ProfileId::parse(i.as_str()).as_ref() == Some(i)));
    let mut unique = made.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 64, "every id new");
    assert!(ProfileId::generate(|_| true).is_none(), "an id is never one that is taken");
}
