use crate::ping::manager::PingManager;
use crate::timeline::sync::SyncTargetTimeline;
use bevy_derive::{Deref, DerefMut};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use bevy_time::{Real, Time, TimeUpdateStrategy};
use core::time::Duration;
use lightyear_connection::client::Connected;
use lightyear_core::prelude::Rollback;
use lightyear_core::tick::{Tick, TickDuration};
use lightyear_core::time::{since_frame_update, TickDelta, TickInstant};
use lightyear_core::timeline::{NetworkTimeline, Timeline, TimelineConfig};
use lightyear_link::Linked;
use lightyear_transport::plugin::PacketReceived;
use tracing::trace;

#[derive(Component, Default, Debug, Reflect)]
#[require(RemoteTimeline)]
pub struct RemoteTimelineConfig;

/// The local peer's estimate of the remote peer's timeline
///
/// This component maintains the local estimate of what time it is on a remote peer
/// based on received network packets and measured latency. It's primarily used to
/// synchronize game state between peers in a networked environment.
#[derive(Debug, Reflect)]
pub struct RemoteEstimate {
    /// Returns true if we have received a packet from the remote peer this frame
    received_packet: bool,
    /// Most recent tick received from the Server
    last_received_tick: Option<Tick>,
    /// Project Avalanche patch (`Engine/vendor/PATCHES.md`, T29): the newest remote tick this frame's packets carried
    /// and how long after the frame's `Time<Real>` instant it was read (`lightyear_core::time::since_frame_update`);
    /// [`apply_remote_estimate`] takes it once per frame. Upstream took every packet against the timeline's `now`
    /// as each arrived.
    #[reflect(ignore)]
    pending: Option<(Tick, Duration)>,
    /// Our estimate of the offset of the remote timeline compared with our estimate
    /// if we just updated the timeline without any adjustments
    ///
    /// We don't touch the remote estimate directly but only modify the offset.
    offset: TickDelta,
    /// Exponential smoothing factor for our estimate of the remote time
    /// Smaller values mean more smoothing but less responsiveness (works well in high-jitter situations)
    /// Bigger values means less smoothing and more responsiveness (works well in low-jitter situations)
    ///
    /// We will choose the actual smoothing factor based on the current jitter
    ///
    min_ema_alpha: f32,
    max_ema_alpha: f32,
    /// Number of handshake pings to be received before we start computing the offset
    handshake_pings: u32,
    /// Indicator for whether this is the first estimate or not
    first_estimate: bool,
}

impl Default for RemoteEstimate {
    fn default() -> Self {
        Self {
            received_packet: false,
            last_received_tick: None,
            pending: None,
            offset: TickDelta::from(0),
            min_ema_alpha: 0.02,
            max_ema_alpha: 0.10,
            handshake_pings: 3,
            first_estimate: true,
        }
    }
}

// We need to wrap the inner Timeline to avoid the orphan rule
#[derive(Component, Default, Debug, Deref, DerefMut, Reflect)]
pub struct RemoteTimeline(Timeline<RemoteTimelineConfig>);

impl TimelineConfig for RemoteTimelineConfig {
    type Context = RemoteEstimate;
    type Timeline = RemoteTimeline;
}

impl RemoteTimeline {
    /// Returns the most recent tick received from the remote peer.
    ///
    /// # Returns
    ///
    /// An Option containing the most recent Tick if available, or None if no ticks have been received.
    ///
    /// # Examples
    ///
    /// ```
    /// # use lightyear_sync::timeline::remote::RemoteTimeline;
    /// # use std::time::Duration;
    /// #
    /// let remote_estimate = RemoteTimeline::default();
    /// assert_eq!(remote_estimate.last_received_tick(), None);
    /// ```
    pub fn last_received_tick(&self) -> Option<Tick> {
        self.context.last_received_tick
    }

