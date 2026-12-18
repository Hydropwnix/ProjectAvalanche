use crate::item::generated::GeneratedId;
use crate::item::{ItemId, ItemTexture, MAX_TEXTURES};
use crate::{ContentId, Kind};

// PORT(choice): at most two model views are open at once over all packages (each has its own camera, targets of up to
// 141 MB at its pixel cap and its subject's meshes and textures); renders run one at a time, an owner has at most four
// not done, each at most 1024 pixels on a side; the console had no model view or render a package could ask for.
pub const MAX_VIEWS: usize = 2;
pub const MAX_RENDER_SIDE: u32 = 1024;
pub const MAX_PENDING_RENDERS: usize = 4;
// PORT(choice): an owner of renders (a package's scripts, the packages' render recipes together) starts at most two
// in a second (a render loads its subject off the main thread, then draws and reads back one frame); the console had
// no render a package could ask for.
pub const RENDERS_PER_SECOND: usize = 2;
// PORT(choice): a model view is at most 2048 pixels on a side and 1920 × 1080 pixels in all (a larger drawn size
// renders at the cap and is scaled up), and so is a picture of the asset viewer's preview server (a larger one is
// refused); the console had no model view a package could open.
pub const MAX_VIEW_SIDE: u32 = 2048;
pub const MAX_VIEW_PIXELS: u64 = 1920 * 1080;

pub const MAX_DISTANCE: f32 = 1000.0;

pub const MAX_PITCH: f32 = 89.0;
pub const MAX_ITEMS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Worn {
    Content(ContentId),
    Made(Box<MadeLook>),
    Generated(GeneratedLook),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeneratedLook {
    pub id: GeneratedId,
    pub kind: i64,
    pub slot: i64,
    pub rider: u32,
    pub descriptions: [u32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct MadeLook {
    pub id: ItemId,
    pub base: ContentId,
    pub textures: Vec<ItemTexture>,
    pub look: Option<std::sync::Arc<crate::item::WornLook>>,
}

impl Worn {
    pub fn base(&self) -> Option<&ContentId> {
        match self {
            Worn::Content(id) => Some(id),
            Worn::Made(m) => Some(&m.base),
            Worn::Generated(_) => None,
        }
    }

    pub fn textures(&self) -> &[ItemTexture] {
        match self {
            Worn::Content(_) | Worn::Generated(_) => &[],
            Worn::Made(m) => &m.textures,
        }
    }

    fn checked(&self) -> Result<(), String> {
        match self.base() {
            Some(base) => kind_is(base, &[Kind::Gear, Kind::Board], "an item (gear, a suit among it, or a board)")?,
            None => {
                if let Worn::Generated(g) = self
                    && !(matches!(g.kind, 0..=2) && (0..=14).contains(&g.slot))
                {
                    return Err(format!(
                        "{}: a generated item of kind {} and slot {} is not worn",
                        g.id, g.kind, g.slot
                    ));
                }
            }
        }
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
            Worn::Generated(g) => g.id.fmt(f),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Rider { rider: ContentId, items: Vec<Worn> },
    Item { item: Worn, rider: Option<ContentId> },
    Model { model: ContentId, material: Option<ContentId> },
    Object { object: ContentId },
    Look { look: u32, rider: Option<ContentId> },
}

impl std::fmt::Display for Subject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let on = |r: &Option<ContentId>| r.as_ref().map(|r| format!(" on {r}")).unwrap_or_default();
        match self {
            Subject::Rider { rider, items } => {
                let items: Vec<String> = items.iter().map(ToString::to_string).collect();
                write!(f, "{rider}")?;
                if !items.is_empty() {
                    write!(f, " in {}", items.join(", "))?;
                }
                Ok(())
            }
            Subject::Item { item, rider } => write!(f, "{item}{}", on(rider)),
            Subject::Model { model, material: Some(m) } => write!(f, "{model} with {m}"),
            Subject::Model { model, material: None } => model.fmt(f),
            Subject::Object { object } => object.fmt(f),
            Subject::Look { look, rider } => write!(f, "look {look:#010x}{}", on(rider)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    pub rider: Option<ContentId>,
    pub dress: Vec<Worn>,
    pub item: Option<Worn>,
    pub model: Option<ContentId>,
    pub material: Option<ContentId>,
    pub object: Option<ContentId>,
}

pub const NOTHING: &str = "nothing to show: a rider, an item, a model or an object";

pub fn compose(n: Named) -> Result<Option<Subject>, String> {
    if !n.dress.is_empty() && (n.rider.is_none() || n.item.is_some()) {
        return Err("suit, board and gear dress a rider (without an item)".into());
    }
    if n.material.is_some() && n.model.is_none() {
        return Err("material goes with a model".into());
    }
    Ok(Some(match (n.rider, n.item, n.model, n.object) {
        (rider, Some(item), None, None) => Subject::Item { item, rider },
        (Some(rider), None, None, None) => Subject::Rider { rider, items: n.dress },
        (None, None, Some(model), None) => Subject::Model { model, material: n.material },
        (None, None, None, Some(object)) => Subject::Object { object },
        (None, None, None, None) => return Ok(None),
        _ => return Err("a view shows one subject: a rider or an item, a model, or an object".into()),
    }))
}

pub fn clip(anim: Option<ContentId>, hold: Option<f32>) -> Result<Option<ClipSpec>, String> {
    match (anim, hold) {
        (Some(clip), hold) => {
            Ok(Some(ClipSpec { clip, mode: hold.map_or(ClipMode::Loop, |seconds| ClipMode::Hold { seconds }) }))
        }
        (None, Some(_)) => Err("hold goes with an anim".into()),
        (None, None) => Ok(None),
    }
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
        if pitch.abs() > MAX_PITCH {
            return Err(format!("the pitch {pitch}° is beyond ±{MAX_PITCH}°"));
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
            Subject::Look { rider, .. } => {
                if let Some(r) = rider {
                    kind_is(r, &[Kind::Character], "a rider (character)")?;
                }
            }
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
