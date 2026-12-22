//! Map-derived checkpoint route planning: shortest drivable path through the checkpoint gates in order,
//! using terrain height/slope/roughness and static collision boxes only (no track IDs or stored routes).

#![allow(dead_code)]

use crate::session::Session;
use openphotex_sim::mtm2::SitStraightInput;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

const DIRS: [(isize, isize, f64, f64); 8] = [
    (0, 1, 0.0, 1.0),
    (1, 1, 0.70710678118, 0.70710678118),
    (1, 0, 1.0, 0.0),
    (1, -1, 0.70710678118, -0.70710678118),
    (0, -1, 0.0, -1.0),
    (-1, -1, -0.70710678118, -0.70710678118),
    (-1, 0, -1.0, 0.0),
    (-1, 1, -0.70710678118, 0.70710678118),
];

fn dir_of_heading(h: f64) -> usize {
    let a = h.rem_euclid(std::f64::consts::TAU);
    ((a / (std::f64::consts::FRAC_PI_4)).round() as usize) % 8
}

#[derive(Clone, Debug)]
pub struct CpPlan {
    pub points: Vec<[f64; 3]>,
    /// Indices into `points` where the route crosses a checkpoint gate (in race order).
    pub gate_indices: Vec<usize>,
    pub grid_cells: usize,
    pub length_ft: f64,
}

#[derive(Clone, Debug)]
pub struct PlanOpts {
    pub cell: f64,
    pub margin: f64,
    pub max_expansions: usize,
    pub slope_limit: f64,
}

impl Default for PlanOpts {
    fn default() -> Self {
        PlanOpts { cell: 8.0, margin: 9.0, max_expansions: 2_500_000, slope_limit: 2.5 }
    }
}

fn wrap_index(i: isize, n: usize) -> usize {
    i.rem_euclid(n as isize) as usize
}

struct Grid {
    n: usize,
    cell: f64,
    wf: f64,
    h: Vec<f32>,
    blocked: Vec<bool>,
    mult: Vec<f32>,
}

impl Grid {
    fn xy(&self, idx: usize) -> (f64, f64) {
        let ix = idx % self.n;
        let iz = idx / self.n;
        ((ix as f64 + 0.5) * self.cell, (iz as f64 + 0.5) * self.cell)
    }
    fn cell_of(&self, x: f64, z: f64) -> (usize, usize) {
        let ix = ((x / self.cell).floor() as isize).rem_euclid(self.n as isize) as usize;
        let iz = ((z / self.cell).floor() as isize).rem_euclid(self.n as isize) as usize;
        (ix, iz)
    }
    fn index(&self, ix: usize, iz: usize) -> usize { iz * self.n + ix }
    fn wrap_delta(&self, d: f64) -> f64 {
        let mut w = d.rem_euclid(self.wf);
        if w > self.wf * 0.5 { w -= self.wf; }
        w
    }
}

