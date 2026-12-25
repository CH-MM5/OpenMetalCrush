//! Labels and stock UI artwork names the menu screens use, ported from OpenMTM2 `src/game/menu-data.js`.

use crate::catalog::CatalogTrack;
use crate::profile::Garage;
use crate::weather::{allowed_weathers, WEATHER_NAMES};

/// `RACE_TYPE_NAMES`, by the catalogue's `raceType`.
pub fn race_type_name(race_type: &str) -> &'static str {
    match race_type {
        "circuit" => "Circuit Race",
        "rally" => "Rally Race",
        "summit" => "Summit Rumble",
        "drag" => "Drag Race",
        "freeroam" => "Free Roam",
        _ => "Unsupported",
    }
}

/// Each game a track can come from, in full (`TRACK_GAME_NAMES`).
pub fn track_game_name(game: &str) -> &str {
    match game {
        "MTM2" => "Monster Truck Madness 2",
        "MTM1" => "Monster Truck Madness",
        "CPR" => "CART Precision Racing",
        "EVO1" => "4x4 Evolution",
        "EVO2" => "4x4 Evolution 2",
        "TV" => "Terminal Velocity / Fury3",
        "HB" => "Hellbender",
        other => other,
    }
}

/// The Races screen's core modes (`GAME_MODES`): `(id, name)`. The extension modes come with Phase 7.
pub const GAME_MODES: [(&str, &str); 3] = [("default", "Default"), ("freeroam", "Free Roam"), ("flyby", "Fly-by")];

/// What the core length box counts: a Rumble's minutes or a race's laps.
pub fn race_length_label(race_type: &str) -> &'static str {
    if race_type == "summit" {
        "Minutes"
    } else {
        "Laps"
    }
}

/// `trackPreviewBmp`: the stem of the `UI\<name>.BMP` the SIT names, or `None`.
pub fn track_preview_bmp(track: Option<&CatalogTrack>) -> Option<&str> {
    track?.logo_bmp.as_deref().filter(|s| !s.is_empty())
}

/// `1234567` as `1,234,567` (`toLocaleString("en-US")`).
fn thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// A track's length in miles or kilometres, or `None` when its SIT names none (never 0). The SIT stores feet.
pub fn track_distance(track: &CatalogTrack, units: &str) -> Option<f64> {
    let ft = track.track_length.filter(|&l| l > 0.0)?;
    let miles = ft / 5280.0;
    Some(if units == "kph" { miles * 1.609344 } else { miles })
}

/// The unit heading of the track list's length column: "mi" or "km".
pub fn length_unit(units: &str) -> &'static str {
    if units == "kph" { "km" } else { "mi" }
}

/// A track's length as the list shows it: one decimal place, no unit (the column heading names it), or blank when unknown.
pub fn track_distance_text(track: &CatalogTrack, units: &str) -> String {
    track_distance(track, units).map(|d| format!("{d:.1}")).unwrap_or_default()
}

