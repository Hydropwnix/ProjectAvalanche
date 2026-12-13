use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use ssx_assets::content::GameContent;
use ssx_script::host::game::place::{MAX_MOVIES, MovieReport, WantedMovie};
use ssx_script::host::game::screen::AnchorKey;

use crate::ui::movie::{SilentMovie, SilentStart};
use crate::ui::{MAX_VIEW_SLOTS, UiViewImages};

const FIRST_SLOT: u32 = MAX_VIEW_SLOTS - MAX_MOVIES as u32;
const _: () = assert!(ssx_content::live::view::MAX_VIEWS <= FIRST_SLOT as usize);

struct Player {
    want: WantedMovie,
    slot: u32,
    state: State,
}

enum State {
    Starting(Task<Result<SilentStart, String>>),
    Playing { movie: Box<SilentMovie>, size: Vec2 },
    Over(MovieReport),
}

#[derive(Default)]
pub(in crate::script) struct Movies {
    players: BTreeMap<(String, u64), Player>,
    pub(super) reports: BTreeMap<(String, u64), MovieReport>,
}

fn start(content: &GameContent, want: &WantedMovie) -> Result<SilentStart, String> {
    let fmv = content.fmv(&want.movie).ok_or_else(|| format!("{}: no movie of this id is mounted", want.movie))?;
    SilentMovie::start(&fmv, content, want.looping).map_err(|e| format!("{e:#}"))
}

impl Movies {
    pub(super) fn run(
        &mut self,
        wanted: &[WantedMovie],
        content: Option<&Arc<GameContent>>,
        images: &mut Assets<Image>,
        dt: f64,
        shown: &mut UiViewImages,
    ) {
        let key = |w: &WantedMovie| (w.package.clone(), w.id);
        self.players.retain(|k, p| {
            let keep = wanted.iter().any(|w| key(w) == *k && w.movie == p.want.movie && w.looping == p.want.looping);
            if !keep {
                info!("mods: {}: movie {} ({}) stopped", k.0, p.want.movie, p.want.anchor);
            }
            keep
        });
        for w in wanted {
            let k = key(w);
            if let Some(p) = self.players.get_mut(&k) {
                p.want = w.clone();
                continue;
            }
            let used: Vec<u32> = self.players.values().map(|p| p.slot).collect();
            let Some(slot) = (0..MAX_MOVIES as u32).find(|s| !used.contains(s)) else { continue };
            let state = match content {
                Some(c) => {
                    let (c, want) = (c.clone(), w.clone());
                    State::Starting(AsyncComputeTaskPool::get().spawn(async move { start(&c, &want) }))
                }
                None => State::Over(MovieReport::Failed("the game has no content".into())),
            };
            info!(
                "mods: {}: movie {} on {} {} (view slot {})",
                w.package,
                w.movie,
                w.screen,
                w.anchor,
                FIRST_SLOT + slot
            );
            self.players.insert(k, Player { want: w.clone(), slot, state });
        }
        self.reports.clear();
        for (k, p) in &mut self.players {
            if let State::Starting(task) = &mut p.state
                && let Some(started) = block_on(poll_once(task))
            {
                let name = p.want.movie.to_string();
                p.state = match started
                    .and_then(|s| SilentMovie::show(&name, s, p.want.looping, images).map_err(|e| format!("{e:#}")))
                {
                    Ok(movie) => {
                        let size = images.get(movie.image()).map_or(Vec2::ONE, |i| i.size_f32());
                        info!("mods: {}: movie {}", k.0, movie.describe());
                        State::Playing { movie: Box::new(movie), size }
                    }
                    Err(why) => {
                        info!("mods: {}: movie {} failed: {why}", k.0, p.want.movie);
                        State::Over(MovieReport::Failed(why))
                    }
                };
            }
            if let State::Playing { movie, .. } = &mut p.state
                && !p.want.paused
                && movie.advance(dt, images)
            {
                let report = match movie.failure() {
                    Some(why) => MovieReport::Failed(why.to_string()),
                    None => MovieReport::Ended,
                };
                info!("mods: {}: movie {} over ({report:?})", k.0, p.want.movie);
                p.state = State::Over(report);
            }
            let report = match &p.state {
                State::Starting(_) => MovieReport::Loading,
                State::Playing { .. } if p.want.paused => MovieReport::Paused,
                State::Playing { .. } => MovieReport::Playing,
                State::Over(r) => r.clone(),
            };
            self.reports.insert(k.clone(), report);
        }
        let mut slots = vec![None; MAX_MOVIES];
        for p in self.players.values() {
            if let State::Playing { movie, .. } = &p.state
                && movie.has_picture()
            {
                slots[p.slot as usize] = Some(movie.image().id());
            }
        }
        let first = FIRST_SLOT as usize;
        if shown.0.get(first..first + MAX_MOVIES) != Some(&slots[..]) {
            if shown.0.len() < first + MAX_MOVIES {
                shown.0.resize(first + MAX_MOVIES, None);
            }
            shown.0[first..first + MAX_MOVIES].clone_from_slice(&slots);
        }
    }

    pub(super) fn clear(&mut self) {
        self.players.clear();
        self.reports.clear();
    }

    pub(super) fn drawn(&self) -> Vec<(AnchorKey, usize, Vec2)> {
        self.players
            .values()
            .filter_map(|p| match &p.state {
                State::Playing { movie, size } if movie.has_picture() => Some((
                    (p.want.screen.clone(), p.want.anchor.clone()),
                    crate::ui::VIEW_IMAGE_BASE + (FIRST_SLOT + p.slot) as usize,
                    *size,
                )),
                _ => None,
            })
            .collect()
    }
}

// PORT(choice): a script's movie covers its anchor at its own aspect, centred, what lies past the anchor's edges left
// out by a clip to the anchor (as the port's backdrop slot covers the frame). The console played no
// package's movie on an anchor.
pub(super) fn cover(anchor: [f32; 4], size: Vec2) -> [f32; 4] {
    let [x, y, w, h] = anchor;
    if !(size.x > 0.0 && size.y > 0.0) {
        return anchor;
    }
    let k = (w / size.x).max(h / size.y);
    let (dw, dh) = (size.x * k, size.y * k);
    [x + 0.5 * (w - dw), y + 0.5 * (h - dh), dw, dh]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movie_covers_its_anchor_at_its_aspect() {
        let [x, y, w, h] = cover([100.0, 50.0, 90.0, 90.0], Vec2::new(1280.0, 720.0));
        assert_eq!((y, h), (50.0, 90.0));
        assert!((w - 160.0).abs() < 1e-3 && (x - (145.0 - 80.0)).abs() < 1e-3);
        let [x, _, w, h] = cover([0.0, 0.0, 10.0, 100.0], Vec2::new(16.0, 9.0));
        assert_eq!(h, 100.0);
        assert!((w - 1600.0 / 9.0).abs() < 1e-3 && (x + (w - 10.0) / 2.0).abs() < 1e-3);
        assert_eq!(cover([1.0, 2.0, 32.0, 18.0], Vec2::new(16.0, 9.0)), [1.0, 2.0, 32.0, 18.0]);
    }
}
