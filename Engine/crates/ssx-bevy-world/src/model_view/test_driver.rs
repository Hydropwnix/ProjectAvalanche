use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use ssx_content::ContentId;
use ssx_gfx::image::ImageData;
use ssx_gfx::render::overlay::OverlayDraw;

use super::spec::{ClipMode, ClipSpec, Orbit, Subject, ViewSpec};
use super::{ModelViews, RenderId, ViewId};
use ssx_bevy_ui::UiOverlay;

#[derive(Resource, Default)]
struct Driver {
    lines: Vec<(f64, Vec<String>)>,
    next: usize,
    owns_overlay: Option<bool>,
    views: HashMap<String, ViewId>,
    renders: HashMap<String, RenderId>,
    images: HashMap<String, Arc<ImageData>>,
    draws: Vec<(String, bool, [f32; 4])>,
}

// PORT(choice): a test option of the port (`SSX_VIEW_TEST=<file>`, the views' unattended checks); the console had none.
pub(super) fn register(app: &mut App) {
    let Some(path) = std::env::var("SSX_VIEW_TEST").ok().filter(|p| !p.is_empty()) else { return };
    let parsed = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| {
        let mut lines = Vec::new();
        for (n, l) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#')) {
            let mut w = l.split_whitespace().map(str::to_string);
            let t = w.next().and_then(|t| t.parse::<f64>().ok()).ok_or(format!("line {}: no time", n + 1))?;
            lines.push((t, w.collect()));
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(lines)
    });
    match parsed {
        Ok(lines) => {
            info!("view test {path}: {} lines", lines.len());
            app.insert_resource(Driver { lines, ..default() }).add_systems(Update, drive);
        }
        Err(e) => error!("view test {path}: {e}"),
    }
}

fn id(v: &str) -> Result<ContentId, String> {
    v.parse::<ContentId>().map_err(|e| format!("{v}: {e}"))
}

fn num(v: &str) -> Result<f32, String> {
    v.parse::<f32>().map_err(|_| format!("{v}: not a number"))
}

fn spec(words: &[String]) -> Result<(String, ViewSpec), String> {
    let kv: HashMap<&str, &str> = words.iter().filter_map(|w| w.split_once('=')).collect();
    let get = |k: &str| kv.get(k).copied();
    let ids = |v: Option<&str>| -> Result<Vec<ContentId>, String> {
        v.map_or(Ok(Vec::new()), |v| v.split(',').filter(|s| !s.is_empty()).map(id).collect())
    };
    let subject = match (get("rider"), get("item"), get("model"), get("object")) {
        (Some(r), _, _, _) => Subject::Rider {
            rider: id(r)?,
            items: ids(get("items"))?.into_iter().map(ssx_content::live::view::Worn::Content).collect(),
        },
        (_, Some(i), _, _) => Subject::Item {
            item: ssx_content::live::view::Worn::Content(id(i)?),
            rider: get("wearer").map(id).transpose()?,
        },
        (_, _, Some(m), _) => Subject::Model { model: id(m)?, material: get("material").map(id).transpose()? },
        (_, _, _, Some(o)) => Subject::Object { object: id(o)? },
        _ => return Err("no subject (rider, item, model or object)".into()),
    };
    let mode = get("hold").map(num).transpose()?.map_or(ClipMode::Loop, |seconds| ClipMode::Hold { seconds });
    let clip = get("clip").map(id).transpose()?.map(|clip| ClipSpec { clip, mode });
    let target =
        get("target").map(|t| t.split(',').map(num).collect::<Result<Vec<f32>, String>>()).transpose()?.map(|v| {
            [v.first().copied().unwrap_or(0.0), v.get(1).copied().unwrap_or(0.0), v.get(2).copied().unwrap_or(0.0)]
        });
    let orbit = Orbit {
        yaw: get("yaw").map(num).transpose()?.unwrap_or(0.0),
        pitch: get("pitch").map(num).transpose()?.unwrap_or(0.0),
        distance: get("dist").map(num).transpose()?,
        target,
    };
    let lighting = get("lighting").map(id).transpose()?;
    Ok((get("owner").unwrap_or("viewtest").to_string(), ViewSpec { subject, clip, lighting, orbit }))
}

fn rect(w: &[String]) -> Result<[f32; 4], String> {
    let v = w.iter().take(4).map(|s| num(s)).collect::<Result<Vec<f32>, String>>()?;
    v.try_into().map_err(|_| "x y w h wanted".to_string())
}

