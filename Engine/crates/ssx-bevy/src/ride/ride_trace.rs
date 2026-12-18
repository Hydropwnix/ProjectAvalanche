use std::io::Write as _;

use bevy::prelude::*;
use ssx_physics::rider::RiderState;

use super::Ride;

// PORT(choice): a test option (absent in play): a file of the ride's per-step state for a comparison with `ride_sim`
// and the original's rows in Xenia; the console writes no such file.
#[derive(Resource)]
pub struct RideTraceFile {
    out: Option<std::io::BufWriter<std::fs::File>>,
    path: std::path::PathBuf,
    last: u64,
}

impl RideTraceFile {
    pub fn create(path: &std::path::Path) -> std::io::Result<Self> {
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        writeln!(out, "{HEADER}")?;
        Ok(Self { out: Some(out), path: path.to_path_buf(), last: 0 })
    }
}

const HEADER: &str = "t\tstate\tair\twing\tjump\tqx\tqy\tqz\tqw\tpx\tpy\tpz\tvx\tvy\tvz\tkmh\twx\twy\twz\tww\tprewind\t\
spin_v\ton_ground\twipeout\tparticle\tlean\tstep\tdpad_x\tdpad_y\tsteer\tclassic\tspin_deg\tspin_vel_deg\t\
spin_chosen_deg\tspin_target_deg\tticks_to_land\trace_s\tracers";

pub(super) fn write(ride: Res<Ride>, file: Option<ResMut<RideTraceFile>>) {
    let Some(mut file) = file else { return };
    let step = ride.steps;
    if step == file.last || step == 0 {
        return;
    }
    file.last = step;
    let Some(out) = file.out.as_mut() else { return };
    let ok = row(out, step, &ride.state, &ride.input, ride.classic()).is_ok()
        && racers(out, &ride.session).is_ok()
        && (!step.is_multiple_of(30) || out.flush().is_ok());
    if !ok {
        warn!("--ride-trace {}: the write failed; no more rows", file.path.display());
        file.out = None;
    }
}

fn row(
    out: &mut impl std::io::Write,
    step: u64,
    s: &RiderState,
    input: &ssx_physics::rider::Input,
    classic: bool,
) -> std::io::Result<()> {
    let (q, p, v, w) = (s.traj_orientation, s.traj, s.traj_velocity, s.filtered_angular_velocity);
    let kmh = v.length() * ssx_physics::KMH_PER_M_PER_TICK;
    let a = &s.air;
    write!(
        out,
        "{:.4}\t{:?}\t{}\t{}\t{}\t{:.6}\t{:.6}\t{:.6}\t{:.6}\t{:.3}\t{:.3}\t{:.3}\t{:.5}\t{:.5}\t{:.5}\t{kmh:.2}\t{:.6}\t\
         {:.6}\t{:.6}\t{:.6}\t{:.4}\t{:.5}\t{}\t{}\t{}\t{:+.4}\t{step}\t{}\t{}\t{:.3}\t{}\t{:.3}\t{:.5}\t{:.5}\t{:.5}\t{:.4}",
        step as f32 / ssx_physics::SIM_HZ,
        s.state,
        u8::from(s.in_air()),
        u8::from(s.state.is_wingsuit()),
        u8::from(input.jump),
        q.x,
        q.y,
        q.z,
        q.w,
        p.x,
        p.y,
        p.z,
        v.x,
        v.y,
        v.z,
        w.x,
        w.y,
        w.z,
        w.w,
        s.prewind,
        a.spin.vel,
        u8::from(s.on_ground),
        u8::from(s.landing.tumbling),
        u8::from(s.board_particle.enabled),
        s.kin.lean_norm,
        input.dpad.x,
        input.dpad.y,
        input.steer,
        u8::from(classic),
        a.spin.angle.to_degrees(),
        a.spin.vel.to_degrees(),
        a.spin.chosen_target.to_degrees(),
        a.spin.target_vel.to_degrees(),
        a.ticks_to_land.min(9999.0),
    )
}

fn racers(out: &mut impl std::io::Write, session: &ssx_physics::session::Session) -> std::io::Result<()> {
    write!(out, "\t{:.4}\t", session.event.clock.seconds)?;
    let Some(b) = session.bots.as_ref().filter(|b| !b.bots.is_empty()) else { return writeln!(out, "-") };
    for (k, bot) in b.bots.iter().enumerate() {
        let r = session.event.racers.get(k).copied().unwrap_or_default();
        let p = bot.position;
        write!(
            out,
            "{}{k}:{}:{:.3}:{:.3}:{:.4}:{:.3},{:.3},{:.3}:{}:",
            if k == 0 { "" } else { ";" },
            r.clock_ms,
            r.descent,
            r.descent_lead,
            bot.clock.seconds,
            p.x,
            p.y,
            p.z,
            bot.contacts,
        )?;
        match bot.wipeout.as_ref().and_then(ssx_physics::session::bots::wipeout::Wipeout::time_scale_override) {
            Some(scale) => write!(out, "{scale:.3}")?,
            None => write!(out, "-")?,
        }
    }
    writeln!(out)
}
