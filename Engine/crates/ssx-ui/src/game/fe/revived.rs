use super::screens::id;
use crate::game::nav::Nav;

// PORT(choice): a screen a package opens whose rows have no way out (the QuickTrack tracks list and the error list:
// 0x825CCC10 writes no `eventBack`, the error rows' actions `Quit` / `A_TrackResetToDropSelect` are in no data
// definition and no provider registers them, xrefs of 0x825F6178 and the static init only) carries `eventBack:
// A_AvaScreenBack`, an action of the port's provider `avascreenback` that `viewmodels/extensions.json` adds to the
// disc's `quicktrack` and `errorscreen` view models; it raises the back event the opener declared (its own, checked to
// leave the screen's flow), else the disc's `go_to_menu` (`FrontEndGlobe` takes it: the main menu). The level's error
// screen has no such fallback (no state on its chain takes `go_to_quit_stage`), so its opener must declare one. A
// package-opened screen is the port's feature: the console opens none of the three.
pub const SCREEN_BACK: &str = "A_AvaScreenBack";
pub const PROVIDER: &str = "avascreenback";

pub const DISC_EVENTS: [&str; 3] = ["go_to_quicktrack", "go_to_explore_awards", "go_to_error_screen"];

pub const MAX_MESSAGE_CHARS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    QuickTrack,
    Awards,
    FeError,
    BeError,
}

impl Flow {
    pub const ALL: [Flow; 4] = [Flow::QuickTrack, Flow::Awards, Flow::FeError, Flow::BeError];

    pub fn state(self) -> &'static str {
        match self {
            Flow::QuickTrack => "QuickTrackFlow",
            Flow::Awards => "ExploreAwards",
            Flow::FeError => "FEErrorScreen",
            Flow::BeError => "BEErrorScreen",
        }
    }

    pub fn of_state(name: &str) -> Option<Flow> {
        Flow::ALL.into_iter().find(|f| f.state() == name)
    }

    fn screen(self) -> Option<u32> {
        match self {
            Flow::QuickTrack => Some(id::QUICKTRACK),
            Flow::Awards => Some(id::EXPLORE_AWARDS),
            Flow::FeError | Flow::BeError => None,
        }
    }

    fn fallback(self) -> Option<&'static str> {
        match self {
            Flow::QuickTrack | Flow::FeError => Some("go_to_menu"),
            Flow::Awards | Flow::BeError => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub flow: Flow,
    pub package: String,
    pub back: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    pub network_session: bool,
    pub launching: bool,
    pub in_level: bool,
    pub idle: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub flow: Flow,
    pub event: String,
    pub back: Option<String>,
    pub message: Option<String>,
}

pub fn clean_message(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_MESSAGE_CHARS).collect()
}

pub fn plan(
    nav: &Nav,
    gate: Gate,
    package: &str,
    event: &str,
    back: Option<&str>,
    message: Option<&str>,
) -> Result<Plan, String> {
    if gate.network_session {
        return Err("a network session runs".into());
    }
    if gate.launching {
        return Err("the game is starting, or a level is loading or unloading".into());
    }
    if !gate.idle {
        return Err("the screens are changing".into());
    }
    let own = |e: &str| ssx_content::ui::flow::is_name(e) && ssx_content::ui::flow::owner(e) == Some(package);
    if !DISC_EVENTS.contains(&event) && !own(event) {
        return Err(format!("{event} is neither a disc screen's event nor one of the package's"));
    }
    let Some((_, targets)) = nav.taken(event) else {
        return Err(format!("no screen shown now takes {event}"));
    };
    let flow = match targets.as_slice() {
        [t] => Flow::of_state(t).ok_or_else(|| format!("{event} leads to {t}, not to a screen a package opens"))?,
        _ => return Err(format!("{event} leads to no single screen")),
    };
    match flow {
        Flow::QuickTrack | Flow::FeError if gate.in_level => return Err("a level runs".into()),
        Flow::BeError if !gate.in_level => return Err("no level runs".into()),
        Flow::Awards if !nav.is_active("ExploreResults") => {
            return Err("the awards open from the Explore results only".into());
        }
        _ => {}
    }
    let entry = nav.entry_leaf(flow.state()).ok_or("the screen's flow has no state")?;
    let back = match (flow, back) {
        (Flow::Awards, Some(_)) => return Err("the awards screen has its own way out (A)".into()),
        (_, Some(b)) if !own(b) => return Err(format!("the back event {b} is not one of the package's")),
        (_, Some(b)) if !nav.leads_out(entry, b, flow.state()) => {
            return Err(format!("the back event {b} does not leave {}", flow.state()));
        }
        (_, Some(b)) => Some(b.to_string()),
        (Flow::Awards, None) => None,
        (_, None) => match flow.fallback() {
            Some(f) if nav.leads_out(entry, f, flow.state()) => None,
            _ => return Err(format!("{} needs a back event: no event of the disc leaves it", flow.state())),
        },
    };
    let message = match (flow, message) {
        (Flow::FeError | Flow::BeError, m) => Some(clean_message(m.unwrap_or(""))),
        (_, Some(_)) => return Err("a message is for the error screens".into()),
        (_, None) => None,
    };
    Ok(Plan { flow, event: event.to_string(), back, message })
}

