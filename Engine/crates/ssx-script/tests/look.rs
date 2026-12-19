use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;
use ssx_content::manifest::{Files, Scripts};
use ssx_script::host::game::look::{LookSync, Pixels, ReadDone, ReadOrder};
use ssx_script::host::game::state::ShellView;
use ssx_script::host::game::{Catalog, ContentMeta, FrameReport, GameFrame};
use ssx_script::host::package::PackageScripts;
use ssx_script::host::{HostConfig, ScriptHost, Side};

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn package(name: &str, textures: bool, shaders: &[(&str, &str)], src: &str) -> PackageScripts {
    let scripts = Scripts { client: vec!["client/**/*.luau".into()], server: vec![], shared: vec![] };
    let sources = [("client/main.luau".to_string(), src.to_string())];
    let limits = HostConfig::new(Side::Client).limits;
    let mut p = PackageScripts::from_memory(
        name,
        Side::Client,
        &scripts,
        &Files::default(),
        toml::Table::new(),
        &sources,
        &limits,
    )
    .unwrap();
    p.api = 2;
    p.grants.textures = textures;
    p.shaders = shaders.iter().map(|(f, t)| (f.to_string(), Ok(Arc::<str>::from(*t)))).collect::<BTreeMap<_, _>>();
    p
}

fn host() -> ScriptHost {
    let h = ScriptHost::new(HostConfig::new(Side::Client)).unwrap();
    let mut cat = Catalog::default();
    for m in ["ssx:texture/fe/logo", "suits:texture/mask", "ssx:sound/fe/click"] {
        cat.ids.insert(id(m), ContentMeta { source: "ssx".into(), layer: "L1 port" });
    }
    h.set_catalog(Arc::new(cat));
    h
}

fn out(h: &ScriptHost, name: &str) -> Vec<String> {
    h.take_output(name).map(|o| o.lines).unwrap_or_default()
}

fn at(ms: u64) -> GameFrame {
    let shell = ShellView { state: "menu", ..ShellView::default() };
    GameFrame { now: Duration::from_millis(ms), shell, ..GameFrame::default() }
}

fn looks(r: &FrameReport) -> Vec<(u32, Option<u32>)> {
    wanted(r).looks.iter().map(|(slot, l)| (*slot, l.look.whole.colour)).collect()
}

fn wanted(r: &FrameReport) -> &LookSync {
    r.orders.look.wanted.as_deref().expect("the wanted looks")
}