fn build_grid(s: &Session, opts: &PlanOpts) -> Grid {
    let wf = s.world.world_ft;
    let n = (wf / opts.cell).round().max(32.0) as usize;
    let cell = wf / n as f64;
    let total = n * n;
    let mut h = vec![0.0f32; total];
    for iz in 0..n {
        for ix in 0..n {
            let x = (ix as f64 + 0.5) * cell;
            let z = (iz as f64 + 0.5) * cell;
            h[iz * n + ix] = s.world.ap_height(x, z) as f32;
        }
    }
    let mut mult = vec![1.0f32; total];
    let mut blocked = vec![false; total];
    for iz in 0..n {
        for ix in 0..n {
            let i = iz * n + ix;
            let xm = wrap_index(ix as isize - 1, n); let xp = wrap_index(ix as isize + 1, n);
            let zm = wrap_index(iz as isize - 1, n); let zp = wrap_index(iz as isize + 1, n);
            let h0 = h[i] as f64;
            let hxl = h[iz * n + xm] as f64; let hxr = h[iz * n + xp] as f64;
            let hzl = h[zm * n + ix] as f64; let hzr = h[zp * n + ix] as f64;
            let gx = (hxr - hxl) / (2.0 * cell);
            let gz = (hzr - hzl) / (2.0 * cell);
            let slope = (gx * gx + gz * gz).sqrt();
            let bump = ((hxr + hxl - 2.0 * h0).abs() + (hzr + hzl - 2.0 * h0).abs()).min(20.0);
            let over = (slope - 0.45).max(0.0);
            let m = 1.0 + 2.5 * slope * slope + 70.0 * over * over + 0.25 * bump * bump;
            mult[i] = m.min(400.0) as f32;
            if slope > opts.slope_limit && (h0 - (hxr + hxl + hzr + hzl) * 0.25).abs() > 1.0 {
                // A steep isolated cliff/step: avoid unless nothing else exists.
                mult[i] = 400.0;
            }
        }
    }
    // Static obstacles: match the computer drivers' offline collision listing (models present, not type 11),
    // plus anything immovable and not a small pushable prop. Footprints are the convex hull of the projected box
    // corners, expanded by the truck margin, so tilted and yawed boxes are handled without over-inflating depth.
    let hull_of = |b: &openphotex_sim::mtm2::SimBox| -> Vec<(f64, f64)> {
        let m = &b.matrix;
        let (hx, hy, hz) = (b.half[0], b.half[1], b.half[2]);
        let mut pts: Vec<(f64, f64)> = Vec::with_capacity(8);
        for &sx in &[-1.0f64, 1.0] {
            for &sy in &[-1.0f64, 1.0] {
                for &sz in &[-1.0f64, 1.0] {
                    let qx = sx * hx; let qy = sy * hy; let qz = sz * hz;
                    let wx = m[0] * qx + m[1] * qy + m[2] * qz;
                    let wz = m[6] * qx + m[7] * qy + m[8] * qz;
                    pts.push((wx, wz));
                }
            }
        }
        pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)));
        pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
        if pts.len() <= 2 { return pts; }
        let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
            (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
        };
        let mut lower: Vec<(f64, f64)> = Vec::new();
        for &p in &pts {
            while lower.len() >= 2 && cross(lower[lower.len() - 2], *lower.last().unwrap(), p) <= 1e-12 { lower.pop(); }
            lower.push(p);
        }
        let mut upper: Vec<(f64, f64)> = Vec::new();
        for &p in pts.iter().rev() {
            while upper.len() >= 2 && cross(upper[upper.len() - 2], *upper.last().unwrap(), p) <= 1e-12 { upper.pop(); }
            upper.push(p);
        }
        lower.pop(); upper.pop();
        lower.extend(upper);
        if lower.len() >= 3 {
            let area2: f64 = (0..lower.len()).map(|i| {
                let a = lower[i]; let b = lower[(i + 1) % lower.len()];
                a.0 * b.1 - b.0 * a.1
            }).sum();
            if area2 < 0.0 { lower.reverse(); }
        }
        lower
    };
    for (k, b) in s.level_boxes.iter().enumerate() {
        let Some(meta) = s.box_meta.get(k) else { continue };
        if meta.ghost || meta.mesh { continue; }
        if !openphotex_sim::mtm2::listed_by_computer_truck(b.box_type, meta.has_model, 0.0) { continue; }
        if b.mass > 0.0 && b.mass < 80.0 { continue; }
        let poly = hull_of(b);
        if poly.len() < 2 { continue; }
        let margin = opts.margin;
        let (mut minx, mut maxx, mut minz, mut maxz) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for &(x, z) in &poly {
            minx = minx.min(x); maxx = maxx.max(x); minz = minz.min(z); maxz = maxz.max(z);
        }
        minx -= margin; maxx += margin; minz -= margin; maxz += margin;
        let (cx, cz) = (b.pos[0], b.pos[2]);
        let ix0 = (((cx + minx) / cell).floor() as isize).rem_euclid(n as isize);
        let ix1 = (((cx + maxx) / cell).floor() as isize).rem_euclid(n as isize);
        let iz0 = (((cz + minz) / cell).floor() as isize).rem_euclid(n as isize);
        let iz1 = (((cz + maxz) / cell).floor() as isize).rem_euclid(n as isize);
        let mut xs: Vec<usize> = Vec::new();
        let mut zs: Vec<usize> = Vec::new();
        // Ranges could wrap; collect distinct columns/rows along the arc.
        let span_x = ((maxx - minx) / cell).ceil() as isize + 2;
        let span_z = ((maxz - minz) / cell).ceil() as isize + 2;
        let base_ix = ((cx + minx) / cell).floor() as isize;
        let base_iz = ((cz + minz) / cell).floor() as isize;
        let _ = (ix0, ix1, iz0, iz1);
        for d in 0..=span_x { xs.push(wrap_index(base_ix + d, n)); }
        for d in 0..=span_z { zs.push(wrap_index(base_iz + d, n)); }
        xs.sort_unstable(); xs.dedup();
        zs.sort_unstable(); zs.dedup();
        let inside = |px: f64, pz: f64| -> bool {
            if poly.len() == 2 {
                let (ax, az) = poly[0]; let (bx, bz) = poly[1];
                let (ex, ez) = (bx - ax, bz - az);
                let l2 = ex * ex + ez * ez;
                if l2 < 1e-9 { return (px - ax).hypot(pz - az) <= margin; }
                let t = (((px - ax) * ex + (pz - az) * ez) / l2).clamp(0.0, 1.0);
                return (px - (ax + ex * t)).hypot(pz - (az + ez * t)) <= margin;
            }
            let mut inside = true;
            for i in 0..poly.len() {
                let a = poly[i]; let c = poly[(i + 1) % poly.len()];
                let (ex, ez) = (c.0 - a.0, c.1 - a.1);
                // Outward normal for CCW polygon: (ez, -ex).
                let d = ((px - a.0) * ez - (pz - a.1) * ex) / (ex * ex + ez * ez).sqrt().max(1e-9);
                if d > margin { inside = false; break; }
            }
            inside
        };
        for &iz in &zs {
            for &ix in &xs {
                let (px, pz) = ((ix as f64 + 0.5) * cell, (iz as f64 + 0.5) * cell);
                let dx = wrap_delta_between(px - cx, wf);
                let dz = wrap_delta_between(pz - cz, wf);
                if dx < minx || dx > maxx || dz < minz || dz > maxz { continue; }
                if inside(dx, dz) { blocked[iz * n + ix] = true; }
            }
        }
    }
    let _ = &mut blocked;
    Grid { n, cell, wf, h, blocked, mult }
}

