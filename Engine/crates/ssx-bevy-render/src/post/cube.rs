#[cfg(any(feature = "net", feature = "scripts"))]
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use bevy::ecs::system::SystemParam;
use bevy::prelude::{Assets, Handle, Image, Res, ResMut, Resource, debug, info, warn};
#[cfg(any(feature = "net", feature = "scripts"))]
use ssx_assets::postfx::PostFxPreset;
use ssx_assets::postfx::{self, ColourCube, ColourCubeBlend, ColourStack, CubeBuild, TRACK_STACK};
use ssx_assets::postfx_state::CubeEntry;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    stack: u32,
    mode: u32,
    group: String,
    opacity: u8,
}

struct Sources {
    stacks: Arc<Vec<ColourStack>>,
    track: Vec<Key>,
    track_cube: ColourCube,
    over: ColourCube,
    #[cfg(any(feature = "net", feature = "scripts"))]
    runtime: VecDeque<RuntimeCube>,
}

#[cfg(any(feature = "net", feature = "scripts"))]
pub struct RuntimeCube {
    name: String,
    track: Vec<Key>,
    over: ColourCube,
}

// PORT(choice): 8, the most entries a scene's post-FX field holds at once (`MAX_PACKAGES_PER_FIELD`); each holds a
// 32³ cube; the oldest goes first (built again when its preset comes again). The console builds every frame's cube
// from its stacks and has no scripts.
#[cfg(any(feature = "net", feature = "scripts"))]
pub const MAX_RUNTIME_CUBES: usize = 8;

#[cfg(any(feature = "net", feature = "scripts"))]
impl RuntimeCube {
    pub fn build(stacks: &[ColourStack], name: &str, preset: &PostFxPreset, build: &CubeBuild) -> Result<RuntimeCube> {
        let entries = preset.colour_cubes.iter().map(|b| (b.stack, b.mode, b.group.as_str(), b.weight));
        let all = keys(stacks, entries);
        // PORT(choice): a package's PNG strip for the preset stands for the track stack's output, as for the drop's
        // preset at the load; packages and their strips are the port's, the console builds every cube from its stacks.
        let over = if build.strip { build.cube.clone() } else { postfx::track_stack_cube(stacks, &blends(&all))? };
        let track = all.into_iter().filter(|k| k.stack == TRACK_STACK).collect();
        Ok(RuntimeCube { name: name.to_string(), track, over })
    }
}

#[derive(Resource)]
pub struct FrameCube {
    sources: Sources,
    built: Vec<Key>,
    shown: Vec<String>,
    failed: Option<Vec<Key>>,
}

fn keys<'a>(stacks: &[ColourStack], entries: impl Iterator<Item = (u32, u32, &'a str, f32)>) -> Vec<Key> {
    let mut out: Vec<Key> = entries
        .filter(|(stack, _, group, _)| {
            stacks.iter().find(|s| s.index == *stack).is_none_or(|s| s.xml.groups.iter().any(|g| g.name == *group))
        })
        .map(|(stack, mode, group, weight)| Key {
            stack,
            mode,
            group: group.to_string(),
            opacity: ((weight * 255.0) as i32).clamp(0, 255) as u8,
        })
        .collect();
    out.sort();
    out
}

fn blends(keys: &[Key]) -> Vec<ColourCubeBlend> {
    keys.iter()
        .map(|k| ColourCubeBlend {
            stack: k.stack,
            mode: k.mode,
            group: k.group.clone(),
            weight: f32::from(k.opacity) / 255.0,
        })
        .collect()
}

impl Sources {
    fn build(&self, keys: &[Key]) -> Result<ColourCube> {
        if keys == self.track {
            return Ok(self.track_cube.clone());
        }
        let track_entries = |k: &[Key]| k.iter().filter(|k| k.stack == TRACK_STACK).cloned().collect::<Vec<_>>();
        let frame = track_entries(keys);
        let over = if frame == track_entries(&self.track) { Some(&self.over) } else { self.runtime_over(&frame) };
        Ok(postfx::build_cube_from(&self.stacks, &blends(keys), over)?.cube)
    }

