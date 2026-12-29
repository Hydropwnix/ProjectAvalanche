use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use ssx_ridernet_proto::batch::{self, MAX_BYTES};
use ssx_ridernet_proto::error::{ErrorAnswer, MAX_ERROR_BODY};
use ssx_ridernet_proto::notifications::{self, FRAME_HEADER, PUSHED_HEADER, Pushed};
use ureq::Agent;

use crate::https::{self, Origin, OriginError, Roots};
use crate::state::{Backoff, FIRST_WAIT, Link, MAX_WAIT, State};
use crate::token::{AccessToken, TokenError, TokenRequest, TokenSource};
use crate::waiting::{NotTaken, Waiting};

pub const REQUEST_TIMEOUT: Duration = Duration::from_millis(10_000);
// PORT(choice): 1 MiB each (a ghost file goes by `submit_bytes` with its own bound; a command's JSON is far smaller);
// the console's Blaze frames had their own limits.
pub const MAX_BODY: usize = 1024 * 1024;
const MAX_PATH: usize = batch::MAX_PATH;
const JSON: &str = "application/json";
// PORT(choice): 8 threads at most (a ride's end uploads one ghost and a drop fetches its rivals' few; the cap only bounds
// a caller that floods). The console started a thread per transfer: the Locker task starts its upload worker 0x828AB090
// as a thread (0x828AB5A4-0x828AB61C), apart from the Blaze connection, so a transfer never held up a command.
pub const MAX_TRANSFERS: usize = 8;

#[derive(Clone, Debug)]
pub struct Options {
    pub timeout: Duration,
    pub send_buffer: usize,
    pub roots: Roots,
    pub first_wait: Duration,
    pub max_wait: Duration,
    pub backoff: Backoff,
    pub build: ssx_ridernet_proto::build::ClientBuild,
    pub extensions: ssx_ridernet_proto::extensions::Extensions,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timeout: REQUEST_TIMEOUT,
            send_buffer: MAX_BYTES,
            roots: None,
            first_wait: FIRST_WAIT,
            max_wait: MAX_WAIT,
            backoff: Backoff::default(),
            build: ssx_ridernet_proto::build::ClientBuild::Disc,
            extensions: ssx_ridernet_proto::extensions::Extensions::all(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("not signed in")]
    SignedOut,
    #[error("offline")]
    Offline { since: Instant },
    #[error("the service cannot be reached: {0}")]
    Unreachable(String),
    #[error("no answer within the request's time")]
    TimedOut,
    #[error("the service answered {status} {}: {}", .answer.code, ssx_core::text::shown_max(&.answer.message, 200))]
    Refused { status: u16, answer: ErrorAnswer, retry_after: Option<u64> },
    #[error("the service's answer does not read: {0}")]
    Malformed(String),
    #[error("no room to send it")]
    NoRoom,
    #[error("too many transfers under way")]
    Busy,
    #[error("the request cannot be made: {0}")]
    Invalid(String),
}

pub(crate) struct Spec {
    pub(crate) method: Method,
    pub(crate) path: String,
    pub(crate) body: Option<(Vec<u8>, &'static str)>,
    pub(crate) max_answer: usize,
    limit: Limit,
    pub(crate) frame: Option<String>,
    pub(crate) batched: bool,
}

impl Spec {
    pub(crate) fn bytes(&self) -> usize {
        let body = self.body.as_ref().map_or(0, |(body, _)| body.len());
        batch::entry_bytes(&self.path, self.frame.as_deref(), body)
    }
}

#[derive(Clone, Copy, Debug)]
enum Limit {
    Within(Duration),
    Idle(Duration),
}

pub(crate) trait Job: Send + Sync {
    fn spec(&self) -> &Spec;
    fn send(&self, now: Instant) -> Instant;
    fn unsend(&self);
    fn cancelled(&self) -> bool;
    fn arm(&self, exchange: &Arc<Exchange>) -> bool;
    fn disarm(&self);
    fn finish(&self, outcome: Result<Vec<u8>, Failure>, after: u64);
}

pub(crate) struct Exchange {
    agent: Agent,
    ended: Arc<AtomicBool>,
    waiting: AtomicUsize,
}

impl Exchange {
    fn new(agent: Agent, ended: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self { agent, ended, waiting: AtomicUsize::new(1) })
    }

