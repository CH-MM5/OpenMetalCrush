//! Mudroom Events: the async multiplayer event wall (OMC only, not ported from OpenMTM2).
//!
//! The data model shared by the Mudroom screens, the local store and the Mudroom server (`OpenMTM2-Server/mudroom`):
//! the event wall's events, the draft being built in the editor, the two creation flows of `FLOWS.md` and the
//! attempt/posting rules. No IO: the screens and the app own the drawing and the network.

use crate::race_conditions::RaceConditions;
use serde::{Deserialize, Serialize};

pub const TITLE: &str = "MUDROOM EVENTS";
/// The real Monster Truck Madness 2 stock tracks the Mudroom offers (display names; see `track_file`).
pub const TRACKS: [&str; 10] = [
    "FARM ROAD 29", "THE HEIGHTS", "SCRAPYARD RUN", "CRAZY '98", "SIDEWINDER CANYON",
    "THE EXCAVATION", "VOODOO ISLAND", "TUMBLEWEED FLATS", "BREAKNECK RIDGE", "TINHORN JUNCTION",
];
pub const CONDITIONS: [&str; 9] = ["CLEAR", "CLOUDY", "FOGGY", "DENSE FOG", "RAIN", "SNOW", "DUSK", "NIGHT", "PITCH BLACK"];
pub const CAMS: [&str; 3] = ["RIGHT", "BIG FRONT", "RACE CAM"];
/// The poster sheet's stage size (the flyer's own coordinates).
pub const POSTER_W: f32 = 228.0;
pub const POSTER_H: f32 = 310.0;
/// The big poster page: a full-height sheet (`150..503`, `0..480`) taped on the right, overlapping the tail of the
/// MUDROOM EVENTS title and clear of the boots, the top-right window controls, the left input column and the standard
/// bottom-right GO spot. The renderer's parity reference uses these same coordinates so the poster does not move.
pub const BIG_POSTER_X: f32 = 150.0;
pub const BIG_POSTER_Y: f32 = 0.0;
pub const BIG_POSTER_SCALE: f32 = 480.0 / POSTER_H;
/// The ghost rules in dropdown order: the three base rules and their ELASTIC speed-matching permutations.
pub const GHOSTS: [&str; 6] = ["soft", "hard", "firm", "elastic_soft", "elastic_hard", "elastic_firm"];
pub const SLOT_OPTS: [u8; 7] = [2, 3, 4, 5, 6, 7, 8];
pub const LAP_OPTS: u8 = 99;
/// The first fixture event's id (used by the event-flow dev checks: race an existing event, then build a poster).
pub const FIRST_EVENT_ID: &str = "scrapyard";
/// The canonical mock attempt times (seconds), used by the fixtures and tests.
pub const RUN_TIMES_MS: [u32; 3] = [101_200, 100_550, 99_900];
pub const DRAFT_LOST: [u8; 3] = [2, 1, 0];
/// Where the Mudroom server listens when the player has not set another address.
pub const DEFAULT_SERVER: &str = "http://127.0.0.1:47653";
/// The Mudroom camera index of RaceCam (`PHOTO_CAMERAS`) and how much tighter its default crop is around the truck.
pub const RACE_CAM_INDEX: u8 = 2;
pub const RACE_CAM_ZOOM: f32 = 1.3;
/// The 4:3 crop every poster photo showed before screenshots stored the whole render area.
pub const PHOTO_CROP_ASPECT: f32 = 4.0 / 3.0;
/// The photo chooser's zoom range, relative to the old centered 4:3 crop (`1.0`). Saved with the chosen photo.
pub const PHOTO_ZOOM_MIN: f32 = 0.5;
pub const PHOTO_ZOOM_MAX: f32 = 4.0;

fn default_photo_zoom() -> f32 {
    1.0
}

/// Clamp a photo zoom setting into the chooser's range (a non-finite value falls back to 1x).
pub fn clamp_photo_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() { zoom.clamp(PHOTO_ZOOM_MIN, PHOTO_ZOOM_MAX) } else { 1.0 }
}

/// The default source rectangle `[x, y, w, h]` in a captured photo for a destination of `target_aspect`: the
/// centered 4:3 crop the old screenshots stored (and RaceCam's 1.3x tighter crop), then cover-cropped to the target
/// aspect. Images already at 4:3 or narrower are legacy screenshots and use their whole frame. Centered in the source.
pub fn default_photo_crop(img_w: f32, img_h: f32, target_aspect: f32, camera: u8) -> [f32; 4] {
    let (iw, ih) = (img_w.max(1.0), img_h.max(1.0));
    let target = target_aspect.max(0.001);
    let full_render = iw / ih > PHOTO_CROP_ASPECT + 0.001;
    let (cw, ch) = if full_render { (ih * PHOTO_CROP_ASPECT, ih) } else { (iw, ih) };
    let cam = if full_render && camera.min(RACE_CAM_INDEX) == RACE_CAM_INDEX { RACE_CAM_ZOOM } else { 1.0 };
    let (cw, ch) = (cw / cam, ch / cam);
    let (vw, vh) = if cw / ch > target { (ch * target, ch) } else { (cw, cw / target) };
    let (vw, vh) = (vw.min(iw), vh.min(ih));
    let (ox, oy) = ((iw - cw) / 2.0, (ih - ch) / 2.0);
    [ox + (cw - vw) / 2.0, oy + (ch - vh) / 2.0, vw, vh]
}

/// The source rectangle a poster view prints for a captured photo with the player's saved `zoom` (1 = the old 4:3
/// default crop, below 1 zooms out until the whole render area covers the target, above 1 zooms in), including
/// RaceCam's default 1.3x crop. Returned as `[x, y, w, h]` in source pixels, centered.
pub fn photo_zoom_crop(img_w: f32, img_h: f32, target_aspect: f32, camera: u8, zoom: f32) -> [f32; 4] {
    let (iw, ih) = (img_w.max(1.0), img_h.max(1.0));
    let target = target_aspect.max(0.001);
    let crop = default_photo_crop(iw, ih, target, camera);
    let (fw, fh) = if iw / ih > target { (ih * target, ih) } else { (iw, iw / target) };
    let baseline = (fw / crop[2].max(0.001)).max(fh / crop[3].max(0.001));
    let effective = (baseline * clamp_photo_zoom(zoom)).clamp(1.0, 8.0);
    let (vw, vh) = ((fw / effective).min(iw), (fh / effective).min(ih));
    [(iw - vw) / 2.0, (ih - vh) / 2.0, vw, vh]
}

/// The event's rule chips: `SLOTS`, `ATTEMPTS`, `LAPS`, `GHOST`, condition, track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomRules {
    /// Trucks in the event, 2..=8.
    pub slots: u8,
    /// Attempts per racer: 1, 2, 3 or -1 for unlimited.
    pub attempts: i32,
    /// Laps of the event's race, 1..=20.
    pub laps: u8,
    /// Track display name (`FARM ROAD 29`), taken from the Races screen's selected track.
    pub track: String,
    /// The selected track's file (`TPARK.SIT`, or a custom track's file), taken from the Races screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_file: Option<String>,
    /// `soft`, `hard` (all ghosts solid, kept on their recorded line), `firm` (all ghosts solid and knockable off
    /// course), or an `elastic_*` variant of one of those that also matches the ghost's playback speed to the live
    /// truck's distance.
    pub ghost: String,
    /// The Races screen's weather (`CONDITIONS`: `CLEAR`, `CLOUDY`, ..., `SNOW`, `DUSK`, ...).
    pub condition: String,
}

impl Default for MudroomRules {
    fn default() -> MudroomRules {
        MudroomRules { slots: 8, attempts: 3, laps: 1, track: TRACKS[0].into(), track_file: None, ghost: "soft".into(), condition: CONDITIONS[0].into() }
    }
}

impl MudroomRules {
    pub fn clamped(mut self) -> MudroomRules {
        self.slots = self.slots.clamp(2, 8);
        self.attempts = if self.attempts < 0 { -1 } else { self.attempts.clamp(1, 3) };
        self.laps = self.laps.clamp(1, LAP_OPTS);
        let track = self.track.trim().to_uppercase();
        self.track = if track.is_empty() { TRACKS[0].into() } else { track };
        self.track_file = self.track_file.as_deref().map(str::trim).filter(|f| !f.is_empty()).map(str::to_uppercase);
        self.ghost = clean_ghost(&self.ghost).into();
        self.condition = clean_condition(&self.condition);
        self
    }

    /// The track file to load for this event: the Races screen's file when carried, else the stock name mapping.
    pub fn resolved_track_file(&self) -> String {
        match self.track_file.as_deref().filter(|f| !f.is_empty()) {
            Some(f) => f.to_string(),
            None => track_file(&self.track).to_string(),
        }
    }

    /// The track-preview art stem for this event's track.
    pub fn resolved_track_stem(&self) -> String {
        match self.track_file.as_deref().filter(|f| !f.is_empty()) {
            Some(f) => track_file_stem(f),
            None => track_stem(&self.track).to_string(),
        }
    }

    /// `ATTEMPTS` label: `3` or `UNLIMITED`.
    pub fn attempts_text(&self) -> String {
        if self.attempts < 0 { "UNLIMITED".into() } else { self.attempts.to_string() }
    }

    /// Whether every truck in the event has spent all their attempts (only finite limits can be done; unlimited
    /// attempts never are). While false the fastest racer is only "Fastest, for now".
    pub fn attempts_done(&self, racer_attempts: impl IntoIterator<Item = u32>) -> bool {
        if self.attempts < 0 {
            return false;
        }
        let limit = self.attempts as u32;
        let (mut count, mut all) = (0usize, true);
        for attempts in racer_attempts {
            count += 1;
            if attempts < limit {
                all = false;
            }
        }
        count > 0 && all
    }

    /// The settings line under the time/track: `8 Trucks · 1 Lap · 3 Attempts · Hard Ghost · Clear` (weather names
    /// are the Races screen's `WEATHER_NAMES`).
    pub fn settings_line(&self) -> String {
        let laps = if self.laps == 1 { "1 Lap".into() } else { format!("{} Laps", self.laps) };
        let attempts = if self.attempts < 0 { "Unlimited Attempts".into() } else if self.attempts == 1 { "1 Attempt".into() } else { format!("{} Attempts", self.attempts) };
        let ghost = ghost_label(&self.ghost);
        let weather = crate::weather::weather_name(weather_index(&self.condition) as i32);
        format!("{} Trucks · {} · {} · {} · {}", self.slots, laps, attempts, ghost, weather)
    }
}

/// The canonical ghost rule name: legacy plain `elastic` is Elastic Soft; spaces/hyphens are accepted between the
/// words; unknown names fall back to Soft.
pub fn clean_ghost(ghost: &str) -> &'static str {
    let normalized = ghost.trim().to_lowercase().replace(['-', ' '], "_");
    match normalized.as_str() {
        "hard" => "hard",
        "firm" => "firm",
        "elastic" | "elastic_soft" => "elastic_soft",
        "elastic_hard" => "elastic_hard",
        "elastic_firm" => "elastic_firm",
        _ => "soft",
    }
}

/// Whether the rule makes every ghost a solid physical truck (HARD/FIRM and their ELASTIC permutations).
pub fn ghost_is_solid(ghost: &str) -> bool {
    matches!(clean_ghost(ghost), "hard" | "firm" | "elastic_hard" | "elastic_firm")
}

/// Whether the rule lets a knocked ghost go loose and calls the helicopter (FIRM and Elastic Firm).
pub fn ghost_is_firm(ghost: &str) -> bool {
    matches!(clean_ghost(ghost), "firm" | "elastic_firm")
}

/// Whether the rule matches the ghost's playback speed to the live truck's distance (the ELASTIC permutations).
pub fn ghost_is_elastic(ghost: &str) -> bool {
    matches!(clean_ghost(ghost), "elastic_soft" | "elastic_hard" | "elastic_firm")
}

/// The rule's display name for the settings line.
pub fn ghost_label(ghost: &str) -> &'static str {
    match clean_ghost(ghost) {
        "hard" => "Hard Ghost",
        "firm" => "Firm Ghost",
        "elastic_soft" => "Elastic Soft Ghost",
        "elastic_hard" => "Elastic Hard Ghost",
        "elastic_firm" => "Elastic Firm Ghost",
        _ => "Soft Ghost",
    }
}

/// One racer's photo settings (the poster's race shot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomShot {
    /// Scrubber position 0..=1.
    pub pos: f32,
    /// Camera 0..=2 (`CAMS`).
    pub cam: u8,
    pub condition: String,
    /// Poster photo zoom chosen in the photo chooser (1.0 = the old centered 4:3 crop; 0.5x..4x).
    #[serde(default = "default_photo_zoom")]
    pub zoom: f32,
}

impl Default for MudroomShot {
    fn default() -> MudroomShot {
        MudroomShot { pos: 0.62, cam: 0, condition: "CLEAR".into(), zoom: 1.0 }
    }
}

impl MudroomShot {
    pub fn clamped(mut self) -> MudroomShot {
        self.pos = self.pos.clamp(0.0, 1.0);
        self.cam = self.cam.min(2);
        self.condition = clean_condition(&self.condition);
        self.zoom = clamp_photo_zoom(self.zoom);
        self
    }
}

/// One logged attempt by a racer: a finished run (with the photo/replay it used) or one that ended before the finish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomAttempt {
    /// Finished time in milliseconds; 0 when the attempt was abandoned.
    #[serde(default)]
    pub time_ms: u32,
    #[serde(default)]
    pub wheels_lost: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<MudroomShot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truck_file: Option<String>,
    /// The race was left before finishing: it still spends one of the racer's attempts.
    #[serde(default)]
    pub abandoned: bool,
    #[serde(default)]
    pub at_ms: u64,
}

impl Default for MudroomAttempt {
    fn default() -> MudroomAttempt {
        MudroomAttempt { time_ms: 0, wheels_lost: 0, shot: None, shot_image: None, replay_text: None, truck_file: None, abandoned: false, at_ms: 0 }
    }
}

/// One ghost entry for a racer's attempt, with the grid slot that racer owns in the event lineup (`racers` order: the
/// presenter is slot 0, the next racer slot 1, and so on). HARD and FIRM races start each racer's live truck on their
/// own slot and every ghost on its owner's slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MudroomGhostEntry {
    pub truck: String,
    pub replay: String,
    pub grid_slot: usize,
}

/// A racer on an event: slot 0 is the presenter (host), the rest fill `THE LINEUP`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomRacer {
    /// Stable player id (`sam`, a device id).
    pub id: String,
    pub name: String,
    /// Best lap in milliseconds (0 when their only logged attempts ended before the finish).
    pub best_ms: u32,
    pub wheels_lost: u8,
    /// The photo taken from their race shot; the presenter always has one, medium joiners usually do.
    #[serde(default)]
    pub shot: Option<MudroomShot>,
    /// How many attempts they have spent on this event (including ones left before finishing).
    #[serde(default)]
    pub attempts: u32,
    /// Every attempt in order, kept for the wall's history and future ghost modes (one entry per attempt).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempt_log: Vec<MudroomAttempt>,
    /// The photo this racer chose from their race replay (a PNG data URL shown in the lineup and sent to the server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_image: Option<String>,
    /// This racer's best run as replay text and the truck it drove: another ghost to race against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_replay: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_truck: Option<String>,
    /// Whether this is the local player's racer row (the app sets it; the server derives it from the device id).
    #[serde(default)]
    pub mine: bool,
}