    #[cfg(any(feature = "net", feature = "scripts"))]
    fn runtime_over(&self, frame: &[Key]) -> Option<&ColourCube> {
        self.runtime.iter().rev().find(|r| !r.track.is_empty() && r.track == frame).map(|r| &r.over)
    }

    #[cfg(not(any(feature = "net", feature = "scripts")))]
    fn runtime_over(&self, _frame: &[Key]) -> Option<&ColourCube> {
        None
    }
}

impl FrameCube {
    pub fn load(root: &std::path::Path, track: &[ColourCubeBlend], build: &CubeBuild) -> Result<FrameCube> {
        let stacks = Arc::new(postfx::load_stacks(root)?);
        let track = keys(&stacks, track.iter().map(|b| (b.stack, b.mode, b.group.as_str(), b.weight)));
        // PORT(choice): a package's colour cube given as a PNG strip for the drop's preset stands for the track
        // stack's output: while the frame's track-stack entries are the preset's own, the other stacks run over the
        // strip with the frame's entries; when they differ the disc's stacks build the whole cube. Packages and their
        // strips are the port's; the console builds every frame's cube from its stacks.
        let over = if build.strip { build.cube.clone() } else { postfx::track_stack_cube(&stacks, &blends(&track))? };
        Ok(FrameCube {
            built: track.clone(),
            sources: Sources {
                stacks,
                track,
                track_cube: build.cube.clone(),
                over,
                #[cfg(any(feature = "net", feature = "scripts"))]
                runtime: VecDeque::new(),
            },
            shown: Vec::new(),
            failed: None,
        })
    }

    #[cfg(any(feature = "net", feature = "scripts"))]
    pub fn stacks(&self) -> Arc<Vec<ColourStack>> {
        Arc::clone(&self.sources.stacks)
    }

    #[cfg(any(feature = "net", feature = "scripts"))]
    pub fn add_runtime(&mut self, cube: RuntimeCube) {
        let runtime = &mut self.sources.runtime;
        runtime.retain(|r| r.name != cube.name);
        if runtime.len() == MAX_RUNTIME_CUBES {
            runtime.pop_front();
        }
        info!(
            "the frame's colour cube: {} came mid-level ({} track-stack entries; kept {} of {MAX_RUNTIME_CUBES})",
            cube.name,
            cube.track.len(),
            runtime.len() + 1
        );
        runtime.push_back(cube);
        self.built.clear();
        self.failed = None;
    }

    pub fn update(&mut self, entries: &[CubeEntry], lut: &Handle<Image>, images: &mut Assets<Image>) {
        let keys = keys(
            &self.sources.stacks,
            entries.iter().map(|e| (u32::from(e.stack), u32::from(e.mode), e.group.as_str(), e.weight)),
        );
        if keys == self.built || self.failed.as_ref() == Some(&keys) {
            return;
        }
        let started = Instant::now();
        let image = self.sources.build(&keys).map(|cube| super::lut_image(&cube));
        self.take(keys, image, started.elapsed(), lut, images);
    }

    fn take(
        &mut self,
        keys: Vec<Key>,
        image: Result<Image>,
        took: Duration,
        lut: &Handle<Image>,
        images: &mut Assets<Image>,
    ) {
        match image {
            Ok(image) => {
                if let Err(e) = images.insert(lut, image) {
                    warn!("the frame's colour cube: the LUT image is gone ({e})");
                    return;
                }
                debug!("colour cube of {} entries built in {took:?}", keys.len());
                (self.built, self.failed) = (keys, None);
                let shown = self.others().map(|k| k.group.clone()).collect::<Vec<_>>();
                if shown != self.shown {
                    info!("the frame's colour cube: {} (built in {took:?})", self.describe());
                    self.shown = shown;
                }
            }
            Err(e) => {
                warn!("the frame's colour cube ({keys:?}) not built: {e:#}; the last one stays");
                self.failed = Some(keys);
            }
        }
    }

    fn others(&self) -> impl Iterator<Item = &Key> {
        self.built.iter().filter(|k| k.opacity > 0 && !self.sources.track.contains(k))
    }