    pub(crate) fn kept(shared: &Shared, kept: &mut Option<Kept>) -> Arc<Self> {
        let ended = Arc::new(AtomicBool::new(false));
        let held = kept.get_or_insert_with(|| {
            let cancel = https::CancelSlot::new(Arc::clone(&ended));
            let agent = https::kept_agent(&shared.origin, &shared.roots, shared.timeout, cancel.clone());
            Kept { agent, cancel }
        });
        held.cancel.set(Arc::clone(&ended));
        Self::new(held.agent.clone(), ended)
    }

    pub(crate) fn begin(&self) -> bool {
        self.waiting.fetch_sub(1, Ordering::AcqRel) > 1
    }

    pub(crate) fn wanted(&self) -> bool {
        self.waiting.load(Ordering::Acquire) > 0
    }

    fn leave(&self) {
        if self.waiting.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.ended.store(true, Ordering::SeqCst);
            self.agent.clone().shutdown();
        }
    }

    fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

struct Slot<R> {
    spec: Spec,
    cancel: AtomicBool,
    deadline: Mutex<Option<Instant>>,
    exchange: Mutex<Option<Arc<Exchange>>>,
    result: Mutex<Option<(Result<R, Failure>, u64)>>,
    decode: fn(Vec<u8>) -> Result<R, String>,
}

impl<R> Slot<R> {
    fn new(spec: Spec, decode: fn(Vec<u8>) -> Result<R, String>) -> Self {
        Self {
            spec,
            cancel: AtomicBool::new(false),
            deadline: Mutex::new(None),
            exchange: Mutex::new(None),
            result: Mutex::new(None),
            decode,
        }
    }

    fn resolved(spec: Spec, failure: Failure) -> Self {
        let slot = Self::new(spec, |_| Err(String::new()));
        *held(&slot.result) = Some((Err(failure), 0));
        slot
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let exchange = held(&self.exchange).take();
        if let Some(exchange) = exchange {
            exchange.leave();
        }
    }
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<R: Send + 'static> Job for Slot<R> {
    fn spec(&self) -> &Spec {
        &self.spec
    }

    fn send(&self, now: Instant) -> Instant {
        match self.spec.limit {
            Limit::Within(time) => *held(&self.deadline).get_or_insert(now + time),
            Limit::Idle(idle) => now + idle,
        }
    }

    fn unsend(&self) {
        *held(&self.deadline) = None;
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn arm(&self, exchange: &Arc<Exchange>) -> bool {
        let mut mine = held(&self.exchange);
        if self.cancelled() {
            return false;
        }
        exchange.waiting.fetch_add(1, Ordering::AcqRel);
        *mine = Some(Arc::clone(exchange));
        true
    }

    fn disarm(&self) {
        if let Some(exchange) = held(&self.exchange).take() {
            exchange.waiting.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn finish(&self, outcome: Result<Vec<u8>, Failure>, after: u64) {
        let outcome = outcome.and_then(|body| (self.decode)(body).map_err(Failure::Malformed));
        held(&self.result).get_or_insert((outcome, after));
    }
}

pub struct Handle<R: Send + 'static> {
    slot: Arc<Slot<R>>,
    done: bool,
    after: u64,
}

impl<R: Send + 'static> Handle<R> {
    fn refused(method: Method, max_answer: usize, limit: Limit, failure: Failure) -> Self {
        let spec = Spec { method, path: String::new(), body: None, max_answer, limit, frame: None, batched: false };
        Self::of(Arc::new(Slot::resolved(spec, failure)))
    }

    fn of(slot: Arc<Slot<R>>) -> Self {
        Self { slot, done: false, after: 0 }
    }

    pub fn poll(&mut self) -> Option<Result<R, Failure>> {
        if self.done {
            return None;
        }
        let taken = held(&self.slot.result).take();
        let outcome = match taken {
            Some((outcome, after)) => {
                self.after = after;
                outcome
            }
            None if held(&self.slot.deadline).is_some_and(|deadline| Instant::now() >= deadline) => {
                Err(Failure::TimedOut)
            }
            None => return None,
        };
        self.done = true;
        Some(outcome)
    }

    pub fn is_waiting(&self) -> bool {
        matches!(self.slot.spec.limit, Limit::Within(_))
            && !self.done
            && held(&self.slot.deadline).is_none()
            && held(&self.slot.result).is_none()
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    pub(crate) fn after(&self) -> u64 {
        self.after
    }
}

impl<R: Send + 'static> Drop for Handle<R> {
    fn drop(&mut self) {
        if !self.done {
            self.slot.cancel();
        }
    }
}

fn decode_json<R: DeserializeOwned>(body: Vec<u8>) -> Result<R, String> {
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn keep_bytes(body: Vec<u8>) -> Result<Vec<u8>, String> {
    Ok(body)
}

pub fn valid_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/v1/") else { return false };
    path.len() <= MAX_PATH
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.' | b'~'))
        && rest.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

#[derive(Default)]
struct Arrived {
    parts: VecDeque<Vec<u8>>,
    came: u64,
}

pub(crate) struct Shared {
    origin: Origin,
    roots: Roots,
    timeout: Duration,
    tokens: Arc<dyn TokenSource>,
    link: Mutex<Link>,
    backoff: Backoff,
    transfers: AtomicUsize,
    arrived: Mutex<Arrived>,
    build: Option<String>,
    extensions: Option<String>,
}

impl Shared {
    pub(crate) fn link(&self) -> MutexGuard<'_, Link> {
        held(&self.link)
    }

    pub(crate) fn arrived(&self, part: Option<Vec<u8>>) -> u64 {
        let mut arrived = held(&self.arrived);
        if let Some(part) = part {
            arrived.parts.push_back(part);
            arrived.came += 1;
        }
        arrived.came
    }

    fn identity(&self) -> Identity<'_> {
        Identity { build: self.build.as_deref(), extensions: self.extensions.as_deref() }
    }
}

