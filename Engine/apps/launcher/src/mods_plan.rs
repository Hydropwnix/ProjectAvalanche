use std::collections::BTreeMap;
use std::str::FromStr;

use ssx_content::version::{Op, Version, VersionReq};
use ssx_modindex::{Channel, Index, Project, Requires, Version as IndexVersion};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    versions: BTreeMap<String, Version>,
}

impl Installed {
    pub fn insert(&mut self, name: &str, version: Version) {
        self.versions.insert(name.to_string(), version);
    }

    pub fn version(&self, name: &str) -> Option<Version> {
        self.versions.get(name).copied()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub project: String,
    pub version: IndexVersion,
    pub replace: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub items: Vec<Item>,
}

impl Plan {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.version.asset.size).sum()
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Installed(Version),
    Index(&'a Project, &'a IndexVersion),
}

impl<'a> Target<'a> {
    fn requires(&self) -> &'a [Requires] {
        match self {
            Target::Installed(_) => &[],
            Target::Index(_, v) => &v.requires,
        }
    }

    fn label(&self) -> String {
        match self {
            Target::Installed(v) => v.to_string(),
            Target::Index(p, v) => format!("{} {}", p.name, v.version),
        }
    }
}

pub fn game_version(v: &IndexVersion) -> Result<Version, String> {
    Version::from_str(&v.version).map_err(|e| e.to_string())
}

fn game_range(r: &Requires) -> Result<VersionReq, String> {
    VersionReq::from_str(&r.range).map_err(|e| format!("{} requires {}: {e}", r.name, ssx_core::text::quoted(&r.range)))
}

fn ranges(reqs: &[(String, VersionReq)]) -> String {
    reqs.iter().map(|(from, r)| format!("{from} needs {r}")).collect::<Vec<_>>().join("; ")
}

fn choose<'a>(
    name: &str,
    reqs: &[(String, VersionReq)],
    index: &'a Index,
    installed: &Installed,
) -> Result<Target<'a>, String> {
    let quoted = ssx_core::text::quoted(name).to_string();
    if let Some(v) = installed.version(name)
        && reqs.iter().all(|(_, r)| r.matches(v))
    {
        return Ok(Target::Installed(v));
    }
    let Some(project) = index.project(name) else {
        let ranges = ranges(reqs);
        return Err(if installed.version(name).is_some() {
            format!("{quoted} is installed at a version {ranges} does not take, and the index does not list it")
        } else {
            format!("{quoted} ({ranges}) is neither installed nor listed in the index")
        });
    };
    let matches = |v: &IndexVersion| game_version(v).is_ok_and(|g| reqs.iter().all(|(_, r)| r.matches(g)));
    let candidates: Vec<&IndexVersion> = project.versions.iter().filter(|v| matches(v)).collect();
    let picked = candidates.iter().find(|v| v.channel == Channel::Release).or_else(|| candidates.first());
    match picked {
        Some(v) => Ok(Target::Index(project, v)),
        None if reqs.len() > 1 => Err(format!("conflicting ranges for {quoted}: {}", ranges(reqs))),
        None => {
            let ranges = ranges(reqs);
            Err(format!("{quoted}: {ranges}, and no version the index lists matches"))
        }
    }
}

