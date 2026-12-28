use serde::{Deserialize, Serialize};

use crate::association::ListMember;
use crate::common::{Empty, EntityId, Invalid, Reason, Validate, check_len, check_unique, invalid};

pub const READ_PATH: &str = "/v1/blocks";
pub const ADD_PATH: &str = "/v1/blocks/add";
pub const REMOVE_PATH: &str = "/v1/blocks/remove";

// PORT(choice): 100, as many as the friend list holds (`association::MAX_FRIENDS`), so the list fits one answer. The
// console's blocks were Xbox Live's.
pub const MAX_BLOCKED: usize = 100;
// PORT(choice): 10 000 ms, the timeout the game passes with every RiderNet command (0x2710 at its send sites); the
// endpoints are the port's and have no timeout in the game.
const TIMEOUT_MS: u32 = 10_000;

macro_rules! endpoint {
    ($(#[$doc:meta])* $name:ident, $path:ident, $request:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name;

        impl crate::Endpoint for $name {
            const PATH: &'static str = $path;
            const MAX_REQUEST_BYTES: usize = 64;
            const MAX_RESPONSE_BYTES: usize = 8192;
            const TIMEOUT_MS: u32 = TIMEOUT_MS;
            type Request = $request;
            type Response = Blocks;
        }
    };
}

endpoint! {
    Read, READ_PATH, Empty
}
endpoint! {
    Add, ADD_PATH, BlockRequest
}
endpoint! {
    Remove, REMOVE_PATH, BlockRequest
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockRequest {
    pub entity: EntityId,
}

impl Validate for BlockRequest {
    fn validate(&self) -> Result<(), Invalid> {
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocks {
    pub blocked: Vec<ListMember>,
    pub full: bool,
}

impl Validate for Blocks {
    fn validate(&self) -> Result<(), Invalid> {
        check_len("blocked", &self.blocked, MAX_BLOCKED)?;
        let ids: Vec<EntityId> = self.blocked.iter().map(|m| m.entity).collect();
        check_unique("blocked.entity", &ids)?;
        if self.full && self.blocked.len() < MAX_BLOCKED {
            return Err(invalid("full", Reason::Inconsistent("a list with room")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountName, decode_request, decode_response, encode_response};

    #[test]
    fn a_full_list_fits_and_hostile_ones_are_refused() {
        let member = |n: u64| ListMember {
            entity: EntityId::new(EntityId::MAX - n).expect("an id"),
            name: AccountName::try_from("\"".repeat(AccountName::MAX_BYTES)).expect("a name"),
        };
        let list = Blocks { blocked: (0..MAX_BLOCKED as u64).map(member).collect(), full: true };
        let bytes = encode_response::<Add>(&list).expect("fits");
        assert_eq!(decode_response::<Add>(&bytes).expect("reads"), list);
        let twice = Blocks { blocked: vec![member(1), member(1)], full: false };
        assert!(twice.validate().is_err());
        assert!(Blocks { blocked: Vec::new(), full: true }.validate().is_err());
        for bad in [r#"{"entity":0}"#, r#"{"entity":-1}"#, r#"{"entity":1,"more":1}"#, "{}", "null"] {
            assert!(decode_request::<Add>(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(decode_request::<Add>(br#"{"entity":7}"#).is_ok());
    }
}
