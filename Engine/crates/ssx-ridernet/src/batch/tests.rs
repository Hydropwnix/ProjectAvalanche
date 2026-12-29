use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ssx_ridernet_proto::batch::{self, MAX_ENTRIES, Record, read_entries};
use ssx_ridernet_proto::notifications::Frame;
use ssx_ridernet_proto::online::{ConnectionState, Online, OnlineError, RequestId, Status};
use ssx_ridernet_proto::{ErrorAnswer, LiveEventsError, Refusal};

use crate::{AccessToken, Client, Failure, Handle, Method, Options, TokenError, TokenRequest, TokenSource};

#[derive(Default)]
struct Tokens(AtomicUsize);

impl TokenSource for Tokens {
    fn signed_in(&self) -> bool {
        true
    }
    fn access_token(&self, request: TokenRequest) -> Result<AccessToken, TokenError> {
        let fresh = self.0.fetch_add(usize::from(request.fresh), Ordering::SeqCst) + usize::from(request.fresh);
        AccessToken::new(format!("token.{fresh}")).ok_or(TokenError::SignedOut)
    }
}

#[derive(Debug)]
struct Seen {
    connection: usize,
    head: String,
    body: Vec<u8>,
}

impl Seen {
    fn path(&self) -> &str {
        self.head.split(' ').nth(1).unwrap_or_default()
    }

    fn commands(&self) -> Vec<(String, Option<String>, String)> {
        assert_eq!(self.path(), batch::PATH, "{self:?}");
        assert!(self.head.contains("content-type: application/octet-stream"), "{}", self.head);
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).expect("text");
        let entries = read_entries(&self.body).expect("a batch the service reads");
        entries.iter().map(|e| (e.path.to_owned(), e.frame.map(str::to_owned), text(e.body))).collect()
    }

    fn bodies(&self) -> Vec<String> {
        self.commands().into_iter().map(|(_, _, body)| body).collect()
    }
}

enum Say {
    Bytes(Vec<u8>),
    Next,
    Close,
}

struct Server {
    origin: String,
    seen: Receiver<Seen>,
    say: Sender<Say>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let origin = format!("http://{}", listener.local_addr().expect("its address"));
        let ((seen_tx, seen), (say, told)) = (channel(), channel());
        std::thread::spawn(move || {
            for connection in 0.. {
                let Ok((mut stream, _)) = listener.accept() else { return };
                while let Some((head, body)) = read_request(&mut stream) {
                    if seen_tx.send(Seen { connection, head, body }).is_err() {
                        return;
                    }
                    loop {
                        match told.recv() {
                            Ok(Say::Bytes(bytes)) => drop(stream.write_all(&bytes)),
                            Ok(Say::Next) => break,
                            Ok(Say::Close) => drop(stream.shutdown(std::net::Shutdown::Both)),
                            Err(_) => return,
                        }
                    }
                }
            }
        });
        Self { origin, seen, say }
    }

    fn seen(&self) -> Seen {
        self.seen.recv_timeout(LIMIT).expect("a request")
    }

    fn bytes(&self, bytes: impl Into<Vec<u8>>) {
        self.say.send(Say::Bytes(bytes.into())).expect("the server runs");
    }

    fn next(&self) {
        self.say.send(Say::Next).expect("the server runs");
    }

    fn close(&self) {
        self.say.send(Say::Close).expect("the server runs");
        self.next();
    }

    fn answer(&self, status: u16, headers: &str, body: &[u8]) {
        let head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\n{headers}\r\n", body.len());
        self.bytes([head.as_bytes(), body].concat());
        self.next();
    }

    fn begin(&self) {
        let head = "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ntransfer-encoding: chunked\r\n\r\n";
        self.bytes(head);
    }

    fn chunk(&self, bytes: &[u8]) {
        self.bytes([format!("{:x}\r\n", bytes.len()).as_bytes(), bytes, b"\r\n"].concat());
    }

    fn record(&self, status: u16, pushed: &[u8], body: &[u8]) {
        self.chunk(&record(status, pushed, body));
    }

    fn end(&self) {
        self.bytes("0\r\n\r\n");
        self.next();
    }
}

fn record(status: u16, pushed: &[u8], body: &[u8]) -> Vec<u8> {
    let head = Record { status, retry_after: None, pushed: pushed.len(), body: body.len() }.head();
    [head.as_bytes(), pushed, body].concat()
}

