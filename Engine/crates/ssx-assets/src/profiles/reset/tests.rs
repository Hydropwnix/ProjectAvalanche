use super::*;
use crate::profiles::tests::Scratch;

fn cid(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn neon() -> Owner {
    Owner {
        name: "neon".into(),
        namespaces: ["neon".to_string(), "neon_old".to_string()].into(),
        items: [cid("neon:gear/hat")].into(),
    }
}

const BOTH: Groups = Groups { progress: true, unlocks: true };
const PROGRESS: Groups = Groups { progress: true, unlocks: false };
const UNLOCKS: Groups = Groups { progress: false, unlocks: true };

fn state() -> String {
    let hat = content_key(&cid("neon:gear/hat"));
    let pants = pants_key(&cid("neon:gear/suit"));
    let other = content_key(&cid("neo:board/cap"));
    format!(
        "format = 1\n\
         [\"neon:event/a\"]\nstate = 2\nscore = 1200\ngold = 1\npurchased = true\n\
         [\"neon_old:map/m\"]\nm0 = \"race\"\nm0_best = 4000\nm0_attempts = 3\n\
         [\"neon:character/sam\"]\nowned = true\nunlocked = true\nmoney_earned = 500\nsuit_id = {hat}\nsuit_src = 1\n\
         [\"neon:gear/hat\"]\nowned = true\n\
         [\"neon:gear/suit\"]\nowned = true\n\
         [\"neon:music/list/1\"]\non = false\nopener_played = true\nopener_day = \"2026-12-12\"\n\
         [\"neon:trick/flip\"]\nperformed = 7\n\
         [\"neo:event/b\"]\nstate = 2\nscore = 99\npurchased = true\n\
         [\"neo:board/cap\"]\nowned = true\n\
         [\"neon2:event/c\"]\nscore = 5\n\
         [\"ssx:character/zoe\"]\nsuit_id = {hat}\nsuit_src = 1\nboard_id = {other}\nboard_src = 1\n\
         gear0_id = {pants}\ngear0_src = 1\n\
         [\"ssx:character/elise\"]\nsuit_id = 123\nsuit_src = 0\n\
         [\"neon:item/made\"]\nbase = \"ssx:board/a\"\ntitle = \"Made\"\n\
         [\"neo:item/made\"]\nbase = \"ssx:board/a\"\ntitle = \"Other\"\n"
    )
}

fn parsed(text: &str) -> ModState {
    ModState::parse(text.as_bytes()).unwrap()
}

fn fields(p: &Plan) -> Vec<String> {
    let mut v: Vec<String> = p.fields.iter().map(|c| format!("{}.{}", c.id, c.field)).collect();
    v.sort();
    v
}

#[test]
fn every_field_has_its_group() {
    let song = cid("p:music/list/1");
    assert_eq!(group_of(&song, "on"), None);
    assert_eq!(group_of(&song, "opener_played"), Some(Group::Progress));
    assert_eq!(group_of(&cid("p:map/m"), "on"), Some(Group::Progress), "only a song's switch is kept");
    for f in UNLOCK_FIELDS.iter().copied().chain(["suit_id", "geotag3_src", "board_id"]) {
        assert_eq!(group_of(&cid("p:character/r"), f), Some(Group::Unlocks), "{f}");
    }
    for f in ["state", "score", "gold", "m0_best", "visit_0000abcd", "w1", "suit_idx", "x_id", "performed"] {
        assert_eq!(group_of(&cid("p:event/e"), f), Some(Group::Progress), "{f}");
    }
}

#[test]
fn a_plan_takes_only_the_packages_entries() {
    let st = parsed(&state());
    let p = plan(&st, &neon(), PROGRESS, Vec::new());
    assert_eq!(
        fields(&p),
        [
            "neon:event/a.gold",
            "neon:event/a.score",
            "neon:event/a.state",
            "neon:music/list/1.opener_day",
            "neon:music/list/1.opener_played",
            "neon:trick/flip.performed",
            "neon_old:map/m.m0",
            "neon_old:map/m.m0_attempts",
            "neon_old:map/m.m0_best",
        ]
    );
    assert!(p.items.is_empty() && p.switches_kept == 1);
    let u = plan(&st, &neon(), UNLOCKS, Vec::new());
    assert_eq!(
        fields(&u),
        [
            "neon:character/sam.money_earned",
            "neon:character/sam.owned",
            "neon:character/sam.suit_id",
            "neon:character/sam.suit_src",
            "neon:character/sam.unlocked",
            "neon:event/a.purchased",
            "neon:gear/hat.owned",
            "neon:gear/suit.owned",
            "ssx:character/zoe.gear0_id",
            "ssx:character/zoe.gear0_src",
            "ssx:character/zoe.suit_id",
            "ssx:character/zoe.suit_src",
        ]
    );
    assert_eq!(u.items.iter().map(|i| i.to_string()).collect::<Vec<_>>(), ["neon:item/made"]);
    let mut after = st.clone();
    apply(&mut after, &plan(&st, &neon(), BOTH, Vec::new()));
    for kept in ["neo:event/b", "neo:board/cap", "neon2:event/c", "ssx:character/elise"] {
        assert_eq!(after.entries.get(&cid(kept)), st.entries.get(&cid(kept)), "{kept}");
    }
    let zoe = &after.entries[&cid("ssx:character/zoe")];
    assert_eq!(zoe.keys().collect::<Vec<_>>(), ["board_id", "board_src"]);
    let song = &after.entries[&cid("neon:music/list/1")];
    assert_eq!(song.keys().collect::<Vec<_>>(), ["on"], "the switch stays");
    for gone in ["neon:event/a", "neon_old:map/m", "neon:character/sam", "neon:gear/hat", "neon:trick/flip"] {
        assert!(!after.entries.contains_key(&cid(gone)), "{gone}");
    }
    assert_eq!(after.items.len(), 1);
}

fn profile(s: &Scratch, text: &str) -> (Store, ProfileId, PathBuf) {
    let store = Store::new(s.path()).with_wait(std::time::Duration::from_millis(200));
    let id = store.open().unwrap().list.active;
    std::fs::create_dir_all(store.profile_dir(&id)).unwrap();
    let save = store.save_path(&id);
    std::fs::write(state_path(&save), text).unwrap();
    for ns in ["neon", "neo"] {
        let dir = scripts_root(&save).join(ns);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("profile.bin"), format!("AVPROF\0\x01{ns}")).unwrap();
    }
    (store, id, save)
}

