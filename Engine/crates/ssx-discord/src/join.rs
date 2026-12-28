use crate::activity::Image;

pub const WORD_MAX: usize = 128;

pub fn valid_word(s: &str) -> bool {
    (1..=WORD_MAX).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Join {
    party: String,
    secret: String,
    size: u32,
    max: u32,
    privacy: Privacy,
    cover: Option<Image>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Privacy {
    Private = 0,
    Public = 1,
}

impl Join {
    pub fn new(party: &str, secret: &str, size: u32, max: u32, privacy: Privacy) -> Option<Join> {
        let ok = valid_word(party) && valid_word(secret) && party != secret && size >= 1 && size < max;
        ok.then(|| Join { party: party.to_string(), secret: secret.to_string(), size, max, privacy, cover: None })
    }

    pub fn with_cover(self, cover: Image) -> Join {
        Join { cover: Some(cover), ..self }
    }

    pub(crate) fn cover(&self) -> Option<&Image> {
        self.cover.as_ref()
    }

    pub(crate) fn party(&self) -> serde_json::Value {
        serde_json::json!({ "id": self.party, "size": [self.size, self.max], "privacy": self.privacy as u8 })
    }

    pub(crate) fn secrets(&self) -> serde_json::Value {
        serde_json::json!({ "join": self.secret })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_party_has_two_words_and_room() {
        let ok = Join::new("p1", "0123456789abcdef", 3, 100, Privacy::Public).unwrap();
        assert_eq!(ok.party(), serde_json::json!({ "id": "p1", "size": [3, 100], "privacy": 1 }));
        let private = Join::new("p1", "0123456789abcdef", 3, 100, Privacy::Private).unwrap();
        assert_eq!(private.party()["privacy"], 0);
        assert_eq!(ok.secrets(), serde_json::json!({ "join": "0123456789abcdef" }));
        for (party, secret, size, max) in [
            ("", "s", 1, 2),
            ("p", "", 1, 2),
            ("p", "p", 1, 2),
            ("p q", "s", 1, 2),
            ("p", "s\n", 1, 2),
            ("p", "s", 0, 2),
            ("p", "s", 2, 2),
        ] {
            assert_eq!(Join::new(party, secret, size, max, Privacy::Public), None, "{party:?} {secret:?} {size} {max}");
        }
        assert!(Join::new("p", &"s".repeat(WORD_MAX), 1, 2, Privacy::Public).is_some());
        assert_eq!(Join::new("p", &"s".repeat(WORD_MAX + 1), 1, 2, Privacy::Public), None);
    }
}
