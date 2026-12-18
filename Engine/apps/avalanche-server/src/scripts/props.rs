use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use ssx_assets::content::GameContent;
use ssx_content::ContentId;
use ssx_gameplay::instance::props::{MAX_PROP_TRIANGLES, PropShape};
use ssx_physics::collision::{MAX_PROP_OBJECT_TRIANGLES, PropObject};

const _: () = assert!(MAX_PROP_OBJECT_TRIANGLES == MAX_PROP_TRIANGLES);

// PORT(choice): 256 objects (an instance's props show 16 objects at most, `ssx_net_proto::props::MAX_PROP_OBJECTS`;
// sixteen instances' worth); the console had no scripts.
const MAX_RESOLVED: usize = 256;

#[derive(Resource, Default)]
pub struct PropShapes {
    generation: Option<u64>,
    resolved: HashMap<ContentId, Result<Arc<PropShape>, String>>,
}

impl PropShapes {
    pub fn shape(
        &mut self,
        content: &GameContent,
        generation: u64,
        object: &ContentId,
    ) -> Result<Arc<PropShape>, String> {
        if self.generation != Some(generation) {
            self.resolved.clear();
            self.generation = Some(generation);
        }
        if let Some(r) = self.resolved.get(object) {
            return r.clone();
        }
        let r = PropObject::resolve(content, object)
            .and_then(|o| PropShape::new(&o.triangles).map_err(|e| format!("{object}: {e}")))
            .map(Arc::new);
        if self.resolved.len() >= MAX_RESOLVED {
            self.resolved.clear();
        }
        self.resolved.insert(object.clone(), r.clone());
        r
    }
}