fn wrap_delta_between(d: f64, wf: f64) -> f64 {
    let mut w = d.rem_euclid(wf);
    if w > wf * 0.5 { w -= wf; }
    w
}

impl Grid {
    fn free(&self, i: usize) -> bool { !self.blocked[i] }
    fn terrain_factor(&self, i: usize) -> f64 { self.mult[i] as f64 }
}

fn nearest_free(g: &Grid, x: f64, z: f64, radius_cells: isize) -> Option<usize> {
    let (ix, iz) = g.cell_of(x, z);
    let i0 = g.index(ix, iz);
    if g.free(i0) { return Some(i0); }
    let mut best: Option<(f64, usize)> = None;
    for dz in -radius_cells..=radius_cells {
        for dx in -radius_cells..=radius_cells {
            let ix = wrap_index(ix as isize + dx, g.n);
            let iz = wrap_index(iz as isize + dz, g.n);
            let i = g.index(ix, iz);
            if g.free(i) {
                let (px, pz) = g.xy(i);
                let d = g.wrap_delta(px - x).powi(2) + g.wrap_delta(pz - z).powi(2);
                if best.map_or(true, |b| d < b.0) { best = Some((d, i)); }
            }
        }
    }
    best.map(|b| b.1)
}

fn gate_course_dirs(s: &Session, gates: &[[f64; 2]]) -> Vec<(f64, f64)> {
    use openphotex_sim::mtm2::CourseSegment;
    let mut samples: Vec<(f64, f64, f64, f64)> = Vec::new();
    for seg in &s.world.course {
        match seg {
            CourseSegment::Straight(st) => {
                let (x0, z0, x1, z1) = (st.start[0], st.start[2], st.end[0], st.end[2]);
                let (tx, tz) = (x1 - x0, z1 - z0);
                let l = (tx * tx + tz * tz).sqrt();
                if l < 1e-6 { continue; }
                let n = ((l / 8.0).ceil() as usize).max(1);
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    samples.push((x0 + tx * t, z0 + tz * t, tx / l, tz / l));
                }
            }
            CourseSegment::Arc(a) => {
                let span = crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle);
                if span.abs() < 1e-6 { continue; }
                let arc_len = a.radius * span.abs();
                let n = ((arc_len / 8.0).ceil() as usize).max(2);
                let sign = span.signum();
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let ang = a.entry_angle + span * t;
                    let x = a.centre[0] + a.radius * ang.sin();
                    let z = a.centre[2] + a.radius * ang.cos();
                    let tx = ang.cos() * sign;
                    let tz = -ang.sin() * sign;
                    samples.push((x, z, tx, tz));
                }
            }
        }
    }
    let race = s.race.as_ref();
    gates.iter().enumerate().map(|(gi, g)| {
        let psi = race.and_then(|r| r.checkpoints.get(gi)).map(|c| c.psi).unwrap_or(0.0);
        // The gate's width is along local x, its normal along local z: normal = (sin psi, cos psi).
        let (mut nx, mut nz) = (psi.sin(), psi.cos());
        // Choose the sign along the normal that agrees with the original course direction at the gate.
        let mut best = (f64::INFINITY, 0.0f64, 1.0f64);
        for sm in &samples {
            let dx = s.world.wrap_delta(sm.0 - g[0]);
            let dz = s.world.wrap_delta(sm.1 - g[1]);
            let d = dx * dx + dz * dz;
            if d < best.0 { best = (d, sm.2, sm.3); }
        }
        if best.0.is_finite() && (best.1 * nx + best.2 * nz) < 0.0 {
            nx = -nx; nz = -nz;
        }
        (nx, nz)
    }).collect()
}