    // TODO: maybe include remote overstep?
    /// Updates the local estimate after receiving a packet from the remote peer.
    ///
    /// This method uses the received tick and network latency information to
    /// update the estimate of the current time on the remote peer.
    ///
    /// # Arguments
    ///
    /// * `remote_tick` - The tick from the remote peer's timeline included in the received packet
    /// * `read_after` - Project Avalanche patch (T29): how long after the frame's `Time<Real>` instant the packet was
    ///   read (`lightyear_core::time::since_frame_update`)
    /// * `ping_manager` - Reference to the PingManager that tracks network latency measurements
    ///
    /// # Note
    ///
    /// This method will only update the estimate if the received tick is newer than
    /// the previously received tick.
    pub(crate) fn update(
        &mut self,
        remote_tick: Tick,
        read_after: Duration,
        ping_manager: &PingManager,
        tick_duration: Duration,
    ) {
        if ping_manager.latency_samples_recv() < self.handshake_pings {
            trace!(
                target: "lightyear_debug::sync",
                kind = "remote_estimate_waiting_for_latency_samples",
                schedule = "PreUpdate",
                sample_point = "PreUpdate",
                remote_tick = remote_tick.0,
                latency_samples_recv = ping_manager.latency_samples_recv(),
                required_latency_samples = self.handshake_pings,
                "remote timeline estimate skipped until latency samples are available"
            );
            return;
        }
        if self
            .context
            .last_received_tick
            .is_none_or(|previous_tick| remote_tick >= previous_tick)
        {
            // only update if the remote tick is newer than the last received tick
            self.context.received_packet = true;
            self.context.last_received_tick = Some(remote_tick);

            // we have received the packet now, so the remote must already be at RTT/2 ahead
            let network_delay = TickDelta::from_duration(ping_manager.rtt() / 2, tick_duration);
            let new_estimate = TickInstant::from(remote_tick) + network_delay;
            // Project Avalanche patch (T29): the timeline at the instant the packet was read. `now` was advanced by
            // `Time<Real>`'s delta to the instant `Time<Real>` was updated to; the packet was read `read_after` later
            // in the frame. Upstream compared with `now` itself: when a stall fell between that instant and the
            // receive (the game's pipelined renderer hands over the instant its last frame ended), the packets that
            // queued during it were taken a stall early, the offset rose by part of it, and the next frame's delta
            // added the stall again (a client stopped 0.65 s at that place led the server by 9.4 ticks, `PATCHES.md`).
            let ideal_estimate = self.now() + TickDelta::from_duration(read_after, tick_duration);

            let raw_offset = new_estimate - ideal_estimate;
            let old_offset = self.offset;

            // for the first time, don't apply smoothing
            if self.context.first_estimate {
                self.offset = raw_offset;
                self.context.first_estimate = false;
            } else {
                // the smoothing depends on the amount of jitter
                let jitter_ms = ping_manager.jitter().as_millis() as f32;
                let alpha = self.ema_alpha(jitter_ms);
                let smoothed_offset = self.offset * (1.0 - alpha) + raw_offset * alpha;
                trace!(?new_estimate, ?ideal_estimate, old_offset = ?self.offset, new_offset = ?smoothed_offset, ?jitter_ms, ?alpha, "Update RemoteTimeline offset");
                self.offset = smoothed_offset;
            }
            trace!(
                target: "lightyear_debug::sync",
                kind = "remote_estimate_update",
                schedule = "PreUpdate",
                sample_point = "PreUpdate",
                remote_tick = remote_tick.0,
                estimated_tick = self.current_estimate().tick().0,
                timeline_tick = self.tick().0,
                rtt_ms = ping_manager.rtt().as_secs_f64() * 1000.0,
                jitter_ms = ping_manager.jitter().as_secs_f64() * 1000.0,
                network_delay = ?network_delay,
                new_estimate = ?new_estimate,
                ideal_estimate = ?ideal_estimate,
                raw_offset = ?raw_offset,
                old_offset = ?old_offset,
                new_offset = ?self.offset,
                "remote timeline estimate updated"
            );
        }
    }

    /// Project Avalanche patch (T29): notes a packet's remote tick and how long after the frame's `Time<Real>` instant
    /// it was read; of a frame's packets the newest is kept. The older ones sat in the socket while the newer arrived
    /// (after a stall of the reader, up to the whole stall), so their tick plus half the round trip is not the remote
    /// time at the instant they were read; the newest waited at most one of the remote's send intervals, as a packet
    /// of an ordinary frame does.
    pub(crate) fn note_packet(&mut self, remote_tick: Tick, read_after: Duration) {
        if self
            .context
            .pending
            .is_none_or(|(newest, _)| remote_tick >= newest)
        {
            self.context.pending = Some((remote_tick, read_after));
        }
    }

    /// On connection, reset the Remote timeline.
    pub(crate) fn handle_connect(
        trigger: On<Add<Connected>>,
        mut query: Query<&mut RemoteTimeline>,
    ) {
        if let Ok(mut timeline) = query.get_mut(trigger.entity) {
            timeline.received_packet = false;
            timeline.offset = TickDelta::from(0);
            timeline.first_estimate = true;
            timeline.last_received_tick = None;
            // Project Avalanche patch (T29)
            timeline.pending = None;
        }
    }