pub struct Client {
    shared: Arc<Shared>,
    waiting: Arc<Waiting>,
    pub(crate) flights: crate::online::Flights,
}

impl Client {
    pub fn new(origin: &str, tokens: Arc<dyn TokenSource>) -> Result<Self, ClientError> {
        Self::with_options(origin, tokens, Options::default())
    }

    pub fn with_options(origin: &str, tokens: Arc<dyn TokenSource>, options: Options) -> Result<Self, ClientError> {
        let origin = Origin::parse(origin)?;
        if options.timeout.is_zero() || options.send_buffer == 0 || options.first_wait.is_zero() {
            return Err(ClientError::Options);
        }
        let link = Mutex::new(Link::new(tokens.signed_in()).with_waits(options.first_wait, options.max_wait));
        let shared = Arc::new(Shared {
            origin,
            roots: options.roots,
            timeout: options.timeout,
            tokens,
            link,
            backoff: options.backoff,
            transfers: AtomicUsize::new(0),
            arrived: Mutex::default(),
            build: options.build.header(),
            extensions: options.extensions.header(),
        });
        let waiting = Arc::new(Waiting::new(options.send_buffer));
        let worker = Working { shared: Arc::clone(&shared), waiting: Arc::clone(&waiting) };
        std::thread::Builder::new()
            .name("ridernet".into())
            .spawn(move || worker.work())
            .map_err(|e| ClientError::Thread(e.to_string()))?;
        Ok(Self { shared, waiting, flights: crate::online::Flights::default() })
    }

    pub(crate) fn arrived(&self) -> (Vec<Vec<u8>>, u64) {
        let mut arrived = held(&self.shared.arrived);
        (arrived.parts.drain(..).collect(), arrived.came)
    }

    pub fn state(&self) -> State {
        let signed_in = self.shared.tokens.signed_in();
        let mut link = self.shared.link();
        if signed_in {
            link.signed_in()
        } else {
            link.signed_out()
        }
        link.state()
    }