/// Heading-aware A*: 8 headings x grid cells. Moves one cell per step in one of 8 directions; heading may change
/// by at most 45 degrees per step, with a turn penalty so routes bend smoothly rather than pivoting.
fn astar_heading(
    g: &Grid, start_cell: usize, start_dir: usize,
    goal_cell: usize, allowed_goal_dirs: &[usize], max_exp: usize,
) -> Option<Vec<(usize, usize)>> {
    let n = g.n;
    let total = n * n * 8;
    let mut gscore = vec![f32::INFINITY; total];
    let mut parent = vec![u32::MAX; total];
    let mut closed = vec![false; total];
    let (gxx, gzz) = g.xy(goal_cell);
    let heur = |cell: usize| -> f64 {
        let (x, z) = g.xy(cell);
        let dx = g.wrap_delta(x - gxx); let dz = g.wrap_delta(z - gzz);
        (dx * dx + dz * dz).sqrt()
    };
    let sstate = start_cell * 8 + start_dir;
    let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
    let key = |f: f64| (f * 64.0) as u64;
    gscore[sstate] = 0.0;
    open.push(Reverse((key(heur(start_cell)), sstate as u32)));
    let is_goal = |state: usize| -> bool {
        state / 8 == goal_cell && allowed_goal_dirs.contains(&(state % 8))
    };
    let mut found: Option<usize> = None;
    let mut expansions = 0usize;
    const TURN_PEN: f64 = 0.22;
    while let Some(Reverse((_, su))) = open.pop() {
        let state = su as usize;
        if closed[state] { continue; }
        closed[state] = true;
        if is_goal(state) { found = Some(state); break; }
        expansions += 1;
        if expansions > max_exp { return None; }
        let cell = state / 8;
        let dir = state % 8;
        let (ix, iz) = (cell % n, cell / n);
        let gu = gscore[state] as f64;
        for turn in [-1isize, 0, 1] {
            let nd = ((dir as isize + turn).rem_euclid(8)) as usize;
            let (sx, sz, ux, uz) = DIRS[nd];
            let vx = wrap_index(ix as isize + sx, n);
            let vz = wrap_index(iz as isize + sz, n);
            let vcell = g.index(vx, vz);
            if !g.free(vcell) { continue; }
            if sx != 0 && sz != 0 {
                // No corner cutting: both cardinal neighbours must be free.
                let c1 = g.index(wrap_index(ix as isize + sx, n), iz);
                let c2 = g.index(ix, wrap_index(iz as isize + sz, n));
                if !g.free(c1) || !g.free(c2) { continue; }
            }
            let (px, pz) = g.xy(vcell);
            let (cpx, cpz) = g.xy(cell);
            let metaphase = (g.wrap_delta(px - cpx)).hypot(g.wrap_delta(pz - cpz));
            let _ = (ux, uz, metaphase);
            let step_len = if sx == 0 || sz == 0 { g.cell } else { g.cell * 1.41421356237 };
            let after = g.index(vx, vz);
            let turn_cost = if turn == 0 { 0.0 } else { TURN_PEN * g.cell };
            let edge = step_len * g.terrain_factor(after) + turn_cost;
            let ng = gu + edge;
            let vstate = vcell * 8 + nd;
            if ng < gscore[vstate] as f64 {
                gscore[vstate] = ng as f32;
                parent[vstate] = state as u32;
                open.push(Reverse((key(ng + heur(vcell) * 1.02), vstate as u32)));
            }
        }
    }
    let goal_state = found?;
    let mut path = Vec::new();
    let mut cur = goal_state as u32;
    while cur != u32::MAX {
        let st = cur as usize;
        path.push((st / 8, st % 8));
        if st == sstate { break; }
        cur = parent[st];
    }
    path.reverse();
    if path.first().map(|p| p.0 * 8 + p.1) != Some(sstate) { return None; }
    Some(path)
}