#[test]
fn a_reset_keeps_its_backup_and_the_others_entries() {
    let s = Scratch::new("reset");
    let canonical = parsed(&state()).write();
    let (store, id, save) = profile(&s, &canonical);
    let done = reset(&store, &id, &neon(), PROGRESS).unwrap();
    let backup = done.backup.clone().unwrap();
    assert!(backup.ends_with("ssxvprofile.mods.toml.before-reset1"), "{}", backup.display());
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), canonical);
    let after = std::fs::read_to_string(state_path(&save)).unwrap();
    let section = |t: &str, id: &str| -> String {
        let head = format!("[\"{id}\"]\n");
        let at = t.find(&head).unwrap_or_else(|| panic!("{id} in\n{t}"));
        let rest = &t[at..];
        rest[..rest[head.len()..].find("\n[").map_or(rest.len(), |e| e + head.len() + 1)].to_string()
    };
    for other in ["neo:event/b", "neo:board/cap", "neon2:event/c", "ssx:character/zoe", "neon:character/sam"] {
        assert_eq!(section(&after, other), section(&canonical, other), "{other}");
    }
    assert!(!after.contains("opener_played") && !after.contains("neon_old:map/m") && after.contains("on = false"));
    assert_eq!(done.scripts, [scripts_root(&save).join("neon/profile.bin.before-reset1")]);
    assert!(!scripts_root(&save).join("neon/profile.bin").exists());
    assert!(scripts_root(&save).join("neo/profile.bin").exists(), "another package's values stay");
    assert_eq!(report(&done)[0], "Progress: 9 fields of 4 entries, 1 script value file cleared");
    let again = reset(&store, &id, &neon(), PROGRESS).unwrap();
    assert!(again.plan.is_empty() && again.backup.is_none());
    for n in 0..5 {
        std::fs::write(state_path(&save), format!("format = 1\n[\"neon:event/a\"]\nscore = {n}\n")).unwrap();
        reset(&store, &id, &neon(), PROGRESS).unwrap();
    }
    let dir = store.profile_dir(&id);
    let kept: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.contains(".before-reset"))
        .collect();
    let mut kept = kept;
    kept.sort();
    assert_eq!(
        kept,
        [
            "ssxvprofile.mods.toml.before-reset4",
            "ssxvprofile.mods.toml.before-reset5",
            "ssxvprofile.mods.toml.before-reset6"
        ]
    );
}