/// The tracks by length, shortest first; tracks with no known length stay at the end in their own order.
pub fn sort_tracks_by_length(tracks: &mut [CatalogTrack]) {
    tracks.sort_by(|a, b| {
        let key = |t: &CatalogTrack| track_distance(t, "mph").unwrap_or(f64::INFINITY);
        key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// The tracks by length, longest first; tracks with no known length stay at the end in their own order.
pub fn sort_tracks_by_length_desc(tracks: &mut [CatalogTrack]) {
    tracks.sort_by(|a, b| {
        let key = |t: &CatalogTrack| track_distance(t, "mph");
        match (key(a), key(b)) {
            (Some(x), Some(y)) => y.partial_cmp(&x).unwrap_or(std::cmp::Ordering::Equal),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });
}

/// `trackInfoRows`: what the Races screen shows of a track that has no preview picture, `(label, value)` rows, the
/// empty ones left out. `type_label` is the type as the list shows it; `t` translates the values that are words.
pub fn track_info_rows(track: &CatalogTrack, type_label: &str, units: &str, t: &dyn Fn(&str) -> String) -> Vec<(&'static str, String)> {
    let mut rows: Vec<(&'static str, String)> = vec![
        ("Type", type_label.to_string()),
        ("Game", track_game_name(&track.game).to_string()),
        ("Location", track.locale.trim().to_string()),
        ("Author", track.author.clone().unwrap_or_default()),
    ];
    if let Some(dist) = track_distance(track, units) {
        let len = track.track_length.unwrap_or(0.0);
        rows.push(("Length", format!("{} ft ({dist:.2} {})", thousands(len.round() as i64), length_unit(units))));
    }
    if track.checkpoints > 0 {
        rows.push(("Checkpoints", track.checkpoints.to_string()));
    }
    if track.race_type == "circuit" && !track.free_roam_only && track.default_laps > 0 {
        rows.push(("Laps", track.default_laps.to_string()));
    }
    if let Some(p) = track.drag_par_time.filter(|&p| p > 0.0) {
        rows.push(("Par time", format!("{p:.2} s")));
    }
    if track.sonic {
        rows.push(("Sonic", t("Yes")));
    }
    if let Some(mask) = track.weather_mask {
        let names: Vec<String> = allowed_weathers(Some(mask)).iter().map(|&w| t(WEATHER_NAMES[w as usize])).collect();
        rows.push(("Weather", names.join(", ")));
    }
    rows.push(("Level", track.level.clone()));
    rows.push(("File", if track.pod.is_empty() { track.file.clone() } else { format!("{} ({})", track.file, track.pod) }));
    rows.retain(|(_, v)| !v.trim().is_empty());
    rows
}

/// The 4x4 Evolution tire cuts (EVO2_PHYSICS.md 11; the game's Tire Type).
pub const EVO_TREADS: [&str; 4] = ["Shallow", "Medium", "Deep", "Studded"];

/// One of the 4x4 Evolution Garage's sliders (`EVO_GARAGE_SLIDERS`), each 0..1.
pub struct EvoSlider {
    pub key: &'static str,
    pub label: &'static str,
    pub ends: [&'static str; 2],
    /// `None` reads the vehicle's own figure.
    pub stock: bool,
    pub help: &'static str,
}

pub const EVO_GARAGE_SLIDERS: [EvoSlider; 5] = [
    EvoSlider { key: "springs", label: "Suspension", ends: ["Stiff", "Soft"], stock: true, help: "How stiff the springs and dampers are. Soft rides over bumps and keeps the tires down; stiff answers the steering sooner." },
    EvoSlider { key: "axleRatio", label: "Axle Ratio", ends: ["Acceleration", "Top speed"], stock: false, help: "The final drive. Left for acceleration on tight, twisty tracks; right for top speed on fast ones." },
    EvoSlider { key: "brakeBalance", label: "Brake Balance", ends: ["Front", "Rear"], stock: false, help: "More front braking is stable but hard to turn while braking; more rear braking turns easily but is unstable." },
    EvoSlider { key: "torqueSplit", label: "Torque Split", ends: ["Front", "Rear"], stock: true, help: "How the engine's torque is shared between the axles in four-wheel drive. Front helps steering; rear accelerates harder but spins sooner." },
    EvoSlider { key: "handling", label: "Handling Balance", ends: ["Understeer", "Oversteer"], stock: false, help: "Toward understeer the vehicle is easy to control but hard to turn; toward oversteer it turns quickly but can get sideways." },
];

/// A slider's reading as the game's garage shows it (`show`); `None` is the vehicle's own ("Stock").
pub fn evo_slider_reading(key: &str, v: Option<f64>) -> String {
    let pct = |x: f64| (x * 100.0).round() as i64;
    match (key, v) {
        ("springs" | "torqueSplit", None) => "Stock".into(),
        ("springs" | "handling", Some(x)) => pct(x).to_string(),
        ("axleRatio", Some(x)) => format!("x{:.2}", (1.0 - x) * 1.5 + 0.25),
        ("brakeBalance" | "torqueSplit", Some(x)) => format!("F{}/{}R", pct(1.0 - x), pct(x)),
        (_, x) => x.map(|x| pct(x).to_string()).unwrap_or_default(),
    }
}

/// `garageSummary`: "1500 m/s", the transfer gear, the tire cut and the suspension.
pub fn garage_summary(setup: &Garage) -> String {
    let tire = ["s", "m", "d"].get(setup.tire_cut as usize).unwrap_or(&"s");
    let suspension = ["s", "m", "h"].get(setup.suspension as usize).unwrap_or(&"s");
    format!("{} {tire}/{suspension}", setup.transfer_setting)
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/menu-data.test.mjs.
    use super::*;
    use crate::profile::default_garage;

    #[test]
    fn a_track_without_a_picture_shows_its_facts() {
        let track = CatalogTrack {
            name: "Mud Run".into(),
            game: "EVO2".into(),
            locale: " ".into(),
            author: Some("Somebody".into()),
            race_type: "circuit".into(),
            track_length: Some(10560.0),
            checkpoints: 12,
            default_laps: 2,
            weather_mask: Some(0b11),
            level: "MUD.LVL".into(),
            file: "MUD.SIT".into(),
            pod: "MUD.POD".into(),
            ..Default::default()
        };
        let rows = track_info_rows(&track, "Circuit (EVO2)", "mph", &|s| s.to_string());
        let get = |k: &str| rows.iter().find(|(l, _)| *l == k).map(|(_, v)| v.clone());
        assert_eq!(get("Type").as_deref(), Some("Circuit (EVO2)"));
        assert_eq!(get("Game").as_deref(), Some("4x4 Evolution 2"));
        assert_eq!(get("Location"), None);
        assert_eq!(get("Author").as_deref(), Some("Somebody"));
        assert_eq!(get("Length").as_deref(), Some("10,560 ft (2.00 mi)"));
        assert_eq!(get("Laps").as_deref(), Some("2"));
        assert_eq!(get("Weather").as_deref(), Some("Clear, Cloudy"));
        assert_eq!(get("File").as_deref(), Some("MUD.SIT (MUD.POD)"));
    }

    #[test]
    fn labels() {
        assert_eq!(race_type_name("summit"), "Summit Rumble");
        assert_eq!(race_type_name("freeroam"), "Free Roam");
        assert_eq!(race_length_label("summit"), "Minutes");
        assert_eq!(race_length_label("rally"), "Laps");
        let g = Garage { transfer_setting: 1500, tire_cut: 1, suspension: 0, ..default_garage() };
        assert_eq!(garage_summary(&g), "1500 m/s");
    }

    // OpenMTM2 tests/menu-data.test.mjs, "the track list's length column".
    #[test]
    fn the_track_lists_length_column() {
        let track = |name: &str, ft: Option<f64>| CatalogTrack { name: name.into(), track_length: ft, ..Default::default() };
        assert_eq!(length_unit("mph"), "mi");
        assert_eq!(length_unit("kph"), "km");
        assert_eq!(track_distance(&track("Mud Run", Some(10560.0)), "mph"), Some(2.0));
        assert!((track_distance(&track("Mud Run", Some(10560.0)), "kph").unwrap() - 3.218688).abs() < 1e-9);
        assert_eq!(track_distance(&track("Unknown", Some(0.0)), "mph"), None);
        assert_eq!(track_distance(&track("Unknown", None), "mph"), None);
        assert_eq!(track_distance_text(&track("Mud Run", Some(10560.0)), "mph"), "2.0");
        assert_eq!(track_distance_text(&track("Mud Run", Some(10560.0)), "kph"), "3.2");
        assert_eq!(track_distance_text(&track("Half", Some(2640.0)), "mph"), "0.5");
        assert_eq!(track_distance_text(&track("Unknown", Some(0.0)), "mph"), "");
        let mut tracks = vec![track("Long", Some(10560.0)), track("Unknown", None), track("Short", Some(2640.0)), track("Zero", Some(0.0))];
        sort_tracks_by_length(&mut tracks);
        assert_eq!(tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Short", "Long", "Unknown", "Zero"]);
        sort_tracks_by_length_desc(&mut tracks);
        assert_eq!(tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Long", "Short", "Unknown", "Zero"]);
        let rows = track_info_rows(&track("Mud Run", Some(10560.0)), "Circuit", "kph", &|s| s.to_string());
        assert_eq!(rows.iter().find(|(l, _)| *l == "Length").map(|(_, v)| v.as_str()), Some("10,560 ft (3.22 km)"));
    }

    #[test]
    fn the_preview_is_what_the_sit_names() {
        let t = |logo: Option<&str>| CatalogTrack { logo_bmp: logo.map(String::from), ..Default::default() };
        assert_eq!(track_preview_bmp(Some(&t(Some("ZO0NKITS")))), Some("ZO0NKITS"));
        assert_eq!(track_preview_bmp(Some(&t(None))), None);
        assert_eq!(track_preview_bmp(None), None);
    }

    #[test]
    fn evo_readings() {
        assert_eq!(evo_slider_reading("springs", None), "Stock");
        assert_eq!(evo_slider_reading("axleRatio", Some(0.5)), "x1.00");
        assert_eq!(evo_slider_reading("brakeBalance", Some(0.3)), "F70/30R");
    }
}
