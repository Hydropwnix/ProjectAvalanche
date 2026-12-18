use std::sync::{Arc, Mutex, PoisonError};

use ssx_assets::profiles::{Lease, ProfileError, ProfileId};
use ssx_files::writer::{Asked, Writer};

use crate::game::GameUi;
#[cfg(feature = "net")]
use crate::game::fe::FeEnv;
use crate::game::fe::FrontEnd;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    Options,
    Prompt,
}

#[derive(Debug, Default)]
pub struct PlayerProfile {
    renamer: Option<Renamer>,
    lease: Option<Arc<Mutex<Lease>>>,
    id: Option<ProfileId>,
    name: Option<String>,
    asked: Vec<(u64, Asker, String)>,
    next: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Profile(String),
    Asked,
    Settings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub asker: Asker,
    pub asked: String,
    pub result: Result<String, (&'static str, String)>,
}

struct Rename {
    number: u64,
    name: String,
}

struct Renamed {
    number: u64,
    result: Result<String, ProfileError>,
}

struct Renamer {
    writer: Writer<Rename>,
    answers: Arc<Mutex<Vec<Renamed>>>,
}

impl std::fmt::Debug for Renamer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renamer").field("writing", &self.writer.writing()).finish()
    }
}

impl Renamer {
    // PORT(choice): the game's rename of its profile (the list's lock, waited for up to 10 s while another program
    // holds it — a launcher's operation, another game's start, which may copy `Saves/` under it —, then the list
    // written with a sync of the file and its folder) runs on a thread of its own and the frame goes on, the Options'
    // row showing the name "(saving)" until the answer; the console has no profile list (the name is the dashboard
    // profile's gamertag).
    fn start(lease: Arc<Mutex<Lease>>) -> std::io::Result<Self> {
        let answers = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&answers);
        let writer = Writer::start("profile-rename", move |job: Rename| {
            let result = lease.lock().unwrap_or_else(PoisonError::into_inner).rename(&job.name);
            to.lock().unwrap_or_else(PoisonError::into_inner).push(Renamed { number: job.number, result });
        })?;
        Ok(Renamer { writer, answers })
    }
}

impl PlayerProfile {
    pub fn new(lease: Option<Lease>) -> Self {
        let (id, name) = lease.as_ref().map_or((None, None), |l| (Some(l.id.clone()), l.name.clone()));
        PlayerProfile { lease: lease.map(|l| Arc::new(Mutex::new(l))), id, name, ..Default::default() }
    }

    pub fn id(&self) -> Option<&ProfileId> {
        self.id.as_ref()
    }

    pub fn name(&self, settings: Option<&str>) -> Option<String> {
        match &self.id {
            Some(_) => self.name.clone(),
            None => settings.map(str::to_owned),
        }
    }

    pub fn saving(&self) -> Option<&str> {
        self.asked.last().map(|(_, _, name)| name.as_str())
    }

    pub fn waiting(&self) -> bool {
        !self.asked.is_empty()
    }

    pub fn writing(&self) -> bool {
        self.renamer.as_ref().is_some_and(|r| r.writer.writing())
    }

    pub fn settle(&self) {
        if let Some(r) = &self.renamer {
            r.writer.settle();
        }
    }

    pub fn save(&mut self, name: &str, asker: Asker) -> Result<Saved, ProfileError> {
        let Some(lease) = &self.lease else { return Ok(Saved::Settings) };
        let renamer = match &mut self.renamer {
            Some(r) => r,
            slot => {
                let started = Renamer::start(Arc::clone(lease))
                    .map_err(|e| ProfileError::Io(format!("the profile's renames: the thread did not start ({e})")))?;
                slot.insert(started)
            }
        };
        let number = self.next;
        match renamer.writer.ask(Rename { number, name: name.to_owned() }) {
            Asked::Queued | Asked::Replaced(_) => {
                self.next += 1;
                self.asked.push((number, asker, name.to_owned()));
                Ok(Saved::Asked)
            }
            Asked::Ended(_) => Err(ProfileError::Io("the profile's renames ended with a failure".into())),
        }
    }

    pub fn take_answers(&mut self) -> Vec<Answer> {
        let Some(r) = &self.renamer else { return Vec::new() };
        let idle = !r.writer.writing();
        let answers = std::mem::take(&mut *r.answers.lock().unwrap_or_else(PoisonError::into_inner));
        let mut out = Vec::new();
        for Renamed { number, result } in answers {
            if let Ok(name) = &result {
                self.name = Some(name.clone());
            }
            let (done, waiting) = std::mem::take(&mut self.asked).into_iter().partition(|&(n, _, _)| n <= number);
            self.asked = waiting;
            out.extend(answered(done, &result));
        }
        if idle && !self.asked.is_empty() {
            let lost = Err(ProfileError::Io("the profile's renames ended with a failure".into()));
            out.extend(answered(std::mem::take(&mut self.asked), &lost));
        }
        out
    }
}

fn answered(done: Vec<(u64, Asker, String)>, result: &Result<String, ProfileError>) -> Vec<Answer> {
    let mut out: Vec<Answer> = Vec::new();
    for (_, asker, asked) in done {
        match out.iter_mut().find(|a| a.asker == asker) {
            Some(a) => a.asked = asked,
            None => {
                let result = result.as_ref().cloned().map_err(refusal);
                out.push(Answer { asker, asked, result });
            }
        }
    }
    out
}

pub fn refusal(e: &ProfileError) -> (&'static str, String) {
    match e {
        ProfileError::NameTaken(other) => ("TXT_AVA_PLAYER_NAME_TAKEN", other.clone()),
        ProfileError::Name(r) => ("TXT_AVA_PLAYER_NAME_REFUSED", r.to_string()),
        other => ("TXT_AVA_PLAYER_NAME_NOT_SAVED", other.to_string()),
    }
}

