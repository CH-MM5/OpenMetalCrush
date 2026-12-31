//! The race session on its own thread, ported from OpenMTM2 `src/worker/sim-worker.js` (its `tick`, `resume` and
//! `finish` handlers) and the race screen's side of it (`src/ui/screens/race.js`, `sim.call("tick")`): the session
//! steps at a fixed 1/60 s against the wall clock, catching up at most 0.25 s a tick (`catchUpOrigin`). The main
//! thread's controls come in through a channel; each tick's poses go out through a triple buffer, and the main thread
//! draws between the last two, as the race screen does with the worker's `previous` and `current`.

use crate::triple::{triple, Reader, Writer};
use crossbeam_channel::{Receiver, Sender};
use omc_render::{interpolate_object, MovedObject, TruckPose};
use omc_sim::session::{Command, Keys, RaceView, Snapshot, Sound};
use omc_sim::{Session, StepInput, STEP};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeliPathMode {
    Off,
    Direct,
    Path,
}

#[derive(Debug, Clone)]
pub enum HeliPreview {
    Direct([f64; 3]),
    Path(omc_sim::heli_flight::RescuePath),
}

/// What the main thread sends.
pub enum SimCommand {
    /// This frame's controls. Held keys replace the last; one-shot presses add up until a step takes them.
    Input(StepInput),
    /// A session command (the autopilot, GOLD's).
    Command(Command),
    /// A session command whose answer is sent back (`sim.call("command", ...)`: Save race's `savedRace`, the console's
    /// `laps`, GOLD's reverse, autopilot and slew).
    Ask(Command, Sender<omc_sim::session::CommandResult>),
    Pause(bool),
    HeliPathMode(HeliPathMode),
    /// The race is over: run the trucks still racing on fast for their times (`finish`).
    Finish,
    /// Set the Mudroom HARD/FIRM ghost trucks: replay-driven real session trucks appended after the normal entrants.
    HardGhosts(Vec<HardGhost>),
    /// Record the race for its instant replay from now on, every reply (`crate::replay`).
    Record(Box<omc_rules::replay::ReplayRecorder>),
    /// The recording so far, `last_seconds` of it or all, sent back (the pause menu's instant replay, the results').
    TakeReplay(Option<f64>, Sender<openphotex::mtm::replay::MtmReplay>),
    /// Crash damage's switch and codes (`crate::truck_damage`).
    CrashDamage(crate::truck_damage::CrashCommand),
    /// A network race: every tick's reply as net-race.js's `collect` reads it, with each truck's crash damage code,
    /// sent here (race.js `netTick(r, now)` after each `sim.call("tick")`).
    NetReplies(Sender<NetReply>),
    Quit,
}

/// One Mudroom HARD/FIRM ghost: the appended session truck index and the recording that drives it. The ghost's
/// recorded line is the replay; its local truck is a normal MTM2 body, so the live truck's collisions with it use the
/// stock truck-truck solver. HARD keeps this body on the replay; FIRM lets tiny rubs ease back onto the replay and
/// releases a ghost thrown considerably off course to real physics and the return helicopter. ELASTIC variants also
/// warp the recording's playback speed smoothly to stay near the live truck. Recorded times and splits never change.
pub struct HardGhost {
    pub truck: usize,
    pub playback: omc_rules::replay::Playback,
    pub controls: GhostControls,
    pub firm: bool,
    pub elastic: bool,
}

/// The recorded steering, accelerator and brake inputs of a ghost's truck, interpolated from the replay to the
/// degree the replay knows them: steering and throttle are in the records and samples; brakes and gear only in the
/// full records. Samples take no brake values, so unknown channels leave the live control alone.
pub struct GhostControls {
    steer: Vec<(f64, f64)>,
    rear_steer: Vec<(f64, f64)>,
    throttle: Vec<(f64, f64)>,
    brake_front: Vec<(f64, f64)>,
    brake_rear: Vec<(f64, f64)>,
    gear: Vec<(f64, i32)>,
}

impl GhostControls {
    pub fn new(replay: &openphotex::mtm::replay::MtmReplay) -> GhostControls {
        const TPS: f64 = openphotex::mtm::replay::REPLAY_TICKS_PER_SECOND as f64;
        let first = replay.records.iter().map(|r| r.time).fold(f64::INFINITY, f64::min);
        let first = if first.is_finite() { first } else { 0.0 };
        let mut ctl = GhostControls {
            steer: Vec::new(), rear_steer: Vec::new(), throttle: Vec::new(),
            brake_front: Vec::new(), brake_rear: Vec::new(), gear: Vec::new(),
        };
        let add = |list: &mut Vec<(f64, f64)>, t: f64, v: f64| list.push((t, v));
        for r in &replay.records {
            if r.kind != 0 || r.number != 0.0 {
                continue;
            }
            let t = (r.time - first) / TPS;
            if let Some(s) = r.steering {
                add(&mut ctl.steer, t, s[0]);
                add(&mut ctl.rear_steer, t, s[1]);
            }
            if let Some(v) = r.throttle {
                add(&mut ctl.throttle, t, v);
            }
            if let Some(v) = r.brake_front {
                add(&mut ctl.brake_front, t, v);
            }
            if let Some(v) = r.brake_rear {
                add(&mut ctl.brake_rear, t, v);
            }
            if let Some(g) = r.gear {
                ctl.gear.push((t, g.round() as i32));
            }
        }
        for sm in replay.samples.iter().flatten() {
            if sm.number != 0.0 || sm.time < first {
                continue;
            }
            let t = (sm.time - first) / TPS;
            add(&mut ctl.steer, t, sm.steering[0]);
            add(&mut ctl.rear_steer, t, sm.steering[1]);
            add(&mut ctl.throttle, t, sm.throttle);
        }
        let sort = |list: &mut Vec<(f64, f64)>| list.sort_by(|a, b| a.0.total_cmp(&b.0));
        sort(&mut ctl.steer);
        sort(&mut ctl.rear_steer);
        sort(&mut ctl.throttle);
        sort(&mut ctl.brake_front);
        sort(&mut ctl.brake_rear);
        ctl.gear.sort_by(|a, b| a.0.total_cmp(&b.0));
        ctl
    }

    fn channel(points: &[(f64, f64)], t: f64) -> Option<f64> {
        let first = points.first()?;
        if t <= first.0 {
            return Some(first.1);
        }
        let last = points.last()?;
        if t >= last.0 {
            return Some(last.1);
        }
        let i = points.partition_point(|p| p.0 <= t);
        if i == 0 {
            return Some(first.1);
        }
        let (a, b) = (points[i - 1], points[i]);
        let k = if (b.0 - a.0).abs() < 1e-9 { 1.0 } else { (t - a.0) / (b.0 - a.0) };
        Some(a.1 + (b.1 - a.1) * k)
    }

    /// Puts the recorded inputs known at `t` (seconds into the recording) on a released ghost truck; channels the
    /// replay does not know are left as they are.
    pub fn apply(&self, t: f64, controls: &mut openphotex_sim::mtm2::ControlState) {
        if let Some(v) = Self::channel(&self.steer, t) { controls.steer = v; }
        if let Some(v) = Self::channel(&self.rear_steer, t) { controls.rear_steer = v; }
        if let Some(v) = Self::channel(&self.throttle, t) { controls.throttle = v.clamp(0.0, 1.0); }
        if let Some(v) = Self::channel(&self.brake_front, t) { controls.brake_front = v.clamp(0.0, 1.0); }
        if let Some(v) = Self::channel(&self.brake_rear, t) { controls.brake_rear = v.clamp(0.0, 1.0); }
        if let Some(&(_, g)) = self.gear.iter().rev().find(|&&(at, _)| at <= t).or_else(|| self.gear.first().map(|x| x)) {
            if (openphotex_sim::mtm2::gear::PARK..=openphotex_sim::mtm2::gear::THIRD).contains(&g) {
                controls.gear = g;
            }
        }
    }
}

/// A FIRM ghost's helicopter carry back to its recorded line: a cubic Hermite curve from where the loose truck
/// stopped to the recorded pose it will have at `land_time`, arriving with the recording's exact velocity and
/// angular rates so the handoff to the follow phase has no speed-up jerk.
#[derive(Debug, Clone)]
struct FirmReturn {
    since: f64,
    land_time: f64,
    from_pos: [f64; 3],
    to_pos: [f64; 3],
    from_euler: [f64; 3],
    to_euler: [f64; 3],
    end_vel: [f64; 3],
    end_euler_rate: [f64; 3],
}

#[derive(Debug, Clone)]
enum FirmPhase {
    /// Following the recorded replay (also the only phase a HARD ghost has).
    Solid,
    /// FIRM ghost released to real physics after a bump; it stays a free truck for `FIRM_LOOSE_S`.
    Loose { since: f64 },
    /// FIRM ghost being carried by the helicopter to its recorded place and time, arriving at recorded velocity.
    Returning(FirmReturn),
    /// FIRM ghost following its recorded place, time and velocity `FIRM_FOLLOW_CLEARANCE_FT` above the track with
    /// the helicopter overhead, still intangible, until `until` so the live driver can get clear.
    Following { until: f64 },
    /// FIRM ghost being lowered smoothly from the follow height onto the recorded track, since `since`.
    Landing { since: f64 },
}

struct HardGhostState {
    truck: usize,
    playback: omc_rules::replay::Playback,
    controls: GhostControls,
    /// The lineup grid offset from the replay's first pose; decays to zero over the launch blend window.
    grid_offset: [f64; 3],
    /// FIRM: a shoved ghost is released from its replay, then flown back to it.
    firm: bool,
    /// ELASTIC HARD/FIRM: warp the replay clock smoothly to stay near the live truck.
    elastic: bool,
    elastic_offset: f64,
    elastic_rate: f64,
    elastic_prev_time: Option<f64>,
    /// FIRM: the small displacement from repeated rubs, eased back onto the recorded line each tick.
    rub_offset: [f64; 3],
    /// FIRM: the small heading error from repeated rubs, eased back to the recorded heading.
    rub_yaw: f64,
    /// FIRM: the last step's truck-collision force was carried past the replay placement and applied this step.
    rub_force: bool,
    phase: FirmPhase,
    /// The recovery helicopter drawn over this ghost (published through the truck's frame for the renderer).
    heli_prev: Option<omc_sim::heli_flight::HeliVisual>,
    heli_now: Option<omc_sim::heli_flight::HeliVisual>,
}

impl HardGhostState {
    /// The recorded playback clock at `sim_time`, advancing at `elastic_rate` from the last update so poses
    /// interpolate smoothly between ticks (the offset is where the clock stood at `elastic_prev_time`).
    fn playback_time(&self, sim_time: f64) -> f64 {
        if !self.elastic {
            return sim_time;
        }
        match self.elastic_prev_time {
            Some(anchor) => anchor + self.elastic_offset + self.elastic_rate * (sim_time - anchor),
            None => sim_time + self.elastic_offset,
        }
    }

    /// Seconds into the recording at `sim_time`.
    fn playback_t(&self, sim_time: f64) -> f64 {
        self.playback_time(sim_time) - self.playback.start_time()
    }

    /// ELASTIC ghosts only warp their clock while on the rail; once loose or under the helicopter, hold the
    /// playback offset fixed and continue at 1x so the return target at `land_time` stays exactly where it was
    /// aimed and the clock resumes smoothly from that offset when the ghost turns solid again.
    fn freeze_elastic_clock(&mut self, sim_time: f64) {
        if !self.elastic {
            return;
        }
        let play = self.playback_time(sim_time);
        self.elastic_offset = play - sim_time;
        self.elastic_rate = 1.0;
        self.elastic_prev_time = Some(sim_time);
    }
}

