//! How a truck's flag moves (MTM2.2's `.TR2` specification, 5.5): ports OpenMTM2 `src/game/flag-cloth.js`. A line of
//! points trails from the flag's top corner on the pole, each kept at its distance from the one before it, pushed by
//! gravity and by the air it goes through; the cloth is a sheet along that line, with a ripple that grows toward the free
//! end and quickens with the speed.
//!
//! A sight only: worked out where the truck is drawn, never in the simulation, and neither sent nor recorded. The line
//! moves in the world (game axes, feet) in steps of its own, so a flag waves alike at any frame rate; the cloth is given
//! in the truck's own axes.

use crate::truck_parts::{hinge_matrix, Hinge, PartsState};

const POINTS: usize = 8;
pub const COLUMNS: usize = 13;
pub const ROWS: usize = 7;
const STEP: f64 = 1.0 / 60.0;
/// The most of a frame's time that is worked out, seconds: a window that was hidden is not caught up with.
const MOST_S: f64 = 0.1;
/// Faster than this the pole did not drive there but was put there (the world's seam, a jump in a replay), ft/s.
const MOST_FT_S: f64 = 500.0;
const GRAVITY: f64 = 32.2;
/// What a step takes of a point's speed: `DRAG_STILL` always, and `DRAG_AIR` more for each ft/s.
const DRAG_AIR: f64 = 0.012;
const DRAG_STILL: f64 = 0.06;
const DRAG_MOST: f64 = 0.9;
/// One flag's vertices.
pub const VERTICES: usize = COLUMNS * ROWS;

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(v: V3, fallback: V3) -> V3 {
    let l = dot(v, v).sqrt();
    if l > 1e-6 { v.map(|x| x / l) } else { fallback }
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}
fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] + b[k])
}

/// A flag as the truck's build gives it (`flags`), body axes, feet: its top corner at the pole, the way the pole points
/// (length 1), its size, and the part it is fixed to (none: the frame).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FlagSpec {
    pub pos: V3,
    pub pole: V3,
    pub length: f64,
    pub height: f64,
    pub part: Option<usize>,
}

/// One flag's line and ripple (`createFlagCloth`).
#[derive(Debug, Clone)]
pub struct FlagCloth {
    length: f64,
    height: f64,
    scale: f64,
    segment: f64,
    /// The line in the world: where each point is and was a step ago, and its shape from the pole at the last two steps.
    at: [V3; POINTS],
    was: [V3; POINTS],
    shape: [V3; POINTS],
    shape_was: [V3; POINTS],
    root: V3,
    started: bool,
    owed: f64,
    air: f64,
    since_drawn: f64,
    phase: f64,
    /// The way the cloth faces, in the truck's axes: a flag that hangs along its pole has none of its own, and keeps it.
    side: Option<V3>,
}

impl FlagCloth {
    /// A flag `length` by `height` feet on a truck drawn at `scale` of its size; `phase` is where in its ripple it
    /// starts, so that two flags do not wave as one.
    pub fn new(length: f64, height: f64, scale: f64, phase: f64) -> FlagCloth {
        let zero = [[0.0; 3]; POINTS];
        FlagCloth {
            length, height, scale, phase,
            segment: length * scale / (POINTS - 1) as f64,
            at: zero, was: zero, shape: zero, shape_was: zero,
            root: [0.0; 3],
            started: false,
            owed: 0.0, air: 0.0, since_drawn: 0.0,
            side: None,
        }
    }

    /// Lets the line go: it hangs straight down when next asked to follow (a flag out of sight is not moved).
    pub fn rest(&mut self) {
        self.started = false;
    }

    fn keep_shape(&mut self) {
        self.shape = self.at.map(|p| sub(p, self.at[0]));
    }

    fn carry(&mut self, by: V3) {
        for p in self.at.iter_mut().chain(&mut self.was).chain(std::iter::once(&mut self.root)) {
            *p = add(*p, by);
        }
    }

