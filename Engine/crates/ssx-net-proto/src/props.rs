use crate::DecodeError;
use crate::instance::content_id;

// PORT(choice): 48 props an instance; each is a collision layer entry every client of the instance rebuilds when the
// props change and a replicated entry of 46 bytes at most; a gamemode's course marks a few gates, rails and boxes; the
// console had no scripts.
pub const MAX_PROPS: usize = 48;
// PORT(choice): 80 spans (48 live and 32 ended in the last second, which the moves and removals of a few props a
// frame fill); the view is at most `MAX_PROPS_SIZE` = 4 738 bytes, which with the 63 riders' 5 567 and the scene's 820
// bytes fits a replication message's 16 KiB; the console had no scripts.
pub const MAX_PROP_SPANS: usize = 80;
// PORT(choice): 16 objects, 1 024 bytes of ids; every object is loaded and drawn once however many props show it; the
// console had no scripts.
pub const MAX_PROP_OBJECTS: usize = 16;
pub const MAX_PROP_OBJECT_BYTES: usize = 1024;
// PORT(choice): 1/16 to 16: the smallest first scale word of the disc's 51 468 placements on its 61 tracks is 0.063,
// the largest 4 131 (8 069 with three unequal words, which `part_matrix` does not read); a prop placed is held to
// 512 m besides (`ssx_gameplay::instance::props::MAX_PROP_EXTENT_M`); the console had no scripts.
pub const MIN_PROP_SCALE: f32 = 0.0625;
pub const MAX_PROP_SCALE: f32 = 16.0;
pub const MAX_PROP_COORD_M: f32 = ssx_core::WORLD_EXTENT_M;
pub const ROTATION_TOLERANCE: f32 = 1e-3;

const SPAN_SIZE: usize = 4 + 1 + 1 + 12 + 16 + 4 + 4 + 4;
pub const MAX_PROPS_SIZE: usize = 1 + MAX_PROP_OBJECTS * 2 + MAX_PROP_OBJECT_BYTES + 1 + MAX_PROP_SPANS * SPAN_SIZE;

const F_UNTIL: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropTransform {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: f32,
}

