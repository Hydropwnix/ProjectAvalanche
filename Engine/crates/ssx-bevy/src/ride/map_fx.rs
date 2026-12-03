use std::sync::Arc;

use bevy::prelude::*;
use bevy::text::FontSize;
use ssx_assets::sfx_override::OverrideSound;
use ssx_content::map::PropMotion;

use super::Ride;
use super::live::StartGate;

const GO_SHOWN_S: f32 = 0.9;
const LEAD_IN_S: f32 = 1.0;
// a restart counts again almost at once (the first run's lead-in lets the level settle on screen)
const RESTART_LEAD_IN_S: f32 = 0.35;
// the push off the gate's handles at GO: a little speed along the start's heading (km/h; the rider's velocity is in
// metres per step)
const PUSH_OFF_KMH: f32 = 16.0;
const PUSH_OFF_S: f32 = 0.6;
/// The boost meter at the push off a start gate: half full.
const PUSH_OFF_BOOST: f32 = 0.5;
const VOICE: &str = "FE_Button_SFX_Voice";
const FALLBACK_VOICES: [(&str, &str); 2] =
    [("rider_speech_patch", "Rider_Speech_Voice"), ("chopper_speech_patch", "Chopper_Speech_Voice")];
/// The plain sound-effects path a map sound is sent down: the front end's voice goes through the music's remix
/// (its frequency shift and filters), which made the hits and the countdown sound robotic.
const DRY_BUSES: [&str; 2] = ["SFX_Dry", "SFX_BUS"];
const RIDER_RADIUS: f32 = 0.6;
const GRAVITY: f32 = 9.81;
const KNOCK_COOL_DOWN_S: f32 = 0.35;
const REST_SPEED: f32 = 0.4;
const SHARDS: usize = 28;
const SHARD_LIFE_S: f32 = 4.0;
const HEAR_M: f32 = 120.0;
const LOST_BELOW_M: f32 = 300.0;
const GATE_TIP_S: f32 = 0.35;
const GATE_TIP_RAD: f32 = 1.48;
const GATE_GONE_S: f32 = 1.2;
const SOUND_GAIN: f32 = 3.0;
// a hit is the rider's own, so it is heard at nearly full strength whatever the speed or the camera's distance
const HIT_GAIN: f32 = 7.0;
const HIT_FLOOR: f32 = 0.7;

#[derive(Clone)]
pub struct MapCountdown {
    pub seconds: f32,
    pub tick: Option<Arc<OverrideSound>>,
    pub go: Option<Arc<OverrideSound>>,
    /// The count's pictures from the map (GO first, then 1, 2, 3 and on); a count with none is drawn as text.
    pub images: Vec<Option<CountImage>>,
}

/// One of a countdown's pictures, decoded: 8-bit RGBA texels, row by row.
#[derive(Clone)]
pub struct CountImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl std::fmt::Debug for MapCountdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapCountdown")
            .field("seconds", &self.seconds)
            .field("tick", &self.tick.as_ref().map(|s| s.id.as_str()))
            .field("go", &self.go.as_ref().map(|s| s.id.as_str()))
            .field("images", &self.images.iter().map(Option::is_some).collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Clone)]
pub struct MovingProp {
    pub node: String,
    pub motion: PropMotion,
    pub key: [u32; 3],
    pub home: Transform,
    pub centre: Vec3,
    pub radius: f32,
    pub half: Vec3,
    pub sound: Option<Arc<OverrideSound>>,
}

impl std::fmt::Debug for MovingProp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MovingProp")
            .field("node", &self.node)
            .field("motion", &self.motion)
            .field("home", &self.home)
            .field("radius", &self.radius)
            .field("sound", &self.sound.as_ref().map(|s| s.id.as_str()))
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum CountPhase {
    #[default]
    Idle,
    Counting {
        elapsed: f32,
        said: i32,
    },
    Released {
        since: f32,
    },
}