    /// Calculates a dynamic EMA smoothing factor (alpha) based on network jitter.
    ///
    /// The alpha value is determined as follows:
    /// - If jitter is 1ms or lower, alpha is 0.1.
    /// - If jitter is 5ms or higher, alpha is 0.03.
    /// - Between 1ms and 5ms jitter, alpha decreases linearly from 0.1 to 0.03.
    ///
    /// # Arguments
    ///
    /// * `current_jitter_ms`: The current measured jitter (standard deviation of RTT estimate)
    ///   in milliseconds.
    ///
    /// # Returns
    ///
    /// The calculated dynamic alpha value (f32).
    fn ema_alpha(&self, current_jitter_ms: f32) -> f32 {
        const JITTER_THRESHOLD_LOW_MS: f32 = 1.0;
        const JITTER_THRESHOLD_HIGH_MS: f32 = 10.0;

        let jitter_range = JITTER_THRESHOLD_HIGH_MS - JITTER_THRESHOLD_LOW_MS;
        let alpha_range = self.max_ema_alpha - self.min_ema_alpha;

        // 1. Calculate the normalized position of the jitter within the defined range.
        let normalized_jitter = (current_jitter_ms - JITTER_THRESHOLD_LOW_MS) / jitter_range;

        // 2. Clamp this factor to the range [0.0, 1.0].
        let clamped_normalized_jitter = normalized_jitter.clamp(0.0, 1.0);

        // 3. Linearly interpolate alpha based on clamped_normalized_jitter.

        self.max_ema_alpha - clamped_normalized_jitter * alpha_range
    }
}

// TODO: instead of a trigger, should this be after MessageReceivedSet?
/// Update the timeline in FixedUpdate based on the Pings received
/// Should we use this only in FixedUpdate::First? because we need the tick in FixedUpdate to be correct for the timeline
///
/// Project Avalanche patch (T29): notes the packet ([`RemoteTimeline::note_packet`]); [`apply_remote_estimate`]
/// takes the frame's newest once the frame's packets are read and the timeline has advanced. Upstream updated the
/// estimate here with every packet, against `now` whether or not the timeline had advanced this frame yet (the two
/// systems had no order).
pub(crate) fn update_remote_timeline(
    trigger: On<PacketReceived>,
    strategy: Option<Res<TimeUpdateStrategy>>,
    real: Res<Time<Real>>,
    mut query: Query<&mut RemoteTimeline>,
) {
    if let Ok(mut t) = query.get_mut(trigger.entity) {
        trace!(
            "Received packet received with remote tick {:?}",
            trigger.remote_tick
        );
        trace!(
            target: "lightyear_debug::timeline",
            kind = "packet_remote_tick",
            schedule = "PreUpdate",
            sample_point = "PreUpdate",
            entity = ?trigger.entity,
            remote_tick = trigger.remote_tick.0,
            "packet carried remote timeline tick"
        );
        let read_after = since_frame_update(strategy.as_deref(), &real);
        t.note_packet(trigger.remote_tick, read_after);
    }
}

/// Project Avalanche patch (T29): updates the estimate with the frame's newest packet
/// ([`RemoteTimeline::note_packet`]), after the transport has read the frame's packets and the timeline has advanced
/// by the frame's delta (both ordered in `ClientPlugin`), before anything that reads the estimate after
/// [`TimelineSystems::Advance`](lightyear_core::timeline::TimelineSystems::Advance).
// PORT(choice): one update of the estimate a frame, with the frame's newest packet at the instant it was read;
// lightyear 0.31 updated it with every packet against the frame's instant. Measured in round netkick1 (two game
// clients on loopback, 29 509 frames under 40 ms): 98.1-99.4 % of the frames read no packet or one (as many updates
// as upstream's), 0.4-0.6 % two; bursts of 3 to 54 came after a stall of the reader, where upstream's updates led the
// estimate by 9.4 ticks after 0.65 s and 20.0 after 1 s. The console had no real-time network play.
pub(crate) fn apply_remote_estimate(
    tick_duration: Res<TickDuration>,
    mut query: Query<(&mut RemoteTimeline, &PingManager)>,
) {
    for (mut t, ping_manager) in query.iter_mut() {
        // read first: taking the note through `Mut` marks the timeline changed in every frame
        if t.context.pending.is_none() {
            continue;
        }
        if let Some((remote_tick, read_after)) = t.context.pending.take() {
            t.update(remote_tick, read_after, ping_manager, tick_duration.0);
        }
    }
}

/// Advance our estimate of the remote timeline based on the real time
pub(crate) fn advance_remote_timeline(
    fixed_time: Res<Time<Real>>,
    tick_duration: Res<TickDuration>,
    rollback: Option<Res<Rollback>>,
    mut query: Query<&mut RemoteTimeline, With<Linked>>,
) {
    if rollback.is_some() {
        return;
    }
    let delta = fixed_time.delta();
    query.iter_mut().for_each(|mut t| {
        t.apply_duration(delta, tick_duration.0);
    })
}

/// Reset the bool that tracks if we received a packet this frame
pub(crate) fn reset_received_packet_remote_timeline(
    mut query: Query<&mut RemoteTimeline, With<Linked>>,
) {
    query.iter_mut().for_each(|mut t| {
        t.context.received_packet = false;
    });
}

impl SyncTargetTimeline for RemoteTimeline {
    fn current_estimate(&self) -> TickInstant {
        self.now + self.offset
    }

