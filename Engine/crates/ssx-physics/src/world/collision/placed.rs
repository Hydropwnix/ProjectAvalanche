use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use ssx_assets::track_objects::{AudioName, Placement};
use ssx_content::model::Collision;

use super::{Cluster, CollisionWorld, PropEntity};

#[derive(Clone, Debug)]
pub struct PlacedProp {
    pub key: u64,
    pub object: String,
    pub audio: Option<AudioName>,
    pub collision: Arc<Collision>,
    pub placement: Placement,
}

#[derive(Clone, Debug)]
pub struct PropObject {
    pub collision: Option<Arc<Collision>>,
    pub audio: Option<AudioName>,
    pub triangles: Vec<[glam::Vec3; 3]>,
}

struct Resolved {
    collision: Option<Arc<Collision>>,
    audio: Option<AudioName>,
    controller: Option<ssx_content::ContentId>,
}

pub const MAX_PROP_OBJECT_TRIANGLES: usize = 8192;

impl PropObject {
    pub fn resolve(
        content: &ssx_assets::content::GameContent,
        object: &ssx_content::ContentId,
    ) -> Result<Self, String> {
        use ssx_content::BASE_NAMESPACE;
        let failed = |e: String| format!("{object}: {e}");
        let (o, file) = if content.has(object) {
            let o = content.map_object(object).map_err(|e| failed(e.to_string()))?;
            let disc = o.collision.is_none() && o.source == BASE_NAMESPACE;
            let file = if disc { content.disc_object(object).map_err(|e| failed(format!("{e:#}")))?.1 } else { None };
            (Resolved { collision: o.collision, audio: o.audio, controller: o.controller }, file)
        } else if object.namespace() == BASE_NAMESPACE && object.kind() == ssx_content::Kind::Object {
            let (def, file) = content.disc_object(object).map_err(|e| failed(format!("{e:#}")))?;
            let collision = match def.collision {
                ssx_content::object::ObjectCollision::Decoded { collision, .. } => Some(collision),
                _ => None,
            };
            (Resolved { collision, audio: def.audio, controller: def.controller }, file)
        } else {
            return Err(failed("no source provides it".into()));
        };
        if let Some((file, false)) = file {
            return Err(failed(format!(
                "its collision {file} is not in this game's data (a server takes it with `avalanche-server setup \
                 --with collision`)"
            )));
        }
        if let Some(c) = &o.controller {
            return Err(failed(format!(
                "an entity (its controller {c} is run by the session's controllers): a prop is a static object"
            )));
        }
        let count = o.collision.as_ref().map_or(0, |c| c.triangle_count());
        if count > MAX_PROP_OBJECT_TRIANGLES {
            return Err(format!(
                "{object}: its collision is {count} triangles (at most {MAX_PROP_OBJECT_TRIANGLES} a prop)"
            ));
        }
        let mut triangles = Vec::with_capacity(count);
        for c in o.collision.iter().flat_map(|c| &c.clusters) {
            if !crate::props::cluster_holds(c) {
                return Err(format!("{object}: its collision has a cluster the physics world cannot hold"));
            }
            let at = |k: u8| glam::Vec3::from_array(c.vertices[usize::from(k)]);
            triangles.extend(c.triangles.iter().map(|t| [at(t[0]), at(t[1]), at(t[2])]));
        }
        Ok(Self { collision: o.collision, audio: o.audio, triangles })
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlacedLayer {
    pub world: CollisionWorld,
    pub keys: Vec<u64>,
}

impl PlacedLayer {
    pub fn build(props: &[PlacedProp]) -> (Self, usize) {
        let mut world = CollisionWorld::default();
        let mut keys = Vec::with_capacity(props.len());
        let mut left_out = 0;
        for p in props {
            let entity = world.add_entity(PropEntity { object: p.object.clone(), audio: p.audio.clone() });
            left_out += crate::props::push_placement_parts(&mut world, &p.collision, &p.placement, entity);
            keys.push(p.key);
        }
        world.finish();
        (Self { world, keys }, left_out)
    }
}

#[derive(Default)]
pub struct Placed {
    any: AtomicBool,
    layer: RwLock<Option<Arc<PlacedLayer>>>,
}

impl Placed {
    pub fn get(&self) -> Option<Arc<PlacedLayer>> {
        if !self.any.load(Ordering::Acquire) {
            return None;
        }
        self.layer.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set(&self, layer: Option<Arc<PlacedLayer>>) {
        let layer = layer.filter(|l| !l.world.clusters.is_empty() || !l.keys.is_empty());
        let any = layer.is_some();
        *self.layer.write().unwrap_or_else(PoisonError::into_inner) = layer;
        self.any.store(any, Ordering::Release);
    }
}

impl Clone for Placed {
    fn clone(&self) -> Self {
        let p = Placed::default();
        p.set(self.get());
        p
    }
}

impl std::fmt::Debug for Placed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.get() {
            Some(l) => write!(f, "Placed({} props, {} clusters)", l.keys.len(), l.world.clusters.len()),
            None => f.write_str("Placed(none)"),
        }
    }
}

pub struct Layers<'a> {
    base: &'a CollisionWorld,
    placed: Option<Arc<PlacedLayer>>,
}

impl Layers<'_> {
    pub fn each(&self) -> impl Iterator<Item = (&CollisionWorld, u32, u32)> + '_ {
        let base = std::iter::once((self.base, 0, 0));
        let (clusters, entities) = (self.base.clusters.len() as u32, self.base.entities.len() as u32);
        base.chain(self.placed.as_deref().map(|l| (&l.world, clusters, entities)))
    }

    pub fn get(&self, k: usize) -> Option<&CollisionWorld> {
        match k {
            0 => Some(self.base),
            1 => self.placed.as_deref().map(|l| &l.world),
            _ => None,
        }
    }
}

impl CollisionWorld {
    pub fn set_placed(&self, layer: Option<Arc<PlacedLayer>>) {
        self.placed.set(layer);
    }

    pub fn placed(&self) -> Option<Arc<PlacedLayer>> {
        self.placed.get()
    }

    pub fn layers(&self) -> Layers<'_> {
        Layers { base: self, placed: self.placed.get() }
    }

    pub(super) fn at<R>(&self, ci: u32, f: impl FnOnce(&CollisionWorld, u32) -> R) -> Option<R> {
        let n = self.clusters.len() as u32;
        if ci < n {
            return Some(f(self, ci));
        }
        let layer = self.placed.get()?;
        let local = ci - n;
        ((local as usize) < layer.world.clusters.len()).then(|| f(&layer.world, local))
    }

    pub fn cluster(&self, ci: u32) -> Option<Cluster> {
        self.at(ci, |w, c| w.clusters[c as usize])
    }

    pub fn cluster_entity_of(&self, ci: u32) -> u32 {
        let base = self.entities.len() as u32;
        let local = self.at(ci, |w, c| (std::ptr::eq(w, self), w.cluster_entity.get(c as usize).copied().unwrap_or(0)));
        match local {
            Some((true, e)) => e,
            Some((false, 0)) | None => 0,
            Some((false, e)) => base.saturating_add(e),
        }
    }

    pub fn entity(&self, id: u32) -> Option<PropEntity> {
        let i = id.checked_sub(1)? as usize;
        if let Some(e) = self.entities.get(i) {
            return Some(e.clone());
        }
        let layer = self.placed.get()?;
        layer.world.entities.get(i - self.entities.len()).cloned()
    }
}

#[cfg(test)]
mod tests;