pub fn back_action(fe: &super::FrontEnd, flow: Flow) -> Option<&'static str> {
    fe.revived.iter().any(|o| o.flow == flow).then_some(SCREEN_BACK)
}

pub fn error_back_action(fe: &super::FrontEnd) -> Option<&'static str> {
    back_action(fe, if fe.in_drop { Flow::BeError } else { Flow::FeError })
}

impl crate::game::GameUi {
    fn revive_gate(&self) -> Gate {
        let Some(fe) = self.fe.as_ref() else { return Gate::default() };
        Gate {
            network_session: fe.network_session,
            launching: !matches!(
                fe.frame_state,
                super::frame_state::FrameState::FrontEnd | super::frame_state::FrameState::Level
            ) || fe.in_drop != fe.simulation
                || (fe.launch.is_some() && !fe.in_drop)
                || matches!(fe.screen, id::LOADING | id::RESTART_STAGE | id::QUIT_STAGE | id::CONTINUE_STAGE),
            in_level: fe.in_drop && fe.simulation,
            idle: self.nav.idle() && !self.views_loading(),
        }
    }

    pub fn open_screen(
        &mut self,
        package: &str,
        event: &str,
        back: Option<&str>,
        message: Option<&str>,
    ) -> Result<(), String> {
        if self.fe.is_none() {
            return Err("no front end".into());
        }
        let p = plan(&self.nav, self.revive_gate(), package, event, back, message)?;
        let flow = p.flow;
        self.fe_call(|fe, env| {
            fe.revived.retain(|o| o.flow != flow);
            fe.revived.push(Opened { flow, package: package.to_string(), back: p.back.clone() });
            if let Some(m) = &p.message {
                env.values.set_str(super::menus::errorscreen::LAST_ERROR_MESSAGE, m.clone());
            }
            if flow == Flow::QuickTrack {
                fe.menu_selection = 4;
            }
            fe.note(format!("{package} opens {} ({event})", flow.state()));
            match flow.screen() {
                Some(screen) => fe.go_to_screen_by(env, screen, &p.event),
                None => env.nav_events.push(p.event.clone()),
            }
        });
        Ok(())
    }