#[test]
fn a_reset_is_refused_where_it_cannot_be_done_properly() {
    let s = Scratch::new("reset-refused");
    let (store, id, save) = profile(&s, &state());
    {
        let _lease = store.lease(Some(&id)).unwrap();
        assert!(matches!(reset(&store, &id, &neon(), BOTH), Err(ProfileError::InUse(_))));
        let mut ran = false;
        assert!(matches!(reset_every(&store, &neon(), BOTH, || ran = true), Err(ProfileError::InUse(_))));
        assert!(!ran, "nothing removed while a game plays a profile");
    }
    assert_eq!(std::fs::read_to_string(state_path(&save)).unwrap(), state());
    for bad in ["format = 1\n[\"neon:event/a\"]\nscore = \n", "format = 0\n", "format = 1\n[\"Not An Id\"]\nx = 1\n"] {
        std::fs::write(state_path(&save), bad).unwrap();
        let e = reset(&store, &id, &neon(), BOTH).unwrap_err().to_string();
        assert!(e.contains("does not read") && e.contains("not changed"), "{e}");
        assert_eq!(std::fs::read_to_string(state_path(&save)).unwrap(), bad);
    }
    std::fs::write(state_path(&save), "format = 9\n").unwrap();
    assert!(matches!(reset(&store, &id, &neon(), BOTH), Err(ProfileError::Newer(..))));
    assert!(matches!(reset_every(&store, &neon(), BOTH, || ()), Err(ProfileError::Newer(..))));
    assert_eq!(std::fs::read_to_string(state_path(&save)).unwrap(), "format = 9\n");
    std::fs::write(state_path(&save), vec![b'#'; ssx_content::profile_state::MAX_FILE_BYTES as usize + 1]).unwrap();
    assert!(reset(&store, &id, &neon(), BOTH).unwrap_err().to_string().contains("over"));
    let mut full = ModState::default();
    for i in 0..ssx_content::profile_state::MAX_ENTRIES {
        let ns = if i % 2 == 0 { "neon" } else { "neo" };
        assert!(full.set(&cid(&format!("{ns}:event/e{i}")), "score", StateValue::Int(i as i64)));
    }
    std::fs::write(state_path(&save), full.write()).unwrap();
    let done = reset(&store, &id, &neon(), BOTH).unwrap();
    assert_eq!(done.plan.fields.len(), ssx_content::profile_state::MAX_ENTRIES / 2);
    let after = ModState::read_file(&state_path(&save)).unwrap().unwrap();
    assert_eq!(after.entries.len(), ssx_content::profile_state::MAX_ENTRIES / 2);
    #[cfg(unix)]
    {
        let root = scripts_root(&save);
        std::fs::remove_dir_all(root.join("neon")).unwrap();
        std::os::unix::fs::symlink(s.path(), root.join("neon")).unwrap();
        let e = reset(&store, &id, &neon(), BOTH).unwrap_err();
        assert!(matches!(e, ProfileError::Foreign(..)), "{e}");
    }
}

#[test]
fn every_profile_is_reset_before_the_removal() {
    let s = Scratch::new("reset-every");
    let (store, first, save) = profile(&s, &state());
    let (_, second) = store.create("Ana").unwrap();
    std::fs::create_dir_all(store.profile_dir(&second)).unwrap();
    std::fs::write(state_path(&store.save_path(&second)), "format = 1\n[\"neon:map/m\"]\nm0 = \"race\"\n").unwrap();
    let (done, removed) = reset_every(&store, &neon(), PROGRESS, || "removed").unwrap();
    assert_eq!(removed, "removed");
    assert_eq!(done.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), [first.clone(), second.clone()]);
    assert!(done.iter().all(|(_, d)| d.backup.is_some()));
    let (_, trashed) = reset_every(&store, &neon(), BOTH, || Err::<(), &str>("the trash refused")).unwrap();
    assert_eq!(trashed, Err("the trash refused"), "the removal's own result");
    assert!(!std::fs::read_to_string(state_path(&save)).unwrap().contains("neon:character/sam"), "reset before it");
}
