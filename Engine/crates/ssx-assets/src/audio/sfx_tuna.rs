use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};

use crate::sfx_aems::Aems;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Function,
    Event,
    Global,
}

#[derive(Clone, Debug)]
pub struct Route {
    pub kind: CallKind,
    pub target: Option<u32>,
    pub name: String,
    pub map: Vec<i32>,
    pub constants: Vec<i32>,
    pub delay: i32,
    pub project: Project,
}

#[derive(Clone, Debug)]
pub struct Delayed {
    pub left_ms: i64,
    pub route: Route,
    pub params: Vec<i32>,
    pub origin: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Project {
    AntTags,
    Collisions,
    FrontEnd,
    Hud,
    Awesome,
    Trick,
}

impl Project {
    pub const ALL: [Project; 6] =
        [Project::AntTags, Project::Collisions, Project::FrontEnd, Project::Hud, Project::Awesome, Project::Trick];

    pub const FRONT_END: [Project; 2] = [Project::AntTags, Project::FrontEnd];

    pub const LEVEL: [Project; 5] =
        [Project::AntTags, Project::Collisions, Project::Hud, Project::Awesome, Project::Trick];

    pub fn mixmap(self) -> &'static str {
        match self {
            Project::AntTags => "anttagsfx_tuna_mixmap.xml",
            Project::Collisions => "collisionssfx_tuna_mixmap.xml",
            Project::FrontEnd => "fesfx_tuna_mixmap.xml",
            Project::Hud => "hudsfx_tuna_mixmap.xml",
            Project::Awesome => "awesomesfx_tuna_mixmap.xml",
            Project::Trick => "tricksfx_tuna_mixmap.xml",
        }
    }
}

#[derive(Default)]
pub struct Tuna {
    pub routes: HashMap<u32, Vec<Route>>,
    projects: Vec<(Project, HashMap<u32, Vec<Route>>)>,
    loaded: Vec<Project>,
    delayed: Vec<Delayed>,
    clock_ms: i64,
}

impl Tuna {
    pub fn load(big_root: &Path, aems: &Aems) -> Result<Self> {
        let mut t = Tuna::default();
        for p in crate::music::find_files(big_root, "data/xenon/audio/tuna", "xml") {
            let file = p.file_name().map(|f| f.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            let Some(project) = Project::ALL.into_iter().find(|j| j.mixmap() == file) else { continue };
            let text = std::fs::read_to_string(&p)?;
            let root = ssx_formats::xml::parse(text.trim_start_matches('\u{feff}'))
                .with_context(|| format!("parsing {}", p.display()))?;
            let mut routes = HashMap::new();
            add(&mut routes, &root, aems, project);
            t.projects.push((project, routes));
        }
        t.set_loaded(&Project::ALL);
        Ok(t)
    }

    pub fn set_loaded(&mut self, loaded: &[Project]) {
        self.loaded = loaded.to_vec();
        self.delayed.retain(|d| loaded.contains(&d.route.project));
        self.routes.clear();
        for (project, routes) in &self.projects {
            if !loaded.contains(project) {
                continue;
            }
            for (&input, r) in routes {
                self.routes.entry(input).or_default().extend(r.iter().cloned());
            }
        }
    }

    pub fn loaded(&self) -> &[Project] {
        &self.loaded
    }

    pub fn queue(&mut self, route: Route, params: Vec<i32>, origin: u32) {
        self.delayed.push(Delayed { left_ms: i64::from(route.delay), route, params, origin });
    }

    pub fn due(&mut self, now_ms: i64) -> Vec<Delayed> {
        let elapsed = now_ms - self.clock_ms;
        self.clock_ms = now_ms;
        let mut due = Vec::new();
        let mut k = 0;
        while k < self.delayed.len() {
            self.delayed[k].left_ms -= elapsed;
            if self.delayed[k].left_ms < 1 {
                due.push(self.delayed.remove(k));
            } else {
                k += 1;
            }
        }
        due
    }
}

fn add(routes: &mut HashMap<u32, Vec<Route>>, root: &ssx_formats::xml::Element, aems: &Aems, project: Project) {
    let num = |e: &ssx_formats::xml::Element, a: &str| e.attr(a).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    for module in root.children_named("Module") {
        for table in module.children_named("TunaMixTable") {
            let mut defs = HashMap::new();
            for d in table.children_named("OutputClassDef") {
                let kind = match d.attr("csisObjectType") {
                    Some("class") => CallKind::Function,
                    Some("function") => CallKind::Event,
                    _ => CallKind::Global,
                };
                let id = (num(d, "systemCrc") as u32) << 16 | num(d, "interfaceCrc") as u32 & 0xFFFF;
                let map: Vec<i32> = d
                    .attr("parameterMap")
                    .unwrap_or("")
                    .split(',')
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.trim().parse().unwrap_or(-1))
                    .collect();
                let name = d.attr("className").unwrap_or("").to_string();
                defs.insert(name, (id, kind, map, num(d, "numParameters").max(0) as usize));
            }
            for ev in table.children_named("InputEvent") {
                let name = ev.attr("name").unwrap_or("");
                let Some(input) = aems.resolve(num(ev, "interfaceCrc") as u32 & 0xFFFF, name) else { continue };
                for oc in ev.children_named("OutputClass") {
                    let class = oc.attr("className").unwrap_or("");
                    let Some((id, kind, map, n)) = defs.get(class) else { continue };
                    let mut constants = vec![0; (*n).max(map.len())];
                    for prm in oc.children_named("parameter") {
                        let k = num(prm, "order") as usize;
                        if (1..=constants.len()).contains(&k) {
                            constants[k - 1] = num(prm, "value") as i32;
                        }
                    }
                    let route = Route {
                        kind: *kind,
                        target: aems.resolve(*id, class),
                        name: class.to_string(),
                        map: map.clone(),
                        constants,
                        delay: num(oc, "signalDelay") as i32,
                        project,
                    };
                    routes.entry(input).or_default().push(route);
                }
            }
        }
    }
}