pub fn resolve(
    index: &Index,
    project: &Project,
    chosen: &IndexVersion,
    installed: &Installed,
) -> Result<Plan, Vec<String>> {
    let pin = VersionReq { comparators: vec![(Op::Eq, game_version(chosen).map_err(|e| vec![e])?)] };
    let root_reqs = vec![("your choice".to_string(), pin)];
    let mut reqs: BTreeMap<String, Vec<(String, VersionReq)>> = BTreeMap::new();
    reqs.insert(project.name.clone(), root_reqs.clone());
    let mut targets: BTreeMap<String, Target<'_>> = BTreeMap::new();
    let mut problems: Vec<String> = Vec::new();
    let mut settled = false;
    for _round in 0..=64 {
        let mut next: BTreeMap<String, Vec<(String, VersionReq)>> = BTreeMap::new();
        next.insert(project.name.clone(), root_reqs.clone());
        targets.clear();
        problems.clear();
        for (name, ranges_here) in &reqs {
            let target = if *name == project.name {
                let g = match game_version(chosen) {
                    Ok(g) => g,
                    Err(e) => {
                        problems.push(e);
                        continue;
                    }
                };
                if !ranges_here.iter().all(|(_, r)| r.matches(g)) {
                    problems.push(format!(
                        "conflicting ranges for {}: {}",
                        ssx_core::text::quoted(name),
                        ranges(ranges_here)
                    ));
                    continue;
                }
                Target::Index(project, chosen)
            } else {
                match choose(name, ranges_here, index, installed) {
                    Ok(t) => t,
                    Err(e) => {
                        problems.push(e);
                        continue;
                    }
                }
            };
            targets.insert(name.clone(), target);
            for r in target.requires() {
                match game_range(r) {
                    Ok(req) => next.entry(r.name.clone()).or_default().push((target.label(), req)),
                    Err(e) => problems.push(e),
                }
            }
        }
        if next == reqs {
            settled = true;
            break;
        }
        reqs = next;
    }
    if !settled && problems.is_empty() {
        problems.push("the dependencies do not settle on one set of versions".into());
    }
    let mut order = Vec::new();
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut stack: Vec<&str> = Vec::new();
    for name in targets.keys() {
        if state.get(name.as_str()).copied().unwrap_or(0) == 0 {
            visit(name, &targets, &mut stack, &mut state, &mut order, &mut problems);
        }
    }
    if !problems.is_empty() {
        problems.sort();
        problems.dedup();
        return Err(problems);
    }
    let mut items = Vec::new();
    for name in order {
        if let Some(Target::Index(p, v)) = targets.get(name) {
            items.push(Item {
                project: p.name.clone(),
                version: (*v).clone(),
                replace: installed.version(&p.name).is_some(),
            });
        }
    }
    Ok(Plan { items })
}

