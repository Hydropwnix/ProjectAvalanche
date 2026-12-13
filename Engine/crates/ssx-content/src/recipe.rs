pub mod cache;
mod parse;
mod source;

pub use parse::{CAMERA_KEYS, GEAR_KINDS, ID_KEYS, KEYS, parse};
pub use source::{Ready, RecipeSource, source_name};

use crate::glob::{Budget, Exhausted, Pattern};
use crate::live::view::{ClipSpec, Orbit, Subject};
use crate::{ContentId, Kind};

pub const MAX_SIDE: u32 = crate::live::view::MAX_RENDER_SIDE;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Id(ContentId),
    Pattern { text: String, namespace: String, path: Pattern },
}

impl Target {
    pub fn matches(&self, id: &ContentId, budget: &mut Budget) -> Result<bool, Exhausted> {
        match self {
            Target::Id(t) => Ok(t == id),
            Target::Pattern { namespace, path, .. } => {
                if id.kind() != Kind::Texture || id.namespace() != namespace {
                    return Ok(false);
                }
                path.matches(id.path(), budget)
            }
        }
    }

    pub fn namespace(&self) -> &str {
        match self {
            Target::Id(id) => id.namespace(),
            Target::Pattern { namespace, .. } => namespace,
        }
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Id(id) => id.fmt(f),
            Target::Pattern { text, .. } => f.write_str(text),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecipeSubject {
    Named(Subject),
    Pictured { wearer: Option<ContentId> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub target: Target,
    pub subject: RecipeSubject,
    pub clip: Option<ClipSpec>,
    pub lighting: Option<ContentId>,
    pub orbit: Orbit,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub package: String,
    pub target: ContentId,
    pub spec: crate::live::view::ViewSpec,
    pub width: u32,
    pub height: u32,
}

impl Job {
    pub fn key_bytes(&self) -> Vec<u8> {
        use crate::live::view::{ClipMode, Worn};
        fn text(out: &mut Vec<u8>, tag: &str, s: &str) {
            out.extend(tag.as_bytes());
            out.extend((s.len() as u32).to_le_bytes());
            out.extend(s.as_bytes());
        }
        fn opt(out: &mut Vec<u8>, tag: &str, id: &Option<ContentId>) {
            text(out, tag, id.as_ref().map_or("", ContentId::as_str));
        }
        fn worn(out: &mut Vec<u8>, w: &Worn) {
            match w {
                Worn::Content(id) => text(out, "worn", id.as_str()),
                Worn::Made(m) => text(out, "made", &m.id.to_string()),
                Worn::Generated(g) => text(out, "generated", &g.id.to_string()),
            }
        }
        let mut out = Vec::new();
        text(&mut out, "target", self.target.as_str());
        match &self.spec.subject {
            Subject::Rider { rider, items } => {
                text(&mut out, "rider", rider.as_str());
                items.iter().for_each(|w| worn(&mut out, w));
            }
            Subject::Item { item, rider } => {
                worn(&mut out, item);
                opt(&mut out, "on", rider);
            }
            Subject::Model { model, material } => {
                text(&mut out, "model", model.as_str());
                opt(&mut out, "material", material);
            }
            Subject::Object { object } => text(&mut out, "object", object.as_str()),
            Subject::Look { look, rider } => {
                text(&mut out, "look", &format!("{look:08x}"));
                opt(&mut out, "on", rider);
            }
        }
        if let Some(c) = &self.spec.clip {
            text(&mut out, "clip", c.clip.as_str());
            if let ClipMode::Hold { seconds } = c.mode {
                out.extend(seconds.to_bits().to_le_bytes());
            }
        }
        opt(&mut out, "lighting", &self.spec.lighting);
        let o = &self.spec.orbit;
        out.extend(b"orbit");
        let target = o.target.unwrap_or([f32::NAN; 3]);
        for v in [o.yaw, o.pitch, o.distance.unwrap_or(f32::NAN)].into_iter().chain(target) {
            out.extend(v.to_bits().to_le_bytes());
        }
        out.extend(b"size");
        out.extend(self.width.to_le_bytes());
        out.extend(self.height.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests;
