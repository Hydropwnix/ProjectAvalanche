use super::{check_material, parse_hash};
use crate::hash::ContentHash;
use crate::profile_state::{Fields, MAX_TEXT, StateValue};
use crate::shader::look::{Finish, Glow, Look, MAX_MASKS, MAX_PARTS, Part};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemMask {
    pub material: String,
    pub hash: ContentHash,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemLook {
    pub hook: Option<String>,
    pub masks: Vec<ItemMask>,
    pub parts: Vec<Part>,
    pub whole: Part,
}

pub const FIELD: &str = "look";
const HOOK_FIELD: &str = "look_hook";

fn part_field(n: usize) -> String {
    format!("look_part_{n}")
}

fn mask_fields(n: usize) -> (String, String) {
    (format!("look_mask_{n}_material"), format!("look_mask_{n}_file"))
}

pub fn is_look_field(name: &str) -> bool {
    name == FIELD || name.starts_with("look_")
}

impl ItemLook {
    pub fn checked(self) -> Result<ItemLook, String> {
        check_mask_materials(self.masks.iter().map(|m| m.material.as_str()))?;
        let values = Look { hook: self.hook, masks: Vec::new(), parts: self.parts, whole: self.whole };
        let values = check_values(values)?;
        Ok(ItemLook { hook: values.hook, masks: self.masks, parts: values.parts, whole: values.whole })
    }

    pub fn values(&self) -> Look {
        Look { hook: self.hook.clone(), masks: Vec::new(), parts: self.parts.clone(), whole: self.whole }
    }

    pub fn mask_of(&self, material: &str) -> Option<&ContentHash> {
        self.masks.iter().find(|m| m.material == material).map(|m| &m.hash)
    }

    pub fn to_fields(&self, f: &mut Fields) {
        f.insert(FIELD.into(), StateValue::Text(part_text(&self.whole)));
        if let Some(h) = &self.hook {
            f.insert(HOOK_FIELD.into(), StateValue::Text(h.clone()));
        }
        for (i, p) in self.parts.iter().enumerate() {
            f.insert(part_field(i + 1), StateValue::Text(part_text(p)));
        }
        for (i, m) in self.masks.iter().enumerate() {
            let (material, file) = mask_fields(i + 1);
            f.insert(material, StateValue::Text(m.material.clone()));
            f.insert(file, StateValue::Text(m.hash.to_string()));
        }
    }

    pub fn from_fields(f: &Fields) -> Option<Result<ItemLook, String>> {
        let whole = match f.get(FIELD)? {
            StateValue::Text(t) if t.len() <= MAX_TEXT => t,
            _ => return Some(Err(format!("{FIELD}: a text of at most {MAX_TEXT} bytes"))),
        };
        Some(read(f, whole))
    }
}

pub fn check_values(values: Look) -> Result<Look, String> {
    if let Some(h) = &values.hook
        && h.len() > MAX_TEXT
    {
        return Err(format!("look.hook: a path of {} bytes (an item keeps at most {MAX_TEXT})", h.len()));
    }
    values.checked_values()
}

pub fn check_mask_materials<'a>(materials: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let materials: Vec<&str> = materials.into_iter().collect();
    if materials.len() > MAX_MASKS {
        return Err(format!("look.masks: {} (at most {MAX_MASKS})", materials.len()));
    }
    for (i, m) in materials.iter().enumerate() {
        let at = format!("look.masks[{}].material", i + 1);
        check_material(m).map_err(|e| format!("{at}: {e}"))?;
        if materials[..i].contains(m) {
            return Err(format!("{at}: {m} has a mask already"));
        }
    }
    Ok(())
}