    pub fn submit<Req: Serialize, Resp: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        request: &Req,
    ) -> Handle<Resp> {
        self.submit_within(path, request, self.shared.timeout)
    }

    pub fn submit_within<Req: Serialize, Resp: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        request: &Req,
        timeout: Duration,
    ) -> Handle<Resp> {
        let body = serde_json::to_vec(request).map_err(|e| Failure::Invalid(format!("the request's JSON: {e}")));
        let body = body.map(|b| Some((b, JSON)));
        let limit = Limit::Within(timeout);
        self.enqueue(Draft { method: Method::Post, path, body, max_answer: MAX_BODY, limit, frame: None }, decode_json)
    }

    pub fn submit_json_bytes(
        &self,
        path: &str,
        body: Vec<u8>,
        max_answer: usize,
        timeout: Duration,
    ) -> Handle<Vec<u8>> {
        self.submit_framed(path, body, max_answer, timeout, None)
    }

    pub(crate) fn submit_framed(
        &self,
        path: &str,
        body: Vec<u8>,
        max_answer: usize,
        timeout: Duration,
        frame: Option<String>,
    ) -> Handle<Vec<u8>> {
        let limit = Limit::Within(timeout);
        let body = Ok(Some((body, JSON)));
        self.enqueue(Draft { method: Method::Post, path, body, max_answer, limit, frame }, keep_bytes)
    }

    pub fn submit_bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        max_answer: usize,
    ) -> Handle<Vec<u8>> {
        self.submit_bytes_within(method, path, body, max_answer, self.shared.timeout)
    }

    pub fn submit_bytes_within(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        max_answer: usize,
        timeout: Duration,
    ) -> Handle<Vec<u8>> {
        let body = Ok(body.map(|b| (b, "application/octet-stream")));
        let limit = Limit::Within(timeout);
        self.enqueue(Draft { method, path, body, max_answer, limit, frame: None }, keep_bytes)
    }

    pub fn submit_transfer(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        max_answer: usize,
        idle: Duration,
    ) -> Handle<Vec<u8>> {
        let body = Ok(body.map(|b| (b, "application/octet-stream")));
        let draft = Draft { method, path, body, max_answer, limit: Limit::Idle(idle), frame: None };
        let slot = match self.prepare(draft, keep_bytes) {
            Ok(slot) => slot,
            Err(refused) => return refused,
        };
        if self.shared.transfers.fetch_add(1, Ordering::AcqRel) >= MAX_TRANSFERS {
            self.shared.transfers.fetch_sub(1, Ordering::AcqRel);
            return Handle::refused(slot.spec.method, slot.spec.max_answer, slot.spec.limit, Failure::Busy);
        }
        let running = Transferring(Arc::clone(&self.shared));
        let job: Arc<dyn Job> = Arc::clone(&slot) as Arc<dyn Job>;
        let spawned = std::thread::Builder::new().name("ridernet transfer".into()).spawn(move || {
            if !job.cancelled() {
                serve(&running.0, &*job, &mut None);
            }
            drop(running);
        });
        match spawned {
            Ok(_) => Handle::of(slot),
            Err(e) => Handle::refused(
                slot.spec.method,
                slot.spec.max_answer,
                slot.spec.limit,
                Failure::Unreachable(format!("no thread for the transfer: {e}")),
            ),
        }
    }

    fn enqueue<R: Send + 'static>(&self, draft: Draft<'_>, decode: fn(Vec<u8>) -> Result<R, String>) -> Handle<R> {
        let (method, max_answer, limit) = (draft.method, draft.max_answer, draft.limit);
        let slot = match self.prepare(draft, decode) {
            Ok(slot) => slot,
            Err(refused) => return refused,
        };
        let job: Arc<dyn Job> = Arc::clone(&slot) as Arc<dyn Job>;
        match self.waiting.add(job) {
            Ok(()) => Handle::of(slot),
            Err(NotTaken::NoRoom) => Handle::refused(method, max_answer, limit, Failure::NoRoom),
            Err(NotTaken::Ended) => {
                Handle::refused(method, max_answer, limit, Failure::Unreachable("the client's worker ended".into()))
            }
        }
    }

    fn prepare<R: Send + 'static>(
        &self,
        draft: Draft<'_>,
        decode: fn(Vec<u8>) -> Result<R, String>,
    ) -> Result<Arc<Slot<R>>, Handle<R>> {
        let Draft { method, path, body, max_answer, limit, frame } = draft;
        let refused = |failure| Err(Handle::refused(method, max_answer, limit, failure));
        if !valid_path(path) {
            return refused(Failure::Invalid(format!("the path {}", ssx_core::text::quoted_max(path, 80))));
        }
        let body = match body {
            Ok(Some((b, _))) if b.len() > MAX_BODY => return refused(Failure::Invalid("the body is too large".into())),
            Ok(body) => body,
            Err(failure) => return refused(failure),
        };
        let (Limit::Within(time) | Limit::Idle(time)) = limit;
        if time.is_zero() {
            return refused(Failure::TimedOut);
        }
        if !self.shared.tokens.signed_in() {
            self.shared.link().signed_out();
            return refused(Failure::SignedOut);
        }
        if let Err(since) = self.shared.link().gate(self.shared.backoff.now()) {
            return refused(Failure::Offline { since });
        }
        let json = body.as_ref().is_some_and(|(_, kind)| *kind == JSON);
        let batched = method == Method::Post && json && path != notifications::PATH;
        let path = path.to_owned();
        Ok(Arc::new(Slot::new(Spec { method, path, body, max_answer, limit, frame, batched }, decode)))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.waiting.close();
    }
}

struct Draft<'a> {
    method: Method,
    path: &'a str,
    body: Result<Option<(Vec<u8>, &'static str)>, Failure>,
    max_answer: usize,
    limit: Limit,
    frame: Option<String>,
}

