use std::collections::VecDeque;

use ssx_ridernet_proto::authentication::Logout;
use ssx_ridernet_proto::error::UtilError;
use ssx_ridernet_proto::online::{self, Pending};
use ssx_ridernet_proto::util::{Setting, SettingKey, SettingsLoadRequest, UserSettingsLoad, UserSettingsSave};
use ssx_ridernet_proto::{Empty, Online, Status};

use super::online::{ERR_NETWORK_INIT, Transition, hub};
use crate::game::ridernet::Link;

const REQUEST_NOT_WRITTEN: u32 = ssx_ridernet_proto::error::SDK_ERR_RPC_SEND_FAILED;

pub mod refusal {
    pub const USER_STATE: u32 = 0x8006_0000;
    pub const PRIVILEGE: u32 = 0x8011_0000;
    pub const SERVER_DISCONNECT: u32 = 0x800E_0000;
    pub const AUTH_BANNED: u32 = 0x002B_0001;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountPopup {
    #[default]
    None,
    Wanted,
    Up,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Refusal(u32),
    AccountNotAnswered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginData {
    pub gate: bool,
}

#[derive(Debug)]
pub struct UserComponent {
    unk_7bf: bool,
    login_data: Option<LoginData>,
    published: Vec<Event>,
    logouts: Vec<LogoutJob>,
    pub logouts_sent: u32,
    login_in_flight: bool,
    pub account_popup: AccountPopup,
    pub notes: Vec<String>,
}

#[derive(Debug)]
enum LogoutJob {
    Sent(Pending<Logout>),
    NotWritten,
}

impl Default for UserComponent {
    fn default() -> Self {
        let mut c = UserComponent {
            unk_7bf: true,
            login_data: None,
            published: Vec::new(),
            logouts: Vec::new(),
            logouts_sent: 0,
            login_in_flight: false,
            account_popup: AccountPopup::None,
            notes: Vec::new(),
        };
        c.login_data();
        c
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    Refused(u32),
    Sending,
}

impl UserComponent {
    fn login_data(&mut self) -> &mut LoginData {
        let gate = self.unk_7bf;
        self.login_data.get_or_insert(LoginData { gate })
    }

    pub fn gate(&mut self) -> bool {
        self.login_data().gate
    }

    pub fn slot_b0(&mut self, value: bool) {
        self.unk_7bf = value;
        if let Some(data) = self.login_data.as_mut() {
            data.gate = value;
        }
    }

    fn reset_login_data(&mut self) {
        self.login_data().gate = true;
    }

    pub fn on_hub(&mut self, t: Transition) {
        if t.old >= hub::CONNECTED && t.new < hub::CONNECTED {
            self.login_in_flight = false;
            self.reset_login_data();
            self.notes.push(format!("the hub fell {} → {}: the login data reset (0x82C55F00), gate set", t.old, t.new));
        }
    }

    // PORT(choice): `XamUserGetXUID` and `XamUserGetName` (refusals 0x80090000, 0x800A0000) read the RiderNet session's
    // account, which a session always has; the privilege is the port's (`signin::status::refresh_user`: held with a
    // session). The console asked Xbox Live for the user's XUID, gamertag and multiplayer privilege.
    pub fn login(&mut self, hub_state: u32, privilege: bool) -> Login {
        if hub_state < hub::CONNECTED {
            return self.publish(refusal::USER_STATE);
        }
        if self.gate() && !privilege {
            return self.publish(refusal::PRIVILEGE);
        }
        Login::Sending
    }

    fn publish(&mut self, value: u32) -> Login {
        self.notes.push(format!("the XboxLogin sender refused: {value:#x} published (0x82C573F0)"));
        self.published.push(Event::Refusal(value));
        Login::Refused(value)
    }

    pub fn publish_event(&mut self, event: Event) {
        self.published.push(event);
    }

    pub fn take_published(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.published)
    }
}

impl UserComponent {
    pub fn cancel_logouts(&mut self, online: &mut dyn Online) {
        for job in self.logouts.drain(..) {
            if let LogoutJob::Sent(pending) = job {
                pending.cancel(online);
                self.notes.push("logout: the waiting request cancelled by the next (0x82BF15D0)".into());
            }
        }
    }

    pub fn send_logout(&mut self, online: &mut dyn Online, connected: bool) {
        if !connected {
            self.logouts.push(LogoutJob::NotWritten);
            self.notes.push("logout: not written (the connection is down), its job carries 0x80060000".into());
            return;
        }
        match online::send::<Logout>(online, &Empty::default()) {
            Ok(pending) => {
                self.logouts_sent = self.logouts_sent.saturating_add(1);
                self.logouts.push(LogoutJob::Sent(pending));
                self.notes.push("logout sent (component 1, command 0x46)".into());
            }
            Err(e) => {
                self.logouts.push(LogoutJob::NotWritten);
                self.notes.push(format!("logout: not written: {e}"));
            }
        }
    }

    pub fn poll_logouts(&mut self, online: &mut dyn Online) -> u32 {
        let mut done = 0;
        let mut i = 0;
        while i < self.logouts.len() {
            let ended = match &self.logouts[i] {
                LogoutJob::NotWritten => true,
                LogoutJob::Sent(pending) => !matches!(pending.poll(online), Status::Pending),
            };
            if ended {
                self.logouts.remove(i);
                self.reset_login_data();
                done += 1;
                self.notes.push("logout completed (0x82C4BD50): the login data reset, gate set".into());
            } else {
                i += 1;
            }
        }
        done
    }

    pub fn logout_waiting(&self) -> bool {
        !self.logouts.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Connect,
    Fetch,
    Wait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectJob {
    phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Connecting,
    Fetching,
    Ended(u32),
}

impl ConnectJob {
    // PORT(choice): the port's check is Util `fetchClientConfig` over HTTPS, and it is the connection as well: below 8
    // it is the connection (its answer is CONNECTED, and the configuration, which the hub's pump stores after the
    // states 1, 2 and 3 were posted: `RiderNet::store_client_config`), above 8 it is FetchClientConfig again; the
    // client configuration is reset to its defaults before each (0x8289CC30 → 0x8289BE38, `RiderNet::connect`). The
    // console connected to Blaze through the redirector first and sent FetchClientConfig once CONNECTED.
    pub fn start(hub_state: u32) -> (Self, Start) {
        match hub_state {
            hub::CONNECT_TRANSITION => (ConnectJob { phase: Phase::Connecting }, Start::Wait),
            s if s < hub::CONNECT_TRANSITION => (ConnectJob { phase: Phase::Connecting }, Start::Connect),
            _ => (ConnectJob { phase: Phase::Fetching }, Start::Fetch),
        }
    }

    pub fn notify(&mut self, t: Transition) {
        if matches!(self.phase, Phase::Ended(_)) {
            return;
        }
        if t.error != 0 {
            self.phase = Phase::Ended(if t.error == ERR_NETWORK_INIT { 1 } else { 2 });
        } else if t.new >= hub::CONNECTED && self.phase == Phase::Connecting {
            self.phase = Phase::Ended(0);
        }
    }

    pub fn poll(&mut self, link: Link) {
        if self.phase == Phase::Fetching && link == Link::Connected {
            self.phase = Phase::Ended(0);
        }
    }

    pub fn end(&self) -> Option<u32> {
        match self.phase {
            Phase::Ended(reason) => Some(reason),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub struct Hub {
    pub manager: super::online::OnlineManager,
    pub component: UserComponent,
    log: VecDeque<(u64, Transition)>,
    seq: u64,
}

const HUB_LOG: usize = 32;

impl Hub {
    pub fn set(&mut self, new: u32, error: u32) {
        if let Some(t) = self.manager.set_hub(new, error) {
            self.listeners(t);
        }
    }

    pub fn pump(&mut self, link: Link) {
        for t in self.manager.pump(link) {
            self.listeners(t);
        }
    }

    fn listeners(&mut self, t: Transition) {
        self.component.on_hub(t);
        self.seq += 1;
        if self.log.len() == HUB_LOG {
            self.log.pop_front();
        }
        self.log.push_back((self.seq, t));
    }

    pub fn register(&self) -> u64 {
        self.seq
    }

    pub fn notifies(&self, cursor: &mut u64) -> Vec<Transition> {
        let out = self.log.iter().filter(|(n, _)| *n > *cursor).map(|(_, t)| *t).collect();
        *cursor = self.seq;
        out
    }

    pub fn state(&self) -> u32 {
        self.manager.hub()
    }
}

pub fn start_connect(hub: &mut Hub) -> (ConnectJob, u64, Start) {
    let cursor = hub.register();
    let (job, start) = ConnectJob::start(hub.state());
    if start == Start::Connect {
        hub.set(hub::NETWORK_INITIALIZE_TRANSITION, 0);
    }
    (job, cursor, start)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListedConnect {
    Made,
    Running(ConnectJob, u64),
}

impl ListedConnect {
    pub fn tick(&mut self, hub: &mut Hub) -> (Option<u32>, Option<Start>) {
        match self {
            ListedConnect::Made => {
                let (job, cursor, start) = start_connect(hub);
                *self = ListedConnect::Running(job, cursor);
                (None, Some(start))
            }
            ListedConnect::Running(job, cursor) => {
                for t in hub.notifies(cursor) {
                    job.notify(t);
                }
                (job.end(), None)
            }
        }
    }

    pub fn answer(&mut self, link: Link) {
        if let ListedConnect::Running(job, _) = self {
            job.poll(link);
        }
    }
}

pub fn selector_kind(value: u32) -> u32 {
    match value {
        0x0013_0001 | 0x0029_0001 | 0x002B_0001 | 0x0020_0001 | 0x002C_0001 => 4,
        0x0010_0001 => 7,
        0x800B_0000 => 5,
        0x800E_0000 | 0x800D_0000 | 0x801C_0000 | 0x4006_0000 => 3,
        _ => 1,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Asks {
    pub connect: bool,
}

pub struct Ctx<'a> {
    pub online: &'a mut dyn Online,
    pub hub: &'a mut Hub,
    pub link: Link,
    pub account_known: bool,
    pub account_not_answered: bool,
    pub account_suspended: bool,
    pub port_popup: bool,
    pub privilege: bool,
}

impl Ctx<'_> {
    fn login(&mut self) -> Login {
        let state = self.hub.state();
        let login = self.hub.component.login(state, self.privilege);
        if login == Login::Sending {
            self.hub.set(hub::AUTHENTICATE_TRANSITION, 0);
            self.hub.component.login_in_flight = true;
        }
        login
    }

    // PORT(choice): the `XboxLogin` request (component 1, command 0xAA) and its answer are the port's session and the
    // ask of its account (`/v1/session`): the login succeeds once the account is known on a connected link; a suspended
    // account is the refusal AUTH_ERR_BANNED (0x002B0001), an ask that ended without the account the port's failure
    // (the controller's selector gives it the kind 1 of an error it does not name, 0x8253226C). The console's login was
    // Blaze's, over Xbox Live.
    pub fn login_reply(&mut self) -> Option<Event> {
        if !self.hub.component.login_in_flight
            || self.hub.state() != hub::AUTHENTICATE_TRANSITION
            || self.link != Link::Connected
        {
            return None;
        }
        let refusal = if self.account_known {
            None
        } else if self.account_suspended {
            Some(Event::Refusal(refusal::AUTH_BANNED))
        } else if self.account_not_answered {
            Some(Event::AccountNotAnswered)
        } else {
            return None;
        };
        self.hub.component.login_in_flight = false;
        if refusal.is_none() {
            self.hub.set(hub::AUTHENTICATED, 0);
        }
        refusal
    }

    pub fn logout(&mut self) {
        self.hub.component.cancel_logouts(self.online);
        if self.hub.state() > hub::AUTHENTICATE_TRANSITION {
            self.hub.set(hub::AUTHENTICATE_TRANSITION, 0);
        }
        let connected = self.link == Link::Connected;
        self.hub.component.send_logout(self.online, connected);
    }
}

#[derive(Debug)]
pub struct Controller {
    phase: CPhase,
    registered: Option<u64>,
    popup_kind: Option<u32>,
    request: Option<FlagRequest>,
}

#[derive(Clone, Copy, Debug)]
enum FlagRequest {
    Load(Pending<UserSettingsLoad>),
    Save(Pending<UserSettingsSave>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CPhase {
    Start,
    Login,
    Sent,
    Account,
    FirstTime,
    Delay { kind: u32, count: i32 },
    Popup,
    Ending { status: u32, at_d: bool },
}

impl Default for Controller {
    fn default() -> Self {
        Controller { phase: CPhase::Start, registered: None, popup_kind: None, request: None }
    }
}

impl Controller {
    pub fn update(&mut self, cx: &mut Ctx<'_>) -> Option<u32> {
        if self.registered.is_some()
            && cx.hub.component.account_popup == AccountPopup::Closed
            && let Some(kind) = self.popup_kind.take()
        {
            cx.hub.component.account_popup = AccountPopup::None;
            self.exit(cx, kind);
            return None;
        }
        match self.phase {
            CPhase::Start => {
                self.registered = Some(cx.hub.register());
                self.phase = if cx.hub.manager.state() < super::CONNECTED {
                    CPhase::Ending { status: 3, at_d: false }
                } else {
                    CPhase::Login
                };
                None
            }
            CPhase::Login => {
                // PORT(choice): state 2 (0x8252F350) sends the login without its first post: the disc's EA sign-in
                // screens are not built (the user's decision of 2026-12-23; `nav::REFUSED`). On the console it posted
                // 0xC9F7C7E2 (0x8252F370) first, whose flow handler 0x82598160 is GoToScreen(0x13) `go_to_ssx_login`:
                // `ssxgame.nav`'s SSXBootLogin / SSXReconnectLogin with the `loginbanner` view, inside which the error
                // screen of `Controller::exit` lives.
                cx.login();
                self.phase = CPhase::Sent;
                None
            }
            CPhase::Sent | CPhase::Account | CPhase::FirstTime | CPhase::Popup => None,
            CPhase::Delay { kind, count } => {
                let count = count - 1;
                if count >= 0 {
                    self.phase = CPhase::Delay { kind, count };
                } else if super::status::xam_state(cx.link) != 2 {
                    self.phase = CPhase::Ending { status: 2, at_d: false };
                } else {
                    self.exit(cx, kind);
                }
                None
            }
            CPhase::Ending { status, at_d: false } => {
                self.phase = CPhase::Ending { status, at_d: true };
                None
            }
            // PORT(choice): without the end's post and its UI writes: the EA sign-in screens are not built (the user's
            // decision of 2026-12-23). On the console 0x8252EDC0 posted 0x9FD4566C (0x8252EE68), whose flow handler
            // 0x825981E0 is GoToScreen(0x1A) `complete_ssx_login` (back out of SSXBootLogin / SSXReconnectLogin), and
            // cleared UI 0x1F8 SSXLOGIN_OPERATION_MODE and, through 0x8252CE50, UI 0x1F5 … 0x1F7, values only those
            // screens' providers read.
            CPhase::Ending { status, at_d: true } => {
                if status != 0 {
                    cx.logout();
                }
                self.registered = None;
                if cx.hub.component.account_popup == AccountPopup::Wanted {
                    cx.hub.component.account_popup = AccountPopup::None;
                }
                // PORT(choice): the flag's request still in flight ends with the controller: the port cancels it. On
                // the console its job outlived the controller: the job keeps the controller's address as its owner
                // (job+0x10, 0x82527C54) for the callback, and the controller's base destructor 0x828A1538 only
                // unregisters from the hub (0x828A1588 `bl 0x82bef338`).
                if let Some(request) = self.request.take() {
                    request.cancel(cx.online);
                }
                Some(status)
            }
        }
    }

    pub fn listen(&mut self, cx: &mut Ctx<'_>, event: Event) {
        if self.registered.is_none() {
            return;
        }
        match event {
            Event::Refusal(refusal::PRIVILEGE) => {
                cx.hub.component.slot_b0(false);
                cx.hub.component.notes.push("the controller: privilege refused, the gate cleared".into());
                cx.login();
            }
            Event::Refusal(refusal::AUTH_BANNED) if cx.port_popup && cx.account_suspended => {
                self.popup(cx, selector_kind(refusal::AUTH_BANNED));
            }
            Event::Refusal(value) => self.refused(cx, selector_kind(value)),
            Event::AccountNotAnswered => self.refused(cx, selector_kind(0)),
        }
    }

    pub fn notified(&mut self, cx: &mut Ctx<'_>) {
        let Some(mut cursor) = self.registered else { return };
        let transitions = cx.hub.notifies(&mut cursor);
        self.registered = Some(cursor);
        for t in transitions {
            if self.registered.is_none() {
                return;
            }
            if t.error != 0 {
                self.refused(cx, selector_kind(t.error));
            } else if t.new == hub::CONNECTED {
                self.phase = CPhase::Login;
            } else if t.new == hub::AUTHENTICATED {
                self.phase = CPhase::Account;
                cx.hub.component.notes.push("the controller's notify at 11: state 7, the account's read".into());
            }
        }
    }

    pub fn answers(&mut self, cx: &mut Ctx<'_>) {
        match self.request {
            Some(FlagRequest::Load(pending)) => {
                if let Status::Ready(answer) = pending.poll(cx.online) {
                    self.request = None;
                    self.loaded(cx, answer.map_err(|e| crate::game::activity::sync::status(&e)));
                }
            }
            Some(FlagRequest::Save(pending)) => {
                if let Status::Ready(answer) = pending.poll(cx.online) {
                    self.request = None;
                    self.saved(cx, answer.map(|_| ()).map_err(|e| crate::game::activity::sync::status(&e)));
                }
            }
            None => {}
        }
        if self.phase == CPhase::Account && cx.link == Link::Connected && cx.account_known {
            self.account_read(cx);
        }
    }

    // PORT(choice): the account's read, `Authentication::getAccount` (command 30, sent by sub-object 9's 0x82C4E790
    // through the component's slot +0x64), is the port's session: answered at the hub's pump after the notify while
    // the link is connected and the session's account known. Blaze's account commands belong to the session the port's
    // sign-in replaces; the answer's values reach nothing the PC runs (+0xA24 / +0xA25 the account screens' handlers,
    // +0x94C / +0x94D only the component's slot +0x120, whose callers were not found). A loss ends the wait without an
    // answer (the hub's fall reaches the notify); the console's request ended then with the connection's error.
    fn account_read(&mut self, cx: &mut Ctx<'_>) {
        self.phase = CPhase::FirstTime;
        cx.hub.component.notes.push("the controller: the account read, state 8, the FirstTimeFlag load".into());
        match online::send::<UserSettingsLoad>(cx.online, &SettingsLoadRequest { key: SettingKey::FirstTimeFlag }) {
            Ok(pending) => self.request = Some(FlagRequest::Load(pending)),
            Err(e) => {
                cx.hub.component.notes.push(format!("the FirstTimeFlag load not written: {e}"));
                self.loaded(cx, Err(REQUEST_NOT_WRITTEN));
            }
        }
    }

    fn loaded(&mut self, cx: &mut Ctx<'_>, answer: Result<Setting, u32>) {
        match answer {
            Ok(Setting::FirstTimeFlag) => {
                cx.hub.component.notes.push("the controller: FirstTimeFlag \"0\", state 0xD with status 0".into());
                self.phase = CPhase::Ending { status: 0, at_d: true };
            }
            Ok(Setting::DlcKey(_)) => self.first_time(cx),
            Err(code) if code == UtilError::UssRecordNotFound.blaze_code() => self.first_time(cx),
            Err(code) => self.refused(cx, selector_kind(code)),
        }
    }

    // PORT(choice): the flow's screens and `updateAccount` are not built and its end, the save of `FirstTimeFlag` = "0",
    // runs at once: the port's account is made and kept on the account server in the browser (the disc's EA account
    // screens are not built, the user's decision of 2026-12-23), so a port account comes to the game set up. On the
    // console 0x82532AD8 sent `Authentication::getLegalDocsInfo` (command 242, 0x82532C68), showed the terms and the
    // account's options, sent `updateAccount` and on its answer 0 saved the flag.
    fn first_time(&mut self, cx: &mut Ctx<'_>) {
        cx.hub.component.notes.push("the controller: no FirstTimeFlag, the first-time flow's save of \"0\"".into());
        match online::send::<UserSettingsSave>(cx.online, &Setting::FirstTimeFlag) {
            Ok(pending) => self.request = Some(FlagRequest::Save(pending)),
            Err(e) => {
                cx.hub.component.notes.push(format!("the FirstTimeFlag save not written: {e}"));
                self.saved(cx, Err(REQUEST_NOT_WRITTEN));
            }
        }
    }

    fn saved(&mut self, cx: &mut Ctx<'_>, answer: Result<(), u32>) {
        if self.phase != CPhase::FirstTime {
            cx.hub.component.notes.push("the controller: the FirstTimeFlag save answered in another state".into());
            self.exit(cx, 1);
            return;
        }
        match answer {
            Ok(()) => {
                cx.hub.component.notes.push("the controller: FirstTimeFlag saved, state 0xD with status 0".into());
                self.phase = CPhase::Ending { status: 0, at_d: true };
            }
            Err(code) => self.refused(cx, selector_kind(code)),
        }
    }

    fn refused(&mut self, cx: &mut Ctx<'_>, kind: u32) {
        if super::status::xam_state(cx.link) != 2 {
            self.phase = CPhase::Ending { status: 2, at_d: false };
        } else if kind == 3 || kind == 1 {
            self.phase = CPhase::Delay { kind, count: 10 };
        } else {
            self.exit(cx, kind);
        }
    }

    // PORT(choice): a suspended account's refusal opens the port's own popup in the place of the disc's `loginerror`
    // screen (not built: the user's decision of 2026-12-23), with the selector's text `TXT_ONLINE_ACCOUNT_BANNED` and
    // the suspension's reason and end beside it (the user's decision of 2026-12-25); its OK is the screen's one row
    // `A_OnlineLoginErrorExitLogin` (message 0x46BABF35, handler 0x8252D148), which ran the exit 0x8252CF88. The other
    // refusals keep [`Self::exit`]'s button that runs at once.
    fn popup(&mut self, cx: &mut Ctx<'_>, kind: u32) {
        if super::status::xam_state(cx.link) != 2 {
            self.phase = CPhase::Ending { status: 2, at_d: false };
            return;
        }
        cx.hub.component.account_popup = AccountPopup::Wanted;
        self.popup_kind = Some(kind);
        self.phase = CPhase::Popup;
    }

    // PORT(choice): the popup's one button runs at once: its screen `loginerror` is one of the disc's EA sign-in
    // screens, which are not built (the user's decision of 2026-12-23, "leave them out": the browser sign-in is the
    // only one; `nav::REFUSED`). `ssxgame.nav` takes `go_to_ssx_login_error` only inside SSXBootLogin /
    // SSXReconnectLogin, entered by `go_to_ssx_login` (state 2's post, refused too). On the console 0x82531890 wrote
    // UI 0x203 … 0x208 (the kind, the selector's text, "", "", "", `TXT_OK`), posted 0xB58BC475 (flow handler
    // 0x825981F8: GoToScreen(0x18) `go_to_ssx_login_error`) and waited in state 10; the LoginErrorProvider (ctor
    // 0x825AFDA0) showed the text with one row, `A_OnlineLoginErrorExitLogin` (Retry and Cancel need UI 0x206 /
    // 0x207, empty here), whose message 0x46BABF35 (0x825B1420, handler 0x8252D148) ran this exit 0x8252CF88. The
    // player then saw the op's end text, as the port shows it (`super::failure_text` in UI 0x99).
    fn exit(&mut self, cx: &mut Ctx<'_>, status: u32) {
        cx.logout();
        self.registered = None;
        self.popup_kind = None;
        self.phase = CPhase::Ending { status, at_d: false };
    }
}

impl FlagRequest {
    fn cancel(self, online: &mut dyn Online) {
        match self {
            FlagRequest::Load(pending) => pending.cancel(online),
            FlagRequest::Save(pending) => pending.cancel(online),
        }
    }
}

pub fn pump(cx: &mut Ctx<'_>, controllers: &mut [&mut Controller]) -> Vec<Event> {
    let mut events = cx.hub.component.take_published();
    cx.hub.component.poll_logouts(cx.online);
    for c in controllers.iter_mut() {
        for &event in &events {
            c.listen(cx, event);
        }
    }
    cx.hub.pump(cx.link);
    for c in controllers.iter_mut() {
        c.notified(cx);
        c.answers(cx);
    }
    if let Some(event) = cx.login_reply() {
        for c in controllers.iter_mut() {
            c.listen(cx, event);
        }
        events.push(event);
    }
    for c in controllers.iter_mut() {
        c.notified(cx);
    }
    events
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntitlementJob {
    phase: EPhase,
    cursor: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EPhase {
    Start,
    Connecting(ConnectJob, u64),
    Login,
    Waiting,
    Ended(u32),
}

impl Default for EntitlementJob {
    fn default() -> Self {
        EntitlementJob { phase: EPhase::Start, cursor: 0 }
    }
}

fn by_value(value: u32) -> u32 {
    if value == ERR_NETWORK_INIT { 2 } else { 1 }
}

impl EntitlementJob {
    fn notified(&mut self, cx: &Ctx<'_>) -> Option<u32> {
        let mut cursor = self.cursor;
        let transitions = cx.hub.notifies(&mut cursor);
        self.cursor = cursor;
        transitions.into_iter().find_map(|t| match t {
            t if t.error != 0 => Some(by_value(t.error)),
            t if t.new == hub::AUTHENTICATED => Some(0),
            _ => None,
        })
    }

    pub fn update(&mut self, cx: &mut Ctx<'_>, events: &[Event]) -> (Option<u32>, Asks) {
        let mut asks = Asks::default();
        match self.phase {
            EPhase::Start if cx.hub.manager.state() < super::CONNECTED => {
                let (job, cursor, start) = start_connect(cx.hub);
                asks.connect = start != Start::Wait;
                self.phase = EPhase::Connecting(job, cursor);
            }
            EPhase::Start => self.phase = EPhase::Login,
            EPhase::Connecting(mut job, mut cursor) => {
                for t in cx.hub.notifies(&mut cursor) {
                    job.notify(t);
                }
                self.phase = match job.end() {
                    None => EPhase::Connecting(job, cursor),
                    Some(0) => EPhase::Login,
                    Some(reason) => EPhase::Ended(reason),
                };
            }
            EPhase::Login => {
                self.cursor = cx.hub.register();
                cx.login();
                self.phase = EPhase::Waiting;
            }
            EPhase::Waiting => {
                let result = self.notified(cx).or_else(|| {
                    events.first().map(|e| match *e {
                        Event::Refusal(value) => by_value(value),
                        Event::AccountNotAnswered => 1,
                    })
                });
                if let Some(result) = result {
                    self.phase = EPhase::Ended(result);
                    return (Some(Self::state_4(cx, result)), asks);
                }
            }
            EPhase::Ended(result) => return (Some(Self::state_4(cx, result)), asks),
        }
        (None, asks)
    }

    fn state_4(cx: &mut Ctx<'_>, result: u32) -> u32 {
        if result != 0 {
            cx.logout();
        }
        result
    }

    pub fn answer(&mut self, link: Link) {
        if let EPhase::Connecting(job, _) = &mut self.phase {
            job.poll(link);
        }
    }
}