#[test]
fn pixel_reads_need_their_declaration() {
    let h = host();
    let probe = "print(type(look.set), type(look.get), type(look.clear), type(image.fromTexture))";
    h.start(package("plain", false, &[], probe)).unwrap();
    assert_eq!(out(&h, "plain"), ["function\tfunction\tfunction\tnil"]);
    h.start(package("reader", true, &[], probe)).unwrap();
    assert_eq!(out(&h, "reader"), ["function\tfunction\tfunction\tfunction"]);
    let mut srv = package("srv", false, &[], probe);
    srv.grants = ssx_content::manifest::Declarations::NONE;
    let dir = std::env::temp_dir().join(format!("ssx-look-srv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    h.start_server_resource(srv, &dir).unwrap();
    assert_eq!(out(&h, "srv"), ["function\tfunction\tfunction\tnil"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_look_is_checked_ordered_and_read_back() {
    let h = host();
    let src = "print(look.set('jackets', {colour = 0xFF8000, parts = {{glow = {colour = 0x00FFFF, intensity = 60}}}})) \
               print(look.set('pants', {colour = 0 / 0})) print(look.set('pants', {glow = {intensity = 101}})) \
               print(look.set('pants', {masks = {{texture = 'ssx:texture/a', image = 'other:generated/m'}}})) \
               print(look.set('pants', {masks = {{texture = 'ssx:texture/a', image = 'suits:generated/none'}}})) \
               print(pcall(look.set, 'cape', {})) \
               local l = look.get('jackets') print(l.colour, l.parts[1].glow.intensity, l.parts[1].glow.colour) \
               print(look.get('pants'))";
    h.start(package("suits", false, &[], src)).unwrap();
    let lines = out(&h, "suits");
    assert_eq!(lines[0], "true\tnil");
    assert!(lines[1].starts_with("false") && lines[1].contains("colour"), "{}", lines[1]);
    assert!(lines[2].starts_with("false") && lines[2].contains("look.glow.intensity"), "{}", lines[2]);
    assert!(lines[3].starts_with("false") && lines[3].contains("package's images"), "{}", lines[3]);
    assert!(lines[4].starts_with("false") && lines[4].contains("no source provides it"), "{}", lines[4]);
    assert!(lines[5].starts_with("false") && lines[5].contains("cape"), "{}", lines[5]);
    assert_eq!(lines[6], format!("{}\t60\t{}", 0xFF8000, 0x00FFFF));
    assert_eq!(lines[7], "nil");
    let r = h.frame(at(16)).unwrap();
    assert_eq!(looks(&r), [(4, Some(0xFF8000))]);
    h.start(package("other", false, &[], "print(look.clear('jackets')) print(look.get('jackets'))")).unwrap();
    let lines = out(&h, "other");
    assert!(lines[0].starts_with("false") && lines[0].contains("no look of this package"), "{}", lines[0]);
    assert_eq!(lines[1], "nil");
}

#[test]
fn a_hook_is_a_declared_shader_file() {
    let h = host();
    let hook = ssx_content::shader::CHARACTER_TEMPLATE;
    let src = "print(look.set('jackets', {hook = 'shaders/stray.wgsl', colour = 1})) \
               print(look.set('jackets', {hook = '../x.wgsl'})) \
               print(look.set('jackets', {hook = 'shaders/suit.lua'})) \
               print(look.set('jackets', {hook = 'shaders/suit.wgsl', colour = 1}))";
    h.start(package("suits", false, &[("shaders/suit.wgsl", hook)], src)).unwrap();
    let lines = out(&h, "suits");
    assert!(lines[0].starts_with("false") && lines[0].contains("declares in [shaders]"), "{}", lines[0]);
    assert!(lines[1].starts_with("false") && lines[1].contains("hook"), "{}", lines[1]);
    assert!(lines[2].starts_with("false") && lines[2].contains("not a .wgsl file"), "{}", lines[2]);
    assert_eq!(lines[3], "true\tnil");
    let r = h.frame(at(16)).unwrap();
    let carried = wanted(&r).looks.get(&4).and_then(|l| l.hook.clone());
    assert_eq!(carried, Some(("shaders/suit.wgsl".to_string(), Arc::<str>::from(hook))));
}

#[test]
fn looks_keep_to_their_rate_sessions_and_the_stop() {
    let h = host();
    let src = "for i = 1, 9 do print(look.set('gloves', {colour = i})) end";
    h.start(package("suits", false, &[], src)).unwrap();
    let lines = out(&h, "suits");
    assert!(lines[..8].iter().all(|l| l == "true\tnil"), "{lines:?}");
    assert!(lines[8].starts_with("false") && lines[8].contains("at most 8"), "{}", lines[8]);
    let r = h.frame(at(16)).unwrap();
    assert_eq!(looks(&r), [(6, Some(8))]);
    let again = h.frame(at(20)).unwrap();
    assert!(Arc::ptr_eq(r.orders.look.wanted.as_ref().unwrap(), again.orders.look.wanted.as_ref().unwrap()));
    let mut f = at(1100);
    f.shell.session = true;
    let r = h.frame(f).unwrap();
    assert_eq!(looks(&r), []);
    h.start(package("late", false, &[], "print(look.set('boots', {colour = 1}))")).unwrap();
    let lines = out(&h, "late");
    assert!(lines[0].starts_with("false") && lines[0].contains("network session"), "{}", lines[0]);
    h.start(package("solo", false, &[], "setTimer(function() print(look.set('boots', {colour = 2})) end, 100, 1)"))
        .unwrap();
    let r = h.frame(at(1200)).unwrap();
    assert_eq!(out(&h, "solo"), ["true\tnil"]);
    assert_eq!(looks(&r), [(7, Some(2))]);
    assert!(h.stop("solo", "test"));
    let r = h.frame(at(1300)).unwrap();
    assert_eq!(looks(&r), []);
}

fn done(request: u64, package: &str, w: u32, h: u32, v: u8) -> ReadDone {
    let rgba = Arc::from(vec![v; (w * h * 4) as usize]);
    ReadDone { request, package: package.into(), result: Ok(Pixels { width: w, height: h, rgba }) }
}

#[test]
fn a_read_is_ordered_and_answered_with_a_buffer() {
    let h = host();
    let src = "local function read(id) return image.fromTexture(id, function(px, w, h) \
                   if px then print('pixels', buffer.len(px), w, h, buffer.readu8(px, 0)) else print('none', w) end \
               end) end \
               print(read('ssx:sound/fe/click')) print(read('ssx:texture/fe/none')) \
               print(read('ssx:texture/fe/logo')) print(read('suits:texture/mask')) print(read('ssx:texture/fe/logo'))";
    h.start(package("suits", true, &[], src)).unwrap();
    let lines = out(&h, "suits");
    assert!(lines[0].starts_with("false") && lines[0].contains("not a texture id"), "{}", lines[0]);
    assert!(lines[1].starts_with("false") && lines[1].contains("no source provides it"), "{}", lines[1]);
    assert_eq!(lines[2..4], ["true\tnil", "true\tnil"]);
    assert!(lines[4].starts_with("false") && lines[4].contains("2 reads are under way"), "{}", lines[4]);
    let r = h.frame(at(16)).unwrap();
    let want = |request, texture: &str| ReadOrder { request, package: "suits".into(), texture: id(texture) };
    assert_eq!(wanted(&r).reads, [want(1, "ssx:texture/fe/logo"), want(2, "suits:texture/mask")]);
    let mut f = at(32);
    f.look.reads = vec![
        done(1, "other", 2, 2, 9),
        done(1, "suits", 2, 1, 7),
        ReadDone { request: 2, package: "suits".into(), result: Err("ssx:texture/x: no level within 2048".into()) },
    ];
    let r = h.frame(f).unwrap();
    assert_eq!(out(&h, "suits"), ["pixels\t8\t2\t1\t7", "none\tssx:texture/x: no level within 2048"]);
    assert_eq!(wanted(&r).reads, []);
}

#[test]
fn reads_keep_to_their_rates_and_the_packages_memory() {
    let h = host();
    let src = "local keep = {} \
               local function read() return image.fromTexture('ssx:texture/fe/logo', function(px, w) \
                   if px then table.insert(keep, px) print('pixels', buffer.len(px)) else print('none', w) end \
               end) end \
               print(read()) print(read()) \
               setTimer(function() print(read()) print(read()) end, 50, 1) \
               setTimer(function() print(read()) end, 80, 1) \
               setTimer(function() print(read()) print(read()) end, 1100, 1) \
               setTimer(function() print(read()) end, 1130, 1)";
    h.start(package("big", true, &[], src)).unwrap();
    assert_eq!(out(&h, "big"), ["true\tnil", "true\tnil"]);
    let small = |r| done(r, "big", 1, 1, 0);
    let big = |r| done(r, "big", 2048, 2048, 1);
    let mut f = at(16);
    f.look.reads = vec![small(1), small(2)];
    h.frame(f).unwrap();
    assert_eq!(out(&h, "big"), ["pixels\t4", "pixels\t4"]);
    let r = h.frame(at(60)).unwrap();
    assert_eq!(out(&h, "big"), ["true\tnil", "true\tnil"]);
    assert_eq!(wanted(&r).reads.len(), 2);
    let mut f = at(70);
    f.look.reads = vec![big(3), big(4)];
    h.frame(f).unwrap();
    assert_eq!(out(&h, "big"), ["pixels\t16777216", "pixels\t16777216"]);
    h.frame(at(90)).unwrap();
    let lines = out(&h, "big");
    assert!(lines[0].starts_with("false") && lines[0].contains("at most 4 reads a second"), "{}", lines[0]);
    h.frame(at(1110)).unwrap();
    assert_eq!(out(&h, "big"), ["true\tnil", "true\tnil"]);
    let mut f = at(1120);
    f.look.reads = vec![big(5), big(6)];
    h.frame(f).unwrap();
    let lines = out(&h, "big");
    assert_eq!(lines[0], "pixels\t16777216");
    assert!(lines[1].starts_with("none") && lines[1].contains("do not fit the package's memory"), "{}", lines[1]);
    h.frame(at(1140)).unwrap();
    assert_eq!(out(&h, "big"), ["true\tnil"]);
    assert!(h.running().contains(&"big".to_string()));
}

#[test]
fn the_declared_shader_files_are_read_at_the_start() {
    let dir = std::env::temp_dir().join(format!("ssx-look-pkg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |f: &str, text: &str| {
        let p = dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "resource.toml",
        "[resource]\nname = \"suits\"\nversion = \"1.0.0\"\napi = 2\n[scripts]\nclient = [\"client/*.luau\"]\n\
         [shaders]\nfiles = [\"shaders/*.wgsl\"]\n",
    );
    write(
        "client/main.luau",
        "print(look.set('jackets', {hook = 'shaders/suit.wgsl', colour = 1})) \
         print(look.set('jackets', {hook = 'stray/x.wgsl', colour = 1})) \
         print(look.set('jackets', {hook = 'shaders/huge.wgsl', colour = 1}))",
    );
    write("shaders/suit.wgsl", ssx_content::shader::CHARACTER_TEMPLATE);
    write("shaders/huge.wgsl", &" ".repeat(70 << 10));
    write("stray/x.wgsl", ssx_content::shader::CHARACTER_TEMPLATE);
    let src = ssx_content::PackageSource::open(&dir).expect("the package");
    let h = host();
    let pkg = PackageScripts::from_source(&src, Side::Client, h.limits()).expect("its scripts");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(pkg.shaders.keys().collect::<Vec<_>>(), ["shaders/huge.wgsl", "shaders/suit.wgsl"]);
    h.start(pkg).unwrap();
    let lines = out(&h, "suits");
    assert_eq!(lines[0], "true\tnil");
    assert!(lines[1].starts_with("false") && lines[1].contains("declares in [shaders]"), "{}", lines[1]);
    assert!(lines[2].starts_with("false") && lines[2].contains("over the shader cap of 65536 bytes"), "{}", lines[2]);
}

#[test]
fn the_look_hooks_are_listed_when_they_change() {
    let h = host();
    let hook = ssx_content::shader::CHARACTER_TEMPLATE;
    assert_eq!(h.look_hooks(0, 4), None, "nothing declared yet");
    let mut suits = package("suits", false, &[("shaders/b.wgsl", hook), ("shaders/a.wgsl", hook)], "");
    suits.shaders.insert("shaders/huge.wgsl".into(), Err("over the shader cap".into()));
    h.start(suits).unwrap();
    h.start(package("boards", false, &[("shaders/c.wgsl", hook)], "")).unwrap();
    h.start(package("plain", false, &[], "")).unwrap();
    let (n, listed) = h.look_hooks(0, 4).expect("two packages started with shader files");
    let names: Vec<_> = listed.iter().map(|d| format!("{}:{}", d.package, d.file)).collect();
    assert_eq!(names, ["boards:shaders/c.wgsl", "suits:shaders/a.wgsl", "suits:shaders/b.wgsl"]);
    assert!(listed.iter().all(|d| &*d.text == hook));
    assert_eq!(h.look_hooks(0, 2).map(|(_, l)| l.len()), Some(2), "at most the number asked");
    assert_eq!(h.look_hooks(n, 4), None, "nothing changed since");
    assert!(h.stop("plain", "test"));
    assert_eq!(h.look_hooks(n, 4), None, "a package without shader files stopped");
    assert!(h.stop("boards", "test"));
    let (m, listed) = h.look_hooks(n, 4).expect("a package with shader files stopped");
    assert!(m > n);
    assert_eq!(listed.iter().map(|d| d.file.as_str()).collect::<Vec<_>>(), ["shaders/a.wgsl", "shaders/b.wgsl"]);
}