struct Transferring(Arc<Shared>);

impl Drop for Transferring {
    fn drop(&mut self) {
        self.0.transfers.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error("the service's address: {0}")]
    Origin(#[from] OriginError),
    #[error("a request's time and the send buffer must be above zero")]
    Options,
    #[error("no thread for the client's worker: {0}")]
    Thread(String),
}

// PORT(choice): the worker's requests share one HTTPS connection (HTTP/1.1 keep-alive; ureq's pool keeps it idle up to
// 15 s and probes it before it is used again), each request with its own deadline. A connection of its own for every
// request cost its name lookup, TCP connect and TLS handshake each time, about 110 ms from a player's computer in
// Germany (the project's service measured 2026-12-27: 114 ms for a first request, 19 ms for the next on the same
// connection); the sign-in's board read sends one request per Explore drop (168 with both DLC ranges), and its 18.5 s
// held the intro (the player's log of build 13). A request that is cancelled shuts the connection down (the agent with
// it) and one that fails drops it, so the next request opens a new one. The console's Blaze hub kept one connection
// open for all its requests.
pub(crate) struct Kept {
    agent: Agent,
    cancel: https::CancelSlot,
}

// PORT(choice): one HTTP exchange at a time, in the order the game sent: the request that finds the connection free goes
// at once, and what the game sent meanwhile goes together in the next one (`ssx_ridernet_proto::batch`), without
// waiting for more to come. So the round trip is paid once for everything that waited (an area's 168 public events left
// and entered are 336 requests: 50 s one by one at 150 ms), and no request can overtake another, which connections or
// streams side by side could not promise (an unsubscribe reaching the service after the subscribe that followed it).
// The console wrote each request to its one Blaze connection as the game sent it, waiting for no answer (the sender
// 0x82BF1FE0; title update 3.02 0x82BC3288).
struct Working {
    shared: Arc<Shared>,
    waiting: Arc<Waiting>,
}

impl Working {
    fn work(self) {
        let mut kept: Option<Kept> = None;
        let mut batches = true;
        while let Some(turn) = self.waiting.next(batches) {
            match &turn[..] {
                [job] => serve(&self.shared, &**job, &mut kept),
                _ => {
                    let unsent = crate::batch::serve(&self.shared, turn, &mut kept);
                    if !unsent.is_empty() {
                        batches = false;
                        self.waiting.put_back(unsent);
                    }
                }
            }
            batches |= matches!(self.shared.link().state(), State::Unreachable { .. });
        }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        self.waiting.end();
    }
}

pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) retry_after: Option<u64>,
    pub(crate) body: Vec<u8>,
    pub(crate) too_large: bool,
    pub(crate) pushed: Option<Vec<u8>>,
    pub(crate) framing: Option<String>,
}

impl Answer {
    pub(crate) fn new(status: u16, retry_after: Option<u64>, body: Vec<u8>) -> Self {
        Self { status, retry_after, body, too_large: false, pushed: None, framing: None }
    }
}

fn serve(shared: &Shared, job: &dyn Job, kept: &mut Option<Kept>) {
    let (outcome, pushed) = match reach(shared, job, kept) {
        Ok(mut answer) => {
            let pushed = answer.pushed.take();
            (judge(shared, answer), pushed)
        }
        Err(failure) => (Err(failure), None),
    };
    let after = shared.arrived(pushed);
    job.finish(outcome, after);
}

fn reach(shared: &Shared, job: &dyn Job, kept: &mut Option<Kept>) -> Result<Answer, Failure> {
    let token = session(shared, job.send(Instant::now()))?;
    let answer = exchange(shared, job, &token, kept)?;
    drop(token);
    if answer.status == 401 {
        let fresh = access_token(shared, true, job.send(Instant::now()))?;
        return exchange(shared, job, &fresh, kept);
    }
    Ok(answer)
}

pub(crate) fn session(shared: &Shared, until: Instant) -> Result<AccessToken, Failure> {
    if Instant::now() >= until {
        return Err(Failure::TimedOut);
    }
    if !shared.tokens.signed_in() {
        shared.link().signed_out();
        return Err(Failure::SignedOut);
    }
    shared.link().signed_in();
    if let Err(since) = shared.link().gate(shared.backoff.now()) {
        return Err(Failure::Offline { since });
    }
    let token = access_token(shared, false, until)?;
    shared.link().sending();
    Ok(token)
}

