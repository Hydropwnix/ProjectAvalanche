use serde_json::{Map, Value};

use crate::activity::Activity;
use crate::join::valid_word;

pub const RPC_VERSION: u64 = 1;
pub const MESSAGE_CHARS: usize = 160;
const NAME_MAX: usize = 64;
const NONCE_MAX: usize = 32;

pub fn valid_client_id(id: &str) -> bool {
    id.bytes().all(|b| b.is_ascii_digit()) && !id.starts_with('0') && id.parse::<u64>().is_ok()
}

pub fn handshake(client_id: &str) -> Vec<u8> {
    serde_json::json!({ "v": RPC_VERSION, "client_id": client_id }).to_string().into_bytes()
}

pub fn set_activity(pid: u32, activity: &Activity, nonce: u64) -> Vec<u8> {
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": activity.to_json() },
        "nonce": nonce.to_string(),
    })
    .to_string()
    .into_bytes()
}

pub const EVENTS: [&str; 2] = ["ACTIVITY_JOIN", "ACTIVITY_JOIN_REQUEST"];

pub fn subscribe(event: &str, nonce: u64) -> Vec<u8> {
    serde_json::json!({ "cmd": "SUBSCRIBE", "evt": event, "nonce": nonce.to_string() }).to_string().into_bytes()
}

pub fn answer_request(user: UserId, invite: bool, nonce: u64) -> Vec<u8> {
    let cmd = if invite { "SEND_ACTIVITY_JOIN_INVITE" } else { "CLOSE_ACTIVITY_REQUEST" };
    serde_json::json!({ "cmd": cmd, "args": { "user_id": user.0.to_string() }, "nonce": nonce.to_string() })
        .to_string()
        .into_bytes()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct UserId(u64);

impl std::fmt::Debug for UserId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UserId(..)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    Ready,
    Reply { nonce: u64, error: Option<RpcError> },
    Join(String),
    JoinRequest(UserId),
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RpcError {
    pub code: Option<i64>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PayloadError {
    Json(String),
    NotObject,
    Member(&'static str),
}

impl std::fmt::Display for PayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PayloadError::Json(e) => write!(f, "not JSON: {e}"),
            PayloadError::NotObject => f.write_str("JSON, but not an object"),
            PayloadError::Member(m) => write!(f, "its member `{m}` has the wrong type or length"),
        }
    }
}

impl std::error::Error for PayloadError {}

fn object(bytes: &[u8]) -> Result<Map<String, Value>, PayloadError> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| PayloadError::Json(ssx_core::text::shown_max(&e.to_string(), MESSAGE_CHARS).to_string()))?;
    match value {
        Value::Object(m) => Ok(m),
        _ => Err(PayloadError::NotObject),
    }
}

fn name<'a>(m: &'a Map<String, Value>, key: &'static str, max: usize) -> Result<Option<&'a str>, PayloadError> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() <= max => Ok(Some(s)),
        Some(_) => Err(PayloadError::Member(key)),
    }
}

fn error_of(data: Option<&Value>) -> RpcError {
    let data = data.and_then(Value::as_object);
    let code = data.and_then(|d| d.get("code")).and_then(Value::as_i64);
    let message = data.and_then(|d| d.get("message")).and_then(Value::as_str).unwrap_or("");
    RpcError { code, message: ssx_core::text::shown_max(message, MESSAGE_CHARS).to_string() }
}

pub fn inbound(bytes: &[u8]) -> Result<Inbound, PayloadError> {
    let m = object(bytes)?;
    let cmd = name(&m, "cmd", NAME_MAX)?;
    let evt = name(&m, "evt", NAME_MAX)?;
    let nonce = name(&m, "nonce", NONCE_MAX)?;
    if cmd == Some("DISPATCH") && evt == Some("READY") {
        return Ok(Inbound::Ready);
    }
    if cmd == Some("DISPATCH") && evt == Some("ACTIVITY_JOIN") {
        let secret = m.get("data").and_then(|d| d.get("secret")).and_then(Value::as_str);
        let secret = secret.filter(|s| valid_word(s)).ok_or(PayloadError::Member("secret"))?;
        return Ok(Inbound::Join(secret.to_string()));
    }
    if cmd == Some("DISPATCH") && evt == Some("ACTIVITY_JOIN_REQUEST") {
        let id = m.get("data").and_then(|d| d.get("user")).and_then(|u| u.get("id")).and_then(Value::as_str);
        let id = id.filter(|id| valid_client_id(id)).and_then(|id| id.parse().ok());
        return Ok(Inbound::JoinRequest(UserId(id.ok_or(PayloadError::Member("user"))?)));
    }
    let Some(nonce) = nonce.and_then(|n| n.parse::<u64>().ok()) else {
        return Ok(Inbound::Other);
    };
    let error = (evt == Some("ERROR")).then(|| error_of(m.get("data")));
    Ok(Inbound::Reply { nonce, error })
}

pub fn close_reason(bytes: &[u8]) -> RpcError {
    match object(bytes) {
        Ok(m) => error_of(Some(&Value::Object(m))),
        Err(_) => RpcError { code: None, message: String::new() },
    }
}

#[cfg(test)]
mod tests;
