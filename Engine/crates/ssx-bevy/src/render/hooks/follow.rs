use std::sync::Arc;

use bevy::prelude::*;
use ssx_assets::content::GameContent;
use ssx_assets::content::resolve::MaterialUse;
use ssx_assets::vault_db::Material as VaultMaterial;
use ssx_content::material::Family;

use super::runtime::{self, HookRequest, HookedMaterial};

#[derive(Clone, Debug, Default)]
pub struct FoundHook {
    pub wanted: Option<(u64, String)>,
    pub problem: Option<String>,
    pub generation: u64,
}

pub type Lookup = Arc<dyn Fn(&GameContent) -> FoundHook + Send + Sync>;

#[derive(Clone)]
pub struct HookSource {
    pub content: Arc<GameContent>,
    pub lookup: Lookup,
    pub found: FoundHook,
}

impl HookSource {
    pub fn new(content: Arc<GameContent>, lookup: Lookup) -> Self {
        let found = lookup(&content);
        HookSource { content, lookup, found }
    }

    pub fn disc_material(
        content: Arc<GameContent>,
        m: VaultMaterial,
        use_: MaterialUse,
        family: Family,
        drawn_by: &'static str,
        request_of: fn(&str, Arc<str>) -> HookRequest,
    ) -> Self {
        let lookup: Lookup = Arc::new(move |c: &GameContent| {
            let generation = c.generation();
            let Some(def) = c.material_override_for(&m, use_) else {
                return FoundHook { generation, ..FoundHook::default() };
            };
            match runtime::material_hook(&def, family, drawn_by, request_of) {
                Ok(hash) => FoundHook {
                    wanted: hash.map(|h| (h, format!("{}:{}", family.as_str(), m.name))),
                    problem: None,
                    generation,
                },
                Err(why) => FoundHook { wanted: None, problem: Some(why), generation },
            }
        });
        HookSource::new(content, lookup)
    }

    pub fn ribbon(content: Arc<GameContent>) -> Self {
        let lookup: Lookup = Arc::new(|c: &GameContent| {
            let generation = c.generation();
            let Some(h) = c.ribbon_hook() else { return FoundHook { generation, ..FoundHook::default() } };
            let text = match h.text {
                Ok(text) => text,
                Err(why) => {
                    let problem = format!("{}'s shader hook {} is not used ({why})", h.package, h.file);
                    return FoundHook { wanted: None, problem: Some(problem), generation };
                }
            };
            let hash = runtime::request(HookRequest::ribbon(&h.file, text));
            let problem = runtime::refusal(hash)
                .map(|why| format!("{}'s shader hook {} is not used (refused: {why})", h.package, h.file));
            FoundHook { wanted: Some((hash, "ribbon".to_string())), problem, generation }
        });
        HookSource::new(content, lookup)
    }
}

pub trait FollowedMaterial: HookedMaterial {
    fn set_hook_wanted(&mut self, wanted: Option<(u64, String)>);
}

struct Followed<M: Asset> {
    source: HookSource,
    seen: u64,
    materials: Vec<AssetId<M>>,
}

#[derive(Resource)]
pub struct FollowedHooks<M: Asset> {
    list: Vec<Followed<M>>,
}

impl<M: Asset> Default for FollowedHooks<M> {
    fn default() -> Self {
        FollowedHooks { list: Vec::new() }
    }
}

impl<M: Asset> FollowedHooks<M> {
    pub fn add(&mut self, what: &str, source: &HookSource, materials: Vec<AssetId<M>>) {
        if let Some(why) = &source.found.problem {
            warn!("{what}: {why}; the family's own shader draws");
        }
        let seen = source.found.generation;
        self.list.push(Followed { source: source.clone(), seen, materials });
    }
}

pub fn follow_content<M: FollowedMaterial>(mut followed: ResMut<FollowedHooks<M>>, mut materials: ResMut<Assets<M>>) {
    followed.list.retain_mut(|f| {
        f.materials.retain(|id| materials.contains(*id));
        !f.materials.is_empty()
    });
    for f in &mut followed.list {
        let generation = f.source.content.generation();
        if generation == f.seen {
            continue;
        }
        f.seen = generation;
        let found = (f.source.lookup)(&f.source.content);
        if let Some(why) = &found.problem {
            warn!("shader hook: {why}; the family's own shader draws");
        }
        let drawn = found.wanted.as_ref().and_then(|(hash, key)| runtime::drawn(*hash, key));
        let round = drawn.map_or(0, runtime::epoch);
        for id in &f.materials {
            let unchanged = materials.get(*id).is_none_or(|m| m.hook_wanted() == found.wanted.as_ref());
            if unchanged {
                continue;
            }
            if let Some(mut m) = materials.get_mut(*id) {
                m.set_hook_wanted(found.wanted.clone());
                m.set_hook_drawn(drawn, round);
            }
        }
        f.source.found = found;
    }
}
