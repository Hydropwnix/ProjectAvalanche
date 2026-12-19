use ssx_update::judge::{Installed, Offer, offer};
use ssx_update::pointer::{Pointer, Setup};

use super::*;
use crate::duties;
use crate::upkeep;

fn against(world: &World, drafts: &Drafts, change: impl Fn(&mut Pointer)) -> String {
    let mut pointers: Vec<Pointer> = drafts.pointers.iter().map(|(pointer, _)| pointer.clone()).collect();
    pointers.iter_mut().for_each(change);
    duties::of_pointers(&world.record(), &pointers, &drafts.lists, world.now).join("\n")
}

#[test]
fn a_release_is_its_candidate() {
    let mut world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Candidate, 217);
    world.build("0.5.0", 218, &[217]);
    world.publish(Channel::Candidate, 218);
    assert_eq!(world.now_at(Channel::Candidate), (218, vec![]));
    world.now = world.now.plus_days(3);
    let drafts = world.drafts(Channel::Release, 218, false).unwrap();
    assert_eq!(drafts.pointers.len(), 2);
    assert!(drafts.lists.is_empty(), "the record has them");
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    let record = world.record();
    for platform in Platform::ALL {
        let of = |channel| record.current(channel, platform).unwrap().list;
        assert_eq!(of(Channel::Release), of(Channel::Candidate));
    }
    world.build("0.5.1", 221, &[218]);
    let drafts = world.drafts(Channel::Release, 221, false).unwrap();
    assert_eq!(drafts.pointers.len(), 4);
    let alone = |drafts: &Drafts| {
        let release = drafts.pointers.iter().filter(|(p, _)| p.channel == Channel::Release).cloned().collect();
        Drafts { pointers: release, ..drafts.clone() }
    };
    let said = against(&world, &alone(&drafts), |_| ());
    assert!(said.contains("the candidate channel has to name build 221 too"), "{said}");
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    assert_eq!(world.now_at(Channel::Candidate), (221, vec![]));
    world.build("0.6.0", 230, &[221]);
    world.publish(Channel::Candidate, 230);
    world.build("0.5.2", 231, &[221]);
    world.publish(Channel::Release, 231);
    assert_eq!((world.now_at(Channel::Release).0, world.now_at(Channel::Candidate).0), (231, 230));
}

#[test]
fn a_way_back_withdraws_every_later_build() {
    let world = World::new();
    for (n, version) in [(217, "0.5.0"), (221, "0.5.1"), (222, "0.5.2")] {
        world.build(version, n, &[]);
        world.publish(Channel::Release, n);
    }
    refused(world.drafts(Channel::Release, 217, false), "that withdraws [221, 222] (say so with --withdraw)");
    let drafts = world.drafts(Channel::Release, 217, true).unwrap();
    let said = against(&world, &drafts, |p| p.withdrawn.retain(|n| *n != 221));
    assert!(said.contains("withdrawn has to name [221]"), "{said}");
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    assert_eq!(world.now_at(Channel::Release), (217, vec![221, 222]));
    assert_eq!(world.now_at(Channel::Candidate), (217, vec![221, 222]));
    let record = world.record();
    let pointer = record.current(Channel::Release, Platform::LinuxX64).unwrap();
    for n in [221, 222] {
        let listed = &record.lists[&(n, Platform::LinuxX64)];
        let installed = Installed { id: listed.list.id, list: Some(listed.hash) };
        assert_eq!(offer(installed, pointer), Offer::GoBack);
    }
    refused(world.drafts(Channel::Candidate, 222, false), "withdrawn");
    let said = duties::of_a_build(&record, &world.lists(222)[0]).join("\n");
    assert!(said.is_empty(), "a list that was published stays what it is: {said}");
    world.build("0.5.3", 225, &[]);
    let drafts = world.drafts(Channel::Release, 225, false).unwrap();
    let said = against(&world, &drafts, |p| p.withdrawn.clear());
    assert!(said.contains("withdrawn has to name [221, 222]"), "{said}");
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    assert_eq!(world.now_at(Channel::Candidate), (225, vec![221, 222]));
}

