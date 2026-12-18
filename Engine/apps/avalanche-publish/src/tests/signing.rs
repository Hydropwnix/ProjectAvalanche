use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ssx_update::trusted::ROOT_KEYS;

use super::*;
use crate::attest::Attested;
use crate::documents::pointer_document;
use crate::receive::receive;
use crate::record::Settings;
use crate::show::{KeyFiles, signing};
use crate::sign::{SecretKey, is_the_dev_key};

pub fn attestation(listed: &Listed, change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let of = |file: &ssx_update::list::File| {
        let name = crate::attest::name(listed.list.platform, file.path.as_str());
        serde_json::json!({"name": name, "digest": {"sha256": file.hash.to_string()}})
    };
    let mut output = serde_json::json!([{"verificationResult": {
        "signature": {"certificate": {
            "issuer": "https://token.actions.githubusercontent.com",
            "sourceRepositoryURI": SOURCE,
            "sourceRepositoryDigest": COMMIT,
            "buildSignerURI": format!("{SOURCE}/.github/workflows/build.yml@refs/heads/release/0.5"),
            "runnerEnvironment": "github-hosted",
        }},
        "statement": {
            "predicateType": "https://slsa.dev/provenance/v1",
            "subject": listed.list.files.iter().map(of).collect::<Vec<_>>(),
        },
    }}]);
    change(&mut output);
    serde_json::to_vec(&output).unwrap()
}

#[test]
fn a_person_reads_what_he_signs() {
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Release, 217);
    world.build("0.5.1", 221, &[217]);
    let lists = world.lists(221);
    let outputs: Vec<Vec<u8>> = lists.iter().map(|listed| attestation(listed, |_| ())).collect();
    let attested = Attested::read(&outputs, SOURCE).unwrap();
    let folder = world.sign(&world.drafts(Channel::Release, 221, false).unwrap(), &world.root[0]);
    let record = world.record();
    let show = |attested: Option<&Attested>| {
        signing(&record, &Signing::read(&folder).unwrap(), attested, &KeyFiles::default(), world.now)
    };
    let (text, good) = show(Some(&attested));
    assert!(good, "{text}");
    for said in [
        "what every player gets (release), Windows",
        "version 0.5.1, build 221",
        "players with version 0.5.0, build 217 are offered this update",
        &format!("commit {COMMIT}"),
        "11 files, every one exactly as GitHub's machines attested it for this commit",
        "from 2026-12-17 to 2027-06-19, epoch 1, counter 2",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }
    let line =
        format!("minisign -S -s ~/.minisign/avalanche-release.key -m {}/release-linux-x64.json", folder.display());
    assert!(text.contains(&line), "{text}");
    let (text, good) = show(None);
    assert!(!good && !text.contains("minisign -S") && text.contains("were not compared"), "{text}");
    let mut other = attested.clone();
    *other.files.get_mut("linux-x64/avalanche-game").unwrap() = Hash([7; 32]);
    other.files.remove("windows-x64/fonts/OFL.txt");
    let (text, good) = show(Some(&other));
    assert!(!good && !text.contains("minisign -S"), "{text}");
    assert!(text.contains("linux-x64: app/avalanche-game: other bytes than the attested file"), "{text}");
    assert!(text.contains("windows-x64: app/fonts/OFL.txt: not attested"), "{text}");
    other = Attested { commit: "f".repeat(40), ..attested };
    assert!(show(Some(&other)).0.contains("the list names the commit"));
    std::fs::remove_dir_all(&folder).unwrap();
    world.publish(Channel::Release, 221);
    let folder = world.sign(&world.drafts(Channel::Release, 217, true).unwrap(), &world.root[0]);
    let record = world.record();
    let (text, good) = signing(&record, &Signing::read(&folder).unwrap(), None, &KeyFiles::default(), world.now);
    assert!(good && text.contains("GOES BACK: players with version 0.5.1, build 221"), "{text}");
    assert!(text.contains("withdrawn builds: 221") && text.contains("the same files as when"), "{text}");
}

