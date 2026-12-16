//! Port of OpenMTM2's `src/game/heli-flight.js`: the recovery helicopter as the port runs it for the player.
//!
//! The original only lifted a truck that lay stuck on its hull; here the Helicopter key works at any time and is
//! immediate. The truck is frozen; the helicopter spirals in, hooks it, carries it in the air to the nearest point of
//! the course, turning it to face along the course and levelling it, and sets it down. In a race only the part of the
//! course round the truck's own segment is searched (`course_window`), so at a crossroads it is not set down on
//! another part of the lap. The computer trucks keep the game's own flight (MONSTER_EXE_ANALYSIS.md 8.2, 0x46ed90):
//! `timer_visual` places the helicopter for that flight from the truck's `heli_timer`.

use openphotex_sim::mtm2::{hypot2, js_round, max, min, CourseSegment, Mtm2TruckState};
use std::f64::consts::PI;

const TWO_PI: f64 = PI * 2.0;

/// An angle brought into -pi to pi.
pub fn wrap_pi(a: f64) -> f64 {
    a - js_round(a / TWO_PI) * TWO_PI
}
fn smooth(u: f64) -> f64 {
    u * u * (3.0 - 2.0 * u)
}
fn lerp(a: f64, b: f64, u: f64) -> f64 {
    a + (b - a) * u
}

/// The truck hangs this far under the helicopter (the game draws the helicopter 12 ft above the truck's origin).
pub const HANG_FT: f64 = 12.0;
pub const APPROACH_S: f64 = 1.5;
pub const CARRY_S: f64 = 4.0;
pub const SET_DOWN_S: f64 = 1.5;
pub const DEPART_S: f64 = 3.0;
pub const APPROACH_FT: f64 = 60.0;
/// Height above the ground at which the truck travels, and at which it is let go.
pub const CRUISE_FT: f64 = 30.0;
pub const DROP_FT: f64 = 6.0;
/// The helicopter never takes the truck lower than this over the ground.
pub const CLEARANCE_FT: f64 = 8.0;
const DEPART_RATE_FT: f64 = 40.0;
/// The part of the course the helicopter may set a truck down on (an addition): from this many segments before the
/// one it is on to this many after.
pub const WINDOW_BACK: usize = 2;
pub const WINDOW_AHEAD: usize = 6;

/// The point of a course segment nearest (in x and z) to a position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub z: f64,
    /// The share of the segment driven by then, 0 to 1.
    pub u: f64,
    /// The heading the course runs there.
    pub heading: f64,
    pub distance: f64,
}

/// The point of course segment `seg` nearest (in x and z) to `pos`; None for a segment of no size.
pub fn spot_on_segment(seg: &CourseSegment, pos: &[f64; 3]) -> Option<Spot> {
    match seg {
        CourseSegment::Arc(a) => {
            let span = wrap_pi(a.exit_angle - a.entry_angle);
            if !(span.abs() >= 1e-6) {
                return None;
            }
            let rel = wrap_pi((pos[0] - a.centre[0]).atan2(pos[2] - a.centre[2]) - a.entry_angle);
            let u = min(1.0, max(0.0, rel / span));
            let angle = a.entry_angle + span * u;
            let (x, z) = (a.centre[0] + angle.sin() * a.radius, a.centre[2] + angle.cos() * a.radius);
            Some(Spot {
                x,
                z,
                u,
                heading: angle + if span >= 0.0 { PI / 2.0 } else { -PI / 2.0 },
                distance: hypot2(x - pos[0], z - pos[2]),
            })
        }
        CourseSegment::Straight(s) => {
            let (dx, dz) = (s.end[0] - s.start[0], s.end[2] - s.start[2]);
            let length2 = dx * dx + dz * dz;
            if !(length2 >= 1e-9) {
                return None;
            }
            let u = min(1.0, max(0.0, ((pos[0] - s.start[0]) * dx + (pos[2] - s.start[2]) * dz) / length2));
            let (x, z) = (s.start[0] + dx * u, s.start[2] + dz * u);
            Some(Spot { x, z, u, heading: dx.atan2(dz), distance: hypot2(x - pos[0], z - pos[2]) })
        }
    }
}

/// The course segment indexes of a window round segment `around`: `back` before it and `ahead` after it, in the
/// order they are driven (the course wraps). All of them when `around` is not a segment of the course.
pub fn course_window(count: usize, around: Option<usize>, back: usize, ahead: usize) -> CourseWindow {
    match around {
        Some(a) if a < count && back + ahead + 1 < count => CourseWindow { count, start: a + count - back, len: back + ahead + 1, k: 0 },
        _ => CourseWindow { count, start: 0, len: count, k: 0 },
    }
}

