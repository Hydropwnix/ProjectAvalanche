use std::collections::BTreeMap;

use ssx_modindex::Media;

use super::*;

struct MapHttp(BTreeMap<String, Vec<u8>>);

impl Http for MapHttp {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        let bytes = self.0.get(url).ok_or_else(|| format!("{url}: no answer"))?;
        if bytes.len() as u64 > max {
            return Err(format!("{url}: larger than {max} bytes"));
        }
        Ok(bytes.clone())
    }
}

fn index_json(size: u64, sha: &str, site_sha: &str) -> String {
    format!(
        r#"{{"format":1,"generated":"2026-12-01T12:00:00Z","checker":"0.4.0","projects":[{{
        "name":"neon-board","type":"mod","title":"Neon board","summary":"A board.","description":"",
        "authors":["Your Name"],"repo":{{"id":1234,"full_name":"someone/neon-board","default_branch":"main"}},
        "owner":{{"login":"someone","id":42}},"categories":["cosmetic"],"licence":"MIT","downloads":3,
        "published":"2026-11-30T18:02:11Z","updated":"2026-12-01T09:40:00Z","icon":null,"gallery":[],
        "links":{{}},"versions":[{{"version":"1.2.0","channel":"release","api":1,"date":"2026-12-01T09:40:00Z",
        "asset":{{"url":"https://github.com/someone/neon-board/releases/download/v1.2.0/neon-board-1.2.0.zip",
        "size":{size},"sha256":"{sha}"}},"contains":["boards"],"online":"looks","needs":[],"requires":[],
        "changes":{{"replaces":1,"adds":0,"patches":0}},"checked":{{"with":"0.4.0","warnings":0}},"downloads":3}}]}}],
        "extras":{{"site":{{"file":"site-a.json","sha256":"{site_sha}"}},"refused":{{"file":"refused-a.json","sha256":"{sha}"}}}}}}"#
    )
}

fn signed(bytes: &[u8]) -> (ed25519_dalek::SigningKey, String) {
    use base64::Engine as _;
    use ed25519_dalek::Signer;
    let key = ed25519_dalek::SigningKey::from_bytes(&[3u8; 32]);
    let sig = base64::engine::general_purpose::STANDARD.encode(key.sign(bytes).to_bytes());
    (key, sig)
}

fn addresses(key: [u8; 32]) -> Addresses {
    Addresses {
        index: "https://example.invalid/index.json".into(),
        signature: "https://example.invalid/index.json.sig".into(),
        media: "https://example.invalid/media/".into(),
        key,
    }
}

#[test]
fn a_signed_index_is_read_and_every_tampering_is_refused() {
    let site = r##"{"format":1,"projects":{"neon-board":{"readme":"# Hi","notes":{}}}}"##;
    let site_sha = hex(&sha2::Sha256::digest(site.as_bytes()));
    let text = index_json(1828, &"ab".repeat(32), &site_sha);
    let (key, sig) = signed(text.as_bytes());
    let a = addresses(key.verifying_key().to_bytes());
    let mut answers = BTreeMap::new();
    answers.insert(a.index.clone(), text.clone().into_bytes());
    answers.insert(a.signature.clone(), sig.clone().into_bytes());
    answers.insert("https://example.invalid/site-a.json".to_string(), site.as_bytes().to_vec());
    let http = MapHttp(answers.clone());
    let loaded = load_with(&http, &a).expect("the signed index");
    assert_eq!(loaded.index.projects[0].name, "neon-board");
    assert_eq!(loaded.addresses, a);
    assert_eq!(loaded.site.as_ref().and_then(|s| s.get("neon-board")).and_then(|p| p.readme.as_deref()), Some("# Hi"));
    assert_eq!(loaded.site_note, None);
    let mut changed = answers.clone();
    changed.insert("https://example.invalid/site-a.json".to_string(), b"{}".to_vec());
    let loaded = load_with(&MapHttp(changed), &a).expect("the index without its site");
    assert!(loaded.site.is_none());
    assert!(loaded.site_note.is_some_and(|n| n.contains("not the file the signed index names")));
    let other = addresses(ed25519_dalek::SigningKey::from_bytes(&[9u8; 32]).verifying_key().to_bytes());
    assert!(load_with(&http, &other).is_err_and(|e| e.contains("does not verify")));
    let mut changed = answers.clone();
    let mut bytes = text.clone().into_bytes();
    bytes[10] ^= 1;
    changed.insert(a.index.clone(), bytes);
    assert!(load_with(&MapHttp(changed), &a).is_err());
    let mut changed = answers.clone();
    let mut sig_bytes = base64_decode(&sig);
    sig_bytes[3] ^= 1;
    changed.insert(a.signature.clone(), base64_encode(&sig_bytes).into_bytes());
    assert!(load_with(&MapHttp(changed), &a).is_err());
    let mut changed = answers.clone();
    changed.insert(a.signature.clone(), b"not base64 !".to_vec());
    assert!(load_with(&MapHttp(changed), &a).is_err_and(|e| e.contains("not base64")));
    let mut changed = answers.clone();
    changed.insert(a.signature.clone(), base64_encode(&[0u8; 63]).into_bytes());
    assert!(load_with(&MapHttp(changed), &a).is_err_and(|e| e.contains("63 bytes")));
    let mut changed = answers;
    changed.remove(&a.index);
    assert!(load_with(&MapHttp(changed), &a).is_err_and(|e| e.contains("no answer")));
    assert!(http.get(&a.index, 4).is_err());
}

