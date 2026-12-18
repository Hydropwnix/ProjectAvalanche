use serde::{Deserialize, Serialize};

use crate::JoinError;
use crate::join::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawTitleUpdate", into = "RawTitleUpdate")]
pub struct TitleUpdate {
    pub version: u32,
    pub id: [u8; 32],
}

impl TitleUpdate {
    pub const WIRE_SIZE: usize = 4 + 32;

    pub fn new(version: u32, id: [u8; 32]) -> Result<Self, &'static str> {
        if version == 0 {
            return Err("a title update's version is not 0");
        }
        Ok(Self { version, id })
    }

    pub fn version_text(&self) -> String {
        ssx_formats::tu::version_text(self.version)
    }

    pub fn short(&self) -> String {
        crate::keys::to_hex(&self.id)[..8].to_string()
    }

    pub fn label(&self) -> String {
        format!("{} ({})", self.version_text(), self.short())
    }

    pub(crate) fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.version.to_be_bytes());
        out.extend_from_slice(&self.id);
    }

    pub(crate) fn read(r: &mut Cursor) -> Result<Self, JoinError> {
        let version = r.u32()?;
        let id = r.array()?;
        Self::new(version, id).map_err(JoinError::Field)
    }
}

pub fn state_text(state: Option<&TitleUpdate>) -> String {
    state.map_or_else(|| "none".to_string(), TitleUpdate::label)
}

pub(crate) fn put_state(out: &mut Vec<u8>, state: Option<&TitleUpdate>) {
    match state {
        None => out.push(0),
        Some(tu) => {
            out.push(1);
            tu.put(out);
        }
    }
}

pub(crate) fn read_state(r: &mut Cursor) -> Result<Option<TitleUpdate>, JoinError> {
    match r.u8()? {
        0 => Ok(None),
        1 => TitleUpdate::read(r).map(Some),
        _ => Err(JoinError::Field("a title-update state is 0 (none) or 1 (one follows)")),
    }
}

pub const MAX_STATE_SIZE: usize = 1 + TitleUpdate::WIRE_SIZE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleUpdateMismatch {
    pub server: Option<TitleUpdate>,
    pub client: Option<TitleUpdate>,
}

impl TitleUpdateMismatch {
    pub fn of(server: Option<TitleUpdate>, client: Option<TitleUpdate>) -> Option<Self> {
        (server != client).then_some(Self { server, client })
    }

    pub fn text(&self) -> String {
        match (&self.server, &self.client) {
            (Some(s), None) => format!("this server plays with title update {}; your game runs without it", s.label()),
            (None, Some(c)) => format!("this server plays without a title update; your game runs {}", c.label()),
            (s, c) => format!(
                "this server plays with title update {}; your game runs {}",
                state_text(s.as_ref()),
                state_text(c.as_ref())
            ),
        }
    }

    pub(crate) fn put(&self, out: &mut Vec<u8>) {
        put_state(out, self.server.as_ref());
        put_state(out, self.client.as_ref());
    }

    pub(crate) fn read(r: &mut Cursor) -> Result<Self, JoinError> {
        let server = read_state(r)?;
        let client = read_state(r)?;
        Self::of(server, client).ok_or(JoinError::Field("a title-update refusal names two equal states"))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTitleUpdate {
    version: u32,
    id: String,
}

impl TryFrom<RawTitleUpdate> for TitleUpdate {
    type Error = String;

    fn try_from(raw: RawTitleUpdate) -> Result<Self, String> {
        let id = crate::resources::from_hex32(&raw.id, "the title update's id")?;
        Self::new(raw.version, id).map_err(str::to_string)
    }
}

impl From<TitleUpdate> for RawTitleUpdate {
    fn from(tu: TitleUpdate) -> Self {
        Self { version: tu.version, id: crate::keys::to_hex(&tu.id) }
    }
}

#[cfg(test)]
mod tests;
