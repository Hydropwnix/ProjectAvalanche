use std::collections::BTreeSet;
use std::path::PathBuf;

use ssx_content::PackageSource;
use ssx_content::manifest::Declarations;
use ssx_content::policy::ClientMods;
use ssx_script::host::Side;
use ssx_script::host::package::PackageScripts;

use super::Worker;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Granted {
    pub single: bool,
    pub view: bool,
}

impl Granted {
    pub(super) const SINGLE_PLAYER: Granted = Granted { single: true, view: true };

    pub(super) fn of(session: bool, policy: Option<ClientMods>) -> Granted {
        let policy = policy.unwrap_or(ClientMods::SESSION_DEFAULT);
        Granted { single: !session, view: !session || policy == ClientMods::Any }
    }

    pub(super) fn apply(self, declared: &mut Declarations) {
        if !self.single {
            declared.career = false;
            declared.rules = false;
        }
        if !self.view {
            declared.view = false;
        }
    }

    pub(super) fn differs(self, other: Granted, declared: &Declarations) -> bool {
        (self.single != other.single && (declared.career || declared.rules))
            || (self.view != other.view && declared.view)
    }
}

impl Worker {
    pub(super) fn in_session(&self) -> bool {
        matches!(self.word, Some(Some(_)))
    }

    fn granted_now(&self) -> Granted {
        Granted::of(self.in_session(), self.content.session_policy())
    }

    pub(super) fn single_player_only(&self, p: &mut PackageScripts) {
        self.granted.apply(&mut p.grants);
    }

    // PORT(choice): a running client mod that declares `career` or `rules` is stopped and started again when a network
    // session begins (a join's word, its policy pending or read) and when it ends, and one that declares `view` when
    // its grant changes (the word, or the session's `client_mods` read at the join), so its VM holds those functions
    // exactly while they are granted; its other state starts anew as at a game start. A mod that declares none of
    // them goes on. The console had no mods.
    pub(super) fn regrant(&mut self) {
        let now = self.granted_now();
        let was = std::mem::replace(&mut self.granted, now);
        if was == now || !self.clients_started {
            return;
        }
        let running: BTreeSet<String> =
            self.host.running().into_iter().filter(|n| !self.session.contains_key(n)).collect();
        let roots: Vec<PathBuf> = self.packages.iter().chain(self.dev.iter()).cloned().collect();
        let mut names = BTreeSet::new();
        for root in roots {
            let Ok(src) = PackageSource::open(&root) else { continue };
            let Ok(p) = PackageScripts::from_source(&src, Side::Client, self.host.limits()) else { continue };
            if running.contains(&p.name) && was.differs(now, &p.grants) {
                names.insert(p.name);
            }
        }
        if names.is_empty() {
            return;
        }
        let mut why = Vec::new();
        if was.single != now.single {
            why.push(match now.single {
                false => "a network session begins: profile writes and rule switches are single player's",
                true => "the network session ended: its profile writes and rule switches are back",
            });
        }
        if was.view != now.view {
            why.push(match now.view {
                false => {
                    "the session switches client mods' view changes off: no lights, effects, models or markers \
                     placed, no ground read, no rider the game does not show"
                }
                true => {
                    "client mods' view changes are on again: lights, effects, models and markers can be placed, the \
                     ground and every rider read"
                }
            });
        }
        let why = why.join("; ");
        for name in &names {
            self.host.stop(name, &why);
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