fn base64_decode(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text.trim()).expect("base64")
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn webp(w: u32, h: u32) -> Vec<u8> {
    use image::ImageEncoder as _;
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 0x40, 0x80, 0xff]).collect();
    let mut out = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut out)
        .write_image(&rgba, w, h, image::ExtendedColorType::Rgba8)
        .expect("encoded");
    out
}

#[test]
fn a_picture_must_be_the_file_the_index_names_and_at_most_its_size() {
    let bytes = webp(32, 24);
    let file = format!("{}.webp", hex(&sha2::Sha256::digest(&bytes)));
    let media = Media { file: file.clone(), width: 64, height: 48 };
    let a = addresses([1; 32]);
    let mut answers = BTreeMap::new();
    answers.insert(a.media_url(&file), bytes);
    let http = MapHttp(answers);
    let picture = fetch_media(&http, &a, &media).expect("the picture");
    assert_eq!((picture.width, picture.height, picture.rgba.len()), (32, 24, 32 * 24 * 4));
    let wrong = Media { file: format!("{}.webp", "0".repeat(64)), ..media.clone() };
    let mut answers = BTreeMap::new();
    answers.insert(a.media_url(&wrong.file), webp(32, 24));
    assert!(fetch_media(&MapHttp(answers), &a, &wrong).is_err_and(|e| e.contains("not the file")));
    let small = Media { width: 16, height: 16, ..media.clone() };
    assert!(fetch_media(&http, &a, &small).is_err_and(|e| e.contains("at most 16 x 16")));
    let junk = b"RIFF....WEBP not really".to_vec();
    let junk_file = format!("{}.webp", hex(&sha2::Sha256::digest(&junk)));
    let mut answers = BTreeMap::new();
    answers.insert(a.media_url(&junk_file), junk.clone());
    let http = MapHttp(answers);
    let m = Media { file: junk_file, width: 64, height: 48 };
    assert!(fetch_media(&http, &a, &m).is_err_and(|e| e.contains("not a WebP")));
    let huge = Media { width: 4096, height: 4096, file: format!("{}.webp", "f".repeat(64)) };
    let mut answers = BTreeMap::new();
    answers.insert(a.media_url(&huge.file), vec![0u8; (MAX_MEDIA_BYTES + 1) as usize]);
    assert!(fetch_media(&MapHttp(answers), &a, &huge).is_err_and(|e| e.contains("larger than")));
}

#[cfg(not(ssx_mods_test_registry))]
#[test]
fn the_release_build_reads_no_registry_variable() {
    let asked = std::cell::RefCell::new(Vec::new());
    let a = addresses_from(|name| {
        asked.borrow_mut().push(name.to_string());
        Some("http://127.0.0.1:65535/".to_string())
    })
    .expect("the release addresses");
    assert!(asked.borrow().is_empty(), "no variable was read: {:?}", asked.borrow());
    assert_eq!(a.index, ssx_core::MODS_INDEX_URL);
    assert_eq!(a.signature, ssx_core::MODS_INDEX_SIGNATURE_URL);
    assert_eq!(a.media, ssx_core::MODS_MEDIA_BASE);
    assert_eq!(a.key, ssx_core::MODS_INDEX_PUBLIC_KEY);
}

#[cfg(ssx_mods_test_registry)]
#[test]
fn the_test_registry_is_read_with_its_feature() {
    let key = base64_encode(&[5u8; 32]);
    let vars = |name: &str| match name {
        "SSX_MODS_TEST_REGISTRY" => Some("http://127.0.0.1:8765/".to_string()),
        "SSX_MODS_TEST_KEY" => Some(key.clone()),
        _ => None,
    };
    let a = addresses_from(vars).expect("the test registry");
    assert_eq!(a.index, "http://127.0.0.1:8765/index.json");
    assert_eq!(a.signature, "http://127.0.0.1:8765/index.json.sig");
    assert_eq!(a.media, "http://127.0.0.1:8765/media/");
    assert_eq!(a.key, [5u8; 32]);
    let only_key = addresses_from(|n| (n == "SSX_MODS_TEST_KEY").then(|| key.clone())).expect("the release addresses");
    assert_eq!(only_key.index, ssx_core::MODS_INDEX_URL);
    assert_eq!(
        test_registry_base(&|_| Some("http://127.0.0.1:8765/".to_string())),
        Some(Ok("http://127.0.0.1:8765/".to_string()))
    );
    assert!(matches!(test_registry_base(&|_| Some("https://example.com/".to_string())), Some(Err(_))));
    assert_eq!(test_registry_base(&|_: &str| None), None);
    for base in [
        "https://example.com/",
        "http://10.0.0.1:80/",
        "http://127.0.0.1:0/",
        "http://127.0.0.1/",
        "http://127.0.0.1:080/",
        "http://127.0.0.1:8765",
    ] {
        assert!(test_addresses_of(base, &key).is_err(), "{base}");
    }
    assert!(test_addresses_of("http://[::1]:9/", &base64_encode(&[1u8; 8])).is_err());
    assert!(test_addresses_of("http://127.0.0.1:9/", "not base64").is_err());
}