impl MudroomRacer {
    pub fn initial(&self) -> String {
        self.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
    }

    /// Whether this racer has a finished time to show (false when every logged attempt was abandoned).
    pub fn has_time(&self) -> bool {
        self.best_ms > 0
    }

    pub fn time_text(&self) -> String {
        if self.has_time() { fmt_time(self.best_ms) } else { "DNF".into() }
    }
}

/// Events saved without a `local` field (old builds or hand-edited state) stay local until the server confirms them.
fn default_local() -> bool {
    true
}

/// One event on the Mudroom wall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomEvent {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub host_id: String,
    pub host_name: String,
    pub rules: MudroomRules,
    /// Shared physics and race-rule snapshot the event is raced under (flat map, so new shared rules ride along).
    #[serde(default)]
    pub conditions: RaceConditions,
    /// The presenter's main photo (the hero shot).
    pub photo: MudroomShot,
    /// Presenter first (`racers[0]`), then the lineup in joining order.
    pub racers: Vec<MudroomRacer>,
    /// Creation time in milliseconds since the epoch.
    #[serde(default)]
    pub created_ms: u64,
    /// Latest modification time in milliseconds since the epoch (creation, an edit, or a racer's attempt); the
    /// wall is ordered by this newest first.
    #[serde(default)]
    pub updated_ms: u64,
    /// Not confirmed on the server yet: only a server answer clears this (the server's copy replaces it). A saved
    /// event without the field is treated as local until the server returns it.
    #[serde(default = "default_local")]
    pub local: bool,
    /// The host cancelled the event: the server keeps the record marked cancelled and refuses new attempts.
    #[serde(default)]
    pub cancelled: bool,
    /// The presenter's poster photo, chosen from their race replay (a PNG data URL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_image: Option<String>,
    /// The complete poster PNG rendered by the game and stored blindly by the server (a PNG data URL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_image: Option<String>,
    /// The presenter's best run as replay text, raced against as a see-through (soft) ghost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_replay: Option<String>,
    /// The truck file the ghost replay was recorded with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_truck: Option<String>,
}

impl MudroomEvent {
    /// When this poster last changed: an edit/attempt's time, or creation time for older events without one.
    pub fn modified_ms(&self) -> u64 {
        self.updated_ms.max(self.created_ms)
    }

    pub fn host(&self) -> Option<&MudroomRacer> {
        self.racers.first()
    }

    /// Trucks in (presenter + joiners).
    pub fn filled(&self) -> usize {
        self.racers.len().min(self.rules.slots as usize)
    }

    pub fn full(&self) -> bool {
        self.filled() >= self.rules.slots as usize
    }

    /// `TRUCKS IN n OF m`.
    pub fn trucks_in(&self) -> String {
        format!("TRUCKS IN {} OF {}", self.filled(), self.rules.slots)
    }

    /// The fastest finished time on the event (red on the poster as the time to beat / best time).
    pub fn best_ms(&self) -> u32 {
        self.racers.iter().map(|r| r.best_ms).filter(|&t| t > 0).min().unwrap_or(0)
    }

    /// True when every truck in the event has used all their attempts.
    pub fn attempts_done(&self) -> bool {
        self.rules.attempts_done(self.racers.iter().map(|r| r.attempts))
    }

    /// A racer's split from the event's best time (`Fastest` once every truck is out of attempts, else
    /// `Fastest, for now`, `+1.25` slower, `DNF` unset).
    pub fn split_text(&self, racer_best_ms: u32) -> String {
        split_text(racer_best_ms, self.best_ms(), self.attempts_done())
    }

    /// The presenter's wheels lost.
    pub fn wheels_lost(&self) -> u8 {
        self.host().map_or(0, |r| r.wheels_lost)
    }

    /// The racer row for `player_id`, when they have joined.
    pub fn racer(&self, player_id: &str) -> Option<&MudroomRacer> {
        self.racers.iter().find(|r| r.id == player_id)
    }

    pub fn is_mine(&self, player_id: &str) -> bool {
        self.host_id == player_id
    }
}

/// `01:42.86` from milliseconds.
pub fn fmt_time(ms: u32) -> String {
    let hundredths = (ms + 5) / 10;
    let cs = hundredths % 100;
    let total_s = hundredths / 100;
    let s = total_s % 60;
    let m = total_s / 60;
    format!("{m:02}:{s:02}.{cs:02}")
}

/// The poster's lineup grid on its 228 x 310 sheet: the lineup is a mostly-picture tile wall under the hero photo.
/// Each cell is `[x, y, w, h]`; cells fill rows greedily and partial last rows are centred. `slots` counts the
/// presenter too, so the grid has `slots - 1` racer pictures.
pub const LINEUP_X: f32 = 12.0;
pub const LINEUP_Y: f32 = 186.0;
pub const LINEUP_W: f32 = 203.0;
pub const LINEUP_H: f32 = 100.0;
pub const LINEUP_GAP: f32 = 4.0;

/// The lineup picture cells for an event with `slots` (2..=8) trucks, in sheet coordinates: after the big hero
/// photo, three larger thumbnails fill the next row and up to four smaller thumbnails fill the last row.
pub fn lineup_cells(slots: u8) -> Vec<[f32; 4]> {
    let n = slots.clamp(2, 8) as usize - 1;
    if n <= 3 {
        let w = (LINEUP_W - LINEUP_GAP * (n as f32 - 1.0)) / n as f32;
        return (0..n)
            .map(|i| [LINEUP_X + i as f32 * (w + LINEUP_GAP), LINEUP_Y, w, LINEUP_H])
            .collect();
    }
    // Row 1: 3 larger thumbnails; row 2: the remaining 1..=4 smaller thumbnails, centred when fewer than 4.
    let row1 = 3usize;
    let row2 = n - row1;
    let w1 = (LINEUP_W - LINEUP_GAP * (row1 as f32 - 1.0)) / row1 as f32;
    let w2 = (LINEUP_W - LINEUP_GAP * 3.0) / 4.0;
    let h = (LINEUP_H - LINEUP_GAP) / 2.0;
    let mut cells = Vec::with_capacity(n);
    for i in 0..row1 {
        cells.push([LINEUP_X + i as f32 * (w1 + LINEUP_GAP), LINEUP_Y, w1, h]);
    }
    let row_w = row2 as f32 * w2 + (row2 as f32 - 1.0) * LINEUP_GAP;
    let offset = (LINEUP_W - row_w) / 2.0;
    for i in 0..row2 {
        cells.push([LINEUP_X + offset + i as f32 * (w2 + LINEUP_GAP), LINEUP_Y + h + LINEUP_GAP, w2, h]);
    }
    cells
}

/// The paper caption strip at the bottom of a lineup picture cell (name and split sit on it); the picture fills the
/// rest, so even the 4th-row slots stay real thumbnails instead of tiny icons.
pub fn lineup_footer_h(cell_h: f32) -> f32 {
    if cell_h >= 80.0 { 17.0 } else { 15.0 }
}

/// The picture area of a lineup cell (the full cell less its caption strip).
pub fn lineup_picture(cell: [f32; 4]) -> [f32; 4] {
    [cell[0], cell[1], cell[2], cell[3] - lineup_footer_h(cell[3])]
}

/// A racer's split from the best time: `Fastest` for the fastest once every truck has used all its attempts (else
/// `Fastest, for now`), `+1.25` slower, `DNF` for no finish.
pub fn split_text(racer_best_ms: u32, best_ms: u32, attempts_done: bool) -> String {
    if racer_best_ms == 0 || best_ms == 0 {
        "DNF".into()
    } else if racer_best_ms == best_ms {
        if attempts_done { "Fastest".into() } else { "Fastest, for now".into() }
    } else {
        format!("+{:.2}", racer_best_ms.saturating_sub(best_ms) as f64 / 1000.0)
    }
}

/// Parses a `mm:ss.cc` or `ss.cc` time from the server's JSON into milliseconds.
pub fn parse_time_ms(v: &serde_json::Value) -> Option<u32> {
    if let Some(n) = v.as_u64() {
        return Some(n as u32);
    }
    let text = v.as_str()?.trim();
    let (m, rest) = match text.split_once(':') {
        Some((m, rest)) => (m.parse::<u32>().ok()?, rest),
        None => (0, text),
    };
    let (s, cs) = match rest.split_once('.') {
        Some((s, cs)) => (s.parse::<u32>().ok()?, cs),
        None => (rest.parse::<u32>().ok()?, ""),
    };
    let cs = format!("{:0<2}", &cs[..cs.len().min(2)]).parse::<u32>().unwrap_or(0);
    Some(((m * 60 + s) * 1000) + cs * 10)
}

/// The stable identity of a driver, from their name: lower case, spaces to hyphens, letters/digits/`_`/`-` kept.
/// Changing the name in Driver Check-in gives a new identity (a new racer on events, new attempts).
pub fn player_id_for(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_whitespace() {
            if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        } else if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c.to_ascii_lowercase());
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "driver".into() } else { trimmed }
}

/// A URL-safe slug of an event title (`SUNDAY SUNDAY SUNDAY` -> `sunday-sunday-sunday`).
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else {
            dash = true;
        }
    }
    if out.is_empty() { "event".into() } else { out }
}

/// The stock wall fixtures, seeded with `player_name` in SAM's place (the human player in the mock).
pub fn fixtures(player_name: &str, player_id: &str) -> Vec<MudroomEvent> {
    let log_for = |best_ms: u32, wheels_lost: u8, shot: &Option<MudroomShot>, attempts: u32| -> Vec<MudroomAttempt> {
        (0..attempts.max(1))
            .map(|i| {
                let last = i + 1 == attempts.max(1);
                MudroomAttempt {
                    time_ms: if last { best_ms } else { best_ms + (attempts.max(1) - 1 - i) * 900 },
                    wheels_lost,
                    shot: shot.clone(),
                    abandoned: false,
                    ..Default::default()
                }
            })
            .collect()
    };
    let me = |best_ms: u32, wheels_lost: u8, shot: Option<MudroomShot>, attempts: u32, _slot: usize| MudroomRacer {
        id: player_id.to_string(),
        name: player_name.to_string(),
        best_ms,
        wheels_lost,
        shot: shot.clone(),
        attempts,
        attempt_log: log_for(best_ms, wheels_lost, &shot, attempts),
        shot_image: None,
        ghost_replay: None,
        ghost_truck: None,
        mine: true,
    };
    let racer = |id: &str, name: &str, best_ms: u32, wheels_lost: u8, shot: Option<MudroomShot>, attempts: u32| MudroomRacer {
        id: id.into(),
        name: name.into(),
        best_ms,
        wheels_lost,
        shot: shot.clone(),
        attempts,
        attempt_log: log_for(best_ms, wheels_lost, &shot, attempts),
        shot_image: None,
        ghost_replay: None,
        ghost_truck: None,
        mine: false,
    };
    let shot = |pos: f32, cam: u8, condition: &str| Some(MudroomShot { pos, cam, condition: condition.into(), zoom: 1.0 });
    let rules = |slots: u8, attempts: i32, laps: u8, track: &str, ghost: &str, condition: &str| MudroomRules { slots, attempts, laps, track: track.into(), track_file: None, ghost: ghost.into(), condition: condition.into() };
    let ev = |id: &str, slug: &str, title: &str, host: (&str, &str), r: MudroomRules, photo: MudroomShot, racers: Vec<MudroomRacer>, created_ms: u64| MudroomEvent {
        id: id.into(),
        slug: slug.into(),
        title: title.into(),
        host_id: host.0.into(),
        host_name: host.1.into(),
        rules: r,
        conditions: RaceConditions::default(),
        photo,
        racers,
        created_ms,
        updated_ms: created_ms,
        // Stock fixtures are the local wall's starter events; a server lookup replaces them and marks them shared.
        local: true,
        cancelled: false,
        photo_image: None,
        poster_image: None,
        ghost_replay: None,
        ghost_truck: None,
    };
    // The wall order is latest-modified first; fixtures share their creation and modification time.
    let oldest = 1_000_000u64;
    vec![
        ev(
            FIRST_EVENT_ID,
            "scrapyard-showdown",
            "SCRAPYARD SHOWDOWN",
            ("mud-goblin", "MUD GOBLIN"),
            rules(8, 3, 1, "SCRAPYARD RUN", "hard", "CLEAR"),
            MudroomShot { pos: 0.62, cam: 0, condition: "CLEAR".into(), zoom: 1.0 },
            vec![
                racer("mud-goblin", "MUD GOBLIN", 102_860, 2, shot(0.62, 0, "CLEAR"), 3),
                racer("rabbit", "RABBIT", 103_080, 1, shot(0.86, 1, "CLEAR"), 2),
                racer("priya", "PRIYA", 99_950, 0, shot(0.58, 0, "DUSK"), 2),
                me(101_200, 2, shot(0.62, 0, "CLEAR"), 1, 3),
            ],
            oldest + 4,
        ),
        ev(
            "heights",
            "heights-havoc",
            "HEIGHTS HAVOC",
            ("priya", "PRIYA"),
            rules(8, 2, 2, "THE HEIGHTS", "soft", "SNOW"),
            MudroomShot { pos: 0.34, cam: 1, condition: "SNOW".into(), zoom: 1.0 },
            vec![
                racer("priya", "PRIYA", 101_800, 0, shot(0.34, 1, "SNOW"), 2),
                racer("devon", "DEVON", 108_200, 4, shot(0.72, 2, "CLOUDY"), 2),
                racer("rabbit", "RABBIT", 104_000, 1, shot(0.86, 1, "CLEAR"), 2),
                racer("mud-goblin", "MUD GOBLIN", 103_100, 2, shot(0.62, 0, "CLEAR"), 2),
                me(105_120, 1, shot(0.58, 0, "CLEAR"), 2, 4),
                racer("tex", "TEX", 105_900, 3, None, 2),
                racer("june", "JUNE", 106_300, 0, None, 2),
                racer("otis", "OTIS", 107_150, 3, None, 2),
            ],
            oldest + 3,
        ),
        ev(
            "canyon",
            "canyon-run",
            "CANYON RUN",
            ("rabbit", "RABBIT"),
            rules(8, 2, 2, "SIDEWINDER CANYON", "soft", "DUSK"),
            MudroomShot { pos: 0.34, cam: 2, condition: "DUSK".into(), zoom: 1.0 },
            vec![
                racer("rabbit", "RABBIT", 103_080, 1, shot(0.34, 2, "DUSK"), 2),
                racer("tex", "TEX", 105_900, 3, shot(0.72, 0, "CLEAR"), 2),
                racer("june", "JUNE", 106_300, 0, shot(0.88, 1, "CLOUDY"), 2),
                racer("mud-goblin", "MUD GOBLIN", 103_100, 2, shot(0.62, 0, "CLEAR"), 2),
                me(104_900, 4, None, 2, 4),
            ],
            oldest + 2,
        ),
        ev(
            "farmroad",
            "farm-road-friday",
            "FARM ROAD FRIDAY",
            ("priya", "PRIYA"),
            rules(8, 3, 1, "FARM ROAD 29", "hard", "CLOUDY"),
            MudroomShot { pos: 0.5, cam: 1, condition: "CLOUDY".into(), zoom: 1.0 },
            vec![
                racer("priya", "PRIYA", 101_800, 0, shot(0.5, 1, "CLOUDY"), 3),
                racer("mud-goblin", "MUD GOBLIN", 102_860, 2, shot(0.62, 0, "RAIN"), 3),
                racer("devon", "DEVON", 104_310, 4, shot(0.72, 2, "CLEAR"), 3),
                racer("rabbit", "RABBIT", 103_080, 1, shot(0.86, 1, "CLEAR"), 3),
                racer("tex", "TEX", 105_900, 3, None, 3),
                racer("june", "JUNE", 106_300, 0, None, 3),
                me(102_350, 2, None, 3, 6),
            ],
            oldest + 1,
        ),
        ev(
            "excavation",
            "excavation-rumble",
            "EXCAVATION RUMBLE",
            ("otis", "OTIS"),
            rules(4, 1, 1, "THE EXCAVATION", "soft", "CLEAR"),
            MudroomShot { pos: 0.62, cam: 2, condition: "CLEAR".into(), zoom: 1.0 },
            vec![
                racer("otis", "OTIS", 107_150, 3, shot(0.62, 2, "CLEAR"), 1),
                racer("june", "JUNE", 106_300, 0, shot(0.86, 1, "CLEAR"), 1),
                racer("devon", "DEVON", 104_310, 4, shot(0.34, 2, "CLOUDY"), 1),
                me(107_900, 3, None, 1, 3),
            ],
            oldest,
        ),
    ]
}