impl CountdownState {
    /// Seconds since GO, while the GO is still on screen.
    pub fn released_for(&self) -> Option<f32> {
        match self.phase {
            CountPhase::Released { since } => Some(since),
            _ => None,
        }
    }
}

#[derive(Resource, Default)]
pub struct CountdownState {
    phase: CountPhase,
    /// The ride's step count last seen: it drops when the rider is put back at the start (a restart).
    steps: u64,
    /// The push off the gate still to give after GO (seconds of it left).
    push: f32,
}

#[derive(Component)]
pub struct CountdownText;

/// The countdown's picture, drawn in place of the text where the map gives one for the count.
#[derive(Component)]
pub struct CountdownImage;

/// How high on the screen the count is centred (percent from the top): above the rider.
const COUNT_CENTRE_PCT: f32 = 22.0;
/// The tallest a count's picture is drawn (percent of the screen's height), before its pop.
const COUNT_IMAGE_PCT: f32 = 16.0;

/// The count's pictures made into images once, by their place in the map's list.
#[derive(Default)]
pub struct CountImages {
    handles: Vec<Option<(Handle<Image>, f32)>>,
    made_for: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
struct PropBody {
    position: Vec3,
    rotation: Quat,
    velocity: Vec3,
    spin: Vec3,
    moving: bool,
    broken: bool,
    cool_down: f32,
    changed: bool,
    opening: f32,
}

#[derive(Resource, Default)]
pub struct MapProps {
    map: Option<(ssx_content::ContentId, usize)>,
    bodies: Vec<PropBody>,
    at_start: bool,
    seed: u64,
}

#[derive(Resource, Default)]
pub struct MapPropPoses {
    pub version: u64,
    pub poses: Vec<([u32; 3], Transform)>,
}

#[derive(Component)]
pub struct Shard {
    velocity: Vec3,
    spin: Vec3,
    ground: f32,
    age: f32,
    material: Handle<StandardMaterial>,
    resting: bool,
    alpha: f32,
}

#[derive(Resource, Default)]
pub struct ShardOrders {
    orders: Vec<(Vec3, Vec3, Vec3, f32)>,
    mesh: Option<Handle<Mesh>>,
}

fn rider_is_online(live: &Option<Res<crate::shell::live::LiveSession>>) -> bool {
    live.is_some()
}

// PORT(choice): a map may hold its riders at the start for a countdown (map.toml countdown_s) and then give the GO
// itself, the way an online round's start does; the console's disc events start with the helicopter or the player's
// own GO and have no counted start; online rounds keep the server's start.
pub fn hold(
    ride: Option<ResMut<Ride>>,
    live: Option<Res<crate::shell::live::LiveSession>>,
    state: Res<CountdownState>,
) {
    let Some(mut ride) = ride else { return };
    if rider_is_online(&live) || ride.state.start.is_none() {
        return;
    }
    // PORT(choice): at a map's start gate (gate_handles) the ready loop is turned so the board points out of the
    // gate (the game's ready loop stands it across the slope, for the GO clip's turn and jump off the helicopter)
    if ride.map.as_ref().is_some_and(|m| m.gate.is_some()) {
        let yaw = super::gate_hold::signed_yaw(ride.state.heading, ride.spawn_heading());
        if let Some(ls) = ride.state.start.as_mut().filter(|l| l.idle() && l.intro.is_none())
            && yaw.abs() > 0.005
        {
            ls.orientation = (Quat::from_rotation_y(yaw) * ls.orientation).normalize();
        }
    }
    if ride.map.as_ref().is_some_and(|m| m.countdown.is_some())
        && matches!(state.phase, CountPhase::Idle | CountPhase::Counting { .. })
    {
        ride.start_gate = StartGate::Hold;
    }
}

pub fn countdown(
    ride: Option<ResMut<Ride>>,
    live: Option<Res<crate::shell::live::LiveSession>>,
    mut state: ResMut<CountdownState>,
    time: Res<Time>,
    game: Option<Res<crate::audio::music::GameAudio>>,
) {
    let Some(mut ride) = ride else { return };
    if ride.is_added() {
        state.phase = CountPhase::Idle;
    }
    if rider_is_online(&live) {
        return;
    }
    let Some(setup) = ride.map.as_ref().and_then(|m| m.countdown.clone()) else { return };
    let restarted = ride.steps < state.steps;
    state.steps = ride.steps;
    if ride.paused && !restarted {
        return;
    }
    let dt = if ride.paused { 0.0 } else { time.delta_secs() };
    if restarted && ride.state.start.is_some() {
        info!("map countdown: a restart, counting again");
        state.phase = CountPhase::Counting { elapsed: LEAD_IN_S - RESTART_LEAD_IN_S, said: -1 };
        state.push = 0.0;
    }
    if ride.state.start.is_none() {
        if state.push > 0.0 {
            // PORT(choice): the rider pushes off the start gate at GO: the countdown adds a little speed along the
            // start's heading over its first moments (Tricky's riders pull themselves out of the gate).
            let f = ride.spawn_heading();
            let flat = Vec3::new(f.x, 0.0, f.z).normalize_or_zero();
            let share = dt.min(state.push) / PUSH_OFF_S;
            let add = flat * (PUSH_OFF_KMH / ssx_physics::KMH_PER_M_PER_TICK) * share;
            ride.state.velocity += add;
            ride.state.traj_velocity += add;
            state.push -= dt;
        }
        state.phase = match state.phase {
            CountPhase::Released { since } if since < GO_SHOWN_S => CountPhase::Released { since: since + dt },
            CountPhase::Released { .. } => CountPhase::Idle,
            _ => CountPhase::Idle,
        };
        return;
    }
    let total = LEAD_IN_S + setup.seconds;
    state.phase = match state.phase {
        CountPhase::Idle => CountPhase::Counting { elapsed: 0.0, said: -1 },
        CountPhase::Counting { elapsed, said } => {
            let elapsed = elapsed + dt;
            let left = total - elapsed;
            if left <= 0.0 {
                if let (Some(g), Some(s)) = (game.as_deref(), setup.go.clone()) {
                    play(g, s, 1.0);
                }
                info!("map countdown: GO after {:.1} s", setup.seconds);
                state.push = PUSH_OFF_S;
                CountPhase::Released { since: 0.0 }
            } else {
                let whole = left.ceil() as i32;
                let mut said = said;
                if elapsed >= LEAD_IN_S && whole != said && whole <= setup.seconds.ceil() as i32 {
                    if let (Some(g), Some(s)) = (game.as_deref(), setup.tick.clone()) {
                        play(g, s, 1.0);
                    }
                    said = whole;
                }
                CountPhase::Counting { elapsed, said }
            }
        }
        CountPhase::Released { since } if since < 2.0 => CountPhase::Released { since: since + dt },
        CountPhase::Released { .. } => CountPhase::Counting { elapsed: LEAD_IN_S - RESTART_LEAD_IN_S, said: -1 },
    };
    let gate = ride.map.as_ref().is_some_and(|m| m.gate.is_some());
    match state.phase {
        CountPhase::Counting { .. } => ride.start_gate = StartGate::Hold,
        // PORT(choice): out of a start gate the rider goes straight to riding from the ready loop, board first, with
        // the push; the GO clip is the helicopter's jump, turning the board across the run in the air
        CountPhase::Released { .. } if gate && ride.go_step.is_none() => {
            ride.start_gate = StartGate::Free;
            let half = ride.world().tuning.scoring.max_boost * PUSH_OFF_BOOST;
            if let Some(ls) = ride.state.start.as_mut().filter(|l| l.idle()) {
                ls.request_stop = true;
                // the push off the gate's handles fills half the boost meter
                ride.state.score.boost = ride.state.score.boost.max(half);
            }
        }
        CountPhase::Released { .. } if ride.go_step.is_none() && ride.start_gate == StartGate::Hold => {
            ride.start_gate = StartGate::Go { pressed: false };
        }
        _ => {}
    }
}

pub fn spawn_countdown_text(mut commands: Commands) {
    commands.spawn((
        CountdownText,
        Text::default(),
        TextFont { font_size: FontSize::Px(150.0), ..default() },
        TextLayout::no_wrap().with_justify(Justify::Center),
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            top: percent(COUNT_CENTRE_PCT - 9.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        GlobalZIndex(i32::MAX - 1),
        Pickable::IGNORE,
        Visibility::Hidden,
    ));
    commands.spawn((
        CountdownImage,
        ImageNode::default(),
        Node { position_type: PositionType::Absolute, ..default() },
        GlobalZIndex(i32::MAX - 1),
        Pickable::IGNORE,
        Visibility::Hidden,
    ));
}

#[allow(clippy::type_complexity)]
pub fn show_countdown(
    ride: Option<Res<Ride>>,
    state: Res<CountdownState>,
    mut q: Query<(&mut Text, &mut TextFont, &mut TextColor, &mut Visibility), With<CountdownText>>,
    mut pics: Query<(&mut ImageNode, &mut Node, &mut Visibility), (With<CountdownImage>, Without<CountdownText>)>,
    mut made: Local<CountImages>,
    mut images: ResMut<Assets<Image>>,
) {
    let Ok((mut text, mut font, mut colour, mut vis)) = q.single_mut() else { return };
    let countdown = ride.as_deref().and_then(|r| r.map.as_ref()).and_then(|m| m.countdown.as_ref());
    let seconds = countdown.map(|c| c.seconds);
    // the map's pictures made into images once per map
    let key = countdown.map_or(0, |c| c.images.as_ptr() as usize);
    if made.made_for != Some(key) {
        made.handles = countdown.map_or_else(Vec::new, |c| {
            c.images.iter().map(|i| i.as_ref().map(|i| count_image(i, &mut images))).collect()
        });
        made.made_for = Some(key);
    }
    let (count, scale, tint) = match (state.phase, seconds) {
        (CountPhase::Counting { elapsed, .. }, Some(s)) if elapsed >= LEAD_IN_S => {
            let left = LEAD_IN_S + s - elapsed;
            let frac = left - left.floor();
            (Some(left.ceil() as usize), 1.0 + 0.35 * frac, Color::srgb(1.0, 0.85, 0.2))
        }
        (CountPhase::Released { since }, Some(_)) if since < GO_SHOWN_S => {
            (Some(0), 1.2 + 0.4 * (1.0 - since / GO_SHOWN_S), Color::srgb(0.3, 1.0, 0.4))
        }
        _ => (None, 1.0, Color::WHITE),
    };
    let picture = count.and_then(|k| made.handles.get(k).cloned().flatten());
    if let Ok((mut node_image, mut node, mut pic_vis)) = pics.single_mut() {
        let want = if picture.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        if *pic_vis != want {
            *pic_vis = want;
        }
        if let Some((handle, aspect)) = &picture {
            if node_image.image != *handle {
                node_image.image = handle.clone();
            }
            // centred across the screen, a little above the rider, popping in as each count lands
            let h = COUNT_IMAGE_PCT * scale / 1.2;
            node.height = Val::Vh(h);
            node.width = Val::Vh(h * aspect);
            node.left = Val::Percent(50.0);
            node.top = Val::Percent(COUNT_CENTRE_PCT);
            node.margin = UiRect { left: Val::Vh(-h * aspect / 2.0), top: Val::Vh(-h / 2.0), ..default() };
        }
    }
    let shown = match count {
        _ if picture.is_some() => String::new(),
        Some(0) => "GO!".to_string(),
        Some(k) => k.to_string(),
        None => String::new(),
    };
    let want = if shown.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
    if *vis != want {
        *vis = want;
    }
    if text.0 != shown {
        text.0 = shown;
    }
    font.font_size = FontSize::Px(120.0 * scale);
    colour.0 = tint;
}

fn count_image(i: &CountImage, images: &mut Assets<Image>) -> (Handle<Image>, f32) {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let size = Extent3d { width: i.width, height: i.height, depth_or_array_layers: 1 };
    let image = Image::new(
        size,
        TextureDimension::D2,
        i.rgba.as_ref().clone(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    (images.add(image), i.width as f32 / i.height.max(1) as f32)
}

fn play(game: &crate::audio::music::GameAudio, sound: Arc<OverrideSound>, gain: f32) {
    let Some(draw) = sound.draw() else {
        warn!("map sound {}: nothing to draw", sound.id);
        return;
    };
    let volume = sound.volume * gain.max(0.0) * SOUND_GAIN;
    let id = sound.id.clone();
    game.post(move |out, _| {
        let Some(engine) = out.sfx.as_mut() else {
            warn!("map sound {id}: no sound effects engine");
            return;
        };
        let table = engine.mixer.voice_table().values().find(|(_, v)| v == VOICE).cloned();
        let tries = table.into_iter().chain(FALLBACK_VOICES.iter().map(|(p, v)| ((*p).to_string(), (*v).to_string())));
        for (patch, v) in tries {
            let label = format!("map {id}");
            if let Some(h) = engine.mixer.start_package(&patch, &v, draw.sample.clone(), draw.pitch, volume, label) {
                engine.mixer.release_when_ended(h);
                let bus = DRY_BUSES.iter().find(|b| engine.mixer.route_pcm(h, b));
                info!(
                    "map sound {id}: playing on {patch}/{v} at {volume:.2}, sent to {}",
                    bus.copied().unwrap_or("its own bus")
                );
                return;
            }
        }
        warn!("map sound {id}: no voice to play it on");
    });
}

/// How many of the countdown's lamps are lit: one more at each count, the last at GO; all of them once the riders are
/// away, none before the count.
fn lamp_stage(phase: CountPhase, seconds: Option<f32>, at_start: bool) -> u8 {
    let Some(seconds) = seconds else { return 4 };
    match phase {
        // the lamps light on the last three counts (3, 2, 1) whatever the count starts from, all at GO
        CountPhase::Counting { said, .. } if said > 0 => (4 - said.min(seconds.ceil() as i32)).clamp(0, 3) as u8,
        CountPhase::Counting { .. } => 0,
        CountPhase::Released { .. } => 4,
        CountPhase::Idle if at_start => 0,
        CountPhase::Idle => 4,
    }
}

fn hash01(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 40) as f32 / (1u64 << 24) as f32
}

fn spread(seed: &mut u64) -> Vec3 {
    Vec3::new(hash01(seed) * 2.0 - 1.0, hash01(seed) * 2.0 - 1.0, hash01(seed) * 2.0 - 1.0)
}

fn body_of(p: &MovingProp) -> PropBody {
    PropBody {
        position: p.home.translation,
        rotation: p.home.rotation,
        velocity: Vec3::ZERO,
        spin: Vec3::ZERO,
        moving: false,
        broken: false,
        cool_down: 0.0,
        changed: true,
        opening: -1.0,
    }
}

// PORT(choice): a map's knocked and broken props move on the client only, outside the deterministic simulation (a
// rewind or a ghost does not replay them, and the rider is not slowed); the console's knockable objects are disc
// rigid bodies driven by their controllers.
#[allow(clippy::too_many_arguments)]
pub fn props(
    ride: Option<Res<Ride>>,
    mut props: ResMut<MapProps>,
    mut poses: ResMut<MapPropPoses>,
    mut shards: ResMut<ShardOrders>,
    time: Res<Time>,
    game: Option<Res<crate::audio::music::GameAudio>>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    count: Res<CountdownState>,
) {
    let Some(ride) = ride else { return };
    let Some(m) = ride.map.as_ref() else { return };
    if m.moving.is_empty() {
        return;
    }
    let key = (m.id.clone(), m.moving.len());
    if ride.is_added() || props.map.as_ref() != Some(&key) {
        props.bodies = m.moving.iter().map(body_of).collect();
        props.map = Some(key);
        props.seed = 0x9E37_79B9_7F4A_7C15;
    }
    if ride.paused {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let at_start = ride.state.start.is_some();
    if at_start && !props.at_start {
        for (b, p) in props.bodies.iter_mut().zip(&m.moving) {
            if b.moving || b.broken || b.position != p.home.translation || b.rotation != p.home.rotation {
                *b = body_of(p);
            }
        }
    }
    props.at_start = at_start;
    let rider = ride.state.traj;
    let rider_v = ride.state.velocity;
    let ear = cameras.iter().next().map_or(rider, GlobalTransform::translation);
    let world = ride.world();
    let ground = |p: Vec3| world.collision.ray_cast(p + Vec3::Y * 2.0, Vec3::NEG_Y, 60.0).map(|h| h.point.y);
    let lit = lamp_stage(count.phase, m.countdown.as_ref().map(|c| c.seconds), at_start);
    let MapProps { bodies, seed, .. } = &mut *props;
    for (b, p) in bodies.iter_mut().zip(&m.moving) {
        b.cool_down = (b.cool_down - dt).max(0.0);
        match p.motion {
            PropMotion::Lamp(stage) => {
                let off = stage > lit;
                if b.broken != off {
                    b.broken = off;
                    b.changed = true;
                }
                continue;
            }
            PropMotion::Gate => {
                if at_start || b.broken {
                    continue;
                }
                b.opening = b.opening.max(0.0) + dt;
                let tip = (b.opening / GATE_TIP_S).min(1.0);
                let eased = 1.0 - (1.0 - tip) * (1.0 - tip);
                b.rotation = p.home.rotation * Quat::from_rotation_x(-GATE_TIP_RAD * eased);
                b.broken = b.opening >= GATE_GONE_S;
                b.changed = true;
                continue;
            }
            PropMotion::Sky | PropMotion::Fixed => continue,
            PropMotion::Knock | PropMotion::Break => {}
        }
        if b.broken {
            continue;
        }
        let centre = b.position + b.rotation * (p.home.scale * p.centre);
        let local = b.rotation.inverse() * (rider - centre);
        let reach = (p.half * p.home.scale).abs() + Vec3::splat(RIDER_RADIUS);
        let near = rider.distance(centre) <= p.radius + RIDER_RADIUS && local.abs().cmple(reach).all();
        if near && !ride.rewinding && !at_start && b.cool_down == 0.0 {
            let speed = rider_v.length();
            let near_ear = (1.0 - ear.distance(centre) / HEAR_M).clamp(0.0, 1.0);
            let gain = ((speed / 12.0).clamp(HIT_FLOOR, 1.0) * near_ear.max(HIT_FLOOR)).min(1.0);
            match p.motion {
                PropMotion::Knock => {
                    let away = (centre - rider).with_y(0.0).normalize_or(rider_v.with_y(0.0).normalize_or(Vec3::X));
                    b.velocity = rider_v * 0.8 + away * (3.0 + 0.2 * speed) + Vec3::Y * (2.5 + 0.12 * speed);
                    b.spin = spread(seed) * (2.0 + 0.2 * speed);
                    b.moving = true;
                    b.cool_down = KNOCK_COOL_DOWN_S;
                }
                PropMotion::Break => {
                    b.broken = true;
                    b.changed = true;
                    let floor = ground(centre).unwrap_or(centre.y - 3.0);
                    shards.orders.push((centre, p.half * p.home.scale, rider_v, floor));
                }
                PropMotion::Fixed | PropMotion::Gate | PropMotion::Sky | PropMotion::Lamp(_) => {}
            }
            info!("map prop {} hit at {speed:.1} m/s ({:?})", p.node, p.motion);
            if let (Some(g), Some(s)) = (game.as_deref(), p.sound.clone())
                && gain > 0.0
            {
                play(g, s, gain * HIT_GAIN / SOUND_GAIN);
            }
        }
        if b.moving {
            b.velocity.y -= GRAVITY * dt;
            b.velocity *= 1.0 - (0.6 * dt).min(0.5);
            b.position += b.velocity * dt;
            let spin = b.spin * dt;
            if spin.length_squared() > 0.0 {
                b.rotation = (Quat::from_scaled_axis(spin) * b.rotation).normalize();
            }
            // the body's lowest corner, not its origin, meets the ground: nothing is left hanging in the air
            let low = lowest_corner(b.rotation, p.home.scale, p.centre, p.half);
            let at = b.position + Vec3::Y * low.min(0.0);
            if b.position.y < p.home.translation.y - LOST_BELOW_M {
                b.moving = false;
                b.velocity = Vec3::ZERO;
            } else if let Some(g) =
                ground(b.position.with_y(b.position.y + (p.half * p.home.scale).abs().max_element()))
                && at.y < g
            {
                b.position.y += g - at.y;
                if b.velocity.y < 0.0 {
                    b.velocity.y = -b.velocity.y * 0.35;
                }
                b.velocity.x *= 0.82;
                b.velocity.z *= 0.82;
                b.spin *= 0.75;
                if b.velocity.length() < REST_SPEED {
                    b.moving = false;
                    b.velocity = Vec3::ZERO;
                    b.spin = Vec3::ZERO;
                }
            }
            b.changed = true;
        }
    }
    if !bodies.iter().any(|b| b.changed) {
        return;
    }
    let mut out = Vec::new();
    for (b, p) in bodies.iter_mut().zip(&m.moving) {
        b.changed = false;
        if p.motion == PropMotion::Sky {
            continue;
        }
        let t = if b.broken {
            Transform { translation: p.home.translation, rotation: p.home.rotation, scale: Vec3::splat(1.0e-4) }
        } else {
            Transform { translation: b.position, rotation: b.rotation, scale: p.home.scale }
        };
        out.push((p.key, t));
    }
    if !out.is_empty() {
        poses.version += 1;
        poses.poses = out;
    }
}

/// The height of a body's lowest bounding-box corner over its origin.
fn lowest_corner(rotation: Quat, scale: Vec3, centre: Vec3, half: Vec3) -> f32 {
    let mut low = f32::INFINITY;
    for i in 0..8 {
        let sign = Vec3::new(
            if i & 1 == 0 { -1.0 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 1.0 },
        );
        low = low.min((rotation * (scale * (centre + half * sign))).y);
    }
    low
}

fn shard_mesh() -> Mesh {
    let positions = vec![[-0.5, 0.0, -0.3], [0.5, 0.0, -0.4], [0.0, 0.0, 0.6]];
    Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 3])
        .with_inserted_indices(bevy::mesh::Indices::U32(vec![0, 1, 2]))
}

pub fn spawn_shards(
    mut commands: Commands,
    mut orders: ResMut<ShardOrders>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut seed: Local<u64>,
) {
    if orders.orders.is_empty() {
        return;
    }
    if *seed == 0 {
        *seed = 0x2545_F491_4F6C_DD1D;
    }
    let mesh = orders.mesh.get_or_insert_with(|| meshes.add(shard_mesh())).clone();
    for (centre, half, rider_v, ground) in std::mem::take(&mut orders.orders) {
        for _ in 0..SHARDS {
            let s = &mut *seed;
            let local = spread(s) * half.max(Vec3::splat(0.2));
            let velocity = rider_v * (0.45 + 0.3 * hash01(s)) + spread(s) * 4.0 + Vec3::Y * (1.5 + 3.0 * hash01(s));
            let size = 0.15 + 0.45 * hash01(s);
            let tint = 0.75 + 0.25 * hash01(s);
            let material = materials.add(StandardMaterial {
                base_color: Color::srgba(0.7 * tint, 0.88 * tint, 1.0, 0.75),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                cull_mode: None,
                double_sided: true,
                ..default()
            });
            let rotation = Quat::from_scaled_axis(spread(s) * std::f32::consts::PI);
            commands.spawn((
                Name::new("glass shard"),
                Shard {
                    velocity,
                    spin: spread(s) * 12.0,
                    ground,
                    age: 0.0,
                    material: material.clone(),
                    resting: false,
                    alpha: 0.75,
                },
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform { translation: centre + local, rotation, scale: Vec3::splat(size) },
                Visibility::Inherited,
            ));
        }
    }
}

pub fn move_shards(
    mut commands: Commands,
    ride: Option<Res<Ride>>,
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut q: Query<(Entity, &mut Shard, &mut Transform)>,
) {
    if ride.as_ref().is_some_and(|r| r.paused) {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let world = ride.as_deref().map(Ride::world);
    for (e, mut s, mut t) in &mut q {
        s.age += dt;
        if s.age >= SHARD_LIFE_S {
            materials.remove(&s.material);
            commands.entity(e).despawn();
            continue;
        }
        if s.resting {
            // lying on the snow: only the fade goes on
        } else {
            s.velocity.y -= GRAVITY * dt;
            s.velocity *= 1.0 - (0.4 * dt).min(0.5);
            t.translation += s.velocity * dt;
            // each piece finds the ground under itself (the break's own floor is only the first guess)
            if let Some(w) = world.as_ref()
                && let Some(h) = w.collision.ray_cast(t.translation + Vec3::Y * 1.5, Vec3::NEG_Y, 40.0)
            {
                s.ground = h.point.y + 0.02;
            }
            if t.translation.y < s.ground {
                t.translation.y = s.ground;
                s.velocity.y = -s.velocity.y * 0.25;
                s.velocity.x *= 0.55;
                s.velocity.z *= 0.55;
                s.spin *= 0.4;
                if s.velocity.length() < 0.8 {
                    // settle flat on the ground, turned only about the vertical
                    let (yaw, _, _) = t.rotation.to_euler(EulerRot::YXZ);
                    t.rotation = Quat::from_rotation_y(yaw);
                    s.resting = true;
                }
            }
            if !s.resting {
                let spin = s.spin * dt;
                t.rotation = (Quat::from_scaled_axis(spin) * t.rotation).normalize();
            }
        }
        let fade = (1.0 - (s.age - SHARD_LIFE_S * 0.5).max(0.0) / (SHARD_LIFE_S * 0.5)).clamp(0.0, 1.0);
        if let Some(mut m) = materials.get_mut(&s.material) {
            m.base_color.set_alpha(s.alpha * fade);
        }
    }
}

pub fn clear_shards(mut commands: Commands, q: Query<Entity, With<Shard>>) {
    for e in &q {
        commands.entity(e).despawn();
    }
}

pub fn register(app: &mut App) {
    let riding = resource_exists::<Ride>;
    app.init_resource::<CountdownState>()
        .init_resource::<super::gate_hold::GateRock>()
        .init_resource::<MapProps>()
        .init_resource::<MapPropPoses>()
        .init_resource::<ShardOrders>()
        .add_systems(FixedUpdate, hold.before(super::RideStepSet).run_if(riding))
        .add_systems(Update, countdown.before(super::RideStepSet).run_if(riding))
        .add_systems(Update, props.after(super::RideStepSet).run_if(riding))
        .add_systems(Update, (spawn_shards, move_shards).chain().after(super::RideStepSet).run_if(riding))
        .add_systems(Update, show_countdown.after(super::RideStepSet).run_if(riding))
        .add_systems(Update, clear_shards.run_if(not(riding)))
        .add_systems(crate::shell::level::LevelStartup, spawn_countdown_text.run_if(riding));
}
