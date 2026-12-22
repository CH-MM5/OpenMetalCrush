//! Ports `src/truck/tr2.ts`: the destructible parts of an MTM2.2 truck (TRUCK\\<name>.TR2), the part blocks' keys, the
//! defaults that come from a part's model, and which manifests an archive offers.
//!
//! The format is the open specification "Destructible trucks: the .TR2 truck manifest (MTM2.2)" (openmtm2.github.io,
//! proposals/destructible-trucks-tr2.md); section numbers below are its own. When a part hangs or comes off is each
//! engine's rule (6.5) and is not here. See docs/TRUCKS.md.

use super::common::{js_parse_float, js_parse_int, or_zero, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// A truck may name up to 16 parts; a reader ignores the rest (6.2). `MTM_MAX_PARTS`.
pub const MTM_MAX_PARTS: usize = 16;

/// The dent radius of zones 1 to 12, ft: what "reaches" a part without `partZones` (6.4). `MTM_ZONE_RADII`.
pub const MTM_ZONE_RADII: [f64; 12] = [2.0, 2.0, 2.0, 2.0, 1.5, 1.5, 1.5, 1.5, 1.5, 1.5, 1.5, 1.5];

/// The axis a part hangs about and the angle, radians.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MtmPartHinge {
    pub axis: Vec3,
    pub angle: f64,
}

/// `MtmTrkPart`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmTrkPart {
    /// `MODELS\\<base>.bin`, or the file name when it already ends in `.bin`, as for the body.
    pub model_base_name: String,
    /// Where the model's origin sits, body axes, ft; 0,0,0 is "modelled in place".
    pub offset: Vec3,
    /// The point it turns about, body axes, after the offset; `None` is the middle of its box (`mtm_part_pivot`).
    pub pivot: Option<Vec3>,
    /// The axis it hangs about and the angle (`mtm_hinge_point`); `None` when it has none.
    pub hinge: Option<MtmPartHinge>,
    /// The scrape points, from 1, that damage it; `None` when not listed (`mtm_part_zones`).
    pub zones: Option<Vec<usize>>,
    /// The lights, numbered from 0, that go with it.
    pub lights: Vec<usize>,
}

impl MtmTrkPart {
    /// `newPart`.
    pub fn new(model_base_name: &str) -> Self {
        Self { model_base_name: model_base_name.to_string(), offset: Vec3::default(), pivot: None, hinge: None, zones: None, lights: Vec::new() }
    }
}

/// A box in feet, as `mtm_part_pivot` and `mtm_part_zones` take a part's model: its own axes, before the offset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MtmPartBox {
    pub min: Vec3,
    pub max: Vec3,
}

/// Whether a file name is a `.TR2`: the extension, not the header, is what makes a truck MTM2.2 (5.2). `isTr2Name`.
pub fn is_tr2_name(name: &str) -> bool {
    let b = crate::text::js_trim(name).as_bytes();
    b.len() >= 4 && b[b.len() - 4..].eq_ignore_ascii_case(b".TR2")
}

/// Whether a manifest label belongs to the part block it is in (6.2): `/^part[A-Z]\w*$/`. `isPartKey`.
pub fn is_part_key(label: &str) -> bool {
    label.strip_prefix("part").is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_uppercase()) && rest.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    })
}

/// Apply one key of a block. False for a key this version does not know, which is kept and ignored. `readPartKey`.
pub fn read_part_key(part: &mut MtmTrkPart, label: &str, value: &str) -> bool {
    let n: Vec<f64> = value.split(',').map(|v| or_zero(js_parse_float(v))).collect();
    let at = |k: usize| n.get(k).copied().unwrap_or(0.0);
    let vec = Vec3 { x: at(0), y: at(1), z: at(2) };
    // Each number once, in the order written.
    let whole = |low: f64, high: f64| {
        let mut out: Vec<usize> = Vec::new();
        for v in value.split(',').map(js_parse_int).filter(|v| *v >= low && *v <= high) {
            if !out.contains(&(v as usize)) {
                out.push(v as usize);
            }
        }
        out
    };
    match label {
        "partOffset" => part.offset = vec,
        "partPivot" => part.pivot = Some(vec),
        // An axis of no length turns nothing: no hinge.
        "partHinge" => part.hinge = (vec != Vec3::default()).then_some(MtmPartHinge { axis: vec, angle: at(3) }),
        "partZones" => part.zones = Some(whole(1.0, MTM_ZONE_RADII.len() as f64)).filter(|z| !z.is_empty()),
        // Number.MAX_SAFE_INTEGER.
        "partLights" => part.lights = whole(0.0, 9007199254740991.0),
        _ => return false,
    }
    true
}

