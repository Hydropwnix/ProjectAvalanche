use crate::id::{ContentId, Kind};
use crate::live::{ImageRef, LiveId};
use crate::rider::SLOTS;

pub const MAX_PARTS: usize = 8;
pub const MAX_MASKS: usize = 8;
pub const ENTRIES: usize = 1 + MAX_PARTS;
pub const UNIFORM_VECTORS: usize = 1 + 3 * ENTRIES;
pub const NO_SLOT: u32 = SLOTS.len() as u32;
pub const MAX_MASK_SIDE: u32 = 2048;
const _: () = assert!(crate::item::MAX_TEXTURE_SIDE <= MAX_MASK_SIDE);

// PORT(choice): a look's numbers within what the character effects draw, measured on the disc's 1 445 player_*
// materials (`ssx-assets vault-dump ge_attribdb.vlt --class ge_materialtype_default_player_<effect>`, all seven
// classes): the eccentricity in 0…127 (the gbuffer pass writes specularEccentricity / 127 into FrameBuffer's alpha,
// PS5 `oC0.w`, an A8R8G8B8 target resolved into GBufferTexture_NormalSpecExp, main.scrape DL_GBufferPass: 127 is the
// most the console's lighting reads; the disc's range 1…80); the specular intensity in 0…8 (twice the disc's
// strongest, 4.0, kaori_pants_15_mat); the rim multiplier in 0…8 (the effects draw the rim at 1, player_board at its
// rimMult, 0.075 on the disc's one board material); a glow's intensity, as glowEnable × glowIntensity, in 0…100 (twice
// the disc's strongest, 50: 164 apparel materials glow, at 40 or 50); every number finite. The console had no looks.
pub const MAX_SPECULAR: f32 = 8.0;
pub const MAX_ECCENTRICITY: f32 = 127.0;
pub const MAX_RIM: f32 = 8.0;
pub const MAX_GLOW: f32 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finish {
    pub specular: f32,
    pub eccentricity: f32,
    pub rim: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub colour: Option<u32>,
    pub intensity: f32,
    pub always: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Part {
    pub colour: Option<u32>,
    pub finish: Option<Finish>,
    pub glow: Option<Glow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub texture: ContentId,
    pub image: ImageRef,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub hook: Option<String>,
    pub masks: Vec<Mask>,
    pub parts: Vec<Part>,
    pub whole: Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectGlow {
    None,
    Coloured,
    Albedo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectValues {
    pub specular: Option<f32>,
    pub eccentricity: Option<f32>,
    pub rim_mult: Option<f32>,
    pub glow: Option<[f32; 3]>,
}

pub fn slot_index(name: &str) -> Option<usize> {
    SLOTS.iter().position(|s| *s == name)
}

fn within(what: &str, v: f32, max: f32) -> Result<f32, String> {
    if v.is_finite() && (0.0..=max).contains(&v) { Ok(v) } else { Err(format!("{what}: {v} (a number in 0..{max})")) }
}

fn colour(at: &str, c: u32) -> Result<u32, String> {
    if c <= 0xFF_FFFF { Ok(c) } else { Err(format!("{at}: {c:#x} (a colour 0xRRGGBB)")) }
}

pub fn rgb(c: u32) -> [f32; 3] {
    let [_, r, g, b] = c.to_be_bytes();
    [r, g, b].map(|v| f32::from(v) / 255.0)
}

impl Finish {
    fn checked(self, at: &str) -> Result<Finish, String> {
        Ok(Finish {
            specular: within(&format!("{at}.specular"), self.specular, MAX_SPECULAR)?,
            eccentricity: within(&format!("{at}.eccentricity"), self.eccentricity, MAX_ECCENTRICITY)?,
            rim: within(&format!("{at}.rim"), self.rim, MAX_RIM)?,
        })
    }
}

impl Glow {
    fn checked(self, at: &str) -> Result<Glow, String> {
        if let Some(c) = self.colour {
            colour(&format!("{at}.colour"), c)?;
        }
        Ok(Glow { intensity: within(&format!("{at}.intensity"), self.intensity, MAX_GLOW)?, ..self })
    }

    fn entry(&self) -> [f32; 4] {
        let [r, g, b] = self.colour.map_or([1.0; 3], rgb).map(|v| v * self.intensity);
        let flags = 1 | if self.always { 2 } else { 0 } | if self.colour.is_none() { 4 } else { 0 };
        [r, g, b, flags as f32]
    }
}

impl Part {
    fn checked(self, at: &str) -> Result<Part, String> {
        if let Some(c) = self.colour {
            colour(&format!("{at}.colour"), c)?;
        }
        Ok(Part {
            colour: self.colour,
            finish: self.finish.map(|f| f.checked(&format!("{at}.finish"))).transpose()?,
            glow: self.glow.map(|g| g.checked(&format!("{at}.glow"))).transpose()?,
        })
    }

    fn entry(&self) -> [[f32; 4]; 3] {
        let colour = self.colour.map_or([0.0; 4], |c| {
            let [r, g, b] = rgb(c);
            [r, g, b, 1.0]
        });
        let finish = self.finish.map_or([0.0; 4], |f| [f.specular, f.eccentricity, f.rim, 1.0]);
        [colour, finish, self.glow.map_or([0.0; 4], |g| g.entry())]
    }
}

fn check_hook(hook: Option<&str>) -> Result<(), String> {
    if let Some(h) = hook {
        crate::path::check_package_path(h, false).map_err(|e| format!("look.hook: {e}"))?;
        if !h.to_ascii_lowercase().ends_with(".wgsl") {
            return Err(format!("look.hook: {h} is not a .wgsl file"));
        }
    }
    Ok(())
}

impl Look {
    pub fn checked(self, package: &str) -> Result<Look, String> {
        check_hook(self.hook.as_deref())?;
        if self.masks.len() > MAX_MASKS {
            return Err(format!("look.masks: {} (at most {MAX_MASKS})", self.masks.len()));
        }
        if self.parts.len() > MAX_PARTS {
            return Err(format!("look.parts: {} (at most {MAX_PARTS})", self.parts.len()));
        }
        for (i, m) in self.masks.iter().enumerate() {
            let at = format!("look.masks[{}]", i + 1);
            if m.texture.kind() != Kind::Texture {
                return Err(format!("{at}.texture: {} is not a texture id", m.texture));
            }
            if self.masks[..i].iter().any(|o| o.texture == m.texture) {
                return Err(format!("{at}.texture: {} has a mask already", m.texture));
            }
            let own = match &m.image {
                ImageRef::Content(id) => id.kind() == Kind::Texture && id.namespace() == package,
                ImageRef::Live(LiveId::Generated { package: p, .. } | LiveId::User { package: p, .. }) => p == package,
                ImageRef::Live(LiveId::View { .. }) => false,
            };
            if !own {
                return Err(format!(
                    "{at}.image: {} is not one of the package's images (its texture, user picture or generated image)",
                    m.image
                ));
            }
        }
        self.checked_values()
    }

    pub fn checked_values(self) -> Result<Look, String> {
        check_hook(self.hook.as_deref())?;
        if self.parts.len() > MAX_PARTS {
            return Err(format!("look.parts: {} (at most {MAX_PARTS})", self.parts.len()));
        }
        let parts = self
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| p.checked(&format!("look.parts[{}]", i + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Look { whole: self.whole.checked("look")?, parts, ..self })
    }

    pub fn mask_of(&self, texture: &ContentId) -> Option<&ImageRef> {
        self.masks.iter().find(|m| m.texture == *texture).map(|m| &m.image)
    }

    pub fn effect(&self, glow: EffectGlow, rim: bool) -> (EffectValues, [[f32; 4]; 3]) {
        let w = &self.whole;
        let mut values = EffectValues::default();
        let mut entry = Part { colour: w.colour, finish: None, glow: None };
        if let Some(f) = w.finish {
            values.specular = Some(f.specular);
            values.eccentricity = Some(f.eccentricity);
            if rim {
                values.rim_mult = Some(f.rim);
            } else if f.rim != 1.0 {
                entry.finish = Some(f);
            }
        }
        if let Some(g) = w.glow {
            match (glow, g.colour) {
                (EffectGlow::Coloured, Some(c)) => values.glow = Some(rgb(c).map(|v| v * g.intensity)),
                (EffectGlow::Albedo, None) => values.glow = Some([g.intensity; 3]),
                _ => entry.glow = Some(g),
            }
            if g.always {
                entry.glow = Some(g);
            }
        }
        (values, entry.entry())
    }

    pub fn needs_hook(&self, entry0: &[[f32; 4]; 3], masked: bool) -> bool {
        entry0.iter().any(|e| e[3] != 0.0) || (masked && !self.parts.is_empty())
    }

    pub fn uniform(&self, masked: bool, entry0: &[[f32; 4]; 3], slot: u32) -> [[f32; 4]; UNIFORM_VECTORS] {
        let mut out = [[0.0; 4]; UNIFORM_VECTORS];
        out[0] = [self.parts.len() as f32, if masked { 1.0 } else { 0.0 }, slot.min(NO_SLOT) as f32, 0.0];
        let entries = std::iter::once(*entry0).chain(self.parts.iter().take(MAX_PARTS).map(Part::entry));
        for (k, [c, f, g]) in entries.enumerate() {
            out[1 + k] = c;
            out[1 + ENTRIES + k] = f;
            out[1 + 2 * ENTRIES + k] = g;
        }
        out
    }
}

#[cfg(test)]
mod tests;