    fn step(&mut self, to: V3) {
        self.shape_was = self.shape;
        let gone = sub(to, self.at[0]);
        let moved = dot(gone, gone).sqrt() / STEP;
        self.air += (moved.min(150.0) - self.air) * 0.1;
        self.at[0] = to;
        for i in 1..POINTS {
            let mut v = sub(self.at[i], self.was[i]).map(|x| x / STEP);
            // The air stands still in the world: it slows whatever goes through it, the more the faster.
            let keep = 1.0 - DRAG_MOST.min(DRAG_AIR * dot(v, v).sqrt() + DRAG_STILL);
            v = v.map(|x| x * keep);
            v[1] -= GRAVITY * STEP;
            self.was[i] = self.at[i];
            let before = self.at[i - 1];
            let d: V3 = std::array::from_fn(|a| self.at[i][a] + v[a] * STEP - before[a]);
            let far = dot(d, d).sqrt();
            self.at[i] = if far > 1e-6 { std::array::from_fn(|a| before[a] + d[a] * (self.segment / far)) } else { [before[0], before[1] - self.segment, before[2]] };
        }
        self.phase += STEP * (4.0 + self.air * 0.25);
        self.keep_shape();
    }

    /// The pole's top corner is at `to` in the world `dt` seconds after the last call; with no time it is only carried
    /// there.
    pub fn follow(&mut self, to: V3, dt: f64) {
        if !self.started {
            self.started = true;
            (self.owed, self.air, self.side, self.root) = (0.0, 0.0, None, to);
            self.at = std::array::from_fn(|i| [to[0], to[1] - i as f64 * self.segment, to[2]]);
            self.was = self.at;
            self.keep_shape();
            self.shape_was = self.shape;
            return;
        }
        let d = sub(to, self.root);
        if !(dt > 0.0) || dot(d, d).sqrt() > MOST_FT_S * dt {
            return self.carry(d);
        }
        let time = dt.min(MOST_S);
        let late = 1.0 - time / dt;
        if late > 0.0 {
            self.carry(d.map(|v| v * late));
        }
        let (from, share) = (self.root, time / dt);
        // A step falls where the pole was at that moment of the frame.
        let mut next = STEP - self.owed;
        while next <= time + 1e-9 {
            let k = next / time * share;
            self.step(std::array::from_fn(|a| from[a] + d[a] * k));
            next += STEP;
        }
        self.owed = (time - (next - STEP)).max(0.0);
        self.since_drawn += time;
        self.root = to;
    }

    /// The cloth now, on a truck turned by `m` (row-major, body to world): its vertices and their normals, row by row
    /// from the top and each from the pole outward. `corner` and `pole` (of length 1) are in body axes, feet; what is
    /// given is in the scene's, whose z is mirrored.
    pub fn drape(&mut self, m: &[f64; 9], corner: V3, pole: V3) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
        let between = (self.owed / STEP).min(1.0);
        let line: [V3; POINTS] = std::array::from_fn(|i| {
            let w: V3 = std::array::from_fn(|a| (self.shape_was[i][a] + (self.shape[i][a] - self.shape_was[i][a]) * between) / self.scale);
            std::array::from_fn(|c| m[c] * w[0] + m[c + 3] * w[1] + m[c + 6] * w[2])
        });
        // The way the line runs as a whole, and the way the cloth faces: across both it and the pole.
        let trail = unit(line[POINTS - 1], [0.0, -1.0, 0.0]);
        let mut facing = cross(trail, pole.map(|v| -v));
        if self.side.is_some_and(|s| dot(facing, s) < 0.0) {
            facing = facing.map(|v| -v);
        }
        let turn = if self.side.is_some() { 1.0 - 0.7f64.powf(self.since_drawn / STEP) } else { 1.0 };
        let from = self.side.unwrap_or_default();
        self.since_drawn = 0.0;
        let side = unit(std::array::from_fn(|a| from[a] + facing[a] * turn), self.side.unwrap_or([1.0, 0.0, 0.0]));
        self.side = Some(side);
        let along = dot(side, trail);
        let out = unit(std::array::from_fn(|a| side[a] - trail[a] * along), [1.0, 0.0, 0.0]);
        let back = cross(trail, out);
        let (length, height) = (self.length, self.height);
        let ripple = (0.02 + self.air * 0.004).min(0.25) * length / 3.0;
        let now = self.phase + self.owed * (4.0 + self.air * 0.25);

