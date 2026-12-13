use std::fmt;
use std::str::FromStr;

use crate::id::BASE_NAMESPACE;

use super::ITEM;

pub const FIRST_STOCK_KEY: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GeneratedId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GeneratedIdError {
    #[error("{0:?} is not a generated item's id (ssx:item/<number>)")]
    NotGenerated(String),
    #[error("a generated item's number is a whole number from 0 to {max} in decimal, without leading zeros", max = u32::MAX)]
    Number,
}

fn capped(s: &str) -> String {
    let mut end = s.len().min(crate::id::MAX_ID_LEN);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

impl GeneratedId {
    pub fn is_generated_text(s: &str) -> bool {
        s.split_once(':')
            .is_some_and(|(ns, rest)| ns == BASE_NAMESPACE && rest.split_once('/').is_some_and(|(k, _)| k == ITEM))
    }

    pub fn parse(s: &str) -> Result<GeneratedId, GeneratedIdError> {
        let not = || GeneratedIdError::NotGenerated(capped(s));
        let (ns, rest) = s.split_once(':').ok_or_else(not)?;
        let (kind, number) = rest.split_once('/').ok_or_else(not)?;
        if ns != BASE_NAMESPACE || kind != ITEM {
            return Err(not());
        }
        let canonical = !number.is_empty()
            && number.len() <= 10
            && number.bytes().all(|b| b.is_ascii_digit())
            && (number == "0" || !number.starts_with('0'));
        if !canonical {
            return Err(GeneratedIdError::Number);
        }
        number.parse::<u32>().map(GeneratedId).map_err(|_| GeneratedIdError::Number)
    }

    pub fn key(self) -> u32 {
        self.0
    }

    pub fn is_stock(self) -> bool {
        self.0 >= FIRST_STOCK_KEY
    }
}

impl fmt::Display for GeneratedId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{BASE_NAMESPACE}:{ITEM}/{}", self.0)
    }
}

impl FromStr for GeneratedId {
    type Err = GeneratedIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        GeneratedId::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_id_is_its_key_in_canonical_decimal() {
        for k in [0, 7, 999_999, FIRST_STOCK_KEY, u32::MAX] {
            let id = GeneratedId(k);
            assert_eq!(GeneratedId::parse(&id.to_string()), Ok(id));
        }
        assert_eq!(GeneratedId(42).to_string(), "ssx:item/42");
        assert!(!GeneratedId(999_999).is_stock() && GeneratedId(FIRST_STOCK_KEY).is_stock());
        for bad in ["ssx:item/", "ssx:item/007", "ssx:item/-1", "ssx:item/+1", "ssx:item/4294967296", "ssx:item/1.0"] {
            assert_eq!(GeneratedId::parse(bad), Err(GeneratedIdError::Number), "{bad}");
        }
        for other in ["car:item/42", "ssx:gear/42", "ssx:item", "item/42", "", "ssx:item42"] {
            assert!(matches!(GeneratedId::parse(other), Err(GeneratedIdError::NotGenerated(_))), "{other}");
        }
        assert!(GeneratedId::is_generated_text("ssx:item/x") && !GeneratedId::is_generated_text("car:item/1"));
        assert!(super::super::ItemId::is_item_text("ssx:item/1"));
    }
}