#[test]
fn an_attestation_of_something_else_is_refused() {
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    let lists = world.lists(217);
    let read = |change: &dyn Fn(&mut serde_json::Value)| {
        let outputs = [attestation(&lists[0], change), attestation(&lists[1], |_| ())];
        Attested::read(&outputs, SOURCE)
    };
    read(&|_| ()).unwrap();
    let certificate = |name: &'static str, value: &'static str| {
        move |o: &mut serde_json::Value| o[0]["verificationResult"]["signature"]["certificate"][name] = value.into()
    };
    refused(read(&certificate("issuer", "https://example.org")), "attested by https://example.org");
    refused(read(&certificate("sourceRepositoryURI", "https://github.com/other/game")), "built from");
    refused(read(&certificate("sourceRepositoryDigest", "ffff")), "not of one commit");
    refused(read(&certificate("runnerEnvironment", "self-hosted")), "built on self-hosted");
    let signer = "https://github.com/example/game-evil/.github/workflows/build.yml@refs/heads/main";
    refused(read(&certificate("buildSignerURI", signer)), "built by the workflow");
    refused(read(&|o| o[0]["verificationResult"]["statement"]["predicateType"] = "x".into()), "another kind");
    refused(read(&|o| *o = serde_json::json!([])), "no attestation");
    refused(Attested::read(&[b"not json".to_vec()], SOURCE), "no JSON");
}

#[test]
fn only_right_signatures_are_taken() {
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    let drafts = world.drafts(Channel::Candidate, 217, false).unwrap();
    let name = pointer_document(Channel::Candidate, Platform::LinuxX64);
    let before = names(&world.path("record"));
    let with = |change: &dyn Fn(&Path)| {
        let folder = world.sign(&drafts, &world.root[0]);
        change(&folder);
        let taken = Signing::read(&folder).and_then(|signing| signing.take(&world.record(), world.now));
        std::fs::remove_dir_all(folder).unwrap();
        taken
    };
    let signature = format!("{name}.minisig");
    refused(with(&|f| std::fs::remove_file(f.join(&signature)).unwrap()), "is not signed yet");
    refused(with(&|f| std::fs::write(f.join(format!("{name}.minisig2")), "x").unwrap()), "SLH-DSA");
    let dev = |f: &Path| {
        let document = std::fs::read(f.join(&name)).unwrap();
        let mut file = world.dev.sign(&document);
        file.truncate(file.len() - document.len());
        std::fs::write(f.join(&signature), file).unwrap();
    };
    refused(with(&dev), "not signed by a key of its epoch");
    let changed = |f: &Path| {
        let document = std::fs::read_to_string(f.join(&name)).unwrap().replace("\"counter\": 1", "\"counter\": 2");
        std::fs::write(f.join(&name), document).unwrap();
    };
    refused(with(&changed), "not signed by a key of its epoch");
    let swapped = |f: &Path| {
        let other = pointer_document(Channel::Candidate, Platform::WindowsX64);
        std::fs::copy(f.join(format!("{other}.minisig")), f.join(&signature)).unwrap();
    };
    refused(with(&swapped), "not signed by a key of its epoch");
    refused(with(&|f| std::fs::write(f.join("other.txt"), "x").unwrap()), "no document and no signature");
    refused(with(&|f| std::fs::remove_dir_all(f.join("lists")).unwrap()), "the list of build 217 is not there");
    assert_eq!(names(&world.path("record")), before);
    assert!(world.record().all_pointers().next().is_none() && world.record().lists.is_empty());
    let taken = with(&|_| ()).unwrap();
    assert!(taken.contains(&"v1/candidate/linux-x64.signed".to_owned()), "{taken:?}");
    refused(with(&|_| ()), "the counter 1 is not above the last one");
}

#[test]
fn a_record_that_was_written_by_somebody_else_is_refused() {
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Candidate, 217);
    let record = world.path("record");
    let read = || Record::read_as(&record, &world.root_keys());
    let with = |path: &str, change: &dyn Fn(&Path)| {
        let path = record.join(path);
        let before = std::fs::read(&path).unwrap();
        change(&path);
        let said = read();
        std::fs::write(&path, before).unwrap();
        said
    };
    let other = |path: &Path| {
        let mut bytes = std::fs::read(path).unwrap();
        let last = bytes.len() - 20;
        bytes[last] ^= 1;
        std::fs::write(path, bytes).unwrap();
    };
    refused(with("record/keys/1.signed", &other), "1.signed");
    refused(with("record/pointers/candidate/linux-x64/1-1.signed", &other), "not signed by a key of its epoch");
    refused(
        with("record/lists/217-linux-x64.json", &|path| {
            let text = std::fs::read_to_string(path).unwrap();
            std::fs::write(path, format!("{text}\n")).unwrap();
        }),
        "no pointer names this list",
    );
    let list = std::fs::read(record.join("record/lists/217-linux-x64.json")).unwrap();
    std::fs::remove_file(record.join("record/lists/217-linux-x64.json")).unwrap();
    refused(read(), "missing, or another list");
    std::fs::write(record.join("record/lists/217-linux-x64.json"), list).unwrap();
    std::fs::rename(
        record.join("record/pointers/candidate/linux-x64/1-1.signed"),
        record.join("record/pointers/candidate/linux-x64/1-7.signed"),
    )
    .unwrap();
    refused(read(), "the pair is another");
}

