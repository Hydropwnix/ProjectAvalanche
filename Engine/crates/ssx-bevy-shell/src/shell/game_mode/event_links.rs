use bevy::prelude::*;
use ssx_config::handover::Receiver;
use ssx_ridernet_proto::event_links::LinkCode;
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ridernet::event_entry::{Wanted, front};
use ssx_ui::game::fe::ridernet::event_share;

use super::GameUiRes;
use super::clipboard::{Asked, SystemClipboard};

// PORT(choice): once a second, one failed open of a small file each; the console had no links.
const LOOK_S: f32 = 1.0;

#[derive(Resource)]
struct EventLinks {
    start: Option<LinkCode>,
    receiver: Option<Receiver>,
    wait: f32,
    copying: Option<(String, Asked<()>)>,
}

pub(super) fn register(app: &mut App, start: Option<LinkCode>) {
    let receiver = match Receiver::claim(&ssx_assets::setup::app_dir()) {
        Ok(Some(r)) => Some(r),
        Ok(None) => {
            info!("event links: another running game takes them");
            None
        }
        Err(e) => {
            warn!("event links: a link opened while the game runs does not reach it: {e}");
            None
        }
    };
    app.insert_resource(EventLinks { start, receiver, wait: 0.0, copying: None });
    app.add_systems(Update, update.after(super::frame::shell_step));
}

pub(super) fn want(ui: &mut GameUi, code: &str) -> bool {
    let (Some(code), Some(fe)) = (LinkCode::read(code), ui.fe.as_mut()) else { return false };
    front::want(fe, Wanted::Link(code));
    true
}

fn update(
    mut links: ResMut<EventLinks>,
    mut ui: ResMut<GameUiRes>,
    real: Res<Time<Real>>,
    mut clipboard: ResMut<SystemClipboard>,
    mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>,
) {
    let ui = &mut ui.0;
    if let Some(code) = links.start.take() {
        want(ui, code.as_str());
    }
    links.wait -= real.delta_secs();
    if links.wait <= 0.0 {
        links.wait = LOOK_S;
        if let Some(code) = links.receiver.as_ref().and_then(Receiver::take) {
            // PORT(choice): the window asks for the focus, for the player clicked the link in another program and the
            // game may have a question for him; the console had no windows.
            if !want(ui, &code) {
                warn!("event links: what was handed over is no event's code");
            } else if let Ok(mut window) = windows.single_mut() {
                window.focused = true;
            }
        }
    }
    if links.copying.is_none()
        && let Some(link) = ui.fe.as_mut().and_then(|fe| fe.event_share.take_copy())
    {
        let asked = clipboard.copy(link.clone());
        links.copying = Some((link, asked));
    }
    let answer = links.copying.as_mut().and_then(|(_, asked)| asked.poll());
    if let Some(answer) = answer
        && let Some((link, _)) = links.copying.take()
    {
        if let Err(e) = &answer {
            warn!("event links: the link is not in the clipboard: {e}");
        }
        ui.fe_call(|fe, env| event_share::copied(fe, env, &link, answer.is_ok()));
    }
}