pub(crate) fn access_token(shared: &Shared, fresh: bool, until: Instant) -> Result<AccessToken, Failure> {
    if Instant::now() >= until {
        return Err(Failure::TimedOut);
    }
    match shared.tokens.access_token(TokenRequest { fresh, until }) {
        Ok(token) => Ok(token),
        Err(TokenError::SignedOut) => {
            shared.link().signed_out();
            Err(Failure::SignedOut)
        }
        Err(TokenError::TimedOut) => Err(Failure::TimedOut),
        // PORT(choice): the client tells apart two ends of a token request. A session that ended (the account server
        // refused the refresh with `invalid_grant`: signed out, revoked, gone; or the session file names no account or
        // another one: `TokenError::SignedOut`) signs the link out. No token now (`TokenError::Unavailable`: the
        // account server not reached or not answering within its 8 s, an error answer other than `invalid_grant`, an
        // answer that does not read such as its proxy's page while it is down, a token the header cannot carry, the
        // session file busy or unreadable) ends the request as one that did not reach the service: the link
        // unreachable with the back-off, as when the service refuses the connection or does not answer, so the game's
        // status leaves 6 and the disconnect notice, the cache's reset and the reconnect route follow, and the
        // back-off's next request asks the account server again. The console asked no account server of its own: it
        // signed in to EA's servers through Xbox Live and its Blaze login, and every request went to EA's servers.
        Err(TokenError::Unavailable(why)) => {
            unreachable(shared);
            Err(Failure::Unreachable(format!("no access token: {why}")))
        }
    }
}

fn exchange(shared: &Shared, job: &dyn Job, token: &AccessToken, kept: &mut Option<Kept>) -> Result<Answer, Failure> {
    let spec = job.spec();
    let (exchange, left) = match spec.limit {
        Limit::Within(_) => {
            let now = Instant::now();
            let left = job.send(now).saturating_duration_since(now);
            if left.is_zero() {
                return Err(Failure::TimedOut);
            }
            (Exchange::kept(shared, kept), Some(left))
        }
        Limit::Idle(idle) => {
            let ended = Arc::new(AtomicBool::new(false));
            let agent = https::transfer_agent(&shared.origin, &shared.roots, idle, Arc::clone(&ended));
            (Exchange::new(agent, ended), None)
        }
    };
    if !job.arm(&exchange) || !exchange.begin() {
        return Err(Failure::TimedOut);
    }
    let url = shared.origin.url(&spec.path);
    let result = send(&exchange.agent, &url, spec, token, shared.identity(), left).and_then(|mut response| {
        let status = response.status().as_u16();
        let max = if (200..300).contains(&status) { spec.max_answer } else { MAX_ERROR_BODY };
        let retry_after = https::retry_after(&response);
        let ahead = match pushed_length(&response, spec.frame.is_some()) {
            Ok(ahead) => ahead,
            Err(why) => return Ok(Answer { framing: Some(why), ..Answer::new(status, retry_after, Vec::new()) }),
        };
        match https::read_body(&mut response, max + ahead) {
            Ok(body) if body.len() < ahead => {
                let why = "an answer shorter than the pushed part it names".to_owned();
                Ok(Answer { framing: Some(why), ..Answer::new(status, retry_after, Vec::new()) })
            }
            Ok(mut body) => {
                let rest = body.split_off(ahead);
                Ok(Answer { pushed: (ahead > 0).then_some(body), ..Answer::new(status, retry_after, rest) })
            }
            Err(https::BodyError::TooLarge(_)) if (200..300).contains(&status) => {
                Ok(Answer { too_large: true, ..Answer::new(status, retry_after, Vec::new()) })
            }
            Err(https::BodyError::Timeout) if (200..300).contains(&status) => {
                Err(ureq::Error::Timeout(ureq::Timeout::Global))
            }
            Err(why) if (200..300).contains(&status) => Err(ureq::Error::Io(std::io::Error::other(why.to_string()))),
            Err(_) => Ok(Answer::new(status, retry_after, Vec::new())),
        }
    });
    job.disarm();
    if result.is_err() || exchange.ended() {
        *kept = None;
    }
    result.map_err(|e| lost(shared, &exchange, e))
}

pub(crate) fn lost(shared: &Shared, exchange: &Exchange, e: ureq::Error) -> Failure {
    if exchange.ended() {
        return Failure::TimedOut;
    }
    unreachable(shared);
    match e {
        ureq::Error::Timeout(_) => Failure::TimedOut,
        e => Failure::Unreachable(e.to_string()),
    }
}