    fn is_initialized(&self) -> bool {
        self.last_received_tick.is_some()
    }

    fn received_packet(&self) -> bool {
        self.received_packet
    }
}

/// Project Avalanche patch (T29): the estimate after a stall of the reader. Ticks of 1/30 s, a 30 ms round trip (half a
/// tick less a little, as on the game's loopback), the remote's packets one per tick, each tick's packet arriving
/// half the round trip after the remote's tick began.
#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_nanos(33_333_333);
    const RTT: Duration = Duration::from_millis(30);

    fn connected() -> (RemoteTimeline, PingManager) {
        let mut ping = PingManager::default();
        ping.record_rtt_samples_for_test(RTT, 3);
        let mut timeline = RemoteTimeline::default();
        // tick 100's packet read the instant it arrived: the first estimate is the remote's time exactly
        timeline.note_packet(Tick(100), Duration::ZERO);
        let (tick, read_after) = timeline.context.pending.take().unwrap();
        timeline.update(tick, read_after, &ping, TICK);
        (timeline, ping)
    }

    /// The remote's time `elapsed` after tick 100's packet arrived.
    fn remote_at(elapsed: Duration) -> f32 {
        100.0 + RTT.as_secs_f32() / 2.0 / TICK.as_secs_f32() + elapsed.as_secs_f32() / TICK.as_secs_f32()
    }

    fn error_at(timeline: &RemoteTimeline, elapsed: Duration) -> f32 {
        (timeline.current_estimate() - TickInstant::from(Tick(0))).to_f32() - remote_at(elapsed)
    }

    /// The frame's `Time<Real>` instant 16 ms after the arrival, then 660 ms in which the reader did not run (ticks
    /// 101 to 120 queue), then the read; the next frame's delta holds the stall. Taken at the instant it was read, the
    /// newest packet keeps the estimate within a tenth of a tick; taken against the frame's instant, as upstream took
    /// every packet, the estimate led by a third of the stall.
    #[test]
    fn a_stall_between_the_frames_instant_and_its_receive_moves_no_estimate() {
        let frame = Duration::from_millis(16);
        let stall = Duration::from_millis(660);
        let next = Duration::from_millis(10);
        let (mut patched, ping) = connected();
        let (mut upstream, _) = connected();
        for timeline in [&mut patched, &mut upstream] {
            timeline.apply_duration(frame, TICK);
        }
        for tick in 101..=120 {
            patched.note_packet(Tick(tick), stall);
            upstream.update(Tick(tick), Duration::ZERO, &ping, TICK);
        }
        let (tick, read_after) = patched.context.pending.take().unwrap();
        assert_eq!(tick, Tick(120), "the frame's newest packet");
        patched.update(tick, read_after, &ping, TICK);
        for timeline in [&mut patched, &mut upstream] {
            timeline.apply_duration(stall + next, TICK);
        }
        let at = frame + stall + next;
        let patched_error = error_at(&patched, at);
        let upstream_error = error_at(&upstream, at);
        std::println!(
            "after the stall: patched {patched_error:+.3} ticks, upstream's comparator {upstream_error:+.3} ticks"
        );
        assert!(patched_error.abs() < 0.1, "patched: {patched_error} ticks");
        assert!(upstream_error > 5.0, "upstream: {upstream_error} ticks");
    }

    /// Of one frame's packets the newest is taken, whatever order they were read in; an older one never replaces it.
    #[test]
    fn the_frames_newest_packet_is_kept() {
        let mut timeline = RemoteTimeline::default();
        timeline.note_packet(Tick(105), Duration::from_millis(3));
        timeline.note_packet(Tick(103), Duration::from_millis(4));
        timeline.note_packet(Tick(104), Duration::from_millis(5));
        assert_eq!(timeline.context.pending, Some((Tick(105), Duration::from_millis(3))));
        timeline.note_packet(Tick(105), Duration::from_millis(6));
        assert_eq!(timeline.context.pending, Some((Tick(105), Duration::from_millis(6))));
    }

    /// A frame without a stall (its packets read the instant the frame's time was taken) gives the estimate upstream
    /// gave: the packet against `now`.
    #[test]
    fn without_a_lag_the_estimate_is_upstreams() {
        let (mut patched, ping) = connected();
        let (mut upstream, _) = connected();
        for timeline in [&mut patched, &mut upstream] {
            timeline.apply_duration(Duration::from_millis(40), TICK);
        }
        patched.note_packet(Tick(101), Duration::ZERO);
        let (tick, read_after) = patched.context.pending.take().unwrap();
        patched.update(tick, read_after, &ping, TICK);
        upstream.update(Tick(101), Duration::ZERO, &ping, TICK);
        assert_eq!(patched.current_estimate(), upstream.current_estimate());
    }
}
