use crate::DecodeError;
use crate::instance::content_id;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SceneField {
    Lighting = 0,
    Sky = 1,
    Weather = 2,
    PostFx = 3,
}

impl SceneField {
    pub const ALL: [SceneField; 4] = [Self::Lighting, Self::Sky, Self::Weather, Self::PostFx];

    pub fn from_byte(b: u8) -> Option<Self> {
        Self::ALL.get(usize::from(b)).copied()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Lighting => "lighting",
            Self::Sky => "sky",
            Self::Weather => "weather",
            Self::PostFx => "post-FX",
        }
    }
}

// PORT(choice): 8 packages a field (a server runs at most a few gamemode and world resources; the game's own callers
// stack at most two: the whiteout's `whiteout_pre_lighting` and `whiteout_lighting`, `DO_SurviveUntilYouDieFog`'s
// source and target); the stack holds at most 32 entries on the server, the wire only each field's entry in force
// (`SceneView`, at most `MAX_SCENE_SIZE` = 820 bytes); the console had no scripts.
pub const MAX_PACKAGES_PER_FIELD: usize = 8;
pub const MAX_PACKAGE: usize = crate::scripts::MAX_PACKAGE;
pub const MAX_ID: usize = crate::instance::MAX_MAP_ID;
// PORT(choice): 60 s; the disc's longest is 10 s (newzeal0902/0903/0905's `GlobalLightingTrack` whiteout blends; the
// helicopter cabin's 2 s), a script may fade over a minute; a longer blend would hold a change past a round's results;
// the console had no scripts.
pub const MAX_BLEND_S: f32 = 60.0;
pub const MAX_PRECIPITATION: f32 = 1.0;
// PORT(choice): 20, four times the disc's largest push (`trigger_wthr_windspd1` and `windspd5` push 1 and 5); the
// WeatherManager reads any float (0x82967AC8), the particles' drift scales with it; the console had no scripts.
pub const MAX_WIND_SPEED: f32 = 20.0;

pub const MAX_SCENE_SIZE: usize = 1 + 2 * (2 + MAX_ID + 4) + (2 + MAX_ID) + (1 + 5 * 4) + 4 * 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherValues {
    pub precipitation: Option<f32>,
    pub wind_speed: Option<f32>,
    pub wind_direction: Option<[f32; 3]>,
}

