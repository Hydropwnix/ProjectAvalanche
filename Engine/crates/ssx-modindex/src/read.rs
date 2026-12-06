use serde_json::Value;
use ssx_core::text::{self, Text};

pub use super::json::Error;
use super::json::{self, MAX_SAFE_INTEGER};
use crate::types::{
    Asset, Category, Changes, Channel, Checked, Contains, ExtraRef, Extras, GalleryImage, Index, Links, Media, Need,
    Online, Owner, Project, ProjectType, Repo, Requires, Version,
};

pub const MAX_INDEX_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_SIGNATURE_BYTES: u64 = 1024;

const MAX_PROJECTS: u64 = 10_000;
const MAX_VERSIONS: u64 = 500;
const MAX_AUTHORS: u64 = 1_024;
const MAX_GALLERY: u64 = 12;
const MAX_DESCRIPTION: usize = 4_096;

pub fn valid_package_name(s: &str) -> Result<(), &'static str> {
    json::check_package_name(s)
}

pub fn package_name(v: &Value, path: &str) -> Result<String, Error> {
    json::package_name(v, path)
}

fn media(v: &Value, path: &str) -> Result<Media, Error> {
    let o = json::object(v, path, &["file", "width", "height"], &[])?;
    let file = json::line(&o["file"], &format!("{path}.file"), 128, 1)?;
    let named = file.len() == 69
        && file.ends_with(".webp")
        && file.as_bytes()[..64].iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b));
    if !named {
        return json::fail(&format!("{path}.file"), "not a media name");
    }
    Ok(Media {
        file,
        width: json::int(&o["width"], &format!("{path}.width"), 16, 4_096)? as u32,
        height: json::int(&o["height"], &format!("{path}.height"), 16, 4_096)? as u32,
    })
}

