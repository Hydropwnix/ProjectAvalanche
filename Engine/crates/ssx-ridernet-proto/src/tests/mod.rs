//! Unit tests without game data: round trips, unknown fields, every limit at its maximum and one past it, the byte
//! limits against the largest bodies, and hostile JSON.

mod activity;
mod batch;
mod bigworld;
mod errors;
mod event_links;
mod event_riders;
mod events;
mod feed;
mod friend_events;
mod friends;
mod geo;
mod hostile;
mod misc;
mod online;
mod public;
mod samples;
mod sizes;
mod social;
mod spectate;
mod users;

use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::command::decode;
use crate::{DecodeError, Endpoint, Invalid, Reason, Validate};

/// The entity id `n`.
fn id(n: u64) -> crate::EntityId {
    crate::EntityId::new(n).expect("test id in range")
}

/// The account name `s`.
fn name(s: &str) -> crate::AccountName {
    crate::AccountName::try_from(s.to_owned()).expect("test name valid")
}

/// A name of 16 bytes, all `"` but its number in front: the most a name costs in JSON.
fn worst_name(n: usize) -> crate::AccountName {
    name(&worst_text(crate::AccountName::MAX_BYTES, n))
}

/// A text of `bytes` bytes: `n` in decimal, then `"` (each escaped to two bytes in JSON).
fn worst_text(bytes: usize, n: usize) -> String {
    let mut text = n.to_string();
    while text.len() < bytes {
        text.push('"');
    }
    assert_eq!(text.len(), bytes, "worst_text({bytes}, {n})");
    text
}

/// `E`'s request and response survive writing and reading unchanged.
fn round_trip<E: Endpoint>(request: &E::Request, response: &E::Response)
where
    E::Request: PartialEq + Debug,
    E::Response: PartialEq + Debug,
{
    let bytes = crate::encode_request::<E>(request).expect("request encodes");
    assert_eq!(&crate::decode_request::<E>(&bytes).expect("request decodes"), request, "{}", E::PATH);
    let bytes = crate::encode_response::<E>(response).expect("response encodes");
    assert_eq!(&crate::decode_response::<E>(&bytes).expect("response decodes"), response, "{}", E::PATH);
}

/// `value` with one field more than its type has, at the top of the object `path` names (a list of keys and indexes).
fn with_extra_field<T: Serialize>(value: &T, path: &[&str]) -> Vec<u8> {
    let mut json = serde_json::to_value(value).expect("value serialises");
    let mut at = &mut json;
    for key in path {
        at = match key.parse::<usize>() {
            Ok(index) => &mut at[index],
            Err(_) => &mut at[*key],
        };
    }
    at.as_object_mut().expect("an object at the path").insert("unk_extra".to_owned(), serde_json::Value::from(1));
    serde_json::to_vec(&json).expect("json writes")
}

/// A body with a field the type does not have, at `path`, is refused by serde before validation.
fn refuses_unknown_field<T: Serialize + DeserializeOwned + Validate + Debug>(value: &T, path: &[&str]) {
    let bytes = with_extra_field(value, path);
    match decode::<T>(&bytes, usize::MAX) {
        Err(DecodeError::Json(error)) => {
            let message = error.to_string();
            assert!(message.contains("unk_extra") || message.contains("unknown"), "{path:?}: {message}");
        }
        other => panic!("{path:?}: an unknown field was not refused: {other:?}"),
    }
}

/// The reason `value` fails validation.
fn reason<T: Validate>(value: &T) -> Reason {
    match value.validate() {
        Err(Invalid { reason, .. }) => reason,
        Ok(()) => panic!("the value passed validation"),
    }
}

/// `value` passes validation and fits `max` bytes as JSON; returns its size.
fn fits<T: Serialize + Validate>(value: &T, max: usize) -> usize {
    let bytes = crate::command::encode(value, max).expect("the largest value fits its byte limit");
    bytes.len()
}
