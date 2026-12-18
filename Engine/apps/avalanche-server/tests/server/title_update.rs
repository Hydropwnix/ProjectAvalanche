use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use avalanche_server::{ServerOptions, ServerThread};
use ssx_net_join::browse::{JoinRequest as TaskRequest, JoinTask, ResourceJoin, ServerAddress, TitleUpdateBlock};
use ssx_net_join::{JoinFailure, JoinParams, KnownServers, PlayerIdentity, join};
use ssx_net_proto::info::ServerInfo;
use ssx_net_proto::join::{CHALLENGE_SIZE, JoinAnswer, JoinRequest, RefusalCode};
use ssx_net_proto::keys::{PlayerSecret, ReplySecret};
use ssx_net_proto::{API_LEVEL, PROTOCOL_VERSION, TitleUpdate, TitleUpdateMismatch, build_id};
use zeroize::Zeroizing;

use crate::common::{LOCAL, get, player_content, post, temp_dir};

fn from(c: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(127, 0, 9, c))
}

fn tu(version: u32, byte: u8) -> TitleUpdate {
    TitleUpdate::new(version, [byte; 32]).expect("not 0")
}

fn server(state: Option<TitleUpdate>) -> ServerThread {
    let mut config = crate::common::defaults();
    config.bind = Ipv4Addr::LOCALHOST.into();
    config.port = 0;
    let options = ServerOptions {
        config,
        data_dir: temp_dir("title-update-data"),
        console: false,
        logging: false,
        log_to_file: false,
        signals: false,
        conditions: None,
        relay_rates: None,
        extend: Some(Box::new(move |app| {
            app.insert_resource(avalanche_server::title_update::Stated(state));
        })),
        rules: avalanche_server::rules::RulesSource::Unchecked,
    };
    avalanche_server::spawn(options).expect("the server starts")
}

fn info(addr: SocketAddr) -> ServerInfo {
    let (status, body) = get(addr, LOCAL, "/info");
    assert_eq!(status, 200);
    ServerInfo::from_json(&body).expect("/info reads")
}

fn joins(addr: SocketAddr, state: Option<TitleUpdate>) -> Result<(), JoinFailure> {
    let home = temp_dir("title-update-player");
    let identity = PlayerIdentity::load_or_create(&home).expect("identity");
    let mut known = KnownServers::load(&home).expect("known servers");
    let content = ssx_net_proto::join::JoinContent { title_update: state, ..player_content(addr) };
    join(addr, &identity, &mut known, &JoinParams { name: "Moby", password: b"", cancel: None, content }).map(|_| ())
}

fn by_hand(server: &ServerThread, local: IpAddr, state: Option<TitleUpdate>) -> JoinAnswer {
    let addr = server.started.addr;
    let (status, challenge) = get(addr, local, "/challenge");
    assert_eq!(status, 200);
    let challenge: [u8; CHALLENGE_SIZE] = challenge.try_into().expect("40 bytes");
    let (player, reply) = (PlayerSecret::generate(), ReplySecret::generate());
    let request = JoinRequest {
        protocol_version: PROTOCOL_VERSION,
        api_level: API_LEVEL,
        reply: reply.public(),
        challenge,
        player: player.public(),
        server_addr: addr,
        name: "Elise".into(),
        build: build_id().into(),
        password: Zeroizing::new(Vec::new()),
        content: ssx_net_proto::join::JoinContent { title_update: state, ..player_content(addr) },
    };
    let (status, body) =
        post(addr, local, "/join", &request.seal(&server.started.identity_key, &player).expect("seal"));
    assert_eq!(status, 200, "a sealed answer: {}", String::from_utf8_lossy(&body));
    JoinAnswer::open(&body, &reply).expect("the answer opens")
}

fn refused_with(answer: &JoinAnswer) -> Option<TitleUpdateMismatch> {
    match answer {
        JoinAnswer::Refused(r) if r.code == RefusalCode::TitleUpdate => r.title_update.as_deref().copied(),
        _ => None,
    }
}

#[test]
fn a_server_with_a_title_update_takes_its_players_only() {
    let a = tu(0x0302, 0xA1);
    let s = server(Some(a));
    let addr = s.started.addr;
    assert_eq!(info(addr).title_update, Some(a));
    joins(addr, Some(a)).expect("the server's own update joins");
    match joins(addr, None) {
        Err(JoinFailure::TitleUpdate(m)) => assert_eq!((m.server, m.client), (Some(a), None)),
        other => panic!("{other:?}"),
    }
    for (n, state) in [None, Some(tu(0x0302, 0xB2)), Some(tu(0x0102, 0xA1))].into_iter().enumerate() {
        let answer = by_hand(&s, from(n as u8 + 1), state);
        assert_eq!(refused_with(&answer), Some(TitleUpdateMismatch { server: Some(a), client: state }), "{answer:?}");
    }
    assert!(matches!(by_hand(&s, from(9), Some(a)), JoinAnswer::Accepted(_)), "by hand with the server's update");
    s.stop();
    s.join().expect("stops");
}

#[test]
fn a_server_without_a_title_update_takes_no_patched_player() {
    let a = tu(0x0302, 0xA1);
    let s = server(None);
    let addr = s.started.addr;
    assert_eq!(info(addr).title_update, None);
    joins(addr, None).expect("no update joins");
    assert!(
        matches!(joins(addr, Some(a)), Err(JoinFailure::TitleUpdate(m)) if m.server.is_none() && m.client == Some(a))
    );
    let answer = by_hand(&s, from(20), Some(a));
    assert_eq!(refused_with(&answer), Some(TitleUpdateMismatch { server: None, client: Some(a) }), "{answer:?}");
    s.stop();
    s.join().expect("stops");
}

#[test]
fn the_join_task_says_why_before_it_fetches() {
    let a = tu(0x0302, 0xA1);
    let s = server(Some(a));
    let addr = s.started.addr;
    let task = |source: ssx_net_join::browse::TitleUpdateSource| {
        let home = temp_dir("title-update-task");
        let req = TaskRequest {
            address: ServerAddress::parse(&addr.to_string(), None).expect("an address"),
            name: "Mac".into(),
            password: Zeroizing::new(Vec::new()),
            app_dir: home.clone(),
            title_update: source,
        };
        let t = JoinTask::spawn(req, None, ResourceJoin::without_content(home.join("cache"))).expect("the thread");
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(answer) = t.poll() {
                break answer.err();
            }
            assert!(Instant::now() < end, "the join task never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let none = task(Box::new(|| Ok(None))).expect("refused");
    assert_eq!(
        none.title_update,
        Some(TitleUpdateBlock::Mismatch(TitleUpdateMismatch { server: Some(a), client: None }))
    );
    assert_eq!(none.refusal, None, "said from /info, not asked");
    let damaged = task(Box::new(|| Err("data/x.lua is not its patch0.big's member".into()))).expect("refused");
    assert!(matches!(&damaged.title_update, Some(TitleUpdateBlock::Damaged(w)) if w.contains("x.lua")), "{damaged:?}");
    assert!(task(Box::new(move || Ok(Some(a)))).is_none(), "the server's update joins");
    s.stop();
    s.join().expect("stops");
}