#[test]
fn a_withdrawn_build_is_left_by_every_channel() {
    let world = World::new();
    for (n, version) in [(217, "0.5.0"), (221, "0.5.1")] {
        world.build(version, n, &[]);
        world.publish(Channel::Release, n);
    }
    let drafts = world.drafts(Channel::Release, 217, true).unwrap();
    let release: Vec<_> = drafts.pointers.iter().filter(|(p, _)| p.channel == Channel::Release).cloned().collect();
    let said = against(&world, &Drafts { pointers: release, ..drafts }, |_| ());
    assert!(said.contains("candidate for linux-x64: still names the withdrawn build 221"), "{said}");
    let world = World::new();
    for (n, version) in [(217, "0.5.0"), (221, "0.5.1")] {
        world.build(version, n, &[]);
        world.publish(Channel::Candidate, n);
    }
    world.point(Channel::Candidate, 217, true).unwrap();
    refused(world.drafts(Channel::Release, 221, false), "build 221 is withdrawn");
    std::fs::remove_dir_all(world.storage(221)).unwrap();
    world.build_with("0.5.1", 221, &[], &[("new.txt", b"new")], 2).unwrap();
    let said = duties::of_a_build(&world.record(), &world.lists(221)[0]).join("\n");
    assert!(said.contains("was published with another list") && said.contains("was withdrawn"), "{said}");
}

#[test]
fn a_pointer_that_breaks_a_duty_is_refused() {
    let mut world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Release, 217);
    world.build("0.5.1", 221, &[217]);
    let good = world.drafts(Channel::Release, 221, false).unwrap();
    assert_eq!(against(&world, &good, |_| ()), "");
    let now = world.now;
    for (change, why) in [
        (&(|p: &mut Pointer| p.pair.counter = 1) as &dyn Fn(&mut Pointer), "the counter 1 is not above the last one"),
        (&|p| p.pair.epoch = 2, "the epoch is 1 in the key list"),
        (&|p| p.created = now.plus_days(-1), "made before the last one"),
        (&|p| p.created = now.plus_days(1), "made in the future"),
        (&|p| p.expires = now.plus_days(185), "it lives up to 184 days"),
        (&|p| p.expires = now, "it ends on"),
        (&|p| p.list_size += 1, "its list is of another build or size"),
        (&|p| p.list = Hash([0; 32]), "the list of build 221 is not there"),
        (&|p| p.id.build = 222, "its list is of another build or size"),
        (&|p| p.platform = Platform::LinuxX64, "two pointers at once"),
    ] {
        let said = against(&world, &good, change);
        assert!(said.contains(why), "{why}: {said}");
    }
    let one = Drafts { pointers: good.pointers[..1].to_vec(), ..good.clone() };
    assert!(against(&world, &one, |_| ()).contains("the two systems' pointers name different builds"));
    world.build("0.6.0-dev", 230, &[]);
    refused(world.drafts(Channel::Candidate, 230, false), "build 230 is of the line dev");
    refused(world.drafts(Channel::Dev, 221, false), "build 221 is of the line stable");
    assert!(upkeep::due(&world.record(), now).iter().all(|due| !due.due));
    world.now = now.plus_days(150);
    let due = upkeep::due(&world.record(), world.now);
    assert!(due.iter().filter(|due| due.due).count() == 4 && !due[0].due, "{due:?}");
    let drafts = Drafts::renewed(&world.record(), Channel::Release, world.now).unwrap();
    world.sign_and_take(&drafts, &world.root[1]).unwrap();
    let pointer = world.record().current(Channel::Release, Platform::WindowsX64).unwrap().clone();
    assert_eq!((pointer.id.build, pointer.pair.counter, pointer.expires), (217, 2, world.now.plus_days(184)));
    world.now = now.plus_days(431);
    refused(Drafts::renewed(&world.record(), Channel::Release, world.now), "the key list ended");
}

