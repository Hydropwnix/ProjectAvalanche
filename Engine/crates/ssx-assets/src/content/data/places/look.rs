use ssx_content::data::schema::{Class, FieldSchema, FieldType, Scalar};
use ssx_content::{ContentId, Kind};

pub const LIGHTING: &str = "lighting";
pub const SEAMS: &str = "seams";

pub fn lighting_field() -> FieldSchema {
    FieldSchema {
        ty: FieldType::Scalar(Scalar::Id(Kind::Lighting)),
        class: Class::Simulation,
        source: "the port's (round modevents2): the drop's time-of-day preset in place of its ge_drop's (0xC0ECED82, \
                 0x82925174), as a map's map.toml names one"
            .into(),
        note: "one of the disc's 39 presets (`ssx:lighting/<name>`); a package changes a preset by its override or \
               patch"
            .into(),
        optional: true,
    }
}

pub fn seams_field() -> FieldSchema {
    FieldSchema {
        ty: FieldType::Scalar(Scalar::Bool),
        class: Class::View,
        source: "the port's (round modevents2): the drawn edges of patches the data marks as neighbours closed where \
                 they lie at most 10 cm apart (crate::terrain::seams); the collision keeps the game's surface"
            .into(),
        note: "for the developers' test tracks, whose patches the game never draws".into(),
        optional: true,
    }
}

pub fn lighting_named(event: &toml::Table) -> Option<ContentId> {
    event.get(LIGHTING)?.as_str()?.parse().ok()
}

pub fn seams_of(event: &toml::Table) -> bool {
    event.get(SEAMS).and_then(toml::Value::as_bool).unwrap_or(false)
}

pub fn lighting_refused(id: &ContentId, known: bool) -> Option<String> {
    if id.kind() != Kind::Lighting || id.namespace() != ssx_content::BASE_NAMESPACE {
        return Some(format!(
            "{id}: an event is lit by a preset of the disc (`ssx:lighting/<name>`); a package changes a preset by its \
             override or patch"
        ));
    }
    (!known).then(|| format!("{id}: no lighting preset of the disc (`ssx-assets content ids --kind lighting`)"))
}

impl crate::content::GameContent {
    pub fn event_lighting(&self, event: u32) -> Option<crate::track_lighting::LightingPreset> {
        let added = self.added_places();
        let id = lighting_named(&added.events.get(&event)?.1)?;
        match self.map_lighting(&id) {
            Ok(p) => Some(p),
            Err(e) => {
                self.notice(format!("content: {id}: {e:#}; the drop's own lighting is used"));
                None
            }
        }
    }

    pub fn event_seams(&self, event: u32) -> bool {
        self.added_places().events.get(&event).is_some_and(|(_, e)| seams_of(e))
    }
}