impl PropTransform {
    pub fn check(&self) -> Result<(), String> {
        if !self.position.iter().all(|c| c.is_finite() && c.abs() <= MAX_PROP_COORD_M) {
            return Err(format!("the position {:?} lies beyond ±{MAX_PROP_COORD_M} m", self.position));
        }
        let q = self.rotation;
        let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        if !q.iter().all(|c| c.is_finite()) || (len - 1.0).abs() > ROTATION_TOLERANCE {
            return Err(format!("the rotation {q:?} is not a unit quaternion"));
        }
        if !(MIN_PROP_SCALE..=MAX_PROP_SCALE).contains(&self.scale) {
            return Err(format!("the scale {} is outside {MIN_PROP_SCALE} … {MAX_PROP_SCALE}", self.scale));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropSpan {
    pub prop: u32,
    pub object: u8,
    pub transform: PropTransform,
    pub from: u32,
    pub until: Option<u32>,
}

impl PropSpan {
    pub fn present(&self, t: f64) -> bool {
        t + 0.5 >= f64::from(self.from) && self.until.is_none_or(|u| t + 0.5 < f64::from(u))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropsView {
    objects: Vec<String>,
    spans: Vec<PropSpan>,
}

impl PropsView {
    pub fn new(objects: Vec<String>, spans: Vec<PropSpan>) -> Result<Self, String> {
        if objects.len() > MAX_PROP_OBJECTS {
            return Err(format!("{} objects (at most {MAX_PROP_OBJECTS})", objects.len()));
        }
        let bytes: usize = objects.iter().map(String::len).sum();
        if bytes > MAX_PROP_OBJECT_BYTES {
            return Err(format!("the objects' ids are {bytes} bytes (at most {MAX_PROP_OBJECT_BYTES})"));
        }
        for (i, o) in objects.iter().enumerate() {
            content_id(o, "object").map_err(|e| e.to_string())?;
            if objects[..i].contains(o) {
                return Err(format!("{o} is named twice"));
            }
        }
        if spans.len() > MAX_PROP_SPANS {
            return Err(format!("{} spans (at most {MAX_PROP_SPANS})", spans.len()));
        }
        let live = spans.iter().filter(|s| s.until.is_none()).count();
        if live > MAX_PROPS {
            return Err(format!("{live} props (at most {MAX_PROPS})"));
        }
        let mut used = vec![false; objects.len()];
        for (i, s) in spans.iter().enumerate() {
            let what = |why: String| format!("prop {} from tick {}: {why}", s.prop, s.from);
            *used.get_mut(usize::from(s.object)).ok_or_else(|| what(format!("no object {}", s.object)))? = true;
            s.transform.check().map_err(what)?;
            if s.until.is_some_and(|u| u <= s.from) {
                return Err(what("it ends before it starts".into()));
            }
            if let Some(p) = i.checked_sub(1).map(|k| &spans[k]) {
                if (p.prop, p.from) >= (s.prop, s.from) {
                    return Err(what("not after the span before it (by prop, then by start)".into()));
                }
                if p.prop == s.prop && p.until.is_none_or(|u| u > s.from) {
                    return Err(what("it starts before the prop's span before it ends".into()));
                }
            }
        }
        if let Some(k) = used.iter().position(|u| !u) {
            return Err(format!("the object {} is no span's", objects[k]));
        }
        Ok(Self { objects, spans })
    }

    pub fn objects(&self) -> &[String] {
        &self.objects
    }

    pub fn spans(&self) -> &[PropSpan] {
        &self.spans
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub fn object_of(&self, s: &PropSpan) -> &str {
        self.objects.get(usize::from(s.object)).map_or("", String::as_str)
    }

    pub fn present(&self, t: f64) -> impl Iterator<Item = &PropSpan> + '_ {
        self.spans.iter().filter(move |s| s.present(t))
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(2 + self.spans.len() * SPAN_SIZE);
        out.push(self.objects.len() as u8);
        for o in &self.objects {
            out.extend_from_slice(&(o.len() as u16).to_be_bytes());
            out.extend_from_slice(o.as_bytes());
        }
        out.push(self.spans.len() as u8);
        for s in &self.spans {
            out.extend_from_slice(&s.prop.to_be_bytes());
            out.push(s.object);
            out.push(if s.until.is_some() { F_UNTIL } else { 0 });
            let t = &s.transform;
            for x in t.position.iter().chain(&t.rotation).chain(std::iter::once(&t.scale)) {
                out.extend_from_slice(&x.to_be_bytes());
            }
            out.extend_from_slice(&s.from.to_be_bytes());
            if let Some(u) = s.until {
                out.extend_from_slice(&u.to_be_bytes());
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() > MAX_PROPS_SIZE {
            return Err(DecodeError::Size { kind: "props", expected: MAX_PROPS_SIZE, actual: bytes.len() });
        }
        let mut r = Cursor { bytes, at: 0 };
        let n = usize::from(r.u8()?);
        if n > MAX_PROP_OBJECTS {
            return Err(DecodeError::Field("props: more objects than the bound"));
        }
        let mut objects = Vec::with_capacity(n);
        for _ in 0..n {
            objects.push(r.text(MAX_PROP_OBJECT_BYTES)?);
        }
        let n = usize::from(r.u8()?);
        if n > MAX_PROP_SPANS {
            return Err(DecodeError::Field("props: more spans than the bound"));
        }
        let mut spans = Vec::with_capacity(n);
        for _ in 0..n {
            let prop = r.u32()?;
            let object = r.u8()?;
            let flags = r.u8()?;
            if flags & !F_UNTIL != 0 {
                return Err(DecodeError::Field("props: a span's flags name an unknown field"));
            }
            let position = [r.f32()?, r.f32()?, r.f32()?];
            let rotation = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
            let scale = r.f32()?;
            let from = r.u32()?;
            let until = if flags & F_UNTIL != 0 { Some(r.u32()?) } else { None };
            spans.push(PropSpan { prop, object, transform: PropTransform { position, rotation, scale }, from, until });
        }
        if r.at != bytes.len() {
            return Err(DecodeError::Field("props: bytes after its end"));
        }
        Self::new(objects, spans).map_err(|detail| DecodeError::Text { kind: "props", detail })
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], DecodeError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or(DecodeError::Field("props: shorter than its fields"))?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn text(&mut self, max: usize) -> Result<String, DecodeError> {
        let b = self.take(2)?;
        let len = usize::from(u16::from_be_bytes([b[0], b[1]]));
        if len > max {
            return Err(DecodeError::Field("props: a text longer than its bound"));
        }
        let b = self.take(len)?;
        core::str::from_utf8(b).map(str::to_string).map_err(|_| DecodeError::Field("props: a text that is not UTF-8"))
    }
}

#[cfg(test)]
mod tests;