/// How long a solid ghost blends from its new grid slot onto its recorded replay line after the green.
const HARD_GHOST_GRID_BLEND_S: f64 = 0.8;
/// FIRM: a bump is carried off the recorded line by at most this far before the helicopter is called. Light and
/// moderate hits just wobble the ghost off its line and let it drift back; only a heavier hit that knocks it much
/// farther off route goes loose and gets recovered.
const FIRM_RUB_RELEASE_FT: f64 = 18.0;
/// FIRM: a bump may also twist the ghost this far off its recorded heading before the helicopter is called.
const FIRM_RUB_RELEASE_YAW: f64 = 0.65;
/// FIRM: time constant for a wobble to be carried smoothly back onto the recorded line.
const FIRM_RUB_SPRING_S: f64 = 1.2;
/// FIRM: a single contact with the live truck changing the ghost's body velocity by more than this (ft/s) knocks
/// it off course at once rather than letting it wobble back. With the stock collision force now reaching the ghost
/// body this is a real velocity change: light hits stay on the rail and recover, heavier ones go loose for recovery.
const FIRM_HARD_HIT_DV_FT_S: f64 = 14.0;
/// FIRM: a brush against scenery or another ghost only releases a hard hit above this much body-velocity change
/// (ft/s); a light glance does not call the helicopter or build up into one.
const FIRM_GLANCING_HIT_DV_FT_S: f64 = 22.0;
/// FIRM: how long a released ghost stays a loose physical truck off course before the helicopter starts bringing it back.
const FIRM_LOOSE_S: f64 = 3.0;
/// FIRM: how long the helicopter takes to bring a loose ghost back to its recorded place and time.
const FIRM_RETURN_S: f64 = 5.0;
/// FIRM: how high the return flight lifts the ghost truck, in feet.
const FIRM_RETURN_ARC_FT: f64 = 24.0;
/// FIRM: after the return flight, how long the helicopter follows the ghost's recorded line just above the track
/// while it stays intangible, so the live driver has time to move.
const FIRM_FOLLOW_S: f64 = 1.0;
/// FIRM: how high above the recorded track the ghost is carried during that follow.
const FIRM_FOLLOW_CLEARANCE_FT: f64 = 6.0;
/// FIRM: how long the short smooth set-down from the follow height onto the track takes.
const FIRM_LAND_S: f64 = 0.35;

/// The distance threshold at which a ghost that overlapped the player at the start/reset can become solid.
const HARD_GHOST_ARM_DIST: f64 = 14.0;
/// After the green (or after the player's rescue), how long before a hard ghost may turn solid.
const HARD_GHOST_ARM_DELAY: f64 = 0.75;