#[test]
fn paths_and_parts_keep_what_they_were() {
    let world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Release, 217);
    let folder = world.package(Platform::LinuxX64, 221, &[]);
    std::fs::remove_dir_all(folder.join("fonts")).unwrap();
    std::fs::write(folder.join("fonts"), b"a file").unwrap();
    let files = package::read(&folder, Platform::LinuxX64).unwrap();
    assert!(files.iter().any(|f| f.path.as_str() == "app/fonts"));
    let record = world.record();
    let listed = world.lists(217).remove(1);
    let changed = |change: &dyn Fn(&mut json::Object)| {
        let mut object = json::read(&listed.bytes).unwrap();
        object.insert("build".into(), Value::Number(221));
        change(&mut object);
        duties::of_a_build(&record, &Listed::read(json::write(&object)).unwrap()).join("\n")
    };
    let entry = |object: &mut json::Object, path: &str, change: &dyn Fn(&mut json::Object)| {
        let Some(Value::List(files)) = object.get_mut("files") else { panic!("no files") };
        for file in files {
            let Value::Object(file) = file else { panic!("no file") };
            if file["path"] == Value::Text(path.into()) {
                change(file);
            }
        }
    };
    assert_eq!(changed(&|_| ()), "");
    let said =
        changed(&|o| entry(o, "app/fonts/OFL.txt", &|file| drop(file.insert("path".into(), "app/Fonts".into()))));
    assert!(said.contains("app/Fonts: was a folder in build 217"), "{said}");
    let fonts = |default: Option<bool>| {
        changed(&|object| {
            let mut part = json::Object::from([("id".into(), "fonts".into()), ("required".into(), Value::Flag(false))]);
            part.extend(default.map(|default| ("default".to_owned(), Value::Flag(default))));
            let Some(Value::List(parts)) = object.get_mut("parts") else { panic!("no parts") };
            parts.push(Value::Object(part));
            entry(object, "app/fonts/OFL.txt", &|file| drop(file.insert("part".into(), "fonts".into())));
        })
    };
    assert!(fonts(None).contains("was of the part core in build 217; fonts needs default: true"), "{}", fonts(None));
    assert!(fonts(Some(false)).contains("needs default: true"));
    assert_eq!(fonts(Some(true)), "");
}

#[test]
fn a_stolen_root_key_ends_the_builds_that_trust_it() {
    let mut world = World::new();
    world.build("0.5.0", 217, &[]);
    world.publish(Channel::Release, 217);
    world.build("0.5.1", 221, &[217]);
    world.publish(Channel::Release, 221);
    let stolen = std::mem::replace(&mut world.root[0], Key::new());
    world.settings(&[stolen.public_text()]);
    world.build("0.5.2", 222, &[221]);
    refused(world.drafts(Channel::Release, 222, true), "the key list is signed with a stolen root key");
    let keys = Drafts::keys(&world.record(), &world.keys(), world.now).unwrap();
    refused(world.sign_and_take(&keys, &stolen), "by a key that may not sign this");
    world.sign_and_take(&keys, &world.root[1]).unwrap();
    refused(world.drafts(Channel::Release, 222, false), "that withdraws [217, 221]");
    let drafts = world.drafts(Channel::Release, 222, true).unwrap();
    let said = against(&world, &drafts, |p| p.withdrawn.clear());
    assert!(said.contains("withdrawn has to name [217, 221]"), "{said}");
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    assert_eq!(world.now_at(Channel::Candidate), (222, vec![217, 221]));
    let (good, bad) = (world.root[0].public_text(), stolen.public_text());
    world.build("0.5.3", 223, &[]);
    world.change_list(223, |o| {
        drop(o.insert("roots".into(), Value::List(vec![bad.clone().into(), good.clone().into()])))
    });
    let said = duties::of_a_build(&world.record(), &world.lists(223)[0]).join("\n");
    assert!(said.contains("trusts the stolen root key") && said.contains("does not trust the root key"), "{said}");
}