/// The draft being built in the editor (one flyer; the two flows only change how `time_ms` gets set).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomDraft {
    pub title: String,
    pub pos: f32,
    pub cam: u8,
    pub slots: u8,
    pub attempts: i32,
    pub laps: u8,
    pub track: String,
    /// The Races screen's selected track file (kept alongside the display name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_file: Option<String>,
    pub ghost: String,
    pub condition: String,
    /// Poster photo zoom chosen in the photo chooser (1.0 = the old centered 4:3 crop; 0.5x..4x).
    #[serde(default = "default_photo_zoom")]
    pub zoom: f32,
    /// Shared physics and race-rule snapshot captured from the host's settings for this event.
    #[serde(default)]
    pub conditions: RaceConditions,
    /// The slot the player took on the flyer (`SLOT 4 OF 8`).
    #[serde(default = "default_slot")]
    pub slot: u8,
    /// `None`: no time yet (Flow B phase 1); seconds when recorded.
    pub time_ms: Option<u32>,
    pub wheels_lost: u8,
    /// How many runs this draft has used.
    pub runs: u32,
    /// `new`, `joined` or `copy` (banner wording).
    pub source: String,
    /// The event this draft is editing (edit), if any.
    #[serde(default)]
    pub edit_id: Option<String>,
    /// Every run this draft has made (kept on the posted racer's attempt log and sent to the server).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempt_log: Vec<MudroomAttempt>,
    /// The poster photo chosen from the latest race replay (a PNG data URL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_image: Option<String>,
    /// The latest run's replay text, raced against as a soft ghost on the next run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_replay: Option<String>,
    /// The truck file the draft's ghost replay was recorded with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost_truck: Option<String>,
}

fn default_slot() -> u8 {
    4
}

impl Default for MudroomDraft {
    fn default() -> MudroomDraft {
        MudroomDraft {
            title: String::new(),
            pos: 0.62,
            cam: 0,
            slots: 8,
            attempts: 3,
            laps: 1,
            track: TRACKS[0].into(),
            track_file: None,
            ghost: "soft".into(),
            condition: CONDITIONS[0].into(),
            zoom: 1.0,
            conditions: RaceConditions::default(),
            slot: 4,
            time_ms: None,
            wheels_lost: 0,
            runs: 0,
            source: "new".into(),
            edit_id: None,
            attempt_log: Vec::new(),
            photo_image: None,
            ghost_replay: None,
            ghost_truck: None,
        }
    }
}

impl MudroomDraft {
    pub fn rules(&self) -> MudroomRules {
        MudroomRules { slots: self.slots, attempts: self.attempts, laps: self.laps, track: self.track.clone(), track_file: self.track_file.clone(), ghost: self.ghost.clone(), condition: self.condition.clone() }.clamped()
    }

    pub fn shot(&self) -> MudroomShot {
        MudroomShot { pos: self.pos, cam: self.cam, condition: self.condition.clone(), zoom: self.zoom }.clamped()
    }

    /// Whether the draft has a recorded time.
    pub fn has_time(&self) -> bool {
        self.time_ms.is_some()
    }

    /// Whether another run is allowed (attempts spent before the finish count too).
    pub fn can_run(&self) -> bool {
        self.attempts < 0 || (self.runs as i32) < self.attempts
    }

    /// The action key's concise label: `GO` while attempts remain, `OUT OF ATTEMPTS` once they are spent.
    pub fn race_again_label(&self) -> String {
        if self.can_run() { "GO".into() } else { "OUT OF ATTEMPTS".into() }
    }

    /// Record a finished run: the best time only moves down, the attempt count always goes up and the run is kept.
    /// Returns whether this run was strictly faster than the previous best (or the first finished run).
    pub fn record_run(&mut self, time_ms: u32, wheels_lost: u8) -> bool {
        let improved = self.time_ms.is_none_or(|t| time_ms < t);
        if self.time_ms.is_none_or(|t| time_ms <= t) {
            self.time_ms = Some(time_ms);
            self.wheels_lost = wheels_lost.min(4);
        }
        self.runs += 1;
        self.attempt_log.push(MudroomAttempt { time_ms, wheels_lost: wheels_lost.min(4), abandoned: false, ..Default::default() });
        improved
    }

    /// Record an attempt ended before the finish: it spends one attempt and keeps no time or photo.
    pub fn abandon_run(&mut self) {
        self.runs += 1;
        self.attempt_log.push(MudroomAttempt { abandoned: true, ..Default::default() });
    }

    /// The banner's `SLOT 4 OF 8 · 01:40.55` line.
    pub fn slot_line(&self) -> String {
        let time = self.time_ms.map(fmt_time).unwrap_or_else(|| "—".into());
        let slot = self.slot.clamp(1, self.slots.max(1));
        format!("SLOT {} OF {} · {}", slot, self.slots, time)
    }

    /// The banner's small subline: `1 WHEEL LOST · ATTEMPT 2 OF 3 USED`.
    pub fn attempt_line(&self) -> String {
        let wheels = if self.wheels_lost == 1 { "1 WHEEL LOST".into() } else { format!("{} WHEELS LOST", self.wheels_lost) };
        let limit = if self.attempts < 0 { "UNLIMITED".into() } else { self.attempts.to_string() };
        format!("{} · ATTEMPT {} OF {} USED", wheels, self.runs, limit)
    }

    pub fn banner_tag(&self) -> &'static str {
        if self.time_ms.is_none() {
            "NEW POSTER"
        } else {
            match self.source.as_str() {
                "joined" => "YOU’RE IN!",
                "copy" => "READY TO EDIT!",
                _ => "TIME SET!",
            }
        }
    }

    pub fn can_post(&self) -> bool {
        self.time_ms.is_some() && self.title.trim().chars().count() >= 2
    }
}

/// One candidate poster screenshot captured from a finished Mudroom race, chosen on the zoomed poster screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MudroomPhotoChoice {
    /// The poster camera index (0 RIGHT, 1 BIG FRONT, 2 RACE CAM).
    pub camera: u8,
    /// The moment in the replay, milliseconds.
    pub time_ms: u32,
    /// The 4:3 PNG data URL.
    pub image: String,
}

/// What the app should do after a race that a Mudroom flow started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomPendingRace {
    /// `draft` (new poster / RACE AGAIN) or `event` (a race on an existing event).
    pub kind: String,
    /// The event id an event race belongs to (empty for a draft).
    #[serde(default)]
    pub event_id: String,
}

/// A request to upload a local event to the server (and optionally copy its link once posted).
#[derive(Debug, Clone, PartialEq)]
pub struct MudroomPostRequest {
    pub event_id: String,
    /// The player clicked Share: copy the resulting server event link when the post succeeds.
    pub share: bool,
}

/// A request to toggle an own event's cancelled state on the server.
#[derive(Debug, Clone, PartialEq)]
pub struct MudroomCancelRequest {
    pub event_id: String,
    /// `true` cancels the event (server keeps its record); `false` restores it.
    pub cancelled: bool,
}

/// A finished or abandoned attempt waiting to be sent to the server.
#[derive(Debug, Clone, PartialEq)]
pub struct MudroomAttemptRequest {
    pub event_id: String,
    pub time_ms: u32,
    pub wheels_lost: u8,
    /// The race was left before finishing: a valid attempt, but with no time or photo.
    pub abandoned: bool,
}

/// The Mudroom screen the app should open (after a race returns, or from `--mudroom`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MudroomOpen {
    #[default]
    Wall,
    Detail { id: String },
    Make,
    Posted { id: String },
}

/// The player's Mudroom state: the wall events, the draft, identity and server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MudroomData {
    /// The wall's events, newest first.
    #[serde(default)]
    pub events: Vec<MudroomEvent>,
    #[serde(default)]
    pub draft: MudroomDraft,
    /// This device's player id (the driver name's slug), sent with every request.
    #[serde(default)]
    pub player_id: String,
    /// This device's player token from the server (`POST /api/mudroom/players`).
    #[serde(default)]
    pub player_token: String,
    /// The Mudroom server base URL.
    #[serde(default)]
    pub server: String,
    /// The fixtures were seeded into `events` (or the server answered).
    #[serde(default)]
    pub seeded: bool,
    /// Event ids/slugs this client knows about: own posted events and events whose link it has opened. The server's
    /// wall is private, so the client only fetches these.
    #[serde(default)]
    pub known: Vec<String>,
    /// The local build number when posting offline (slug suffix).
    #[serde(default)]
    pub local_seq: u32,
    /// The view to open next (runtime; after a race or from a link).
    #[serde(skip)]
    pub open: MudroomOpen,
    /// The race a Mudroom flow started (`end_race` takes it to finish the flow).
    #[serde(skip)]
    pub pending_race: Option<MudroomPendingRace>,
    /// A message for the player shown by the screen (toast).
    #[serde(skip)]
    pub toast: Option<String>,
    /// Whether the last server exchange worked; `None` before one happened.
    #[serde(skip)]
    pub online: Option<bool>,
    /// The server line (`online: 5 events` or the error).
    #[serde(skip)]
    pub status: String,
    /// A wall refresh was asked for this frame (the app fetches in the background).
    #[serde(skip)]
    pub refresh: bool,
    /// The player clicked Share on a local event: upload it to the server (runtime).
    #[serde(skip)]
    pub request_post: Option<MudroomPostRequest>,
    /// The local event id of a Share upload currently in flight, so its server link is copied on success.
    #[serde(skip)]
    pub share_after_post: Option<String>,
    /// The player wants to send their finished/abandoned attempt to the server.
    #[serde(skip)]
    pub request_attempt: Option<MudroomAttemptRequest>,
    /// The player toggled cancellation on their own server-synced event: the app updates it on the server (runtime).
    #[serde(skip)]
    pub request_cancel: Option<MudroomCancelRequest>,
    /// A player-identification request is already in flight (runtime).
    #[serde(skip)]
    pub connecting: bool,
    /// Screenshots captured from the race just finished, offered on the big poster's photo chooser (runtime).
    #[serde(skip)]
    pub photo_choices: Vec<MudroomPhotoChoice>,
    /// The big poster is showing the screenshot chooser instead of its usual left-hand controls panel (runtime).
    #[serde(skip)]
    pub photo_editing: bool,
}

impl Default for MudroomData {
    fn default() -> MudroomData {
        MudroomData {
            events: Vec::new(),
            draft: MudroomDraft::default(),
            player_id: String::new(),
            player_token: String::new(),
            server: DEFAULT_SERVER.into(),
            seeded: false,
            known: Vec::new(),
            local_seq: 0,
            open: MudroomOpen::Wall,
            pending_race: None,
            toast: None,
            online: None,
            status: String::new(),
            refresh: false,
            request_post: None,
            share_after_post: None,
            request_attempt: None,
            request_cancel: None,
            connecting: false,
            photo_choices: Vec::new(),
            photo_editing: false,
        }
    }
}

impl MudroomData {
    /// Remembers an event reference (id or slug) so the server fetches it and the wall may show it.
    pub fn remember_ref(&mut self, reference: &str) {
        let reference = reference.trim();
        if !reference.is_empty() && !self.known.iter().any(|k| k == reference) {
            self.known.push(reference.to_string());
        }
    }

    /// Remembers an event by both its id and its slug.
    pub fn remember_event(&mut self, id: &str, slug: &str) {
        self.remember_ref(id);
        self.remember_ref(slug);
    }
    /// The player's identity is their driver name (Driver Check-in): a changed name is a new person, so its token is
    /// dropped (the server makes or finds the name's player) while the old name's racers and attempts stay.
    pub fn sync_identity(&mut self, player_name: &str) {
        let id = player_id_for(player_name);
        if self.player_id != id {
            self.player_id = id;
            self.player_token.clear();
        }
    }

    /// Seeds the stock fixtures once, with the player in SAM's place.
    pub fn ensure_seeded(&mut self, player_name: &str) {
        if !self.seeded {
            self.events = fixtures(player_name, &self.player_id);
            self.seeded = true;
        }
        // Keep a wall saved by an older build (creation-ordered) in latest-modified order too.
        self.sort_wall();
    }

    pub fn event(&self, id: &str) -> Option<&MudroomEvent> {
        self.events.iter().find(|e| e.id == id)
    }

    pub fn event_mut(&mut self, id: &str) -> Option<&mut MudroomEvent> {
        self.events.iter_mut().find(|e| e.id == id)
    }

    /// Starts a fresh no-time poster (Flow B phase 1).
    pub fn new_draft(&mut self) {
        self.draft = MudroomDraft::default();
        self.open = MudroomOpen::Make;
    }

