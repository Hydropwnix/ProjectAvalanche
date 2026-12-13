use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

use ssx_content::live::view::Subject;
use ssx_content::{ContentId, Kind};

use crate::career::CareerDb;
use crate::career::data::Description;
use crate::character::{DEFAULT_CHARACTER, GearItem};
use crate::content::characters::DiscRiders;
use crate::content::textures::fe_texture_id;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotPictured {
    Nothing(String),
    NoModel(String),
}

impl fmt::Display for NotPictured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotPictured::Nothing(why) | NotPictured::NoModel(why) => f.write_str(why),
        }
    }
}

pub fn meshless(big_root: &Path) -> Result<BTreeSet<u32>, String> {
    const CLASS_EQUIPMENT: u32 = ssx_formats::attrib::fnv1(b"equipment_description");
    crate::vault_db::with_all_db(big_root, |db| {
        let mut out = BTreeSet::new();
        for (key, _) in db.collections_of_all(CLASS_EQUIPMENT) {
            if crate::character::description_dresses_mesh(db, key)? == Some(false) {
                out.insert(key);
            }
        }
        Ok(out)
    })
    .map_err(|e| format!("the equipment's models: {e:#}"))
}

pub fn picturing<'a>(db: &'a CareerDb, target: &ContentId) -> Vec<&'a Description> {
    let mut out: Vec<&Description> = db
        .descriptions
        .iter()
        .filter(|d| !d.icon.is_empty() && fe_texture_id(&d.icon).as_ref() == Some(target))
        .collect();
    out.sort_by_key(|d| d.key);
    out
}

fn dresses(d: &Description) -> bool {
    matches!(d.slot, 12 | 13) || usize::try_from(d.slot).ok().and_then(GearItem::from_slot).is_some()
}

// PORT(choice): of the descriptions sharing one icon (12 icons on the disc: `pulsegoggles0`-`5` and the head lamp's
// colours, one description per rider each; `smoke`, 11) the render dresses the one of `wearer`, else the default
// rider's (alex), else one of no rider, else the first by key; they are the same item's looks, one picture each rider
// would show. The console drew the icon file and rendered nothing.
pub fn pictured(
    db: &CareerDb,
    disc: Option<&DiscRiders>,
    meshless: &BTreeSet<u32>,
    target: &ContentId,
    wearer: Option<&ContentId>,
) -> Result<Subject, NotPictured> {
    let all = picturing(db, target);
    if all.is_empty() {
        return Err(NotPictured::Nothing(
            "the game pictures nothing with it (no equipment look names it as its icon)".into(),
        ));
    }
    let with_model: Vec<&Description> = all.iter().copied().filter(|d| dresses(d)).collect();
    let Some(&first) = with_model.first() else {
        let slot = all[0].slot;
        return Err(NotPictured::Nothing(format!(
            "it pictures a look of no model (slot {slot}: a boost, smoke or a geotag)"
        )));
    };
    let key_of = |id: &ContentId| -> Option<u32> {
        if id.namespace() == ssx_content::BASE_NAMESPACE {
            disc?.key(id)
        } else {
            Some(crate::content::characters::career::content_key(id))
        }
    };
    let default = ContentId::new(ssx_content::BASE_NAMESPACE, Kind::Character, DEFAULT_CHARACTER).ok();
    let of = |rider: Option<&ContentId>| {
        let key = rider.and_then(key_of)?;
        with_model.iter().copied().find(|d| d.rider == key)
    };
    let chosen = of(wearer)
        .or_else(|| of(default.as_ref()))
        .or_else(|| with_model.iter().copied().find(|d| d.rider == 0))
        .unwrap_or(first);
    let rider = match chosen.rider {
        0 => wearer.cloned(),
        key => {
            let id = db.riders.iter().find(|r| r.key == key).and_then(|r| match &r.content {
                Some(c) => Some(c.id.clone()),
                None => disc?.id_of(Kind::Character, key).cloned(),
            });
            let why = || {
                NotPictured::Nothing(format!("look {:#010x}: its rider {key:#010x} is not a career rider", chosen.key))
            };
            Some(id.ok_or_else(why)?)
        }
    };
    if meshless.contains(&chosen.key) {
        let whose = rider.as_ref().map_or_else(|| "no rider".to_string(), ToString::to_string);
        return Err(NotPictured::NoModel(format!(
            "its look {:#010x} ({whose}) has no model: the item's reference reaches no mesh in the vaults",
            chosen.key
        )));
    }
    Ok(Subject::Look { look: chosen.key, rider })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(key: u32, slot: i64, icon: &str) -> Description {
        Description { key, rider: 0, id: 0, slot, excluded: false, icon: format!("assets/equipmentIcons/{icon}.dds") }
    }

    #[test]
    fn a_look_without_a_model_is_refused_as_such_and_a_boost_as_nothing() {
        let db = CareerDb {
            descriptions: vec![look(5, 3, "x_armor_0"), look(6, 8, "boost_x"), look(7, 3, "y_armor_0")],
            ..CareerDb::default()
        };
        let id = |icon: &str| fe_texture_id(&format!("assets/equipmentIcons/{icon}.dds")).unwrap();
        let meshless = BTreeSet::from([5]);
        assert!(matches!(pictured(&db, None, &meshless, &id("x_armor_0"), None), Err(NotPictured::NoModel(_))));
        assert_eq!(pictured(&db, None, &meshless, &id("y_armor_0"), None), Ok(Subject::Look { look: 7, rider: None }));
        assert!(matches!(pictured(&db, None, &meshless, &id("boost_x"), None), Err(NotPictured::Nothing(_))));
        assert!(matches!(pictured(&db, None, &meshless, &id("nothing_names_it"), None), Err(NotPictured::Nothing(_))));
        let none = BTreeSet::new();
        assert_eq!(pictured(&db, None, &none, &id("x_armor_0"), None), Ok(Subject::Look { look: 5, rider: None }));
    }
}