fn smoothstep01(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// A recorded pose at `sim_time` on the torus copy nearest `player_pos`, lifted `y_lift` feet, and the blend from
/// the grid slot (`grid_blend`).
fn replay_pose_at(
    world_ft: f64, player_pos: [f64; 3], ghost: &HardGhostState, sim_time: f64, grid_blend: f64, y_lift: f64,
    rub: bool,
) -> Option<([f64; 3], [f64; 9], [f64; 3])> {
    let t_rel = ghost.playback_t(sim_time);
    if t_rel > ghost.playback.duration {
        return None;
    }
    let frame = ghost.playback.at(t_rel.max(0.0));
    let Some(Some(p)) = frame.trucks.first() else { return None };
    let on_line = omc_rules::replay::nearest_copy(p.pos, player_pos, world_ft);
    let mut pos = [
        on_line[0] + ghost.grid_offset[0] * grid_blend,
        on_line[1] + ghost.grid_offset[1] * grid_blend + y_lift,
        on_line[2] + ghost.grid_offset[2] * grid_blend,
    ];
    let (mut matrix, mut euler) = (p.matrix, p.euler);
    if rub && (ghost.rub_offset != [0.0; 3] || ghost.rub_yaw != 0.0) {
        pos[0] += ghost.rub_offset[0];
        pos[1] += ghost.rub_offset[1];
        pos[2] += ghost.rub_offset[2];
        if ghost.rub_yaw != 0.0 {
            euler[2] += ghost.rub_yaw;
            openphotex_sim::mtm2::euler_to_matrix(euler[0], euler[1], euler[2], &mut matrix);
        }
    }
    Some((pos, matrix, euler))
}

/// The recorded body velocity and angular rates at `sim_time`, from the playback curve's local derivative so
/// airborne and helicopter motion keeps its full 3D velocity and roll/pitch/yaw rates.
fn replay_motion(ghost: &HardGhostState, world_ft: f64, sim_time: f64) -> ([f64; 3], [f64; 3]) {
    let dur = ghost.playback.duration;
    let t = ghost.playback_t(sim_time).clamp(0.0, dur);
    let eps = 1.0 / 240.0;
    let (t0, t1) = ((t - eps).max(0.0), (t + eps).min(dur));
    let frame_at = |at: f64| ghost.playback.at(at).trucks.first().copied().flatten();
    let (Some(a), Some(b)) = (frame_at(t0), frame_at(t1)) else {
        let fwd = frame_at(t).map_or(0.0, |p| p.forward);
        return ([0.0, 0.0, fwd], [0.0; 3]);
    };
    let dt = t1 - t0;
    if dt <= 1e-9 {
        return ([0.0, 0.0, b.forward], [0.0; 3]);
    }
    let pa = omc_rules::replay::nearest_copy(a.pos, b.pos, world_ft);
    let wv = [(b.pos[0] - pa[0]) / dt, (b.pos[1] - pa[1]) / dt, (b.pos[2] - pa[2]) / dt];
    // Body axes are the columns of the row-major body-to-world matrix.
    let cur = frame_at(t).unwrap_or(b);
    let m = cur.matrix;
    let body_v = [
        m[0] * wv[0] + m[3] * wv[1] + m[6] * wv[2],
        m[1] * wv[0] + m[4] * wv[1] + m[7] * wv[2],
        m[2] * wv[0] + m[5] * wv[1] + m[8] * wv[2],
    ];
    // World angular velocity from Rb * Ra^T = I + [w x] dt.
    let ra = a.matrix;
    let rb = b.matrix;
    // D = Rb * Ra^T
    let mut d = [0.0; 9];
    for r in 0..3 {
        for c in 0..3 {
            d[r * 3 + c] = rb[r * 3] * ra[c * 3]
                + rb[r * 3 + 1] * ra[c * 3 + 1]
                + rb[r * 3 + 2] * ra[c * 3 + 2];
        }
    }
    let ww = [(d[7] - d[5]) / (2.0 * dt), (d[2] - d[6]) / (2.0 * dt), (d[3] - d[1]) / (2.0 * dt)];
    let body_w = [
        m[0] * ww[0] + m[3] * ww[1] + m[6] * ww[2],
        m[1] * ww[0] + m[4] * ww[1] + m[7] * ww[2],
        m[2] * ww[0] + m[5] * ww[1] + m[8] * ww[2],
    ];
    (body_v, body_w)
}

/// The recording's world-space velocity at `sim_time`, wrapping across the world seam like the playback.
fn replay_world_velocity(ghost: &HardGhostState, world_ft: f64, sim_time: f64) -> [f64; 3] {
    let dur = ghost.playback.duration;
    let t = ghost.playback_t(sim_time).clamp(0.0, dur);
    let eps = 1.0 / 240.0;
    let (t0, t1) = ((t - eps).max(0.0), (t + eps).min(dur));
    let dt = t1 - t0;
    if dt <= 1e-9 {
        return [0.0; 3];
    }
    let frame_at = |at: f64| ghost.playback.at(at).trucks.first().copied().flatten();
    let (Some(a), Some(b)) = (frame_at(t0), frame_at(t1)) else { return [0.0; 3] };
    let pa = omc_rules::replay::nearest_copy(a.pos, b.pos, world_ft);
    [(b.pos[0] - pa[0]) / dt, (b.pos[1] - pa[1]) / dt, (b.pos[2] - pa[2]) / dt]
}

/// The recording's Euler angular rates at `sim_time`.
fn replay_euler_rate(ghost: &HardGhostState, sim_time: f64) -> [f64; 3] {
    let dur = ghost.playback.duration;
    let t = ghost.playback_t(sim_time).clamp(0.0, dur);
    let eps = 1.0 / 240.0;
    let (t0, t1) = ((t - eps).max(0.0), (t + eps).min(dur));
    let dt = t1 - t0;
    if dt <= 1e-9 {
        return [0.0; 3];
    }
    let frame_at = |at: f64| ghost.playback.at(at).trucks.first().copied().flatten();
    let (Some(a), Some(b)) = (frame_at(t0), frame_at(t1)) else { return [0.0; 3] };
    let mut rate = [0.0; 3];
    for k in 0..3 {
        let d = if k == 2 { omc_sim::heli_flight::wrap_pi(b.euler[k] - a.euler[k]) } else { b.euler[k] - a.euler[k] };
        rate[k] = d / dt;
    }
    rate
}

/// Cubic Hermite value from `p0` at rest to `p1` arriving with velocity `v1` over `duration` seconds.
fn hermite_value(p0: f64, v0: f64, p1: f64, v1: f64, elapsed: f64, duration: f64) -> f64 {
    let duration = duration.max(1e-9);
    let u = (elapsed / duration).clamp(0.0, 1.0);
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * p0
        + (u3 - 2.0 * u2 + u) * duration * v0
        + (-2.0 * u3 + 3.0 * u2) * p1
        + (u3 - u2) * duration * v1
}

/// The return flight's pose at `sim_time`: it starts from rest at the loose truck, arcs up over the carry, and
/// arrives on the recorded line with the recording's own velocity and heading rate at `land_time`.
fn firm_return_at(f: &FirmReturn, sim_time: f64) -> ([f64; 3], [f64; 3]) {
    let duration = (f.land_time - f.since).max(0.001);
    let elapsed = (sim_time - f.since).clamp(0.0, duration);
    let mut pos = [0.0; 3];
    for k in 0..3 {
        pos[k] = hermite_value(f.from_pos[k], 0.0, f.to_pos[k], f.end_vel[k], elapsed, duration);
    }
    let u = (elapsed / duration).clamp(0.0, 1.0);
    pos[1] += 16.0 * u * u * (1.0 - u) * (1.0 - u) * FIRM_RETURN_ARC_FT;
    let mut euler = [0.0; 3];
    for k in 0..3 {
        let delta = if k == 2 {
            omc_sim::heli_flight::wrap_pi(f.to_euler[k] - f.from_euler[k])
        } else {
            f.to_euler[k] - f.from_euler[k]
        };
        euler[k] = f.from_euler[k] + hermite_value(0.0, 0.0, delta, f.end_euler_rate[k], elapsed, duration);
    }
    (pos, euler)
}

/// Starts the carry back: target the recorded pose (six feet up) at `since + FIRM_RETURN_S`, with its recorded
/// world velocity and Euler rates so the arrival matches the follow phase exactly.
fn begin_firm_return(
    ghost: &HardGhostState, from_pos: [f64; 3], from_euler: [f64; 3], since: f64, world_ft: f64,
) -> FirmReturn {
    let land_time = since + FIRM_RETURN_S;
    let target = replay_truck_at_clamped(ghost, land_time);
    let still_recording = ghost.playback_t(land_time) <= ghost.playback.duration;
    let (to_pos, to_euler, end_vel, end_euler_rate) = match target {
        Some(p) if still_recording => {
            let near = omc_rules::replay::nearest_copy(p.pos, from_pos, world_ft);
            (
                [near[0], near[1] + FIRM_FOLLOW_CLEARANCE_FT, near[2]],
                p.euler,
                replay_world_velocity(ghost, world_ft, land_time),
                replay_euler_rate(ghost, land_time),
            )
        }
        _ => (from_pos, from_euler, [0.0; 3], [0.0; 3]),
    };
    FirmReturn { since, land_time, from_pos, to_pos, from_euler, to_euler, end_vel, end_euler_rate }
}

/// The exact pose to draw a kinematic (non-loose) ghost at `sim_time`.
fn ghost_pose_at(session: &omc_sim::Session, ghost: &HardGhostState, sim_time: f64, grid_blend: f64) -> Option<([f64; 3], [f64; 9], [f64; 3])> {
    let world_ft = session.world.world_ft;
    let player_pos = session.trucks.first().map_or([0.0; 3], |t| t.state.pos);
    match &ghost.phase {
        FirmPhase::Loose { .. } => None,
        FirmPhase::Solid => replay_pose_at(world_ft, player_pos, ghost, sim_time, grid_blend, 0.0, true),
        FirmPhase::Returning(flight) => {
            if sim_time >= flight.land_time {
                return replay_pose_at(world_ft, player_pos, ghost, sim_time, 0.0, FIRM_FOLLOW_CLEARANCE_FT, false);
            }
            let (pos, euler) = firm_return_at(flight, sim_time);
            let mut matrix = [0.0; 9];
            openphotex_sim::mtm2::euler_to_matrix(euler[0], euler[1], euler[2], &mut matrix);
            Some((pos, matrix, euler))
        }
        FirmPhase::Following { .. } => replay_pose_at(world_ft, player_pos, ghost, sim_time, 0.0, FIRM_FOLLOW_CLEARANCE_FT, false),
        FirmPhase::Landing { since } => {
            let u = ((sim_time - since) / FIRM_LAND_S).clamp(0.0, 1.0);
            let lift = FIRM_FOLLOW_CLEARANCE_FT * (1.0 - smoothstep01(u));
            replay_pose_at(world_ft, player_pos, ghost, sim_time, 0.0, lift, false)
        }
    }
}

/// Puts a hard ghost's local truck on its recorded pose and velocity at `sim_time`, lifted `y_lift` feet above the
/// recorded track (and optionally forcing its collider state). Returns the placed position and heading, or None
/// once the recording has ended (the ghost is parked and disarmed). The truck is real: pair tests read its mass,
/// hull and velocity.
fn place_ghost_on_replay(
    session: &mut omc_sim::Session, ghost: &HardGhostState, sim_time: f64, grid_blend: f64, y_lift: f64,
    collidable: Option<bool>, rub: bool,
) -> Option<([f64; 3], f64)> {
    let t_rel = ghost.playback_t(sim_time);
    if t_rel > ghost.playback.duration {
        if let Some(t) = session.trucks.get_mut(ghost.truck) {
            t.collidable = false;
        }
        return None;
    }
    let frame = ghost.playback.at(t_rel);
    let Some(Some(p)) = frame.trucks.first() else {
        if let Some(t) = session.trucks.get_mut(ghost.truck) {
            t.collidable = false;
        }
        return None;
    };
    let world_ft = session.world.world_ft;
    let player_pos = session.trucks.first().map_or(p.pos, |t| t.state.pos);
    let on_line = omc_rules::replay::nearest_copy(p.pos, player_pos, world_ft);
    let mut pos = [
        on_line[0] + ghost.grid_offset[0] * grid_blend,
        on_line[1] + ghost.grid_offset[1] * grid_blend + y_lift,
        on_line[2] + ghost.grid_offset[2] * grid_blend,
    ];
    let (mut matrix, mut euler) = (p.matrix, p.euler);
    if rub && (ghost.rub_offset != [0.0; 3] || ghost.rub_yaw != 0.0) {
        pos[0] += ghost.rub_offset[0];
        pos[1] += ghost.rub_offset[1];
        pos[2] += ghost.rub_offset[2];
        if ghost.rub_yaw != 0.0 {
            euler[2] += ghost.rub_yaw;
            openphotex_sim::mtm2::euler_to_matrix(euler[0], euler[1], euler[2], &mut matrix);
        }
    }
    let (bvel, rates) = replay_motion(ghost, world_ft, sim_time);
    if let Some(t) = session.trucks.get_mut(ghost.truck) {
        t.autopilot = false;
        t.remote = false;
        t.ghost_rail = true;
        if let Some(c) = collidable {
            t.collidable = c;
        }
        t.state.pos = pos;
        t.state.prev_pos = pos;
        t.state.euler = euler;
        t.state.matrix = matrix;
        t.state.prev_matrix = matrix;
        t.state.rates = rates;
        t.state.bvel = bvel;
        t.state.ext_force = [0.0; 3];
        t.state.ext_moment = [0.0; 3];
        t.state.heli_timer = 0.0;
        t.state.controls.throttle = 0.0;
        t.state.controls.brake_front = 0.0;
        t.state.controls.brake_rear = 0.0;
        t.state.controls.steer = 0.0;
        t.state.controls.rear_steer = 0.0;
        t.state.controls.gear = openphotex_sim::mtm2::constants::gear::FIRST;
    }
    Some((pos, euler[2]))
}

/// Puts a hard ghost's local truck exactly on its recorded pose and velocity at `sim_time`; false once the recording
/// has ended.
fn place_hard_ghost(session: &mut omc_sim::Session, ghost: &HardGhostState, sim_time: f64, grid_blend: f64) -> bool {
    place_ghost_on_replay(session, ghost, sim_time, grid_blend, 0.0, None, true).is_some()
}

/// Puts a solid ghost on its replay pose for this tick. HARD clears any truck-collision force from the last pair
/// test, staying on its rail. FIRM keeps that force until `step_truck_physics` applies it this tick, so both trucks
/// get the stock collision response instead of the ghost's half being wiped by the replay reset; the resulting body
/// displacement is captured into its carried rub offset after the step.
fn place_solid_ghost_for_tick(
    session: &mut omc_sim::Session, ghost: &mut HardGhostState, sim_time: f64, grid_blend: f64,
) -> bool {
    let kept = if ghost.firm {
        session.trucks.get(ghost.truck).map(|t| (t.state.ext_force, t.state.ext_moment))
    } else {
        None
    };
    let live = place_hard_ghost(session, ghost, sim_time, grid_blend);
    if let Some((f, m)) = kept {
        if let Some(t) = session.trucks.get_mut(ghost.truck) {
            t.state.ext_force = f;
            t.state.ext_moment = m;
        }
        ghost.rub_force = f != [0.0; 3] || m != [0.0; 3];
    } else {
        ghost.rub_force = false;
    }
    live
}

/// Places the FIRM ghost on its recorded line at `sim_time`, `FIRM_FOLLOW_CLEARANCE_FT` above the track, holding it
/// intangible; returns its position and heading for the helicopter that follows right above it.
fn place_following_ghost(session: &mut omc_sim::Session, ghost: &HardGhostState, sim_time: f64) -> Option<([f64; 3], f64)> {
    place_ghost_on_replay(session, ghost, sim_time, 0.0, FIRM_FOLLOW_CLEARANCE_FT, Some(false), false)
}

/// The recorded pose at `sim_time`, clamped to the recording so a landing can always be aimed at the last pose.
fn replay_truck_at_clamped(ghost: &HardGhostState, sim_time: f64) -> Option<omc_rules::replay::PlayedTruck> {
    let t_rel = ghost.playback_t(sim_time).clamp(0.0, ghost.playback.duration);
    ghost.playback.at(t_rel).trucks.first().copied().flatten()
}

/// Puts a returning ghost truck at `pos` facing `euler`, soft and out of the way; it lands at zero local speed
/// while the return flight is under way. The final landing sets the recorded speed and heading.
fn place_returning_ghost(truck: &mut omc_sim::session::Truck, pos: [f64; 3], euler: [f64; 3]) {
    let mut matrix = [0.0; 9];
    openphotex_sim::mtm2::euler_to_matrix(euler[0], euler[1], euler[2], &mut matrix);
    truck.autopilot = false;
    truck.remote = false;
    truck.ghost_rail = true;
    truck.collidable = false;
    truck.state.pos = pos;
    truck.state.prev_pos = pos;
    truck.state.euler = euler;
    truck.state.matrix = matrix;
    truck.state.prev_matrix = matrix;
    truck.state.rates = [0.0; 3];
    truck.state.bvel = [0.0; 3];
    truck.state.ext_force = [0.0; 3];
    truck.state.ext_moment = [0.0; 3];
    truck.state.heli_timer = 0.0;
    truck.state.controls.throttle = 0.0;
    truck.state.controls.brake_front = 0.0;
    truck.state.controls.brake_rear = 0.0;
    truck.state.controls.steer = 0.0;
    truck.state.controls.rear_steer = 0.0;
    truck.state.controls.gear = openphotex_sim::mtm2::constants::gear::FIRST;
}

/// ELASTIC HARD/FIRM: steps the playback clock toward staying near the live truck, easing the rate over
/// `ELASTIC_RATE_SMOOTH_S` and clamping at the recording's bounds just like soft ELASTIC ghosts.
fn update_elastic_ghost(
    ghost: &mut HardGhostState, sim_time: f64, started: bool, player_pos: Option<[f64; 3]>, world_ft: f64,
) {
    if !ghost.elastic {
        return;
    }
    let start = ghost.playback.start_time();
    let prev = ghost.elastic_prev_time.replace(sim_time);
    if !started || sim_time < start {
        ghost.elastic_offset = 0.0;
        ghost.elastic_rate = 1.0;
        return;
    }
    let Some(prev) = prev else { return };
    if sim_time < prev - 0.05 {
        ghost.elastic_offset = 0.0;
        ghost.elastic_rate = 1.0;
        return;
    }
    let dt = (sim_time - prev).clamp(0.0, 0.1);
    if dt <= 0.0 {
        return;
    }
    // Move the clock to `sim_time` at the rate that held until now, then ease the rate for the coming ticks.
    ghost.elastic_offset += (ghost.elastic_rate - 1.0) * dt;
    let play_rel = (sim_time + ghost.elastic_offset - start).clamp(0.0, ghost.playback.duration);
    let target = match (ghost.playback.at(play_rel).trucks.first().copied().flatten(), player_pos) {
        (Some(p), Some(player)) => {
            let ahead = crate::ghost_race::elastic_gap_ahead(&p, player, world_ft);
            crate::ghost_race::elastic_rate_for_gap(ahead)
        }
        _ => 1.0,
    };
    let k = 1.0 - (-dt / crate::ghost_race::ELASTIC_RATE_SMOOTH_S).exp();
    ghost.elastic_rate += (target - ghost.elastic_rate) * k;
    let min_off = start - sim_time;
    let max_off = start + ghost.playback.duration - sim_time;
    ghost.elastic_offset = ghost.elastic_offset.clamp(min_off, max_off);
}

/// The body-velocity change (ft/s) a collision this step gave a ghost, against its recorded body velocity.
fn firm_velocity_kick(recorded_bvel: [f64; 3], actual_bvel: [f64; 3]) -> f64 {
    let dvx = actual_bvel[0] - recorded_bvel[0];
    let dvy = actual_bvel[1] - recorded_bvel[1];
    let dvz = actual_bvel[2] - recorded_bvel[2];
    (dvx * dvx + dvy * dvy + dvz * dvz).sqrt()
}

/// FIRM: lets a small rub nudge the ghost off its recorded line and eases it back over `FIRM_RUB_SPRING_S`. Returns
/// true once the carried offset or yaw is large enough to call the helicopter: a single hard hit, an object hit that
/// throws it off considerably, or enough repeated small bumps that the ghost no longer resembles its recorded line.
fn firm_rub_after_step(
    ghost: &mut HardGhostState, rec_pos: [f64; 3], rec_euler: [f64; 3], actual_pos: [f64; 3], actual_euler: [f64; 3],
    contacted: bool, object_hit: bool, dt: f64,
) -> bool {
    let decay = (-dt.max(0.0) / FIRM_RUB_SPRING_S).exp();
    if contacted || object_hit {
        // The carried offset moved with the ghost; whatever is beyond it is this step's new shove.
        let push_x = actual_pos[0] - (rec_pos[0] + ghost.rub_offset[0]);
        let push_z = actual_pos[2] - (rec_pos[2] + ghost.rub_offset[2]);
        let push_yaw = omc_sim::heli_flight::wrap_pi(actual_euler[2] - (rec_euler[2] + ghost.rub_yaw));
        ghost.rub_offset[0] = (ghost.rub_offset[0] + push_x) * decay;
        ghost.rub_offset[2] = (ghost.rub_offset[2] + push_z) * decay;
        ghost.rub_yaw = (ghost.rub_yaw + push_yaw) * decay;
    } else {
        ghost.rub_offset[0] *= decay;
        ghost.rub_offset[2] *= decay;
        ghost.rub_yaw *= decay;
    }
    if ghost.rub_offset[0].abs() < 1e-4 { ghost.rub_offset[0] = 0.0; }
    if ghost.rub_offset[2].abs() < 1e-4 { ghost.rub_offset[2] = 0.0; }
    if ghost.rub_yaw.abs() < 1e-5 { ghost.rub_yaw = 0.0; }
    let dist = ghost.rub_offset[0].hypot(ghost.rub_offset[2]);
    dist > FIRM_RUB_RELEASE_FT || ghost.rub_yaw.abs() > FIRM_RUB_RELEASE_YAW
}

/// Runs each ghost's pre-step state machine: HARD stays on its replay; FIRM can be loose for 2 s, then is flown
/// back over 5 s to its recorded place and time, follows six feet above the track under the helicopter for 1 s
/// while intangible, and is set down and becomes solid again when clear. Also arms/disarms colliders: a ghost is
/// intangible until the race has run briefly and it is clear of the player, and during a player rescue.
fn sync_hard_ghosts(session: &mut omc_sim::Session, ghosts: &mut [HardGhostState], arm_at: &mut f64) {
    let view = session.race_view();
    let started = view.as_ref().is_some_and(|v| v.started);
    let clock = view.as_ref().map_or(0.0, |v| v.clock);
    let player_heli = session.trucks.first().is_some_and(|t| t.state.heli_timer > 0.0);
    if !started || player_heli {
        *arm_at = clock.max(0.0) + HARD_GHOST_ARM_DELAY;
    }
    let sim_time = session.sim_time();
    let grid_blend = if started { (1.0 - clock / HARD_GHOST_GRID_BLEND_S).clamp(0.0, 1.0) } else { 1.0 };
    let world_ft = session.world.world_ft;
    let player_pos = session.trucks.first().map(|t| t.state.pos);
    for g in ghosts.iter_mut() {
        if g.elastic {
            if matches!(g.phase, FirmPhase::Solid) {
                update_elastic_ghost(g, sim_time, started, player_pos, world_ft);
            } else {
                g.freeze_elastic_clock(sim_time);
            }
        }
        g.heli_prev = g.heli_now;
        g.heli_now = None;
        let phase = g.phase.clone();
        match phase {
            FirmPhase::Loose { since } => {
                // Real physics owns the bumped ghost. It stays solid to the live truck while it tumbles, still
                // driven by the recording's steering, throttle and brakes so a bump does not make it go limp.
                let t_rel = g.playback_t(sim_time);
                if let Some(t) = session.trucks.get_mut(g.truck) {
                    t.collidable = true;
                    t.ghost_rail = false;
                    g.controls.apply(t_rel, &mut t.state.controls);
                }
                if sim_time >= since + FIRM_LOOSE_S {
                    if let Some(t) = session.trucks.get(g.truck) {
                        let flight = begin_firm_return(g, t.state.pos, t.state.euler, sim_time, world_ft);
                        g.phase = FirmPhase::Returning(flight);
                    }
                    if let Some(t) = session.trucks.get_mut(g.truck) {
                        t.collidable = false;
                    }
                }
                continue;
            }
            FirmPhase::Returning(flight) => {
                if sim_time < flight.land_time {
                    let (pos, euler) = firm_return_at(&flight, sim_time);
                    if let Some(t) = session.trucks.get_mut(g.truck) {
                        place_returning_ghost(t, pos, euler);
                    }
                    g.heli_now = Some(omc_sim::heli_flight::HeliVisual {
                        pos: [pos[0], pos[1] + omc_sim::heli_flight::HANG_FT, pos[2]],
                        heading: euler[2],
                        teryl: false,
                    });
                } else {
                    // The drop: hold the ghost on its recorded place, time and velocity six feet above the track
                    // with the helicopter right above it for a second, still intangible, so the live driver can get
                    // out of the way before it is put down.
                    let until = flight.land_time + FIRM_FOLLOW_S;
                    if let Some((pos, heading)) = place_following_ghost(session, g, sim_time) {
                        g.phase = FirmPhase::Following { until };
                        g.heli_now = Some(omc_sim::heli_flight::HeliVisual {
                            pos: [pos[0], pos[1] + omc_sim::heli_flight::HANG_FT, pos[2]],
                            heading,
                            teryl: false,
                        });
                    } else {
                        g.phase = FirmPhase::Solid;
                        let _ = place_hard_ghost(session, g, sim_time, 0.0);
                        if let Some(t) = session.trucks.get_mut(g.truck) {
                            t.collidable = false;
                        }
                    }
                }
                continue;
            }
            FirmPhase::Following { until } => {
                if sim_time < until {
                    if let Some((pos, heading)) = place_following_ghost(session, g, sim_time) {
                        g.heli_now = Some(omc_sim::heli_flight::HeliVisual {
                            pos: [pos[0], pos[1] + omc_sim::heli_flight::HANG_FT, pos[2]],
                            heading,
                            teryl: false,
                        });
                    } else {
                        g.phase = FirmPhase::Solid;
                        let _ = place_hard_ghost(session, g, sim_time, 0.0);
                        if let Some(t) = session.trucks.get_mut(g.truck) {
                            t.collidable = false;
                        }
                    }
                    continue;
                }
                // Lower smoothly from the follow height onto the recorded line for the landing.
                let since = sim_time;
                g.phase = FirmPhase::Landing { since };
                if let Some((pos, heading)) = place_ghost_on_replay(
                    session, g, sim_time, 0.0, FIRM_FOLLOW_CLEARANCE_FT, Some(false), false,
                ) {
                    g.heli_now = Some(omc_sim::heli_flight::HeliVisual {
                        pos: [pos[0], pos[1] + omc_sim::heli_flight::HANG_FT, pos[2]],
                        heading,
                        teryl: false,
                    });
                } else {
                    g.phase = FirmPhase::Solid;
                }
                continue;
            }
            FirmPhase::Landing { since } => {
                if sim_time < since + FIRM_LAND_S {
                    let u = ((sim_time - since) / FIRM_LAND_S).clamp(0.0, 1.0);
                    let lift = FIRM_FOLLOW_CLEARANCE_FT * (1.0 - smoothstep01(u));
                    if let Some((pos, heading)) = place_ghost_on_replay(session, g, sim_time, 0.0, lift, Some(false), false) {
                        g.heli_now = Some(omc_sim::heli_flight::HeliVisual {
                            pos: [pos[0], pos[1] + omc_sim::heli_flight::HANG_FT, pos[2]],
                            heading,
                            teryl: false,
                        });
                    } else {
                        g.phase = FirmPhase::Solid;
                    }
                    continue;
                }
                // Set down: recorded pose, speed and heading on the track. It becomes solid as soon as it is clear
                // of the live truck (the Solid phase arms it past HARD_GHOST_ARM_DIST).
                let live = place_hard_ghost(session, g, sim_time, 0.0);
                let local_finished = view.as_ref().and_then(|v| v.trucks.get(g.truck)).is_some_and(|t| t.finished);
                let Some(player_pos) = player_pos else {
                    g.phase = FirmPhase::Solid;
                    continue;
                };
                let Some(t) = session.trucks.get_mut(g.truck) else {
                    g.phase = FirmPhase::Solid;
                    continue;
                };
                let dist = ((t.state.pos[0] - player_pos[0]).powi(2) + (t.state.pos[2] - player_pos[2]).powi(2)).sqrt();
                g.phase = FirmPhase::Solid;
                t.collidable = live && started && !player_heli && !local_finished && dist > HARD_GHOST_ARM_DIST;
                continue;
            }
            FirmPhase::Solid => {}
        }
        let live = place_solid_ghost_for_tick(session, g, sim_time, grid_blend);
        let local_finished = view.as_ref().and_then(|v| v.trucks.get(g.truck)).is_some_and(|t| t.finished);
        let Some(player_pos) = player_pos else { continue };
        let Some(t) = session.trucks.get_mut(g.truck) else { continue };
        let dist = ((t.state.pos[0] - player_pos[0]).powi(2) + (t.state.pos[2] - player_pos[2]).powi(2)).sqrt();
        if !live || !started || player_heli || local_finished {
            t.collidable = false;
        } else if !t.collidable {
            t.collidable = clock >= *arm_at && dist > HARD_GHOST_ARM_DIST;
        }
    }
}

/// One truck in a published tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct TruckFrame {
    pub previous: TruckPose,
    pub current: TruckPose,
    pub yaw: f64,
    /// The simulation's Euler angles (Time Attack's ghost keeps them).
    pub euler: [f64; 3],
    pub speed: f64,
    pub course: usize,
    pub gear: i32,
    /// The gearbox's forward gears (`snapshot` `gears`: an Evo vehicle's own, a CPR car's, MTM2's three), for the
    /// gear strip.
    pub gears: i32,
    /// Evo physics: the transfer case, 0 2WD, 1 4WD High, 2 4WD Low (`snapshot` `transfer`; None under the others).
    pub transfer: Option<i32>,
    pub rpm: f64,
    pub throttle: f64,
    /// Rear brake pressure (a brake lamp lights above `truck_lights::BRAKE_ON`).
    pub brake_rear: f64,
    /// The recovery helicopter, while one flies for this truck (omc-sim `heli_flight`).
    pub previous_heli: Option<omc_sim::heli_flight::HeliVisual>,
    pub heli: Option<omc_sim::heli_flight::HeliVisual>,
}

