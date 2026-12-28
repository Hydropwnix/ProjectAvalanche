use crate::name::drawable;

// PORT(choice): 100 characters, two wrapped lines of the chat layer's 16-px text; leads (recalled, not re-read: this
// round had no network beyond loopback): MTA:SA's chat input and FiveM's chat resource cap a line at a few hundred
// characters; tuning: the chat layer's row measured at the widest glyphs (W, M, Œ) and what players type; the original
// has no chat.
pub const MAX_CHAT_CHARS: usize = 100;

pub const MAX_CHAR_BYTES: usize = 3;

pub const MAX_CHAT_BYTES: usize = MAX_CHAT_CHARS * MAX_CHAR_BYTES;

pub const QUICK_LINES: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    TooManyBytes(usize, usize),
    TooLong(usize, usize),
    Undrawable(char),
    Empty,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Refusal::TooManyBytes(n, most) => write!(f, "{n} bytes, at most {most}"),
            Refusal::TooLong(n, most) => write!(f, "{n} characters, at most {most}"),
            Refusal::Undrawable(c) => write!(f, "{c:?} is not a character the fonts draw"),
            Refusal::Empty => write!(f, "an empty line"),
        }
    }
}

impl std::error::Error for Refusal {}

pub fn chat_text(text: &str) -> Result<&str, Refusal> {
    within(text, MAX_CHAT_CHARS)
}

pub fn within(text: &str, most: usize) -> Result<&str, Refusal> {
    if text.len() > most * MAX_CHAR_BYTES {
        return Err(Refusal::TooManyBytes(text.len(), most * MAX_CHAR_BYTES));
    }
    if let Some(c) = text.chars().find(|&c| !drawable(c)) {
        return Err(Refusal::Undrawable(c));
    }
    let chars = text.chars().count();
    if chars > most {
        return Err(Refusal::TooLong(chars, most));
    }
    if text.chars().all(|c| c == ' ') {
        return Err(Refusal::Empty);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_keeps_its_limits_and_its_characters() {
        assert_eq!(chat_text("see you at the bottom"), Ok("see you at the bottom"));
        let most = "\u{221E}".repeat(MAX_CHAT_CHARS);
        assert_eq!((most.len(), chat_text(&most)), (MAX_CHAT_BYTES, Ok(most.as_str())));
        assert_eq!(chat_text(&"x".repeat(MAX_CHAT_CHARS + 1)), Err(Refusal::TooLong(101, 100)));
        assert_eq!(chat_text(&"x".repeat(MAX_CHAT_BYTES + 1)), Err(Refusal::TooManyBytes(301, 300)));
        assert_eq!((within("abc", 3), within("abcd", 3)), (Ok("abc"), Err(Refusal::TooLong(4, 3))));
        assert_eq!((chat_text(""), chat_text("   ")), (Err(Refusal::Empty), Err(Refusal::Empty)));
        for c in [
            '\0', '\n', '\u{1B}', '\u{7F}', '\u{85}', '\u{AD}', '\u{200B}', '\u{200F}', '\u{202E}', '\u{2066}',
            '\u{FEFF}',
        ] {
            assert_eq!(chat_text(&format!("a{c}b")), Err(Refusal::Undrawable(c)));
        }
    }
}
