use ssx_ridernet_proto::testkit::Scripted;
use ssx_ridernet_proto::util::{ClientConfig, FetchClientConfig};
use ssx_ui::game::fe::FrontEnd;
use ssx_ui::game::liveevents::LiveEvents;
use ssx_ui::game::loc::{Language, Localization};
use ssx_ui::game::signin::glue::{self, FrameHost, FrameParts};
use ssx_ui::game::values::UiValues;

use super::*;

const STORED: &str = "the client configuration stored";
const CLEARED: &str = "the client configuration cleared";

struct Game {
    rn: GameRiderNet,
    live: LiveEvents,
    fe: FrontEnd,
    values: UiValues,
    loc: Localization,
    log: Vec<String>,
}

impl FrameHost for Game {
    fn parts(&mut self) -> Option<FrameParts<'_>> {
        Some(FrameParts {
            live: &mut self.live,
            fe: &mut self.fe,
            ridernet: &mut self.rn,
            values: &mut self.values,
            loc: &mut self.loc,
        })
    }

    fn posts(&mut self) {}
}

fn answers(config: &ClientConfig, polls: u32) -> Box<Scripted> {
    let mut online = Scripted::new();
    online.answer::<FetchClientConfig>(config, polls).expect("a configuration");
    Box::new(online)
}

fn on() -> ClientConfig {
    ClientConfig { bigworld_enabled: Some(true), ..ClientConfig::default() }
}

impl Game {
    fn new(fake: &FakeIssuer, folder: &Path, online: Box<Scripted>) -> Self {
        let mut rn = GameRiderNet::start(setup(fake, folder, idle_browser()));
        assert_eq!(rn.entered(), frosty());
        rn.online.replace(online);
        let mut game = Self {
            rn,
            live: LiveEvents::default(),
            fe: FrontEnd::without_data(Default::default()),
            values: UiValues::new(),
            loc: Localization::empty(Language::English),
            log: Vec::new(),
        };
        game.check();
        game
    }

    fn check(&mut self) {
        self.fe.signin.reset_checks();
        self.fe.signin.start_boot_check(0, true);
        for _ in 0..4 {
            self.frame(1);
            if self.rn.link() == Link::Connecting {
                return;
            }
        }
        panic!("the check was not sent: {:?}", self.log);
    }

    fn frame(&mut self, updates: u32) {
        self.rn.frame();
        for _ in 0..updates {
            glue::game_frame(self, (1.0 / ssx_ui::game::FE_HZ) as f32);
        }
        self.log.extend(self.rn.take_notes());
    }

    fn bigworld(&self) -> bool {
        self.rn.client_config().and_then(|c| c.bigworld_enabled).unwrap_or(false)
    }

    fn noted(&self, what: &str) -> usize {
        self.log.iter().filter(|n| n.contains(what)).count()
    }
}

#[test]
fn an_answered_configuration_outlives_the_connection_s_state_notices_in_every_order() {
    const FRAMES: u32 = 4;
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("config-order");
    launcher_sign_in(&fake, &folder.0);
    let mut same_frame = 0;
    for polls in 0..FRAMES {
        for order in 0..3_u32.pow(FRAMES) {
            let updates: Vec<u32> = (0..FRAMES).map(|frame| order / 3_u32.pow(frame) % 3).collect();
            let case =
                format!("the answer at poll {}, the updates of the frames after the check {updates:?}", polls + 1);
            let mut game = Game::new(&fake, &folder.0, answers(&on(), polls));
            assert_eq!(game.fe.signin.status(), 0, "{case}: 1, 2 and 3 not posted yet");
            let mut stored = false;
            for (frame, &updates) in (0..FRAMES).zip(&updates) {
                let before = game.fe.signin.status();
                game.frame(updates);
                same_frame += u32::from(frame == polls && before == 0 && game.fe.signin.status() > 0);
                assert!(!stored || game.bigworld(), "{case}: lost in frame {frame}: {:?}", game.log);
                stored |= game.bigworld();
            }
            for _ in 0..4 {
                game.frame(1);
            }
            assert_eq!(game.fe.signin.status(), 4, "{case}: connected");
            assert!(game.bigworld() && game.live.bigworld_enabled, "{case}: {:?}", game.log);
            assert_eq!((game.noted(STORED), game.noted(CLEARED)), (1, 0), "{case}: {:?}", game.log);
        }
    }
    assert!(same_frame > 0, "no order delivered the answer and the notices in one frame");
}

#[test]
fn a_loss_clears_the_configuration_and_the_next_check_s_answer_stores_it_again() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("config-loss");
    launcher_sign_in(&fake, &folder.0);
    for frames_connected in 0..4 {
        let mut game = Game::new(&fake, &folder.0, answers(&on(), 0));
        game.frame(0);
        assert_eq!(game.rn.link(), Link::Connected, "answered");
        for _ in 0..frames_connected {
            game.frame(1);
        }
        let mut down = Scripted::new();
        down.set_state(ConnectionState::Unreachable);
        game.rn.online.replace(Box::new(down));
        for _ in 0..3 {
            game.frame(1);
        }
        assert_eq!((game.rn.link(), game.fe.signin.status()), (Link::Unreachable, 0));
        assert!(game.rn.client_config().is_none() && !game.live.bigworld_enabled, "{:?}", game.log);
        assert_eq!(game.noted("cleared: the online state is 0, below 4"), 1, "{:?}", game.log);
        game.rn.online.replace(answers(&on(), 0));
        for _ in 0..3 {
            game.frame(1);
        }
        assert!(game.rn.client_config().is_none());
        game.check();
        for _ in 0..5 {
            game.frame(1);
        }
        assert!(game.bigworld() && game.live.bigworld_enabled, "{:?}", game.log);
        assert_eq!((game.noted(STORED), game.noted(CLEARED)), (2, 1), "{:?}", game.log);
    }
}

#[test]
fn a_connected_check_asks_again_and_the_log_keeps_the_addresses_out() {
    let fake = FakeIssuer::start(Behaviour::default()).expect("the fake");
    let folder = Scratch::new("config-again");
    launcher_sign_in(&fake, &folder.0);
    let mut game = Game::new(&fake, &folder.0, answers(&on(), 0));
    for _ in 0..5 {
        game.frame(1);
    }
    assert!(game.bigworld());
    let address = "https://example.invalid/private-path";
    let second = ClientConfig { bigworld_enabled: Some(false), dime_config_url: Some(address.into()), ..on() };
    game.rn.online.replace(answers(&second, 2));
    game.check();
    assert!(game.rn.client_config().is_none(), "the game's defaults until the answer");
    assert_eq!(game.noted("cleared: a connect job asks for it again"), 1, "{:?}", game.log);
    for _ in 0..5 {
        game.frame(1);
    }
    assert_eq!(game.rn.client_config().and_then(|c| c.bigworld_enabled), Some(false), "{:?}", game.log);
    let line = game.log.iter().rfind(|n| n.contains(STORED)).expect("stored");
    assert!(line.contains("bigworld_enabled false") && line.contains("h2h_enabled -"), "{line}");
    assert!(line.contains("dime_config_url set") && line.contains("tuning_update_url -"), "{line}");
    assert!(!game.log.iter().any(|n| n.contains("private-path")), "{:?}", game.log);
}