    pub fn describe(&self) -> String {
        let shown: Vec<String> = self.others().map(|k| format!("{} {}", k.group, k.opacity)).collect();
        if shown.is_empty() { "the drop's".to_string() } else { format!("CUBE {}", shown.join(", ")) }
    }
}

#[derive(SystemParam)]
pub struct CubeTarget<'w> {
    cube: Option<ResMut<'w, FrameCube>>,
    settings: Option<Res<'w, super::PostSettings>>,
    images: ResMut<'w, Assets<Image>>,
}

impl CubeTarget<'_> {
    pub fn frame(&mut self, entries: &[CubeEntry]) -> String {
        let (Some(cube), Some(settings)) = (self.cube.as_mut(), self.settings.as_ref()) else { return String::new() };
        cube.update(entries, &settings.lut, &mut self.images);
        format!(" | colour cube: {}", cube.describe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(index: u32, groups: &[&str]) -> ColourStack {
        let groups: String = groups
            .iter()
            .map(|g| {
                format!(
                    r#"<group name="{g}" enabled="false" opacity="255"><layer name="l" enabled="true" type="BrightnessContrast" blendmode="Normal" opacity="255"><parameter name="brightness" value="40"/><parameter name="contrast" value="0"/></layer></group>"#
                )
            })
            .collect();
        let text = format!(r#"<?xml version="1.0"?><stack name="s{index}">{groups}</stack>"#);
        ColourStack { index, file: Default::default(), xml: postfx::parse_stack(&text).unwrap() }
    }

    #[test]
    fn entries_of_groups_a_stack_lacks_change_nothing() {
        let stacks = [stack(0, &["day"]), stack(1, &["awesome_night"])];
        let k = keys(&stacks, [(1, 0, "awesome_night", 0.5), (0, 0, "", 0.0), (0, 0, "day", 1.0)].into_iter());
        assert_eq!(
            k.iter().map(|k| (k.group.as_str(), k.opacity)).collect::<Vec<_>>(),
            [("day", 255), ("awesome_night", 127)]
        );
    }

    #[cfg(any(feature = "net", feature = "scripts"))]
    #[test]
    fn a_mid_level_presets_strip_stands_for_its_track_stack() {
        let stacks = Arc::new(vec![stack(0, &["day", "night"]), stack(1, &["flash"])]);
        let track = keys(&stacks, [(0, 0, "day", 1.0)].into_iter());
        let mut strip = ColourCube::identity();
        strip.texels[0] = [9, 8, 7];
        let night = keys(&stacks, [(0, 0, "night", 1.0)].into_iter());
        let mut cube = FrameCube {
            built: track.clone(),
            sources: Sources {
                stacks: Arc::clone(&stacks),
                track,
                track_cube: ColourCube::identity(),
                over: ColourCube::identity(),
                runtime: VecDeque::new(),
            },
            shown: Vec::new(),
            failed: None,
        };
        let built = |c: &FrameCube, k: &[Key]| c.sources.build(k).unwrap().texels[0];
        assert_ne!(built(&cube, &night), [9, 8, 7], "the stacks build it before its strip came");
        cube.add_runtime(RuntimeCube { name: "n".into(), track: night.clone(), over: strip.clone() });
        assert_eq!(built(&cube, &night), [9, 8, 7]);
        let half = keys(&stacks, [(0, 0, "night", 0.5)].into_iter());
        assert_ne!(built(&cube, &half), [9, 8, 7], "another weight is the stacks'");
        for k in 0..MAX_RUNTIME_CUBES {
            cube.add_runtime(RuntimeCube { name: format!("x{k}"), track: Vec::new(), over: ColourCube::identity() });
        }
        assert_eq!(cube.sources.runtime.len(), MAX_RUNTIME_CUBES);
        assert!(cube.sources.runtime.iter().all(|r| r.name != "n"), "the oldest went");
        cube.add_runtime(RuntimeCube { name: "x3".into(), track: night, over: strip });
        assert_eq!(cube.sources.runtime.iter().filter(|r| r.name == "x3").count(), 1);
    }
}