#[test]
fn the_record_names_the_launchers_root_keys() {
    let world = World::new();
    let record = world.path("record");
    let launchers = || RootKeys::Pair(ROOT_KEYS.map(str::to_owned));
    let not_theirs = "root_keys: not the keys the launcher is built with";
    refused(Record::read_as(&record, &launchers()), not_theirs);
    #[cfg(not(ssx_update_test_server))]
    {
        assert_eq!(RootKeys::built_in(), launchers());
        refused(Record::read(&record), not_theirs);
    }
    #[cfg(ssx_update_test_server)]
    {
        assert_eq!(RootKeys::built_in(), RootKeys::Own);
        assert_eq!(Record::read(&record).unwrap().settings.root_keys, world.root.each_ref().map(Key::public_text));
    }
    let settings = |keys: [&str; 2], required: &RootKeys| {
        let bases = ["https://example.org/build-{build}/"];
        let text = serde_json::json!({"format": 1, "root_keys": keys, "source": SOURCE, "bases": bases});
        Settings::read(text.to_string().as_bytes(), required)
    };
    let ([a, b], other) = (ROOT_KEYS, world.root[0].public_text());
    assert_eq!(settings([a, b], &launchers()).unwrap().root_keys, [a, b]);
    assert_eq!(settings([b, a], &launchers()).unwrap().root_keys, [b, a]);
    refused(settings([a, &other], &launchers()), not_theirs);
    refused(settings([&other, b], &launchers()), not_theirs);
    refused(settings([a, b], &RootKeys::Pair([a.to_owned(), a.to_owned()])), not_theirs);
    refused(settings([a, a], &launchers()), "root_keys: twice the same key");
}

#[test]
fn a_key_list_keeps_its_duties() {
    let mut world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Candidate, 217);
    world.build("0.6.0-dev", 230, &[]);
    world.publish(Channel::Dev, 230);
    let keys = |world: &World, change: &dyn Fn(&mut Keys)| {
        let mut keys = world.keys();
        change(&mut keys);
        Drafts::keys(&world.record(), &keys, world.now)
    };
    let dev = world.dev.public_text();
    refused(keys(&world, &|keys| keys[0].1.push(dev.clone())), "release and dev have the same key");
    let root = world.root[0].public_text();
    refused(keys(&world, &|keys| keys[1].1.push(root.clone())), "a root key signs key lists alone");
    refused(keys(&world, &|keys| keys[0].1[0] = "RWx".into()), "no public key of minisign");
    refused(keys(&world, &|keys| keys[2].0 = Channel::Release), "no key for dev");
    let old = std::mem::replace(&mut world.dev, Key::new());
    world.now = world.now.plus_days(2);
    let drafts = keys(&world, &|_| ()).unwrap();
    let wrong = |from: &str, to: &str| {
        let text = String::from_utf8(drafts.keys.clone().unwrap()).unwrap();
        crate::duties::of_keys(&world.record(), text.replacen(from, to, 1).as_bytes(), world.now).join("\n")
    };
    assert_eq!(wrong("", ""), "");
    assert!(wrong("\"epoch\": 2", "\"epoch\": 1").contains("dev: a key was replaced, so the epoch is 2"));
    assert!(wrong("\"epoch\": 1", "\"epoch\": 2").contains("no key was replaced, so the epoch is 1"));
    assert!(wrong("\"counter\": 2", "\"counter\": 1").contains("the counter 1 is not above the last one"));
    refused(world.sign_and_take(&drafts, &old), "by a key that may not sign this");
    world.sign_and_take(&drafts, &world.root[1]).unwrap();
    let due = crate::upkeep::due(&world.record(), world.now);
    assert!(due.iter().filter(|due| due.due).all(|due| due.what.starts_with("dev")), "{due:?}");
    assert_eq!(due.iter().filter(|due| due.due).count(), 2);
    let drafts = Drafts::renewed(&world.record(), Channel::Dev, world.now).unwrap();
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    let pointer = world.record().current(Channel::Dev, Platform::LinuxX64).unwrap().clone();
    assert_eq!((pointer.pair.epoch, pointer.pair.counter, pointer.id.build), (2, 1, 230));
}

