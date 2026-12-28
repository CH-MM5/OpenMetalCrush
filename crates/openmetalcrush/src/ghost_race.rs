//! A saved Hall of Fame recording raced against live as a see-through ghost (OMC only): the recording is compacted to
//! the human-driven truck (and the moved objects/crush/penalties), and the ghost follows it on the race's session
//! clock - so the countdown and the launch line up with the recording's own start, including the recorded grid slot
//! (`RaceConditions::start_slot`). The ghost uses the recorded truck's model and is drawn through the Time Attack
//! ghost pipeline (`RaceScene`, `RaceDraw::ghost`).

use crate::race_hud::MapGhost;
use omc_rules::extensions::time_attack::{GhostFrame, GhostPose};
use omc_rules::replay::{Playback, PlayedTruck};
use openphotex::mtm::replay::MtmReplay;

/// The axles' travel a replay draws them at (`createPlayback`'s `restTravel`; the ghost has no suspension history).
const REST_TRAVEL: f64 = -4.0;

/// ELASTIC ghosts: within this distance of the live truck they run at recorded speed.
const ELASTIC_START_FT: f64 = 20.0;
/// ELASTIC ghosts: by this distance ahead or behind they reach their slowest/fastest playback rate.
const ELASTIC_FULL_FT: f64 = 180.0;
/// ELASTIC ghosts: slowest recorded-speed share when far ahead.
const ELASTIC_MIN_RATE: f64 = 0.5;
/// ELASTIC ghosts: fastest recorded-speed multiple when far behind.
const ELASTIC_MAX_RATE: f64 = 1.8;
/// ELASTIC ghosts: seconds for the playback rate to ease toward its distance target (no jolts).
pub(crate) const ELASTIC_RATE_SMOOTH_S: f64 = 0.35;