        let mut positions = Vec::with_capacity(VERTICES);
        for r in 0..ROWS {
            let down = r as f64 / (ROWS - 1) as f64;
            let d = pole.map(|v| -v * height * down);
            let folds = down * 2.5 * std::f64::consts::PI;
            let (sin, cos, a) = (folds.sin(), 1.0 - folds.cos(), (down * height).powi(2));
            for c in 0..COLUMNS {
                let share = c as f64 / (COLUMNS - 1) as f64;
                let place = share * (POINTS - 1) as f64;
                let i = (place as usize).min(POINTS - 2);
                let f = place - i as f64;
                let t: V3 = std::array::from_fn(|k| line[i][k] + (line[i + 1][k] - line[i][k]) * f);
                // No point of real cloth is farther from the corner than on the flat flag. As the line comes round to
                // run along the pole the lower rows close up toward it until that holds, and the cloth they give up goes
                // into folds.
                let keep = if a > 0.0 {
                    let (b, reach) = (dot(t, d), (share * length).powi(2) + a);
                    ((-b + (b * b - a * (dot(t, t) - reach)).max(0.0).sqrt()) / a).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let fold = (1.0 - keep) * height * 0.16;
                let across = ripple * share * (share * 7.2 - now + down).sin() + fold * sin;
                let behind = fold * cos;
                let p: V3 = std::array::from_fn(|k| corner[k] + t[k] + d[k] * keep + out[k] * across + back[k] * behind);
                positions.push([p[0] as f32, p[1] as f32, -p[2] as f32]);
            }
        }
        let normals = cloth_normals(&positions);
        (positions, normals)
    }
}

/// Where a flag is with its part (`flagPlace`): its corner and pole in body axes, moved by `shift` as the part is bent
/// and turned as it hangs; none when it is gone with the part. `part` is what its part turns about and its hinge, none on
/// the frame.
pub fn flag_place(flag: &FlagSpec, part: Option<(V3, Option<Hinge>)>, state: PartsState, shift: V3) -> Option<(V3, V3)> {
    let bit = flag.part.filter(|_| part.is_some()).map_or(0, |p| 1u32 << p);
    if state.off & bit != 0 {
        return None;
    }
    let corner = add(flag.pos, shift);
    let Some((pivot, Some(hinge))) = part.filter(|_| state.hanging & bit != 0) else { return Some((corner, flag.pole)) };
    let m = hinge_matrix(&hinge);
    let turn = |v: V3| -> V3 { std::array::from_fn(|r| m[r * 3] * v[0] + m[r * 3 + 1] * v[1] + m[r * 3 + 2] * v[2]) };
    Some((add(turn(sub(corner, pivot)), pivot), turn(flag.pole)))
}

/// The normals of one flag's vertices, out of the side its triangles (`triangles`) face.
fn cloth_normals(p: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let wide = |i: usize| p[i].map(f64::from);
    (0..VERTICES)
        .map(|o| {
            let (r, c) = (o / COLUMNS, o % COLUMNS);
            let a = if c > 0 { o - 1 } else { o };
            let b = if c < COLUMNS - 1 { o + 1 } else { o };
            let d = if r > 0 { o - COLUMNS } else { o };
            let e = if r < ROWS - 1 { o + COLUMNS } else { o };
            let n = cross(sub(wide(b), wide(a)), sub(wide(e), wide(d)));
            let size = dot(n, n).sqrt();
            if size > 1e-9 { n.map(|v| (v / size) as f32) } else { [0.0, 1.0, 0.0] }
        })
        .collect()
}