/// One tick's reply for a network race: what `NetRace::collect` reads, and each truck's damage code (`crash.code(i)`).
pub struct NetReply {
    pub reply: omc_net::net_race::TickReply,
    pub codes: Vec<u32>,
}

/// A level object the simulation moved, before and after the tick's last step (game frame, its model's origin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovedFrame {
    pub sit_index: i64,
    pub previous_pos: [f64; 3],
    pub previous_matrix: [f64; 9],
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
}

impl MovedFrame {
    /// The object as drawn between the two (the trucks' `alpha`).
    pub fn drawn(&self, alpha: f64, world_ft: f64) -> MovedObject {
        let (pos, matrix) = interpolate_object((self.previous_pos, &self.previous_matrix), (self.pos, &self.matrix), alpha, world_ft);
        MovedObject { sit_index: self.sit_index, pos, matrix }
    }
}

/// What a tick publishes.
#[derive(Debug, Clone, Default)]
pub struct SimFrame {
    pub seq: u64,
    /// When the tick's target time was taken, and its `alpha` then (`advance`).
    pub at: Option<Instant>,
    pub alpha: f64,
    pub time: f64,
    pub steps: u32,
    pub trucks: Vec<TruckFrame>,
    pub heli_preview: Option<HeliPreview>,
    /// Every object moved so far, at its latest pose (a tick's moves are not lost when a frame skips it).
    /// The level objects moved so far, each before and after the tick's last step (`MovedFrame`).
    pub moved: Vec<MovedFrame>,
    /// The session's race clock for the keyframed models, under the CommPatch4 physics with keyframed collision
    /// (`keyframeClock`, seconds); `None` without it.
    pub keyframe_clock: Option<f64>,
    /// Each top-crush car's share of the most it can be crushed (`crush`), empty on a track without one.
    pub crush: Vec<f64>,
    pub race: Option<RaceView>,
    /// Wheels damage's view (`latest.wheels`: loose-wheels-session.js `view`), with the mutator on.
    pub wheels: Option<serde_json::Value>,
    /// What became of the imported mutators so far (one that could not start, or was turned off), oldest first.
    pub extension_messages: Vec<omc_rules::strings::Notice>,
    /// The player's truck as the sound (and the rumble) hears it.
    pub player_sound: Option<Sound>,
    /// Every truck as the sound hears it this tick (`race_audio`); its knocks are in `knocks`.
    pub sounds: Vec<Sound>,
    /// Each truck's last knocks with the tick they came in, so a frame that skips a tick still hears them.
    pub knocks: Vec<crate::race_audio::Knocks>,
    /// Simulation CPU time, ms: this tick's, and the sum since the thread started.
    pub tick_ms: f64,
    pub busy_ms_total: f64,
    pub ticks: u64,
    /// The race's results, once `Finish` has run.
    pub results: Option<RaceView>,
    /// Each truck's crash damage: its code and the dents since its last repair.
    pub damage: Vec<crate::truck_damage::DamageView>,
    /// The destructible trucks' parts and the loose ones; none when no truck has any.
    pub parts: Option<omc_sim::truck_parts::PartsView>,
    /// The hull contacts of the last few ticks, each with the tick it came in, so a frame that skips a tick still
    /// throws its sparks ("Rich particles": `race_effects`).
    pub hits: Vec<TickHits>,
    /// The 4x4 Evolution trees touched in the last few ticks, each with its tick (`evo_scenery`).
    pub tree_hits: Vec<(u64, omc_sim::session::TreeHit)>,
    /// What the imported mutators show and sound of each truck in the last few ticks, each with its tick.
    pub effects: Vec<(u64, Vec<Option<omc_sim::imported_mutators::TruckEffects>>)>,
    /// What they draw on the player's screen, as last drawn.
    pub hud: Vec<omc_sim::imported_mutators::HudMark>,
}