pub(crate) fn post_batch(
    shared: &Shared,
    exchange: &Exchange,
    batch: &[u8],
    token: &AccessToken,
    left: Duration,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let header = token.header();
    prepared(Some(left), shared.identity(), exchange.agent.post(shared.origin.url(batch::PATH)))
        .header("authorization", header.as_str())
        .header("content-type", batch::CONTENT_TYPE)
        .send(batch)
}

#[derive(Clone, Copy)]
struct Identity<'a> {
    build: Option<&'a str>,
    extensions: Option<&'a str>,
}

fn send(
    agent: &Agent,
    url: &str,
    spec: &Spec,
    token: &AccessToken,
    identity: Identity<'_>,
    left: Option<Duration>,
) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let header = token.header();
    let auth = header.as_str();
    let accept = "application/json, application/octet-stream";
    match (spec.method, &spec.body) {
        (Method::Get, _) => {
            prepared(left, identity, agent.get(url)).header("authorization", auth).header("accept", accept).call()
        }
        (Method::Delete, _) => {
            prepared(left, identity, agent.delete(url)).header("authorization", auth).header("accept", accept).call()
        }
        (Method::Post, None) => prepared(left, identity, agent.post(url)).header("authorization", auth).send_empty(),
        (Method::Put, None) => prepared(left, identity, agent.put(url)).header("authorization", auth).send_empty(),
        (Method::Post, Some((body, kind))) => {
            let request =
                prepared(left, identity, agent.post(url)).header("authorization", auth).header("content-type", *kind);
            match &spec.frame {
                Some(frame) => request.header(FRAME_HEADER, frame.as_str()).send(&body[..]),
                None => request.send(&body[..]),
            }
        }
        (Method::Put, Some((body, kind))) => prepared(left, identity, agent.put(url))
            .header("authorization", auth)
            .header("content-type", *kind)
            .send(&body[..]),
    }
}

fn prepared<B>(
    left: Option<Duration>,
    identity: Identity<'_>,
    request: ureq::RequestBuilder<B>,
) -> ureq::RequestBuilder<B> {
    let request = match left {
        Some(left) => {
            request.config().timeout_global(Some(left)).timeout_connect(Some(https::CONNECT_TIMEOUT.min(left))).build()
        }
        None => request,
    };
    with_identity(request, identity)
}

fn with_identity<B>(request: ureq::RequestBuilder<B>, identity: Identity<'_>) -> ureq::RequestBuilder<B> {
    let request = match identity.build {
        Some(value) => request.header(ssx_ridernet_proto::build::HEADER, value),
        None => request,
    };
    match identity.extensions {
        Some(value) => request.header(ssx_ridernet_proto::extensions::HEADER, value),
        None => request,
    }
}

fn pushed_length(response: &ureq::http::Response<ureq::Body>, framed: bool) -> Result<usize, String> {
    let mut lines = response.headers().get_all(PUSHED_HEADER).iter();
    match (lines.next(), lines.next()) {
        (None, _) => Ok(0),
        (Some(line), None) if framed => {
            Pushed::length(line.as_bytes()).ok_or_else(|| "a pushed part's length that does not read".to_owned())
        }
        (Some(_), None) => Err("a pushed part on the answer of a request that named no frame".to_owned()),
        _ => Err("more than one pushed part".to_owned()),
    }
}

fn unreachable(shared: &Shared) {
    let (now, spread) = (shared.backoff.now(), shared.backoff.spread());
    shared.link().unreachable(now, spread);
}

