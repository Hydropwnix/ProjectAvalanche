use std::collections::BTreeSet;
use std::path::PathBuf;

use ssx_content::PackageSource;
use ssx_script::host::Side;
use ssx_script::host::package::PackageScripts;

use super::Worker;

impl Worker {
    pub(super) fn in_session(&self) -> bool {
        matches!(self.word, Some(Some(_)))
    }

    pub(super) fn single_player_only(&self, p: &mut PackageScripts) {
        if self.in_session() {
            p.grants.career = false;
            p.grants.rules = false;
        }
    }

    // PORT(choice): a running client mod that declares `career` or `rules` is stopped and started again when a network
    // session begins (a join's word, its policy pending or read) and when it ends, so its VM holds those functions
    // exactly while single player is played; its other state starts anew as at a game start. A mod that declares
    // neither goes on. The console had no mods.
    pub(super) fn regrant(&mut self, was_session: bool) {
        let now = self.in_session();
        if was_session == now || !self.clients_started {
            return;
        }
        let running: BTreeSet<String> =
            self.host.running().into_iter().filter(|n| !self.session.contains_key(n)).collect();
        let roots: Vec<PathBuf> = self.packages.iter().chain(self.dev.iter()).cloned().collect();
        let mut names = BTreeSet::new();
        for root in roots {
            let Ok(src) = PackageSource::open(&root) else { continue };
            let Ok(p) = PackageScripts::from_source(&src, Side::Client, self.host.limits()) else { continue };
            if running.contains(&p.name) && (p.grants.career || p.grants.rules) {
                names.insert(p.name);
            }
        }
        if names.is_empty() {
            return;
        }
        let why = match now {
            true => "a network session begins: profile writes and rule switches are single player's",
            false => "the network session ended: its profile writes and rule switches are back",
        };
        for name in &names {
            self.host.stop(name, why);
        }
        self.note(
            false,
            format!("scripts: {} started again: {why}", names.iter().cloned().collect::<Vec<_>>().join(", ")),
        );
        self.start_all(Some(&names));
    }
}

#[cfg(test)]
mod tests;