pub fn stored_name(fe: &FrontEnd) -> Option<String> {
    #[cfg(feature = "net")]
    let settings = fe.ava.options.settings.player_name.as_deref();
    #[cfg(not(feature = "net"))]
    let settings = None;
    fe.ava.profile.name(settings)
}

pub fn save_name(fe: &mut FrontEnd, name: &str, asker: Asker) -> Result<Saved, ProfileError> {
    fe.ava.profile.save(name, asker)
}

#[cfg(feature = "net")]
pub fn renamed(fe: &mut FrontEnd, env: &mut FeEnv, options_up: bool) {
    for answer in fe.ava.profile.take_answers() {
        match answer.asker {
            Asker::Options => super::options::renamed(fe, answer),
            Asker::Prompt => super::name_prompt::renamed(fe, answer),
        }
    }
    if options_up {
        super::options::show_refused(fe, env);
    }
}

impl GameUi {
    pub fn set_profile(&mut self, lease: Option<Lease>) {
        if let Some(fe) = self.fe.as_mut() {
            fe.ava.profile = PlayerProfile::new(lease);
        }
    }

    pub fn stored_name(&self) -> Option<String> {
        self.fe.as_ref().and_then(stored_name)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;
    use ssx_assets::profiles::{LOCK_FILE, Store};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssx-ui-profile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn answers(p: &mut PlayerProfile, limit: Duration) -> Vec<Answer> {
        let start = Instant::now();
        let mut out = Vec::new();
        while p.waiting() && start.elapsed() < limit {
            out.extend(p.take_answers());
            std::thread::sleep(Duration::from_millis(5));
        }
        out
    }

    #[test]
    fn the_name_is_the_profiles_and_a_rename_goes_to_the_list() {
        let dir = scratch("rename");
        let mut none = PlayerProfile::default();
        assert_eq!(none.name(Some("Elise")), Some("Elise".into()));
        assert!(matches!(none.save("Zoe", Asker::Options), Ok(Saved::Settings)));
        assert!(!none.waiting() && none.take_answers().is_empty());
        let store = Store::new(&dir);
        store.open().unwrap();
        store.create("Mac").unwrap();
        let (lease, _) = store.lease(None).unwrap();
        let mut p = PlayerProfile::new(Some(lease));
        assert_eq!(p.name(Some("Elise")), Some("Mac".into()));
        assert!(matches!(p.save("Moby", Asker::Options), Ok(Saved::Asked)));
        assert_eq!((p.saving(), p.waiting()), (Some("Moby"), true));
        let moby = Answer { asker: Asker::Options, asked: "Moby".into(), result: Ok("Moby".into()) };
        assert_eq!(answers(&mut p, Duration::from_secs(20)), [moby]);
        assert_eq!((p.name(None), p.saving()), (Some("Moby".into()), None));
        let list = store.read().unwrap().unwrap();
        assert_eq!(list.active_entry().and_then(|e| e.name.as_deref()), Some("Moby"));
        let (_, other) = store.create("Elise").unwrap();
        store.set_active(p.id().unwrap()).unwrap();
        assert!(matches!(p.save("ELISE", Asker::Prompt), Ok(Saved::Asked)));
        let taken = Err(("TXT_AVA_PLAYER_NAME_TAKEN", "Elise".to_string()));
        let refused = Answer { asker: Asker::Prompt, asked: "ELISE".into(), result: taken };
        assert_eq!(answers(&mut p, Duration::from_secs(20)), [refused]);
        assert_eq!(p.name(None), Some("Moby".into()));
        assert!(store.read().unwrap().unwrap().get(&other).is_some());
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rename_never_waits_for_the_lists_lock() {
        let dir = scratch("locked");
        let store = Store::new(&dir);
        store.open().unwrap();
        store.create("Mac").unwrap();
        let (lease, _) = store.lease(None).unwrap();
        let mut p = PlayerProfile::new(Some(lease));
        let held = std::fs::File::options().read(true).write(true).open(dir.join(LOCK_FILE)).unwrap();
        held.lock().unwrap();
        let asked = Instant::now();
        for (name, asker) in [("Zed", Asker::Options), ("Ann", Asker::Prompt), ("Bo", Asker::Options)] {
            assert!(matches!(p.save(name, asker), Ok(Saved::Asked)), "{name}");
        }
        assert!(asked.elapsed() < Duration::from_secs(1), "asked in {:?}", asked.elapsed());
        std::thread::sleep(Duration::from_millis(300));
        assert!(p.take_answers().is_empty() && p.writing(), "the lock is held: no answer yet");
        assert_eq!((p.saving(), p.name(None)), (Some("Bo"), Some("Mac".into())));
        held.unlock().unwrap();
        let got = answers(&mut p, Duration::from_secs(20));
        let bo = Answer { asker: Asker::Options, asked: "Bo".into(), result: Ok("Bo".into()) };
        assert_eq!(got.iter().rev().find(|a| a.asker == Asker::Options), Some(&bo), "{got:?}");
        assert_eq!(got.iter().filter(|a| a.asker == Asker::Prompt).count(), 1, "{got:?}");
        assert!(got.iter().all(|a| a.result.is_ok()), "{got:?}");
        assert_eq!(p.name(None), Some("Bo".into()));
        assert!(!p.writing() && !p.waiting());
        let list = store.read().unwrap().unwrap();
        assert_eq!(list.active_entry().and_then(|e| e.name.as_deref()), Some("Bo"));
        drop(p);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
