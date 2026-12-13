use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use ssx_content::reads::Reads;
use ssx_content::{ContentHash, ContentId, Kind, Layer, PackageSource};

use super::super::store::GameContent;

pub(super) type Signatures = Arc<BTreeMap<ContentId, ContentHash>>;

enum Given {
    Fixed(&'static str),
    Package(PathBuf),
    Stated(Option<ContentHash>),
}

struct Provider {
    name: String,
    layer: Layer,
    given: Given,
}

fn given(layer: Layer, s: &dyn ssx_content::Source, id: &ContentId) -> Given {
    match (layer, s.package_root()) {
        (_, Some(root)) => Given::Package(root.to_path_buf()),
        (Layer::Base, None) => Given::Fixed("disc"),
        (Layer::Port, None) => Given::Fixed("port"),
        _ => Given::Stated(s.content_signature(id)),
    }
}

impl GameContent {
    fn package_signatures(&self, name: &str, root: &Path) -> Result<Signatures, String> {
        let key = (name.to_string(), root.to_path_buf());
        if let Some(s) = self.recipes.signatures.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return Ok(s.clone());
        }
        let p = PackageSource::open(root).map_err(|e| format!("{name}: {e}"))?;
        let s = Arc::new(super::super::dev::signatures(&p).map_err(|e| format!("{name}: {e}"))?);
        self.recipes.signatures.lock().unwrap_or_else(PoisonError::into_inner).insert(key, s.clone());
        Ok(s)
    }

    pub(super) fn reads_signature(&self, reads: &Reads) -> Result<ContentHash, String> {
        if reads.overflow {
            return Err(format!("it read more than {} ids", ssx_content::reads::MAX_READS));
        }
        let (ids, kinds) = self.with_registry(|r| {
            let kinds: Vec<(Kind, Vec<ContentId>)> = reads
                .kinds
                .iter()
                .map(|&k| {
                    let mut members: BTreeSet<ContentId> = r
                        .list_above(Layer::Base, k)
                        .into_iter()
                        .filter(|id| r.providers(id).any(|(m, _)| m.layer > Layer::Base && !m.rendered))
                        .collect();
                    members.extend(r.patched_above(Layer::Base).into_iter().filter(|id| id.kind() == k));
                    (k, members.into_iter().collect())
                })
                .collect();
            let read: BTreeSet<&ContentId> = reads.ids.iter().chain(kinds.iter().flat_map(|(_, m)| m)).collect();
            let ids: Vec<(ContentId, Vec<Provider>, Vec<Provider>)> = read
                .into_iter()
                .map(|id| {
                    let providers = r
                        .providers(id)
                        .map(|(m, s)| Provider {
                            name: m.name.to_string(),
                            layer: m.layer,
                            given: given(m.layer, s, id),
                        })
                        .collect();
                    let patchers = r
                        .mounts_patching(id)
                        .map(|(m, s)| Provider {
                            name: m.name.to_string(),
                            layer: m.layer,
                            given: given(m.layer, s, id),
                        })
                        .collect();
                    (id.clone(), providers, patchers)
                })
                .collect();
            (ids, kinds)
        });
        let mut h = blake3::Hasher::new();
        h.update(b"ava-render-reads\0");
        let put = |h: &mut blake3::Hasher, id: &ContentId, p: &Provider| -> Result<(), String> {
            h.update(p.name.as_bytes());
            h.update(format!("\0{:?}\0", p.layer).as_bytes());
            match &p.given {
                Given::Fixed(what) => {
                    h.update(what.as_bytes());
                }
                Given::Package(root) => {
                    let s = self.package_signatures(&p.name, root)?;
                    let sig = s.get(id).ok_or_else(|| format!("{id}: {} states no hash of it", p.name))?;
                    h.update(&sig.0);
                }
                Given::Stated(Some(sig)) => {
                    h.update(&sig.0);
                }
                Given::Stated(None) => return Err(format!("{id}: {} states no hash of what it gives", p.name)),
            }
            Ok(())
        };
        for (id, providers, patchers) in &ids {
            h.update(id.as_str().as_bytes());
            h.update(format!("\0{}\0", providers.len()).as_bytes());
            for p in providers {
                put(&mut h, id, p)?;
            }
            h.update(format!("patches\0{}\0", patchers.len()).as_bytes());
            for p in patchers {
                put(&mut h, id, p)?;
            }
        }
        for (k, members) in &kinds {
            h.update(format!("listed {}\0{}\0", k.as_str(), members.len()).as_bytes());
            for id in members {
                h.update(id.as_str().as_bytes());
                h.update(b"\n");
            }
        }
        Ok(ContentHash(*h.finalize().as_bytes()))
    }
}