fn allowed_dirs_for(dx: f64, dz: f64) -> Vec<usize> {
    let l = (dx * dx + dz * dz).sqrt().max(1e-9);
    let (ux, uz) = (dx / l, dz / l);
    let mut scored: Vec<(usize, f64)> = (0..8).map(|d| {
        let (_, _, vx, vz) = DIRS[d];
        (d, vx * ux + vz * uz)
    }).collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().filter(|s| s.1 >= 0.5).map(|s| s.0).collect()
}

fn astar2(g: &Grid, sx: f64, sz: f64, gx: f64, gz: f64, max_exp: usize) -> Option<Vec<usize>> {
    let start = nearest_free(g, sx, sz, 10)?;
    let goal = nearest_free(g, gx, gz, 10)?;
    let n = g.n;
    let total = n * n;
    let mut gscore = vec![f32::INFINITY; total];
    let mut parent = vec![u32::MAX; total];
    let mut closed = vec![false; total];
    let (gxx, gzz) = g.xy(goal);
    let heur = |i: usize| -> f64 {
        let (x, z) = g.xy(i);
        let dx = g.wrap_delta(x - gxx); let dz = g.wrap_delta(z - gzz);
        (dx * dx + dz * dz).sqrt()
    };
    let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
    let key = |f: f64| (f * 64.0) as u64;
    gscore[start] = 0.0;
    open.push(Reverse((key(heur(start)), start as u32)));
    let dirs: [(isize, isize, f64); 8] = [
        (1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0),
        (1, 1, 1.41421356237), (1, -1, 1.41421356237), (-1, 1, 1.41421356237), (-1, -1, 1.41421356237),
    ];
    let mut expansions = 0usize;
    while let Some(Reverse((_, ui))) = open.pop() {
        let u = ui as usize;
        if closed[u] { continue; }
        closed[u] = true;
        if u == goal { break; }
        expansions += 1;
        if expansions > max_exp { return None; }
        let (uix, uiz) = (u % n, u / n);
        let gu = gscore[u] as f64;
        for &(dx, dz, dl) in &dirs {
            let vix = wrap_index(uix as isize + dx, n);
            let viz = wrap_index(uiz as isize + dz, n);
            let v = g.index(vix, viz);
            if closed[v] || !g.free(v) { continue; }
            if dx != 0 && dz != 0 {
                let n1 = g.index(wrap_index(uix as isize + dx, n), uiz);
                let n2 = g.index(uix, wrap_index(uiz as isize + dz, n));
                if !g.free(n1) || !g.free(n2) { continue; }
            }
            let step = g.cell * dl;
            let dh = ((g.h[v] - g.h[u]) as f64 / step).abs();
            let f = 0.5 + 0.5 * g.terrain_factor(v);
            let edge = step * f * (1.0 + 3.0 * dh * dh);
            let ng = gu + edge;
            if ng < gscore[v] as f64 {
                gscore[v] = ng as f32;
                parent[v] = u as u32;
                open.push(Reverse((key(ng + heur(v) * 1.02), v as u32)));
            }
        }
    }
    if gscore[goal].is_infinite() { return None; }
    let mut path = Vec::new();
    let mut cur = goal as u32;
    while cur != u32::MAX {
        path.push(cur as usize);
        if cur as usize == start { break; }
        cur = parent[cur as usize];
    }
    path.reverse();
    if path.first() != Some(&start) { return None; }
    Some(path)
}

fn visible(g: &Grid, ax: f64, az: f64, bx: f64, bz: f64) -> bool {
    let dx = g.wrap_delta(bx - ax);
    let dz = g.wrap_delta(bz - az);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1e-6 { return true; }
    let steps = (len / 3.0).ceil() as usize;
    let mut prev_h: Option<f64> = None;
    for k in 1..steps {
        let t = k as f64 / steps as f64;
        let x = ax + dx * t;
        let z = az + dz * t;
        let (ix, iz) = g.cell_of(x, z);
        let i = g.index(ix, iz);
        if !g.free(i) { return false; }
        let m = g.terrain_factor(i);
        if m > 60.0 { return false; }
        let h = g.h[i] as f64;
        if let Some(ph) = prev_h {
            let seg = len / steps as f64;
            if ((h - ph) / seg).abs() > 0.8 { return false; }
        }
        prev_h = Some(h);
    }
    true
}