    pub(crate) fn screen_back(&mut self) {
        let Some(fe) = self.fe.as_ref() else { return };
        let Some(o) = fe.revived.iter().find(|o| self.nav.is_active(o.flow.state())).cloned() else { return };
        let top = o.flow.state();
        let leaf = self.nav.active_leaf_in(top).map(str::to_string).unwrap_or_default();
        let event = o
            .back
            .as_deref()
            .filter(|b| self.nav.leads_out(&leaf, b, top))
            .or_else(|| o.flow.fallback().filter(|f| self.nav.leads_out(&leaf, f, top)))
            .map(str::to_string);
        self.fe_call(|fe, env| match event {
            Some(e) => {
                fe.note(format!("{SCREEN_BACK}: {e} out of {top} ({})", o.package));
                env.nav_events.push(e);
            }
            None => fe.note(format!("{SCREEN_BACK}: no event leaves {top} now")),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHART: &str = r#"{"name":"root","states":[{"name":"main","states":[
        {"name":"FrontEndGlobe","initial":{"targets":["MainMenu"]},
         "transitions":[{"event":"go_to_menu","targets":["MainMenu"]},
                        {"event":"go_to_error_screen","targets":["FEErrorScreen"]}],
         "states":[
            {"name":"MainMenu","transitions":[{"event":"go_to_quicktrack","targets":["QuickTrackFlow"]},
                {"event":"shop:open","targets":["QuickTrackFlow"]},{"event":"other:open","targets":["QuickTrackFlow"]},
                {"event":"go_to_hud","targets":["Gameplay"]}]},
            {"name":"QuickTrackFlow","initial":{"targets":["QuickTrackTracks"]},"states":[
                {"name":"QuickTrackTracks","transitions":[
                    {"event":"go_to_quickboarder","targets":["QuickTrackBoarders"]},
                    {"event":"shop:back","targets":["MainMenu"]},
                    {"event":"shop:stay","targets":["QuickTrackBoarders"]}]},
                {"name":"QuickTrackBoarders","transitions":[{"event":"previous","targets":["QuickTrackTracks"]}]}]},
            {"name":"FEErrorScreen"}]},
        {"name":"Gameplay","initial":{"targets":["HUDUnloaded"]},
         "transitions":[{"event":"go_to_menu","targets":["FrontEndGlobe"]}],
         "states":[{"name":"HUDUnloaded","initial":{"targets":["ExploreResults"]},"states":[
            {"name":"ExploreResults","transitions":[{"event":"go_to_explore_awards","targets":["ExploreAwards"]},
                {"event":"go_to_error_screen","targets":["BEErrorScreen"]}]},
            {"name":"ExploreAwards","transitions":[{"event":"go_to_explore_results","targets":["ExploreResults"]}]},
            {"name":"BEErrorScreen","transitions":[{"event":"shop:error_back","targets":["ExploreResults"]}]}]}]}]}]}"#;

    fn nav() -> Nav {
        let mut n = Nav::from_json(&serde_json::from_str(CHART).unwrap()).unwrap();
        n.run();
        n
    }

    const FE: Gate = Gate { network_session: false, launching: false, in_level: false, idle: true };
    const LEVEL: Gate = Gate { in_level: true, ..FE };

    fn open(n: &Nav, g: Gate, event: &str, back: Option<&str>, message: Option<&str>) -> Result<Plan, String> {
        plan(n, g, "shop", event, back, message)
    }

    #[test]
    fn the_nav_tells_what_an_event_does() {
        let n = nav();
        assert_eq!(n.taken("go_to_quicktrack"), Some(("MainMenu", vec!["QuickTrackFlow"])));
        assert_eq!(n.taken("go_to_error_screen"), Some(("FrontEndGlobe", vec!["FEErrorScreen"])), "an ancestor's");
        assert_eq!(n.taken("go_to_explore_awards"), None);
        assert_eq!(n.entry_leaf("QuickTrackFlow"), Some("QuickTrackTracks"));
        assert_eq!(n.entry_leaf("FEErrorScreen"), Some("FEErrorScreen"));
        assert!(n.leads_out("QuickTrackTracks", "go_to_menu", "QuickTrackFlow"));
        assert!(n.leads_out("QuickTrackTracks", "shop:back", "QuickTrackFlow"));
        assert!(!n.leads_out("QuickTrackTracks", "shop:stay", "QuickTrackFlow"));
        assert!(!n.leads_out("QuickTrackTracks", "nothing", "QuickTrackFlow"));
        assert_eq!(n.active_leaf_in("FrontEndGlobe"), Some("MainMenu"));
        assert_eq!(n.active_leaf_in("QuickTrackFlow"), None);
    }

    #[test]
    fn the_front_end_opens_the_quicktrack_and_its_error_screen() {
        let n = nav();
        let qt = open(&n, FE, "go_to_quicktrack", None, None).unwrap();
        assert_eq!((qt.flow, qt.back, qt.message), (Flow::QuickTrack, None, None));
        assert_eq!(open(&n, FE, "shop:open", Some("shop:back"), None).unwrap().back.as_deref(), Some("shop:back"));
        assert!(open(&n, FE, "other:open", None, None).is_err());
        assert!(open(&n, FE, "go_to_quicktrack", Some("other:back"), None).is_err());
        assert!(
            open(&n, FE, "go_to_quicktrack", Some("go_to_menu"), None).is_err(),
            "the disc's: no back of a package"
        );
        assert!(open(&n, FE, "go_to_quicktrack", Some("shop:stay"), None).is_err());
        assert!(open(&n, FE, "go_to_quicktrack", None, Some("x")).is_err());
        assert!(open(&n, FE, "go_to_explore_awards", None, None).is_err());
        assert!(open(&n, FE, "go_to_hud", None, None).is_err(), "no screen a package opens");
        for g in
            [Gate { idle: false, ..FE }, Gate { launching: true, ..FE }, Gate { network_session: true, ..FE }, LEVEL]
        {
            assert!(open(&n, g, "go_to_quicktrack", None, None).is_err(), "{g:?}");
        }
        let long = format!("a\nb{}", "é".repeat(300));
        let e = open(&n, FE, "go_to_error_screen", None, Some(&long)).unwrap();
        assert_eq!(e.flow, Flow::FeError);
        let m = e.message.unwrap();
        assert!(m.starts_with("abé") && m.chars().count() == MAX_MESSAGE_CHARS, "control characters out, cut");
        assert_eq!(open(&n, FE, "go_to_error_screen", None, None).unwrap().message.as_deref(), Some(""));
    }

    #[test]
    fn the_level_opens_the_awards_and_its_error_screen() {
        let mut n = nav();
        n.raise("go_to_hud");
        n.run();
        assert!(n.is_active("ExploreResults"));
        assert_eq!(open(&n, LEVEL, "go_to_explore_awards", None, None).unwrap().flow, Flow::Awards);
        assert!(open(&n, LEVEL, "go_to_explore_awards", Some("shop:back"), None).is_err());
        assert!(open(&n, LEVEL, "go_to_error_screen", None, None).is_err(), "no way back");
        let e = open(&n, LEVEL, "go_to_error_screen", Some("shop:error_back"), Some("lost")).unwrap();
        assert_eq!(
            (e.flow, e.back.as_deref(), e.message.as_deref()),
            (Flow::BeError, Some("shop:error_back"), Some("lost"))
        );
        assert!(open(&n, FE, "go_to_error_screen", Some("shop:error_back"), None).is_err(), "no level runs");
        n.raise("go_to_explore_awards");
        n.run();
        assert!(open(&n, LEVEL, "go_to_explore_awards", None, None).is_err(), "not from the awards themselves");
    }
}