fn read_request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let (mut read, mut chunk) = (Vec::new(), [0u8; 4096]);
    let mut more = |read: &mut Vec<u8>| {
        let n = stream.read(&mut chunk).unwrap_or(0);
        read.extend_from_slice(&chunk[..n]);
        n > 0
    };
    let end = loop {
        if let Some(end) = read.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        if !more(&mut read) {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&read[..end]).into_owned();
    let line = head.lines().next().unwrap_or_default().to_owned();
    let head = format!("{line}\n{}", head.to_ascii_lowercase());
    let length = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok());
    while read.len() < end + 4 + length.unwrap_or(0) {
        if !more(&mut read) {
            return None;
        }
    }
    Some((head, read[end + 4..].to_vec()))
}

const LIMIT: Duration = Duration::from_secs(10);
const COMMAND: &str = "/v1/liveevents/subscribeToEvent";
const OTHER: &str = "/v1/activityfeed/peekWhileOut";
const LOGOUT: &str = "/v1/authentication/logout";

fn client(server: &Server, options: Options) -> Client {
    Client::with_options(&server.origin, Arc::new(Tokens::default()), options).expect("a client")
}

fn quick() -> Options {
    Options { first_wait: Duration::from_millis(100), max_wait: Duration::from_millis(100), ..Options::default() }
}

fn send(client: &mut Client, path: &'static str, body: &str) -> RequestId {
    client.send(path, body.as_bytes().to_vec(), 10_000)
}