fn simplify_leg(g: &Grid, pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    if pts.len() <= 2 { return pts.to_vec(); }
    let mut out = vec![pts[0]];
    let mut i = 0usize;
    while i + 1 < pts.len() {
        let mut j = pts.len() - 1;
        while j > i + 1 && !visible(g, pts[i][0], pts[i][1], pts[j][0], pts[j][1]) {
            j -= 1;
        }
        out.push(pts[j]);
        i = j;
    }
    out
}

pub fn plan_checkpoint_route(s: &Session) -> Option<CpPlan> {
    let mut o = PlanOpts::default();
    if let Ok(v) = std::env::var("CP_CELL") { if let Ok(c) = v.parse::<f64>() { if c > 0.5 { o.cell = c; } } }
    if let Ok(v) = std::env::var("CP_MARGIN") { if let Ok(c) = v.parse::<f64>() { o.margin = c; } }
    plan_checkpoint_route_opts(s, &o)
}

pub fn plan_checkpoint_route_opts(s: &Session, opts: &PlanOpts) -> Option<CpPlan> {
    let race = s.race.as_ref()?;
    if race.checkpoints.is_empty() { return None; }
    let gr = build_grid(s, opts);
    if std::env::var_os("CP_DEBUG").is_some() {
        let nb = gr.blocked.iter().filter(|&&b| b).count();
        eprintln!("CPDBG grid n={} blocked={} truck_radius={:.2}", gr.n, nb, s.trucks[0].radius);
    }
    let wf = gr.wf;
    let start_t = s.trucks.first()?;
    let start = [start_t.state.pos[0], start_t.state.pos[2]];
    let gates: Vec<[f64; 2]> = race.checkpoints.iter().map(|cp| [cp.gate.pos[0], cp.gate.pos[2]]).collect();
    let gate_dirs = gate_course_dirs(s, &gates);
    let runway = std::env::var("CP_RUNWAY").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(45.0);
    let y_of = |x: f64, z: f64| s.world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
    let mut route_pts: Vec<[f64; 3]> = Vec::new();
    let mut gate_indices: Vec<usize> = Vec::new();
    route_pts.push([start[0], y_of(start[0], start[1]), start[1]]);
    let mut total_len = 0.0f64;
    let mut cur = start;
    let push_pt = |route_pts: &mut Vec<[f64; 3]>, total_len: &mut f64, p: [f64; 2], y: f64| {
        if let Some(prev) = route_pts.last() {
            let dx = gr.wrap_delta(p[0] - prev[0]);
            let dz = gr.wrap_delta(p[1] - prev[2]);
            let d = (dx * dx + dz * dz).sqrt();
            if d < 1e-6 { return; }
            *total_len += d;
        }
        route_pts.push([p[0], y, p[1]]);
    };
    let append_path = |route_pts: &mut Vec<[f64; 3]>, total_len: &mut f64, cells: &[usize], exact_end: [f64; 2], y_of: &dyn Fn(f64, f64) -> f64| {
        let mut pts2: Vec<[f64; 2]> = Vec::with_capacity(cells.len() + 2);
        if let Some(last) = route_pts.last() { pts2.push([last[0], last[2]]); }
        for &i in cells {
            let (x, z) = gr.xy(i);
            if let Some(l) = pts2.last() {
                let dd = gr.wrap_delta(x - l[0]).powi(2) + gr.wrap_delta(z - l[1]).powi(2);
                if dd < 1.0 { continue; }
            }
            pts2.push([x, z]);
        }
        if let Some(l) = pts2.last() {
            let dd = gr.wrap_delta(exact_end[0] - l[0]).powi(2) + gr.wrap_delta(exact_end[1] - l[1]).powi(2);
            if dd > 1e-6 { pts2.push(exact_end); }
        }
        let simp = simplify_leg(&gr, &pts2);
        for (k, &p) in simp.iter().enumerate() {
            if k == 0 && route_pts.last().is_some_and(|l| gr.wrap_delta(p[0] - l[0]).powi(2) + gr.wrap_delta(p[1] - l[2]).powi(2) < 1e-6) { continue; }
            let y = y_of(p[0], p[1]);
            if let Some(prev) = route_pts.last() {
                let dx = gr.wrap_delta(p[0] - prev[0]);
                let dz = gr.wrap_delta(p[1] - prev[2]);
                let d = (dx * dx + dz * dz).sqrt();
                if d < 1e-6 { continue; }
                *total_len += d;
            }
            route_pts.push([p[0], y, p[1]]);
        }
    };
    for (gi, &gate) in gates.iter().enumerate() {
        let d = gate_dirs[gi];
        let c = gate;
        let a = [c[0] - d.0 * runway, c[1] - d.1 * runway];
        let b = [c[0] + d.0 * runway, c[1] + d.1 * runway];
        let cells = astar2(&gr, cur[0], cur[1], a[0], a[1], opts.max_expansions)?;
        append_path(&mut route_pts, &mut total_len, &cells, a, &y_of);
        push_pt(&mut route_pts, &mut total_len, a, y_of(a[0], a[1]));
        push_pt(&mut route_pts, &mut total_len, c, y_of(c[0], c[1]));
        gate_indices.push(route_pts.len() - 1);
        push_pt(&mut route_pts, &mut total_len, b, y_of(b[0], b[1]));
        cur = b;
    }
    let start2 = [start[0], start[1]];
    if let Some(cells) = astar2(&gr, cur[0], cur[1], start2[0], start2[1], opts.max_expansions) {
        append_path(&mut route_pts, &mut total_len, &cells, start2, &y_of);
    }
    let f = route_pts[0];
    if route_pts.last().map_or(true, |p| gr.wrap_delta(f[0] - p[0]).powi(2) + gr.wrap_delta(f[2] - p[2]).powi(2) > 1.0) {
        if let Some(prev) = route_pts.last() {
            let dx = gr.wrap_delta(f[0] - prev[0]);
            let dz = gr.wrap_delta(f[2] - prev[2]);
            total_len += (dx * dx + dz * dz).sqrt();
        }
        route_pts.push(f);
    }
    Some(CpPlan { points: route_pts, gate_indices, grid_cells: gr.n * gr.n, length_ft: total_len })
}