impl Route {
    pub fn params(&self, input: &[i32]) -> Vec<i32> {
        let mut p = self.constants.clone();
        for (i, &m) in self.map.iter().enumerate() {
            if m >= 0
                && let (Some(v), Some(slot)) = (input.get(m as usize), p.get_mut(i))
            {
                *slot = *v;
            }
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(name: &str) -> Route {
        Route {
            kind: CallKind::Function,
            target: Some(1),
            name: name.to_string(),
            map: vec![0],
            constants: vec![0],
            delay: 0,
            project: Project::FrontEnd,
        }
    }

    fn tuna() -> Tuna {
        let mut t = Tuna::default();
        t.projects.push((Project::FrontEnd, HashMap::from([(7, vec![route("FE_SFX")])])));
        t.projects.push((Project::Hud, HashMap::from([(8, vec![route("HUD_One_Shots")])])));
        t.set_loaded(&Project::ALL);
        t
    }

    #[test]
    fn a_level_takes_no_front_end_routes() {
        let mut t = tuna();
        assert_eq!(t.routes.len(), 2);
        t.set_loaded(&Project::LEVEL);
        assert!(!t.routes.contains_key(&7));
        assert_eq!(t.routes[&8][0].name, "HUD_One_Shots");
        assert_eq!(t.loaded(), &Project::LEVEL);
    }

    #[test]
    fn the_front_end_takes_no_hud_routes() {
        let mut t = tuna();
        t.set_loaded(&Project::FRONT_END);
        assert_eq!(t.routes[&7][0].name, "FE_SFX");
        assert!(!t.routes.contains_key(&8));
    }

    #[test]
    fn a_delayed_route_waits_its_delay_on_the_update_clock() {
        let mut t = tuna();
        t.due(1000);
        for (delay, n) in [(150, 19), (600, 46)] {
            let mut r = route("FE_SFX");
            r.delay = delay;
            t.queue(r, vec![n], 7);
        }
        let mut fired = Vec::new();
        for now in (1017..=1700).step_by(17) {
            for d in t.due(now) {
                fired.push((now, d.params[0]));
            }
        }
        assert_eq!(fired, [(1153, 19), (1612, 46)]);
        let mut r = route("FE_SFX");
        r.delay = 300;
        t.queue(r, vec![47], 7);
        t.set_loaded(&Project::LEVEL);
        assert!(t.due(5000).is_empty());
    }

    #[test]
    fn every_project_names_its_own_mix_map() {
        let files: std::collections::HashSet<_> = Project::ALL.iter().map(|p| p.mixmap()).collect();
        assert_eq!(files.len(), 6);
        assert!(files.iter().all(|f| f.ends_with("_tuna_mixmap.xml")));
    }
}
