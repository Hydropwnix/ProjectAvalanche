use crate::item::{ItemId, ItemTexture, MAX_TEXTURES};
use crate::{ContentId, Kind};

// PORT(choice): at most two model views are open at once over all packages (each has its own camera, targets of up to
// 141 MB at its pixel cap and its subject's meshes and textures); renders run one at a time, an owner has at most four
// not done, each at most 1024 pixels on a side; the console had no model view or render a package could ask for.
pub const MAX_VIEWS: usize = 2;
pub const MAX_RENDER_SIDE: u32 = 1024;
pub const MAX_PENDING_RENDERS: usize = 4;

pub const MAX_DISTANCE: f32 = 1000.0;
pub const MAX_ITEMS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Worn {
    Content(ContentId),
    Made(Box<MadeLook>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MadeLook {
    pub id: ItemId,
    pub base: ContentId,
    pub textures: Vec<ItemTexture>,
    pub look: Option<std::sync::Arc<crate::item::WornLook>>,
}

impl Worn {
    pub fn base(&self) -> &ContentId {
        match self {
            Worn::Content(id) => id,
            Worn::Made(m) => &m.base,
        }
    }

    pub fn textures(&self) -> &[ItemTexture] {
        match self {
            Worn::Content(_) => &[],
            Worn::Made(m) => &m.textures,
        }
    }

    fn checked(&self) -> Result<(), String> {
        kind_is(self.base(), &[Kind::Gear, Kind::Board], "an item (gear, a suit among it, or a board)")?;
        if self.textures().len() > MAX_TEXTURES {
            return Err(format!("{} textures; an item replaces at most {MAX_TEXTURES}", self.textures().len()));
        }
        self.textures().iter().try_for_each(ItemTexture::checked)
    }
}

impl std::fmt::Display for Worn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Worn::Content(id) => id.fmt(f),
            Worn::Made(m) => write!(f, "{} ({})", m.id, m.base),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Rider { rider: ContentId, items: Vec<Worn> },
    Item { item: Worn, rider: Option<ContentId> },
    Model { model: ContentId, material: Option<ContentId> },
    Object { object: ContentId },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClipMode {
    Loop,
    Hold { seconds: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipSpec {
    pub clip: ContentId,
    pub mode: ClipMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: Option<f32>,
    pub target: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewSpec {
    pub subject: Subject,
    pub clip: Option<ClipSpec>,
    pub lighting: Option<ContentId>,
    pub orbit: Orbit,
}

fn kind_is(id: &ContentId, kinds: &[Kind], what: &str) -> Result<(), String> {
    if kinds.contains(&id.kind()) { Ok(()) } else { Err(format!("{id} is not {what}")) }
}

fn finite(v: f32, what: &str) -> Result<f32, String> {
    if v.is_finite() { Ok(v) } else { Err(format!("{what} is not a finite number")) }
}

impl Orbit {
    pub fn checked(self) -> Result<Orbit, String> {
        finite(self.yaw, "the yaw")?;
        let pitch = finite(self.pitch, "the pitch")?;
        if pitch.abs() > 89.0 {
            return Err(format!("the pitch {pitch}° is beyond ±89°"));
        }
        if let Some(d) = self.distance
            && !(finite(d, "the distance")? > 0.0 && d <= MAX_DISTANCE)
        {
            return Err(format!("the distance {d} m is not in (0, {MAX_DISTANCE}]"));
        }
        if let Some(t) = self.target {
            let length = t.iter().map(|v| v * v).sum::<f32>().sqrt();
            if !(t.iter().all(|v| v.is_finite()) && length <= MAX_DISTANCE) {
                return Err(format!("the target {t:?} is not within {MAX_DISTANCE} m of the origin"));
            }
        }
        Ok(self)
    }
}

impl ViewSpec {
    pub fn checked(self) -> Result<ViewSpec, String> {
        match &self.subject {
            Subject::Rider { rider, items } => {
                kind_is(rider, &[Kind::Character], "a rider (character)")?;
                if items.len() > MAX_ITEMS {
                    return Err(format!("{} items; a rider wears at most {MAX_ITEMS}", items.len()));
                }
                for i in items {
                    i.checked()?;
                }
            }
            Subject::Item { item, rider } => {
                item.checked()?;
                if let Some(r) = rider {
                    kind_is(r, &[Kind::Character], "a rider (character)")?;
                }
            }
            Subject::Model { model, material } => {
                kind_is(model, &[Kind::Model], "a model")?;
                if let Some(m) = material {
                    kind_is(m, &[Kind::Material], "a material")?;
                }
            }
            Subject::Object { object } => kind_is(object, &[Kind::Object], "a game object")?,
        }
        if let Some(c) = &self.clip {
            kind_is(&c.clip, &[Kind::Anim], "an animation clip")?;
            if matches!(self.subject, Subject::Model { .. } | Subject::Object { .. }) {
                return Err(format!("{}: only a rider or an item has a rig to animate", c.clip));
            }
            if let ClipMode::Hold { seconds } = c.mode
                && finite(seconds, "the held time")? < 0.0
            {
                return Err(format!("the held time {seconds} s is before the clip's start"));
            }
        }
        if let Some(l) = &self.lighting {
            kind_is(l, &[Kind::Lighting], "a lighting preset")?;
        }
        Ok(ViewSpec { orbit: self.orbit.checked()?, ..self })
    }
}

#[cfg(test)]
mod tests;