    /// Saves the photo chosen from the race replay on the draft (empty `event_id`) or on the player's racer row and
    /// presenter picture of `event_id`.
    pub fn set_photo(&mut self, event_id: &str, photo: Option<String>) {
        if event_id.is_empty() {
            self.draft.photo_image = photo.clone();
            if let Some(a) = self.draft.attempt_log.last_mut() {
                a.shot_image = photo;
            }
            return;
        }
        let pid = self.player_id.clone();
        let mut touched = false;
        if let Some(ev) = self.event_mut(event_id) {
            if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
                r.shot_image = photo.clone();
                if let Some(a) = r.attempt_log.last_mut() {
                    a.shot_image = photo.clone();
                }
                touched = true;
            }
            if ev.host_id == pid {
                ev.photo_image = photo;
                touched = true;
            }
        }
        if touched {
            self.touch_event(event_id);
        }
    }

    /// Saves the photo chooser's zoom on the draft or on the player's event photo/racer shot. Changing the zoom
    /// marks the poster modified so the wall and server keep it.
    pub fn set_photo_zoom(&mut self, zoom: f32) {
        let zoom = clamp_photo_zoom(zoom);
        match self.open.clone() {
            MudroomOpen::Make => self.draft.zoom = zoom,
            MudroomOpen::Detail { id } | MudroomOpen::Posted { id } => {
                let pid = self.player_id.clone();
                let mut touched = false;
                if let Some(ev) = self.event_mut(&id) {
                    if ev.host_id == pid {
                        ev.photo.zoom = zoom;
                        touched = true;
                    }
                    let cam = ev.photo.cam;
                    let condition = ev.photo.condition.clone();
                    if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
                        let mut shot = r.shot.clone().unwrap_or(MudroomShot { cam, condition, ..Default::default() });
                        shot.zoom = zoom;
                        r.shot = Some(shot);
                        if let Some(a) = r.attempt_log.last_mut() {
                            let mut ash = a.shot.clone().unwrap_or_default();
                            ash.zoom = zoom;
                            a.shot = Some(ash);
                        }
                        touched = true;
                    }
                }
                if touched {
                    self.touch_event(&id);
                }
            }
            MudroomOpen::Wall => {}
        }
    }

    /// Toggles/sets the cancelled mark on a local (unsynced) own event; a synced one waits for the server answer.
    pub fn set_event_cancelled(&mut self, event_id: &str, cancelled: bool) {
        if let Some(ev) = self.event_mut(event_id) {
            ev.cancelled = cancelled;
            ev.updated_ms = ev.modified_ms().max(now_unix_ms());
        }
        self.sort_wall();
    }

    /// Marks an event as modified now and re-sorts the wall by latest modification.
    fn touch_event(&mut self, event_id: &str) {
        let now = now_unix_ms();
        if let Some(ev) = self.event_mut(event_id) {
            ev.updated_ms = ev.modified_ms().max(now);
        }
        self.sort_wall();
    }

    /// Saves the race replay text (soft ghost) and truck file on the draft.
    pub fn set_draft_replay(&mut self, replay: Option<String>, truck: Option<String>) {
        self.draft.ghost_replay = replay.clone();
        self.draft.ghost_truck = truck.clone();
        if let Some(a) = self.draft.attempt_log.last_mut() {
            a.replay_text = replay;
            a.truck_file = truck;
        }
    }

    /// Saves a racer's replay text/truck on their row in `event_id` (a submitted ghost for other racers).
    pub fn set_racer_replay(&mut self, event_id: &str, replay: Option<String>, truck: Option<String>) {
        let pid = self.player_id.clone();
        let mut touched = false;
        if let Some(ev) = self.event_mut(event_id) {
            if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
                r.ghost_replay = replay.clone();
                r.ghost_truck = truck.clone();
                if let Some(a) = r.attempt_log.last_mut() {
                    a.replay_text = replay;
                    a.truck_file = truck;
                }
                touched = true;
            }
        }
        if touched {
            self.touch_event(event_id);
        }
    }

    /// The ghosts of an event with the grid slot each racer owns in racer/lineup order: every racer who submitted a
    /// replay, except `player_id`'s own (their own run is set aside while choosing a new one).
    pub fn event_ghost_entries(&self, event_id: &str, player_id: &str) -> Vec<MudroomGhostEntry> {
        let Some(ev) = self.event(event_id) else { return Vec::new() };
        let max_slot = ev.rules.slots.saturating_sub(1) as usize;
        let mut out: Vec<MudroomGhostEntry> = Vec::new();
        for (i, r) in ev.racers.iter().enumerate() {
            if r.id == player_id {
                continue;
            }
            if let Some(text) = r.ghost_replay.as_ref().filter(|t| !t.is_empty()) {
                let truck = r.ghost_truck.clone().or_else(|| ev.ghost_truck.clone()).unwrap_or_else(|| "BIGFOOT.TRK".into());
                if !out.iter().any(|g| g.replay == *text) {
                    out.push(MudroomGhostEntry { truck, replay: text.clone(), grid_slot: i.min(max_slot) });
                }
            }
        }
        if out.is_empty() {
            if let Some(text) = ev.ghost_replay.as_ref().filter(|t| !t.is_empty()) {
                if ev.host_id != player_id {
                    let truck = ev.ghost_truck.clone().unwrap_or_else(|| "BIGFOOT.TRK".into());
                    out.push(MudroomGhostEntry { truck, replay: text.clone(), grid_slot: 0 });
                }
            }
        }
        out
    }

    /// The ghosts of an event as `(truck, replay_text)`, every racer who submitted a replay except `player_id`'s own.
    pub fn event_ghosts(&self, event_id: &str, player_id: &str) -> Vec<(String, String)> {
        self.event_ghost_entries(event_id, player_id).into_iter().map(|g| (g.truck, g.replay)).collect()
    }

    /// Copies an own event back into the draft (COPY EVENT).
    pub fn copy_event(&mut self, id: &str) -> bool {
        let Some(e) = self.event(id).cloned() else { return false };
        let me = e.racer(&self.player_id).cloned();
        let mut d = MudroomDraft::default();
        d.title = e.title.clone();
        d.pos = e.photo.pos;
        d.cam = e.photo.cam;
        d.slots = e.rules.slots;
        d.attempts = e.rules.attempts;
        d.laps = e.rules.laps;
        d.track = e.rules.track.clone();
        d.track_file = e.rules.track_file.clone();
        d.ghost = e.rules.ghost.clone();
        d.condition = e.rules.condition.clone();
        d.zoom = me.as_ref().and_then(|r| r.shot.as_ref()).map_or(e.photo.zoom, |s| s.zoom);
        d.conditions = e.conditions.clone();
        d.time_ms = Some(me.as_ref().map_or(e.best_ms(), |r| r.best_ms));
        d.wheels_lost = me.as_ref().map_or(e.wheels_lost(), |r| r.wheels_lost);
        d.runs = me.as_ref().map_or(0, |r| r.attempts).max(1);
        d.source = "copy".into();
        d.edit_id = Some(e.id);
        d.attempt_log = me.as_ref().map(|r| r.attempt_log.clone()).unwrap_or_default();
        d.photo_image = me.as_ref().and_then(|r| r.shot_image.clone()).or_else(|| e.photo_image.clone());
        d.ghost_replay = e.ghost_replay.clone();
        d.ghost_truck = e.ghost_truck.clone();
        self.draft = d;
        self.open = MudroomOpen::Make;
        true
    }

    /// How many attempts the draft's racer row records (at least one once it has a time).
    fn draft_racer(&self, player_name: &str, now_ms: u64) -> MudroomRacer {
        let mut attempt_log = self.draft.attempt_log.clone();
        if attempt_log.is_empty() && self.draft.time_ms.is_some() {
            attempt_log.push(MudroomAttempt {
                time_ms: self.draft.time_ms.unwrap_or(0),
                wheels_lost: self.draft.wheels_lost.min(4),
                shot: Some(self.draft.shot()),
                shot_image: self.draft.photo_image.clone(),
                replay_text: self.draft.ghost_replay.clone(),
                truck_file: self.draft.ghost_truck.clone(),
                abandoned: false,
                at_ms: now_ms,
            });
        }
        MudroomRacer {
            id: self.player_id.clone(),
            name: player_name.trim().to_string(),
            best_ms: self.draft.time_ms.unwrap_or(0),
            wheels_lost: self.draft.wheels_lost.min(4),
            shot: Some(self.draft.shot()),
            attempts: self.draft.runs.max(1),
            attempt_log,
            shot_image: self.draft.photo_image.clone(),
            ghost_replay: self.draft.ghost_replay.clone(),
            ghost_truck: self.draft.ghost_truck.clone(),
            mine: true,
        }
    }

    /// Whether the draft still matches the server event it is linked to (no unshared local edits to save).
    fn draft_matches_event(&self, event: &MudroomEvent) -> bool {
        let Some(host) = event.racers.first() else { return false };
        let title: String = self.draft.title.trim().to_uppercase().chars().take(24).collect();
        let rules = self.draft.rules();
        self.draft.has_time()
            && title == event.title
            && rules.slots == event.rules.slots
            && rules.attempts == event.rules.attempts
            && rules.laps == event.rules.laps
            && rules.track == event.rules.track
            && rules.track_file == event.rules.track_file
            && rules.ghost == event.rules.ghost
            && rules.condition == event.rules.condition
            && self.draft.shot() == event.photo
            && self.draft.time_ms == Some(host.best_ms)
            && self.draft.wheels_lost.min(4) == host.wheels_lost
            && self.draft.photo_image == event.photo_image
            && self.draft.ghost_replay == event.ghost_replay
            && self.draft.ghost_truck == event.ghost_truck
            && (self.draft.conditions.is_empty() || self.draft.conditions == event.conditions)
    }

    /// Saves the draft as an own event on the local wall (creating it at the front, or updating the event it is
    /// editing in place while keeping the other racers in its lineup) and links the draft to it (`edit_id`).
    /// Does not change the open view or upload anything: events stay local until Share is clicked.
    fn save_draft_event(&mut self, player_name: &str, now_ms: u64) -> Option<String> {
        if !self.draft.has_time() {
            return None;
        }
        if self.draft.title.trim().chars().count() < 2 {
            self.draft.title = "MUDROOM EVENT".into();
        }
        let title = self.draft.title.trim().to_uppercase();
        let rules = self.draft.rules();
        let me = self.draft_racer(player_name, now_ms);
        if let Some(edit) = self.draft.edit_id.clone() {
            if let Some(i) = self.events.iter().position(|e| e.id == edit) {
                let old = self.events[i].clone();
                // Leaving/closing the editor after a successful Share (or opening it on an already-shared event
                // without changing anything) must not re-save it as a local, unshared event.
                if !old.local && self.draft_matches_event(&old) {
                    self.draft.edit_id = Some(edit.clone());
                    return Some(edit);
                }
                let mut racers = vec![me];
                racers.extend(old.racers.iter().skip(1).cloned());
                self.events[i] = MudroomEvent {
                    id: old.id,
                    slug: old.slug,
                    title,
                    host_id: old.host_id,
                    host_name: player_name.trim().to_string(),
                    rules,
                    conditions: if self.draft.conditions.is_empty() { old.conditions.clone() } else { self.draft.conditions.clone() },
                    photo: self.draft.shot(),
                    racers,
                    created_ms: old.created_ms,
                    updated_ms: now_ms.max(old.created_ms),
                    local: true,
                    cancelled: old.cancelled,
                    photo_image: self.draft.photo_image.clone(),
                    poster_image: None,
                    ghost_replay: self.draft.ghost_replay.clone(),
                    ghost_truck: self.draft.ghost_truck.clone(),
                };
                let (remember_id, remember_slug) = (self.events[i].id.clone(), self.events[i].slug.clone());
                self.remember_event(&remember_id, &remember_slug);
                self.draft.edit_id = Some(edit.clone());
                self.sort_wall();
                return Some(edit);
            }
        }
        self.local_seq += 1;
        let id = format!("local-{}-{}", self.player_id, self.local_seq);
        let mut slug = slugify(&title);
        if self.events.iter().any(|e| e.slug == slug) {
            slug = format!("{slug}-{}", self.local_seq);
        }
        let ev = MudroomEvent {
            id: id.clone(),
            slug,
            title,
            host_id: self.player_id.clone(),
            host_name: player_name.trim().to_string(),
            rules,
            conditions: self.draft.conditions.clone(),
            photo: self.draft.shot(),
            racers: vec![me],
            created_ms: now_ms,
            updated_ms: now_ms,
            local: true,
            cancelled: false,
            photo_image: self.draft.photo_image.clone(),
            poster_image: None,
            ghost_replay: self.draft.ghost_replay.clone(),
            ghost_truck: self.draft.ghost_truck.clone(),
        };
        let slug_for_known = ev.slug.clone();
        self.events.insert(0, ev);
        self.remember_event(&id, &slug_for_known);
        self.draft.edit_id = Some(id.clone());
        self.sort_wall();
        Some(id)
    }

    /// Saves the draft once it has a time (a race set it) as a local event on the wall. It stays local until the
    /// player clicks Share, which uploads it to the server.
    pub fn save_draft(&mut self, player_name: &str, now_ms: u64) -> Option<String> {
        self.save_draft_event(player_name, now_ms)
    }

    /// Saves only the local wall copy of a timed draft while its text/settings are being edited (no server request
    /// yet; leaving the editor or choosing the photo asks for the sync).
    pub fn sync_saved_draft(&mut self, player_name: &str, now_ms: u64) -> Option<String> {
        self.save_draft_event(player_name, now_ms)
    }

    /// Posts the draft as a new own event at the front of the wall, returning its id.
    pub fn post_draft(&mut self, player_name: &str, now_ms: u64) -> Option<String> {
        if !self.draft.can_post() {
            return None;
        }
        let id = self.save_draft_event(player_name, now_ms)?;
        self.open = MudroomOpen::Posted { id: id.clone() };
        Some(id)
    }

    /// The stored (better-run) photo as a chooser option after a slower race attempt, so it can stay selected by
    /// default alongside the new race's shots. `None` when the run was faster or there is no stored photo.
    pub fn kept_photo_choice(&self, pending: &MudroomPendingRace, time_ms: u32) -> Option<MudroomPhotoChoice> {
        if pending.kind == "draft" || pending.event_id.is_empty() {
            let best = self.draft.time_ms?;
            if time_ms < best {
                return None;
            }
            let image = self.draft.photo_image.clone()?;
            Some(MudroomPhotoChoice { camera: self.draft.cam, time_ms: best, image })
        } else {
            let ev = self.event(&pending.event_id)?;
            let me = ev.racer(&self.player_id);
            let best = me.map_or(0, |r| r.best_ms);
            if best == 0 || time_ms < best {
                return None;
            }
            let (image, camera) = match me.and_then(|r| r.shot_image.clone()) {
                Some(image) => (Some(image), me.and_then(|r| r.shot.as_ref()).map_or(0, |s| s.cam)),
                None if ev.host_id == self.player_id => (ev.photo_image.clone(), ev.photo.cam),
                None => (None, 0),
            };
            Some(MudroomPhotoChoice { camera, time_ms: best, image: image? })
        }
    }

    /// Chooses one of the race's pre-captured screenshots on the big poster screen: a draft's photo, or the
    /// player's racer row on an event (also the event hero and camera when they host it).
    pub fn choose_photo(&mut self, camera: u8, image: String) {
        let cam = camera.min(2);
        match self.open.clone() {
            MudroomOpen::Make => {
                self.draft.cam = cam;
                self.set_photo("", Some(image));
            }
            MudroomOpen::Detail { id } | MudroomOpen::Posted { id } => {
                let pid = self.player_id.clone();
                if let Some(ev) = self.event_mut(&id) {
                    if ev.host_id == pid {
                        ev.photo.cam = cam;
                    }
                    if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
                        let mut shot = r.shot.clone().unwrap_or_default();
                        shot.cam = cam;
                        r.shot = Some(shot);
                        if let Some(a) = r.attempt_log.last_mut() {
                            let mut ash = a.shot.clone().unwrap_or_default();
                            ash.cam = cam;
                            a.shot = Some(ash);
                        }
                    }
                }
                self.set_photo(&id, Some(image));
            }
            MudroomOpen::Wall => {}
        }
    }

    /// Records a finished draft run (Flow B or RACE AGAIN) in the draft; returns the toast line. A slower run keeps
    /// the previous best time and says so.
    pub fn finish_draft_run(&mut self, time_ms: u32, wheels_lost: u8) -> String {
        let improved = self.draft.record_run(time_ms, wheels_lost);
        self.open = MudroomOpen::Make;
        if improved {
            format!("TIME SET · {}", fmt_time(time_ms))
        } else {
            "NOT FASTER".into()
        }
    }

    /// Records a finished attempt on `event_id`: updates or adds the player's racer row (keeping the attempt in its
    /// log) and returns to the event's page. Racing someone's event is a response to their poster, not a new draft.
    /// Returns the toast line.
    pub fn record_event_run(&mut self, event_id: &str, player_name: &str, time_ms: u32, wheels_lost: u8) -> String {
        let pid = self.player_id.clone();
        let name = player_name.trim().to_string();
        let prev_best = self.event(event_id).and_then(|e| e.racer(&pid)).map_or(0, |r| r.best_ms);
        let mut member = false;
        let mut slot = 0usize;
        if let Some(ev) = self.event_mut(event_id) {
            let pos = ev.racers.iter().position(|r| r.id == pid);
            match pos {
                Some(i) => {
                    let r = &mut ev.racers[i];
                    r.attempts += 1;
                    if r.best_ms == 0 || time_ms < r.best_ms {
                        r.best_ms = time_ms;
                        r.wheels_lost = wheels_lost.min(4);
                        r.shot = Some(MudroomShot::default());
                    }
                    r.name = name.clone();
                    r.mine = true;
                    r.attempt_log.push(MudroomAttempt { time_ms, wheels_lost: wheels_lost.min(4), shot: Some(MudroomShot::default()), abandoned: false, ..Default::default() });
                    member = true;
                    slot = i + 1;
                }
                None if !ev.full() => {
                    let attempt = MudroomAttempt { time_ms, wheels_lost: wheels_lost.min(4), shot: Some(MudroomShot::default()), abandoned: false, ..Default::default() };
                    ev.racers.push(MudroomRacer {
                        id: pid.clone(),
                        name: name.clone(),
                        best_ms: time_ms,
                        wheels_lost: wheels_lost.min(4),
                        shot: Some(MudroomShot::default()),
                        attempts: 1,
                        attempt_log: vec![attempt],
                        shot_image: None,
                        ghost_replay: None,
                        ghost_truck: None,
                        mine: true,
                    });
                    member = true;
                    slot = ev.racers.len();
                }
                None => {}
            }
        }
        if member {
            self.touch_event(event_id);
        }
        self.open = MudroomOpen::Detail { id: event_id.to_string() };
        if !member {
            "EVENT FULL".into()
        } else if prev_best > 0 && time_ms >= prev_best {
            "NOT FASTER".into()
        } else if slot == 0 {
            "TIME POSTED".into()
        } else if self.event(event_id).is_some_and(|e| e.racers.iter().find(|r| r.id == pid).is_some_and(|r| r.attempts > 1)) {
            format!("TIME POSTED · {}", fmt_time(time_ms))
        } else {
            // Just joined an open slot: no toast is needed for the normal joining flow.
            String::new()
        }
    }

    /// Records an attempt that ended before the finish on an event: it spends one attempt, sets no time and returns
    /// the player to the event's page. The attempt is logged and sent to the server.
    pub fn abandon_event_run(&mut self, event_id: &str, player_name: &str) -> String {
        let pid = self.player_id.clone();
        let name = player_name.trim().to_string();
        let attempt = MudroomAttempt { abandoned: true, ..Default::default() };
        let mut touched = false;
        if let Some(ev) = self.event_mut(event_id) {
            if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
                r.name = name;
                r.attempts += 1;
                r.mine = true;
                r.attempt_log.push(attempt);
                touched = true;
            } else if !ev.full() {
                ev.racers.push(MudroomRacer {
                    id: pid.clone(),
                    name,
                    best_ms: 0,
                    wheels_lost: 0,
                    shot: None,
                    attempts: 1,
                    attempt_log: vec![attempt],
                    shot_image: None,
                    ghost_replay: None,
                    ghost_truck: None,
                    mine: true,
                });
                touched = true;
            }
        }
        if touched {
            self.touch_event(event_id);
        }
        self.open = MudroomOpen::Detail { id: event_id.to_string() };
        self.request_attempt = Some(MudroomAttemptRequest { event_id: event_id.to_string(), time_ms: 0, wheels_lost: 0, abandoned: true });
        "RACE ENDED EARLY · ATTEMPT USED".into()
    }

    /// Applies an abandoned Mudroom race (`pending`): it still eats one attempt. Returns the toast line.
    pub fn apply_abandon(&mut self, pending: &MudroomPendingRace, player_name: &str) -> String {
        if pending.kind == "draft" || pending.event_id.is_empty() {
            self.draft.abandon_run();
            self.open = MudroomOpen::Make;
            "RACE ENDED EARLY · ATTEMPT USED".into()
        } else {
            let id = pending.event_id.clone();
            self.abandon_event_run(&id, player_name)
        }
    }

    /// Applies a finished Mudroom race (`pending`) to the draft or to the event as a response; returns the toast line.
    /// `photo` is the PNG data URL chosen from the post-race replay (None when skipped), `replay`/`truck` the run's
    /// replay text for the next soft ghost, and `camera` the photo camera index chosen on the presenter's poster.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_run(
        &mut self, pending: &MudroomPendingRace, player_name: &str, time_ms: u32, wheels_lost: u8,
        photo: Option<String>, replay: Option<String>, truck: Option<String>, camera: u8,
    ) -> String {
        if pending.kind == "draft" {
            let prev_best = self.draft.time_ms;
            let toast = self.finish_draft_run(time_ms, wheels_lost);
            // A slower run keeps the better time and the previous (best-run) screenshot; the new race's captures
            // are still offered in the chooser, so the player can replace it only if they want to.
            if prev_best.is_none_or(|best| time_ms < best) {
                self.draft.cam = camera.min(2);
                self.draft.zoom = 1.0;
                self.set_photo("", photo);
            }
            self.set_draft_replay(replay, truck);
            self.open = MudroomOpen::Make;
            return toast;
        }
        let event_id = pending.event_id.clone();
        let prev_best = self.event(&event_id).and_then(|e| e.racer(&self.player_id)).map_or(0, |r| r.best_ms);
        let toast = self.record_event_run(&event_id, player_name, time_ms, wheels_lost);
        let improved = prev_best == 0 || time_ms < prev_best;
        let pid = self.player_id.clone();
        // A slower attempt keeps the better time, the poster's camera and the better run's screenshot unless the
        // player explicitly picks a new photo from the chooser.
        if improved {
            if let Some(ev) = self.event_mut(&event_id) {
                let host = ev.host_id == pid;
                let cam = if host { camera.min(2) } else { ev.photo.cam.min(2) };
                if host {
                    ev.photo.cam = cam;
                    ev.photo.zoom = 1.0;
                }
                if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
                    let mut shot = r.shot.clone().unwrap_or_default();
                    shot.cam = cam;
                    shot.zoom = 1.0;
                    r.shot = Some(shot);
                    if let Some(a) = r.attempt_log.last_mut() {
                        let mut ash = a.shot.clone().unwrap_or_default();
                        ash.cam = cam;
                        ash.zoom = 1.0;
                        a.shot = Some(ash);
                    }
                }
            }
            self.set_photo(&event_id, photo);
        }
        self.request_attempt = Some(MudroomAttemptRequest { event_id: event_id.clone(), time_ms, wheels_lost, abandoned: false });
        self.set_racer_replay(&event_id, replay, truck);
        self.open = MudroomOpen::Detail { id: event_id };
        toast
    }

    /// Forgets the local race pending flag.
    pub fn clear_pending(&mut self) {
        self.pending_race = None;
    }

    /// Removes an event from this client's wall and forgets its known reference: cancelling an own event or
    /// discarding a server poster from this client. Returns the removed event.
    pub fn forget_event(&mut self, reference: &str) -> Option<MudroomEvent> {
        let i = self.events.iter().position(|e| e.id == reference || e.slug == reference)?;
        let ev = self.events.remove(i);
        self.known.retain(|k| k != &ev.id && k != &ev.slug);
        if self.draft.edit_id.as_deref() == Some(ev.id.as_str()) {
            self.draft.edit_id = None;
        }
        if self.pending_race.as_ref().is_some_and(|p| p.event_id == ev.id) {
            self.pending_race = None;
        }
        let open_hit = match &self.open {
            MudroomOpen::Detail { id } | MudroomOpen::Posted { id } => id == &ev.id || id == &ev.slug,
            _ => false,
        };
        if open_hit {
            self.open = MudroomOpen::Wall;
        }
        Some(ev)
    }

    /// Replaces an event with a fresher copy from the server (or inserts it at the front when new).
    pub fn put_event(&mut self, mut event: MudroomEvent) {
        event.local = false;
        let pid = self.player_id.clone();
        for r in &mut event.racers {
            r.mine = r.id == pid;
        }
        self.remember_event(&event.id, &event.slug);
        if let Some(i) = self.events.iter().position(|e| e.id == event.id) {
            self.events[i] = event;
        } else {
            self.events.insert(0, event);
        }
        self.sort_wall();
    }

    /// Replaces the local event `old_id` with the server's copy (after posting), fixing any reference to it.
    pub fn replace_posted(&mut self, old_id: &str, mut event: MudroomEvent) {
        event.local = false;
        let pid = self.player_id.clone();
        for r in &mut event.racers {
            r.mine = r.id == pid;
        }
        self.events.retain(|e| e.id != old_id && e.id != event.id);
        let new_id = event.id.clone();
        let new_slug = event.slug.clone();
        self.remember_event(&new_id, &new_slug);
        self.events.push(event);
        if self.draft.edit_id.as_deref() == Some(old_id) {
            self.draft.edit_id = Some(new_id.clone());
        }
        self.open = match &self.open {
            MudroomOpen::Detail { id } if id == old_id => MudroomOpen::Detail { id: new_id.clone() },
            MudroomOpen::Posted { id } if id == old_id => MudroomOpen::Posted { id: new_id.clone() },
            other => other.clone(),
        };
        self.sort_wall();
    }

    /// Takes a server wall as the wall: its events newest first, with any not-yet-synced local events kept in front.
    pub fn merge_wall(&mut self, server_events: Vec<MudroomEvent>) {
        let pid = self.player_id.clone();
        let known = self.known.clone();
        let mut merged: Vec<MudroomEvent> = Vec::new();
        let mut pending: Vec<MudroomEvent> = self.events.iter().filter(|e| e.local).cloned().collect();
        for mut e in server_events {
            // A private server only answers known references; still drop anything the client does not know (and a
            // server that lists more can never make unknown events appear in OMC's wall).
            if !known.iter().any(|k| k == &e.id || k == &e.slug) {
                continue;
            }
            self.remember_event(&e.id, &e.slug);
            e.local = false;
            for r in &mut e.racers {
                r.mine = r.id == pid;
            }
            // A new local event is never confirmed by a coincidental server match (same title or slug): only its own
            // successful post replaces it. Fixtures and edits of an already-server event merge with the server copy.
            let same = |l: &MudroomEvent| {
                l.id == e.id || (!l.id.starts_with("local-") && (l.slug == e.slug || l.title == e.title && l.is_mine(&pid)))
            };
            if let Some(p) = pending.iter().position(same) {
                pending.remove(p);
            }
            merged.push(e);
        }
        pending.extend(merged);
        self.events = pending;
        self.sort_wall();
    }

    fn sort_wall(&mut self) {
        self.events.sort_by(|a, b| b.modified_ms().cmp(&a.modified_ms()).then_with(|| a.id.cmp(&b.id)));
    }

    /// Records a finished attempt on an event locally.
    pub fn record_local_attempt(&mut self, event_id: &str, player_name: &str, time_ms: u32, wheels_lost: u8, shot: MudroomShot) -> bool {
        let pid = self.player_id.clone();
        let name = player_name.trim().to_string();
        let attempt = MudroomAttempt { time_ms, wheels_lost: wheels_lost.min(4), shot: Some(shot.clone()), abandoned: false, ..Default::default() };
        let now = now_unix_ms();
        let Some(ev) = self.event_mut(event_id) else { return false };
        if let Some(r) = ev.racers.iter_mut().find(|r| r.id == pid) {
            r.name = name;
            r.attempts += 1;
            r.attempt_log.push(attempt);
            if r.best_ms == 0 || time_ms < r.best_ms {
                r.best_ms = time_ms;
                r.wheels_lost = wheels_lost.min(4);
                r.shot = Some(shot);
            }
            ev.updated_ms = ev.modified_ms().max(now);
            self.sort_wall();
            return true;
        }
        if ev.racers.len() >= ev.rules.slots as usize {
            return false;
        }
        ev.racers.push(MudroomRacer {
            id: pid, name, best_ms: time_ms, wheels_lost: wheels_lost.min(4), shot: Some(shot), attempts: 1, attempt_log: vec![attempt],
            shot_image: None, ghost_replay: None, ghost_truck: None, mine: true,
        });
        ev.updated_ms = ev.modified_ms().max(now);
        self.sort_wall();
        true
    }
}