pub(crate) fn judge(shared: &Shared, answer: Answer) -> Result<Vec<u8>, Failure> {
    if let Some(why) = answer.framing {
        shared.link().reached();
        return Err(Failure::Malformed(why));
    }
    let said = ErrorAnswer::from_json(&answer.body);
    match answer.status {
        200..=299 => {
            shared.link().reached();
            if answer.too_large {
                return Err(Failure::Malformed("the answer is longer than the request takes".into()));
            }
            Ok(answer.body)
        }
        502 | 504 => {
            unreachable(shared);
            Err(Failure::Unreachable(format!("its proxy answered {}", answer.status)))
        }
        503 if said.is_err() => {
            unreachable(shared);
            Err(Failure::Unreachable("its proxy answered 503".into()))
        }
        status => {
            shared.link().reached();
            match said {
                Ok(said) if said.status() == status => {
                    if let Some(suspension) = &said.suspension {
                        shared.tokens.suspended(suspension);
                    }
                    Err(Failure::Refused { status, answer: said, retry_after: answer.retry_after })
                }
                Ok(said) => Err(Failure::Malformed(format!("HTTP {status} with the code {}", said.code))),
                Err(e) => Err(Failure::Malformed(format!(
                    "HTTP {status} without the service's error answer ({})",
                    ssx_core::text::shown_max(&e.to_string(), 200)
                ))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Unreached(AtomicUsize);

    impl TokenSource for Unreached {
        fn signed_in(&self) -> bool {
            true
        }
        fn access_token(&self, _: TokenRequest) -> Result<AccessToken, TokenError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(TokenError::Unavailable("the account server cannot be reached".into()))
        }
    }

    #[test]
    fn a_request_out_of_time_asks_for_no_token_and_leaves_the_link() {
        let tokens = Arc::new(Unreached(AtomicUsize::new(0)));
        let shared = Shared {
            origin: Origin::parse("http://127.0.0.1:9").expect("an origin"),
            roots: None,
            timeout: REQUEST_TIMEOUT,
            tokens: tokens.clone(),
            link: Mutex::new(Link::new(true)),
            backoff: Backoff::default(),
            transfers: AtomicUsize::new(0),
            arrived: Mutex::default(),
            build: None,
            extensions: None,
        };
        let now = Instant::now();
        assert_eq!(access_token(&shared, true, now).err(), Some(Failure::TimedOut));
        assert_eq!((tokens.0.load(Ordering::SeqCst), shared.link().state()), (0, State::Connecting));
        assert!(matches!(access_token(&shared, true, now + Duration::from_secs(10)), Err(Failure::Unreachable(_))));
        assert_eq!(tokens.0.load(Ordering::SeqCst), 1);
        assert!(matches!(shared.link().state(), State::Unreachable { .. }));
    }

    struct Late;

    impl TokenSource for Late {
        fn signed_in(&self) -> bool {
            true
        }
        fn access_token(&self, _: TokenRequest) -> Result<AccessToken, TokenError> {
            Err(TokenError::TimedOut)
        }
    }

    #[test]
    fn a_source_out_of_time_ends_the_request_out_of_time_and_leaves_the_link() {
        let shared = Shared {
            origin: Origin::parse("http://127.0.0.1:9").expect("an origin"),
            roots: None,
            timeout: REQUEST_TIMEOUT,
            tokens: Arc::new(Late),
            link: Mutex::new(Link::new(true)),
            backoff: Backoff::default(),
            transfers: AtomicUsize::new(0),
            arrived: Mutex::default(),
            build: None,
            extensions: None,
        };
        let until = Instant::now() + Duration::from_secs(10);
        for fresh in [false, true] {
            assert_eq!(access_token(&shared, fresh, until).err(), Some(Failure::TimedOut), "not an outage");
            assert_eq!(shared.link().state(), State::Connecting, "the link as it is");
        }
    }

    #[derive(Default)]
    struct Told(Mutex<Vec<ssx_ridernet_proto::Suspension>>);

    impl TokenSource for Told {
        fn signed_in(&self) -> bool {
            true
        }
        fn access_token(&self, _: TokenRequest) -> Result<AccessToken, TokenError> {
            Err(TokenError::TimedOut)
        }
        fn suspended(&self, suspension: &ssx_ridernet_proto::Suspension) {
            self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(suspension.clone());
        }
    }

    #[test]
    fn a_suspended_accounts_refusal_tells_the_session_its_suspension() {
        let tokens = Arc::new(Told::default());
        let shared = Shared {
            origin: Origin::parse("http://127.0.0.1:9").expect("an origin"),
            roots: None,
            timeout: REQUEST_TIMEOUT,
            tokens: tokens.clone(),
            link: Mutex::new(Link::new(true)),
            backoff: Backoff::default(),
            transfers: AtomicUsize::new(0),
            arrived: Mutex::default(),
            build: None,
            extensions: None,
        };
        let answer = |said: ErrorAnswer| Answer {
            status: said.status(),
            retry_after: None,
            body: said.to_json().expect("writes"),
            too_large: false,
            pushed: None,
            framing: None,
        };
        let suspension = ssx_ridernet_proto::Suspension { reason: "boards".into(), until: Some(1_798_859_045) };
        let banned = ErrorAnswer::suspended(suspension.clone(), "the account is suspended");
        assert!(matches!(judge(&shared, answer(banned)), Err(Failure::Refused { status: 422, .. })));
        let other = ErrorAnswer::new(ssx_ridernet_proto::Refusal::Forbidden, "muted");
        assert!(matches!(judge(&shared, answer(other)), Err(Failure::Refused { status: 403, .. })));
        assert_eq!(*tokens.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner), [suspension]);
    }
}
