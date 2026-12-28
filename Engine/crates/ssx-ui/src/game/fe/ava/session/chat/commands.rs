use ssx_ridernet_proto::AccountName;

use super::channels::Channel;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Line(&'a str),
    To(Channel, &'a str),
    Whisper(Option<AccountName>, &'a str),
    Event,
    Report,
    Unknown,
}

// PORT(choice): the short words other games' chats use: /w a whisper (/r answers the last one), /g Global, /f the
// friends, /s the ride, as World of Warcraft's /say; a slash before a word that is none is not sent as a line, so a
// whisper with a slip in its command is not read by everyone. The console had no text chat.
pub fn read<'a>(text: &'a str, names: &[&str]) -> Command<'a> {
    let Some(rest) = text.strip_prefix('/') else { return Command::Line(text) };
    let (word, rest) = cut(rest);
    match word.to_ascii_lowercase().as_str() {
        "g" | "global" => Command::To(Channel::Global, rest),
        "f" | "friends" => Command::To(Channel::Friends, rest),
        "s" | "say" => Command::To(Channel::Server, rest),
        "r" | "reply" => Command::Whisper(None, rest),
        "w" | "whisper" => {
            let (name, line) = named(rest, names);
            match AccountName::try_from(name.to_string()) {
                Ok(name) => Command::Whisper(Some(name), line),
                Err(_) => Command::Unknown,
            }
        }
        "event" if rest.is_empty() => Command::Event,
        "report" if rest.is_empty() => Command::Report,
        _ => Command::Unknown,
    }
}

fn named<'a>(rest: &'a str, names: &[&str]) -> (&'a str, &'a str) {
    if let Some((name, line)) = rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
        return (name, line.trim_start_matches(' '));
    }
    let begins = |name: &&&str| {
        let (head, tail) = rest.split_at_checked(name.len())?;
        (head.to_lowercase() == name.to_lowercase() && (tail.is_empty() || tail.starts_with(' ')))
            .then_some((head, tail.trim_start_matches(' ')))
    };
    let longest = names.iter().filter(|n| !n.is_empty() && begins(n).is_some()).max_by_key(|n| n.len());
    longest.as_ref().and_then(begins).unwrap_or_else(|| cut(rest))
}

fn cut(text: &str) -> (&str, &str) {
    text.split_once(' ').map_or((text, ""), |(word, rest)| (word, rest.trim_start_matches(' ')))
}