fn end_of(client: &mut Client, id: RequestId) -> Result<String, OnlineError> {
    let until = Instant::now() + LIMIT;
    loop {
        if let Status::Ready(outcome) = Online::poll(client, id) {
            return outcome.map(|body| String::from_utf8(body).expect("text"));
        }
        assert!(Instant::now() < until, "no end within {LIMIT:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn ok(body: &str) -> Result<String, OnlineError> {
    Ok(body.to_owned())
}

fn error_answer(refusal: ErrorAnswer) -> Vec<u8> {
    refusal.to_json().expect("an error answer")
}

#[test]
fn a_command_goes_at_once_and_what_waits_goes_together_each_with_its_own_answer() {
    let server = Server::start();
    let mut client = client(&server, Options::default());
    client.set_frame(Frame { connection: 5, ack: 9 });
    let first = send(&mut client, COMMAND, "{\"n\":0}");
    let seen = server.seen();
    assert_eq!((seen.path(), &seen.body[..]), (COMMAND, &b"{\"n\":0}"[..]), "alone, at its own path");
    assert!(!client.unsent(first));
    let second = send(&mut client, OTHER, "{\"n\":1}");
    client.set_frame(Frame::default());
    let third = send(&mut client, COMMAND, "{\"n\":2}");
    let fourth = send(&mut client, COMMAND, "{\"n\":2}");
    assert!(client.unsent(second) && client.unsent(fourth));
    server.answer(200, "", b"zero");
    assert_eq!(end_of(&mut client, first), ok("zero"));
    let seen = server.seen();
    let command = |path: &str, frame: Option<&str>, body: &str| (path.into(), frame.map(Into::into), body.into());
    assert_eq!(
        seen.commands(),
        [
            command(OTHER, Some("5 9"), "{\"n\":1}"),
            command(COMMAND, None, "{\"n\":2}"),
            command(COMMAND, None, "{\"n\":2}")
        ]
    );
    assert!(!client.unsent(second) && !client.unsent(fourth), "sent");
    assert_eq!(seen.connection, 0, "on the same connection");
    server.begin();
    server.record(200, b"", b"one");
    assert_eq!(end_of(&mut client, second), ok("one"));
    assert_eq!(Online::poll(&mut client, third), Status::Pending);
    let full = error_answer(ErrorAnswer::new(LiveEventsError::EventFull, "full"));
    for piece in record(422, b"", &full).chunks(7) {
        server.chunk(piece);
    }
    match end_of(&mut client, third) {
        Err(OnlineError::Refused(answer)) => assert_eq!(answer.code, LiveEventsError::EventFull.into()),
        other => panic!("{other:?}"),
    }
    server.record(200, b"", b"three");
    assert_eq!(end_of(&mut client, fourth), ok("three"));
    server.end();
    let last = send(&mut client, COMMAND, "{}");
    let seen = server.seen();
    assert_eq!((seen.path(), seen.connection), (COMMAND, 0));
    server.answer(200, "", b"last");
    assert_eq!(end_of(&mut client, last), ok("last"));
    assert_eq!((client.in_flight(), Online::state(&client)), (0, ConnectionState::Online));
}

#[test]
fn what_is_no_command_goes_alone_in_its_place_and_a_logout_ends_its_batch() {
    let server = Server::start();
    let mut client = client(&server, Options::default());
    let first = send(&mut client, COMMAND, "0");
    server.seen();
    let mut ids = vec![send(&mut client, COMMAND, "1"), send(&mut client, COMMAND, "2")];
    let delete = client.submit_bytes(Method::Delete, "/v1/me", None, 0);
    ids.push(send(&mut client, COMMAND, "3"));
    ids.push(send(&mut client, "/v1/notifications", "4"));
    ids.push(send(&mut client, COMMAND, "5"));
    ids.push(send(&mut client, LOGOUT, "6"));
    ids.push(send(&mut client, COMMAND, "7"));
    ids.push(send(&mut client, COMMAND, "8"));
    server.answer(200, "", b"");
    let expect: [(&str, &[&str]); 6] = [
        (batch::PATH, &["1", "2"]),
        ("/v1/me", &[]),
        (COMMAND, &["3"]),
        ("/v1/notifications", &["4"]),
        (batch::PATH, &["5", "6"]),
        (batch::PATH, &["7", "8"]),
    ];
    for (path, bodies) in expect {
        let seen = server.seen();
        assert_eq!(seen.path(), path);
        if path == batch::PATH {
            assert_eq!(seen.bodies(), bodies);
            server.begin();
            for body in bodies {
                server.record(200, b"", body.as_bytes());
            }
            server.end();
        } else {
            assert_eq!(String::from_utf8(seen.body).expect("text"), bodies.concat());
            server.answer(200, "", bodies.concat().as_bytes());
        }
    }
    assert_eq!(end_of(&mut client, first), ok(""));
    for (id, body) in ids.into_iter().zip(["1", "2", "3", "4", "5", "6", "7", "8"]) {
        assert_eq!(end_of(&mut client, id), ok(body));
    }
    assert_eq!(wait(delete), Ok(Vec::new()));
}

fn wait<R: Send + 'static>(mut handle: Handle<R>) -> Result<R, Failure> {
    let until = Instant::now() + LIMIT;
    loop {
        if let Some(outcome) = handle.poll() {
            return outcome;
        }
        assert!(Instant::now() < until, "no end within {LIMIT:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_request_s_time_runs_from_its_sending() {
    let server = Server::start();
    let mut client = client(&server, quick());
    let three = |client: &mut Client, ms: u32| -> Vec<RequestId> {
        let first = client.send(COMMAND, b"0".to_vec(), ms);
        assert_eq!(server.seen().path(), COMMAND);
        let rest = ["1", "2"].map(|n| client.send(COMMAND, n.into(), ms));
        [&[first], &rest[..]].concat()
    };
    let ids = three(&mut client, 1_000);
    let pause = || std::thread::sleep(Duration::from_millis(700));
    pause();
    assert!(ids[1..].iter().all(|id| client.unsent(*id)));
    server.answer(200, "", b"0");
    assert_eq!(server.seen().bodies(), ["1", "2"]);
    pause();
    assert!(ids[1..].iter().all(|id| Online::poll(&mut client, *id) == Status::Pending));
    server.begin();
    server.record(200, b"", b"1");
    server.record(200, b"", b"2");
    server.end();
    for (id, body) in ids.into_iter().zip(["0", "1", "2"]) {
        assert_eq!(end_of(&mut client, id), ok(body));
    }
    let ids = three(&mut client, 500);
    server.answer(200, "", b"0");
    server.seen();
    let sent = Instant::now();
    server.begin();
    server.record(200, b"", b"1");
    let ends: Vec<_> = ids.into_iter().map(|id| end_of(&mut client, id)).collect();
    assert_eq!(ends, [ok("0"), ok("1"), Err(OnlineError::TimedOut)]);
    assert!(sent.elapsed() > Duration::from_millis(400), "{:?}", sent.elapsed());
    let until = Instant::now() + LIMIT;
    while Online::state(&client) != ConnectionState::Unreachable {
        assert!(Instant::now() < until, "the link is as it was");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn what_waits_is_bounded_by_its_bytes_alone() {
    assert_eq!(Options::default().send_buffer, 0x4_0000, "the console's send buffer");
    let server = Server::start();
    let mut client = client(&server, Options::default());
    let first = send(&mut client, COMMAND, "first");
    server.seen();
    let count = MAX_ENTRIES + 476;
    let ids: Vec<_> = (0..count).map(|n| send(&mut client, COMMAND, &n.to_string())).collect();
    let waiting: usize = (0..count).map(|n| batch::entry_bytes(COMMAND, None, n.to_string().len())).sum();
    let left = 0x4_0000 - waiting;
    let body = "x".repeat(left - (batch::entry_bytes(COMMAND, None, left - 8) - (left - 8)));
    assert_eq!(batch::entry_bytes(COMMAND, None, body.len()), left);
    let large = send(&mut client, OTHER, &format!("{body}{}", " ".repeat(COMMAND.len() - OTHER.len() + 1)));
    assert_eq!(Online::poll(&mut client, large), Status::Ready(Err(OnlineError::SendFailed)));
    let fits = send(&mut client, COMMAND, &body);
    let over = send(&mut client, COMMAND, "");
    assert_eq!(Online::poll(&mut client, over), Status::Ready(Err(OnlineError::SendFailed)));
    client.cancel(fits);
    let again = send(&mut client, COMMAND, "again");
    assert_eq!((Online::poll(&mut client, again), client.unsent(again)), (Status::Pending, true));
    server.answer(200, "", b"");
    let mut bodies = Vec::new();
    for _ in 0..2 {
        let batch = server.seen().bodies();
        server.begin();
        let records: Vec<u8> = batch.iter().flat_map(|body| record(200, b"", body.as_bytes())).collect();
        server.chunk(&records);
        server.end();
        bodies.push(batch.len());
        for body in batch {
            let id = body.parse::<usize>().map_or(again, |n| ids[n]);
            assert_eq!(end_of(&mut client, id), ok(&body));
        }
    }
    assert_eq!(bodies, [MAX_ENTRIES, 477]);
    assert_eq!((end_of(&mut client, first), client.in_flight()), (ok(""), 0));
}

fn batched(server: &Server, client: &mut Client, n: usize) -> (Vec<RequestId>, Seen) {
    let first = send(client, COMMAND, "first");
    server.seen();
    let ids = (0..n).map(|n| send(client, COMMAND, &n.to_string())).collect();
    server.answer(200, "", b"");
    assert_eq!(end_of(client, first), ok(""));
    let seen = server.seen();
    assert_eq!(seen.bodies().len(), n);
    (ids, seen)
}

#[test]
fn a_command_let_go_leaves_the_others_their_answers_and_the_last_ends_the_exchange() {
    let server = Server::start();
    let mut client = client(&server, Options::default());
    let (ids, _) = batched(&server, &mut client, 4);
    server.begin();
    server.record(200, b"", b"0");
    assert_eq!(end_of(&mut client, ids[0]), ok("0"));
    client.cancel(ids[1]);
    server.record(200, b"", b"1");
    server.record(200, b"", b"2");
    assert_eq!(end_of(&mut client, ids[2]), ok("2"));
    assert_eq!(Online::poll(&mut client, ids[1]), Status::Ready(Err(OnlineError::UnknownRequest)));
    client.cancel(ids[3]);
    let next = send(&mut client, OTHER, "next");
    server.close();
    let seen = server.seen();
    assert_eq!((seen.path(), seen.connection), (OTHER, 1));
    server.answer(200, "", b"next");
    assert_eq!(end_of(&mut client, next), ok("next"));
    assert_eq!(Online::state(&client), ConnectionState::Online, "a cancel tells nothing of the service");
}

#[test]
fn an_answer_waits_for_every_part_that_came_before_it() {
    let server = Server::start();
    let mut client = client(&server, Options::default());
    client.set_frame(Frame { connection: 5, ack: 9 });
    let (ids, _) = batched(&server, &mut client, 4);
    server.begin();
    server.record(200, b"", b"0");
    server.record(200, b"part 1", b"1");
    server.record(200, b"", b"2");
    server.record(200, b"part 3", b"3");
    server.end();
    client.cancel(ids[1]);
    assert_eq!(end_of(&mut client, ids[0]), ok("0"), "nothing came before it");
    let next = send(&mut client, COMMAND, "next");
    server.seen();
    for id in &ids[2..] {
        assert_eq!(Online::poll(&mut client, *id), Status::Pending, "not before the parts were taken");
    }
    assert_eq!(client.take_pushed(), [b"part 1".to_vec(), b"part 3".to_vec()]);
    assert_eq!((end_of(&mut client, ids[2]), end_of(&mut client, ids[3])), (ok("2"), ok("3")));
    server.answer(200, "ridernet-pushed: 6\r\n", b"part 4next");
    let until = Instant::now() + LIMIT;
    let mut parts = Vec::new();
    while parts.is_empty() {
        assert_eq!(Online::poll(&mut client, next), Status::Pending);
        parts = client.take_pushed();
        assert!(Instant::now() < until);
    }
    assert_eq!((parts, end_of(&mut client, next)), (vec![b"part 4".to_vec()], ok("next")));
}

#[test]
fn commands_refused_for_the_token_go_once_more_with_a_fresh_one() {
    let refused = error_answer(ErrorAnswer::new(Refusal::Unauthorized, "the token is not valid"));
    let server = Server::start();
    let mut client = client(&server, Options::default());
    let (ids, seen) = batched(&server, &mut client, 3);
    assert!(seen.head.contains("authorization: bearer token.0"), "{}", seen.head);
    server.begin();
    server.record(200, b"", b"0");
    server.record(401, b"", &refused);
    server.record(401, b"", &refused);
    server.end();
    let seen = server.seen();
    assert!(seen.head.contains("authorization: bearer token.1"), "{}", seen.head);
    assert_eq!(seen.bodies(), ["1", "2"]);
    server.begin();
    server.record(200, b"", b"1");
    server.record(401, b"", &refused);
    server.end();
    assert_eq!((end_of(&mut client, ids[0]), end_of(&mut client, ids[1])), (ok("0"), ok("1")));
    let end = end_of(&mut client, ids[2]);
    assert!(matches!(&end, Err(OnlineError::Refused(answer)) if answer.status() == 401), "{end:?}");
    let (ids, _) = batched(&server, &mut client, 2);
    server.answer(401, "", &refused);
    let seen = server.seen();
    assert_eq!((seen.head.contains("bearer token.2"), seen.bodies()), (true, vec!["0".into(), "1".into()]));
    server.answer(401, "", &refused);
    for id in ids {
        let end = end_of(&mut client, id);
        assert!(matches!(&end, Err(OnlineError::Refused(answer)) if answer.status() == 401), "{end:?}");
    }
    assert_eq!(Online::state(&client), ConnectionState::Online);
}

#[test]
fn a_service_that_does_not_know_batches_gets_one_request_each() {
    let server = Server::start();
    let mut client = client(&server, quick());
    let unknown = error_answer(ErrorAnswer::new(Refusal::NotFound, "no such path"));
    let (mut ids, _) = batched(&server, &mut client, 3);
    ids.push(send(&mut client, COMMAND, "3"));
    server.answer(404, "", &unknown);
    for n in ["0", "1", "2", "3"] {
        let seen = server.seen();
        assert_eq!((seen.path(), &seen.body[..]), (COMMAND, n.as_bytes()), "in their order");
        server.answer(200, "", n.as_bytes());
    }
    for (id, n) in ids.into_iter().zip(["0", "1", "2", "3"]) {
        assert_eq!(end_of(&mut client, id), ok(n));
    }
    let lost = send(&mut client, COMMAND, "lost");
    server.seen();
    server.answer(502, "", b"<html>");
    assert_eq!(end_of(&mut client, lost), Err(OnlineError::Offline));
    std::thread::sleep(Duration::from_millis(300));
    let (ids, _) = batched(&server, &mut client, 2);
    server.begin();
    server.record(200, b"", b"0");
    server.record(200, b"", b"1");
    server.end();
    assert_eq!((end_of(&mut client, ids[0]), end_of(&mut client, ids[1])), (ok("0"), ok("1")));
}

#[test]
fn a_batch_refused_whole_is_each_command_s_refusal() {
    let server = Server::start();
    let client = client(&server, quick());
    let limited = error_answer(ErrorAnswer::new(Refusal::RateLimited, "too many requests"));
    let submit = |body: &str| client.submit_json_bytes(COMMAND, body.into(), 16, LIMIT);
    let refusals: [(u16, &[u8], ConnectionState); 3] = [
        (429, &limited, ConnectionState::Online),
        (200, b"<html>", ConnectionState::Online),
        (502, b"<html>", ConnectionState::Unreachable),
    ];
    for (status, body, state) in refusals {
        let first = submit("first");
        server.seen();
        let rest = [submit("a"), submit("b")];
        server.answer(200, "", b"");
        assert_eq!(wait(first), Ok(Vec::new()));
        server.seen();
        server.answer(status, "retry-after: 7\r\n", body);
        for handle in rest {
            let failure = wait(handle).expect_err("no answer");
            match status {
                429 => assert!(matches!(failure, Failure::Refused { status: 429, retry_after: Some(7), .. })),
                200 => assert!(matches!(failure, Failure::Malformed(_)), "{failure:?}"),
                _ => assert!(matches!(failure, Failure::Unreachable(_)), "{failure:?}"),
            }
        }
        assert_eq!(Online::state(&client), state, "after a {status}");
    }
}

fn first_and(server: &Server, client: &Client, n: u8) -> Vec<Handle<Vec<u8>>> {
    let submit = |n: u8| client.submit_json_bytes(COMMAND, vec![b'0' + n], 16, LIMIT);
    let first = submit(0);
    server.seen();
    std::iter::once(first).chain((1..=n).map(submit)).collect()
}

#[test]
fn a_stream_that_breaks_off_or_does_not_read_ends_the_rest_alone() {
    let long = record(200, b"", &[b'x'; 17]);
    let above = [b"200 0 0 ".as_slice(), &[b'9'; 40]].concat();
    let malformed: [&[u8]; 5] = [b"200 0 0\n", b"0 0 0 0\n", b"\n", b"200 0 1689601 0\n", &above];
    for bad in malformed {
        let server = Server::start();
        let client = client(&server, quick());
        let handles = first_and(&server, &client, 4);
        server.answer(200, "", b"");
        server.seen();
        server.begin();
        server.chunk(&long);
        server.record(200, b"part", b"{}");
        server.record(200, b"", b"3");
        server.chunk(bad);
        let mut ends: Vec<_> = handles.into_iter().map(wait).collect();
        let shown = String::from_utf8_lossy(bad).into_owned();
        assert!(matches!(ends.pop(), Some(Err(Failure::Malformed(_)))), "{shown:?}");
        assert_eq!((ends.pop(), ends.remove(0)), (Some(Ok(b"3".to_vec())), Ok(Vec::new())));
        assert!(ends.iter().all(|end| matches!(end, Err(Failure::Malformed(_)))), "{ends:?}");
        assert_eq!(Online::state(&client), ConnectionState::Online, "the service answered");
    }
    let whole = record(200, b"part", b"body");
    for cut in [0, 5, whole.len() - 6, whole.len() - 1, usize::MAX] {
        let server = Server::start();
        let client = client(&server, quick());
        let handles = first_and(&server, &client, 3);
        server.answer(200, "", b"");
        server.seen();
        server.begin();
        server.record(200, b"", b"1");
        match cut {
            usize::MAX => server.end(),
            cut => {
                server.chunk(&whole[..cut.max(1)]);
                server.close();
            }
        }
        let ends: Vec<_> = handles.into_iter().map(wait).collect();
        assert_eq!(ends[..2], [Ok(Vec::new()), Ok(b"1".to_vec())]);
        if cut == usize::MAX {
            assert!(ends[2..].iter().all(|end| matches!(end, Err(Failure::Malformed(_)))), "{ends:?}");
            assert_eq!(Online::state(&client), ConnectionState::Online);
        } else {
            assert!(ends[2..].iter().all(|end| matches!(end, Err(Failure::Unreachable(_)))), "{cut}: {ends:?}");
            assert_eq!(Online::state(&client), ConnectionState::Unreachable);
        }
    }
}

#[test]
fn what_waits_still_goes_when_the_client_is_dropped() {
    let server = Server::start();
    let client = client(&server, Options::default());
    let handles = first_and(&server, &client, 2);
    drop(client);
    server.answer(200, "", b"0");
    assert_eq!(server.seen().bodies(), ["1", "2"]);
    server.begin();
    server.record(200, b"", b"1");
    server.record(200, b"", b"2");
    server.end();
    let ends: Vec<_> = handles.into_iter().map(wait).collect();
    assert_eq!(ends, [Ok(b"0".to_vec()), Ok(b"1".to_vec()), Ok(b"2".to_vec())]);
}