/// The stem of a track file (`WORLD\TPARK.SIT` or `TPARK.SIT` -> `TPARK`).
pub fn track_file_stem(file: &str) -> String {
    let base = file.rsplit(['\\', '/']).next().unwrap_or(file);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem).to_uppercase()
}

/// The track file a stock track display name races on when no explicit file came from the Races screen.
pub fn track_file(name: &str) -> &'static str {
    match name.to_uppercase().as_str() {
        "THE HEIGHTS" => "ALASKA.SIT",
        "SCRAPYARD RUN" => "JUNK.SIT",
        "CRAZY '98" => "CRAZY98.SIT",
        "SIDEWINDER CANYON" => "SNAKE.SIT",
        "THE EXCAVATION" => "AZTEC.SIT",
        "VOODOO ISLAND" => "MAIN.SIT",
        "TUMBLEWEED FLATS" => "BAJA.SIT",
        "BREAKNECK RIDGE" => "ROCKQRY.SIT",
        "TINHORN JUNCTION" => "AUSSIE.SIT",
        _ => "TPARK.SIT",
    }
}

/// The art stem for a track's preview picture (`UI\<stem>.BMP`).
pub fn track_stem(name: &str) -> &'static str {
    match name.to_uppercase().as_str() {
        "THE HEIGHTS" => "ALASKA",
        "SCRAPYARD RUN" => "JUNK",
        "CRAZY '98" => "CRAZY98",
        "SIDEWINDER CANYON" => "SNAKE",
        "THE EXCAVATION" => "AZTEC",
        "VOODOO ISLAND" => "MAIN",
        "TUMBLEWEED FLATS" => "BAJA",
        "BREAKNECK RIDGE" => "ROCKQRY",
        "TINHORN JUNCTION" => "AUSSIE",
        _ => "TPARK",
    }
}

/// A Mudroom condition string normalized to the Races screen's weather name (`CONDITIONS`, upper case). A legacy
/// pre-weather-name `STORM` event becomes `RAIN`; anything unknown becomes `CLEAR`.
pub fn clean_condition(condition: &str) -> String {
    let up = condition.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase();
    if up == "STORM" {
        return "RAIN".into();
    }
    CONDITIONS.iter().find(|c| **c == up).map(|c| c.to_string()).unwrap_or_else(|| CONDITIONS[0].into())
}

/// The race weather index for a Mudroom condition: 0 Clear, 1 Cloudy, 2 Foggy, 3 Dense Fog, 4 Rain, 5 Snow, 6 Dusk,
/// 7 Night, 8 Pitch Black (the same order as `CONDITIONS` and `WEATHER_NAMES`). Legacy `STORM` counts as Rain.
pub fn weather_index(condition: &str) -> u32 {
    let up = condition.split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase();
    if up == "STORM" {
        return 4;
    }
    CONDITIONS.iter().position(|c| **c == up).unwrap_or(0) as u32
}