/// The indexes `course_window` gives, in order, without a list.
#[derive(Debug, Clone, Copy)]
pub struct CourseWindow {
    count: usize,
    start: usize,
    len: usize,
    k: usize,
}

impl Iterator for CourseWindow {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        if self.k >= self.len {
            return None;
        }
        let i = (self.start + self.k) % self.count;
        self.k += 1;
        Some(i)
    }
}

/// The height the course runs at, `u` (0 to 1) of the way along segment `i`: along a straight between its ends, round
/// an arc between the straights it joins.
pub fn course_height(course: &[CourseSegment], i: usize, u: f64) -> f64 {
    let lerp_y = |a: Option<f64>, b: Option<f64>| -> Option<f64> {
        let fa = a.filter(|v| v.is_finite());
        let fb = b.filter(|v| v.is_finite());
        match (fa, fb) {
            (Some(a), Some(b)) => Some(a + (b - a) * u),
            (Some(a), None) => Some(a),
            _ => b,
        }
    };
    match &course[i] {
        CourseSegment::Straight(s) => lerp_y(Some(s.start[1]), Some(s.end[1])).unwrap_or(f64::NAN),
        CourseSegment::Arc(a) => {
            let n = course.len();
            let before = course[(i + n - 1) % n].as_straight().map(|s| s.end[1]);
            let after = course[(i + 1) % n].as_straight().map(|s| s.start[1]);
            match lerp_y(before, after) {
                Some(y) if y.is_finite() => y,
                _ => a.centre[1],
            }
        }
    }
}

/// The nearest point of the course to a position, with the heading the course runs there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CourseSpot {
    pub pos: [f64; 3],
    pub heading: f64,
    pub distance: f64,
    pub segment: usize,
}

/// The nearest point of the course (in x and z) to `pos`, or None for no course. `course` is the oriented course,
/// `height(x, z, course_y)` the ground, asked with the height the course runs at there. `around`, the segment the
/// truck is on in the race, keeps the search to the part of the course it has reached.
pub fn nearest_course_spot(
    course: &[CourseSegment], pos: &[f64; 3], height: impl Fn(f64, f64, f64) -> f64, around: Option<usize>,
) -> Option<CourseSpot> {
    if course.is_empty() {
        return None;
    }
    let mut best: Option<(Spot, usize)> = None;
    for i in course_window(course.len(), around, WINDOW_BACK, WINDOW_AHEAD) {
        if let Some(spot) = spot_on_segment(&course[i], pos) {
            if best.map_or(true, |(b, _)| spot.distance < b.distance) {
                best = Some((spot, i));
            }
        }
    }
    let (b, segment) = best?;
    let y = height(b.x, b.z, course_height(course, segment, b.u));
    Some(CourseSpot { pos: [b.x, y, b.z], heading: b.heading, distance: b.distance, segment })
}

/// A segment's length along the course, ft (in x and z).
fn segment_length(seg: &CourseSegment) -> f64 {
    match seg {
        CourseSegment::Arc(a) => wrap_pi(a.exit_angle - a.entry_angle).abs() * a.radius,
        CourseSegment::Straight(s) => hypot2(s.end[0] - s.start[0], s.end[2] - s.start[2]),
    }
}

/// The point `u` (0 to 1) of the way along a segment, (x, z).
fn segment_point(seg: &CourseSegment, u: f64) -> (f64, f64) {
    match seg {
        CourseSegment::Arc(a) => {
            let angle = a.entry_angle + wrap_pi(a.exit_angle - a.entry_angle) * u;
            (a.centre[0] + angle.sin() * a.radius, a.centre[2] + angle.cos() * a.radius)
        }
        CourseSegment::Straight(s) => (lerp(s.start[0], s.end[0], u), lerp(s.start[2], s.end[2], u)),
    }
}

