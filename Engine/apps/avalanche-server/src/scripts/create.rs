use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use bevy::prelude::*;
use ssx_net::server::InstanceSetup;
use ssx_net_proto::instance::Level;
use ssx_script::host::server::world::NewInstance;

struct Request {
    package: String,
    new: NewInstance,
    max_players: u16,
}

pub struct Checked {
    pub package: String,
    pub id: u16,
    pub result: Result<InstanceSetup, String>,
    pub titles: Vec<(String, String)>,
    pub gamemode_titles: Vec<(String, String)>,
}

struct Worker {
    requests: Sender<Request>,
    answers: Mutex<Receiver<Checked>>,
}

#[derive(Resource, Default)]
pub struct InstanceChecks {
    worker: Option<Worker>,
    pub making: BTreeMap<u16, String>,
}

type Outcome = (Result<InstanceSetup, String>, Vec<(String, String)>, Vec<(String, String)>);

fn check(maps: Option<&mut crate::maps::ServerMaps>, r: &Request) -> Outcome {
    let n = &r.new;
    let mut config = match crate::game_config::script_instance(&n.mode, &n.levels, n.capacity, n.gamemode.as_deref()) {
        Ok(c) => c,
        Err(e) => return (Err(e), Vec::new(), Vec::new()),
    };
    let mut titles = (Vec::new(), Vec::new());
    if let Some(maps) = maps {
        if let Err(e) = maps.loader.rules().check_instance_drops(&config) {
            return (Err(e), Vec::new(), Vec::new());
        }
        let (before, gm_before) = (maps.titles.clone(), maps.gamemode_titles.clone());
        if let Err(e) = maps.check_instance(&mut config) {
            return (Err(e), Vec::new(), Vec::new());
        }
        titles.0 = maps
            .titles
            .iter()
            .filter(|(k, v)| before.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        titles.1 = maps
            .gamemode_titles
            .iter()
            .filter(|(k, v)| gm_before.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
    } else {
        let levels = config.rounds.iter().flat_map(|(_, r)| r).chain(std::iter::once(&config.spec.level));
        if let Some(l) = levels.into_iter().find(|l| matches!(l, Level::Map { gamemode: Some(_), .. })) {
            let why = format!(
                "{l}: a gamemode's event type is its package's, which a server without its rules folder's check cannot \
                 read"
            );
            return (Err(why), Vec::new(), Vec::new());
        }
    }
    let capacity = usize::from(config.capacity.unwrap_or(r.max_players).min(r.max_players));
    (Ok(InstanceSetup { spec: config.spec, capacity, rounds: config.rounds }), titles.0, titles.1)
}

impl InstanceChecks {
    pub fn ask(&mut self, maps: Option<&crate::maps::ServerMaps>, package: &str, new: NewInstance, max_players: u16) {
        if self.worker.is_none() {
            match spawn(maps.cloned()) {
                Ok(w) => self.worker = Some(w),
                Err(e) => {
                    warn!("scripts: createInstance: the check worker did not start: {e}");
                    return;
                }
            }
        }
        let id = new.id;
        let sent = self
            .worker
            .as_ref()
            .is_some_and(|w| w.requests.send(Request { package: package.to_string(), new, max_players }).is_ok());
        if sent {
            self.making.insert(id, package.to_string());
        } else {
            self.worker = None;
            warn!("scripts: createInstance: instance {id}: the check worker is gone (it is asked again at the next)");
        }
    }

    pub fn answers(&mut self) -> Vec<Checked> {
        let mut out = Vec::new();
        let mut gone = false;
        if let Some(w) = &self.worker {
            let rx = match w.answers.lock() {
                Ok(rx) => rx,
                Err(p) => p.into_inner(),
            };
            loop {
                match rx.try_recv() {
                    Ok(c) => out.push(c),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        gone = true;
                        break;
                    }
                }
            }
        }
        if gone {
            self.worker = None;
            for (id, package) in std::mem::take(&mut self.making) {
                if !out.iter().any(|c| c.id == id) {
                    let result = Err("the check worker stopped".to_string());
                    out.push(Checked { package, id, result, titles: Vec::new(), gamemode_titles: Vec::new() });
                }
            }
        }
        out.retain(|c| self.making.remove(&c.id).is_some_and(|p| p == c.package) || gone);
        out
    }

    pub fn package_stopped(&mut self, package: &str) {
        self.making.retain(|_, p| p != package);
    }
}

fn spawn(mut maps: Option<crate::maps::ServerMaps>) -> std::io::Result<Worker> {
    let (req_tx, req_rx) = channel::<Request>();
    let (res_tx, res_rx) = channel::<Checked>();
    std::thread::Builder::new().name("instance checks".into()).spawn(move || {
        for r in req_rx {
            let (result, titles, gamemode_titles) = check(maps.as_mut(), &r);
            let answer = Checked { package: r.package, id: r.new.id, result, titles, gamemode_titles };
            if res_tx.send(answer).is_err() {
                break;
            }
        }
    })?;
    Ok(Worker { requests: req_tx, answers: Mutex::new(res_rx) })
}