/// A closed route resampled uniformly and lightly smoothed for a pure-pursuit follower and speed planner.
#[derive(Clone, Debug)]
pub struct DenseRoute {
    pub pts: Vec<[f64; 3]>,
    pub heading: Vec<f64>,
    pub curv: Vec<f64>,
    pub gate_s: Vec<f64>,
    pub ds: f64,
    pub len: f64,
}

pub fn densify_route(plan: &CpPlan, ds: f64) -> DenseRoute {
    let pts = &plan.points;
    if pts.len() < 3 { return DenseRoute { pts: Vec::new(), heading: Vec::new(), curv: Vec::new(), gate_s: Vec::new(), ds, len: 0.0 }; }
    // Closed polyline: ensure last point returns to first.
    let mut poly: Vec<[f64; 2]> = pts.iter().map(|p| [p[0], p[2]]).collect();
    let first = poly[0];
    if let Some(last) = poly.last() {
        if (last[0] - first[0]).hypot(last[1] - first[1]) > 1e-3 { poly.push(first); }
    }
    let m = poly.len() - 1;
    let mut seg_len = vec![0.0f64; m];
    let mut cum = vec![0.0f64; m + 1];
    for i in 0..m {
        let dx = poly[i + 1][0] - poly[i][0];
        let dz = poly[i + 1][1] - poly[i][1];
        seg_len[i] = (dx * dx + dz * dz).sqrt();
        cum[i + 1] = cum[i] + seg_len[i];
    }
    let total = cum[m];
    if total < 1.0 { return DenseRoute { pts: Vec::new(), heading: Vec::new(), curv: Vec::new(), gate_s: Vec::new(), ds, len: 0.0 }; }
    let n = ((total / ds).round() as usize).max(8);
    let step = total / n as f64;
    let mut rpts = vec![[0.0f64; 2]; n];
    let mut seg = 0usize;
    for k in 0..n {
        let s = k as f64 * step;
        while seg + 1 < m && cum[seg + 1] < s { seg += 1; }
        let u = if seg_len[seg] > 1e-9 { ((s - cum[seg]) / seg_len[seg]).clamp(0.0, 1.0) } else { 0.0 };
        rpts[k] = [poly[seg][0] + (poly[seg + 1][0] - poly[seg][0]) * u,
                   poly[seg][1] + (poly[seg + 1][1] - poly[seg][1]) * u];
    }
    // Arc position of each gate in the original polyline.
    let mut gate_s = Vec::new();
    for &gi in &plan.gate_indices {
        let gi = gi.min(m);
        gate_s.push(cum[gi]);
    }
    let wrap_d = |d: f64| -> f64 { let t = total; let mut w = d.rem_euclid(t); if w > t * 0.5 { w -= t; } w };
    let near_gate = |k: usize| -> bool {
        let s = k as f64 * step;
        gate_s.iter().any(|&g| wrap_d(s - g).abs() < 14.0)
    };
    // Laplacian smoothing on x/z, pinned around gates so crossings stay centred and straight.
    let mut sm = rpts.clone();
    for _ in 0..50 {
        let mut next = sm.clone();
        for k in 0..n {
            if near_gate(k) { continue; }
            let a = sm[(k + n - 1) % n]; let b = sm[k]; let c = sm[(k + 1) % n];
            next[k] = [0.5 * b[0] + 0.25 * (a[0] + c[0]), 0.5 * b[1] + 0.25 * (a[1] + c[1])];
        }
        sm = next;
    }
    // Headings from central differences; curvature from heading change over a wider stencil.
    let mut heading = vec![0.0f64; n];
    for k in 0..n {
        let a = sm[(k + n - 1) % n]; let b = sm[(k + 1) % n];
        heading[k] = crate::cpu_pace::wrap_pi((b[0] - a[0]).atan2(b[1] - a[1]));
    }
    let mut curv = vec![0.0f64; n];
    for k in 0..n {
        let a = heading[(k + n - 2) % n];
        let b = heading[(k + 2) % n];
        let dth = crate::cpu_pace::wrap_pi(b - a);
        let span = 4.0 * step;
        curv[k] = if span > 1e-6 { dth / span } else { 0.0 };
    }
    let mut pts3 = Vec::with_capacity(n);
    for k in 0..n {
        let x = sm[k][0]; let z = sm[k][1];
        // Filled with terrain height by the caller when needed.
        pts3.push([x, 0.0, z]);
    }
    DenseRoute { pts: pts3, heading, curv, gate_s, ds: step, len: total }
}