/// The point `ahead` ft on along the course from its point nearest `pos` (in x and z), with `y` the truck's own, or
/// None for no course (`courseLookAhead`). `around` keeps the search to the part of the course round the truck's
/// segment. Community Patch 4 beta 0.55 faces a righted computer truck at this point with `ahead` 100 ft.
pub fn course_look_ahead(course: &[CourseSegment], pos: &[f64; 3], ahead: f64, around: Option<usize>) -> Option<[f64; 3]> {
    if course.is_empty() {
        return None;
    }
    let mut best: Option<(Spot, usize)> = None;
    for i in course_window(course.len(), around, WINDOW_BACK, WINDOW_AHEAD) {
        if let Some(spot) = spot_on_segment(&course[i], pos) {
            if best.map_or(true, |(b, _)| spot.distance < b.distance) {
                best = Some((spot, i));
            }
        }
    }
    let (b, mut i) = best?;
    let (mut u, mut left) = (b.u, ahead);
    // At most once round the course.
    for _ in 0..=course.len() {
        let length = segment_length(&course[i]);
        let rest = (1.0 - u) * length;
        if rest >= left && length > 0.0 {
            let (x, z) = segment_point(&course[i], u + left / length);
            return Some([x, pos[1], z]);
        }
        left -= rest;
        i = (i + 1) % course.len();
        u = 0.0;
    }
    let (x, z) = segment_point(&course[i], 0.0);
    Some([x, pos[1], z])
}

/// A flight under way (`createFlight`).
#[derive(Debug, Clone, PartialEq)]
pub struct Flight {
    pub t: f64,
    pub teryl: bool,
    pub from_pos: [f64; 3],
    pub from_pitch: f64,
    pub from_roll: f64,
    pub from_heading: f64,
    pub to_pos: [f64; 3],
    pub to_heading: f64,
    pub cruise_y: f64,
    pub lift_delay: f64,
    pub descent_lead: f64,
    pub angle: f64,
}

/// Start a flight for a truck at `s` to `(pos, heading)`. `teryl` asks for the pterodactyl.
pub fn create_flight(s: &Mtm2TruckState, pos: [f64; 3], heading: f64, teryl: bool) -> Flight {
    Flight {
        t: 0.0,
        teryl,
        from_pos: s.pos,
        from_pitch: s.euler[0],
        from_roll: s.euler[1],
        from_heading: s.euler[2],
        to_pos: pos,
        to_heading: heading,
        cruise_y: s.pos[1].max(pos[1]) + CRUISE_FT,
        lift_delay: 0.0,
        descent_lead: 0.0,
        angle: (s.pos[0] - pos[0]).atan2(s.pos[2] - pos[2]),
    }
}

/// The same OMC rescue arc drives the truck and the full heliline preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RescuePath {
    start: [f64; 3],
    drop: [f64; 3],
    peak: f64,
    lift_delay: f64,
    descent_lead: f64,
}

impl RescuePath {
    /// Two parabolas share a horizontal tangent at the crest. Ease horizontal travel so that
    /// a nearby obstacle can delay crossing without introducing a corner or a stop at the crest.
    pub fn point(&self, u: f64) -> [f64; 3] {
        let span = 1.0 - self.lift_delay - self.descent_lead;
        let travel = smooth(((u - self.lift_delay) / span).clamp(0.0, 1.0));
        let base = if u < 0.5 { self.start[1] } else { self.drop[1] };
        let height = lerp(base, self.peak, 4.0 * u * (1.0 - u));
        [lerp(self.start[0], self.drop[0], travel), height, lerp(self.start[2], self.drop[2], travel)]
    }
}

impl Flight {
    pub fn path(&self) -> RescuePath {
        RescuePath {
            start: self.from_pos, drop: self.to_pos, peak: self.cruise_y,
            lift_delay: self.lift_delay, descent_lead: self.descent_lead,
        }
    }
}

pub fn flight_seconds() -> f64 {
    APPROACH_S + CARRY_S + SET_DOWN_S
}

/// Move the frozen truck for one step of the flight; returns true when it is set down. `ground_at(x, z, y)` is the
/// ground under a truck at height y.
pub fn step_flight(f: &mut Flight, s: &mut Mtm2TruckState, dt: f64, ground_at: impl Fn(f64, f64, f64) -> f64) -> bool {
    f.t += dt;
    let end = flight_seconds();
    if f.t < APPROACH_S {
        return false;
    }
    let u = smooth(((f.t - APPROACH_S) / (CARRY_S + SET_DOWN_S)).min(1.0));
    let [x, y, z] = f.path().point(u);
    // Keep the normal release clearance as the preview continues to the landing surface.
    let floor = if u >= 0.5 { f.to_pos[1] + DROP_FT } else { f.from_pos[1] };
    s.pos = [x, y.max(floor).max(ground_at(x, z, y) + CLEARANCE_FT), z];
    s.euler[0] = f.from_pitch * (1.0 - u);
    s.euler[1] = f.from_roll * (1.0 - u);
    s.euler[2] = f.from_heading + wrap_pi(f.to_heading - f.from_heading) * u;
    f.t >= end
}