fn visit<'a, 'b: 'a>(
    name: &'a str,
    targets: &'a BTreeMap<String, Target<'b>>,
    stack: &mut Vec<&'a str>,
    state: &mut BTreeMap<&'a str, u8>,
    order: &mut Vec<&'a str>,
    problems: &mut Vec<String>,
) {
    match state.get(name).copied().unwrap_or(0) {
        2 => return,
        1 => return,
        _ => {}
    }
    state.insert(name, 1);
    stack.push(name);
    if let Some(target) = targets.get(name) {
        for r in target.requires() {
            let Some((dep_name, _)) = targets.get_key_value(&r.name) else { continue };
            let dep = dep_name.as_str();
            match state.get(dep).copied().unwrap_or(0) {
                0 => visit(dep, targets, stack, state, order, problems),
                1 => {
                    let from = stack.iter().position(|n| *n == dep).unwrap_or(0);
                    let cycle = stack[from..].iter().copied().chain([dep]).collect::<Vec<_>>().join(" -> ");
                    problems.push(format!("the packages require each other in a cycle: {cycle}"));
                }
                _ => {}
            }
        }
    }
    stack.pop();
    state.insert(name, 2);
    order.push(name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_modindex::{Asset, Changes, Checked, Links, Media, Online, Owner, ProjectType, Repo};

    fn version(name: &str, v: &str, channel: Channel, requires: &[(&str, &str)]) -> IndexVersion {
        IndexVersion {
            version: v.to_string(),
            channel,
            api: 1,
            date: "2026-12-01T00:00:00Z".to_string(),
            asset: Asset {
                url: format!("https://github.com/someone/{name}/releases/download/v{v}/{name}-{v}.zip"),
                size: 100,
                sha256: [7; 32],
            },
            contains: Vec::new(),
            online: Online::Looks,
            needs: Vec::new(),
            requires: requires.iter().map(|(n, r)| Requires { name: n.to_string(), range: r.to_string() }).collect(),
            changes: Changes { replaces: 0, adds: 0, patches: 0 },
            checked: Checked { with: "0.4.0".to_string(), warnings: 0 },
            downloads: 1,
        }
    }

    fn project(name: &str, versions: Vec<IndexVersion>) -> Project {
        Project {
            name: name.to_string(),
            kind: ProjectType::Mod,
            title: name.to_string(),
            summary: "s".to_string(),
            description: String::new(),
            authors: vec!["a".to_string()],
            repo: Repo { id: 1, full_name: format!("someone/{name}"), default_branch: "main".to_string() },
            owner: Owner { login: "someone".to_string(), id: 2 },
            categories: Vec::new(),
            licence: None,
            downloads: 1,
            published: "2026-12-01T00:00:00Z".to_string(),
            updated: "2026-12-01T00:00:00Z".to_string(),
            icon: None::<Media>,
            gallery: Vec::new(),
            links: Links::default(),
            versions,
        }
    }

    fn index(projects: Vec<Project>) -> Index {
        Index {
            generated: "2026-12-01T00:00:00Z".to_string(),
            checker: "0.4.0".to_string(),
            projects,
            extras: ssx_modindex::Extras {
                site: ssx_modindex::ExtraRef { file: "site-a.json".into(), sha256: [0; 32] },
                refused: ssx_modindex::ExtraRef { file: "refused-a.json".into(), sha256: [0; 32] },
            },
        }
    }

    fn names(plan: &Plan) -> Vec<String> {
        plan.items.iter().map(|i| i.project.clone()).collect()
    }

    fn plan(index: &Index, name: &str, installed: &Installed) -> Result<Plan, Vec<String>> {
        let p = index.project(name).expect("listed");
        resolve(index, p, &p.versions[0], installed).map_err(|mut e| {
            e.sort();
            e
        })
    }

    #[test]
    fn a_set_is_installed_dependencies_first() {
        let index = index(vec![
            project("a", vec![version("a", "1.0.0", Channel::Release, &[("b", ">= 1.0")])]),
            project("b", vec![version("b", "1.1.0", Channel::Release, &[("c", "*")])]),
            project("c", vec![version("c", "2.0.0", Channel::Release, &[])]),
        ]);
        let p = plan(&index, "a", &Installed::default()).expect("resolved");
        assert_eq!(names(&p), ["c", "b", "a"]);
        assert_eq!(p.bytes(), 300);
        assert!(p.items.iter().all(|i| !i.replace));
    }

    #[test]
    fn an_installed_package_that_matches_is_not_downloaded() {
        let index = index(vec![
            project("a", vec![version("a", "1.0.0", Channel::Release, &[("b", ">= 1.0")])]),
            project("b", vec![version("b", "1.1.0", Channel::Release, &[])]),
        ]);
        let mut installed = Installed::default();
        installed.insert("b", Version::new(1, 1, 0));
        assert_eq!(names(&plan(&index, "a", &installed).unwrap()), ["a"]);
        let mut installed = Installed::default();
        installed.insert("b", Version::new(0, 9, 0));
        let p = plan(&index, "a", &installed).unwrap();
        assert_eq!(names(&p), ["b", "a"]);
        assert!(p.items.iter().find(|i| i.project == "b").unwrap().replace);
    }

    #[test]
    fn missing_names_cycles_and_conflicts_are_named() {
        let index = index(vec![
            project("a", vec![version("a", "1.0.0", Channel::Release, &[("gone", "*")])]),
            project("b", vec![version("b", "1.0.0", Channel::Release, &[("c", ">= 2")])]),
            project("c", vec![version("c", "2.0.0", Channel::Release, &[("b", "*")])]),
            project("d", vec![version("d", "1.0.0", Channel::Release, &[("e", ">= 2")])]),
            project("e", vec![version("e", "1.0.0", Channel::Release, &[])]),
            project("f", vec![version("f", "1.0.0", Channel::Release, &[("g", ">= 1, < 2"), ("h", ">= 1")])]),
            project("g", vec![version("g", "1.0.0", Channel::Release, &[("i", ">= 2")])]),
            project("h", vec![version("h", "1.0.0", Channel::Release, &[("i", "< 2")])]),
            project(
                "i",
                vec![version("i", "1.0.0", Channel::Release, &[]), version("i", "2.0.0", Channel::Release, &[])],
            ),
        ]);
        let e = plan(&index, "a", &Installed::default()).unwrap_err();
        assert!(e.iter().any(|m| m.contains("gone") && m.contains("neither installed")), "{e:?}");
        let e = plan(&index, "b", &Installed::default()).unwrap_err();
        assert!(e.iter().any(|m| m.contains("cycle") && m.contains("b")), "{e:?}");
        let e = plan(&index, "d", &Installed::default()).unwrap_err();
        assert!(e.iter().any(|m| m.contains("e") && m.contains("no version")), "{e:?}");
        let e = plan(&index, "f", &Installed::default()).unwrap_err();
        assert!(e.iter().any(|m| m.contains("conflicting ranges") && m.contains("i")), "{e:?}");
    }

    #[test]
    fn a_release_is_taken_before_a_beta_of_the_same_range() {
        let index = index(vec![project(
            "a",
            vec![version("a", "2.0.0", Channel::Beta, &[]), version("a", "1.0.0", Channel::Release, &[])],
        )]);
        let p = &index.project("a").unwrap();
        let plan = resolve(&index, p, &p.versions[1], &Installed::default()).unwrap();
        assert_eq!(plan.items[0].version.version, "1.0.0");
        let plan = resolve(&index, p, &p.versions[0], &Installed::default()).unwrap();
        assert_eq!(plan.items[0].version.version, "2.0.0");
    }
}