fn secret_file(key: &Key, change: impl FnOnce(&mut [u8])) -> String {
    let mut bytes = STANDARD.decode(key.secret_text()).unwrap();
    change(&mut bytes);
    format!("untrusted comment: minisign secret key\n{}\n", STANDARD.encode(bytes))
}

#[test]
fn the_dev_channel_is_signed_here() {
    let world = World::new();
    let given = Key::new();
    let key = SecretKey::read(&secret_file(&given, |_| ())).unwrap();
    assert_eq!(key.public(), given.public_text());
    assert_eq!(SecretKey::read(&given.secret_text()).unwrap().public(), given.public_text());
    for (text, why) in [
        (secret_file(&given, |key| key[2..4].copy_from_slice(b"Sc")), "has a password"),
        (secret_file(&given, |key| key[60] ^= 1), "damaged"),
        (secret_file(&given, |key| key[100] ^= 1), "damaged"),
        (secret_file(&given, |key| key[0] ^= 1), "another kind"),
        (String::new(), "no secret key"),
        ("AAAA".into(), "no secret key"),
        (given.public_text(), "no secret key"),
    ] {
        let said = format!("{:#}", SecretKey::read(&text).err().expect("a refusal"));
        assert!(said.contains(why), "{said}");
        assert!(text.split_whitespace().all(|word| word.len() < 10 || !said.contains(word)), "{said}");
    }
    refused(is_the_dev_key(&world.record(), &key), "is not the key the key list names for dev");
    let mut keys = world.keys();
    keys[2].1 = vec![given.public_text()];
    let drafts = Drafts::keys(&world.record(), &keys, world.now).unwrap();
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    is_the_dev_key(&world.record(), &key).unwrap();
    world.build("0.6.0-dev", 230, &[]);
    let folder = world.path("dev");
    world.drafts(Channel::Dev, 230, false).unwrap().write(&folder).unwrap();
    let signing = Signing::read(&folder).unwrap();
    signing.sign_dev(&key).unwrap();
    signing.take(&world.record(), world.now).unwrap();
    assert_eq!(world.now_at(Channel::Dev), (230, vec![]));
    world.build("0.5.0", 217, &[]);
    let folder = world.path("candidate");
    world.drafts(Channel::Candidate, 217, false).unwrap().write(&folder).unwrap();
    refused(Signing::read(&folder).unwrap().sign_dev(&key), "candidate: signed by hand, never here");
    refused(SecretKey::from_environment("AVALANCHE_NO_SUCH_KEY").map(drop), "is not set");
}

#[test]
fn the_first_address_takes_dev_pointers_alone() {
    let mut world = World::new();
    let roots: Vec<_> = world.root.iter().map(Key::public).collect();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Candidate, 217);
    world.build("0.6.0-dev", 230, &[]);
    world.publish(Channel::Dev, 230);
    let file = |name: &str| std::fs::read(world.path("record").join(name)).unwrap();
    let site = world.path("site");
    std::fs::create_dir_all(site.join("v1")).unwrap();
    std::fs::write(site.join("v1/keys.signed"), file("v1/keys.signed")).unwrap();
    let first = file("v1/dev/linux-x64.signed");
    receive(&site, &roots, &first, world.now).unwrap();
    assert_eq!(std::fs::read(site.join("v1/dev/linux-x64.signed")).unwrap(), first);
    let candidate = file("v1/candidate/linux-x64.signed");
    refused(receive(&site, &roots, &candidate, world.now), "by a key that may not sign this");
    refused(receive(&site, &roots, &first, world.now), "its counter 1 is not above the one here, 1");
    let mut broken = first.clone();
    let last = broken.len() - 10;
    broken[last] ^= 1;
    refused(receive(&site, &roots, &broken, world.now), "does not fit the document");
    refused(receive(&site, &roots, &vec![b'x'; 70_000], world.now), "larger than a pointer");
    refused(receive(&site, &roots[..0], &first, world.now), "the key list here");
    world.now = world.now.plus_days(1);
    let drafts = Drafts::renewed(&world.record(), Channel::Dev, world.now).unwrap();
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    let second = std::fs::read(world.path("record/v1/dev/linux-x64.signed")).unwrap();
    refused(receive(&site, &roots, &second, world.now.plus_days(31)), "it is over");
    refused(receive(&site, &roots, &second, world.now.plus_days(-3)), "made in the future");
    receive(&site, &roots, &second, world.now).unwrap();
    refused(receive(&site, &roots, &first, world.now), "its counter 1 is not above the one here, 2");
    assert_eq!(names(&site.join("v1")), BTreeSet::from(["dev".to_owned(), "keys.signed".to_owned()]));
}