impl HeliVisual {
    // Keep the airframe clear of the waves (OpenMTM2 heli-flight.js clearWater).
    pub fn clear_water(&mut self, level: Option<f64>) {
        if let Some(level) = level {
            self.pos[1] = self.pos[1].max(level + 4.0);
        }
    }
}

/// Where the helicopter is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeliVisual {
    pub pos: [f64; 3],
    pub heading: f64,
    pub teryl: bool,
}

/// Where the helicopter is for a flight at its present time (`s` is the truck).
pub fn flight_visual(f: &Flight, s: &Mtm2TruckState) -> HeliVisual {
    if f.t < APPROACH_S {
        let u = smooth(f.t / APPROACH_S);
        let (r, a) = (APPROACH_FT * (1.0 - u), f.angle + 0.5 * PI * u);
        let (x, z) = (s.pos[0] + a.sin() * r, s.pos[2] + a.cos() * r);
        return HeliVisual { pos: [x, s.pos[1] + HANG_FT + r, z], heading: (s.pos[0] - x).atan2(s.pos[2] - z), teryl: f.teryl };
    }
    HeliVisual { pos: [s.pos[0], s.pos[1] + HANG_FT, s.pos[2]], heading: s.euler[2], teryl: f.teryl }
}

/// The helicopter leaving a truck it let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Exit {
    pub t: f64,
    pub pos: [f64; 3],
    pub heading: f64,
    pub teryl: bool,
}

/// After the truck is let go the helicopter climbs away for a few seconds; None after.
pub fn depart_visual(exit: &Exit) -> Option<HeliVisual> {
    if exit.t >= DEPART_S {
        return None;
    }
    Some(HeliVisual {
        pos: [exit.pos[0], exit.pos[1] + HANG_FT + DEPART_RATE_FT * exit.t, exit.pos[2]],
        heading: exit.heading,
        teryl: exit.teryl,
    })
}