/// Turn a smooth-ish waypoint loop into the SIT straights the course builder uses; each corner gets a fillet
/// whose tangent stays within the adjacent legs.
pub fn waypoints_to_straights(pts: &[[f64; 3]], radius: f64, width: f64) -> Vec<SitStraightInput> {
    let n = pts.len();
    if n < 3 { return Vec::new(); }
    // Closed loop: first and last points coincide.
    let m = if (pts[0][0] - pts[n - 1][0]).hypot(pts[0][2] - pts[n - 1][2]) < 1e-3 { n - 1 } else { n };
    if m < 3 { return Vec::new(); }
    let legs: Vec<(f64, f64, f64)> = (0..m).map(|i| {
        let j = (i + 1) % m;
        let dx = pts[j][0] - pts[i][0];
        let dz = pts[j][2] - pts[i][2];
        let len = (dx * dx + dz * dz).sqrt();
        if len > 1e-6 { (dx / len, dz / len, len) } else { (0.0, 0.0, 0.0) }
    }).collect();
    let mut t = vec![0.0f64; m];
    for i in 0..m {
        let li = (i + m - 1) % m;
        let ri = i;
        let (l1, l2) = (legs[li].2, legs[ri].2);
        if l1 < 1e-6 || l2 < 1e-6 { continue; }
        let (ux, uz) = (legs[li].0, legs[li].1);
        let (vx, vz) = (legs[ri].0, legs[ri].1);
        let cross = (ux * vz - uz * vx).abs();
        let dot = (ux * vx + uz * vz).clamp(-1.0, 1.0);
        let turn = cross.atan2(dot).abs();
        if turn < 0.02 { continue; }
        let max_t = 0.42 * l1.min(l2);
        let want = radius * (turn * 0.5).tan();
        t[i] = want.min(max_t);
    }
    let mut out = Vec::with_capacity(m);
    for i in 0..m {
        let j = (i + 1) % m;
        let (ux, uz, len) = legs[i];
        if len < 1e-6 { continue; }
        let ts = t[i].min(0.42 * len);
        let te = t[j].min(0.42 * len);
        let a = [pts[i][0] + ux * ts, pts[i][1], pts[i][2] + uz * ts];
        let b = [pts[j][0] - ux * te, pts[j][1], pts[j][2] - uz * te];
        let l = (b[0] - a[0]).hypot(b[2] - a[2]);
        if l < 1.0 {
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
            out.push(SitStraightInput {
                start_ft: [mid[0] - ux * 0.5, mid[1], mid[2] - uz * 0.5],
                end_ft: [mid[0] + ux * 0.5, mid[1], mid[2] + uz * 0.5],
                ctype: 1, cspeed_type: 0, cdec_point: 30.0, cspeed: 0.0, speed_limit: 0.0, track_width_ft: width,
            });
        } else {
            out.push(SitStraightInput {
                start_ft: a, end_ft: b,
                ctype: 1, cspeed_type: 0, cdec_point: 30.0, cspeed: 0.0, speed_limit: 0.0, track_width_ft: width,
            });
        }
    }
    out
}