fn drive(
    mut d: ResMut<Driver>,
    mut views: ResMut<ModelViews>,
    overlay: Option<ResMut<UiOverlay>>,
    time: Res<Time<Real>>,
    mut commands: Commands,
) {
    let owns = *d.owns_overlay.get_or_insert_with(|| {
        if overlay.is_some() {
            error!("view test: the scripts' overlay is up; the test runs without scripts");
        }
        overlay.is_none()
    });
    if !owns {
        return;
    }
    let Some(mut overlay) = overlay else {
        commands.init_resource::<UiOverlay>();
        return;
    };
    let now = time.elapsed_secs_f64();
    while let Some((t, words)) = d.lines.get(d.next).cloned().filter(|(t, _)| *t <= now) {
        d.next += 1;
        let r = step(&mut d, &mut views, &mut commands, &words, now);
        match r {
            Ok(note) => info!("view test {t}: {} — {note}", words.join(" ")),
            Err(why) => info!("view test {t}: {} — refused: {why}", words.join(" ")),
        }
    }
    let pending: Vec<(String, RenderId)> = d.renders.iter().map(|(n, r)| (n.clone(), *r)).collect();
    for (name, rid) in pending {
        match views.take_render(rid) {
            Some(Ok(img)) => {
                let opaque = img.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
                let clear = img.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 0).count();
                info!(
                    "view test: render {name} done: {}x{}, {opaque} opaque, {clear} clear texels",
                    img.width, img.height
                );
                d.renders.remove(&name);
                d.images.insert(name, img);
            }
            Some(Err(why)) => {
                info!("view test: render {name} failed: {why}");
                d.renders.remove(&name);
            }
            None => {}
        }
    }
    let mut images: Vec<Arc<ImageData>> = Vec::new();
    let mut draws = Vec::new();
    for (name, is_view, [x, y, w, h]) in &d.draws {
        let image = match (is_view, d.views.get(name), d.images.get(name)) {
            (true, Some(&v), _) => ModelViews::image_index(v),
            (false, _, Some(img)) => {
                images.push(img.clone());
                images.len() - 1
            }
            _ => continue,
        };
        let texels = [w.max(1.0) as u32, h.max(1.0) as u32];
        draws.push(OverlayDraw::Image { x: *x, y: *y, w: *w, h: *h, image, texels, color: [1.0; 4] });
    }
    overlay.draws = draws;
    overlay.images = images;
}

fn step(
    d: &mut Driver,
    views: &mut ModelViews,
    commands: &mut Commands,
    w: &[String],
    now: f64,
) -> Result<String, String> {
    let name = || w.get(1).cloned().ok_or("no name".to_string());
    let view = |d: &Driver| -> Result<ViewId, String> { d.views.get(&name()?).copied().ok_or("no such view".into()) };
    match w.first().map(String::as_str) {
        Some("root") => views.set_data_root(std::path::Path::new(&name()?)),
        Some("open") => {
            let (owner, s) = spec(&w[2..])?;
            let v = views.open(&owner, s, now)?;
            d.views.insert(name()?, v);
        }
        Some("set") => views.set(view(d)?, spec(&w[2..])?.1, now)?,
        Some("close") => views.close(view(d)?),
        Some("closeowner") => views.close_owner(&name()?),
        Some("draw") => d.draws.push((name()?, true, rect(&w[2..])?)),
        Some("drawrender") => d.draws.push((name()?, false, rect(&w[2..])?)),
        Some("undraw") => d.draws.retain(|(n, ..)| Some(n) != w.get(1)),
        Some("render") => {
            let size = w.get(2).and_then(|s| s.split_once('x')).ok_or("<w>x<h> wanted")?;
            let size = UVec2::new(size.0.parse().map_err(|_| "width")?, size.1.parse().map_err(|_| "height")?);
            let (owner, s) = spec(&w[3..])?;
            let r = views.render(&owner, s, size)?;
            d.renders.insert(name()?, r);
        }
        Some("saverender") => {
            let img = d.images.get(&name()?).ok_or("no such render")?;
            let extent = Extent3d { width: img.width, height: img.height, depth_or_array_layers: 1 };
            let usage = RenderAssetUsages::MAIN_WORLD;
            let image =
                Image::new(extent, TextureDimension::D2, img.rgba.clone(), TextureFormat::Rgba8UnormSrgb, usage);
            let path = w.get(2).ok_or("no file")?;
            image.try_into_dynamic().map_err(|e| e.to_string())?.save(path).map_err(|e| e.to_string())?;
        }
        Some("shot") => {
            let path = w.get(1).ok_or("no file")?.clone();
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        }
        Some("state") => {
            let states: Vec<String> = d.views.iter().map(|(n, v)| format!("{n}: {:?}", views.state(*v))).collect();
            return Ok(format!("{}; GPU bytes held {}", states.join(", "), views.held()));
        }
        other => return Err(format!("unknown verb {other:?}")),
    }
    Ok("done".into())
}
