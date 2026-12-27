use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::math::UVec2;
use ssx_script::host::game::view::{MAX_PENDING_RENDERS, Source, ViewReport, ViewSpec, ViewSync, ViewsFrame};

use ssx_gfx::image::ImageData;

use super::{Open, Views};
use ssx_bevy_world::model_view::{ModelViews, ViewState};

fn open(engine: &mut ModelViews, package: &str, version: u64, spec: &ViewSpec, now: f64) -> Open {
    match engine.open(package, spec.clone(), now) {
        Ok(id) => Open { id: Some(id), version, spec: spec.clone(), failed: None },
        Err(why) => Open { id: None, version, spec: spec.clone(), failed: Some(why) },
    }
}

pub(super) fn views(v: &mut Views, wanted: &ViewSync, engine: &mut ModelViews, now: f64) {
    let by_key: BTreeMap<(String, u32), _> = wanted.views.iter().map(|w| ((w.package.clone(), w.n), w)).collect();
    v.open.retain(|key, o| {
        let keep = by_key.contains_key(key);
        if !keep && let Some(id) = o.id {
            engine.close(id);
        }
        keep
    });
    for (key, w) in by_key {
        let Some(o) = v.open.get_mut(&key) else {
            v.open.insert(key, open(engine, &w.package, w.version, &w.spec, now));
            continue;
        };
        if o.version == w.version {
            continue;
        }
        let Some(id) = o.id else {
            *o = open(engine, &w.package, w.version, &w.spec, now);
            continue;
        };
        let turned = ViewSpec { orbit: w.spec.orbit, ..o.spec.clone() };
        if turned == w.spec || !engine.loading(id) {
            o.failed = engine.set(id, w.spec.clone(), now).err();
            o.version = w.version;
            o.spec = w.spec.clone();
        } else if turned != o.spec {
            o.failed = engine.set(id, turned.clone(), now).err();
            o.spec = turned;
        }
    }
}

pub(super) fn images(v: &mut Views, wanted: &ViewSync, engine: &mut ModelViews) {
    let by_key: BTreeMap<(String, String), _> =
        wanted.images.iter().map(|w| ((w.package.clone(), w.name.clone()), w)).collect();
    v.pictures.retain(|k, _| by_key.contains_key(k));
    v.done.retain(|k, _| by_key.contains_key(k));
    v.running.retain(|k, _| by_key.contains_key(k));
    let running = std::mem::take(&mut v.running);
    for (key, (serial, rid)) in running {
        match engine.take_render(rid) {
            Some(Ok(image)) => {
                v.done.insert(key.clone(), (serial, Ok([image.width, image.height])));
                v.pictures.insert(key, (serial, image));
            }
            Some(Err(why)) => _ = v.done.insert(key, (serial, Err(why))),
            None => _ = v.running.insert(key, (serial, rid)),
        }
    }
    for (key, w) in by_key {
        let made = v.done.get(&key).is_some_and(|(s, _)| *s == w.serial);
        if made || v.running.contains_key(&key) {
            continue;
        }
        match &w.source {
            Source::Render { spec, size } => {
                if engine.waiting(&w.package) >= MAX_PENDING_RENDERS {
                    continue;
                }
                match engine.render(&w.package, spec.clone(), UVec2::from_array(*size)) {
                    Ok(rid) => _ = v.running.insert(key, (w.serial, rid)),
                    Err(why) => _ = v.done.insert(key, (w.serial, Err(why))),
                }
            }
            Source::Pixels { size, rgba } => {
                let source = format!("{}:generated/{}", w.package, w.name);
                let image = ImageData { width: size[0], height: size[1], rgba: rgba.0.as_ref().clone(), source };
                v.done.insert(key.clone(), (w.serial, Ok(*size)));
                v.pictures.insert(key, (w.serial, Arc::new(image)));
            }
        }
    }
}

pub(super) fn report(v: &Views, engine: &ModelViews) -> ViewsFrame {
    let views = v.open.iter().map(|(key, o)| {
        let state = match (&o.failed, o.id.map(|id| engine.state(id))) {
            (Some(why), _) => ViewReport::Failed(why.clone()),
            (None, Some(Some(_))) if o.id.is_some_and(|id| engine.loading(id)) => ViewReport::Loading,
            (None, Some(Some(ViewState::Shown))) => ViewReport::Shown,
            (None, Some(Some(ViewState::Failed(why)))) => ViewReport::Failed(why),
            (None, Some(Some(ViewState::Loading))) => ViewReport::Loading,
            (None, Some(None) | None) => ViewReport::Failed("the model view is closed".into()),
        };
        (key.clone(), (o.version, state))
    });
    ViewsFrame { views: views.collect(), images: v.done.clone(), users: Default::default() }
}