/// Milliseconds since the Unix epoch (for ordering new events on the wall).
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_slugs() {
        assert_eq!(fmt_time(102_860), "01:42.86");
        assert_eq!(fmt_time(99_900), "01:39.90");
        assert_eq!(fmt_time(60_000), "01:00.00");
        assert_eq!(slugify("SUNDAY SUNDAY SUNDAY"), "sunday-sunday-sunday");
        assert_eq!(slugify("NO BRAKES, NO PROBLEM"), "no-brakes-no-problem");
        assert_eq!(parse_time_ms(&serde_json::json!("01:42.86")), Some(102_860));
        assert_eq!(parse_time_ms(&serde_json::json!(101200)), Some(101_200));
    }

    #[test]
    fn fixtures_match_the_flow_manifest() {
        let f = fixtures("SAM", "me");
        assert_eq!(f.len(), 5);
        let first = f.iter().find(|e| e.id == FIRST_EVENT_ID).unwrap();
        assert_eq!(first.title, "SCRAPYARD SHOWDOWN");
        assert_eq!(first.rules.track, "SCRAPYARD RUN");
        assert_eq!(first.trucks_in(), "TRUCKS IN 4 OF 8");
        assert_eq!(first.rules.settings_line(), "8 Trucks · 1 Lap · 3 Attempts · Hard Ghost · Clear");
        let heights = f.iter().find(|e| e.id == "heights").unwrap();
        assert!(heights.full());
        assert_eq!(heights.trucks_in(), "TRUCKS IN 8 OF 8");
        let canyon = f.iter().find(|e| e.id == "canyon").unwrap();
        assert_eq!(canyon.filled(), 5);
        let farmroad = f.iter().find(|e| e.id == "farmroad").unwrap();
        assert_eq!(farmroad.filled(), 7);
        let excavation = f.iter().find(|e| e.id == "excavation").unwrap();
        assert!(excavation.full());
        assert_eq!(excavation.rules.slots, 4);
        // Every fixture track is a real stock MTM2 track with its own SIT file.
        assert_eq!(track_file("SCRAPYARD RUN"), "JUNK.SIT");
        assert_eq!(track_file("SIDEWINDER CANYON"), "SNAKE.SIT");
        assert_eq!(track_file("THE EXCAVATION"), "AZTEC.SIT");
        assert_eq!(track_file("FARM ROAD 29"), "TPARK.SIT");
    }

    #[test]
    fn flow_b_draft_and_posting() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("SAM");
        data.new_draft();
        let d = &mut data.draft;
        assert!(!d.has_time());
        assert!(!d.can_post());
        d.title = "BLOCK PARTY BRAWL".into();
        d.slots = 5;
        d.attempts = 2;
        d.laps = 20;
        d.track = "SIDEWINDER CANYON".into();
        d.track_file = Some("SNAKE.SIT".into());
        d.condition = "SNOW".into();
        d.ghost = "soft".into();
        let toast = data.finish_draft_run(101_200, 2);
        assert_eq!(toast, "TIME SET · 01:41.20");
        assert_eq!(data.draft.runs, 1);
        assert_eq!(data.draft.race_again_label(), "GO");
        assert_eq!(data.draft.banner_tag(), "TIME SET!");
        data.finish_draft_run(100_550, 1);
        assert!(!data.draft.can_run());
        assert_eq!(data.draft.race_again_label(), "OUT OF ATTEMPTS");
        data.draft.attempts = -1;
        assert!(data.draft.can_run());
        assert_eq!(data.draft.race_again_label(), "GO");
        data.finish_draft_run(99_900, 0);
        data.draft.pos = 0.86;
        data.draft.cam = 1;
        let id = data.post_draft("SAM", 2_000_000).expect("posted");
        assert_eq!(data.events[0].id, id);
        let own = data.event(&id).unwrap();
        assert_eq!(own.title, "BLOCK PARTY BRAWL");
        assert_eq!(own.rules.laps, 20);
        assert_eq!(own.rules.track_file.as_deref(), Some("SNAKE.SIT"));
        assert_eq!(own.rules.resolved_track_file(), "SNAKE.SIT");
        assert_eq!(own.best_ms(), 99_900);
        assert_eq!(own.trucks_in(), "TRUCKS IN 1 OF 5");
        // Every draft run is kept on the posted racer (and on the copy).
        assert_eq!(own.racers[0].attempts, 3);
        assert_eq!(own.racers[0].attempt_log.len(), 3);
        assert_eq!(own.racers[0].attempt_log.iter().map(|a| a.time_ms).collect::<Vec<_>>(), [101_200, 100_550, 99_900]);
        assert_eq!(data.draft.attempt_log.len(), 3);
        // COPY EVENT restores the locked draft.
        let mut d2 = MudroomData::default();
        d2.player_id = "me".into();
        d2.events = data.events.clone();
        assert!(d2.copy_event(&id));
        assert_eq!(d2.draft.title, "BLOCK PARTY BRAWL");
        assert_eq!(d2.draft.time_ms, Some(99_900));
        assert_eq!(d2.draft.runs, 3);
        assert_eq!(d2.draft.track_file.as_deref(), Some("SNAKE.SIT"));
        assert_eq!(d2.draft.attempt_log.len(), 3);
        assert_eq!(d2.draft.source, "copy");
        assert_eq!(d2.draft.banner_tag(), "READY TO EDIT!");
    }

    #[test]
    fn names_keep_their_case_and_identity_is_the_driver_name() {
        let mut data = MudroomData::default();
        data.sync_identity("Sam");
        assert_eq!(data.player_id, "sam");
        data.player_token = "tok".into();
        data.sync_identity("Sam");
        assert_eq!(data.player_token, "tok", "same name keeps the token");
        data.sync_identity("Sammy");
        assert_eq!(data.player_id, "sammy");
        assert!(data.player_token.is_empty(), "a changed name is a new person");
        data.sync_identity("SAMMY");
        assert_eq!(data.player_id, "sammy", "case does not change identity");
        assert_eq!(player_id_for("Mud Goblin"), "mud-goblin");
        assert_eq!(player_id_for("  Big Foot!  "), "big-foot");

        // The displayed name keeps the capitalization the profile has.
        data.player_id = player_id_for("Sammy");
        data.ensure_seeded("Sammy");
        data.record_event_run(FIRST_EVENT_ID, "Sammy", 99_000, 0);
        assert_eq!(data.event(FIRST_EVENT_ID).unwrap().racer("sammy").unwrap().name, "Sammy");
        data.new_draft();
        data.draft.title = "CASE EVENT".into();
        data.finish_draft_run(99_000, 0);
        let id = data.post_draft("Sammy", 10_000).unwrap();
        assert_eq!(data.event(&id).unwrap().host_name, "Sammy");
        assert_eq!(data.event(&id).unwrap().racers[0].name, "Sammy");
    }

    #[test]
    fn event_ghosts_are_every_racer_but_the_player() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("Sam");
        let ev = data.event_mut(FIRST_EVENT_ID).unwrap();
        ev.racers[0].ghost_replay = Some("HOST REPLAY".into());
        ev.racers[0].ghost_truck = Some("BIGFOOT.TRK".into());
        ev.racers[1].ghost_replay = Some("RABBIT REPLAY".into());
        ev.racers[1].ghost_truck = Some("RABBIT.TRK".into());
        ev.racers[3].ghost_replay = Some("MY REPLAY".into());
        ev.racers[3].ghost_truck = Some("MYTRUCK.TRK".into());
        // My own ghost is left out while I choose a new run.
        let ghosts = data.event_ghosts(FIRST_EVENT_ID, "me");
        assert_eq!(ghosts, vec![("BIGFOOT.TRK".to_string(), "HOST REPLAY".to_string()), ("RABBIT.TRK".to_string(), "RABBIT REPLAY".to_string())]);
        let entries = data.event_ghost_entries(FIRST_EVENT_ID, "me");
        assert_eq!(entries.iter().map(|g| g.grid_slot).collect::<Vec<_>>(), vec![0, 1], "ghosts keep their owners' lineup grid slots");
        // For someone else my ghost is included and theirs is left out.
        let other = data.event_ghosts(FIRST_EVENT_ID, "rabbit");
        assert!(other.iter().any(|(_, r)| r == "HOST REPLAY"));
        assert!(other.iter().any(|(_, r)| r == "MY REPLAY"));
        assert!(!other.iter().any(|(_, r)| r == "RABBIT REPLAY"));
        // An event with only the host's event-level replay falls back to it for other players.
        let ev = data.event_mut(FIRST_EVENT_ID).unwrap();
        for r in ev.racers.iter_mut().skip(1) {
            r.ghost_replay = None;
        }
        ev.ghost_replay = Some("HOST REPLAY".into());
        ev.ghost_truck = Some("BIGFOOT.TRK".into());
        assert_eq!(data.event_ghosts(FIRST_EVENT_ID, "me").len(), 1);
        assert!(data.event_ghosts(FIRST_EVENT_ID, "mud-goblin").is_empty());
    }

    #[test]
    fn replay_photos_and_ghost_replays_flow_through_draft_event_and_copy() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("SAM");
        let png = "data:image/png;base64,AAAA".to_string();
        data.record_event_run(FIRST_EVENT_ID, "SAM", 100_550, 1);
        data.set_photo(FIRST_EVENT_ID, Some(png.clone()));
        data.set_draft_replay(Some("REPLAY TEXT".into()), Some("BIGFOOT.TRK".into()));
        data.set_racer_replay(FIRST_EVENT_ID, Some("REPLAY TEXT".into()), Some("BIGFOOT.TRK".into()));
        // An event photo never touches the separate draft (racing an event is not a new poster).
        assert_eq!(data.draft.photo_image, None);
        assert_eq!(data.draft.time_ms, None);
        let joined = data.event(FIRST_EVENT_ID).unwrap();
        assert_eq!(joined.racer("me").unwrap().shot_image.as_deref(), Some(png.as_str()));
        // The racer's attempt log keeps the photo and replay for that attempt too.
        let last = joined.racer("me").unwrap().attempt_log.last().unwrap();
        assert_eq!(last.shot_image.as_deref(), Some(png.as_str()));
        assert_eq!(last.replay_text.as_deref(), Some("REPLAY TEXT"));
        assert_eq!(last.truck_file.as_deref(), Some("BIGFOOT.TRK"));
        data.new_draft();
        data.draft.title = "PHOTO EVENT".into();
        data.finish_draft_run(100_550, 1);
        data.set_photo("", Some(png.clone()));
        data.set_draft_replay(Some("REPLAY TEXT".into()), Some("BIGFOOT.TRK".into()));
        let id = data.post_draft("SAM", 5_000).unwrap();
        let own = data.event(&id).unwrap();
        assert_eq!(own.photo_image.as_deref(), Some(png.as_str()));
        assert_eq!(own.ghost_replay.as_deref(), Some("REPLAY TEXT"));
        assert_eq!(own.ghost_truck.as_deref(), Some("BIGFOOT.TRK"));
        assert_eq!(own.racers[0].shot_image.as_deref(), Some(png.as_str()));
        let mut copy = MudroomData::default();
        copy.player_id = "me".into();
        copy.events = data.events.clone();
        assert!(copy.copy_event(&id));
        assert_eq!(copy.draft.photo_image.as_deref(), Some(png.as_str()));
        assert_eq!(copy.draft.ghost_replay.as_deref(), Some("REPLAY TEXT"));
        assert_eq!(copy.draft.ghost_truck.as_deref(), Some("BIGFOOT.TRK"));

        // Racing another player's open event records an attempt on their poster and returns to it; it never
        // seeds a draft where the racer would become the presenter.
        let mut other = MudroomData::default();
        other.player_id = "me".into();
        other.ensure_seeded("SAM");
        let toast = other.record_event_run("canyon", "SAM", 99_000, 1);
        assert_eq!(toast, "TIME POSTED · 01:39.00");
        assert_eq!(other.open, MudroomOpen::Detail { id: "canyon".into() });
        let canyon = other.event("canyon").unwrap();
        let me = canyon.racer("me").expect("joined canyon");
        assert_eq!(me.best_ms, 99_000);
        assert_eq!(me.attempts, 3);
        assert_eq!(me.attempt_log.len(), 3);
        assert_eq!(other.draft.time_ms, None, "no draft is seeded from racing an event");
        assert_eq!(other.draft.title, "", "the poster stays someone else's");

        // apply_run (the app's end_race path): draft flow and event flow with photo and soft-ghost replay.
        let mut e2e = MudroomData::default();
        e2e.player_id = "me".into();
        e2e.ensure_seeded("SAM");
        e2e.new_draft();
        e2e.draft.title = "E2E EVENT".into();
        let toast = e2e.apply_run(
            &MudroomPendingRace { kind: "draft".into(), event_id: String::new() }, "SAM", 95_000, 0,
            Some(png.clone()), Some("DRAFT REPLAY".into()), Some("BIGFOOT.TRK".into()), 2,
        );
        assert_eq!(toast, "TIME SET · 01:35.00");
        assert_eq!(e2e.draft.photo_image.as_deref(), Some(png.as_str()));
        assert_eq!(e2e.draft.ghost_replay.as_deref(), Some("DRAFT REPLAY"));
        assert_eq!(e2e.draft.cam, 2, "the presenter picks their own poster camera");
        assert_eq!(e2e.open, MudroomOpen::Make);
        let id = e2e.post_draft("SAM", 6_000).unwrap();
        let posted = e2e.event(&id).unwrap();
        assert_eq!(posted.photo_image.as_deref(), Some(png.as_str()));
        assert_eq!(posted.ghost_replay.as_deref(), Some("DRAFT REPLAY"));
        let draft_before = e2e.draft.clone();
        let toast = e2e.apply_run(
            &MudroomPendingRace { kind: "event".into(), event_id: FIRST_EVENT_ID.into() }, "SAM", 98_000, 1,
            Some(png.clone()), Some("JOINED REPLAY".into()), Some("BIGFOOT.TRK".into()), 2,
        );
        assert_eq!(toast, "TIME POSTED · 01:38.00");
        assert_eq!(e2e.open, MudroomOpen::Detail { id: FIRST_EVENT_ID.into() }, "racing returns to the event");
        assert_eq!(e2e.request_attempt, Some(MudroomAttemptRequest { event_id: FIRST_EVENT_ID.into(), time_ms: 98_000, wheels_lost: 1, abandoned: false }));
        let joined_ev = e2e.event(FIRST_EVENT_ID).unwrap();
        assert_eq!(joined_ev.racer("me").unwrap().shot_image.as_deref(), Some(png.as_str()));
        assert_eq!(joined_ev.racer("me").unwrap().attempt_log.last().unwrap().replay_text.as_deref(), Some("JOINED REPLAY"));
        // A competitor's shot uses the presenter's camera, not their own pick.
        assert_eq!(joined_ev.photo.cam, 0);
        assert_eq!(joined_ev.racer("me").unwrap().shot.as_ref().unwrap().cam, 0);
        assert_eq!(e2e.draft.time_ms, draft_before.time_ms);
        assert_eq!(e2e.draft.title, draft_before.title);
        assert_eq!(e2e.draft.photo_image, draft_before.photo_image);
    }

    #[test]
    fn events_keep_shared_rule_snapshots_through_save_edit_and_copy() {
        use crate::race_conditions::RaceConditions;
        use crate::settings::{Physics, Settings};
        let settings = Settings { physics: Physics::Cp4, difficulty: 2, loose_wheels: true, ..Default::default() };
        let conditions = RaceConditions::from_settings(&settings, Physics::Cp4, 2, None);
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("Sam");
        data.new_draft();
        data.draft.title = "RULES SNAPSHOT".into();
        data.draft.conditions = conditions.clone();
        data.finish_draft_run(99_000, 0);
        let id = data.save_draft("Sam", 5_000).expect("timed draft saves");
        let ev = data.event(&id).unwrap().clone();
        assert_eq!(ev.conditions, conditions);
        assert_eq!(ev.conditions.physics(), Some(Physics::Cp4));
        assert_eq!(ev.conditions.difficulty(), Some(2));
        assert_eq!(ev.conditions.rules().get("looseWheels"), Some(&serde_json::json!(true)));
        // Editing with an empty draft snapshot keeps the event's original conditions.
        data.new_draft();
        data.draft.title = "RULES EDITED".into();
        data.draft.time_ms = Some(98_000);
        data.draft.edit_id = Some(id.clone());
        data.save_draft("Sam", 6_000);
        assert_eq!(data.event(&id).unwrap().conditions, conditions);
        // Copying restores the snapshot into the draft.
        let mut copy = MudroomData::default();
        copy.player_id = "me".into();
        copy.events = data.events.clone();
        assert!(copy.copy_event(&id));
        assert_eq!(copy.draft.conditions, conditions);
        // An older event JSON without conditions still reads (empty snapshot).
        let mut json = serde_json::to_value(&ev).unwrap();
        json.as_object_mut().unwrap().remove("conditions");
        let old: MudroomEvent = serde_json::from_value(json).unwrap();
        assert!(old.conditions.is_empty());
    }

    #[test]
    fn wall_orders_posters_by_latest_modification() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("Sam");
        assert_eq!(data.events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["scrapyard", "heights", "canyon", "farmroad", "excavation"]);
        assert_eq!(data.event("scrapyard").unwrap().updated_ms, data.event("scrapyard").unwrap().created_ms);
        // Create two timed events: newest modified is first.
        data.new_draft();
        data.draft.title = "FIRST EVENT".into();
        data.finish_draft_run(99_000, 0);
        let first = data.save_draft("Sam", 2_000_000).unwrap();
        assert_eq!(data.events[0].id, first);
        data.new_draft();
        data.draft.title = "SECOND EVENT".into();
        data.finish_draft_run(98_000, 0);
        let second = data.save_draft("Sam", 2_000_100).unwrap();
        assert_eq!(data.events.iter().map(|e| e.id.as_str()).take(2).collect::<Vec<_>>(), [second.as_str(), first.as_str()]);
        // Editing the older event moves it back to the front.
        assert!(data.copy_event(&first));
        data.draft.title = "FIRST EVENT EDITED".into();
        data.save_draft("Sam", 2_000_200);
        assert_eq!(data.events[0].id, first, "latest modification first, not creation");
        assert_eq!(data.event(&first).unwrap().updated_ms, 2_000_200);
        assert_eq!(data.event(&second).unwrap().created_ms, 2_000_100);
        // A race attempt on an older fixture also brings its poster forward.
        data.record_event_run("excavation", "Sam", 97_000, 0);
        assert_eq!(data.events[0].id, "excavation", "an attempt is a modification");
        // Older saved JSON without updatedMs falls back to creation time.
        let mut old = serde_json::to_value(data.event("canyon").unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("updatedMs");
        old["createdMs"] = serde_json::json!(1_000_002);
        let old: MudroomEvent = serde_json::from_value(old).unwrap();
        assert_eq!(old.updated_ms, 0);
        assert_eq!(old.modified_ms(), 1_000_002);
    }

    #[test]
    fn a_slower_attempt_keeps_the_better_time_and_photo() {
        let png1 = Some("data:image/png;base64,AAAA".to_string());
        let png2 = Some("data:image/png;base64,BBBB".to_string());
        // Draft: first run sets the time and photo; a slower GO AGAIN keeps both (until a new photo is chosen).
        let mut draft = MudroomData::default();
        draft.player_id = "me".into();
        draft.ensure_seeded("Sam");
        draft.new_draft();
        let pending = MudroomPendingRace { kind: "draft".into(), event_id: String::new() };
        let first = draft.apply_run(&pending, "Sam", 99_000, 1, png1.clone(), Some("FAST".into()), Some("BIGFOOT.TRK".into()), 1);
        assert_eq!(first, "TIME SET · 01:39.00");
        assert_eq!(draft.draft.photo_image, png1);
        let kept = draft.kept_photo_choice(&pending, 101_000).expect("slower run keeps the stored photo option");
        assert_eq!(kept.image, "data:image/png;base64,AAAA");
        assert_eq!(kept.camera, 1);
        assert_eq!(kept.time_ms, 99_000);
        assert!(draft.kept_photo_choice(&pending, 98_000).is_none(), "a faster run replaces the photo");
        let slower = draft.apply_run(&pending, "Sam", 101_000, 4, png2.clone(), Some("SLOW".into()), Some("BIGFOOT.TRK".into()), 2);
        assert_eq!(slower, "NOT FASTER");
        assert_eq!(draft.draft.time_ms, Some(99_000), "the better time stays");
        assert_eq!(draft.draft.wheels_lost, 1, "and its wheels lost");
        assert_eq!(draft.draft.runs, 2);
        assert_eq!(draft.draft.photo_image, png1, "the best run's screenshot stays by default");
        assert_eq!(draft.draft.cam, 1, "and its camera");
        assert_eq!(draft.draft.attempt_log.last().unwrap().time_ms, 101_000);
        // Choosing a new shot still replaces the stored photo if the player wants it.
        draft.choose_photo(2, "data:image/png;base64,BBBB".into());
        assert_eq!(draft.draft.photo_image, png2);
        // Event attempt: same protection for the best time and the better run's screenshot.
        let mut ev = MudroomData::default();
        ev.player_id = "me".into();
        ev.ensure_seeded("Sam");
        ev.set_photo(FIRST_EVENT_ID, png1.clone());
        let before = ev.event(FIRST_EVENT_ID).unwrap().racer("me").unwrap().best_ms;
        let pending = MudroomPendingRace { kind: "event".into(), event_id: FIRST_EVENT_ID.into() };
        let kept = ev.kept_photo_choice(&pending, 105_000).expect("slower event run keeps the stored photo option");
        assert_eq!(kept.image, "data:image/png;base64,AAAA");
        assert_eq!(kept.time_ms, before);
        assert!(ev.kept_photo_choice(&pending, 95_000).is_none(), "a faster event run replaces the photo");
        let toast = ev.apply_run(&pending, "Sam", 105_000, 3, png2.clone(), None, None, 2);
        assert_eq!(toast, "NOT FASTER");
        let racer = ev.event(FIRST_EVENT_ID).unwrap().racer("me").unwrap();
        assert_eq!(racer.best_ms, before, "the better event time stays");
        assert_eq!(racer.shot_image, png1, "the better run's screenshot stays");
        assert_eq!(racer.attempt_log.last().unwrap().time_ms, 105_000);
        assert_eq!(racer.attempt_log.last().unwrap().shot_image, None);
        // Picking a new screenshot explicitly still updates it.
        ev.choose_photo(2, "data:image/png;base64,BBBB".into());
        assert_eq!(ev.event(FIRST_EVENT_ID).unwrap().racer("me").unwrap().shot_image, png2);
    }

    #[test]
    fn full_render_photos_default_to_the_old_4x3_crop_and_racecam_tightens_it() {
        // A 16:9 full-render capture: the old screenshot was its central 4:3 area (480 of 640 wide, full height).
        let c = default_photo_crop(640.0, 360.0, 4.0 / 3.0, 0);
        assert!((c[0] - 80.0).abs() < 0.01 && c[1].abs() < 0.01 && (c[2] - 480.0).abs() < 0.01 && (c[3] - 360.0).abs() < 0.01, "{c:?}");
        // The 2:1 poster hero covered that 4:3 area: full width, central 240 rows.
        let h = default_photo_crop(640.0, 360.0, 2.0, 0);
        assert!((h[0] - 80.0).abs() < 0.01 && (h[1] - 60.0).abs() < 0.01 && (h[2] - 480.0).abs() < 0.01 && (h[3] - 240.0).abs() < 0.01, "{h:?}");
        // RaceCam is 1.3x tighter around the center.
        let r = default_photo_crop(640.0, 360.0, 4.0 / 3.0, RACE_CAM_INDEX);
        assert!((r[2] - 480.0 / RACE_CAM_ZOOM).abs() < 0.01 && (r[3] - 360.0 / RACE_CAM_ZOOM).abs() < 0.01, "{r:?}");
        assert!((r[0] + r[2] / 2.0 - 320.0).abs() < 0.01 && (r[1] + r[3] / 2.0 - 180.0).abs() < 0.01);
        // A legacy 4:3 screenshot already carries its crop: only the target-aspect cover crop happens (no cam zoom).
        let legacy = default_photo_crop(480.0, 360.0, 2.0, RACE_CAM_INDEX);
        assert!((legacy[0]).abs() < 0.01 && (legacy[1] - 60.0).abs() < 0.01 && (legacy[2] - 480.0).abs() < 0.01 && (legacy[3] - 240.0).abs() < 0.01, "{legacy:?}");
    }

    #[test]
    fn photo_zoom_is_saved_on_the_draft_and_event_and_clamped() {
        let mut d = MudroomData::default();
        d.player_id = "me".into();
        d.ensure_seeded("Sam");
        d.new_draft();
        d.finish_draft_run(99_000, 0);
        d.open = MudroomOpen::Make;
        d.set_photo_zoom(1.75);
        assert_eq!(d.draft.zoom, 1.75);
        assert_eq!(d.draft.shot().zoom, 1.75);
        let id = d.save_draft("Sam", 5_000).expect("saved");
        assert_eq!(d.event(&id).unwrap().photo.zoom, 1.75);
        assert_eq!(d.event(&id).unwrap().racers[0].shot.as_ref().unwrap().zoom, 1.75);
        // Reopening/choosing another shot keeps the zoom; an improved run resets it to default.
        d.open = MudroomOpen::Detail { id: id.clone() };
        d.set_photo_zoom(0.75);
        assert_eq!(d.event(&id).unwrap().photo.zoom, 0.75);
        d.choose_photo(1, "data:image/png;base64,AAAA".into());
        assert_eq!(d.event(&id).unwrap().photo.zoom, 0.75);
        assert_eq!(d.event(&id).unwrap().photo.cam, 1);
        d.set_photo_zoom(99.0);
        assert_eq!(d.event(&id).unwrap().photo.zoom, PHOTO_ZOOM_MAX);
        let pending = MudroomPendingRace { kind: "draft".into(), event_id: String::new() };
        d.new_draft();
        d.set_photo_zoom(2.0);
        d.apply_run(&pending, "Sam", 98_000, 0, Some("data:image/png;base64,BBBB".into()), None, None, 0);
        assert_eq!(d.draft.zoom, 1.0, "a fresh improved screenshot starts at the default zoom");
        assert_eq!(clamp_photo_zoom(f32::NAN), 1.0);
    }

    #[test]
    fn photo_zoom_crop_keeps_default_and_zooms_out_to_full_frame_cover() {
        let r = 2.0;
        let old = photo_zoom_crop(640.0, 360.0, r, 0, 1.0);
        let def = default_photo_crop(640.0, 360.0, r, 0);
        assert!((old[0] - def[0]).abs() < 0.01 && (old[1] - def[1]).abs() < 0.01 && (old[2] - def[2]).abs() < 0.01 && (old[3] - def[3]).abs() < 0.01);
        let out = photo_zoom_crop(640.0, 360.0, r, 0, 0.5);
        assert!((out[2] - 640.0).abs() < 0.01 && (out[3] - 320.0).abs() < 0.01, "never wider than whole-frame cover: {out:?}");
        let close = photo_zoom_crop(640.0, 360.0, r, 0, 2.0);
        assert!(close[2] < old[2] && (close[2] - old[2] / 2.0).abs() < 0.01);
    }

    #[test]
    fn posters_put_three_thumbnails_then_four_under_the_big_photo() {
        let cells = lineup_cells(8);
        assert_eq!(cells.len(), 7, "7 lineup pictures for 8 trucks");
        let top_y = cells[0][1];
        let bottom_y = cells[3][1];
        assert!(cells[..3].iter().all(|c| (c[1] - top_y).abs() < 0.01), "3 on the first row");
        assert!(cells[3..].iter().all(|c| (c[1] - bottom_y).abs() < 0.01 && c[1] > top_y), "4 on the last row");
        assert!(cells[0][2] > cells[3][2], "the row of 3 is larger than the row of 4");
        assert!((cells[6][0] + cells[6][2] - (LINEUP_X + LINEUP_W)).abs() < 0.01, "4-row spans the poster width");
        assert_eq!(lineup_cells(6).len(), 5, "1 big + 3 + 2 for 6 trucks");
        assert_eq!(lineup_cells(4).len(), 3, "1 big + 3 for 4 trucks");
    }

    #[test]
    fn racing_a_new_event_saves_it_by_default_and_keeps_updating_it() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("SAM");
        data.new_draft();
        let png1 = Some("data:image/png;base64,AAAA".to_string());
        let png2 = Some("data:image/png;base64,BBBB".to_string());
        let pending = MudroomPendingRace { kind: "draft".into(), event_id: String::new() };
        data.apply_run(&pending, "Sam", 99_000, 1, png1.clone(), Some("REPLAY 1".into()), Some("BIGFOOT.TRK".into()), 1);
        assert_eq!(data.open, MudroomOpen::Make);
        let id = data.save_draft("Sam", 5_000).expect("a timed draft saves locally");
        assert_eq!(data.open, MudroomOpen::Make, "the host stays on the big poster editor");
        assert_eq!(data.draft.edit_id.as_deref(), Some(id.as_str()));
        assert!(data.request_post.is_none(), "saving stays local until Share is clicked");
        let ev = data.event(&id).unwrap().clone();
        assert_eq!(ev.title, "MUDROOM EVENT", "a blank title gets a default so the event is not lost");
        assert!(ev.local);
        assert_eq!(ev.host_name, "Sam");
        assert_eq!(ev.best_ms(), 99_000);
        assert_eq!(ev.photo.cam, 1);
        assert_eq!(ev.photo_image.as_deref(), Some("data:image/png;base64,AAAA"));
        assert_eq!(ev.racers.len(), 1);
        assert_eq!(ev.racers[0].attempt_log.len(), 1);
        assert_eq!(ev.racers[0].attempt_log[0].time_ms, 99_000);

        // An unnamed/titled edit and another race update that same event: no duplicate wall entry, no Post click.
        data.draft.title = "SUNDAY SUNDAY".into();
        data.save_draft("Sam", 5_500);
        let n = data.events.len();
        data.apply_run(&pending, "Sam", 97_000, 0, png2.clone(), Some("REPLAY 2".into()), Some("BIGFOOT.TRK".into()), 2);
        let id2 = data.save_draft("Sam", 6_000).unwrap();
        assert_eq!(id2, id);
        assert_eq!(data.events.len(), n);
        let ev = data.event(&id).unwrap();
        assert_eq!(ev.title, "SUNDAY SUNDAY");
        assert_eq!(ev.best_ms(), 97_000);
        assert_eq!(ev.photo.cam, 2);
        assert_eq!(ev.photo_image.as_deref(), Some("data:image/png;base64,BBBB"));
        assert_eq!(ev.racers[0].attempts, 2);
        assert_eq!(ev.racers[0].attempt_log.len(), 2);
        assert_eq!(ev.ghost_replay.as_deref(), Some("REPLAY 2"));

        // Racer lineup additions stay on the saved event when the host edits its text/settings/photo.
        data.event_mut(&id).unwrap().racers.push(MudroomRacer {
            id: "rabbit".into(), name: "Rabbit".into(), best_ms: 98_500, wheels_lost: 0, shot: None,
            attempts: 1, attempt_log: vec![MudroomAttempt { time_ms: 98_500, ..Default::default() }],
            shot_image: None, ghost_replay: None, ghost_truck: None, mine: false,
        });
        data.draft.title = "SUNDAY SUNDAY SUNDAY".into();
        data.draft.slots = 5;
        data.sync_saved_draft("Sam", 6_500);
        let ev = data.event(&id).unwrap();
        assert_eq!(ev.title, "SUNDAY SUNDAY SUNDAY");
        assert_eq!(ev.rules.slots, 5);
        assert_eq!(ev.racers.len(), 2);
        assert_eq!(ev.racers[1].name, "Rabbit");
    }

    #[test]
    fn event_attempts_stay_on_the_event_and_never_seed_a_draft() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("SAM");
        let toast = data.record_event_run(FIRST_EVENT_ID, "SAM", 100_550, 1);
        assert_eq!(toast, "TIME POSTED · 01:40.55");
        assert_eq!(data.open, MudroomOpen::Detail { id: FIRST_EVENT_ID.into() });
        assert_eq!(data.draft.time_ms, None);
        assert_eq!(data.draft.source, "new");
        let row = data.event(FIRST_EVENT_ID).unwrap().racer("me").unwrap();
        assert_eq!(row.attempts, 2);
        assert_eq!(row.best_ms, 100_550);
        assert_eq!(row.wheels_lost, 1);
        assert_eq!(row.attempt_log.len(), 2);
        // A new racer joining an open slot becomes the last slot, still without a draft.
        let mut fresh = MudroomData::default();
        fresh.player_id = "me".into();
        fresh.ensure_seeded("Newbie");
        fresh.player_id = "newbie".into();
        let toast = fresh.record_event_run(FIRST_EVENT_ID, "Newbie", 101_000, 0);
        assert!(toast.is_empty(), "joining an open slot shows no slot toast");
        assert_eq!(fresh.open, MudroomOpen::Detail { id: FIRST_EVENT_ID.into() });
        assert_eq!(fresh.draft.time_ms, None);
        assert_eq!(fresh.event(FIRST_EVENT_ID).unwrap().racer("newbie").unwrap().attempts, 1);
    }

    #[test]
    fn ending_a_race_before_the_finish_eats_an_attempt_and_keeps_all_attempts() {
        // Draft: two abandoned attempts spend a two-attempt limit without setting a time.
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("SAM");
        data.new_draft();
        data.draft.attempts = 2;
        data.draft.title = "ABANDONED DRAFT".into();
        let toast = data.apply_abandon(&MudroomPendingRace { kind: "draft".into(), event_id: String::new() }, "SAM");
        assert_eq!(toast, "RACE ENDED EARLY · ATTEMPT USED");
        assert_eq!(data.draft.runs, 1);
        assert!(data.draft.can_run());
        assert!(data.draft.attempt_log.last().unwrap().abandoned);
        data.apply_abandon(&MudroomPendingRace { kind: "draft".into(), event_id: String::new() }, "SAM");
        assert_eq!(data.draft.runs, 2);
        assert!(!data.draft.can_run());
        assert_eq!(data.draft.race_again_label(), "OUT OF ATTEMPTS");
        assert_eq!(data.draft.time_ms, None);

        // Existing racer on an event: a DNF spends an attempt, keeps the best time, and is logged.
        let mut ev = MudroomData::default();
        ev.player_id = "me".into();
        ev.ensure_seeded("SAM");
        let before = ev.event(FIRST_EVENT_ID).unwrap().racer("me").unwrap().clone();
        assert_eq!(before.best_ms, 101_200);
        let toast = ev.apply_abandon(&MudroomPendingRace { kind: "event".into(), event_id: FIRST_EVENT_ID.into() }, "SAM");
        assert_eq!(toast, "RACE ENDED EARLY · ATTEMPT USED");
        assert_eq!(ev.open, MudroomOpen::Detail { id: FIRST_EVENT_ID.into() });
        assert_eq!(ev.request_attempt, Some(MudroomAttemptRequest { event_id: FIRST_EVENT_ID.into(), time_ms: 0, wheels_lost: 0, abandoned: true }));
        let me = ev.event(FIRST_EVENT_ID).unwrap().racer("me").unwrap();
        assert_eq!(me.attempts, 2);
        assert_eq!(me.best_ms, 101_200);
        assert_eq!(me.attempt_log.len(), 2);
        assert!(me.attempt_log[1].abandoned);

        // A new racer who bails on their first try still has one attempt spent and shows DNF.
        let mut fresh = MudroomData::default();
        fresh.player_id = "me".into();
        fresh.ensure_seeded("Newbie");
        fresh.player_id = "newbie".into();
        fresh.apply_abandon(&MudroomPendingRace { kind: "event".into(), event_id: "canyon".into() }, "Newbie");
        let row = fresh.event("canyon").unwrap().racer("newbie").expect("logged rival");
        assert_eq!(row.attempts, 1);
        assert_eq!(row.best_ms, 0);
        assert!(!row.has_time());
        assert_eq!(row.time_text(), "DNF");
        assert!(row.attempt_log[0].abandoned);

        // Several finished attempts are all kept; only the best time is the racer's summary.
        let mut multi = MudroomData::default();
        multi.player_id = "me".into();
        multi.ensure_seeded("SAM");
        multi.record_event_run("canyon", "SAM", 105_000, 2);
        multi.set_racer_replay("canyon", Some("SLOW REPLAY".into()), Some("BIGFOOT.TRK".into()));
        multi.record_event_run("canyon", "SAM", 98_000, 1);
        multi.set_racer_replay("canyon", Some("FAST REPLAY".into()), Some("BIGFOOT.TRK".into()));
        let me = multi.event("canyon").unwrap().racer("me").unwrap();
        assert_eq!(me.attempts, 4);
        assert_eq!(me.best_ms, 98_000);
        assert_eq!(me.attempt_log.len(), 4);
        assert_eq!(me.attempt_log[2].time_ms, 105_000);
        assert_eq!(me.attempt_log[2].replay_text.as_deref(), Some("SLOW REPLAY"));
        assert_eq!(me.attempt_log[3].time_ms, 98_000);
        assert_eq!(me.attempt_log[3].replay_text.as_deref(), Some("FAST REPLAY"));
    }

    #[test]
    fn conditions_use_the_races_screen_weather_names_and_round_trip_to_weather_numbers() {
        use crate::weather::{weather_name, WEATHER_NAMES};
        assert_eq!(CONDITIONS.len(), WEATHER_NAMES.len());
        for (i, (cond, name)) in CONDITIONS.iter().zip(WEATHER_NAMES.iter()).enumerate() {
            assert_eq!(weather_index(cond), i as u32, "{cond} -> {i}");
            assert_eq!(weather_name(weather_index(cond) as i32), *name);
            assert_eq!(clean_condition(&format!("  {}  ", cond.to_lowercase())), *cond);
        }
        assert_eq!(clean_condition("Snow"), "SNOW");
        assert_eq!(weather_index("Snow"), 5);
        assert_eq!(clean_condition("Storm"), "RAIN", "a legacy Storm condition means Rain");
        assert_eq!(weather_index("storm"), 4);
        assert_eq!(clean_condition("unknown weather"), "CLEAR");
        let snow = MudroomRules { condition: "SNOW".into(), ..Default::default() };
        assert_eq!(snow.settings_line(), "8 Trucks · 1 Lap · 3 Attempts · Soft Ghost · Snow");
        let dusk = MudroomRules { condition: "DUSK".into(), ..Default::default() };
        assert_eq!(dusk.settings_line(), "8 Trucks · 1 Lap · 3 Attempts · Soft Ghost · Dusk");
    }

    #[test]
    fn only_known_events_survive_a_private_server_wall() {
        let mut data = MudroomData::default();
        data.remember_ref("scrapyard");
        let all = fixtures("Sam", "sam");
        data.merge_wall(all);
        assert_eq!(data.events.len(), 1, "server wall only contributes the event the client knows");
        assert_eq!(data.events[0].id, "scrapyard");
        assert!(data.known.contains(&"scrapyard-showdown".to_string()), "merge records the known slug too");
        // Posting an own event counts as knowing it.
        data.new_draft();
        data.draft.title = "MY PRIVATE EVENT".into();
        data.finish_draft_run(99_000, 0);
        let id = data.save_draft("Sam", 5_000).expect("saved draft");
        assert!(data.known.iter().any(|k| k == &id), "own saved event is known");
        assert!(data.known.iter().any(|k| k == &data.draft.title.to_lowercase().replace(' ', "-")));
    }

    #[test]
    fn forgetting_an_event_removes_it_from_the_wall_and_known_refs() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("Sam");
        data.remember_ref("scrapyard");
        data.open = MudroomOpen::Detail { id: "scrapyard".into() };
        let removed = data.forget_event("scrapyard").expect("removed");
        assert_eq!(removed.id, "scrapyard");
        assert!(data.event("scrapyard").is_none());
        assert!(!data.known.iter().any(|k| k == "scrapyard" || k == "scrapyard-showdown"));
        assert_eq!(data.open, MudroomOpen::Wall);
    }

    #[test]
    fn an_unchanged_editor_does_not_unshare_a_posted_event() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("Sam");
        data.new_draft();
        data.draft.title = "SHARED EVENT".into();
        data.finish_draft_run(99_000, 0);
        let id = data.save_draft("Sam", 1_000).unwrap();
        let mut posted = data.event(&id).unwrap().clone();
        posted.id = "e-confirmed".into();
        data.replace_posted(&id, posted);
        assert_eq!(data.draft.edit_id.as_deref(), Some("e-confirmed"));
        assert!(!data.event("e-confirmed").unwrap().local);
        // Leaving/closing the editor without changing anything keeps it shared and not local again.
        assert_eq!(data.save_draft("Sam", 2_000).as_deref(), Some("e-confirmed"));
        assert!(!data.event("e-confirmed").unwrap().local, "an unchanged draft must not be re-saved locally");
        // An actual edit still becomes a local unsynced change until Share uploads it again.
        data.draft.title = "CHANGED EVENT".into();
        data.sync_saved_draft("Sam", 3_000);
        assert!(data.event("e-confirmed").unwrap().local, "an edit waits for Share");
        assert_eq!(data.event("e-confirmed").unwrap().title, "CHANGED EVENT");
    }

    #[test]
    fn an_event_is_shared_only_after_the_server_confirms_it() {
        // Stock wall fixtures are local starters, not shared events.
        let mut data = MudroomData::default();
        data.ensure_seeded("Sam");
        assert!(data.events.iter().all(|e| e.local), "seeded fixtures carry no SHARED state");
        // Saved state from an old build without `local` is treated as local, not shared.
        let raw = serde_json::to_value(&data.events[0]).unwrap();
        let mut raw = raw.as_object().unwrap().clone();
        raw.remove("local");
        let old: MudroomEvent = serde_json::from_value(serde_json::Value::Object(raw)).unwrap();
        assert!(old.local, "a missing local field defaults to local until the server confirms it");
        // A server wall answer confirms only the events the server actually returned.
        data.remember_ref("scrapyard");
        let mut returned = fixtures("Sam", "sam").remove(0);
        assert!(returned.local);
        returned.local = true;
        data.merge_wall(vec![returned]);
        assert!(!data.event("scrapyard").unwrap().local, "a server-returned event is shared");
        assert!(data.event("heights").unwrap().local, "unreturned fixtures stay local");
        // A draft stays local; only the server's posted copy is shared.
        data.new_draft();
        data.draft.title = "FRESH EVENT".into();
        data.finish_draft_run(99_000, 0);
        let id = data.save_draft("Sam", 5_000).expect("draft saved locally");
        assert!(data.event(&id).unwrap().local);
        let mut server = data.event(&id).unwrap().clone();
        server.id = "e-confirmed".into();
        server.local = true; // even a minimal server JSON without `local` is confirmed by arrival
        data.replace_posted(&id, server);
        assert!(data.event(&id).is_none());
        assert!(!data.event("e-confirmed").unwrap().local);
    }

    #[test]
    fn a_cancelled_server_event_keeps_its_mark_on_the_wall() {
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.ensure_seeded("Sam");
        data.remember_event("scrapyard", "scrapyard-showdown");
        let mut events = data.events.clone();
        events[0].cancelled = true;
        data.merge_wall(events);
        let ev = data.event("scrapyard").unwrap();
        assert!(ev.cancelled);
        assert!(ev.host().is_some());
    }

    #[test]
    fn hard_firm_and_elastic_permutations_are_ghost_rules_and_keep_their_names_through_a_draft() {
        let hard = MudroomRules { ghost: "HARD".into(), ..Default::default() }.clamped();
        assert_eq!(hard.ghost, "hard");
        assert_eq!(hard.settings_line(), "8 Trucks · 1 Lap · 3 Attempts · Hard Ghost · Clear");
        let firm = MudroomRules { ghost: "FIRM".into(), ..Default::default() }.clamped();
        assert_eq!(firm.ghost, "firm");
        assert_eq!(firm.settings_line(), "8 Trucks · 1 Lap · 3 Attempts · Firm Ghost · Clear");
        let elastic = MudroomRules { ghost: "ELASTIC".into(), ..Default::default() }.clamped();
        assert_eq!(elastic.ghost, "elastic_soft", "plain ELASTIC from older drafts becomes Elastic Soft");
        assert_eq!(elastic.settings_line(), "8 Trucks · 1 Lap · 3 Attempts · Elastic Soft Ghost · Clear");
        assert_eq!(GHOSTS, ["soft", "hard", "firm", "elastic_soft", "elastic_hard", "elastic_firm"]);
        for (raw, canonical, line) in [
            ("Elastic Soft", "elastic_soft", "Elastic Soft Ghost"),
            ("ELASTIC-HARD", "elastic_hard", "Elastic Hard Ghost"),
            (" elastic firm ", "elastic_firm", "Elastic Firm Ghost"),
        ] {
            let r = MudroomRules { ghost: raw.into(), ..Default::default() }.clamped();
            assert_eq!(r.ghost, canonical);
            assert_eq!(r.settings_line(), format!("8 Trucks · 1 Lap · 3 Attempts · {line} · Clear"));
        }
        assert!(!ghost_is_solid("soft") && !ghost_is_firm("soft") && !ghost_is_elastic("soft"));
        assert!(ghost_is_solid("hard") && !ghost_is_firm("hard") && !ghost_is_elastic("hard"));
        assert!(ghost_is_solid("firm") && ghost_is_firm("firm") && !ghost_is_elastic("firm"));
        assert!(!ghost_is_solid("elastic_soft") && !ghost_is_firm("elastic_soft") && ghost_is_elastic("elastic_soft"));
        assert!(ghost_is_solid("elastic_hard") && !ghost_is_firm("elastic_hard") && ghost_is_elastic("elastic_hard"));
        assert!(ghost_is_solid("elastic_firm") && ghost_is_firm("elastic_firm") && ghost_is_elastic("elastic_firm"));
        // Unknown ghost names (including the old working name) fall back to soft; there is no pack alias.
        assert_eq!(MudroomRules { ghost: "pack".into(), ..Default::default() }.clamped().ghost, "soft");
        assert_eq!(MudroomRules { ghost: "turbo".into(), ..Default::default() }.clamped().ghost, "soft");
        let mut data = MudroomData::default();
        data.player_id = "me".into();
        data.new_draft();
        for mode in GHOSTS {
            data.draft.ghost = mode.into();
            assert_eq!(data.draft.rules().ghost, mode);
        }
    }
}