/// A part's pivot in body axes: the one it names, or the middle of its box at its offset. `mtmPartPivot`.
pub fn mtm_part_pivot(part: &MtmTrkPart, b: &MtmPartBox) -> Vec3 {
    part.pivot.unwrap_or(Vec3 {
        x: (b.min.x + b.max.x) / 2.0 + part.offset.x,
        y: (b.min.y + b.max.y) / 2.0 + part.offset.y,
        z: (b.min.z + b.max.z) / 2.0 + part.offset.z,
    })
}

/// The zones that damage a part, from 1: the ones it lists, or every scrape point within its dent radius of the
/// part's box at its offset (6.4). Empty means nothing can ever take the part off. `mtmPartZones`.
pub fn mtm_part_zones(part: &MtmTrkPart, b: &MtmPartBox, scrape_points: &[Vec3]) -> Vec<usize> {
    if let Some(zones) = &part.zones {
        return zones.clone();
    }
    let outside = |value: f64, low: f64, high: f64| (low - value).max(0.0).max(value - high);
    let o = part.offset;
    let reaches = |(radius, p): (&f64, &Vec3)| {
        let x = outside(p.x, b.min.x + o.x, b.max.x + o.x);
        let y = outside(p.y, b.min.y + o.y, b.max.y + o.y);
        let z = outside(p.z, b.min.z + o.z, b.max.z + o.z);
        (x * x + y * y + z * z).sqrt() <= *radius
    };
    MTM_ZONE_RADII.iter().zip(scrape_points).enumerate().filter(|(_, pair)| reaches(*pair)).map(|(i, _)| i + 1).collect()
}

/// A point of a part, body axes, once the part hangs from its hinge by `angle` (`None`: all the way). `mtmHingePoint`.
///
/// The turn is the usual rotation matrix on the body axes' own numbers: about +x by a positive angle, +y goes to +z.
/// The body axes are left-handed (x right, y up, z forward), so on the truck this looks clockwise from the axis's tip.
pub fn mtm_hinge_point(point: Vec3, pivot: Vec3, hinge: &MtmPartHinge, angle: Option<f64>) -> Vec3 {
    let a = hinge.axis;
    let length = or_one((a.x * a.x + a.y * a.y + a.z * a.z).sqrt());
    let (kx, ky, kz) = (a.x / length, a.y / length, a.z / length);
    let (x, y, z) = (point.x - pivot.x, point.y - pivot.y, point.z - pivot.z);
    let (s, c) = angle.unwrap_or(hinge.angle).sin_cos();
    let along = (kx * x + ky * y + kz * z) * (1.0 - c);
    Vec3 {
        x: pivot.x + x * c + (ky * z - kz * y) * s + kx * along,
        y: pivot.y + y * c + (kz * x - kx * z) * s + ky * along,
        z: pivot.z + z * c + (kx * y - ky * x) * s + kz * along,
    }
}

fn or_one(v: f64) -> f64 {
    if v == 0.0 || v.is_nan() { 1.0 } else { v }
}

/// The truck and car manifests among an archive's normalized entry names, by index and in its own order:
/// `TRUCK/*.TRK`, `TRUCK/*.TR2` and `VEHICLE/*.CAR`. Of a `.TRK` and a `.TR2` with one stem only the `.TR2` is listed:
/// the `.TRK` is there for older readers (5.1). `findTruckManifests`.
pub fn find_truck_manifests<S: AsRef<str>>(names: &[S]) -> Vec<usize> {
    let is_tr2 = |n: &str| n.starts_with("TRUCK/") && n.ends_with(".TR2");
    let tr2: HashSet<&str> = names.iter().map(AsRef::as_ref).filter(|n| is_tr2(n)).collect();
    let listed = |n: &str| {
        is_tr2(n)
            || (n.starts_with("VEHICLE/") && n.ends_with(".CAR"))
            || (n.starts_with("TRUCK/") && n.strip_suffix(".TRK").is_some_and(|stem| !tr2.contains(format!("{stem}.TR2").as_str())))
    };
    names.iter().enumerate().filter(|(_, n)| listed(n.as_ref())).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_truck_of_a_pair() {
        let names = ["TRUCK/A.TRK", "TRUCK/A.TR2", "TRUCK/B.TRK", "TRUCK/C.TR2", "VEHICLE/D.CAR", "DATA/A.TRK", "MODELS/A.BIN"];
        assert_eq!(find_truck_manifests(&names), [1, 2, 3, 4]);
    }

    #[test]
    fn names_and_keys() {
        assert!(is_tr2_name(" big.tr2 ") && !is_tr2_name("BIG.TRK") && !is_tr2_name("TR2"));
        assert!(is_part_key("partZones") && !is_part_key("partzones") && !is_part_key("part") && !is_part_key("partZ x"));
    }
}