fn version(v: &Value, path: &str, repo: &str) -> Result<Version, Error> {
    let keys = [
        "version",
        "channel",
        "api",
        "date",
        "asset",
        "contains",
        "online",
        "needs",
        "requires",
        "changes",
        "checked",
        "downloads",
    ];
    let o = json::object(v, path, &keys, &[])?;
    let ver = json::semver(&o["version"], &format!("{path}.version"))?;
    let ap = format!("{path}.asset");
    let a = json::object(&o["asset"], &ap, &["url", "size", "sha256"], &[])?;
    let url = json::https(&a["url"], &format!("{ap}.url"), Some(&["github.com"]))?;
    let whats = format!("https://github.com/{repo}/releases/download/");
    if !url.starts_with(&whats) {
        return json::fail(&format!("{ap}.url"), "not a release asset of the project's repository");
    }
    let sha256 = json::sha(&a["sha256"], &format!("{ap}.sha256"))?;
    let rp = format!("{path}.requires");
    let requires = json::array(&o["requires"], &rp, 1_024)?
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let at = format!("{rp}[{i}]");
            let ro = json::object(r, &at, &["name", "range"], &[])?;
            Ok(Requires {
                name: package_name(&ro["name"], &format!("{at}.name"))?,
                range: json::line(&ro["range"], &format!("{at}.range"), 128, 0)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let ch = json::object(&o["changes"], &format!("{path}.changes"), &["replaces", "adds", "patches"], &[])?;
    let ck = json::object(&o["checked"], &format!("{path}.checked"), &["with", "warnings"], &[])?;
    let changes = Changes {
        replaces: json::int(&ch["replaces"], &format!("{path}.changes.replaces"), 0, 16_384)? as u32,
        adds: json::int(&ch["adds"], &format!("{path}.changes.adds"), 0, 16_384)? as u32,
        patches: json::int(&ch["patches"], &format!("{path}.changes.patches"), 0, 16_384)? as u32,
    };
    let checked = Checked {
        with: json::semver(&ck["with"], &format!("{path}.checked.with"))?,
        warnings: json::int(&ck["warnings"], &format!("{path}.checked.warnings"), 0, 100_000)? as u32,
    };
    Ok(Version {
        version: ver,
        channel: json::one_of(&o["channel"], &format!("{path}.channel"), Channel::NAMES, Channel::from_name)?,
        api: json::int(&o["api"], &format!("{path}.api"), 1, 1_000)? as u32,
        date: json::date(&o["date"], &format!("{path}.date"))?,
        asset: Asset { url, size: json::int(&a["size"], &format!("{ap}.size"), 22, 2u64.pow(31))?, sha256 },
        contains: json::set_of(
            &o["contains"],
            &format!("{path}.contains"),
            Contains::NAMES,
            Contains::from_name,
            0,
            Contains::ALL.len(),
        )?,
        online: json::one_of(&o["online"], &format!("{path}.online"), Online::NAMES, Online::from_name)?,
        needs: json::set_of(&o["needs"], &format!("{path}.needs"), Need::NAMES, Need::from_name, 0, Need::ALL.len())?,
        requires,
        changes,
        checked,
        downloads: json::int(&o["downloads"], &format!("{path}.downloads"), 0, MAX_SAFE_INTEGER)?,
    })
}

fn repo_name_shape(s: &str) -> bool {
    let Some((owner, name)) = s.split_once('/') else { return false };
    let owner_ok =
        !owner.is_empty() && owner.len() <= 39 && owner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name_ok = !name.is_empty()
        && name.len() <= 100
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    owner_ok && name_ok
}

fn login_shape(s: &str) -> bool {
    !s.is_empty() && s.len() <= 39 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn branch_shape(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

fn spdx_shape(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
}

fn link(v: &Value, path: &str, hosts: Option<&[&str]>) -> Result<String, Error> {
    json::https(v, path, hosts)
}

fn project(v: &Value, path: &str) -> Result<Project, Error> {
    let keys = [
        "name",
        "type",
        "title",
        "summary",
        "description",
        "authors",
        "repo",
        "owner",
        "categories",
        "licence",
        "downloads",
        "published",
        "updated",
        "icon",
        "gallery",
        "links",
        "versions",
    ];
    let o = json::object(v, path, &keys, &[])?;
    let name = package_name(&o["name"], &format!("{path}.name"))?;
    let rp = format!("{path}.repo");
    let r = json::object(&o["repo"], &rp, &["id", "full_name", "default_branch"], &[])?;
    let full = json::line(&r["full_name"], &format!("{rp}.full_name"), 140, 1)?;
    if !repo_name_shape(&full) {
        return json::fail(&format!("{rp}.full_name"), "not owner/name");
    }
    let op = format!("{path}.owner");
    let ow = json::object(&o["owner"], &op, &["login", "id"], &[])?;
    let login = json::line(&ow["login"], &format!("{op}.login"), 39, 1)?;
    let owner_of_repo = full.split('/').next().unwrap_or_default();
    if !login_shape(&login) || !owner_of_repo.eq_ignore_ascii_case(&login) {
        return json::fail(&format!("{op}.login"), "not the repository's owner");
    }
    let branch = json::line(&r["default_branch"], &format!("{rp}.default_branch"), 255, 1)?;
    if !branch_shape(&branch) || branch.contains("..") {
        return json::fail(&format!("{rp}.default_branch"), "not a branch name");
    }
    let lp = format!("{path}.links");
    let lk = json::object(&o["links"], &lp, &[], &["issues", "discord", "donate", "wiki"])?;
    let mut links = Links::default();
    if let Some(v) = lk.get("issues") {
        links.issues = Some(link(v, &format!("{lp}.issues"), None)?);
    }
    if let Some(v) = lk.get("discord") {
        links.discord = Some(link(v, &format!("{lp}.discord"), Some(&["discord.gg", "discord.com"]))?);
    }
    if let Some(v) = lk.get("donate") {
        links.donate = Some(link(v, &format!("{lp}.donate"), None)?);
    }
    if let Some(v) = lk.get("wiki") {
        links.wiki = Some(link(v, &format!("{lp}.wiki"), None)?);
    }
    let licence = match &o["licence"] {
        Value::Null => None,
        v => {
            let s = json::line(v, &format!("{path}.licence"), 64, 1)?;
            if !spdx_shape(&s) {
                return json::fail(&format!("{path}.licence"), "not an SPDX id");
            }
            Some(s)
        }
    };
    let vp = format!("{path}.versions");
    let versions = json::array(&o["versions"], &vp, MAX_VERSIONS)?
        .iter()
        .enumerate()
        .map(|(i, x)| version(x, &format!("{vp}[{i}]"), &full))
        .collect::<Result<Vec<_>, Error>>()?;
    if versions.is_empty() {
        return json::fail(&vp, "no version");
    }
    if (1..versions.len()).any(|i| versions[i - 1].date < versions[i].date) {
        return json::fail(&vp, "not newest first");
    }
    if (1..versions.len()).any(|i| versions[..i].iter().any(|v| v.version == versions[i].version)) {
        return json::fail(&vp, "a version twice");
    }
    let gp = format!("{path}.gallery");
    let gallery = json::array(&o["gallery"], &gp, MAX_GALLERY)?
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let at = format!("{gp}[{i}]");
            let go = json::object(g, &at, &["image", "thumb", "caption"], &[])?;
            Ok(GalleryImage {
                image: media(&go["image"], &format!("{at}.image"))?,
                thumb: media(&go["thumb"], &format!("{at}.thumb"))?,
                caption: json::line(&go["caption"], &format!("{at}.caption"), 200, 0)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let ap = format!("{path}.authors");
    let authors = json::array(&o["authors"], &ap, MAX_AUTHORS)?
        .iter()
        .enumerate()
        .map(|(i, x)| json::line(x, &format!("{ap}[{i}]"), 256, 1))
        .collect::<Result<Vec<_>, Error>>()?;
    Ok(Project {
        name,
        kind: json::one_of(&o["type"], &format!("{path}.type"), ProjectType::NAMES, ProjectType::from_name)?,
        title: json::line(&o["title"], &format!("{path}.title"), 256, 1)?,
        summary: json::line(&o["summary"], &format!("{path}.summary"), 480, 1)?,
        description: json::text(&o["description"], &format!("{path}.description"), MAX_DESCRIPTION)?,
        authors,
        repo: Repo {
            id: json::int(&r["id"], &format!("{rp}.id"), 1, MAX_SAFE_INTEGER)?,
            full_name: full,
            default_branch: branch,
        },
        owner: Owner { login, id: json::int(&ow["id"], &format!("{op}.id"), 1, MAX_SAFE_INTEGER)? },
        categories: json::set_of(
            &o["categories"],
            &format!("{path}.categories"),
            Category::NAMES,
            Category::from_name,
            1,
            3,
        )?,
        licence,
        downloads: json::int(&o["downloads"], &format!("{path}.downloads"), 0, MAX_SAFE_INTEGER)?,
        published: json::date(&o["published"], &format!("{path}.published"))?,
        updated: json::date(&o["updated"], &format!("{path}.updated"))?,
        icon: match &o["icon"] {
            Value::Null => None,
            v => Some(media(v, &format!("{path}.icon"))?),
        },
        gallery,
        links,
        versions,
    })
}

fn extra(v: &Value, path: &str) -> Result<ExtraRef, Error> {
    let e = json::object(v, path, &["file", "sha256"], &[])?;
    let file = json::line(&e["file"], &format!("{path}.file"), 64, 1)?;
    let stem = file.strip_suffix(".json").unwrap_or_default();
    if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return json::fail(&format!("{path}.file"), "not a file name");
    }
    Ok(ExtraRef { file, sha256: json::sha(&e["sha256"], &format!("{path}.sha256"))? })
}

pub fn read_index(bytes: &[u8]) -> Result<Index, Error> {
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return json::fail("index", format!("larger than {MAX_INDEX_BYTES} bytes"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::at("index", "not UTF-8 text"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value =
        serde_json::from_str(text).map_err(|e| Error::at("index", format!("not JSON: {}", Text::new(e))))?;
    index_from_value(&value)
}

pub fn index_from_value(value: &Value) -> Result<Index, Error> {
    let o = json::object(value, "index", &["format", "generated", "checker", "projects", "extras"], &[])?;
    let format = json::int(&o["format"], "index.format", 0, MAX_SAFE_INTEGER)?;
    if format != 1 {
        return json::fail("index.format", "this site reads format 1 only");
    }
    let ex = json::object(&o["extras"], "index.extras", &["site", "refused"], &[])?;
    let projects = json::array(&o["projects"], "index.projects", MAX_PROJECTS)?
        .iter()
        .enumerate()
        .map(|(i, p)| project(p, &format!("index.projects[{i}]")))
        .collect::<Result<Vec<_>, Error>>()?;
    for (i, p) in projects.iter().enumerate() {
        if projects[..i].iter().any(|q| q.name == p.name) {
            return json::fail("index.projects", format!("{} twice", text::quoted(&p.name)));
        }
    }
    Ok(Index {
        generated: json::date(&o["generated"], "index.generated")?,
        checker: json::semver(&o["checker"], "index.checker")?,
        projects,
        extras: Extras {
            site: extra(&ex["site"], "index.extras.site")?,
            refused: extra(&ex["refused"], "index.extras.refused")?,
        },
    })
}
