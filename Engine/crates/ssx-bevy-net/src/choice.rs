use std::time::{Duration, Instant};

use bevy::prelude::*;
use ssx_net::ClientRoster;
use ssx_net::client::ScriptSend;
use ssx_net_proto::{InstanceState, PlayerStatus};
use ssx_ui::game::fe::ava::spectate::{Entry, Part, offer, say};

use super::round::Rounds;
use super::session::NetSession;
use ssx_bevy_shell::shell::live::{LiveLevel, LiveSession};
use ssx_bevy_ui::GameUiRes;

// PORT(choice): 3 s for the server to make the player a spectator (`ssx_net_proto::watch`: a server that does not know
// the choice does not answer it); tuning: a round trip and the frames either side of it, many times over. The original
// has no spectator.
const ANSWER: Duration = Duration::from_secs(3);

/// The player's own choice to watch, as told to the server.
#[derive(Resource, Default)]
pub struct Choice {
    watches: bool,
    asked: Option<Instant>,
}

/// What the pause menu offers a player of this status.
fn part(watches: bool, status: Option<PlayerStatus>, round: Option<InstanceState>) -> Part {
    use InstanceState::{Countdown, Results, Running};
    match status {
        Some(PlayerStatus::Spectating) if watches => {
            Part::Watcher { next: matches!(round, Some(Countdown | Running | Results)) }
        }
        Some(PlayerStatus::Intro | PlayerStatus::Riding) => {
            Part::Rider { run: matches!(round, Some(Countdown | Running)) }
        }
        Some(PlayerStatus::Finished) => Part::Rider { run: false },
        _ => Part::None,
    }
}

/// Every frame of the session, before the round: the choice told to the server, its answer awaited.
pub fn take(
    mut session: ResMut<NetSession>,
    live: Res<LiveSession>,
    roster: Res<ClientRoster>,
    rounds: Res<Rounds>,
    mut choice: ResMut<Choice>,
    mut out: ResMut<ScriptSend>,
    mut ui: ResMut<GameUiRes>,
) {
    let Some((own, _)) = roster.own.filter(|_| session.connected() && !live.ending()) else {
        if let Some(fe) = ui.fe.as_mut() {
            offer(fe, Part::None, Entry::Free);
        }
        return;
    };
    let status = roster.players.get(&own).and_then(|p| p.status);
    let joined_to = std::mem::take(&mut session.watch).then_some(true);
    let wish = ui.fe.as_mut().and_then(|fe| fe.ava.spectate.take_wish());
    if let Some(on) = wish.or(joined_to) {
        info!("network: the player chooses to {}", if on { "watch" } else { "ride" });
        match out.push(&ssx_net_proto::watch::request(on)) {
            Ok(()) => (choice.watches, choice.asked) = (on, on.then(Instant::now)),
            Err(e) => warn!("network: the choice was not sent: {e}"),
        }
    }
    if status == Some(PlayerStatus::Spectating) {
        choice.asked = None;
    }
    let rides = matches!(status, Some(PlayerStatus::Intro | PlayerStatus::Riding | PlayerStatus::Finished));
    if rides && choice.asked.is_some_and(|at| at.elapsed() > ANSWER) {
        warn!("network: the server did not take the choice to watch");
        *choice = Choice::default();
        let text = ui.0.loc.text("TXT_AVA_SPECTATE_UNSUPPORTED");
        if let Some(fe) = ui.fe.as_mut() {
            say(fe, text);
        }
    }
    let up = live.level == LiveLevel::Up && choice.asked.is_none();
    let offered = if up { part(choice.watches, status, rounds.mode.and(rounds.state)) } else { Part::None };
    if let Some(fe) = ui.fe.as_mut() {
        offer(fe, offered, Entry::Free);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_comer_of_a_round_is_offered_nothing_and_a_watcher_by_choice_the_next_one() {
        use PlayerStatus::*;
        let live = Some(InstanceState::Running);
        assert_eq!(part(false, Some(Spectating), live), Part::None);
        assert_eq!(part(true, Some(Spectating), live), Part::Watcher { next: true });
        assert_eq!(part(true, Some(Spectating), Some(InstanceState::Lobby)), Part::Watcher { next: false });
        assert_eq!(part(true, Some(Spectating), None), Part::Watcher { next: false }, "freeride");
        assert_eq!(part(false, Some(Riding), live), Part::Rider { run: true });
        assert_eq!(part(false, Some(Finished), live), Part::Rider { run: false });
        assert_eq!(part(false, Some(Riding), None), Part::Rider { run: false }, "freeride");
        assert_eq!(part(false, Some(Loading), None), Part::None);
    }
}