/// The game's own flight, placed from the truck's `heli_timer` (15 s down to 0; 0x46ed90).
pub fn timer_visual(timer: f64, pos: &[f64; 3], heading: f64) -> Option<HeliVisual> {
    if !(timer > 0.0) {
        return None;
    }
    if timer >= 10.0 {
        let r = (min(timer, 15.0) - 10.0) * 40.0;
        let a = heading + PI - timer * (PI / 2.0);
        let (x, z) = (pos[0] + a.sin() * r, pos[2] + a.cos() * r);
        return Some(HeliVisual { pos: [x, pos[1] + HANG_FT + r, z], heading: (pos[0] - x).atan2(pos[2] - z), teryl: false });
    }
    Some(HeliVisual { pos: [pos[0], pos[1] + HANG_FT, pos[2]], heading, teryl: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underwater_rescue_clears_water() {
        let truck = [10.0, 140.0, 20.0];
        let mut heli = timer_visual(9.0, &truck, 0.0).unwrap();
        heli.clear_water(None);
        assert_eq!(heli.pos[1], 152.0);
        heli.clear_water(Some(185.0));
        assert_eq!(heli.pos, [10.0, 189.0, 20.0]);
        let mut high = timer_visual(14.0, &truck, 0.0).unwrap();
        high.clear_water(Some(185.0));
        assert_eq!(high.pos[1], 312.0);
    }

    #[test]
    fn window_wraps() {
        let w: Vec<usize> = course_window(20, Some(1), 2, 6).collect();
        assert_eq!(w, vec![19, 0, 1, 2, 3, 4, 5, 6, 7]);
        let all: Vec<usize> = course_window(6, Some(1), 2, 6).collect();
        assert_eq!(all, vec![0, 1, 2, 3, 4, 5]);
    }

    fn straight(start: [f64; 3], end: [f64; 3]) -> CourseSegment {
        CourseSegment::Straight(openphotex_sim::mtm2::CourseStraight {
            ctype: 1,
            cspeed_type: 0,
            start,
            end,
            dec_point: 0.0,
            speed: 0.0,
            speed_limit: 0.0,
            track_width: 0.0,
            last_entry: false,
        })
    }

    // OpenMTM2 tests/heli-flight.test.mjs, "CP4 beta 0.55: the look-ahead point is 100 ft on along the course".
    #[test]
    fn the_look_ahead_point_is_100_ft_on_along_the_course() {
        let arc = CourseSegment::Arc(openphotex_sim::mtm2::CourseArc {
            centre: [50.0, 0.0, 200.0],
            entry_angle: -PI / 2.0,
            exit_angle: 0.0,
            radius: 50.0,
            dec_point: 0.0,
            speed: 0.0,
            bank: 0.0,
            last_entry: false,
        });
        let course = [straight([0.0, 0.0, 0.0], [0.0, 0.0, 200.0]), arc, straight([50.0, 0.0, 250.0], [300.0, 0.0, 250.0])];
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} != {b}");
        let a = course_look_ahead(&course, &[10.0, 7.0, 50.0], 100.0, None).unwrap();
        near(a[0], 0.0);
        near(a[1], 7.0);
        near(a[2], 150.0);
        let b = course_look_ahead(&course, &[0.0, 0.0, 180.0], 100.0, None).unwrap();
        near(b[2], 250.0);
        near(b[0], 50.0 + (100.0 - 20.0 - PI * 25.0));
        assert_eq!(course_look_ahead(&[], &[0.0; 3], 100.0, None), None);
    }

    // OpenMTM2 tests/heli-flight.test.mjs (629cb0c): "the ground is asked with the height the course runs at, so a
    // deck is told from what lies under it".
    #[test]
    fn the_ground_is_asked_with_the_height_the_course_runs_at() {
        // A bridge: a straight climbing from 10 ft to 30 ft, an arc, a straight level at 30 ft.
        let up = straight([0.0, 10.0, 0.0], [0.0, 30.0, 100.0]);
        let bend = CourseSegment::Arc(openphotex_sim::mtm2::CourseArc {
            centre: [50.0, 0.0, 100.0],
            entry_angle: -PI / 2.0,
            exit_angle: 0.0,
            radius: 50.0,
            dec_point: 0.0,
            speed: 0.0,
            bank: 0.0,
            last_entry: false,
        });
        let level = straight([50.0, 30.0, 150.0], [200.0, 40.0, 150.0]);
        let course = [up, bend, level];
        assert_eq!(course_height(&course, 0, 0.25), 15.0);
        assert_eq!(course_height(&course, 2, 0.5), 35.0);
        // Round an arc: between the end of the straight before it and the start of the one after.
        assert_eq!(course_height(&course, 1, 0.5), 30.0);
        // A ground of meshes: the deck where it is asked at the deck's height, the water under it otherwise.
        let asked = std::cell::RefCell::new(Vec::new());
        let ground = |_: f64, _: f64, y: f64| {
            asked.borrow_mut().push(y);
            if y > 12.0 { y } else { 0.0 }
        };
        let spot = nearest_course_spot(&course, &[5.0, 0.0, 50.0], ground, None).unwrap();
        assert_eq!(spot.pos, [0.0, 20.0, 50.0]);
        assert_eq!(*asked.borrow(), [20.0], "asked once, for the spot chosen, at the course's height there");
        // A ground that takes no height (the terrain) is asked as before.
        assert_eq!(nearest_course_spot(&course, &[5.0, 0.0, 50.0], |_, _, _| 7.0, None).unwrap().pos, [0.0, 7.0, 50.0]);
    }

    // OpenMTM2 tests/heli-flight.test.mjs (629cb0c): "in the air the truck clears what lies under the height it flies at".
    #[test]
    fn in_the_air_the_truck_clears_what_lies_under_the_height_it_flies_at() {
        let mut s = openphotex_sim::mtm2::create_truck_state(&[0.0, 50.0, 0.0], 0.0, 1, None);
        s.euler = [0.0; 3];
        let mut flight = create_flight(&s, [100.0, 50.0, 0.0], 0.0, false);
        let seen = std::cell::RefCell::new(Vec::new());
        let mut t = 0.0;
        while t < APPROACH_S + CARRY_S + SET_DOWN_S + 0.1 {
            step_flight(&mut flight, &mut s, 1.0 / 60.0, |_, _, y| {
                seen.borrow_mut().push(y);
                50.0
            });
            t += 1.0 / 60.0;
        }
        let seen = seen.borrow();
        assert!(!seen.is_empty() && seen.iter().all(|y| y.is_finite()), "every question carries the flight's height");
        assert!((s.pos[1] - 58.0).abs() < 0.01, "set down from the clearance over the spot's own surface");
    }
}