/// One truck's hull contacts in one tick: against the ground and things (`damage`), and against another truck.
#[derive(Debug, Clone)]
pub struct TickHits {
    pub seq: u64,
    pub truck: usize,
    pub damage: Vec<omc_sim::session::Damage>,
    pub touch: Option<omc_sim::session::Touch>,
}

/// The ticks of hits a frame keeps.
const HITS_KEPT: u64 = 16;

/// A truck's pose for drawing, at `scale` of its size (`World::truck_scale`).
pub fn pose_of(s: &Snapshot, scale: f64) -> TruckPose {
    TruckPose {
        pos: s.pos,
        matrix: s.matrix,
        axles: s.axles,
        steer: s.steer,
        rear_steer: s.rear_steer,
        tire_angles: [s.tires[0].angle, s.tires[1].angle, s.tires[2].angle, s.tires[3].angle],
        scale,
    }
}

pub struct SimHandle {
    pub tx: Sender<SimCommand>,
    pub frames: Reader<SimFrame>,
    pub thread: Option<std::thread::JoinHandle<()>>,
    /// "Determining times for remaining trucks": the steps the finish has counted (race.js `finish-progress`).
    pub finish_progress: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

impl SimHandle {
    pub fn send(&self, c: SimCommand) {
        let _ = self.tx.send(c);
    }
    /// A command and its answer (waits for the thread; None when it has stopped).
    pub fn ask(&self, c: Command) -> Option<omc_sim::session::CommandResult> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.send(SimCommand::Ask(c, tx));
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }

