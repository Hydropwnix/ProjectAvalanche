use crate::NameError;

pub use ssx_core::name::{MAX_PLAYER_NAME_CHARS, MAX_SERVER_NAME_CHARS, drawable};

impl From<ssx_core::name::Refusal> for NameError {
    fn from(r: ssx_core::name::Refusal) -> Self {
        use ssx_core::name::Refusal;
        match r {
            Refusal::Empty => NameError::Empty,
            Refusal::TooLong { max, actual } => NameError::TooLong { max, actual },
            Refusal::Undrawable(c) => NameError::Undrawable(c),
        }
    }
}

pub fn player_name(raw: &str) -> Result<String, NameError> {
    Ok(ssx_core::name::player_name(raw)?)
}

pub fn server_name(raw: &str) -> Result<String, NameError> {
    Ok(ssx_core::name::server_name(raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_keeps_the_protocols_errors_and_messages() {
        assert_eq!(player_name("  Elise   Riggs ").as_deref(), Ok("Elise Riggs"));
        assert_eq!(player_name("   "), Err(NameError::Empty));
        assert_eq!(player_name("a\tb"), Err(NameError::Undrawable('\t')));
        assert_eq!(player_name(&"x".repeat(21)), Err(NameError::TooLong { max: 20, actual: 21 }));
        assert_eq!(server_name(&"Ł".repeat(41)), Err(NameError::TooLong { max: 40, actual: 41 }));
        for raw in ["", "a\tb", &"x".repeat(21)] {
            let core = ssx_core::name::player_name(raw).unwrap_err().to_string();
            assert_eq!(player_name(raw).unwrap_err().to_string(), core, "{raw:?}");
        }
    }
}