#[test]
fn dev_builds_go_after_two_weeks() {
    let mut world = World::new();
    world.build("0.5.0", 210, &[]);
    world.publish(Channel::Release, 210);
    for n in 211..=215 {
        world.build("0.6.0-dev", n, &[]);
        world.publish(Channel::Dev, n);
        world.now = world.now.plus_days(1);
    }
    let releases = |now: Time| {
        let published = |n: i64| now.plus_days(n - 220).to_string();
        let one = |n: i64| serde_json::json!({"tagName": format!("build-{n}"), "publishedAt": published(n), "isDraft": false});
        let mut all: Vec<_> = (209..=215).map(one).collect();
        all.push(serde_json::json!({"tagName": "v0.5.0", "publishedAt": published(0), "isDraft": false}));
        all.push(serde_json::json!({"tagName": "build-211", "publishedAt": published(0), "isDraft": true}));
        serde_json::to_vec(&all).unwrap()
    };
    let old = |now: Time| upkeep::old(&world.record(), &releases(now), now).unwrap();
    assert_eq!(old(world.now), Vec::<u16>::new(), "none is two weeks old");
    let later = world.now.plus_days(20);
    let by_age = |now: Time| {
        let all = serde_json::json!((209..=215)
            .map(|n| serde_json::json!({"tagName": format!("build-{n}"), "publishedAt": NOW.to_string(), "isDraft": false}))
            .collect::<Vec<_>>());
        upkeep::old(&world.record(), &serde_json::to_vec(&all).unwrap(), now).unwrap()
    };
    assert_eq!(by_age(later), [211, 212, 213]);
    assert_eq!(by_age(NOW.plus_days(13)), Vec::<u16>::new());
    let line = |line| upkeep::bases(&world.record(), line);
    assert_eq!(line(ssx_update::types::Line::Dev), [215, 214, 210]);
    assert_eq!(line(ssx_update::types::Line::Stable), [210, 215]);
}

#[test]
fn setup_is_named_by_the_windows_pointers_of_its_build() {
    let mut world = World::new();
    world.build("0.5.0", 217, &[]);
    let setup = Setup { sha256: Hash::of(b"Setup 217"), size: 9 };
    let with = |setup| Saying { setup, ..Saying::default() };
    let pointers = |world: &World, n, channel, said: &Saying| {
        Drafts::pointers(&world.record(), channel, &world.lists(n), false, said, world.now)
    };
    let drafts = pointers(&world, 217, Channel::Candidate, &with(Some(setup))).unwrap();
    let named: Vec<_> = drafts.pointers.iter().map(|(p, _)| (p.platform, p.setup)).collect();
    assert_eq!(named, [(Platform::WindowsX64, Some(setup)), (Platform::LinuxX64, None)]);
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    world.now = world.now.plus_days(3);
    let drafts = world.drafts(Channel::Release, 217, false).unwrap();
    assert!(drafts.pointers.iter().all(|(p, _)| p.setup == (p.platform == Platform::WindowsX64).then_some(setup)));
    world.sign_and_take(&drafts, &world.root[0]).unwrap();
    let renewed = Drafts::renewed(&world.record(), Channel::Release, world.now).unwrap();
    assert!(renewed.pointers.iter().any(|(p, _)| p.setup == Some(setup)));
    let other = Setup { sha256: Hash::of(b"another Setup"), size: 13 };
    refused(pointers(&world, 217, Channel::Candidate, &with(Some(other))), "build 217 has another Setup already");
    let drafts = world.drafts(Channel::Candidate, 217, false).unwrap();
    let said = against(&world, &drafts, |p| p.setup = p.setup.map(|_| other));
    assert!(said.contains("build 217 has another Setup already"), "{said}");
    world.build("0.5.1-dev", 218, &[217]);
    refused(pointers(&world, 218, Channel::Dev, &with(Some(setup))), "the dev channel's key is CI's");
    let drafts = pointers(&world, 218, Channel::Dev, &Saying::default()).unwrap();
    assert!(drafts.pointers.iter().all(|(p, _)| p.setup.is_none()));
    let said = against(&world, &drafts, |p| p.setup = (p.platform == Platform::WindowsX64).then_some(setup));
    assert!(said.contains("the dev channel's key is CI's"), "{said}");
}
