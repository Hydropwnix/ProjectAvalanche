#[cfg(feature = "scripts")]
use bevy::prelude::Resource;

#[cfg(feature = "scripts")]
#[derive(Resource, Debug, Default)]
pub struct MapRelaunch {
    pub asked: bool,
    pub pending: bool,
    pub launched: bool,
    pub failed: Option<String>,
}

#[cfg(feature = "scripts")]
impl MapRelaunch {
    pub fn holds_host(&self) -> bool {
        self.asked || self.pending || self.launched
    }
}

pub fn rider_key(ui: &crate::shell::game_mode::GameUiRes, character: &str) -> Result<u32, String> {
    let id: ssx_content::ContentId = character.parse().map_err(|e: ssx_content::id::IdError| e.to_string())?;
    if id.kind() != ssx_content::Kind::Character {
        return Err(format!("{id} is not a character id"));
    }
    let fe = ui.fe.as_ref().ok_or("the game has no front end")?;
    let by_content = fe.career.riders.iter().find(|r| r.content.as_ref().is_some_and(|c| c.id == id));
    let disc = || {
        (id.namespace() == ssx_content::BASE_NAMESPACE)
            .then(|| fe.career.riders.iter().find(|r| r.content.is_none() && r.name == id.path()))
            .flatten()
    };
    by_content.or_else(disc).map(|r| r.key).ok_or_else(|| format!("this game's career has no rider {id}"))
}