    pub fn stop(&mut self) {
        let _ = self.tx.send(SimCommand::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Starts the session's thread.
pub fn spawn(session: Session) -> SimHandle {
    let (tx, rx) = crossbeam_channel::unbounded();
    let (writer, frames) = triple(SimFrame::default());
    let progress = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let counted = progress.clone();
    let thread = std::thread::Builder::new().name("sim".into()).spawn(move || run(session, rx, writer, counted)).expect("the simulation thread");
    SimHandle { tx, frames, thread: Some(thread), finish_progress: progress }
}

fn merge(into: &mut StepInput, from: StepInput) {
    let carried = into.keys.map(|k| (k.shift_up, k.shift_down, k.drive_mode, k.auto_stage)).unwrap_or_default();
    if let Some(mut k) = from.keys {
        k.shift_up |= carried.0;
        k.shift_down |= carried.1;
        k.drive_mode |= carried.2;
        k.auto_stage |= carried.3;
        into.keys = Some(k);
    }
    into.joystick = from.joystick;
    into.joystick_handbrake = from.joystick_handbrake;
    into.helicopter |= from.helicopter;
    if from.slew.is_some() {
        into.slew = from.slew;
    }
    if from.mode_action.is_some() {
        into.mode_action = from.mode_action;
    }
}

fn run(mut session: Session, rx: Receiver<SimCommand>, mut out: Writer<SimFrame>, progress: std::sync::Arc<std::sync::atomic::AtomicU32>) {
    let clock = Instant::now();
    let mut origin_ms: Option<f64> = None;
    let mut input = StepInput { keys: Some(Keys::default()), ..Default::default() };
    let mut paused = false;
    let mut moved: BTreeMap<i64, MovedFrame> = BTreeMap::new();
    let (mut seq, mut busy_total, mut ticks) = (0u64, 0.0, 0u64);
    let mut results: Option<RaceView> = None;
    let mut knocks: Vec<crate::race_audio::Knocks> = Vec::new();
    let mut extension_messages = Vec::new();
    let mut hits: Vec<TickHits> = Vec::new();
    let mut tree_hits: Vec<(u64, omc_sim::session::TreeHit)> = Vec::new();
    let mut effects = Vec::new();
    let mut hud = Vec::new();
    let mut recorder: Option<Box<omc_rules::replay::ReplayRecorder>> = None;
    // Off until the app sets the race's switch.
    let mut damage = crate::truck_damage::SimDamage::new(0, false);
    let mut heli_path = HeliPathMode::Off;
    let mut hard_ghosts: Vec<HardGhostState> = Vec::new();
    let mut ghost_arm_at = HARD_GHOST_ARM_DELAY;
    let mut first: Option<SimCommand> = None;
    let mut net: Option<Sender<NetReply>> = None;
    // What Wheels damage's dents and pit crews were taken so far (`dentsSeen`, `pitsSeen`).
    let mut wheels_seen: (u64, Vec<Option<u64>>) = (0, Vec::new());
    loop {
        for c in first.take().into_iter().chain(rx.try_iter()) {
            match c {
                SimCommand::Input(i) => merge(&mut input, i),
                SimCommand::Command(c) => {
                    session.command(c);
                }
                SimCommand::Ask(c, reply) => {
                    let _ = reply.send(session.command(c));
                }
                SimCommand::HeliPathMode(mode) => heli_path = mode,
                SimCommand::Pause(p) => {
                    // Paused, the wall clock runs on: the catch-up starts again from the next tick (`resume`).
                    if paused && !p {
                        origin_ms = None;
                    }
                    paused = p;
                }
                SimCommand::Finish => {
                    if results.is_none() {
                        results = session.finish_race(|n| progress.store(n, std::sync::atomic::Ordering::Relaxed));
                    }
                }
                SimCommand::HardGhosts(list) => {
                    let world_ft = session.world.world_ft;
                    for g in list {
                        // The lineup grid slot the session truck was placed on, relative to its replay's first pose.
                        let grid_offset = match (g.playback.at(0.0).trucks.first().copied().flatten(), session.trucks.get(g.truck)) {
                            (Some(first), Some(truck)) => {
                                let start = truck.state.pos;
                                let first_near = omc_rules::replay::nearest_copy(first.pos, start, world_ft);
                                [start[0] - first_near[0], start[1] - first_near[1], start[2] - first_near[2]]
                            }
                            _ => [0.0; 3],
                        };
                        hard_ghosts.push(HardGhostState {
                            truck: g.truck,
                            playback: g.playback,
                            controls: g.controls,
                            grid_offset,
                            firm: g.firm,
                            elastic: g.elastic,
                            elastic_offset: 0.0,
                            elastic_rate: 1.0,
                            elastic_prev_time: None,
                            rub_offset: [0.0; 3],
                            rub_yaw: 0.0,
                            rub_force: false,
                            phase: FirmPhase::Solid,
                            heli_prev: None,
                            heli_now: None,
                        });
                    }
                }
                SimCommand::Record(r) => recorder = Some(r),
                SimCommand::TakeReplay(last, reply) => {
                    if let Some(r) = &recorder {
                        let _ = reply.send(r.build(last));
                    }
                }
                SimCommand::CrashDamage(c) => {
                    // The destructible trucks' parts go by the switch too, and by a saved race's codes (race.js
                    // `crashParts`, `seedParts`).
                    use crate::truck_damage::CrashCommand;
                    match &c {
                        CrashCommand::Enable(on) => {
                            session.command(Command::CrashParts(*on));
                        }
                        CrashCommand::Adopt(codes) => {
                            session.command(Command::SeedParts(codes.clone()));
                        }
                        _ => {}
                    }
                    damage.command(c);
                }
                SimCommand::NetReplies(tx) => net = Some(tx),
                SimCommand::Quit => return,
            }
        }
        let started = Instant::now();
        if !paused {
            let t_ms = clock.elapsed().as_secs_f64() * 1e3;
            // The simulated time carries on from where it stopped.
            let o = origin_ms.unwrap_or(t_ms - session.now() * 1000.0);
            let o = omc_sim::session::catch_up_origin(o, t_ms, session.now());
            origin_ms = Some(o);
            if !hard_ghosts.is_empty() {
                sync_hard_ghosts(&mut session, &mut hard_ghosts, &mut ghost_arm_at);
            }
            let before_time = session.sim_time();
            let mut adv = session.advance((t_ms - o) / 1000.0, &mut input, Some(t_ms / 1000.0));
            // FIRM hard ghosts: a tiny rub only nudges the ghost off its recorded line and it eases back on course.
            // A hit that throws it considerably off course, a collision with scenery, or enough repeated light bumps
            // releases it from the replay to tumble as a real loose truck; the return flight later brings it back.
            let now = session.sim_time();
            let dt = (adv.time - before_time).max(0.0);
            if !hard_ghosts.is_empty() {
                let view_now = session.race_view();
                let started_now = view_now.as_ref().is_some_and(|v| v.started);
                let clock_now = view_now.as_ref().map_or(0.0, |v| v.clock);
                let grid_blend = if started_now { (1.0 - clock_now / HARD_GHOST_GRID_BLEND_S).clamp(0.0, 1.0) } else { 1.0 };
                let world_ft = session.world.world_ft;
                let player_pos = session.trucks.first().map(|t| t.state.pos);
                for g in hard_ghosts.iter_mut() {
                    if !g.firm || !matches!(g.phase, FirmPhase::Solid) {
                        continue;
                    }
                    let Some(p) = adv.poses.get(g.truck) else { continue };
                    let Some((rec_pos, _, rec_euler)) = replay_pose_at(
                        world_ft,
                        player_pos.unwrap_or(p.current.pos),
                        g,
                        adv.time,
                        grid_blend,
                        0.0,
                        false,
                    ) else {
                        continue;
                    };
                    let live_contact = p.touch.is_some_and(|t| session.trucks.get(t.other).is_some_and(|o| !o.ghost));
                    let other_contact = p.touch.is_some();
                    let object_hit = p.sound.hit.is_some();
                    let applied_force = g.rub_force;
                    g.rub_force = false;
                    let kick = firm_velocity_kick(replay_motion(g, world_ft, adv.time).0, p.current.bvel);
                    let live_hit = live_contact || applied_force;
                    let hard_hit = if live_hit {
                        kick > FIRM_HARD_HIT_DV_FT_S
                    } else {
                        (other_contact || object_hit) && kick > FIRM_GLANCING_HIT_DV_FT_S
                    };
                    // Only a live truck's rub carries the ghost off the recorded line; scenery and ghost brushes
                    // just ease any existing offset back and never build one of their own. The step after a collision
                    // applies the kept stock force and pushes the ghost off line even if the contact has just ended.
                    let rub = if live_hit {
                        firm_rub_after_step(g, rec_pos, rec_euler, p.current.pos, p.current.euler, true, object_hit && live_contact, dt)
                    } else {
                        let _ = firm_rub_after_step(g, rec_pos, rec_euler, p.current.pos, p.current.euler, false, false, dt);
                        false
                    };
                    if hard_hit || rub {
                        g.rub_offset = [0.0; 3];
                        g.rub_yaw = 0.0;
                        g.phase = FirmPhase::Loose { since: now };
                        if let Some(t) = session.trucks.get_mut(g.truck) {
                            t.collidable = true;
                            t.ghost_rail = false;
                        }
                    }
                }
            }
            // Kinematic (non-loose) ghosts are drawn on their exact recorded/path poses between the last two steps,
            // not on the single physics prediction step; this keeps airborne and helicopter-carried motion smooth.
            if !hard_ghosts.is_empty() {
                let view_now = session.race_view();
                let started_now = view_now.as_ref().is_some_and(|v| v.started);
                let clock_now = view_now.as_ref().map_or(0.0, |v| v.clock);
                let grid_blend = if started_now { (1.0 - clock_now / HARD_GHOST_GRID_BLEND_S).clamp(0.0, 1.0) } else { 1.0 };
                for g in hard_ghosts.iter_mut() {
                    if matches!(g.phase, FirmPhase::Loose { .. }) {
                        continue;
                    }
                    let cur = ghost_pose_at(&session, g, adv.time, grid_blend);
                    let prev = ghost_pose_at(&session, g, adv.time - STEP, grid_blend).or(cur);
                    let heli_at = |pose: Option<([f64; 3], [f64; 9], [f64; 3])>| {
                        pose.map(|(pos, _, euler)| omc_sim::heli_flight::HeliVisual {
                            pos: [pos[0], pos[1] + omc_sim::heli_flight::HANG_FT, pos[2]],
                            heading: euler[2],
                            teryl: false,
                        })
                    };
                    let heli_cur = match g.phase {
                        FirmPhase::Returning(_) | FirmPhase::Following { .. } | FirmPhase::Landing { .. } => heli_at(cur),
                        _ => None,
                    };
                    let heli_prev = match g.phase {
                        FirmPhase::Returning(_) | FirmPhase::Following { .. } | FirmPhase::Landing { .. } => heli_at(prev),
                        _ => None,
                    };
                    g.heli_prev = heli_prev;
                    g.heli_now = heli_cur;
                    if let (Some(pose), Some(p)) = (cur, adv.poses.get_mut(g.truck)) {
                        p.current.pos = pose.0;
                        p.current.matrix = pose.1;
                        p.current.euler = pose.2;
                    }
                    if let (Some(pose), Some(p)) = (prev, adv.poses.get_mut(g.truck)) {
                        p.previous.pos = pose.0;
                        p.previous.matrix = pose.1;
                        p.previous.euler = pose.2;
                    }
                }
            }
            // The presses went in; the session keeps any no step took.
            if let Some(k) = input.keys.as_mut() {
                k.shift_up = false;
                k.shift_down = false;
                k.drive_mode = false;
                k.auto_stage = false;
            }
            input.helicopter = false;
            input.mode_action = None;
            let contacts: Vec<&[omc_sim::session::Damage]> = adv.poses.iter().map(|p| p.damage.as_slice()).collect();
            damage.contacts(&contacts);
            if let Some(w) = &adv.wheels {
                damage.wheels(w, &mut wheels_seen);
            }
            if let Some(r) = recorder.as_mut() {
                crate::replay::record_reply(r, &adv, damage.codes());
            }
            if let Some(tx) = &net {
                let _ = tx.send(NetReply { reply: omc_net::net_race::TickReply::from_advance(&adv), codes: damage.codes().to_vec() });
            }
            // One that did not move in this tick's steps stands where it is.
            if adv.steps > 0 {
                for m in moved.values_mut() {
                    (m.previous_pos, m.previous_matrix) = (m.pos, m.matrix);
                }
            }
            for b in &adv.boxes {
                if let Some(s) = b.sit_index {
                    moved.insert(s, MovedFrame { sit_index: s, previous_pos: b.previous_pos, previous_matrix: b.previous_matrix, pos: b.pos, matrix: b.matrix });
                }
            }
            let tick_ms = started.elapsed().as_secs_f64() * 1e3;
            busy_total += tick_ms;
            ticks += 1;
            seq += 1;
            let f = out.back();
            f.seq = seq;
            f.heli_preview = match heli_path {
                HeliPathMode::Off => None,
                HeliPathMode::Direct => session.helicopter_drop().map(HeliPreview::Direct),
                HeliPathMode::Path => session.helicopter_path().map(HeliPreview::Path),
            };
            f.at = Some(started);
            f.alpha = adv.alpha;
            f.time = adv.time;
            f.steps = adv.steps;
            f.trucks.clear();
            f.trucks.extend(adv.poses.iter().map(|p| TruckFrame {
                previous: pose_of(&p.previous, session.world.truck_scale),
                current: pose_of(&p.current, session.world.truck_scale),
                yaw: p.current.euler[2],
                euler: p.current.euler,
                speed: p.current.speed,
                course: p.current.course,
                gear: p.current.gear,
                gears: p.current.gears,
                transfer: p.current.transfer,
                rpm: p.current.rpm,
                throttle: p.current.throttle,
                brake_rear: p.current.brake_rear,
                previous_heli: p.previous.heli,
                heli: p.current.heli,
            }));
            // FIRM ghosts: the return helicopter is published on the ghost truck's own frame slot, so the renderer draws
            // the stock recovery helicopter carrying it and interpolates it between ticks like every other one.
            for g in &hard_ghosts {
                if g.heli_prev.is_some() || g.heli_now.is_some() {
                    if let Some(tf) = f.trucks.get_mut(g.truck) {
                        tf.previous_heli = g.heli_prev;
                        tf.heli = g.heli_now;
                    }
                }
            }
            f.moved.clear();
            f.moved.extend(moved.values().copied());
            f.keyframe_clock = adv.keyframe_clock;
            f.crush.clone_from(&adv.crush);
            f.race = adv.race;
            f.wheels = adv.wheels;
            extension_messages.extend(session.take_extension_messages());
            f.extension_messages.clone_from(&extension_messages);
            crate::race_audio::mark_knocks(&mut knocks, seq, adv.poses.iter().map(|p| &p.sound));
            hits.retain(|h| h.seq + HITS_KEPT > seq);
            for (truck, p) in adv.poses.iter().enumerate() {
                if !p.damage.is_empty() || p.touch.is_some() {
                    hits.push(TickHits { seq, truck, damage: p.damage.clone(), touch: p.touch });
                }
            }
            f.hits.clone_from(&hits);
            tree_hits.retain(|h| h.0 + HITS_KEPT > seq);
            tree_hits.extend(session.take_fallen().into_iter().map(|h| (seq, h)));
            f.tree_hits.clone_from(&tree_hits);
            effects.retain(|e: &(u64, _)| e.0 + HITS_KEPT > seq);
            if !adv.effects.is_empty() {
                effects.push((seq, adv.effects));
            }
            f.effects.clone_from(&effects);
            hud = adv.hud.unwrap_or(hud);
            f.hud.clone_from(&hud);
            f.sounds.clear();
            f.sounds.extend(adv.poses.iter().map(|p| p.sound.clone()));
            f.knocks.clone_from(&knocks);
            f.player_sound = adv.poses.into_iter().next().map(|p| p.sound);
            f.tick_ms = tick_ms;
            f.busy_ms_total = busy_total;
            f.ticks = ticks;
            f.results = results.clone();
            f.damage.clone_from(&damage.views);
            f.parts = adv.parts;
            out.publish();
        } else if results.is_some() {
            let f = out.back();
            f.results = results.clone();
            out.publish();
        }
        // Wake for the next step boundary (or soon, paused), or for a command.
        let wait = match (paused, origin_ms) {
            (false, Some(o)) => {
                let next_ms = o + (session.now() + STEP) * 1000.0;
                (next_ms - clock.elapsed().as_secs_f64() * 1e3).clamp(0.0, 1000.0 * STEP)
            }
            _ => 1000.0 * STEP,
        };
        if let Ok(c) = rx.recv_timeout(Duration::from_secs_f64(wait / 1000.0)) {
            first = Some(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::replay::{Playback, RecorderConfig, ReplayRecorder, TruckSnap};
    use openphotex::mtm::replay::MtmReplayVehicle;

    fn two_truck_session() -> omc_sim::Session {
        let init = serde_json::json!({
            "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
            "weather": 0, "difficulty": 1,
            "trucks": [
                { "truck": {}, "start": { "pos": [100.0, 60.0, 100.0], "heading": 0.0 }, "autopilot": false },
                { "truck": {}, "start": { "pos": [300.0, 60.0, 300.0], "heading": 0.0 }, "autopilot": false },
            ],
        });
        omc_sim::Session::new(serde_json::from_value(init).unwrap()).unwrap()
    }

    fn ghost_following(session: &omc_sim::Session) -> HardGhostState {
        let mut rec = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Ghost".into() }],
            ..Default::default()
        });
        for k in 0..=180 {
            let t = k as f64 / 60.0;
            rec.update(t, &[TruckSnap {
                pos: [500.0, 110.0, 600.0 + t * 20.0],
                euler: [0.0, 0.0, 0.0],
                bvel: [0.0, 0.0, 20.0],
                ..Default::default()
            }], &[], &|_| 0, None, None);
        }
        let replay = rec.build(None);
        let playback = Playback::new(&replay, None, session.world.world_ft);
        let controls = GhostControls::new(&replay);
        HardGhostState {
            truck: 1,
            playback,
            controls,
            grid_offset: [0.0; 3],
            firm: true,
            elastic: false,
            elastic_offset: 0.0,
            elastic_rate: 1.0,
            elastic_prev_time: None,
            rub_offset: [0.0; 3],
            rub_yaw: 0.0,
            rub_force: false,
            phase: FirmPhase::Following { until: 1.0 },
            heli_prev: None,
            heli_now: None,
        }
    }

    #[test]
    fn a_firm_drop_follows_six_feet_above_the_track_for_a_second_before_setting_down() {
        let mut session = two_truck_session();
        let mut ghost = ghost_following(&session);
        let at = ghost.playback.start_time() + 0.5;
        let expected = ghost.playback.at(at - ghost.playback.start_time()).trucks[0].unwrap();
        let (pos, heading) = place_following_ghost(&mut session, &ghost, at).expect("following ghost");
        assert!((pos[0] - expected.pos[0]).abs() < 1e-6);
        assert!((pos[1] - (expected.pos[1] + FIRM_FOLLOW_CLEARANCE_FT)).abs() < 1e-6, "six feet above the recorded track");
        assert!((pos[2] - expected.pos[2]).abs() < 1e-6);
        assert!((heading - expected.euler[2]).abs() < 1e-6);
        assert!((session.trucks[1].state.bvel[2] - expected.forward).abs() < 0.01, "recorded forward velocity");
        assert!(!session.trucks[1].collidable, "intangible during the follow second");

        // While the follow runs, the helicopter rides right above the ghost and the ghost stays six feet up.
        let mut input = StepInput::default();
        while session.sim_time() < 0.5 {
            let mut arm_at = 0.0;
            let mut ghosts = [ghost];
            sync_hard_ghosts(&mut session, &mut ghosts, &mut arm_at);
            ghost = ghosts.into_iter().next().unwrap();
            session.step(&mut input);
        }
        let t = &session.trucks[1];
        let heli = ghost.heli_now.expect("the helicopter follows the ghost");
        assert!((t.state.pos[1] - (110.0 + FIRM_FOLLOW_CLEARANCE_FT)).abs() < 1.0, "still above the track: {:?}", t.state.pos);
        assert!((heli.pos[1] - (t.state.pos[1] + omc_sim::heli_flight::HANG_FT)).abs() < 0.01, "helicopter right above the ghost");
        assert!(!t.collidable);

        // The landing starts at the follow height and ends on the track with no snap in the drawn pose.
        let at = ghost.playback.start_time() + 0.5;
        ghost.phase = FirmPhase::Following { until: 1.0 };
        let follow = ghost_pose_at(&session, &ghost, at + FIRM_FOLLOW_S, 1.0).expect("follow pose");
        ghost.phase = FirmPhase::Landing { since: at + FIRM_FOLLOW_S };
        let land_start = ghost_pose_at(&session, &ghost, at + FIRM_FOLLOW_S, 1.0).expect("landing start");
        let land_end = ghost_pose_at(&session, &ghost, at + FIRM_FOLLOW_S + FIRM_LAND_S, 1.0).expect("landing end");
        assert!((land_start.0[1] - follow.0[1]).abs() < 1e-6, "landing starts at the follow height");
        assert!((land_start.0[1] - land_end.0[1] - FIRM_FOLLOW_CLEARANCE_FT).abs() < 1e-6, "landing lowers the full six feet");
        ghost.phase = FirmPhase::Following { until: 1.0 };

        // After the follow second and the short landing it is on the recorded track and the helicopter lets go.
        while session.sim_time() < 1.0 + FIRM_LAND_S + 0.05 {
            let mut arm_at = 0.0;
            let mut ghosts = [ghost];
            sync_hard_ghosts(&mut session, &mut ghosts, &mut arm_at);
            ghost = ghosts.into_iter().next().unwrap();
            session.step(&mut input);
        }
        let mut arm_at = 0.0;
        let mut ghosts = [ghost];
        sync_hard_ghosts(&mut session, &mut ghosts, &mut arm_at);
        ghost = ghosts.into_iter().next().unwrap();
        assert!(matches!(ghost.phase, FirmPhase::Solid), "the follow phase ends");
        assert!(ghost.heli_now.is_none(), "the helicopter is gone after the drop");
        assert!((session.trucks[1].state.pos[1] - 110.0).abs() < 1.0, "set back on the track: {:?}", session.trucks[1].state.pos);
    }

    #[test]
    fn a_bumped_firm_ghost_keeps_the_recorded_controls_while_loose() {
        let mut session = two_truck_session();
        let mut rec = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Ghost".into() }],
            ..Default::default()
        });
        let inputs = |t: f64| (0.15 + t * 0.4, -(0.15 + t * 0.4) * 0.33, 0.25 + t * 0.5, 0.10 + t * 0.4, 0.05 + t * 0.2);
        for k in 0..=180 {
            let t = k as f64 / 60.0;
            let (steer, rear, throttle, bf, br) = inputs(t);
            rec.update(t, &[TruckSnap {
                pos: [500.0 + t * 20.0, 110.0, 600.0 + t * 10.0], euler: [0.0, 0.0, 0.5], bvel: [0.0, 0.0, 20.0],
                steer, rear_steer: rear, throttle, brake_front: bf, brake_rear: br, gear: 5, ..Default::default()
            }], &[], &|_| 0, None, None);
        }
        let replay = rec.build(None);
        let playback = Playback::new(&replay, None, session.world.world_ft);
        let controls = GhostControls::new(&replay);
        let mut ghost = HardGhostState {
            truck: 1, playback, controls, grid_offset: [0.0; 3], firm: true, elastic: false, elastic_offset: 0.0, elastic_rate: 1.0, elastic_prev_time: None, rub_offset: [0.0; 3], rub_yaw: 0.0, rub_force: false, phase: FirmPhase::Solid, heli_prev: None, heli_now: None,
        };
        // Advance to a moment after the first full record and release the ghost away from its recorded line.
        let start = ghost.playback.start_time();
        let mut input = StepInput::default();
        while session.sim_time() < start + 0.6 {
            session.step(&mut input);
        }
        let now = session.sim_time();
        ghost.phase = FirmPhase::Loose { since: now - 0.5 };
        let loose_at = [1234.0, 60.0, 5678.0];
        session.trucks[1].state.pos = loose_at;
        let mut arm_at = 0.0;
        let mut ghosts = [ghost];
        sync_hard_ghosts(&mut session, &mut ghosts, &mut arm_at);
        let t = &session.trucks[1];
        assert_eq!(t.state.pos, loose_at, "the loose ghost is not forced back onto the recorded line");
        let (steer, rear, throttle, bf, br) = inputs(now);
        assert!((t.state.controls.steer - steer).abs() < 0.05, "steer {} vs {steer}", t.state.controls.steer);
        assert!((t.state.controls.rear_steer - rear).abs() < 0.05, "rear steer {}", t.state.controls.rear_steer);
        assert!((t.state.controls.throttle - throttle).abs() < 0.05, "throttle {} vs {throttle}", t.state.controls.throttle);
        assert!((t.state.controls.brake_front - bf).abs() < 0.05, "front brake {} vs {bf}", t.state.controls.brake_front);
        assert!((t.state.controls.brake_rear - br).abs() < 0.05, "rear brake {} vs {br}", t.state.controls.brake_rear);
        assert_eq!(t.state.controls.gear, 5, "recorded gear kept");
    }

    #[test]
    fn a_tiny_firm_rub_eases_back_onto_the_recorded_line_without_the_helicopter() {
        let session = two_truck_session();
        let mut ghost = ghost_following(&session);
        ghost.phase = FirmPhase::Solid;
        let rec_pos = [500.0, 110.0, 600.0];
        let rec_euler = [0.0, 0.0, 0.0];
        // One tiny side rub: the ghost accepts a small offset, and the next frames interpolate it back on course.
        let released = firm_rub_after_step(
            &mut ghost, rec_pos, rec_euler, [500.6, 110.0, 600.0], rec_euler, true, false, STEP,
        );
        assert!(!released, "a tiny rub must not call the helicopter");
        let nudged = ghost.rub_offset[0];
        assert!(nudged > 0.0 && nudged < 0.6, "the tiny rub nudges it partway: {nudged}");
        let mut last = nudged;
        for _ in 0..600 {
            let actual = [rec_pos[0] + ghost.rub_offset[0], rec_pos[1], rec_pos[2] + ghost.rub_offset[2]];
            let released = firm_rub_after_step(&mut ghost, rec_pos, rec_euler, actual, rec_euler, false, false, STEP);
            assert!(!released);
            assert!(ghost.rub_offset[0] <= last + 1e-12, "the offset never jumps back out: {last} -> {}", ghost.rub_offset[0]);
            last = ghost.rub_offset[0];
        }
        assert!(ghost.rub_offset[0].abs() < 0.01, "the rub is eased back onto the recorded line: {last}");
        assert_eq!(ghost.rub_yaw, 0.0);

        // The drawn/placed ghost carries that small offset while it eases back.
        ghost.rub_offset = [2.0, 0.0, -1.0];
        ghost.rub_yaw = 0.1;
        let at = ghost.playback.start_time() + 0.5;
        let raw = replay_pose_at(session.world.world_ft, [0.0; 3], &ghost, at, 0.0, 0.0, false).expect("recorded pose");
        let drawn = ghost_pose_at(&session, &ghost, at, 0.0).expect("rubbed pose");
        assert!((drawn.0[0] - raw.0[0] - 2.0).abs() < 1e-6);
        assert!((drawn.0[2] - raw.0[2] + 1.0).abs() < 1e-6);
        assert!((drawn.2[2] - raw.2[2] - 0.1).abs() < 1e-6);
    }

    #[test]
    fn repeated_tiny_firm_bumps_and_hard_hits_eventually_call_the_helicopter() {
        let session = two_truck_session();
        let rec_pos = [500.0, 110.0, 600.0];
        let rec_euler = [0.0, 0.0, 0.0];
        // A bunch of repeated light bumps eventually pushes the ghost considerably off its recorded path.
        let mut ghost = ghost_following(&session);
        ghost.phase = FirmPhase::Solid;
        let mut released_at = None;
        for tick in 0..900 {
            let bump = tick % 2 == 0;
            let (px, pz) = if bump { (1.0, 0.0) } else { (0.0, 0.0) };
            let actual = [rec_pos[0] + ghost.rub_offset[0] + px, 110.0, rec_pos[2] + ghost.rub_offset[2] + pz];
            if firm_rub_after_step(&mut ghost, rec_pos, rec_euler, actual, rec_euler, bump, false, STEP) {
                released_at = Some(tick);
                break;
            }
        }
        let tick = released_at.expect("repeated tiny bumps eventually call the helicopter");
        assert!(tick > 10, "one or two tiny bumps are nowhere near enough: released at tick {tick}");
        assert!(ghost.rub_offset[0].hypot(ghost.rub_offset[2]) > FIRM_RUB_RELEASE_FT);

        // One hard hit throws it off course at once; a scenery hit that spins it far off heading does too.
        let mut ghost = ghost_following(&session);
        ghost.phase = FirmPhase::Solid;
        assert!(firm_rub_after_step(&mut ghost, rec_pos, rec_euler, [rec_pos[0] + FIRM_RUB_RELEASE_FT + 2.0, 110.0, rec_pos[2]], rec_euler, true, false, STEP));
        let mut ghost = ghost_following(&session);
        ghost.phase = FirmPhase::Solid;
        assert!(firm_rub_after_step(&mut ghost, rec_pos, rec_euler, rec_pos, [0.0, 0.0, FIRM_RUB_RELEASE_YAW + 0.1], false, true, STEP));

        // A single contact that kicks the ghost's velocity this hard releases it even without a big offset;
        // a light rub's small velocity change does not.
        assert!(firm_velocity_kick([0.0, 0.0, 20.0], [0.0, 0.0, 5.0]) > FIRM_HARD_HIT_DV_FT_S, "15 ft/s kick knocks it off course for recovery");
        assert!(firm_velocity_kick([0.0, 0.0, 20.0], [0.0, 0.0, 12.0]) <= FIRM_HARD_HIT_DV_FT_S, "8 ft/s kick is only a wobble");
        assert!(FIRM_GLANCING_HIT_DV_FT_S > FIRM_HARD_HIT_DV_FT_S, "a scenery or ghost brush needs a harder hit than the live truck");
    }

    #[test]
    fn a_firm_ghost_keeps_its_collision_force_and_applies_it() {
        let mut input = StepInput::default();
        // FIRM: the pair's stock collision force set at the end of the last step survives the replay placement and is
        // applied to the ghost's body this step, so the ghost takes its half of the collision instead of being a wall.
        let mut firm_session = two_truck_session();
        let mut firm_ghost = ghost_following(&firm_session);
        firm_ghost.phase = FirmPhase::Solid;
        firm_session.trucks[1].state.ext_force = [5000.0, 0.0, -3000.0];
        firm_session.trucks[1].state.ext_moment = [0.0, 70.0, 0.0];
        assert!(place_solid_ghost_for_tick(&mut firm_session, &mut firm_ghost, 0.0, 0.0));
        assert_eq!(firm_session.trucks[1].state.ext_force, [5000.0, 0.0, -3000.0], "a FIRM ghost keeps the collision force");
        assert_eq!(firm_session.trucks[1].state.ext_moment, [0.0, 70.0, 0.0], "and its collision moment");
        assert!(firm_ghost.rub_force, "the force is marked for this step's rub update");
        firm_session.step(&mut input);
        let firm_bvel = firm_session.trucks[1].state.bvel;

        // HARD clears the force on placement and never responds to it.
        let mut hard_session = two_truck_session();
        let mut hard_ghost = ghost_following(&hard_session);
        hard_ghost.phase = FirmPhase::Solid;
        hard_ghost.firm = false;
        hard_session.trucks[1].state.ext_force = [5000.0, 0.0, -3000.0];
        hard_session.trucks[1].state.ext_moment = [0.0, 70.0, 0.0];
        assert!(place_solid_ghost_for_tick(&mut hard_session, &mut hard_ghost, 0.0, 0.0));
        assert_eq!(hard_session.trucks[1].state.ext_force, [0.0; 3], "a HARD ghost still has its collision force wiped");
        assert!(!hard_ghost.rub_force);
        hard_session.step(&mut input);
        let hard_bvel = hard_session.trucks[1].state.bvel;
        let dv = (firm_bvel[0] - hard_bvel[0]).powi(2) + (firm_bvel[2] - hard_bvel[2]).powi(2);
        assert!(dv.sqrt() > 0.01, "the kept force reaches the FIRM ghost's body velocity: {firm_bvel:?} vs {hard_bvel:?}");
    }

    #[test]
    fn ghosts_on_their_rails_pass_each_other_but_a_loose_ghost_collides() {
        // Two trucks with the stock 12-point hull box, placed overlapping with closing velocity.
        let hull = vec![
            [-3.0, 0.0, 6.0], [3.0, 0.0, 6.0], [0.0, 4.0, 6.0], [3.0, 0.0, 0.0],
            [3.0, 4.0, 0.0], [0.0, 4.0, 0.0], [-3.0, 4.0, 0.0], [-3.0, 0.0, 0.0],
            [0.0, 4.0, -6.0], [3.0, 4.0, -6.0], [-3.0, 0.0, -6.0], [3.0, 0.0, -6.0],
        ];
        let make = |rail: bool| {
            let init = serde_json::json!({
                "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
                "weather": 0, "difficulty": 1,
                "trucks": [
                    { "truck": { "scrapePoints": hull }, "start": { "pos": [100.0, 60.0, 100.0], "heading": 0.0 }, "autopilot": false },
                    { "truck": { "scrapePoints": hull }, "start": { "pos": [104.5, 60.0, 100.0], "heading": 0.0 }, "autopilot": false },
                ],
            });
            let mut session = omc_sim::Session::new(serde_json::from_value(init).unwrap()).unwrap();
            for (i, t) in session.trucks.iter_mut().enumerate() {
                t.ghost = true;
                t.ghost_rail = rail;
                t.collidable = true;
                t.state.bvel = if i == 0 { [20.0, 0.0, 0.0] } else { [-20.0, 0.0, 0.0] };
            }
            session
        };
        let mut input = StepInput::default();
        let mut collide = |rail: bool| {
            let mut session = make(rail);
            for _ in 0..10 {
                let adv = session.advance(0.02, &mut input, None);
                if adv.poses.iter().any(|p| p.touch.is_some()) {
                    return true;
                }
            }
            false
        };
        assert!(!collide(true), "two ghosts on their recorded rails do not burst into ghost-on-ghost crash effects");
        assert!(collide(false), "a loose ghost truck still collides with another ghost truck");
    }

    #[test]
    fn firm_ghosts_are_lenient_with_scenery_and_other_ghosts() {
        assert!(FIRM_GLANCING_HIT_DV_FT_S > FIRM_HARD_HIT_DV_FT_S, "a scenery or ghost brush takes a harder hit to call the helicopter");
        assert!(firm_velocity_kick([0.0, 0.0, 30.0], [0.0, 0.0, 20.0]) < FIRM_GLANCING_HIT_DV_FT_S, "a 10 ft/s brush is no rescue");
        assert!(firm_velocity_kick([0.0, 0.0, 30.0], [0.0, 0.0, 2.0]) > FIRM_GLANCING_HIT_DV_FT_S, "a very hard hit still calls it");
    }

    fn long_ghost_on_a_line(session: &omc_sim::Session) -> HardGhostState {
        let mut rec = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Ghost".into() }],
            ..Default::default()
        });
        for k in 0..=600 {
            let t = k as f64 / 60.0;
            rec.update(t, &[TruckSnap {
                pos: [500.0, 110.0, 600.0 + t * 20.0],
                euler: [0.0, 0.0, 0.0],
                bvel: [0.0, 0.0, 20.0],
                ..Default::default()
            }], &[], &|_| 0, None, None);
        }
        let replay = rec.build(None);
        HardGhostState {
            truck: 1,
            playback: Playback::new(&replay, None, session.world.world_ft),
            controls: GhostControls::new(&replay),
            grid_offset: [0.0; 3],
            firm: true,
            elastic: false,
            elastic_offset: 0.0,
            elastic_rate: 1.0,
            elastic_prev_time: None,
            rub_offset: [0.0; 3],
            rub_yaw: 0.0,
            rub_force: false,
            phase: FirmPhase::Solid,
            heli_prev: None,
            heli_now: None,
        }
    }

