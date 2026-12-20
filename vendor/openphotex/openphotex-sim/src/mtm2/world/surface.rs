//! Port of `src/sim/mtm2/world/surface.ts`: what the ground is made of at a point (MTM2_PHYSICS.md §2.3).
//!
//! - Every texture has a type value, `type * 100 + depth`, from the level's `.TTY`: entries are matched to `.TEX`
//!   names, a later entry overriding an earlier one; a texture with no entry gets 0 (Default), and an empty `.TTY`
//!   makes every texture 200 (Dirt).
//! - On the terrain, the cell's `.CLR` word (bits 0-11) picks the texture. Ground at or below the water level reads
//!   1300 (deep water), or 800 (ice) in Snow.
//! - Ground at exactly 0 (raised to the water level in Snow) is neither: `0x502210` sets it apart (it returns 3, not
//!   0, for "open terrain"), and `0x503060` then skips both the texture and the water test and reads the type table at
//!   an index it never set, which reads 0. Ground at 0 is Default (0) whatever its texture, with water over it or
//!   not: full grip, no sinking, no water drag. Monster Truck Madness 1 has no such rules (`deep_water` false): water
//!   is what the texture says.
//! - In a cell with a ground box (`.RA0` and `.RA1` differ) whose bottom is below the point, the box's top texture
//!   (`.CL0` face 4) is used, with no water rule (`0x502210`; a box overhead is not the point's).

use crate::mtm2::constants::{
    is_water_type, weather_grip, AIR_DENSITY, CUT_FACTORS, DEEP_WATER_TYPE, FROZEN_WATER_TYPE, SURFACE_MU,
    TIRE_GRIP_K, WATER_DRAG_DENSITY,
};
use crate::mtm2::math::to_int32;
use crate::mtm2::world::terrain::{terrain_height_at, terrain_lake_at, Mtm2Terrain};
use crate::mtm2::RangeError;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Mtm2SurfaceMap {
    /// N, cells a side: 256, or 512 in a track format version 6 world.
    pub cells: usize,
    /// The level `.CLR`: one texture word per terrain cell, row-major, rows along z.
    pub clr: Vec<u16>,
    /// The type value (`type * 100 + depth`) of each texture index.
    pub texture_values: Vec<i32>,
}

/// A parsed `.TTY` entry, as the surface table reads it.
#[derive(Debug, Clone)]
pub struct TtyValue {
    pub name: String,
    pub value: i32,
}

/// Type values per texture index, from the `.TEX` names and the parsed `.TTY` entries.
pub fn texture_type_values(texture_names: &[impl AsRef<str>], tty: &[TtyValue]) -> Vec<i32> {
    let mut out = vec![0; texture_names.len()];
    if tty.is_empty() {
        out.fill(200);
        return out;
    }
    let mut index: HashMap<String, usize> = HashMap::new();
    for (i, name) in texture_names.iter().enumerate() {
        index.entry(name.as_ref().to_uppercase()).or_insert(i);
    }
    for entry in tty {
        if let Some(&i) = index.get(&entry.name.to_uppercase()) {
            out[i] = entry.value;
        }
    }
    out
}

pub fn create_surface_map(clr: Vec<u16>, texture_values: Vec<i32>, cells: usize) -> Result<Mtm2SurfaceMap, RangeError> {
    if clr.len() != cells * cells {
        return Err(RangeError(format!("surface map needs {} cells, got {}", cells * cells, clr.len())));
    }
    Ok(Mtm2SurfaceMap { cells, clr, texture_values })
}

/// The type value of a texture word (unknown textures read 0).
pub fn texture_word_value(map: &Mtm2SurfaceMap, word: u16) -> i32 {
    map.texture_values.get((word & 0x0fff) as usize).copied().unwrap_or(0)
}

/// The level's ground boxes as the surface lookup reads them (MTM2_PHYSICS.md 2.3 and 2.5, MONSTER.EXE `0x502210`):
/// each cell's box bottom and top in 1/64 ft (the game's `.RA0`/`.RA1` in memory), and its top face's texture word
/// (`.CL0` face 4, texture index in bits 0-11). A cell has a box where its heights differ.
#[derive(Debug, Clone, PartialEq)]
pub struct GroundBoxTops {
    pub cells: usize,
    pub bottom: Vec<i32>,
    pub top: Vec<i32>,
    pub words: Vec<u16>,
}

impl GroundBoxTops {
    /// From the level's height grids (`ra0`, `ra1`: 8-bit bytes or version 6 16-bit values, each `step_ft` feet over
    /// `base_ft`) and its `.CL0`, wide (12 bytes a cell: six 2-byte words) or narrow (6 bytes a cell: one texture index
    /// a face); without it the boxes take texture 0. None without a box.
    pub fn new(ra0: &[u16], ra1: &[u16], cl0: Option<&[u8]>, cells: usize, base_ft: f64, step_ft: f64) -> Option<Self> {
        let n = cells * cells;
        if ra0.len() < n || ra1.len() < n || !ra0.iter().zip(ra1).take(n).any(|(a, b)| a != b) {
            return None;
        }
        let wide = cl0.is_some_and(|c| c.len() >= n * 12);
        let narrow = !wide && cl0.is_some_and(|c| c.len() == n * 6);
        let at = |v: u16| ((base_ft + v as f64 * step_ft) * 64.0).round() as i32;
        let words = (0..n)
            .map(|i| match cl0 {
                Some(c) if wide => c[i * 12 + 8] as u16 | (c[i * 12 + 9] as u16) << 8,
                Some(c) if narrow => c[i * 6 + 4] as u16,
                _ => 0,
            })
            .collect();
        Some(GroundBoxTops { cells, bottom: ra0[..n].iter().map(|&v| at(v)).collect(), top: ra1[..n].iter().map(|&v| at(v)).collect(), words })
    }