fn smoothstep01(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Signed distance of a recorded ghost ahead of the live truck along the ghost's heading (negative means behind),
/// wrapping around the world like the nearest copy.
pub(crate) fn elastic_gap_ahead(p: &PlayedTruck, player: [f64; 3], world_ft: f64) -> f64 {
    let ghost_at = omc_rules::replay::nearest_copy(p.pos, player, world_ft);
    let (dx, dz) = (player[0] - ghost_at[0], player[2] - ghost_at[2]);
    let (hx, hz) = (p.matrix[2], p.matrix[8]);
    let hl = (hx * hx + hz * hz).sqrt().max(1e-9);
    -(dx * hx + dz * hz) / hl
}

/// Playback speed multiple for an elastic ghost a signed distance ahead of the live truck (negative means behind).
pub(crate) fn elastic_rate_for_gap(gap_ft: f64) -> f64 {
    let blend = smoothstep01((gap_ft.abs() - ELASTIC_START_FT) / (ELASTIC_FULL_FT - ELASTIC_START_FT));
    if gap_ft >= 0.0 {
        1.0 - (1.0 - ELASTIC_MIN_RATE) * blend
    } else {
        1.0 + (ELASTIC_MAX_RATE - 1.0) * blend
    }
}

/// A recorded run played live as a ghost, and the model of its truck in the race's built tracks.
pub struct LiveGhost {
    playback: Playback,
    model: usize,
    /// The recorded human driver's name and the recorded truck's catalogue name (for the course map).
    driver: String,
    truck_name: String,
    world_ft: f64,
    /// ELASTIC mode: warp the playback clock smoothly to stay near the live truck.
    elastic: bool,
    elastic_offset: f64,
    elastic_rate: f64,
    elastic_prev_time: Option<f64>,
}

impl LiveGhost {
    /// `model`: the index of the recorded truck's model among the race's built trucks; `world_ft`: the race's world.
    pub fn new(replay: &MtmReplay, model: usize, world_ft: f64) -> LiveGhost {
        let vehicle = replay.vehicles.first();
        LiveGhost {
            playback: Playback::new(replay, None, world_ft),
            model,
            driver: vehicle.map(|v| v.driver.clone()).unwrap_or_default(),
            truck_name: vehicle.map(|v| v.truck.clone()).unwrap_or_default(),
            world_ft,
            elastic: false,
            elastic_offset: 0.0,
            elastic_rate: 1.0,
            elastic_prev_time: None,
        }
    }

    /// The recorded truck's display name, when the catalogue has a nicer one than the replay's file name.
    pub fn with_truck_name(mut self, truck_name: String) -> Self {
        if !truck_name.is_empty() {
            self.truck_name = truck_name;
        }
        self
    }

    /// ELASTIC mode: the ghost speeds up when behind and slows down when ahead, easing between its recorded speed
    /// near the live truck and its bounds far away, while staying on the recorded racing line.
    pub fn with_elastic(mut self, elastic: bool) -> Self {
        self.elastic = elastic;
        self
    }

    /// The model the ghost is drawn with.
    pub fn model(&self) -> usize {
        self.model
    }

    /// The ghost's pose at the race's session time (`SimFrame::time`), aligned with the recording's first frame.
    /// Before the recording starts it holds the first pose; after it ends it holds the last. In ELASTIC mode
    /// `player_at` is the live truck's position and `race_started` gates the playback-speed adjustment.
    pub fn frame(&mut self, session_time: f64, player_at: Option<[f64; 3]>, race_started: bool) -> Option<GhostFrame> {
        if self.elastic {
            let start = self.playback.start_time();
            let prev = self.elastic_prev_time.replace(session_time);
            if !race_started || session_time < start {
                self.elastic_offset = 0.0;
                self.elastic_rate = 1.0;
            } else if let Some(prev) = prev {
                let dt = (session_time - prev).clamp(0.0, 0.1);
                if session_time < prev - 0.05 {
                    self.elastic_offset = 0.0;
                    self.elastic_rate = 1.0;
                } else if dt > 0.0 {
                    let play_rel = (session_time + self.elastic_offset - start).clamp(0.0, self.playback.duration);
                    if let (Some(p), Some(player)) = (
                        self.playback.at(play_rel).trucks.first().copied().flatten(),
                        player_at,
                    ) {
                        let target = elastic_rate_for_gap(elastic_gap_ahead(&p, player, self.world_ft));
                        let k = 1.0 - (-dt / ELASTIC_RATE_SMOOTH_S).exp();
                        self.elastic_rate += (target - self.elastic_rate) * k;
                    }
                    self.elastic_offset += (self.elastic_rate - 1.0) * dt;
                    let min_off = start - session_time;
                    let max_off = start + self.playback.duration - session_time;
                    self.elastic_offset = self.elastic_offset.clamp(min_off, max_off);
                }
            }
        }
        let play_time = session_time + if self.elastic { self.elastic_offset } else { 0.0 };
        let t = play_time - self.playback.start_time();
        let played = self.playback.at(t).trucks.first().copied().flatten()?;
        Some(frame_from_played(&played))
    }

    /// The ghost as the course map shows it, like another competitor. When its recorded driver has the same name
    /// as the human driver it is labelled `Ghost <name>` so the two map entries stay distinct.
    pub fn map_ghost(&self, frame: GhostFrame, human_driver: &str) -> MapGhost {
        let driver = if !self.driver.is_empty() && self.driver == human_driver {
            format!("Ghost {}", self.driver)
        } else {
            self.driver.clone()
        };
        MapGhost {
            pos: frame.pose.pos,
            heading: frame.pose.euler[2],
            truck_name: self.truck_name.clone(),
            driver,
        }
    }
}

/// A frame of the recorded human truck as a Time Attack-shaped ghost pose.
pub fn frame_from_played(t: &PlayedTruck) -> GhostFrame {
    GhostFrame {
        pose: GhostPose {
            pos: t.pos,
            euler: t.euler,
            axles: [(0.0, REST_TRAVEL); 2],
            steer: t.steer,
            rear_steer: t.rear_steer,
            tires: t.tires,
        },
        matrix: t.matrix,
    }
}

/// Seats a ghost's wheels on the drawn ground as a live truck is seated (`race_ground::seated`): the replay has no
/// axle-travel history, so without this the ghost's fixed rest travel can leave its wheels under a smoothed track.
pub fn seat_frame(
    mut frame: GhostFrame, ground: &crate::race_ground::RaceGround, seat: &crate::race_ground::Seat, ice_level_ft: Option<f64>,
) -> GhostFrame {
    let pose = omc_render::TruckPose {
        pos: frame.pose.pos,
        matrix: frame.matrix,
        axles: frame.pose.axles,
        steer: frame.pose.steer,
        rear_steer: frame.pose.rear_steer,
        tire_angles: frame.pose.tires,
        scale: 1.0,
    };
    let seated = crate::race_ground::seated(&pose, ground, seat, ice_level_ft);
    frame.pose.pos = seated.pos;
    frame.pose.axles = seated.axles;
    frame.pose.steer = seated.steer;
    frame.pose.rear_steer = seated.rear_steer;
    frame.pose.tires = seated.tire_angles;
    frame.matrix = seated.matrix;
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::replay::{RecorderConfig, ReplayRecorder, TruckSnap};
    use openphotex::mtm::replay::MtmReplayVehicle;

    fn recorded() -> MtmReplay {
        let mut r = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Ann".into() }],
            ..Default::default()
        });
        let snap = |x: f64| TruckSnap { pos: [x, 10.0, 100.0], bvel: [0.0, 0.0, 20.0], gear: 3, ..Default::default() };
        r.update(0.25, &[snap(10.0)], &[], &|_| 0, None, None);
        r.update(0.5, &[snap(20.0)], &[], &|_| 0, None, None);
        r.build(None)
    }

    #[test]
    fn ghost_follows_the_recording_on_the_race_session_clock() {
        let replay = recorded();
        let mut ghost = LiveGhost::new(&replay, 2, 8192.0);
        assert_eq!(ghost.model(), 2);
        let mut x = |t: f64| ghost.frame(t, None, false).expect("a ghost frame").pose.pos[0];
        // The recording's first frame is at 0.25 s session time (its countdown); before it the ghost holds that pose.
        assert!((x(0.0) - 10.0).abs() < 1e-6, "before the first frame: {}", x(0.0));
        assert!((x(0.25) - 10.0).abs() < 1e-6, "first frame: {}", x(0.25));
        // Halfway between the 0.25 s and 0.5 s frames (0.375 s session time) the pose is interpolated.
        assert!((x(0.375) - 15.0).abs() < 1e-6, "midpoint: {}", x(0.375));
        assert!((x(0.5) - 20.0).abs() < 1e-6, "second frame: {}", x(0.5));
        assert!((x(5.0) - 20.0).abs() < 1e-6, "after the recording holds the last pose: {}", x(5.0));
    }

    #[test]
    fn the_map_ghost_is_named_after_its_driver_and_prefixed_when_it_matches_the_human() {
        let replay = recorded();
        let mut ghost = LiveGhost::new(&replay, 2, 8192.0).with_truck_name("Bigfoot".into());
        let frame = ghost.frame(0.25, None, false).unwrap();
        let same = ghost.map_ghost(frame, "Ann");
        assert_eq!((same.driver.as_str(), same.truck_name.as_str()), ("Ghost Ann", "Bigfoot"));
        assert_eq!((same.pos, same.heading), (frame.pose.pos, frame.pose.euler[2]));
        let other = ghost.map_ghost(frame, "Bob");
        assert_eq!(other.driver, "Ann", "a recorded driver with another name is left as recorded");
    }

    fn recorded_line() -> MtmReplay {
        let mut r = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Ann".into() }],
            ..Default::default()
        });
        for k in 0..=40 {
            let t = k as f64 * 0.25;
            r.update(t, &[TruckSnap { pos: [0.0, 10.0, 100.0 + t * 80.0], euler: [0.0, 0.0, 0.0], bvel: [0.0, 0.0, 80.0], gear: 4, ..Default::default() }], &[], &|_| 0, None, None);
        }
        r.build(None)
    }

    #[test]
    fn elastic_rate_is_actual_speed_nearby_and_smoothly_bounded_far_away() {
        assert_eq!(elastic_rate_for_gap(0.0), 1.0);
        assert_eq!(elastic_rate_for_gap(ELASTIC_START_FT - 1.0), 1.0);
        assert_eq!(elastic_rate_for_gap(-(ELASTIC_START_FT - 1.0)), 1.0);
        assert!((elastic_rate_for_gap(ELASTIC_FULL_FT) - ELASTIC_MIN_RATE).abs() < 1e-9);
        assert!((elastic_rate_for_gap(-ELASTIC_FULL_FT) - ELASTIC_MAX_RATE).abs() < 1e-9);
        assert!(elastic_rate_for_gap(100.0) < 1.0 && elastic_rate_for_gap(100.0) > ELASTIC_MIN_RATE);
        assert!(elastic_rate_for_gap(-100.0) > 1.0 && elastic_rate_for_gap(-100.0) < ELASTIC_MAX_RATE);
        // No jump across the nearby-to-far distance range.
        let mut prev = elastic_rate_for_gap(0.0);
        for step in 1..=300 {
            let r = elastic_rate_for_gap(step as f64 * 2.0);
            assert!((r - prev).abs() < 0.02, "rate jumped at {step}: {prev} -> {r}");
            prev = r;
        }
    }

    #[test]
    fn elastic_ghost_slows_when_ahead_speeds_up_when_behind_and_eases_between() {
        let replay = recorded_line();
        let z = |g: &mut LiveGhost, t: f64, player: Option<[f64; 3]>| g.frame(t, player, true).unwrap().pose.pos[2];
        // Player far ahead: the ghost is behind and speeds up, gradually (not a jump on the first frame).
        let mut behind = LiveGhost::new(&replay, 0, 8192.0).with_elastic(true);
        let mut normal = LiveGhost::new(&replay, 0, 8192.0);
        let player_ahead = Some([0.0, 10.0, 10_000.0]);
        let first = z(&mut behind, 0.30, player_ahead);
        let first_normal = z(&mut normal, 0.30, None);
        assert!((first - first_normal).abs() < 2.0, "nearby speed starts from actual speed, not a jump");
        for k in 1..=90 {
            let t = 0.30 + k as f64 / 60.0;
            let _ = z(&mut behind, t, player_ahead);
            let _ = z(&mut normal, t, None);
        }
        let t = 0.30 + 90.0 / 60.0;
        let fast = z(&mut behind, t, player_ahead);
        let base = z(&mut normal, t, None);
        assert!(fast > base + 5.0, "behind ghost speeds up: {fast} vs {base}");
        assert!(behind.elastic_rate > 1.0 && behind.elastic_rate <= ELASTIC_MAX_RATE);

        // Player far behind: the ghost is ahead and slows down.
        let mut ahead = LiveGhost::new(&replay, 0, 8192.0).with_elastic(true);
        let mut normal2 = LiveGhost::new(&replay, 0, 8192.0);
        let player_behind = Some([0.0, 10.0, -10_000.0]);
        for k in 0..=90 {
            let t = 0.30 + k as f64 / 60.0;
            let _ = z(&mut ahead, t, player_behind);
            let _ = z(&mut normal2, t, None);
        }
        let slow = z(&mut ahead, t, player_behind);
        let base2 = z(&mut normal2, t, None);
        assert!(slow < base2 - 5.0, "ahead ghost slows down: {slow} vs {base2}");
        assert!(ahead.elastic_rate < 1.0 && ahead.elastic_rate >= ELASTIC_MIN_RATE);
    }
}
