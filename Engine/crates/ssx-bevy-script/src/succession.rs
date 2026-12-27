mod plan;
#[cfg(test)]
mod tests;

pub use plan::{Places, carry_out};

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender};

use bevy::prelude::*;
use ssx_ui::game::fe::ava::mods::succession::{Answer, Offer};

#[derive(Resource)]
pub struct Successions {
    places: Places,
    mounted: Vec<String>,
    reading: Option<Mutex<Receiver<Vec<Offer>>>>,
    read: Option<Vec<Offer>>,
    done_tx: Sender<(Answer, Result<(), String>)>,
    done_rx: Mutex<Receiver<(Answer, Result<(), String>)>>,
}

impl Successions {
    pub fn start(places: Places, mounted: Vec<String>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let (p, m) = (places.clone(), mounted.clone());
        let spawned = std::thread::Builder::new().name("mod-successions".into()).spawn(move || {
            let _ = tx.send(plan::offers(&p, &m));
        });
        let reading = match spawned {
            Ok(_) => Some(Mutex::new(rx)),
            Err(e) => {
                warn!("mods: package successions: no thread to read the packages ({e}): none asked this run");
                None
            }
        };
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        Successions { places, mounted, reading, read: None, done_tx, done_rx: Mutex::new(done_rx) }
    }
}

pub fn frame(mut s: ResMut<Successions>, mut ui: ResMut<ssx_bevy::shell::game_mode::GameUiRes>) {
    let s = &mut *s;
    let got = s.reading.as_ref().map(|rx| match rx.lock().map(|r| r.try_recv()) {
        Ok(Ok(read)) => Some(Some(read)),
        Ok(Err(std::sync::mpsc::TryRecvError::Empty)) => None,
        _ => Some(None),
    });
    if let Some(Some(read)) = got {
        (s.read, s.reading) = (read, None);
    }
    let ui = &mut ui.0;
    if ui.fe.is_none() {
        return;
    }
    if let Some(offers) = s.read.take() {
        for o in &offers {
            let olds: Vec<&str> = o.olds.iter().map(|n| n.name.as_str()).collect();
            let m = o.moves;
            match &o.refused {
                Some(why) => info!("mods: {} replaces {}: the move is refused ({why})", o.new.name, olds.join(", ")),
                None => info!(
                    "mods: {} replaces {}: {} stored, {} of the profile's, {} entries, {} files would move; {} stay",
                    o.new.name,
                    olds.join(", "),
                    m.stored,
                    m.profile_stored,
                    m.entries,
                    m.files,
                    o.left.len()
                ),
            }
        }
        ui.set_mod_successions(offers);
    }
    for answer in ui.take_mod_succession_answers() {
        let (places, mounted, tx) = (s.places.clone(), s.mounted.clone(), s.done_tx.clone());
        let a = answer.clone();
        let spawned = std::thread::Builder::new().name("mod-succession".into()).spawn(move || {
            let done = plan::accept(&places, &mounted, &a.new, &a.olds);
            let _ = tx.send((a, done));
        });
        if let Err(e) = spawned {
            ui.mod_succession_done(&answer, Err(format!("no thread to record it ({e})")));
        }
    }
    let done: Vec<_> = match s.done_rx.lock() {
        Ok(rx) => rx.try_iter().collect(),
        Err(_) => Vec::new(),
    };
    for (answer, result) in done {
        match &result {
            Ok(()) => info!("mods: {} takes over {} at the next start (recorded)", answer.new, answer.olds.join(", ")),
            Err(why) => warn!("mods: {} does not take over {}: {why}", answer.new, answer.olds.join(", ")),
        }
        ui.mod_succession_done(&answer, result);
    }
}