fn read(f: &Fields, whole: &str) -> Result<ItemLook, String> {
    let text = |k: &str| match f.get(k) {
        None => Ok(None),
        Some(StateValue::Text(t)) if t.len() <= MAX_TEXT => Ok(Some(t.as_str())),
        Some(_) => Err(format!("{k}: a text of at most {MAX_TEXT} bytes")),
    };
    let hook = text(HOOK_FIELD)?.map(str::to_string);
    let mut parts = Vec::new();
    for n in 1..=MAX_PARTS + 1 {
        let k = part_field(n);
        let Some(t) = text(&k)? else { break };
        if n > MAX_PARTS {
            return Err(format!("{k}: more than {MAX_PARTS} parts"));
        }
        parts.push(parse_part(t, &k)?);
    }
    let mut masks = Vec::new();
    for n in 1..=MAX_MASKS + 1 {
        let (mk, fk) = mask_fields(n);
        let (material, file) = (text(&mk)?, text(&fk)?);
        let (material, file) = match (material, file) {
            (None, None) => break,
            (Some(m), Some(h)) => (m, h),
            _ => return Err(format!("look_mask_{n}: a material and a file, both")),
        };
        if n > MAX_MASKS {
            return Err(format!("look_mask_{n}: more than {MAX_MASKS} masks"));
        }
        let hash = parse_hash(file).ok_or_else(|| format!("{fk}: 64 hex digits"))?;
        masks.push(ItemMask { material: material.to_string(), hash });
    }
    let whole = parse_part(whole, FIELD)?;
    ItemLook { hook, masks, parts, whole }.checked()
}

fn number_text(v: f32) -> String {
    let (plain, exp) = (format!("{v}"), format!("{v:e}"));
    if exp.len() < plain.len() { exp } else { plain }
}

pub fn part_text(p: &Part) -> String {
    let mut out = Vec::new();
    if let Some(c) = p.colour {
        out.push(format!("colour={c:06x}"));
    }
    if let Some(f) = p.finish {
        out.push(format!("finish={},{},{}", number_text(f.specular), number_text(f.eccentricity), number_text(f.rim)));
    }
    if let Some(g) = p.glow {
        let colour = g.colour.map_or_else(|| "own".to_string(), |c| format!("{c:06x}"));
        let always = if g.always { ",always" } else { "" };
        out.push(format!("glow={colour},{}{always}", number_text(g.intensity)));
    }
    out.join(" ")
}

fn colour_of(s: &str, at: &str) -> Result<u32, String> {
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{at}: {s:?} is not a colour of six hex digits"));
    }
    u32::from_str_radix(s, 16).map_err(|e| format!("{at}: {e}"))
}

fn number_of(s: &str, at: &str) -> Result<f32, String> {
    s.parse::<f32>().map_err(|_| format!("{at}: {s:?} is not a number"))
}

pub fn parse_part(t: &str, at: &str) -> Result<Part, String> {
    let mut p = Part::default();
    if t.is_empty() {
        return Ok(p);
    }
    let mut last = 0;
    for token in t.split(' ') {
        let (key, value) = token.split_once('=').ok_or_else(|| format!("{at}: {token:?} is not key=value"))?;
        let order = match key {
            "colour" => 1,
            "finish" => 2,
            "glow" => 3,
            _ => return Err(format!("{at}: no key {key:?} (colour, finish, glow)")),
        };
        if order <= last {
            return Err(format!("{at}: {key} twice or out of order (colour, finish, glow)"));
        }
        last = order;
        let here = format!("{at}.{key}");
        let items: Vec<&str> = value.split(',').collect();
        match (order, items.as_slice()) {
            (1, [c]) => p.colour = Some(colour_of(c, &here)?),
            (2, [s, e, r]) => {
                let (specular, eccentricity, rim) = (number_of(s, &here)?, number_of(e, &here)?, number_of(r, &here)?);
                p.finish = Some(Finish { specular, eccentricity, rim });
            }
            (3, [c, i, rest @ ..]) if rest.is_empty() || rest == ["always"] => {
                let colour = if *c == "own" { None } else { Some(colour_of(c, &here)?) };
                p.glow = Some(Glow { colour, intensity: number_of(i, &here)?, always: !rest.is_empty() });
            }
            (1, _) => return Err(format!("{here}: one colour expected")),
            (2, _) => return Err(format!("{here}: three numbers expected (specular, eccentricity, rim)")),
            _ => return Err(format!("{here}: a colour (or own), an intensity and perhaps always expected")),
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests;