    #[test]
    fn a_firm_return_arrives_with_the_recorded_velocity_and_no_drop_jerk() {
        let session = two_truck_session();
        let ghost = long_ghost_on_a_line(&session);
        let world_ft = session.world.world_ft;
        let from_pos = [500.0, 110.0, 400.0];
        let from_euler = [0.0, 0.0, 0.0];
        let since = ghost.playback.start_time() + 0.5;
        let flight = begin_firm_return(&ghost, from_pos, from_euler, since, world_ft);
        assert!(flight.end_vel[2] > 19.0, "the return aims to arrive at the recorded speed: {:?}", flight.end_vel);
        let land = flight.land_time;
        let (at_land, _) = firm_return_at(&flight, land);
        let target = replay_truck_at_clamped(&ghost, land).unwrap();
        let target_pos = omc_rules::replay::nearest_copy(target.pos, from_pos, world_ft);
        assert!((at_land[0] - target_pos[0]).abs() < 1e-6);
        assert!((at_land[1] - (target_pos[1] + FIRM_FOLLOW_CLEARANCE_FT)).abs() < 1e-6);
        assert!((at_land[2] - target_pos[2]).abs() < 1e-6, "arrives at the recorded place six feet up");
        // The velocity just before the drop and just after (the follow phase) are the same recorded velocity.
        let eps = 1e-4;
        let before = firm_return_at(&flight, land - eps).0;
        let left: [f64; 3] = std::array::from_fn(|k| (at_land[k] - before[k]) / eps);
        for k in 0..3 {
            assert!((left[k] - flight.end_vel[k]).abs() < 0.05, "component {k}: {} vs {}", left[k], flight.end_vel[k]);
        }
        let mut following = long_ghost_on_a_line(&session);
        following.phase = FirmPhase::Following { until: land + FIRM_FOLLOW_S };
        let after = ghost_pose_at(&session, &following, land + eps, 0.0).expect("follow pose").0;
        let right: [f64; 3] = std::array::from_fn(|k| (after[k] - at_land[k]) / eps);
        for k in 0..3 {
            assert!((left[k] - right[k]).abs() < 0.1, "no speed-up jerk at the drop: {left:?} -> {right:?}");
        }
        // And the drawn returning pose is also continuous into the follow pose at the handoff.
        let mut returning = long_ghost_on_a_line(&session);
        returning.phase = FirmPhase::Returning(flight);
        let near = ghost_pose_at(&session, &returning, land - eps, 0.0).expect("return pose").0;
        for k in 0..3 {
            assert!((near[k] + left[k] * eps - at_land[k]).abs() < 0.01);
        }
    }

