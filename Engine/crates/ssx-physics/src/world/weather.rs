use std::path::Path;

use anyhow::{Result, bail};
use glam::Vec3;
use ssx_formats::attrib::Value;

pub const CLASS: u32 = 0x12E9_5823;
pub const DEFAULT: u32 = 0x2EA8_FB98;
pub const PRECIPITATION: u32 = 0xDCBF_0320;
pub const DIRECTION: u32 = 0x3379_A74D;
pub const SPEED: u32 = 0xB967_E897;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherPreset {
    pub precipitation: f32,
    pub direction: Vec3,
    pub speed: f32,
}

impl WeatherPreset {
    pub fn read(db: &ssx_assets::vault_db::Db, collection: u32) -> Result<Self> {
        if db.find(CLASS, collection).is_none() {
            return Ok(Self::default());
        }
        let value = |key: u32| -> Result<Option<Value>> {
            let field = db.field(CLASS, collection, key)?;
            Ok(field.and_then(|f| ssx_assets::vault_db::single(&f.data).cloned()))
        };
        let float = |key: u32| -> Result<f32> {
            match value(key)? {
                None => Ok(0.0),
                Some(Value::Float(f)) => Ok(f),
                Some(v) => bail!("weather {collection:#010x} field {key:#010x}: {v:?} is no Float"),
            }
        };
        let direction = match value(DIRECTION)? {
            None => Vec3::ZERO,
            Some(Value::Vector3(v)) => Vec3::from_array(v),
            Some(v) => bail!("weather {collection:#010x} field {DIRECTION:#010x}: {v:?} is no Vector3"),
        };
        Ok(Self { precipitation: float(PRECIPITATION)?, direction, speed: float(SPEED)? })
    }

    pub fn load(big_root: &Path) -> Result<Self> {
        ssx_assets::vault_db::with_all_db(big_root, |db| Self::read(db, DEFAULT))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Precipitation = 0,
    Direction = 1,
    Speed = 2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeatherStacks {
    pub precipitation: Vec<(f32, u32)>,
    pub direction: Vec<(Vec3, u32)>,
    pub speed: Vec<(f32, u32)>,
    pub next_id: u32,
    pub changes: [u32; 3],
}

impl WeatherStacks {
    pub fn new(preset: &WeatherPreset) -> Self {
        let mut w = WeatherStacks {
            precipitation: Vec::new(),
            direction: Vec::new(),
            speed: Vec::new(),
            next_id: 1,
            changes: [0; 3],
        };
        w.push_precipitation(preset.precipitation);
        w.push_direction(preset.direction);
        w.push_speed(preset.speed);
        w
    }

    fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn push_precipitation(&mut self, x: f32) -> u32 {
        let id = self.id();
        self.precipitation.push((x, id));
        self.changes[Channel::Precipitation as usize] += 1;
        id
    }

    pub fn push_direction(&mut self, d: Vec3) -> u32 {
        let id = self.id();
        self.direction.push((d, id));
        self.changes[Channel::Direction as usize] += 1;
        id
    }

    pub fn push_speed(&mut self, s: f32) -> u32 {
        let id = self.id();
        self.speed.push((s, id));
        self.changes[Channel::Speed as usize] += 1;
        id
    }

    pub fn pop(&mut self, channel: Channel, id: u32) {
        match channel {
            Channel::Precipitation => self.precipitation.retain(|e| e.1 != id),
            Channel::Direction => self.direction.retain(|e| e.1 != id),
            Channel::Speed => self.speed.retain(|e| e.1 != id),
        }
        self.changes[channel as usize] += 1;
    }

    pub fn targets(&self) -> (f32, Vec3, f32) {
        (
            self.precipitation.last().map_or(0.0, |e| e.0),
            self.direction.last().map_or(Vec3::ZERO, |e| e.0),
            self.speed.last().map_or(0.0, |e| e.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushes_pop_back_to_the_default_preset() {
        let preset = WeatherPreset { precipitation: 0.0, direction: Vec3::NEG_X, speed: 0.0 };
        let mut w = WeatherStacks::new(&preset);
        assert_eq!(w.targets(), (0.0, Vec3::NEG_X, 0.0));
        let a = w.push_precipitation(0.5);
        let b = w.push_precipitation(1.0);
        w.pop(Channel::Precipitation, a);
        assert_eq!(w.targets().0, 1.0, "the top stays");
        w.pop(Channel::Precipitation, b);
        assert_eq!(w.targets().0, 0.0);
        assert_eq!(w.changes, [5, 1, 1]);
    }
}