    /// `0x502210`'s ground box at the point (x, y, z): the cell under it (on a cell's exact west or south edge, the
    /// neighbour across it where that one's top is higher), when it has a box whose bottom is below the point. The
    /// box's top texture word, or None. A box over the point (a bridge over water) is not the point's.
    pub fn word_at(&self, x: f64, y: f64, z: f64) -> Option<u16> {
        let m = self.cells as i32 - 1;
        let (fx, fz) = (to_int32(x * 256.0), to_int32(z * 256.0));
        let (mut col, mut row) = ((fx >> 13) & m, (fz >> 13) & m);
        let top = |c: i32, r: i32| self.top[(r * self.cells as i32 + c) as usize];
        if col << 13 == fx && top((col - 1) & m, row) > top(col, row) {
            col = (col - 1) & m;
        }
        if row << 13 == fz && top(col, (row - 1) & m) > top(col, row) {
            row = (row - 1) & m;
        }
        let i = (row * self.cells as i32 + col) as usize;
        let fy = to_int32(y * 256.0);
        (self.bottom[i] < fy / 4 && self.bottom[i] != self.top[i]).then_some(self.words[i])
    }
}

/// The terrain's type value at (x, z): the top texture of a ground box the point (at `ground_boxes`' height) stands in
/// or on (`GroundBoxTops::word_at`), the cell's texture, or water below the level. `water_level_ft` None is treated as
/// the game's level 0.
pub fn terrain_surface_value(
    terrain: &Mtm2Terrain, map: &Mtm2SurfaceMap, x: f64, z: f64, water_level_ft: Option<f64>, snow: bool,
    deep_water: bool, point_y: Option<f64>, ground_boxes: Option<(&GroundBoxTops, f64)>,
) -> i32 {
    if let Some(word) = ground_boxes.and_then(|(b, y)| b.word_at(x, y, z)) {
        return texture_word_value(map, word);
    }
    let n = map.cells;
    let m = (n - 1) as i32;
    let col = ((to_int32(x * 256.0) >> 13) & m) as usize;
    let row = ((to_int32(z * 256.0) >> 13) & m) as usize;
    let cell = row * n + col;
    if deep_water {
        let height = terrain_height_at(terrain, x, z);
        // A Community Patch 4 lake tile is deep water below the lake's surface (FUN_140203ed0, CP4_EXE_ANALYSIS.md 2).
        // CP4's own physics tests the queried point (`point_y`, the tire's bottom, 10.3); otherwise the ground.
        let lake = terrain_lake_at(terrain, x, z);
        let probe_y = point_y.unwrap_or(height);
        if lake != 0 {
            let level = terrain.lakes.as_ref().and_then(|l| l.level_ft.get(lake)).map(|&v| v as f64);
            // `probeY < undefined` is false in the TS.
            if let Some(level) = level {
                if probe_y < level {
                    return (if snow { FROZEN_WATER_TYPE } else { DEEP_WATER_TYPE }) * 100;
                }
            }
        }
        let level = water_level_ft.unwrap_or(0.0);
        // In the game's units (1/256 ft, floored): ground at 0 is Default, before the water test.
        if ((if snow && height < level { level } else { height }) * 256.0).floor() == 0.0 {
            return 0;
        }
        if height <= level {
            return (if snow { FROZEN_WATER_TYPE } else { DEEP_WATER_TYPE }) * 100;
        }
    }
    texture_word_value(map, map.clr[cell])
}

pub fn surface_type(value: i32) -> i32 {
    (value as f64 / 100.0).floor() as i32
}

/// How far a wheel sinks, in feet: the depth is in inches.
pub fn surface_sink_ft(value: i32) -> f64 {
    (value % 100) as f64 / 12.0
}

/// Base friction coefficient of a ground type.
pub fn surface_mu(t: i32) -> f64 {
    if t < 0 { 1.0 } else { SURFACE_MU.get(t as usize).copied().unwrap_or(1.0) }
}

/// Fluid density used for drag over a ground type, slug/ft³ (`water_density`: WATER_DRAG_DENSITY when None).
pub fn surface_drag_density(t: i32, water_density: Option<f64>) -> f64 {
    if is_water_type(t) { water_density.unwrap_or(WATER_DRAG_DENSITY) } else { AIR_DENSITY }
}

/// Tire-cut factor: cut 0 shallow, 1 medium, 2 deep.
pub fn cut_factor(t: i32, cut: i32) -> f64 {
    if t < 0 || cut < 0 {
        return 1.0;
    }
    CUT_FACTORS.get(t as usize).and_then(|r| r.get(cut as usize)).copied().unwrap_or(1.0)
}

/// A tire's friction coefficient, μ_tire = cutFactor · K · μ · weather (§5.1). `k`: TIRE_GRIP_K when None.
pub fn tire_mu(t: i32, cut: i32, weather: i32, k: Option<f64>) -> f64 {
    cut_factor(t, cut) * k.unwrap_or(TIRE_GRIP_K) * surface_mu(t) * weather_grip(weather)
}