impl WeatherValues {
    pub fn check(&self) -> Result<(), String> {
        if self.precipitation.is_none() && self.wind_speed.is_none() && self.wind_direction.is_none() {
            return Err("the weather names no channel (precipitation, windSpeed, windDirection)".into());
        }
        if let Some(p) = self.precipitation.filter(|p| !(0.0..=MAX_PRECIPITATION).contains(p)) {
            return Err(format!("precipitation {p} is outside 0 … {MAX_PRECIPITATION}"));
        }
        if let Some(s) = self.wind_speed.filter(|s| !(0.0..=MAX_WIND_SPEED).contains(s)) {
            return Err(format!("the wind speed {s} is outside 0 … {MAX_WIND_SPEED} m/s"));
        }
        if let Some(d) = self.wind_direction {
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if !d.iter().all(|x| x.is_finite()) || (len - 1.0).abs() > 1e-3 {
                return Err(format!("the wind direction {d:?} is not a unit vector"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SceneValue {
    Lighting { id: String, blend: f32 },
    Sky { id: String },
    Weather(WeatherValues),
    PostFx { id: String, blend: f32 },
}

impl SceneValue {
    pub fn field(&self) -> SceneField {
        match self {
            Self::Lighting { .. } => SceneField::Lighting,
            Self::Sky { .. } => SceneField::Sky,
            Self::Weather(_) => SceneField::Weather,
            Self::PostFx { .. } => SceneField::PostFx,
        }
    }

    pub fn blend(&self) -> f32 {
        match self {
            Self::Lighting { blend, .. } | Self::PostFx { blend, .. } => *blend,
            Self::Sky { .. } | Self::Weather(_) => 0.0,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let blend = |b: f32| {
            if (0.0..=MAX_BLEND_S).contains(&b) {
                Ok(())
            } else {
                Err(format!("a blend of {b} s (0 … {MAX_BLEND_S})"))
            }
        };
        let disc = |id: &str, kind| {
            content_id(id, kind).map_err(|e| e.to_string())?;
            if id.starts_with("ssx:") {
                Ok(())
            } else {
                Err(format!(
                    "{id}: a {kind} preset of the disc by id (`ssx:{kind}/<name>`; a package changes one by its override or patch)"
                ))
            }
        };
        match self {
            Self::Lighting { id, blend: b } => disc(id, "lighting").and_then(|()| blend(*b)),
            Self::PostFx { id, blend: b } => disc(id, "postfx").and_then(|()| blend(*b)),
            Self::Sky { id } => content_id(id, "sky").map(|_| ()).map_err(|e| e.to_string()),
            Self::Weather(w) => w.check(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneEntry {
    pub package: String,
    pub value: SceneValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneRefusal {
    Value(String),
    Full(SceneField),
}

impl std::fmt::Display for SceneRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Value(why) => f.write_str(why),
            Self::Full(field) => write!(
                f,
                "the {} holds {MAX_PACKAGES_PER_FIELD} other packages' entries (at most {MAX_PACKAGES_PER_FIELD})",
                field.name()
            ),
        }
    }
}

fn check_package(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= MAX_PACKAGE
        && name != "."
        && name != ".."
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b));
    if ok { Ok(()) } else { Err(format!("{:?} is not a package name", name.chars().take(64).collect::<String>())) }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    entries: Vec<SceneEntry>,
    blends: [f32; 4],
}

impl Scene {
    pub fn entries(&self) -> &[SceneEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn top(&self, field: SceneField) -> Option<&SceneEntry> {
        self.entries.iter().rev().find(|e| e.value.field() == field)
    }

    pub fn blend(&self, field: SceneField) -> f32 {
        self.blends[field as usize]
    }

    pub fn set(&mut self, package: &str, value: SceneValue) -> Result<(), SceneRefusal> {
        check_package(package).map_err(SceneRefusal::Value)?;
        value.check().map_err(SceneRefusal::Value)?;
        let field = value.field();
        let mine = |e: &SceneEntry| e.package == package && e.value.field() == field;
        let others = self.entries.iter().filter(|e| e.value.field() == field && !mine(e)).count();
        if others >= MAX_PACKAGES_PER_FIELD {
            return Err(SceneRefusal::Full(field));
        }
        self.entries.retain(|e| !mine(e));
        self.blends[field as usize] = value.blend();
        self.entries.push(SceneEntry { package: package.to_string(), value });
        Ok(())
    }

    pub fn clear(&mut self, package: &str, field: SceneField, blend: f32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| !(e.package == package && e.value.field() == field));
        let removed = self.entries.len() != before;
        if removed {
            self.blends[field as usize] = if blend.is_finite() { blend.clamp(0.0, MAX_BLEND_S) } else { 0.0 };
        }
        removed
    }

    pub fn withdraw(&mut self, package: &str) -> bool {
        let gone: Vec<SceneField> =
            self.entries.iter().filter(|e| e.package == package).map(|e| e.value.field()).collect();
        for f in &gone {
            self.blends[*f as usize] = 0.0;
        }
        self.entries.retain(|e| e.package != package);
        !gone.is_empty()
    }

    pub fn reset(&mut self) -> bool {
        let changed = !self.entries.is_empty() || self.blends != [0.0; 4];
        *self = Scene::default();
        changed
    }
}

const W_PRECIPITATION: u8 = 1;
const W_SPEED: u8 = 2;
const W_DIRECTION: u8 = 4;

impl Scene {
    pub fn view(&self) -> SceneView {
        let mut fields: [Option<SceneValue>; 4] = Default::default();
        for f in SceneField::ALL {
            fields[f as usize] = self.top(f).map(|e| e.value.clone());
        }
        SceneView { fields, blends: self.blends }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneView {
    pub fields: [Option<SceneValue>; 4],
    pub blends: [f32; 4],
}

impl SceneView {
    pub fn get(&self, field: SceneField) -> Option<&SceneValue> {
        self.fields[field as usize].as_ref()
    }

    pub fn blend(&self, field: SceneField) -> f32 {
        self.blends[field as usize]
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        let flags = SceneField::ALL.iter().filter(|f| self.get(**f).is_some()).fold(0u8, |a, f| a | 1 << (*f as u8));
        out.push(flags);
        let text = |out: &mut Vec<u8>, s: &str| {
            out.extend_from_slice(&(s.len() as u16).to_be_bytes());
            out.extend_from_slice(s.as_bytes());
        };
        for value in self.fields.iter().flatten() {
            match value {
                SceneValue::Lighting { id, blend } | SceneValue::PostFx { id, blend } => {
                    text(&mut out, id);
                    out.extend_from_slice(&blend.to_be_bytes());
                }
                SceneValue::Sky { id } => text(&mut out, id),
                SceneValue::Weather(w) => {
                    let mut flags = 0u8;
                    for (on, bit) in [
                        (w.precipitation.is_some(), W_PRECIPITATION),
                        (w.wind_speed.is_some(), W_SPEED),
                        (w.wind_direction.is_some(), W_DIRECTION),
                    ] {
                        if on {
                            flags |= bit;
                        }
                    }
                    out.push(flags);
                    let floats =
                        w.precipitation.into_iter().chain(w.wind_speed).chain(w.wind_direction.into_iter().flatten());
                    for x in floats {
                        out.extend_from_slice(&x.to_be_bytes());
                    }
                }
            }
        }
        for b in self.blends {
            out.extend_from_slice(&b.to_be_bytes());
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() > MAX_SCENE_SIZE {
            return Err(DecodeError::Size { kind: "scene", expected: MAX_SCENE_SIZE, actual: bytes.len() });
        }
        let mut r = Cursor { bytes, at: 0 };
        let flags = r.u8()?;
        if flags >> SceneField::ALL.len() != 0 {
            return Err(DecodeError::Field("scene: the flags name an unknown field"));
        }
        let mut view = SceneView::default();
        for field in SceneField::ALL.into_iter().filter(|f| flags & (1 << (*f as u8)) != 0) {
            let value = match field {
                SceneField::Lighting | SceneField::PostFx => {
                    let id = r.text(MAX_ID)?;
                    let blend = r.f32()?;
                    if field == SceneField::Lighting {
                        SceneValue::Lighting { id, blend }
                    } else {
                        SceneValue::PostFx { id, blend }
                    }
                }
                SceneField::Sky => SceneValue::Sky { id: r.text(MAX_ID)? },
                SceneField::Weather => {
                    let flags = r.u8()?;
                    if flags & !(W_PRECIPITATION | W_SPEED | W_DIRECTION) != 0 {
                        return Err(DecodeError::Field("scene: the weather's flags name an unknown channel"));
                    }
                    let mut w = WeatherValues::default();
                    if flags & W_PRECIPITATION != 0 {
                        w.precipitation = Some(r.f32()?);
                    }
                    if flags & W_SPEED != 0 {
                        w.wind_speed = Some(r.f32()?);
                    }
                    if flags & W_DIRECTION != 0 {
                        w.wind_direction = Some([r.f32()?, r.f32()?, r.f32()?]);
                    }
                    SceneValue::Weather(w)
                }
            };
            value.check().map_err(|detail| DecodeError::Text { kind: "scene", detail })?;
            view.fields[field as usize] = Some(value);
        }
        for b in &mut view.blends {
            *b = r.f32()?;
            if !(0.0..=MAX_BLEND_S).contains(b) {
                return Err(DecodeError::Field("scene: a field's blend outside 0 … 60 s"));
            }
        }
        if r.at != bytes.len() {
            return Err(DecodeError::Field("scene: bytes after its end"));
        }
        Ok(view)
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], DecodeError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or(DecodeError::Field("scene: shorter than its fields"))?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    fn f32(&mut self) -> Result<f32, DecodeError> {
        let b = self.take(4)?;
        Ok(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn text(&mut self, max: usize) -> Result<String, DecodeError> {
        let b = self.take(2)?;
        let len = usize::from(u16::from_be_bytes([b[0], b[1]]));
        if len > max {
            return Err(DecodeError::Field("scene: a text longer than its bound"));
        }
        let b = self.take(len)?;
        core::str::from_utf8(b).map(str::to_string).map_err(|_| DecodeError::Field("scene: a text that is not UTF-8"))
    }
}

#[cfg(test)]
mod tests;