    #[test]
    fn an_elastic_return_freezes_its_clock_and_keeps_the_target_steady() {
        let session = two_truck_session();
        let world_ft = session.world.world_ft;
        let mut ghost = long_ghost_on_a_line(&session);
        ghost.elastic = true;
        let start = ghost.playback.start_time() + 0.2;
        let mut t = start;
        for _ in 0..30 {
            update_elastic_ghost(&mut ghost, t, true, Some([0.0, 110.0, 10_000.0]), world_ft);
            t += STEP;
        }
        assert!(ghost.elastic_rate > 1.0, "elastic is warping before the release");
        // The ghost goes loose; its clock is frozen while off the rail / under the helicopter.
        let since = t;
        ghost.freeze_elastic_clock(since);
        let clock_at_since = ghost.playback_time(since);
        let flight = begin_firm_return(&ghost, [500.0, 110.0, 400.0], [0.0; 3], since, world_ft);
        let land = flight.land_time;
        ghost.freeze_elastic_clock(land);
        assert!((ghost.playback_time(since) - clock_at_since).abs() < 0.02, "frozen clock keeps its rate");
        assert!((ghost.playback_time(land) - (clock_at_since + (land - since))).abs() < 1e-6, "the frozen clock advances 1x");
        // The target aimed at when the return began is exactly the recorded pose followed at the drop.
        let rec = omc_rules::replay::nearest_copy(
            replay_truck_at_clamped(&ghost, land).unwrap().pos,
            [500.0, 110.0, 400.0],
            world_ft,
        );
        let (at_land, _) = firm_return_at(&flight, land);
        assert!((at_land[2] - rec[2]).abs() < 1e-6, "the return target did not drift while the player moved");
    }

    #[test]
    fn elastic_hard_ghosts_warp_their_recorded_clock_to_stay_near_the_live_truck() {
        let session = two_truck_session();
        let start_sim = ghost_following(&session).playback.start_time() + 0.5;
        let mut behind = ghost_following(&session);
        behind.phase = FirmPhase::Solid;
        behind.elastic = true;
        let mut t = start_sim;
        for _ in 0..30 {
            update_elastic_ghost(&mut behind, t, true, Some([0.0, 110.0, 10_000.0]), 8192.0);
            t += STEP;
        }
        assert!(behind.elastic_rate > 1.0, "a ghost behind speeds up: {}", behind.elastic_rate);
        let normal_t = t - behind.playback.start_time();
        assert!(behind.playback_t(t) > normal_t + 0.05, "the playback clock runs ahead: {} vs {normal_t}", behind.playback_t(t));
        let warped = ghost_pose_at(&session, &behind, t, 0.0).expect("warped pose");
        behind.elastic = false;
        let plain = ghost_pose_at(&session, &behind, t, 0.0).expect("plain pose");
        assert!(warped.0[2] > plain.0[2] + 0.5, "the warped ghost is ahead: {} vs {}", warped.0[2], plain.0[2]);
        // The clock advances linearly at the eased rate, so consecutive drawn poses stay continuous.
        behind.elastic = true;
        let (a, b) = (behind.playback_time(t), behind.playback_time(t + STEP));
        assert!((b - a - behind.elastic_rate * STEP).abs() < 1e-9);

        let mut ahead = ghost_following(&session);
        ahead.phase = FirmPhase::Solid;
        ahead.elastic = true;
        let mut s = start_sim;
        for _ in 0..30 {
            update_elastic_ghost(&mut ahead, s, true, Some([0.0, 110.0, -10_000.0]), 8192.0);
            s += STEP;
        }
        assert!(ahead.elastic_rate < 1.0, "a ghost ahead slows down: {}", ahead.elastic_rate);
        assert!(ahead.playback_t(s) < s - ahead.playback.start_time() - 0.05);
    }
}
