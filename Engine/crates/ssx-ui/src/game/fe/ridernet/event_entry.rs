use ssx_ridernet_proto::event_links::LinkCode;
use ssx_ridernet_proto::liveevents::{EventId, Network};

pub mod front;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    Link(LinkCode),
    Event(EventId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Menu,
    Run,
    Server,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Connected,
    Connecting,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Over,
    Friends(Network),
    Offline,
    Failed,
}

impl Refused {
    pub fn text(self) -> &'static str {
        match self {
            Refused::Over => "TXT_AVA_JOIN_OVER",
            Refused::Friends(Network::FriendsOfFriends) => "TXT_AVA_JOIN_FRIENDS_OF_FRIENDS",
            Refused::Friends(Network::Everyone) => "TXT_AVA_JOIN_CONNECTED",
            Refused::Friends(Network::Friends | Network::Public) => "TXT_AVA_JOIN_FRIENDS",
            Refused::Offline => "TXT_AVA_JOIN_OFFLINE",
            Refused::Failed => "TXT_AVA_JOIN_FAILED",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Open(LinkCode),
    Ask(Place, EventId),
    Leave(Place),
    Go(EventId),
    Say(Refused),
}

// PORT(choice): the entry waits up to 20 s for RiderNet once the player is where he could join (a start from a link
// signs in behind the menu), and up to 60 s for a run or a server to be left (its loading screen and the level's
// teardown take a few seconds; the session's own limit for that way is 30 s). The console joined events only from its
// own screens.
pub const SERVICE_WAIT_S: f32 = 20.0;
pub const LEAVE_WAIT_S: f32 = 60.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    Wanted(Wanted),
    Opening,
    Found(EventId),
    Asking(Place, EventId),
    Leaving(EventId),
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    stage: Stage,
    waited: f32,
}

impl Entry {
    pub fn want(&mut self, wanted: Wanted) -> bool {
        if matches!(self.stage, Stage::Asking(..) | Stage::Leaving(_)) {
            return false;
        }
        self.to(match wanted {
            Wanted::Event(event) => Stage::Found(event),
            link => Stage::Wanted(link),
        });
        true
    }

    pub fn cancel(&mut self) {
        self.to(Stage::Idle);
    }

    pub fn idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    fn to(&mut self, stage: Stage) {
        (self.stage, self.waited) = (stage, 0.0);
    }

    fn refuse(&mut self, why: Refused) -> Option<Step> {
        self.to(Stage::Idle);
        Some(Step::Say(why))
    }

    pub fn update(&mut self, dt: f32, place: Place, service: Service) -> Option<Step> {
        let dt = dt.max(0.0);
        match self.stage.clone() {
            Stage::Asking(_, event) if place == Place::Menu => {
                self.to(Stage::Found(event));
                self.update(0.0, place, service)
            }
            Stage::Idle | Stage::Opening | Stage::Asking(..) => None,
            _ if place == Place::Busy && !matches!(self.stage, Stage::Leaving(_)) => None,
            Stage::Wanted(_) | Stage::Found(_) if service != Service::Connected => {
                self.waited += dt;
                (self.waited >= SERVICE_WAIT_S).then(|| self.refuse(Refused::Offline)).flatten()
            }
            Stage::Wanted(Wanted::Link(code)) => {
                self.to(Stage::Opening);
                Some(Step::Open(code))
            }
            Stage::Wanted(Wanted::Event(event)) | Stage::Found(event) => match place {
                Place::Run | Place::Server => {
                    self.to(Stage::Asking(place, event));
                    Some(Step::Ask(place, event))
                }
                _ => {
                    self.to(Stage::Idle);
                    Some(Step::Go(event))
                }
            },
            Stage::Leaving(event) => {
                if place == Place::Menu {
                    self.to(Stage::Found(event));
                    return self.update(0.0, place, service);
                }
                self.waited += dt;
                if self.waited >= LEAVE_WAIT_S {
                    self.to(Stage::Idle);
                }
                None
            }
        }
    }

    pub fn opened(&mut self, answer: Result<EventId, Refused>) -> Option<Step> {
        if self.stage != Stage::Opening {
            return None;
        }
        match answer {
            Ok(event) => {
                self.to(Stage::Found(event));
                None
            }
            Err(why) => self.refuse(why),
        }
    }

    pub fn answered(&mut self, yes: bool) -> Option<Step> {
        let Stage::Asking(place, event) = self.stage else { return None };
        if !yes {
            self.to(Stage::Idle);
            return None;
        }
        self.to(Stage::Leaving(event));
        Some(Step::Leave(place))
    }
}