/// Vertex `i`'s texture coordinates: the whole picture once, its left edge at the pole, its first row at the top.
pub fn uv(i: usize) -> [f32; 2] {
    [(i % COLUMNS) as f32 / (COLUMNS - 1) as f32, (i / COLUMNS) as f32 / (ROWS - 1) as f32]
}

/// One flag's triangles, three of its vertices each.
pub fn triangles() -> impl Iterator<Item = usize> {
    (1..ROWS).flat_map(|r| (1..COLUMNS).map(move |c| r * COLUMNS + c)).flat_map(|i| {
        let above = i - COLUMNS;
        [above - 1, above, i - 1, above, i, i - 1]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex_sim::mtm2::euler_to_matrix;

    const CORNER: V3 = [0.0, 6.0, -10.0];
    const UP: V3 = [0.0, 1.0, 0.0];
    const END: usize = COLUMNS - 1;

    fn turned(phi: f64) -> [f64; 9] {
        let mut m = [0.0; 9];
        euler_to_matrix(0.0, phi, 0.0, &mut m);
        m
    }
    fn flag() -> FlagCloth {
        FlagCloth::new(4.0, 2.5, 1.0, 0.0)
    }
    fn at(m: &[f64; 9], z: f64) -> V3 {
        let v: V3 = std::array::from_fn(|r| m[r * 3] * CORNER[0] + m[r * 3 + 1] * CORNER[1] + m[r * 3 + 2] * CORNER[2]);
        [v[0], v[1], v[2] + z]
    }
    /// Drives a flag for `seconds` at `fps`, the truck forward (+z) at `speed` ft/s from `from`, and drapes it: its
    /// vertices in the scene's axes.
    fn drive(f: &mut FlagCloth, m: &[f64; 9], speed: f64, seconds: f64, fps: f64, from: f64) -> Vec<[f32; 3]> {
        for n in 0..=(seconds * fps).round() as usize {
            f.follow(at(m, from + speed * n as f64 / fps), if n > 0 || from != 0.0 { 1.0 / fps } else { 0.0 });
        }
        let (p, normals) = f.drape(m, CORNER, UP);
        assert!(normals.iter().all(|n| (n.iter().map(|v| v * v).sum::<f32>().sqrt() - 1.0).abs() < 1e-3));
        p
    }
    fn farthest(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
        a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_parked_flag_hangs_and_its_edge_stays_on_the_pole() {
        let p = drive(&mut flag(), &turned(0.0), 0.0, 3.0, 60.0, 0.0);
        assert!(p[END][1] < 6.0 - 3.9, "{:?}", p[END]);
        let lowest = p.iter().map(|v| v[1]).fold(f32::MAX, f32::min);
        assert!(lowest >= 6.0 - 4.0f32.hypot(2.5) - 1e-3, "{lowest}");
        assert!(farthest(&p[..1], &[[0.0, 6.0, 10.0]]) < 1e-3);
        assert!((p[(ROWS - 1) * COLUMNS][1] - 3.5).abs() < 1e-3);
    }

    #[test]
    fn at_speed_it_streams_out_behind_and_hangs_again_after_a_stop() {
        let (mut f, m) = (flag(), turned(0.0));
        let p = drive(&mut f, &m, 90.0, 3.0, 60.0, 0.0);
        assert!(-p[END][2] < -10.0 - 3.7 && p[END][1] > 5.0, "{:?}", p[END]);
        let p = drive(&mut f, &m, 0.0, 7.0, 60.0, 270.0);
        assert!(p[END][1] < 6.0 - 3.7, "{:?}", p[END]);
    }

    #[test]
    fn it_waves_alike_at_any_frame_rate() {
        let m = turned(0.0);
        let [slow, fast] = [30.0, 144.0].map(|fps| drive(&mut flag(), &m, 60.0, 2.0, fps, 0.0));
        // The two draw at the same moment, to within a step.
        assert!(farthest(&slow, &fast) < 0.08);
    }

    #[test]
    fn held_or_put_elsewhere_it_keeps_its_shape() {
        let (mut f, m) = (flag(), turned(0.0));
        let p = drive(&mut f, &m, 90.0, 3.0, 60.0, 0.0);
        for _ in 0..100 {
            f.follow(at(&m, 270.0), 0.0);
        }
        assert_eq!(f.drape(&m, CORNER, UP).0, p);
        // Across the world's seam, in one frame: nothing is flung.
        f.follow(at(&m, 270.0 - 8192.0), 1.0 / 60.0);
        assert!(farthest(&f.drape(&m, CORNER, UP).0, &p) < 1e-3);
    }

    #[test]
    fn on_an_overturned_truck_it_still_falls_down_in_the_world() {
        let m = turned(std::f64::consts::PI);
        assert!(m[4] < -0.99);
        let p = drive(&mut flag(), &m, 0.0, 3.0, 60.0, 0.0);
        // Down in the world is up in the truck's axes.
        assert!(p[END][1] > 6.0 + 3.5, "{:?}", p[END]);
    }

    #[test]
    fn a_flag_drawn_at_a_quarter_size_moves_in_the_world_at_that_size() {
        let p = drive(&mut FlagCloth::new(4.0, 2.5, 0.25, 0.0), &turned(0.0), 0.0, 3.0, 60.0, 0.0);
        assert!((p[END][0].hypot(p[END][1] - 6.0).hypot(p[END][2] - 10.0) - 4.0).abs() < 0.1);
    }

    #[test]
    fn the_triangles_cover_the_sheet_once() {
        let list: Vec<usize> = triangles().collect();
        assert_eq!(list.len(), (COLUMNS - 1) * (ROWS - 1) * 6);
        assert_eq!((list.iter().min(), list.iter().max()), (Some(&0), Some(&(VERTICES - 1))));
        assert_eq!((uv(0), uv(END), uv(VERTICES - 1)), ([0.0, 0.0], [1.0, 0.0], [1.0, 1.0]));
    }

    #[test]
    fn a_flag_hangs_with_its_part_goes_with_it_and_follows_a_bent_pole() {
        let hinge = Hinge { axis: [1.0, 0.0, 0.0], angle: -std::f64::consts::FRAC_PI_2 };
        let part = Some(([0.0, 2.0, -10.0], Some(hinge)));
        let f = FlagSpec { pos: CORNER, pole: UP, length: 4.0, height: 2.5, part: Some(0) };
        let (whole, hangs, off) = (PartsState::default(), PartsState { off: 0, hanging: 1 }, PartsState { off: 1, hanging: 0 });
        let is = |got: Option<(V3, V3)>, corner: V3, pole: V3| {
            let (c, p) = got.expect("a place");
            assert!((0..3).all(|k| (c[k] - corner[k]).abs() < 1e-6 && (p[k] - pole[k]).abs() < 1e-6), "{c:?} {p:?}");
        };
        is(flag_place(&f, part, whole, [0.0; 3]), CORNER, UP);
        is(flag_place(&f, part, whole, [0.5, -1.0, 0.25]), [0.5, 5.0, -9.75], UP);
        // Four feet over the pivot, turned a quarter back: four feet behind it.
        is(flag_place(&f, part, hangs, [0.0; 3]), [0.0, 2.0, -14.0], [0.0, 0.0, -1.0]);
        is(flag_place(&f, Some(([0.0, 2.0, -10.0], None)), hangs, [0.0; 3]), CORNER, UP);
        assert_eq!(flag_place(&f, part, off, [0.0; 3]), None);
        is(flag_place(&FlagSpec { part: None, ..f }, None, PartsState { off: 1, hanging: 1 }, [0.0; 3]), CORNER, UP);
    }
}
