//! Mudroom Events (OMC only): the cinder-block wall of async multiplayer event flyers, an event's page, the flyer
//! editor (both flows of `FLOWS.md`) and the posted page. The art pack (`MUDROOM.POD` in `assets/mudroom`) supplies the
//! wall, blank sheet, ghost and status badges, New Event plate and Mudroom key; live data is drawn here: the track
//! picture (stock track preview or a painted fallback), title, presenter with split, time to beat or best time, settings, and the lineup with
//! drawn helmet portraits and open slots.

use super::Screen;
use crate::bitmap::context::{Art, GhostRaceParams, GhostRaceRun, MenuAction, MenuContext, RaceRequest};
use crate::bitmap::menus::{modal_box, Nav};
use crate::bitmap::nav::{Dir, NavPress, Rect};
use crate::bitmap::stage::{frame, Bar, BarAction, FrameSpec};
use crate::bitmap::ui::{Align, ButtonStyle, FontKind, Key, Skin, Ui, PRESS_SOUND};
use omc_rules::catalog::Catalog;
use omc_rules::mudroom::*;
use omc_rules::settings::WeatherChoice;

const WALL_CLIP: Rect = [0.0, 112.0, 640.0, 298.0];
const SHEET_W: f32 = 228.0;
const SHEET_H: f32 = 310.0;
/// The wall's flyers are drawn a touch smaller so the row ends above the shared bottom bar (which starts at y=410).
const WALL_SCALE: f32 = 0.94;
const WALL_TOP: f32 = 118.0;
const WALL_SHEET_W: f32 = SHEET_W * WALL_SCALE;
const WALL_SHEET_H: f32 = SHEET_H * WALL_SCALE;
const PITCH: f32 = 219.0;

const INK: [u8; 4] = [27, 23, 20, 255];
const PAPER: [u8; 4] = [239, 227, 200, 255];
const DARK_RED: [u8; 4] = [168, 58, 20, 255];
const MUTED_INK: [u8; 4] = [92, 76, 58, 255];
const GOLD: [u8; 4] = [242, 183, 5, 255];
/// The one big poster layout used by every zoomed Mudroom view (event page, editor and posted page): the sheet fills
/// the stage height on the right, with the inputs on the left over the wall between the title and the boots. The wall
/// flyers are the only other poster size.
const BIG_X: f32 = BIG_POSTER_X;
const BIG_Y: f32 = BIG_POSTER_Y;
const BIG_SCALE: f32 = BIG_POSTER_SCALE;
/// The left-hand input column between the title/logo, boots and poster.
const PANEL_X: f32 = 4.0;
const PANEL_Y: f32 = 120.0;
const PANEL_W: f32 = 142.0;
/// The original classic menu GO button's spot (also used by the Mudroom action key).
const GO_RECT: Rect = [508.0, 410.0, 115.0, 40.0];
/// Back sits on the same bottom row as GO and the menu keys; it closes the photo chooser or returns to the wall.
const BACK_RECT: Rect = [9.0, 410.0, 115.0, 40.0];
/// Share sits just above GO on the event page (and at the bottom-right action spot on the posted page).
const SHARE_RECT: Rect = [508.0, 342.0, 115.0, 40.0];
/// Small upper-right rectangular action key (far from Share/GO): the presenter's Cancel/Uncancel Event toggle,
/// or Discard Poster for any event shown to this player.
const EVENT_ACTION_RECT: Rect = [520.0, 68.0, 112.0, 26.0];
/// Under the toggle on the presenter's own cancelled poster: remove it from this client's wall.
const EVENT_DISCARD_RECT: Rect = [520.0, 100.0, 112.0, 26.0];
/// The photo chooser's big panel across the top of the screen, layered over the poster's small hero photo, above
/// the lower-right Continue key. It shows one large photo at the aspect ratio of the poster slot it fills, with
/// the previous/next arrows to its left and right.
const PICKER_TOP: f32 = 10.0;
const PICKER_PAD: f32 = 6.0;
const PICKER_HEADER_H: f32 = 16.0;
const PICKER_MAX_W: f32 = 484.0;
const PICKER_MAX_H: f32 = 256.0;
const PICKER_BTN_W: f32 = 64.0;
const PICKER_ZOOM_H: f32 = 32.0;
/// The previous/next rectangle buttons are compact (not stretched full-height art).
const PICKER_ARROW_H: f32 = 48.0;
const PICKER_BTN_GAP: f32 = 8.0;
const PICKER_COLUMN_GAP: f32 = 6.0;
/// Gap between the big magnified view and the source photo still visible on the poster below it.
const PICKER_SOURCE_GAP: f32 = 20.0;
const PICKER_YELLOW: [u8; 4] = [242, 183, 5, 255];
const PICKER_BLACK: [u8; 4] = [10, 9, 8, 255];
const PICKER_TRAPEZOID: [u8; 4] = [22, 20, 18, 238];
/// Effective zoom (relative to covering the frame with the whole image) is clamped to this range: below 1 would
/// show dark matting, so zooming out stops at the whole render area filling the frame.
const PHOTO_EFFECTIVE_MAX: f32 = 8.0;

#[derive(Debug, Clone, PartialEq)]
enum View {
    Wall,
    Detail(String),
    Make,
    Posted(String),
}

/// An event-page discard waiting for confirmation (removes the poster from this client's wall only).
#[derive(Debug, Clone, PartialEq)]
struct EventAction {
    id: String,
}

pub struct Mudroom {
    view: View,
    wall_scroll: f32,
    toast: Option<(String, f64)>,
    /// Momentary Share tag text (Link Copied) shown on top of the Share key for a few seconds.
    share_tag: Option<(String, f64)>,
    confirm: Option<EventAction>,
    /// Photo-chooser zoom (1.0 = the old 4:3 default; saved on the draft/event photo as it changes).
    photo_zoom: f32,
    /// The chooser's current candidate index (one photo is shown at a time).
    photo_index: usize,
    /// The chooser was open on the previous frame (loads the saved photo zoom when it opens).
    picker_active: bool,
}

impl Default for Mudroom {
    fn default() -> Mudroom {
        Mudroom { view: View::Wall, wall_scroll: 0.0, toast: None, share_tag: None, confirm: None, photo_zoom: 1.0, photo_index: 0, picker_active: false }
    }
}

impl Mudroom {
    pub fn new(ctx: &mut MenuContext) -> Mudroom {
        let name = player_name(ctx);
        let pending_toast = ctx.data.mudroom.toast.take();
        let mud = &mut ctx.data.mudroom;
        mud.sync_identity(&name);
        mud.ensure_seeded(&name);
        // The post-race photo picker must keep the local racer/photo changes from apply_run; a wall refresh would
        // replace that event with the server copy before the chosen photo and attempt are sent.
        mud.refresh = !mud.photo_editing;
        let mut m = Mudroom::default();
        if let Some(t) = pending_toast {
            m.toast = Some((t, ctx.now_ms));
        }
        m.view = match &mud.open {
            MudroomOpen::Wall => View::Wall,
            MudroomOpen::Detail { id } => View::Detail(id.clone()),
            MudroomOpen::Make => View::Make,
            MudroomOpen::Posted { id } => View::Posted(id.clone()),
        };
        // The poster parity tool's static reference: the same event JSON the renderer pipeline renders.
        if let Ok(path) = std::env::var("OMC_POSTER_PARITY_FILE") {
            if let Ok(raw) = std::fs::read_to_string(path) {
                if let Ok(ev) = serde_json::from_str::<MudroomEvent>(&raw) {
                    let id = ev.id.clone();
                    let mud = &mut ctx.data.mudroom;
                    mud.events = vec![ev];
                    mud.seeded = true;
                    mud.open = MudroomOpen::Detail { id: id.clone() };
                    m.view = View::Detail(id);
                    return m;
                }
            }
        }
        // A dev check for screenshots (`OMC_MUDROOM_VIEW=detail:scrapyard|make|make-time|posted`).
        if let Ok(v) = std::env::var("OMC_MUDROOM_VIEW") {
            let mud = &mut ctx.data.mudroom;
            if let Some(id) = v.strip_prefix("detail:") {
                mud.open = MudroomOpen::Detail { id: id.to_string() };
                m.view = View::Detail(id.to_string());
            } else if v == "make" {
                mud.new_draft();
                m.view = View::Make;
            } else if v == "make-time" {
                mud.new_draft();
                mud.draft.title = "BLOCK PARTY BRAWL".into();
                mud.draft.slots = 5;
                mud.draft.attempts = 2;
                mud.draft.laps = 20;
                mud.draft.track = "SIDEWINDER CANYON".into();
                mud.draft.condition = "SNOW".into();
                mud.finish_draft_run(101_200, 2);
                m.view = View::Make;
            } else if v == "posted" || v == "posted-photo" {
                mud.new_draft();
                mud.draft.title = "SUNDAY SUNDAY SUNDAY".into();
                mud.draft.pos = 0.86;
                mud.draft.cam = 1;
                if v == "posted-photo" {
                    mud.draft.title = "REPLAY PHOTO EVENT".into();
                    mud.draft.photo_image = std::env::var("OMC_MUDROOM_PHOTO").ok();
                    mud.draft.ghost_replay = Some("MTM2REPLAY 1 photo test".into());
                    mud.draft.ghost_truck = Some("BIGFOOT.TRK".into());
                    if std::env::var_os("OMC_MUDROOM_PICKER").is_some() {
                        if let Some(image) = mud.draft.photo_image.clone() {
                            mud.photo_choices = (0..12)
                                .map(|i| MudroomPhotoChoice { camera: i % 3, time_ms: 1_000 + i as u32 * 500, image: image.clone() })
                                .collect();
                            mud.photo_editing = true;
                        }
                    }
                }
                mud.finish_draft_run(99_900, 0);
                if let Some(id) = mud.post_draft(&name, now_unix_ms()) {
                    m.view = View::Posted(id);
                }
            }
        }
        // A wall with no events at all (a server with an empty wall) still shows the blank New Event plate.
        m
    }

    fn set_view(&mut self, ctx: &mut MenuContext, view: View) {
        if ctx.data.mudroom.photo_editing {
            // Leaving an open chooser (Escape/Back) still persists the photo chosen in memory.
            ctx.data.dirty.mudroom = true;
        }
        ctx.data.mudroom.photo_editing = false;
        self.photo_zoom = 1.0;
        self.photo_index = 0;
        self.picker_active = false;
        // Leaving the editor with a recorded time saves the event (and any edits) before switching away.
        if self.view == View::Make && ctx.data.mudroom.draft.has_time() {
            let name = player_name(ctx);
            ctx.data.mudroom.save_draft(&name, now_unix_ms());
            ctx.data.dirty.mudroom = true;
        }
        ctx.data.mudroom.open = match &view {
            View::Wall => MudroomOpen::Wall,
            View::Detail(id) => MudroomOpen::Detail { id: id.clone() },
            View::Make => MudroomOpen::Make,
            View::Posted(id) => MudroomOpen::Posted { id: id.clone() },
        };
        self.view = view;
    }

    fn toast(&mut self, text: impl Into<String>, now: f64) {
        self.toast = Some((text.into(), now));
    }

    fn draw_toast(&self, ui: &mut Ui, now: f64) {
        let Some((text, at)) = &self.toast else { return };
        if now - at > 3200.0 {
            return;
        }
        let font = FontKind::ArialPx(11, true);
        let w = (ui.text_width(font, text) + 24.0).min(600.0);
        let r = [(640.0 - w) / 2.0, 446.0, w, 22.0];
        ui.round_box(r, 5.0, 1.0, [10, 14, 18, 240], [10, 14, 18, 240], GOLD, None);
        ui.text_in(font, r, text, [255, 255, 255, 255], Align::Centre);
    }

    /// The lower-left button under the boots is always a back action: it returns to the wall (or closes the photo
    /// picker if it is somehow still open).
    fn back_button(&mut self, ui: &mut Ui, ctx: &mut MenuContext) {
        let (style, sheet) = if ui.skin == Skin::Classic {
            (ButtonStyle::ClassicBlank { go: false }, ctx.art.ui_image("GOVALBTN"))
        } else {
            (ButtonStyle::Bar { current: false, go: false, primary: false }, None)
        };
        if ui.button_art("mudroom.back", BACK_RECT, "Back", style, true, "STARTOFF", sheet.as_ref()) {
            commit_title_edit(ui, ctx);
            if ctx.data.mudroom.photo_editing {
                self.close_photo_picker(ui, ctx);
            } else {
                self.set_view(ctx, View::Wall);
            }
        }
    }

    /// The lower-right button while picking a photo: confirms the choice and closes the photo picker.
    fn continue_button(&mut self, ui: &mut Ui, ctx: &mut MenuContext) {
        let pressed = if ui.skin == Skin::Classic {
            let sheet = ctx.art.ui_image("GOVALBTN");
            ui.button_art("mudroom.continue", GO_RECT, "Continue", ButtonStyle::ClassicBlank { go: false }, true, "STARTOFF", sheet.as_ref())
        } else {
            ui.button_art("mudroom.continue", GO_RECT, "Continue", ButtonStyle::Bar { current: false, go: false, primary: false }, true, "STARTOFF", None)
        };
        if pressed {
            self.close_photo_picker(ui, ctx);
        }
    }

    fn close_photo_picker(&mut self, ui: &Ui, ctx: &mut MenuContext) {
        commit_title_edit(ui, ctx);
        if matches!(ctx.data.mudroom.open, MudroomOpen::Make) && ctx.data.mudroom.draft.has_time() {
            let name = player_name(ctx);
            ctx.data.mudroom.save_draft(&name, now_unix_ms());
        }
        ctx.data.mudroom.photo_editing = false;
        self.picker_active = false;
        ctx.data.dirty.mudroom = true;
    }

    /// The silver Share key: with a connected server, local events are uploaded and their new server link copied;
    /// already-shared events copy their link directly. One little status line sits above it: the status tag when
    /// connected, or the single-line connect prompt when offline.
    fn share_button(
        &mut self, ui: &mut Ui, ctx: &mut MenuContext, key: &str, rect: Rect, event_id: Option<&str>, slug: Option<&str>, local: bool,
    ) {
        let server = ctx.data.mudroom.server.trim().to_string();
        let connected = !server.is_empty() && ctx.data.mudroom.online == Some(true);
        let posting = local && (ctx.data.mudroom.request_post.is_some() || ctx.data.mudroom.status == "POSTING…");
        let flash = self.share_tag.as_ref().filter(|(_, until)| ctx.now_ms < *until).map(|(text, _)| text.clone());
        if !connected {
            let font = FontKind::ArialPx(7, true);
            let text = "Connect to a Mudroom server to share";
            let w = ui.text_width(font, text);
            let x = (rect[0] + (rect[2] - w) / 2.0).clamp(4.0, 636.0 - w).round();
            let y = (rect[1] - ui.line_height(font) - 3.0).round();
            ui.text_shadowed(font, x, y, text, [255, 244, 216, 255], crate::bitmap::ui::HARD_SHADOW);
        } else {
            let (tag, copied) = if let Some(t) = flash {
                (t, true)
            } else if posting {
                ("SHARING…".to_string(), false)
            } else if !local {
                ("SHARED".to_string(), false)
            } else {
                (String::new(), false)
            };
            if !tag.is_empty() {
                draw_share_status_tag(ui, rect, &tag, copied);
            }
        }
        let enabled = connected && event_id.is_some() && slug.is_some() && !posting;
        if silver_button(ui, ctx, key, rect, "Share", enabled, "STARTOFF") {
            if let (Some(id), Some(slug)) = (event_id, slug) {
                if local {
                    ctx.data.mudroom.request_post = Some(MudroomPostRequest { event_id: id.to_string(), share: true });
                    ctx.data.dirty.mudroom = true;
                    self.share_tag = None;
                } else {
                    self.share(ctx, slug);
                }
            }
        }
    }

    fn share(&mut self, ctx: &mut MenuContext, slug: &str) {
        let base = server_base(&ctx.data.mudroom.server);
        // A fresh query value on every click keeps Discord and browser link previews from reusing a cached embed.
        let url = format!("{base}/e/{slug}?v={}", now_unix_ms());
        ctx.actions.push(MenuAction::CopyText(url));
        self.share_tag = Some(("Link Copied".into(), ctx.now_ms + 3200.0));
    }
}

fn player_name(ctx: &MenuContext) -> String {
    let n = ctx.data.profiles.current_driver().name.trim().to_string();
    if n.is_empty() { "Driver".into() } else { n }
}

fn server_base(server: &str) -> String {
    let s = server.trim().trim_end_matches('/');
    if s.is_empty() { DEFAULT_SERVER.to_string() } else { s.to_string() }
}

fn server_host(server: &str) -> String {
    let s = server.trim().trim_end_matches('/');
    let s = s.strip_prefix("http://").or_else(|| s.strip_prefix("https://")).unwrap_or(s);
    s.to_string()
}

/// Attempts-left wording for a finite limit (or unlimited).
fn attempts_left_text(limit: i32, used: u32) -> String {
    if limit < 0 {
        "Unlimited Attempts".to_string()
    } else {
        let left = (limit - used as i32).max(0);
        format!("{left} Attempt{} Left", if left == 1 { "" } else { "s" })
    }
}

/// The attempts-left line just above the lower-right GO key.
fn draw_attempts_left(ui: &mut Ui, text: &str) {
    let font = FontKind::ArialPx(11, true);
    let w = ui.text_width(font, text);
    let y = GO_RECT[1] - ui.line_height(font) - 2.0;
    ui.text_shadowed(font, (GO_RECT[0] + (GO_RECT[2] - w) / 2.0).round(), y, text, [255, 250, 232, 255], crate::bitmap::ui::HARD_SHADOW);
}

fn text_center(ui: &mut Ui, font: FontKind, cx: f32, y: f32, text: &str, color: [u8; 4]) -> f32 {
    let w = ui.text_width(font, text);
    ui.text_clipped(font, (cx - w / 2.0).round(), y, text, color, None);
    w
}

/// Commits the event-name box's uncommitted text into the draft before leaving the editor (a Back press can arrive
/// before the field's blur is drawn).
fn commit_title_edit(ui: &Ui, ctx: &mut MenuContext) {
    if let Some(typed) = ui.editing_text("mudroom.title") {
        let title = draft_title(typed);
        if ctx.data.mudroom.draft.title != title {
            ctx.data.mudroom.draft.title = title;
            ctx.data.dirty.mudroom = true;
        }
    }
}

fn fit_font(ui: &Ui, text: &str, max_w: f32, start: u8, min: u8, bold: bool) -> u8 {
    let mut px = start;
    while px > min && ui.text_width(FontKind::ArialPx(px, bold), text) > max_w {
        px -= 1;
    }
    px
}

/// A racer's accent colour from their name (helmet portrait, card background).
fn accent(name: &str) -> [u8; 3] {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    const PALETTE: [[u8; 3]; 8] = [[205, 58, 48], [242, 183, 5], [98, 72, 190], [48, 150, 96], [214, 120, 36], [50, 132, 205], [196, 62, 138], [120, 120, 130]];
    PALETTE[(h as usize) % PALETTE.len()]
}

fn tint_of(condition: &str) -> Option<[u8; 4]> {
    match clean_condition(condition).as_str() {
        "CLOUDY" => Some([120, 145, 160, 70]),
        "DUSK" => Some([26, 30, 74, 84]),
        "FOGGY" => Some([150, 156, 160, 90]),
        "DENSE FOG" => Some([176, 180, 182, 140]),
        "RAIN" => Some([24, 32, 44, 110]),
        "SNOW" => Some([210, 216, 224, 80]),
        "NIGHT" => Some([0, 0, 0, 110]),
        "PITCH BLACK" => Some([0, 0, 0, 180]),
        _ => None,
    }
}

/// The painted fallback landscape for a hero photo when the install has no track preview picture.
fn draw_landscape(ui: &mut Ui, r: Rect, condition: &str, seed: usize) {
    let [x, y, w, h] = r;
    let cond = clean_condition(condition);
    let sky = match cond.as_str() {
        "DUSK" => [92, 62, 110, 255],
        "CLOUDY" => [118, 146, 168, 255],
        "FOGGY" => [150, 156, 160, 255],
        "DENSE FOG" => [176, 180, 182, 255],
        "RAIN" => [58, 66, 78, 255],
        "SNOW" => [150, 160, 175, 255],
        "NIGHT" => [30, 34, 48, 255],
        "PITCH BLACK" => [8, 9, 14, 255],
        _ => [116, 178, 220, 255],
    };
    ui.fill(r, sky);
    let daylight = matches!(cond.as_str(), "CLEAR" | "CLOUDY" | "DUSK");
    ui.fill([x, y + h * 0.42, w, h * 0.58], [sky[0].saturating_add(22), sky[1].saturating_add(18), sky[2].saturating_add(10), 255]);
    if matches!(cond.as_str(), "DUSK") {
        ui.fill([x + w * 0.62, y + h * 0.34, w * 0.16, h * 0.16], [250, 190, 90, 255]);
    } else if daylight {
        ui.fill([x + w * 0.70, y + h * 0.14, w * 0.12, h * 0.12], [255, 236, 170, 220]);
    }
    // Hills.
    let hill = [(60 + (seed * 37) % 120) as u8 + 46, (110 + (seed * 13) % 40) as u8, 52u8, 255u8];
    for i in 0..5 {
        let hw = w * 0.28;
        let hx = x + w * (i as f32 * 0.24) - w * 0.08;
        let hy = y + h * 0.42 - (8.0 + ((i * 7 + seed * 3) % 16) as f32);
        ui.fill([hx, hy, hw, h * 0.22], hill);
    }
    // Ground, a dirt road, and a ramp shape.
    ui.fill([x, y + h * 0.62, w, h * 0.38], [74, 104, 56, 255]);
    ui.fill([x, y + h * 0.80, w, h * 0.20], [116, 86, 54, 255]);
    ui.fill([x + w * 0.24, y + h * 0.58, w * 0.28, h * 0.10], [152, 116, 74, 255]);
    ui.fill([x + w * 0.44, y + h * 0.50, w * 0.16, h * 0.18], [166, 128, 82, 255]);
    if matches!(cond.as_str(), "RAIN" | "SNOW") {
        for i in 0..10 {
            let rx = x + w * (i as f32 + 0.3) / 10.0;
            ui.fill([rx, y + h * 0.08, 1.0, h * 0.30], [210, 220, 230, 90]);
        }
    }
}

fn draw_photo(ui: &mut Ui, art: &mut dyn Art, catalog: &Catalog, r: Rect, shot: &MudroomShot, rules: &MudroomRules, smooth: bool, zoom: f32) {
    let old_clip = ui.clip_push(r);
    let stem = {
        let file = rules.resolved_track_file();
        catalog
            .track(&file)
            .and_then(|t| omc_rules::menu_data::track_preview_bmp(Some(t)).map(String::from))
            .unwrap_or_else(|| rules.resolved_track_stem())
    };
    let img = art.track_picture(&stem);
    let mut real = false;
    if let Some(img) = img {
        real = true;
        // Cover the frame, defaulting to the old 4:3 (and RaceCam) crop and zooming only at/above full frame cover.
        let z = photo_effective_zoom(img.width as f32, img.height.max(1) as f32, r, shot.cam, zoom);
        let dst = zoom_destination(img.width as f32, img.height.max(1) as f32, r, z);
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], dst, smooth);
    } else {
        draw_landscape(ui, r, &shot.condition, (rules.track.len() + shot.cam as usize) % 7);
    }
    if let Some(t) = tint_of(&shot.condition) {
        ui.fill(r, t);
    }
    if !real {
        // A simple truck silhouette over the painted fallback's scene.
        let truck = [22, 22, 28, 220];
        let (tx, ty) = (r[0] + r[2] * (0.18 + shot.pos * 0.46), r[1] + r[3] * 0.46);
        let (tw, th) = (r[2] * 0.24, r[3] * 0.20);
        ui.fill([tx, ty, tw, th * 0.62], truck);
        ui.fill([tx + tw * 0.18, ty - th * 0.38, tw * 0.46, th * 0.42], truck);
        ui.fill([tx, ty + th * 0.62, tw * 0.22, th * 0.38], truck);
        ui.fill([tx + tw * 0.78, ty + th * 0.62, tw * 0.22, th * 0.38], truck);
        ui.fill([tx + tw * 0.08, ty + th * 0.18, tw * 0.20, th * 0.16], [240, 220, 150, 255]);
    }
    ui.clip_pop(old_clip);
}

fn draw_badge_tag(ui: &mut Ui, art: &mut dyn Art, r: Rect, full: bool) {
    let name = if full { "EFULLBTN" } else { "EOPENBTN" };
    if let Some(img) = art.ui_image(name) {
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], r, true);
    } else {
        let bg = if full { [176, 34, 34, 255] } else { [242, 205, 32, 255] };
        ui.fill(r, bg);
        ui.frame_rect(r, [20, 20, 20, 255]);
        ui.text_in(FontKind::ArialPx(9, true), r, if full { "EVENT FULL" } else { "OPEN EVENT" }, [20, 20, 20, 255], Align::Centre);
    }
}

fn draw_ghost_badge(ui: &mut Ui, art: &mut dyn Art, r: Rect) {
    if let Some(img) = art.ui_image("GHSTBTN") {
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], r, true);
    } else {
        ui.fill(r, [246, 214, 36, 255]);
        ui.frame_rect(r, [24, 24, 24, 255]);
        let f = FontKind::ArialPx(8, true);
        text_center(ui, f, r[0] + r[2] / 2.0, r[1] + r[3] * 0.22, "RACE", INK);
        text_center(ui, f, r[0] + r[2] / 2.0, r[1] + r[3] * 0.42, "THE", INK);
        text_center(ui, f, r[0] + r[2] / 2.0, r[1] + r[3] * 0.62, "GHOST", INK);
    }
}

/// The photo of a lineup racer: a drawn helmet portrait over their race shot colours.
fn draw_helmet(ui: &mut Ui, r: Rect, name: &str, shot: Option<&MudroomShot>, dark: bool) {
    let a = accent(name);
    let bg = if dark { [18, 18, 22, 255] } else { [32, 30, 28, 255] };
    ui.fill(r, bg);
    if let Some(s) = shot {
        let c = match clean_condition(&s.condition).as_str() {
            "CLOUDY" => [86, 104, 118, 255],
            "DUSK" => [62, 42, 78, 255],
            "FOGGY" => [120, 124, 128, 255],
            "DENSE FOG" => [144, 148, 150, 255],
            "RAIN" => [44, 52, 64, 255],
            "SNOW" => [120, 132, 148, 255],
            "NIGHT" => [24, 28, 42, 255],
            "PITCH BLACK" => [8, 9, 14, 255],
            _ => [84, 124, 150, 255],
        };
        ui.fill(r, c);
        let t = tint_of(&s.condition);
        if let Some(t) = t {
            ui.fill(r, t);
        }
    }
    // Helmet dome and visor.
    let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] * 0.52);
    let rad = r[3].min(r[2]) * 0.34;
    let steps = 10;
    for i in 0..steps {
        let t = i as f32 / 10.0;
        let half = rad * (1.0 - (t * 2.0 - 1.0).powi(2)).max(0.0).sqrt();
        let y = cy - rad + t * rad * 2.0;
        let color = [a[0].saturating_add((t * 30.0) as u8), a[1], a[2], 255];
        ui.fill([cx - half, y, half * 2.0, rad * 2.0 / 10.0 + 0.6], color);
    }
    // Visor: a dark band and a highlight stripe.
    ui.fill([cx - rad * 0.78, cy - rad * 0.20, rad * 1.56, rad * 0.34], [20, 24, 34, 255]);
    ui.fill([cx - rad * 0.55, cy - rad * 0.28, rad * 0.9, rad * 0.10], [230, 238, 248, 180]);
    // Racing stripe.
    ui.fill([cx - rad * 0.10, cy - rad * 0.95, rad * 0.20, rad * 0.70], [250, 250, 250, 220]);
}

/// Where a whole image of `img_w` x `img_h` lands to cover `r` at `zoom` (>= 1 = cover, above 1 = zoomed into
/// the centre), clipped to `r` when drawn.
fn zoom_destination(img_w: f32, img_h: f32, r: Rect, zoom: f32) -> Rect {
    let zoom = zoom.clamp(1.0, PHOTO_EFFECTIVE_MAX);
    let scale = (r[2] / img_w.max(1.0)).max(r[3] / img_h.max(1.0)) * zoom;
    let (w, h) = (img_w * scale, img_h * scale);
    [r[0] + (r[2] - w) / 2.0, r[1] + (r[3] - h) / 2.0, w, h]
}

/// The photo chooser's user zoom (1 = the old centered 4:3 default) as an effective whole-image cover zoom for
/// this target: full render-area photos zoom down to the whole frame covering the rect (never dark matting), while
/// legacy 4:3 screenshots use their whole frame already.
fn photo_effective_zoom(img_w: f32, img_h: f32, r: Rect, camera: u8, user_zoom: f32) -> f32 {
    let target = r[2] / r[3].max(1.0);
    let crop = default_photo_crop(img_w, img_h, target, camera);
    let crop_scale = (r[2] / crop[2].max(1.0)).max(r[3] / crop[3].max(1.0));
    let cover_scale = (r[2] / img_w.max(1.0)).max(r[3] / img_h.max(1.0));
    let baseline = crop_scale / cover_scale.max(0.0001);
    (baseline * user_zoom).clamp(1.0, PHOTO_EFFECTIVE_MAX)
}

fn draw_image_zoom(ui: &mut Ui, img: &crate::bitmap::draw::Image, r: Rect, smooth: bool, user_zoom: f32, camera: u8) {
    let old = ui.clip_push(r);
    let z = photo_effective_zoom(img.width as f32, img.height.max(1) as f32, r, camera, user_zoom);
    let dst = zoom_destination(img.width as f32, img.height.max(1) as f32, r, z);
    ui.image(img, [0.0, 0.0, img.width as f32, img.height as f32], dst, smooth);
    ui.clip_pop(old);
}

/// Where the one-at-a-time photo chooser and its controls sit for a poster slot of `slot_aspect` (width / height).
struct PickerLayout {
    panel: Rect,
    header: Rect,
    /// The yellow rectangle around just the big photo.
    frame: Rect,
    preview: Rect,
    /// The compact rectangular left/right arrow buttons flanking the photo, with the zoom buttons beneath them.
    prev: Rect,
    next: Rect,
    zoom_out: Rect,
    zoom_in: Rect,
}

fn picker_layout(slot_aspect: f32) -> PickerLayout {
    let aspect = if slot_aspect.is_finite() { slot_aspect.clamp(0.3, 4.0) } else { 4.0 / 3.0 };
    let preview_w = PICKER_MAX_W.min(PICKER_MAX_H * aspect).max(24.0);
    let preview_h = (preview_w / aspect).max(24.0);
    let side_w = PICKER_BTN_W + PICKER_COLUMN_GAP;
    let content_w = preview_w + side_w * 2.0;
    let panel_w = content_w + PICKER_PAD * 2.0;
    let panel_x = ((640.0 - panel_w) / 2.0).max(0.0);
    let header_y = PICKER_TOP + PICKER_PAD;
    let header = [panel_x + PICKER_PAD, header_y, content_w, PICKER_HEADER_H];
    let body_top = header_y + PICKER_HEADER_H + 4.0;
    let left_x = panel_x + PICKER_PAD;
    let preview_x = left_x + side_w;
    let right_x = preview_x + preview_w + PICKER_COLUMN_GAP;
    let preview = [preview_x, body_top, preview_w, preview_h];
    let frame = [preview_x - 2.0, body_top - 2.0, preview_w + 4.0, preview_h + 4.0];
    let zoom_y = body_top + preview_h - PICKER_ZOOM_H;
    let arrow_y = body_top + ((preview_h - PICKER_ZOOM_H - PICKER_BTN_GAP - PICKER_ARROW_H).max(0.0) / 2.0).round();
    let prev = [left_x, arrow_y, PICKER_BTN_W, PICKER_ARROW_H];
    let next = [right_x, arrow_y, PICKER_BTN_W, PICKER_ARROW_H];
    let zoom_out = [left_x, zoom_y, PICKER_BTN_W, PICKER_ZOOM_H];
    let zoom_in = [right_x, zoom_y, PICKER_BTN_W, PICKER_ZOOM_H];
    let panel = [panel_x, PICKER_TOP, panel_w, preview_h + PICKER_PAD * 2.0 + PICKER_HEADER_H + 4.0];
    PickerLayout { panel, header, frame, preview, prev, next, zoom_out, zoom_in }
}

/// The big poster's hero photo rectangle on the stage (where wheel scrolling zooms the chosen photo).
fn big_hero_rect() -> Rect {
    let lx = |v: f32| BIG_X + v * BIG_SCALE;
    let ly = |v: f32| BIG_Y + v * BIG_SCALE;
    [lx(12.0), ly(22.0), 203.0 * BIG_SCALE, 102.0 * BIG_SCALE]
}

/// The poster rectangle a player's photo fills in the current view: the hero photo for the draft/host, or the
/// player's own lineup picture cell for a non-presenter racer (with the aspect ratio of the event's slot layout).
fn slot_photo_rect(view: &View, mud: &MudroomData) -> Option<Rect> {
    match view {
        View::Make => Some(big_hero_rect()),
        View::Detail(id) | View::Posted(id) => {
            let ev = mud.event(id)?;
            let pid = mud.player_id.as_str();
            if ev.host_id == pid {
                return Some(big_hero_rect());
            }
            let i = ev.racers.iter().position(|r| r.id == pid)?;
            if i == 0 {
                return Some(big_hero_rect());
            }
            let cell = *lineup_cells(ev.rules.slots.clamp(2, 8)).get(i - 1)?;
            let pic = lineup_picture(cell);
            Some([BIG_X + pic[0] * BIG_SCALE, BIG_Y + pic[1] * BIG_SCALE, pic[2] * BIG_SCALE, pic[3] * BIG_SCALE])
        }
        View::Wall => None,
    }
}

/// How far the big poster slides down while the photo chooser is open, so the source photo on the poster stays
/// visible beneath the magnified view with room for the yellow connector lines.
fn picker_poster_shift(view: &View, mud: &MudroomData) -> f32 {
    if !mud.photo_editing || mud.photo_choices.is_empty() {
        return 0.0;
    }
    let Some(slot) = slot_photo_rect(view, mud) else { return 0.0 };
    let lay = picker_layout(slot[2] / slot[3].max(1.0));
    (lay.panel[1] + lay.panel[3] + PICKER_SOURCE_GAP - slot[1]).max(0.0)
}

/// Where the source photo sits on the poster while the chooser is open (the poster is shifted down for it).
fn picker_source_rect(view: &View, mud: &MudroomData) -> Option<Rect> {
    let mut r = slot_photo_rect(view, mud)?;
    r[1] += picker_poster_shift(view, mud);
    Some(r)
}

fn outline_rect(ui: &mut Ui, r: Rect, t: f32, color: [u8; 4]) {
    let [x, y, w, h] = r;
    ui.fill([x, y, w, t], color);
    ui.fill([x, y + h - t, w, t], color);
    ui.fill([x, y, t, h], color);
    ui.fill([x + w - t, y, t, h], color);
}

fn draw_yellow_line(ui: &mut Ui, a: [f32; 2], b: [f32; 2], thickness: f32, color: [u8; 4]) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.01 {
        return;
    }
    let cx = (a[0] + b[0]) / 2.0;
    let cy = (a[1] + b[1]) / 2.0;
    ui.fill_rotated([cx - len / 2.0, cy - thickness / 2.0, len, thickness], color, dy.atan2(dx));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrapezoidStyle {
    Dark,
    Yellow,
    Stripes,
}

fn picker_trapezoid_style() -> TrapezoidStyle {
    match std::env::var("OMC_MUDROOM_TRAPEZOID").ok().as_deref() {
        Some("yellow") => TrapezoidStyle::Yellow,
        Some("stripes") => TrapezoidStyle::Stripes,
        _ => TrapezoidStyle::Dark,
    }
}

/// A trapezoid between the outer box's bottom edge and the source photo's top edge, with the connector lines
/// running along its slanted sides.
fn line_x_at_y(a: [f32; 2], b: [f32; 2], y: f32) -> f32 {
    let dy = b[1] - a[1];
    if dy.abs() < 0.001 {
        a[0]
    } else {
        a[0] + (b[0] - a[0]) * ((y - a[1]) / dy)
    }
}

fn draw_trapezoid(ui: &mut Ui, top_l: [f32; 2], top_r: [f32; 2], bot_r: [f32; 2], bot_l: [f32; 2], style: TrapezoidStyle) {
    let (y0, y1) = (top_l[1], bot_l[1]);
    if (y1 - y0).abs() < 0.01 {
        return;
    }
    let y_min = y0.min(y1);
    let y_max = y0.max(y1);
    let row = y_min.floor() as i32;
    let end = y_max.ceil() as i32;
    for rowi in row..end {
        let y = (rowi as f32).max(y_min);
        let row_h = ((rowi + 1) as f32).min(y_max) - y;
        if row_h <= 0.0 {
            continue;
        }
        let f = ((y + row_h / 2.0 - y0) / (y1 - y0)).clamp(0.0, 1.0);
        let xl = top_l[0] + (bot_l[0] - top_l[0]) * f;
        let xr = top_r[0] + (bot_r[0] - top_r[0]) * f;
        if xr <= xl {
            continue;
        }
        let color = match style {
            TrapezoidStyle::Dark => PICKER_TRAPEZOID,
            TrapezoidStyle::Yellow => PICKER_YELLOW,
            TrapezoidStyle::Stripes => {
                if ((rowi - row) / 4) % 2 == 0 {
                    PICKER_YELLOW
                } else {
                    PICKER_BLACK
                }
            }
        };
        ui.fill([xl, y, xr - xl, row_h], color);
    }
}

/// The photo currently stored for the player in the current view (draft photo, racer lineup shot, or host hero).
fn picker_photo<'a>(view: &View, mud: &'a MudroomData) -> Option<&'a str> {
    match view {
        View::Make => mud.draft.photo_image.as_deref(),
        View::Detail(id) | View::Posted(id) => {
            let ev = mud.event(id)?;
            let pid = mud.player_id.as_str();
            ev.racers
                .iter()
                .find(|r| r.id == pid)
                .and_then(|r| r.shot_image.as_deref())
                .or_else(|| if ev.host_id == pid { ev.photo_image.as_deref() } else { None })
        }
        View::Wall => None,
    }
}

fn draw_picker_tooltip(ui: &mut Ui, anchor: Rect, text: &str) {
    let font = FontKind::ArialPx(8, true);
    let w = ui.text_width(font, text) + 12.0;
    let h = ui.line_height(font) + 6.0;
    let x = (anchor[0] + anchor[2] / 2.0 - w / 2.0).clamp(2.0, 638.0 - w);
    let y = (anchor[1] - h - 3.0).max(2.0);
    ui.round_box([x, y, w, h], 3.0, 1.0, [16, 14, 12, 245], [10, 9, 8, 250], PICKER_YELLOW, None);
    text_center(ui, font, x + w / 2.0, (y + (h - ui.line_height(font)) / 2.0).round(), text, [255, 246, 222, 255]);
}

/// The draft/event title as typed: upper-case and at most 24 characters (the server and poster rule).
fn draft_title(raw: &str) -> String {
    raw.to_uppercase().chars().take(24).collect()
}

struct SheetRacer<'a> {
    id: &'a str,
    name: &'a str,
    best_ms: u32,
    /// Attempts spent (the poster marks the fastest "Fastest" once every truck has used all attempts).
    attempts: u32,
    shot: Option<&'a MudroomShot>,
    /// The photo captured from that racer's replay (a PNG data URL).
    shot_image: Option<&'a str>,
}

struct Sheet<'a> {
    title: &'a str,
    host_name: &'a str,
    rules: &'a MudroomRules,
    photo: &'a MudroomShot,
    has_photo: bool,
    time_ms: Option<u32>,
    /// The presenter's replay photo (data URL), shown instead of the drawn track picture when present.
    photo_image: Option<&'a str>,
    /// The host cancelled the event: draw the CANCELLED stamp over the poster.
    cancelled: bool,
    /// Local-only event (not uploaded to the Mudroom server yet) vs a server-shared event.
    local: bool,
    /// Everyone in event order (host first).
    racers: Vec<SheetRacer<'a>>,
}

impl<'a> Sheet<'a> {
    fn from_event(e: &'a MudroomEvent) -> Sheet<'a> {
        Sheet {
            title: &e.title,
            host_name: &e.host_name,
            rules: &e.rules,
            photo: &e.photo,
            has_photo: true,
            time_ms: Some(e.best_ms()),
            photo_image: e.photo_image.as_deref(),
            cancelled: e.cancelled,
            local: e.local,
            racers: e
                .racers
                .iter()
                .map(|r| SheetRacer {
                    id: &r.id,
                    name: &r.name,
                    best_ms: r.best_ms,
                    attempts: r.attempts,
                    shot: r.shot.as_ref(),
                    shot_image: r.shot_image.as_deref(),
                })
                .collect(),
        }
    }

    fn full(&self) -> bool {
        self.racers.len() >= self.rules.slots as usize
    }

    fn attempts_done(&self) -> bool {
        self.rules.attempts_done(self.racers.iter().map(|r| r.attempts))
    }
}

/// A small blue tape-like SHARED tag on a wall flyer's upper-right tape corner, angled along the tape. Local flyers
/// carry no tag; absence of SHARED means local.
fn draw_shared_tape_tag(ui: &mut Ui, center: [f32; 2], w: f32, h: f32, scale: f32) {
    // The PSTRBTN upper-right tape strip slopes about 27.6 degrees down to the right.
    const ANGLE: f32 = 0.482;
    let r = [center[0] - w / 2.0, center[1] - h / 2.0, w, h];
    ui.fill_rotated(r, [16, 56, 132, 230], ANGLE);
    ui.fill_rotated([r[0] + 1.0, r[1] + 1.0, w - 2.0, h - 2.0], [44, 124, 220, 245], ANGLE);
    let font = FontKind::ArialPx((6.5 * scale).round().clamp(6.0, 10.0) as u8, true);
    ui.text_rotated(font, center[0], center[1], "SHARED", [246, 251, 255, 255], ANGLE);
}

/// A small, subtle status tag sitting on top of the Share key (not a button): SHARED / SHARING / Link Copied.
fn draw_share_status_tag(ui: &mut Ui, button: Rect, text: &str, copied: bool) {
    let font = FontKind::ArialPx(8, true);
    let w = (ui.text_width(font, text) + 14.0).min(180.0);
    let h = 15.0;
    let x = (button[0] + (button[2] - w) / 2.0).clamp(4.0, 636.0 - w);
    let y = (button[1] - h - 2.0).max(4.0);
    let (bg, fg, edge) = if copied {
        ([20, 44, 25, 235], [190, 255, 204, 255], [110, 200, 130, 190])
    } else {
        ([18, 30, 42, 225], [210, 232, 252, 255], [110, 150, 190, 170])
    };
    ui.round_box([x, y, w, h], 3.0, 1.0, bg, bg, edge, None);
    text_center(ui, font, x + w / 2.0, y + (h - ui.line_height(font)) / 2.0, text, fg);
}

/// Draws a flyer sheet at `(ox, oy)` scaled by `scale`; `compact` omits lineup times/wheels for the wall summary.
#[allow(clippy::too_many_arguments)]
fn draw_sheet(
    ui: &mut Ui, art: &mut dyn Art, catalog: &Catalog, s: &Sheet, ox: f32, oy: f32, scale: f32, compact: bool, placeholder_title: bool,
    zoom_racer: Option<&str>,
) -> Rect {
    let rect = [ox, oy, SHEET_W * scale, SHEET_H * scale];
    let lx = |v: f32| ox + v * scale;
    let ly = |v: f32| oy + v * scale;
    let fp = |px: f32| (px * scale).round().clamp(6.0, 48.0) as u8;
    // Paper and tape (PSTRBTN), or a code-drawn sheet.
    if let Some(img) = art.ui_image("PSTRBTN") {
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], rect, true);
    } else {
        ui.fill([lx(2.0), ly(4.0), 224.0 * scale, 304.0 * scale], [0, 0, 0, 90]);
        ui.fill(rect, PAPER);
        for (tx, ty, rot) in [(4.0, 4.0, 0.0), (196.0, 4.0, 1.0), (4.0, 286.0, 2.0), (196.0, 286.0, 3.0)] {
            let _ = rot;
            ui.fill([lx(tx), ly(ty), 28.0 * scale, 12.0 * scale], [236, 200, 88, 220]);
        }
    }
    let hero = [lx(12.0), ly(22.0), 203.0 * scale, 102.0 * scale];
    // The zoomed poster photo is the presenter's hero (or the draft's own photo), or for a non-presenter truck its
    // own lineup tile instead of the presenter's top photo.
    let hero_zoom = if zoom_racer.is_none() { s.photo.zoom } else { 1.0 };
    if s.has_photo {
        let replay_photo = s.photo_image.and_then(|data| art.decode_photo(data));
        if let Some(img) = replay_photo.as_ref() {
            draw_image_zoom(ui, img, hero, scale > 1.1, hero_zoom, s.photo.cam);
        } else {
            draw_photo(ui, art, catalog, hero, s.photo, s.rules, scale > 1.1, hero_zoom);
        }
        draw_ghost_badge(ui, art, [lx(12.0), ly(22.0), 50.0 * scale, 45.0 * scale]);
        draw_badge_tag(ui, art, [lx(139.0), ly(21.0), 76.0 * scale, 22.0 * scale], s.full());
    } else {
        ui.fill(hero, [236, 226, 204, 255]);
        let dashed = [170, 150, 120, 255];
        for k in 0..8 {
            let t = k as f32 / 8.0;
            ui.fill([hero[0] + hero[2] * t, hero[1], hero[2] / 16.0, 1.5 * scale], dashed);
            ui.fill([hero[0] + hero[2] * t, hero[1] + hero[3] - 1.5 * scale, hero[2] / 16.0, 1.5 * scale], dashed);
            ui.fill([hero[0], hero[1] + hero[3] * t, 1.5 * scale, hero[3] / 16.0], dashed);
            ui.fill([hero[0] + hero[2] - 1.5 * scale, hero[1] + hero[3] * t, 1.5 * scale, hero[3] / 16.0], dashed);
        }
        text_center(ui, FontKind::ArialPx(fp(13.0), true), hero[0] + hero[2] / 2.0, hero[1] + hero[3] * 0.42, "NO PHOTO YET", [120, 104, 84, 255]);
    }
    // Title (over the flyer under the photo), auto-fitted.
    let title = if s.title.trim().is_empty() {
        if placeholder_title { "EVENT NAME".into() } else { "UNTITLED EVENT".into() }
    } else {
        s.title.trim().to_uppercase()
    };
    let title_color = if s.title.trim().is_empty() && placeholder_title { [150, 132, 106, 255] } else { INK };
    let tpx = fit_font(ui, &title, 204.0 * scale, fp(15.0), fp(7.0), true);
    text_center(ui, FontKind::ArialPx(tpx, true), lx(114.0), ly(126.0), &title, title_color);
    // Presenter line: the host's split in red when they have a time; no "(DNF)" on a fresh poster.
    let attempts_done = s.attempts_done();
    let best_ms = s.time_ms.unwrap_or(0);
    let host_split = s.racers.first().filter(|r| r.best_ms > 0 && best_ms > 0).map(|r| split_text(r.best_ms, best_ms, attempts_done));
    if let Some(host_split) = host_split {
        let prefix = format!("Presented by {} (", s.host_name);
        let suffix = ").";
        let presenter = format!("{prefix}{host_split}{suffix}");
        let ppx = fit_font(ui, &presenter, 204.0 * scale, fp(8.0), 5, true);
        let pfont = FontKind::ArialPx(ppx, true);
        let (wp, ws, wu) = (ui.text_width(pfont, &prefix), ui.text_width(pfont, &host_split), ui.text_width(pfont, suffix));
        let mut x = (lx(114.0) - (wp + ws + wu) / 2.0).round();
        ui.text_clipped(pfont, x, ly(143.0), &prefix, INK, None);
        x += wp;
        ui.text_clipped(pfont, x, ly(143.0), &host_split, DARK_RED, None);
        x += ws;
        ui.text_clipped(pfont, x, ly(143.0), suffix, INK, None);
    } else {
        let presenter = format!("Presented by {}.", s.host_name);
        let ppx = fit_font(ui, &presenter, 204.0 * scale, fp(8.0), 5, true);
        text_center(ui, FontKind::ArialPx(ppx, true), lx(114.0), ly(143.0), &presenter, INK);
    }
    // Rule lines.
    ui.fill([lx(14.0), ly(155.0), 200.0 * scale, 1.0 * scale], [188, 168, 136, 255]);
    ui.text_clipped(
        FontKind::ArialPx(fp(8.0), true),
        lx(16.0),
        ly(158.0),
        if attempts_done { "Best Time" } else { "Time to Beat" },
        INK,
        None,
    );
    let time_text = s.time_ms.map(fmt_time).unwrap_or_else(|| "—".into());
    let tfont = FontKind::ArialPx(fp(12.0), true);
    let tw = ui.text_width(tfont, &time_text);
    ui.text_clipped(tfont, lx(70.0), ly(156.0), &time_text, if s.time_ms.is_some() { DARK_RED } else { MUTED_INK }, None);
    let _ = tw;
    let track = s.rules.track.clone();
    let trpx = fit_font(ui, &track, 86.0 * scale, fp(8.0), fp(6.0), true);
    let trw = ui.text_width(FontKind::ArialPx(trpx, true), &track);
    ui.text_clipped(FontKind::ArialPx(trpx, true), lx(214.0) - trw, ly(158.0), &track, INK, None);
    // Settings line.
    let line = s.rules.settings_line();
    let setpx = fit_font(ui, &line, 200.0 * scale, fp(7.0), fp(5.0), true);
    text_center(ui, FontKind::ArialPx(setpx, true), lx(114.0), ly(171.0), &line, INK);
    ui.fill([lx(14.0), ly(184.0), 200.0 * scale, 1.0 * scale], [188, 168, 136, 255]);
    // Lineup picture tiles: every slot but the presenter's hero is a large thumbnail (3/4 across or 3x2/4x2 grid)
    // with its name and split on a paper caption strip; empty slots are inviting photo placeholders.
    let slots = s.rules.slots.clamp(2, 8);
    let cells = lineup_cells(slots);
    let full = s.full();
    for (i, cell) in cells.iter().enumerate() {
        let pic = lineup_picture(*cell);
        let fh = lineup_footer_h(cell[3]);
        let tile = [lx(cell[0]), ly(cell[1]), cell[2] * scale, cell[3] * scale];
        let image = [lx(pic[0]), ly(pic[1]), pic[2] * scale, pic[3] * scale];
        let footer = [tile[0], tile[1] + image[3], tile[2], fh * scale];
        let wide = cell[2] >= 80.0;
        let tall = cell[3] >= 80.0;
        let racer = s.racers.get(1 + i);
        if let Some(r) = racer {
            let tile_zoom = if zoom_racer.is_some_and(|id| id == r.id) { r.shot.map_or(1.0, |s| s.zoom) } else { 1.0 };
            match r.shot_image.and_then(|data| art.decode_photo(data)) {
                Some(img) => draw_image_zoom(ui, &img, image, scale > 1.1, tile_zoom, r.shot.map_or(0, |s| s.cam)),
                None => draw_helmet(ui, image, r.name, r.shot, false),
            }
            ui.fill(footer, [246, 237, 216, 255]);
            ui.fill([footer[0], footer[1], footer[2], (1.0 * scale).max(1.0)], [188, 168, 136, 255]);
            let split = split_text(r.best_ms, best_ms, attempts_done);
            let npx = fit_font(ui, &r.name, cell[2] * scale - 4.0 * scale, if wide { fp(8.0) } else { fp(7.0) }, 5, true);
            let spx = fit_font(ui, &split, cell[2] * scale - 4.0 * scale, if wide { fp(7.0) } else { fp(6.0) }, 5, true);
            let y_name = if tall { footer[1] + 1.0 * scale } else { footer[1] };
            let y_split = if tall { footer[1] + 9.0 * scale } else { footer[1] + 7.0 * scale };
            text_center_clip(ui, FontKind::ArialPx(npx, true), tile[0] + tile[2] / 2.0, y_name, &r.name, INK, footer);
            text_center_clip(ui, FontKind::ArialPx(spx, true), tile[0] + tile[2] / 2.0, y_split, &split, DARK_RED, footer);
        } else if !full {
            ui.fill(tile, [232, 219, 192, 255]);
            ui.fill(image, [224, 208, 179, 255]);
            ui.fill(footer, [244, 234, 211, 255]);
            // A big plus medallion in the photo window: an empty frame waiting for a racer shot.
            let small = image[2].min(image[3]);
            let rad = (small * 0.17).clamp(5.0 * scale, 16.0 * scale);
            let (cx, cy) = (image[0] + image[2] / 2.0, image[1] + image[3] / 2.0);
            ui.round_box([cx - rad, cy - rad, rad * 2.0, rad * 2.0], rad, 0.0, [203, 185, 156, 255], [203, 185, 156, 255], [203, 185, 156, 255], None);
            let arm = rad * 0.62;
            let th = (rad * 0.28).max(1.5 * scale);
            ui.fill([cx - arm, cy - th / 2.0, arm * 2.0, th], [112, 94, 72, 255]);
            ui.fill([cx - th / 2.0, cy - arm, th, arm * 2.0], [112, 94, 72, 255]);
            let f = FontKind::ArialPx(fit_font(ui, "OPEN SLOT", cell[2] * scale - 4.0 * scale, if wide { fp(7.0) } else { fp(6.0) }, fp(5.0), true), true);
            let lh = ui.line_height(f);
            text_center_clip(ui, f, tile[0] + tile[2] / 2.0, footer[1] + (footer[3] - lh) / 2.0 - 1.0 * scale, "OPEN SLOT", MUTED_INK, footer);
        }
        // Empty slots keep their thin inviting frame; filled racer tiles are frameless.
        if racer.is_none() {
            tile_border(ui, tile, [150, 132, 106, 255], (1.2 * scale).max(1.0));
        }
    }
    if compact && !s.local {
        draw_shared_tape_tag(ui, [lx(210.5), ly(10.6)], 29.0 * scale, 9.5 * scale, scale);
    }
    if s.cancelled {
        let band = [lx(18.0), ly(68.0), 192.0 * scale, 30.0 * scale];
        let pad = 2.0 * scale;
        ui.fill([band[0] - pad, band[1] - pad, band[2] + pad * 2.0, band[3] + pad * 2.0], [246, 228, 200, 255]);
        ui.fill(band, [154, 28, 20, 248]);
        ui.text_in(FontKind::ArialPx(fp(19.0), true), band, "CANCELLED", [255, 246, 232, 255], Align::Centre);
    }
    rect
}

fn tile_border(ui: &mut Ui, r: Rect, color: [u8; 4], t: f32) {
    let [x, y, w, h] = r;
    ui.fill([x, y, w, t], color);
    ui.fill([x, y + h - t, w, t], color);
    ui.fill([x, y, t, h], color);
    ui.fill([x + w - t, y, t, h], color);
}

fn text_center_clip(ui: &mut Ui, font: FontKind, cx: f32, y: f32, text: &str, color: [u8; 4], clip: Rect) -> f32 {
    let w = ui.text_width(font, text);
    ui.text_clipped(font, (cx - w / 2.0).round(), y, text, color, Some(clip));
    w
}

/// The primary Mudroom action at the standard bottom-right GO spot: the original classic menu GO art in classic
/// menus (falling back to the blank steel key if the install lacks it), or the modern stage's GO key otherwise.
fn action_button(ui: &mut Ui, ctx: &mut MenuContext, key: &str, rect: Rect, label: &str, enabled: bool, sound: &'static str) -> bool {
    if ui.skin == Skin::Classic {
        if let Some(sheet) = ctx.art.ui_image("GOBTN") {
            return ui.button_art(key, rect, label, ButtonStyle::AnimatedGo, enabled, sound, Some(&sheet));
        }
        let sheet = ctx.art.ui_image("GCLASBTN");
        return ui.button_art(key, rect, label, ButtonStyle::ClassicBlank { go: false }, enabled, sound, sheet.as_ref());
    }
    ui.button_art(key, rect, label, ButtonStyle::Bar { current: false, go: true, primary: false }, enabled, sound, None)
}

/// A silver key matching the Mudroom page's Back/Continue button in either skin.
fn silver_button(ui: &mut Ui, ctx: &mut MenuContext, key: &str, rect: Rect, label: &str, enabled: bool, sound: &'static str) -> bool {
    if ui.skin == Skin::Classic {
        let sheet = ctx.art.ui_image("GOVALBTN");
        ui.button_art(key, rect, label, ButtonStyle::ClassicBlank { go: false }, enabled, sound, sheet.as_ref())
    } else {
        ui.button_art(key, rect, label, ButtonStyle::Bar { current: false, go: false, primary: false }, enabled, sound, None)
    }
}

/// A compact code-drawn rectangle key for the picker's previous/next arrows and zoom buttons: crisp at any
/// resolution and never a stretched bitmap key.
fn picker_rect_button(ui: &mut Ui, key: &str, rect: Rect, symbol: &str, px: u8, enabled: bool) -> bool {
    let hit = ui.hit_button(key, rect, enabled);
    let hot = enabled && ui.hovered_rect(rect);
    let (top, bottom, edge, fg) = if !enabled {
        ([22, 20, 18, 236], [12, 11, 10, 242], [78, 72, 62, 255], [110, 104, 92, 255])
    } else if hot {
        ([48, 42, 32, 250], [24, 21, 16, 252], [255, 222, 96, 255], [255, 255, 255, 255])
    } else {
        ([27, 24, 20, 246], [14, 12, 10, 250], GOLD, [242, 236, 222, 255])
    };
    ui.round_box(rect, 3.0, 1.5, top, bottom, edge, Some([255, 255, 255, 24]));
    ui.text_in(FontKind::ArialPx(px, true), rect, symbol, fg, Align::Centre);
    hit
}

impl Mudroom {
    /// The wall: art backdrop, New Event plate, scrolling flyer row and the wall's scroll buttons.
    fn wall(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::Main, current: Some(BarAction::Mudroom), go_enabled: false, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        if out.back {
            return Nav::Back;
        }
        let art = out.art;
        if !art {
            // No MUDROOM.POD: a code-drawn block wall so the screen still works.
            ui.fill([0.0, 0.0, 640.0, 480.0], [32, 72, 46, 255]);
            for y in (0..480).step_by(32) {
                for x in (0..640).step_by(64) {
                    let off = if (y / 32) % 2 == 0 { 0.0 } else { 32.0 };
                    ui.fill([x as f32 + off - 32.0, y as f32, 62.0, 30.0], [52, 104, 68, 255]);
                }
            }
            ui.text_shadowed(FontKind::ArialPx(34, true), 18.0, 28.0, "MUDROOM", [255, 236, 190, 255], crate::bitmap::ui::HARD_SHADOW);
            ui.text_shadowed(FontKind::ArialPx(26, true), 60.0, 62.0, "EVENTS", [255, 236, 190, 255], crate::bitmap::ui::HARD_SHADOW);
        }
        let name = player_name(ctx);
        let mud = &mut ctx.data.mudroom;
        mud.sync_identity(&name);
        mud.ensure_seeded(&name);
        let mut open_new = false;
        let mut open_event: Option<String> = None;
        // Scrolling flyer row: the New Event plate scrolls with the posters (inside the row's clip).
        let n = mud.events.len() as f32;
        let max_scroll = (125.0 + (n - 1.0) * PITCH + WALL_SHEET_W - 640.0).max(0.0);
        let wheel = ui.wheel_over(WALL_CLIP);
        if wheel != 0.0 {
            self.wall_scroll += wheel * 64.0;
        }
        let wx = {
            let over = ui.input.pointer.map(|p| ui.map.to_stage(p)).is_some_and(|p| p[0] >= WALL_CLIP[0] && p[0] < WALL_CLIP[0] + WALL_CLIP[2] && p[1] >= WALL_CLIP[1] && p[1] < WALL_CLIP[1] + WALL_CLIP[3]);
            if over && !ui.blocked { ui.input.wheel_x } else { 0.0 }
        };
        if wx != 0.0 {
            // winit's positive horizontal scroll moves the content right (revealing the rows to the left); the
            // wall's posters move right when wall_scroll decreases, so the swipe follows the fingers instead of
            // going backwards.
            self.wall_scroll -= wx * 64.0;
        }
        // Left and right arrow keys step the wall too.
        for k in &ui.input.keys {
            if let Key::Arrow(Dir::Left) = k {
                self.wall_scroll -= PITCH;
            }
            if let Key::Arrow(Dir::Right) = k {
                self.wall_scroll += PITCH;
            }
        }
        self.wall_scroll = self.wall_scroll.clamp(0.0, max_scroll);
        // Scroll arrow buttons register before the flyers, so a poster underneath never swallows their click.
        let arrow_rects: [(&str, Rect, &str, f32); 2] = [
            ("mudroom.scroll.left", [10.0, 374.0, 28.0, 28.0], "‹", -PITCH),
            ("mudroom.scroll.right", [602.0, 374.0, 28.0, 28.0], "›", PITCH),
        ];
        let mut step = 0.0;
        for (key, r, _, delta) in arrow_rects {
            let on = if delta < 0.0 { self.wall_scroll > 0.5 } else { self.wall_scroll < max_scroll - 0.5 };
            if on && ui.hit_button(key, r, true) {
                step += delta;
            }
        }
        if step != 0.0 {
            self.wall_scroll = (self.wall_scroll + step).clamp(0.0, max_scroll);
        }
        ui.clip_to(Some(WALL_CLIP));
        let events = &mud.events;
        // The New Event plate scrolls off to the left with the posters.
        let new_img = ctx.art.ui_image("NEWEVBTN");
        let new_rect: Rect = [7.0 - self.wall_scroll, 127.0, 114.0, 168.0];
        if new_rect[0] + new_rect[2] > WALL_CLIP[0] && new_rect[0] < WALL_CLIP[0] + WALL_CLIP[2] {
            let hx = new_rect[0].max(WALL_CLIP[0]);
            let hw = (new_rect[0] + new_rect[2]).min(WALL_CLIP[0] + WALL_CLIP[2]) - hx;
            let hit = [hx, new_rect[1], hw, new_rect[3]];
            let new_click = if new_img.is_some() {
                ui.button_art_hit("mudroom.new", new_rect, hit, "New Event", ButtonStyle::Hotspot, true, PRESS_SOUND, new_img.as_ref())
            } else {
                ui.round_box(new_rect, 5.0, 2.0, [200, 204, 210, 255], [150, 156, 164, 255], [70, 76, 84, 255], None);
                ui.text_shadowed(FontKind::ArialPx(30, true), new_rect[0] + 41.0, 156.0, "+", [246, 214, 36, 255], crate::bitmap::ui::HARD_SHADOW);
                text_center(ui, FontKind::ArialPx(15, true), new_rect[0] + 57.0, 206.0, "NEW", INK);
                text_center(ui, FontKind::ArialPx(15, true), new_rect[0] + 57.0, 224.0, "EVENT", INK);
                ui.button_art_hit("mudroom.new", new_rect, hit, "New Event", ButtonStyle::Hotspot, true, PRESS_SOUND, None)
            };
            if new_click {
                open_new = true;
            }
        }
        for (i, ev) in events.iter().enumerate() {
            let x = 125.0 + i as f32 * PITCH - self.wall_scroll;
            if x + WALL_SHEET_W < WALL_CLIP[0] || x > WALL_CLIP[0] + WALL_CLIP[2] {
                continue;
            }
            let clipped_x = x.max(WALL_CLIP[0]);
            let clipped_w = (x + WALL_SHEET_W).min(WALL_CLIP[0] + WALL_CLIP[2]) - clipped_x;
            if clipped_w <= 0.0 {
                continue;
            }
            let hit = [clipped_x, WALL_TOP, clipped_w, WALL_SHEET_H];
            let hovered = ui.hovered_rect(hit);
            let sheet = Sheet::from_event(ev);
            draw_sheet(ui, &mut *ctx.art, ctx.catalog, &sheet, x, WALL_TOP, WALL_SCALE, true, false, None);
            if hovered {
                ui.frame_rect([x + 1.0, WALL_TOP + 1.0, WALL_SHEET_W - 2.0, WALL_SHEET_H - 2.0], [255, 222, 96, 200]);
            }
            if ui.hit_button(&format!("mudroom.event.{}", ev.id), hit, true) {
                open_event = Some(ev.id.clone());
            }
        }
        ui.clip_to(None);
        // Scroll arrows' faces (their clicks were taken before the flyers).
        if max_scroll > 0.0 {
            for (key, r, label, delta) in arrow_rects {
                let on = if delta < 0.0 { self.wall_scroll > 0.5 } else { self.wall_scroll < max_scroll - 0.5 };
                ui.round_box(r, 6.0, 1.0, [10, 14, 18, 220], [10, 14, 18, 220], if on { GOLD } else { [90, 96, 100, 255] }, None);
                ui.text_in(FontKind::ArialPx(16, true), r, label, if on { [255, 255, 255, 255] } else { [130, 136, 140, 255] }, Align::Centre);
                let _ = key;
            }
        }
        // Server line under the menu buttons: guidance when no server is set, the configured server otherwise, or
        // the latest connection error.
        let server = ctx.data.mudroom.server.trim().to_string();
        let status = if server.is_empty() || ctx.data.mudroom.online == Some(false) {
            "Connect to a server to share events on the internet.".to_string()
        } else {
            format!("Using {} mudroom server for sharing", server_host(&server))
        };
        let f = FontKind::ArialPx(9, true);
        let w = ui.text_width(f, &status);
        let lh = ui.line_height(f);
        ui.text_shadowed(f, ((640.0 - w) / 2.0).round(), (456.0 + (24.0 - lh) / 2.0).round(), &status, [255, 246, 222, 255], crate::bitmap::ui::HARD_SHADOW);
        if open_new {
            let mud = &mut ctx.data.mudroom;
            // An untimed draft is still being built (for example after stepping over to Races for the track/weather):
            // NEW EVENT resumes it with every entered field instead of wiping it. A timed draft (set by a race, or a
            // posted/copied event) is finished; NEW EVENT starts fresh.
            let resume = !mud.draft.has_time();
            if !resume {
                mud.new_draft();
            }
            ctx.data.dirty.mudroom = true;
            self.set_view(ctx, View::Make);
        } else if let Some(id) = open_event {
            self.set_view(ctx, View::Detail(id));
        }
        Nav::Stay
    }

    /// A bar button pressed in a Mudroom sub-view: the Mudroom key goes straight back to the wall.
    fn bar_nav(&mut self, ctx: &mut MenuContext, a: BarAction) -> Nav {
        if a == BarAction::Mudroom {
            self.set_view(ctx, View::Wall);
            Nav::Stay
        } else {
            Nav::Bar(a)
        }
    }

    /// The big poster's pre-captured photo chooser: one enlarged screenshot at a time across the top of the screen,
    /// shown at the aspect ratio of the poster slot it fills, with the poster's source photo still visible below it.
    /// Black-cased yellow magnifier lines run photo to photo along a grey trapezoid, with both photos boxed in
    /// yellow; two compact rectangle arrows flank the big photo, and the stored photo is selected by default.
    fn photo_picker(&mut self, ui: &mut Ui, ctx: &mut MenuContext) {
        let n = ctx.data.mudroom.photo_choices.len();
        if n == 0 {
            return;
        }
        if self.photo_index >= n {
            self.photo_index = n - 1;
        }
        let idx = self.photo_index;
        let slot = slot_photo_rect(&self.view, &ctx.data.mudroom).unwrap_or_else(big_hero_rect);
        let source = picker_source_rect(&self.view, &ctx.data.mudroom).unwrap_or(slot);
        let aspect = slot[2] / slot[3].max(1.0);
        let lay = picker_layout(aspect);
        let mut key_step = 0i32;
        let mut zoom_step = 0i32;
        for k in &ui.input.keys {
            match k {
                Key::Arrow(Dir::Left) | Key::Nav(NavPress::Move(Dir::Left)) => key_step -= 1,
                Key::Arrow(Dir::Right) | Key::Nav(NavPress::Move(Dir::Right)) => key_step += 1,
                Key::Arrow(Dir::Up) | Key::ZoomIn => zoom_step += 1,
                Key::Arrow(Dir::Down) | Key::ZoomOut => zoom_step -= 1,
                _ => {}
            }
        }
        let src_box = [source[0] - 2.0, source[1] - 2.0, source[2] + 4.0, source[3] + 4.0];
        let src_outer = [src_box[0] - 2.0, src_box[1] - 2.0, src_box[2] + 4.0, src_box[3] + 4.0];
        let preview_left = [lay.preview[0], lay.preview[1] + lay.preview[3]];
        let preview_right = [lay.preview[0] + lay.preview[2], lay.preview[1] + lay.preview[3]];
        let source_left = [src_outer[0], src_outer[1]];
        let source_right = [src_outer[0] + src_outer[2], src_outer[1]];
        let panel_bottom_y = lay.panel[1] + lay.panel[3];
        let trap_left = [line_x_at_y(preview_left, source_left, panel_bottom_y), panel_bottom_y];
        let trap_right = [line_x_at_y(preview_right, source_right, panel_bottom_y), panel_bottom_y];
        // Projection trapezoid between the chooser panel and the source photo on the poster.
        draw_trapezoid(ui, trap_left, trap_right, source_right, source_left, picker_trapezoid_style());
        let bare = std::env::var_os("OMC_MUDROOM_BARE").is_some();
        if !bare {
            ui.round_box(lay.panel, 6.0, 1.5, [18, 16, 14, 242], [10, 9, 8, 248], [96, 92, 84, 255], None);
            ui.round_box(lay.header, 3.0, 0.0, [58, 56, 52, 255], [38, 37, 34, 255], [136, 132, 124, 255], None);
            let hf = FontKind::ArialPx(10, true);
            let hlh = ui.line_height(hf);
            text_center(ui, hf, lay.header[0] + lay.header[2] / 2.0, (lay.header[1] + (lay.header[3] - hlh) / 2.0).round(), "PHOTO", [242, 236, 222, 255]);
            let hint_f = FontKind::ArialPx(7, true);
            ui.text_clipped(
                hint_f,
                lay.header[0] + 5.0,
                (lay.header[1] + (lay.header[3] - ui.line_height(hint_f)) / 2.0).round(),
                "scroll to zoom",
                [184, 170, 142, 220],
                Some(lay.header),
            );
            let mut info = format!("{} / {}", idx + 1, n);
            if (self.photo_zoom - 1.0).abs() > 0.001 {
                info.push_str(&format!("  {:.1}×", self.photo_zoom));
            }
            let zf = FontKind::ArialPx(8, true);
            let zw = ui.text_width(zf, &info);
            ui.text_clipped(
                zf,
                lay.header[0] + lay.header[2] - zw - 5.0,
                (lay.header[1] + (lay.header[3] - ui.line_height(zf)) / 2.0).round(),
                &info,
                [232, 226, 212, 255],
                Some(lay.header),
            );
        }
        // The yellow rectangle wraps just the big photo, with the black casing behind.
        let frame = lay.frame;
        let frame_outer = [frame[0] - 2.0, frame[1] - 2.0, frame[2] + 4.0, frame[3] + 4.0];
        outline_rect(ui, frame_outer, 4.0, PICKER_BLACK);
        outline_rect(ui, frame, 2.0, PICKER_YELLOW);
        // Yellow magnifier lines run from the big photo's bottom corners down to the source photo's top corners,
        // with the black casing line behind each yellow line. The preview and controls draw over them.
        for (a, b) in [(preview_left, source_left), (preview_right, source_right)] {
            draw_yellow_line(ui, a, b, 5.0, PICKER_BLACK);
            draw_yellow_line(ui, a, b, 2.5, PICKER_YELLOW);
        }
        {
            let mud = &ctx.data.mudroom;
            let choice = &mud.photo_choices[idx];
            if let Some(img) = ctx.art.decode_photo(&choice.image) {
                draw_image_zoom(ui, &img, lay.preview, true, self.photo_zoom, choice.camera);
            } else {
                ui.fill(lay.preview, [30, 30, 34, 255]);
            }
        }
        tile_border(ui, lay.preview, PICKER_BLACK, 2.5);
        let prev_hit = picker_rect_button(ui, "mudroom.photo.prev", lay.prev, "‹", 28, n > 1);
        let next_hit = picker_rect_button(ui, "mudroom.photo.next", lay.next, "›", 28, n > 1);
        let zoom_out_hot = ui.hovered_rect(lay.zoom_out);
        let zoom_in_hot = ui.hovered_rect(lay.zoom_in);
        let can_zoom_out = self.photo_zoom > PHOTO_ZOOM_MIN + 1e-3;
        let can_zoom_in = self.photo_zoom < PHOTO_ZOOM_MAX - 1e-3;
        let zoom_out_hit = picker_rect_button(ui, "mudroom.zoom_out", lay.zoom_out, "−", 20, can_zoom_out);
        let zoom_in_hit = picker_rect_button(ui, "mudroom.zoom_in", lay.zoom_in, "+", 20, can_zoom_in);
        // The source photo on the poster: black casing behind the yellow box.
        outline_rect(ui, src_outer, 4.0, PICKER_BLACK);
        outline_rect(ui, src_box, 2.0, PICKER_YELLOW);
        if zoom_out_hot {
            draw_picker_tooltip(ui, lay.zoom_out, "Zoom out  (- / Down)");
        }
        if zoom_in_hot {
            draw_picker_tooltip(ui, lay.zoom_in, "Zoom in  (+ / = / Up)");
        }
        if zoom_out_hit {
            zoom_step -= 1;
        }
        if zoom_in_hit {
            zoom_step += 1;
        }
        if zoom_step != 0 {
            let next = (self.photo_zoom * 1.25_f32.powi(zoom_step)).clamp(PHOTO_ZOOM_MIN, PHOTO_ZOOM_MAX);
            if (next - self.photo_zoom).abs() > 1e-4 {
                self.photo_zoom = next;
                ctx.data.mudroom.set_photo_zoom(next);
            }
        }
        let mut next_index: Option<usize> = None;
        if n > 1 {
            if prev_hit {
                next_index = Some((idx + n - 1) % n);
            } else if next_hit {
                next_index = Some((idx + 1) % n);
            } else if key_step != 0 {
                next_index = Some((idx + key_step.rem_euclid(n as i32) as usize) % n);
            }
        }
        if let Some(next) = next_index {
            if next != idx {
                self.photo_index = next;
                let (camera, image) = {
                    let choice = &ctx.data.mudroom.photo_choices[next];
                    (choice.camera, choice.image.clone())
                };
                ctx.data.mudroom.choose_photo(camera, image);
                if matches!(ctx.data.mudroom.open, MudroomOpen::Make) {
                    let name = player_name(ctx);
                    ctx.data.mudroom.sync_saved_draft(&name, now_unix_ms());
                }
            }
        }
    }

    /// The poster photo that scrolling zooms: the presenter's hero photo (or the draft's photo), or for a
    /// non-presenter truck its own lineup tile on the poster.
    fn photo_wheel_rect(&self, ctx: &MenuContext) -> Option<Rect> {
        slot_photo_rect(&self.view, &ctx.data.mudroom)
    }

    /// The index of the stored photo in the chooser's candidates (0 when it is not one of them).
    fn stored_photo_index(&self, ctx: &MenuContext) -> usize {
        let current = picker_photo(&self.view, &ctx.data.mudroom);
        ctx.data
            .mudroom
            .photo_choices
            .iter()
            .position(|c| Some(c.image.as_str()) == current)
            .unwrap_or(0)
    }

    /// The zoom saved with the photo being chosen (draft photo, the host's poster photo, or the non-presenter
    /// racer's own lineup shot).
    fn stored_photo_zoom(&self, ctx: &MenuContext) -> f32 {
        let mud = &ctx.data.mudroom;
        match &self.view {
            View::Make => clamp_photo_zoom(mud.draft.zoom),
            View::Detail(id) | View::Posted(id) => {
                let Some(ev) = mud.event(id) else { return 1.0 };
                if ev.host_id == mud.player_id {
                    clamp_photo_zoom(ev.photo.zoom)
                } else {
                    ev.racer(&mud.player_id).and_then(|r| r.shot.as_ref()).map_or(1.0, |s| clamp_photo_zoom(s.zoom))
                }
            }
            View::Wall => 1.0,
        }
    }

    /// Scroll up on the right poster photo or in the photo chooser to zoom in, down to zoom out (0.5x to 4x).
    /// The chosen zoom is saved on the draft/event photo immediately in memory, and persisted when the chooser closes.
    fn zoom_photo_wheel(&mut self, ui: &Ui, ctx: &mut MenuContext, poster_photo: Option<Rect>) {
        let aspect = poster_photo.map_or_else(|| {
            let r = big_hero_rect();
            r[2] / r[3].max(1.0)
        }, |r| r[2] / r[3].max(1.0));
        let picker = picker_layout(aspect).panel;
        let mut wheel = poster_photo.map_or(0.0, |r| ui.wheel_over(r));
        if wheel == 0.0 {
            wheel = ui.wheel_over(picker);
        }
        if wheel != 0.0 {
            let step = (-wheel).clamp(-6.0, 6.0);
            let next = (self.photo_zoom * 1.18_f32.powf(step)).clamp(PHOTO_ZOOM_MIN, PHOTO_ZOOM_MAX);
            if (next - self.photo_zoom).abs() > 1e-4 {
                self.photo_zoom = next;
                ctx.data.mudroom.set_photo_zoom(next);
            }
        }
    }

    fn detail(&mut self, ui: &mut Ui, ctx: &mut MenuContext, id: &str) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::None, current: None, ..Default::default() });
        if let Some(a) = out.action {
            if a == BarAction::Back {
                self.set_view(ctx, View::Wall);
                return Nav::Stay;
            }
            return self.bar_nav(ctx, a);
        }
        if out.back {
            self.set_view(ctx, View::Wall);
            return Nav::Stay;
        }
        let name = player_name(ctx);
        let pid = ctx.data.mudroom.player_id.clone();
        // Small summary only: the poster itself is drawn from borrowed event data (never cloned with its photos).
        let info = {
            let Some(ev) = ctx.data.mudroom.event(id) else {
                self.set_view(ctx, View::Wall);
                return Nav::Stay;
            };
            let me = ev.racer(&pid);
            let joined = me.is_some();
            let can_race = joined || !ev.full();
            (
                ev.id.clone(),
                ev.slug.clone(),
                ev.host_id.clone(),
                ev.cancelled,
                ev.local,
                joined,
                can_race,
                ev.is_mine(&pid),
                me.map_or(0, |r| r.attempts),
                ev.rules.attempts,
            )
        };
        let (ev_id, ev_slug, ev_host, cancelled, local, joined, can_race, is_mine, attempts, limit) = info;
        // Opening an event's page counts as viewing it, so the private server keeps returning it to this client.
        ctx.data.mudroom.remember_event(&ev_id, &ev_slug);
        let poster_dy = picker_poster_shift(&self.view, &ctx.data.mudroom);
        {
            let ev = ctx.data.mudroom.event(&ev_id).expect("the event was just found");
            let sheet = Sheet::from_event(ev);
            let zoom_racer = (ev.host_id != pid).then_some(pid.as_str());
            draw_sheet(ui, &mut *ctx.art, ctx.catalog, &sheet, BIG_X, BIG_Y + poster_dy, BIG_SCALE, false, false, zoom_racer);
        }
        if ctx.data.mudroom.photo_editing && !ctx.data.mudroom.photo_choices.is_empty() {
            self.photo_picker(ui, ctx);
            self.continue_button(ui, ctx);
            return Nav::Stay;
        }
        // Back under the boots; Share above GO, with attempts-left above GO whenever this racer can take the event.
        let mut toast_msg = None;
        if cancelled {
            // Cancelled by its host: the poster stays on the wall marked CANCELLED, but no one can race it.
            let _ = action_button(ui, ctx, "mudroom.race", GO_RECT, "CANCELLED", false, "GOOFF");
        } else if can_race {
            let left = limit < 0 || (attempts as i32) < limit;
            let label = if left { "GO" } else { "OUT OF ATTEMPTS" };
            if action_button(ui, ctx, "mudroom.race", GO_RECT, label, left, "GOOFF") {
                match self.start_race(ctx, &ev_id, "event", &name) {
                    Ok(()) => {}
                    Err(m) => toast_msg = Some(m),
                }
            }
            draw_attempts_left(ui, &attempts_left_text(limit, attempts));
        } else if !joined && !is_mine {
            // A full event keeps the standard GO key in its disabled state; EVENT FULL sits under it.
            let _ = action_button(ui, ctx, "mudroom.race", GO_RECT, "GO", false, "GOOFF");
            text_center(ui, FontKind::ArialPx(8, true), GO_RECT[0] + GO_RECT[2] / 2.0, GO_RECT[1] + GO_RECT[3] + 3.0, "EVENT FULL", [244, 112, 78, 255]);
        }
        self.share_button(ui, ctx, "mudroom.share", SHARE_RECT, Some(&ev_id), Some(&ev_slug), local);
        self.event_action_controls(ui, ctx, &ev_id, &ev_host, cancelled, local, &pid);
        if let Some(m) = toast_msg {
            self.toast(m, ctx.now_ms);
        }
        self.back_button(ui, ctx);
        Nav::Stay
    }

    /// The event page's upper-right rectangular controls: a Cancel Event / Uncancel Event toggle for the
    /// presenter's own poster (immediate, no confirmation), or Discard Poster for any other poster. A cancelled own
    /// poster also offers Discard Poster below the toggle so it can be removed from this client's wall.
    fn event_action_controls(
        &mut self, ui: &mut Ui, ctx: &mut MenuContext, id: &str, host_id: &str, cancelled: bool, local: bool, pid: &str,
    ) {
        if host_id == pid {
            let label = if cancelled { "Uncancel Event" } else { "Cancel Event" };
            if ui.button_sound("mudroom.cancel", EVENT_ACTION_RECT, label, ButtonStyle::Normal, true, "STARTOFF") {
                let target = !cancelled;
                if local {
                    ctx.data.mudroom.set_event_cancelled(id, target);
                    ctx.data.dirty.mudroom = true;
                    self.toast(if target { "Event cancelled." } else { "Event uncancelled." }, ctx.now_ms);
                } else {
                    ctx.data.mudroom.request_cancel = Some(MudroomCancelRequest { event_id: id.to_string(), cancelled: target });
                    self.toast(if target { "Cancelling event…" } else { "Restoring event…" }, ctx.now_ms);
                }
            }
            if cancelled
                && ui.button_sound("mudroom.discard", EVENT_DISCARD_RECT, "Discard Poster", ButtonStyle::Normal, true, "STARTOFF")
            {
                self.confirm = Some(EventAction { id: id.to_string() });
            }
        } else if ui.button_sound("mudroom.discard", EVENT_ACTION_RECT, "Discard Poster", ButtonStyle::Normal, true, "STARTOFF") {
            self.confirm = Some(EventAction { id: id.to_string() });
        }
    }

    /// Applies a confirmed discard: removes the poster only from this client's wall and known list.
    fn confirm_event_action(&mut self, ctx: &mut MenuContext, action: EventAction) {
        ctx.data.mudroom.forget_event(&action.id);
        ctx.data.dirty.mudroom = true;
        self.toast("Poster discarded.", ctx.now_ms);
        self.set_view(ctx, View::Wall);
    }

    /// Starts a Mudroom race on an event, or the draft's `GO`.
    fn start_race(&mut self, ctx: &mut MenuContext, event_id: &str, kind: &str, name: &str) -> Result<(), String> {
        let pid = ctx.data.mudroom.player_id.clone();
        let (rules, joined_index, conditions) = {
            let Some(ev) = ctx.data.mudroom.event(event_id) else {
                return Err("That event is no longer on the wall.".into());
            };
            let joined = ev.racers.iter().position(|r| r.id == pid).unwrap_or(ev.racers.len());
            (ev.rules.clone(), joined, ev.conditions.clone())
        };
        let track_file = mudroom_track_for(ctx, &rules);
        let Some(track) = ctx.catalog.track(&track_file).cloned() else {
            return Err(format!("{} is not in this install: add the track to race this event.", rules.track));
        };
        let Some(truck) = ctx.player_truck() else {
            return Err("No truck is available to race.".into());
        };
        let driver = ctx.data.profiles.current_driver().clone();
        let ghosts = ctx.data.mudroom.event_ghost_entries(event_id, &pid);
        let lineup = ghost_is_solid(&rules.ghost);
        let firm = ghost_is_firm(&rules.ghost);
        let elastic = ghost_is_elastic(&rules.ghost);
        // HARD/FIRM: every racer owns a grid slot in lineup order (host 0, next racer 1...). This live runner starts on
        // their own slot (the next open slot when they are about to join) and every ghost on its owner's slot.
        let live_slot = lineup.then(|| joined_index.min(rules.slots.saturating_sub(1) as usize));
        let grid_slots: Vec<usize> = if lineup { ghosts.iter().map(|g| g.grid_slot).collect() } else { Vec::new() };
        let ghost = if ghosts.is_empty() && !lineup {
            None
        } else {
            let extra = ghosts.iter().skip(1).map(|g| GhostRaceRun { truck: g.truck.clone(), replay_text: g.replay.clone() }).collect();
            Some(GhostRaceParams {
                replay_id: String::new(),
                truck: ghosts.first().map(|g| g.truck.clone()).unwrap_or_else(|| truck.clone()),
                conditions: None,
                replay_text: ghosts.first().map(|g| g.replay.clone()),
                extra,
                hard: lineup,
                firm,
                elastic,
                live_slot,
                grid_slots,
            })
        };
        let req = RaceRequest {
            track: track.file.clone(),
            mode: if track.race_type.is_empty() { "circuit".into() } else { track.race_type.clone() },
            laps: rules.laps as u32,
            difficulty: conditions.difficulty().unwrap_or(1),
            opponents: Vec::new(),
            weather: Some(weather_index(&rules.condition)),
            free_roam: false,
            truck,
            setup: Some(driver.garage),
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode: String::new(),
            ghost,
            conditions: Some(conditions),
        };
        // The mode must be one the race loader supports (a track with a rally script races as rally).
        let req = if req.mode == "freeroam" { RaceRequest { mode: "circuit".into(), ..req } } else { req };
        let _ = name;
        let mud = &mut ctx.data.mudroom;
        mud.pending_race = Some(MudroomPendingRace { kind: kind.into(), event_id: event_id.to_string() });
        mud.open = MudroomOpen::Detail { id: event_id.to_string() };
        ctx.data.dirty.mudroom = true;
        ctx.actions.push(MenuAction::StartRace(req));
        Ok(())
    }

    /// Starts the draft's race (`GO`).
    fn start_draft_race(&mut self, ctx: &mut MenuContext, name: &str) -> Result<(), String> {
        if !ctx.data.mudroom.draft.can_run() {
            return Err("Out of attempts on this event.".into());
        }
        if !ctx.data.mudroom.draft.has_time() {
            sync_draft_to_races(ctx);
        }
        let rules = ctx.data.mudroom.draft.rules();
        let track_file = mudroom_track_for(ctx, &rules);
        let Some(track) = ctx.catalog.track(&track_file).cloned() else {
            return Err(format!("{} is not in this install: add the track to race this event.", rules.track));
        };
        let Some(truck) = ctx.player_truck() else {
            return Err("No truck is available to race.".into());
        };
        let driver = ctx.data.profiles.current_driver().clone();
        // A HARD or FIRM draft qualifies from grid slot 0: the host owns slot 0 in the new event, so the recorded
        // replay that becomes the host's ghost starts there.
        let lineup = ghost_is_solid(&rules.ghost);
        let elastic = ghost_is_elastic(&rules.ghost);
        let ghost_text = ctx.data.mudroom.draft.ghost_replay.clone().filter(|r| !r.is_empty() && ctx.data.mudroom.draft.runs > 0);
        let ghost = if ghost_text.is_some() || lineup {
            Some(GhostRaceParams {
                replay_id: String::new(),
                truck: ctx.data.mudroom.draft.ghost_truck.clone().unwrap_or_else(|| truck.clone()),
                conditions: None,
                replay_text: ghost_text,
                extra: Vec::new(),
                hard: false,
                firm: false,
                elastic,
                live_slot: lineup.then_some(0),
                grid_slots: Vec::new(),
            })
        } else {
            None
        };
        let conditions = ctx.data.mudroom.draft.conditions.clone();
        let req = RaceRequest {
            track: track.file.clone(),
            mode: if track.race_type.is_empty() || track.race_type == "freeroam" { "circuit".into() } else { track.race_type.clone() },
            laps: rules.laps as u32,
            difficulty: conditions.difficulty().unwrap_or(1),
            opponents: Vec::new(),
            weather: Some(weather_index(&rules.condition)),
            free_roam: false,
            truck,
            setup: Some(driver.garage),
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode: String::new(),
            ghost,
            conditions: Some(conditions),
        };
        let _ = name;
        let mud = &mut ctx.data.mudroom;
        mud.pending_race = Some(MudroomPendingRace { kind: "draft".into(), event_id: String::new() });
        mud.open = MudroomOpen::Make;
        ctx.data.dirty.mudroom = true;
        ctx.actions.push(MenuAction::StartRace(req));
        Ok(())
    }

    fn make(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::None, current: None, ..Default::default() });
        if let Some(a) = out.action {
            if a == BarAction::Back {
                self.set_view(ctx, View::Wall);
                return Nav::Stay;
            }
            return self.bar_nav(ctx, a);
        }
        if out.back {
            commit_title_edit(ui, ctx);
            self.set_view(ctx, View::Wall);
            return Nav::Stay;
        }
        // A draft with no time yet takes its track, laps and weather from the Races screen's current setup.
        if !ctx.data.mudroom.draft.has_time() {
            sync_draft_to_races(ctx);
        }
        let name = player_name(ctx);
        // While the EVENT NAME box is still focused, the flyer follows the text being typed, not only the value
        // committed when the field loses focus.
        let typed_title = ui.editing_text("mudroom.title").map(draft_title);
        // Draw the live preview from borrowed draft/event data (never cloning the photos every frame).
        let preview_title = typed_title.unwrap_or_else(|| ctx.data.mudroom.draft.title.clone());
        let preview_rules = ctx.data.mudroom.draft.rules();
        let preview_shot = ctx.data.mudroom.draft.shot();
        let poster_dy = picker_poster_shift(&self.view, &ctx.data.mudroom);
        {
            let mud = &ctx.data.mudroom;
            let draft = &mud.draft;
            let editing = draft.edit_id.as_deref().and_then(|id| mud.event(id));
            let mut racers: Vec<SheetRacer> = Vec::new();
            racers.push(SheetRacer {
                id: mud.player_id.as_str(),
                name: name.as_str(),
                best_ms: draft.time_ms.unwrap_or(0),
                attempts: draft.runs,
                shot: Some(&preview_shot),
                shot_image: draft.photo_image.as_deref(),
            });
            if let Some(e) = editing {
                racers.extend(e.racers.iter().skip(1).map(|r| SheetRacer {
                    id: &r.id,
                    name: &r.name,
                    best_ms: r.best_ms,
                    attempts: r.attempts,
                    shot: r.shot.as_ref(),
                    shot_image: r.shot_image.as_deref(),
                }));
            }
            // The flyer's time to beat is the fastest finished time across everyone in the lineup (just the draft's
            // own run until other racers exist, and an edit preview matches the posted event's overall best).
            let preview_best = racers.iter().filter(|r| r.best_ms > 0).map(|r| r.best_ms).min().or(draft.time_ms);
            let preview_local = editing.map_or(true, |e| e.local);
            let preview = Sheet {
                title: &preview_title,
                host_name: &name,
                rules: &preview_rules,
                photo: &preview_shot,
                has_photo: draft.has_time(),
                time_ms: preview_best,
                photo_image: draft.photo_image.as_deref(),
                cancelled: false,
                local: preview_local,
                racers,
            };
            draw_sheet(ui, &mut *ctx.art, ctx.catalog, &preview, BIG_X, BIG_Y + poster_dy, BIG_SCALE, false, true, None);
        }
        if ctx.data.mudroom.photo_editing && !ctx.data.mudroom.photo_choices.is_empty() {
            self.photo_picker(ui, ctx);
            self.continue_button(ui, ctx);
            return Nav::Stay;
        }
        let (px, py, pw) = (PANEL_X, PANEL_Y, PANEL_W);
        // We need to draw controls and then mutate; collect flags instead.
        let mut do_race_again = false;
        let mut do_set_time = false;
        let mut do_photo = false;
        let mut draft_changed = false;
        let label_f = FontKind::ArialPx(9, true);
        let label_c = [210, 206, 194, 255];
        let has_time = ctx.data.mudroom.draft.has_time();
        let field_x = px + 2.0;
        let field_w = pw - 4.0;
        let make_share = ctx
            .data
            .mudroom
            .draft
            .edit_id
            .as_deref()
            .and_then(|id| ctx.data.mudroom.event(id))
            .map(|e| (e.id.clone(), e.slug.clone(), e.local));
        // Roomier left column: event name, photo row, then full-width stacked TRUCKS / ATTEMPTS / GHOST selects.
        let mud = &mut ctx.data.mudroom;
        let title_r = [field_x, py + 14.0, field_w, 26.0];
        ui.text_clipped(label_f, field_x, py + 2.0, "EVENT NAME", label_c, None);
        if ui.text_field_styled("mudroom.title", title_r, &mut mud.draft.title, 24, FontKind::ArialPx(12, true), [27, 23, 20, 255], [242, 183, 5, 255], 4.0) {
            mud.draft.title = draft_title(&mud.draft.title);
            draft_changed = true;
        }
        // Photo row: a full-width gold PHOTO button (hard to miss) opens the race's render-area screenshots.
        if has_time {
            if !mud.photo_choices.is_empty() {
                if ui.button("mudroom.photo_pick", [field_x, py + 42.0, field_w, 22.0], "PHOTO", ButtonStyle::Primary, true) {
                    do_photo = true;
                }
            } else if mud.draft.photo_image.is_none() {
                ui.text_clipped(FontKind::ArialPx(8, true), field_x, py + 47.0, "NO PHOTO", [190, 186, 176, 255], None);
            }
        }
        let selects_y = if has_time { py + 66.0 } else { py + 44.0 };
        let row_h = 36.0;
        // Stacked full-width selects: TRUCKS, ATTEMPTS, GHOST (always editable).
        let slots_opts: Vec<String> = SLOT_OPTS.iter().map(|n| n.to_string()).collect();
        let mut slots_i = (mud.draft.slots.clamp(2, 8) - 2) as usize;
        ui.text_clipped(label_f, field_x, selects_y, "TRUCKS", label_c, None);
        if ui.select("mudroom.slots", [field_x, selects_y + 10.0, field_w, 22.0], &slots_opts, &mut slots_i, true) {
            mud.draft.slots = SLOT_OPTS[slots_i];
            draft_changed = true;
        }
        let row2 = selects_y + row_h;
        let attempts_opts: Vec<String> = vec!["1".into(), "2".into(), "3".into(), "Unlimited".into()];
        let mut attempts_i = match mud.draft.attempts { 1 => 0, 2 => 1, 3 => 2, _ => 3 };
        ui.text_clipped(label_f, field_x, row2, "ATTEMPTS", label_c, None);
        if ui.select("mudroom.attempts", [field_x, row2 + 10.0, field_w, 22.0], &attempts_opts, &mut attempts_i, true) {
            mud.draft.attempts = match attempts_i { 0 => 1, 1 => 2, 2 => 3, _ => -1 };
            draft_changed = true;
        }
        let row3 = row2 + row_h;
        let ghost_opts: Vec<String> = GHOSTS.iter().map(|g| g.replace('_', " ").to_uppercase()).collect();
        let current_ghost = clean_ghost(&mud.draft.ghost);
        let mut ghost_i = GHOSTS.iter().position(|g| *g == current_ghost).unwrap_or(0);
        ui.text_clipped(label_f, field_x, row3, "GHOST", label_c, None);
        if ui.select("mudroom.ghost", [field_x, row3 + 10.0, field_w, 22.0], &ghost_opts, &mut ghost_i, true) {
            mud.draft.ghost = GHOSTS.get(ghost_i).copied().unwrap_or("soft").into();
            draft_changed = true;
        }
        // Racing is the host's primary action at the standard lower-right GO spot: a custom steel key labelled GO,
        // disabled when attempts are spent.
        let can = mud.draft.can_run();
        let label = mud.draft.race_again_label().replace(" · ", "\n");
        let attempt_limit = mud.draft.attempts;
        let runs = mud.draft.runs;
        let go_key = if has_time { "mudroom.again" } else { "mudroom.set_time" };
        if action_button(ui, ctx, go_key, GO_RECT, &label, can, "GOOFF") {
            if has_time {
                do_race_again = true;
            } else {
                do_set_time = true;
            }
        }
        draw_attempts_left(ui, &attempts_left_text(attempt_limit, runs));
        let draft_edit_actions = (do_race_again, do_set_time, do_photo);
        // Apply the simple control edits now that the borrow of ctx.data has ended.
        let (race_again, set_time, photo) = draft_edit_actions;
        let mut toast_msg: Option<String> = None;
        if draft_changed && ctx.data.mudroom.draft.has_time() {
            let name_now = player_name(ctx);
            ctx.data.mudroom.sync_saved_draft(&name_now, now_unix_ms());
            ctx.data.dirty.mudroom = true;
        }
        if photo {
            ctx.data.mudroom.photo_editing = true;
            ctx.data.dirty.mudroom = true;
        }
        if race_again || set_time {
            match self.start_draft_race(ctx, &name) {
                Ok(()) => {}
                Err(m) => toast_msg = Some(m),
            }
        }
        if let Some(m) = toast_msg {
            self.toast(m, ctx.now_ms);
        }
        self.share_button(
            ui, ctx, "mudroom.make.share", SHARE_RECT,
            make_share.as_ref().map(|s| s.0.as_str()),
            make_share.as_ref().map(|s| s.1.as_str()),
            // No saved event yet (a blank new draft) is local/empty, never SHARED.
            make_share.as_ref().is_none_or(|s| s.2),
        );
        self.back_button(ui, ctx);
        Nav::Stay
    }

    fn posted(&mut self, ui: &mut Ui, ctx: &mut MenuContext, id: &str) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::None, current: None, ..Default::default() });
        if let Some(a) = out.action {
            if a == BarAction::Back {
                self.set_view(ctx, View::Wall);
                return Nav::Stay;
            }
            return self.bar_nav(ctx, a);
        }
        if out.back {
            self.set_view(ctx, View::Wall);
            return Nav::Stay;
        }
        let pid = ctx.data.mudroom.player_id.clone();
        let (ev_id, ev_slug, ev_host, ev_cancelled, ev_local, zoom_racer_id) = {
            let Some(ev) = ctx.data.mudroom.event(id) else {
                self.set_view(ctx, View::Wall);
                return Nav::Stay;
            };
            (ev.id.clone(), ev.slug.clone(), ev.host_id.clone(), ev.cancelled, ev.local, (ev.host_id != pid).then(|| pid.clone()))
        };
        let poster_dy = picker_poster_shift(&self.view, &ctx.data.mudroom);
        {
            let ev = ctx.data.mudroom.event(&ev_id).expect("the event was just found");
            let sheet = Sheet::from_event(ev);
            draw_sheet(ui, &mut *ctx.art, ctx.catalog, &sheet, BIG_X, BIG_Y + poster_dy, BIG_SCALE, false, false, zoom_racer_id.as_deref());
        }
        if ctx.data.mudroom.photo_editing && !ctx.data.mudroom.photo_choices.is_empty() {
            self.photo_picker(ui, ctx);
            self.continue_button(ui, ctx);
            return Nav::Stay;
        }
        // MINE flag pinned on the poster's upper-left tape corner.
        let flag = [BIG_X + 8.0, BIG_Y + 8.0, 64.0, 16.0];
        ui.fill(flag, GOLD);
        ui.text_in(FontKind::ArialPx(9, true), flag, "MINE", INK, Align::Centre);
        // Controls only: Share at the usual bottom-right action spot and Back under the boots; the poster carries the event.
        self.share_button(ui, ctx, "mudroom.posted.share", SHARE_RECT, Some(&ev_id), Some(&ev_slug), ev_local);
        self.event_action_controls(ui, ctx, &ev_id, &ev_host, ev_cancelled, ev_local, &pid);
        self.back_button(ui, ctx);
        Nav::Stay
    }
}

/// The Mudroom condition for a Races-screen weather index: the same weather name (`CONDITIONS` mirrors
/// `WEATHER_NAMES`: Clear, Cloudy, Foggy, Dense Fog, Rain, Snow, Dusk, Night, Pitch Black).
fn condition_for_weather(w: u32) -> &'static str {
    CONDITIONS.get(w as usize).copied().unwrap_or(CONDITIONS[0])
}

/// The Races screen's current setup: track display name, track file, laps, Mudroom condition. Uses `race_config`
/// when the Races screen has set it, otherwise the saved track/length/weather it would open with.
fn races_setup(ctx: &MenuContext) -> (String, String, u8, String) {
    let mut file = String::new();
    let mut laps = 0u32;
    let mut weather: Option<u32> = None;
    let mut have = false;
    if let Some(cfg) = ctx.race_config.as_ref() {
        file = cfg.track.clone();
        laps = cfg.laps;
        weather = cfg.weather;
        have = !file.is_empty();
    }
    if !have {
        if let Some(t) = ctx.data.extra_str("lastTrack").and_then(|f| ctx.catalog.track(&f).cloned()) {
            file = t.file.clone();
            laps = ctx.data.settings.track_length(&t.file, &t.race_type, t.default_laps);
            have = true;
        }
    }
    if !have {
        if let Some(t) = ctx.tracks_shown().into_iter().next().cloned() {
            file = t.file.clone();
            laps = ctx.data.settings.track_length(&t.file, &t.race_type, t.default_laps);
            have = true;
        }
    }
    if !have {
        return ("FARM ROAD 29".into(), "TPARK.SIT".into(), 1, "CLEAR".into());
    }
    if weather.is_none() {
        weather = match ctx.data.settings.weather {
            WeatherChoice::Fixed(w) => Some(w),
            WeatherChoice::Random => None,
        };
    }
    let (name, default_laps) = match ctx.catalog.track(&file) {
        Some(t) => (t.name.clone(), t.default_laps),
        None => (track_file_stem(&file), 0),
    };
    if laps == 0 {
        laps = default_laps.max(1);
    }
    let cond = condition_for_weather(weather.unwrap_or(0));
    (name.to_uppercase(), file, laps.clamp(1, LAP_OPTS as u32) as u8, cond.to_string())
}

/// Syncs a no-time draft's track, laps and weather from the Races screen (they are never edited on the Mudroom page),
/// and captures the host's shared physics/race rules into the event snapshot (all keys `host_rules` marks shared, so
/// future shared rules join it automatically).
fn sync_draft_to_races(ctx: &mut MenuContext) {
    let (track, file, laps, condition) = races_setup(ctx);
    let settings = ctx.data.settings.clone();
    let game = ctx.catalog.track(&file).map(|t| t.game.clone());
    let physics = omc_rules::settings::resolve_physics(settings.physics, ctx.player_truck().as_deref(), game.as_deref());
    let conditions = omc_rules::race_conditions::RaceConditions::from_settings(&settings, physics, settings.difficulty as u32, None);
    let d = &mut ctx.data.mudroom.draft;
    d.track = track;
    d.track_file = Some(file);
    d.laps = laps;
    d.condition = condition;
    d.conditions = conditions;
}

/// The track file a Mudroom event races on: its carried file first, then the stock name map, then a catalogue match.
/// Falls back to the first raceable track in the catalogue when the chosen one is not installed.
fn mudroom_track_for(ctx: &MenuContext, rules: &MudroomRules) -> String {
    let wanted = rules.resolved_track_file();
    if ctx.catalog.track(&wanted).is_some() {
        return wanted;
    }
    if let Some(t) = ctx.catalog.tracks.iter().find(|t| t.name.eq_ignore_ascii_case(&rules.track) && !t.hidden && !t.free_roam_only) {
        return t.file.clone();
    }
    ctx.catalog
        .tracks
        .iter()
        .find(|t| !t.hidden && !t.free_roam_only && t.race_type != "drag" && t.race_type != "freeroam")
        .map(|t| t.file.clone())
        .unwrap_or(wanted)
}

impl Screen for Mudroom {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        // A server answer or a race return can change the open view behind the screen (a posted event's id is
        // replaced by the server's, a race returns to the editor): follow it.
        let want = match &ctx.data.mudroom.open {
            MudroomOpen::Wall => View::Wall,
            MudroomOpen::Detail { id } => View::Detail(id.clone()),
            MudroomOpen::Make => View::Make,
            MudroomOpen::Posted { id } => View::Posted(id.clone()),
        };
        if want != self.view {
            self.view = want;
        }
        if let Some(t) = ctx.data.mudroom.toast.take() {
            if t.starts_with("Link copied") && !matches!(self.view, View::Wall) {
                self.share_tag = Some(("Link Copied".into(), ctx.now_ms + 3200.0));
            } else {
                self.toast(t, ctx.now_ms);
            }
        }
        let modal = self.confirm.is_some();
        ui.blocked = modal;
        let picking = !matches!(self.view, View::Wall)
            && ctx.data.mudroom.photo_editing
            && !ctx.data.mudroom.photo_choices.is_empty();
        if picking {
            if !self.picker_active {
                self.photo_zoom = self.stored_photo_zoom(ctx);
                self.photo_index = self.stored_photo_index(ctx);
                self.picker_active = true;
            }
            let poster_photo = self.photo_wheel_rect(ctx).map(|mut r| {
                r[1] += picker_poster_shift(&self.view, &ctx.data.mudroom);
                r
            });
            self.zoom_photo_wheel(ui, ctx, poster_photo);
        } else {
            self.picker_active = false;
        }
        let nav = match self.view.clone() {
            View::Wall => self.wall(ui, ctx),
            View::Detail(id) => self.detail(ui, ctx, &id),
            View::Make => self.make(ui, ctx),
            View::Posted(id) => self.posted(ui, ctx, &id),
        };
        if ctx.data.mudroom.toast.is_some() {
            // (the screen owns its toast; the data field is left for the app's sync messages)
        }
        self.draw_toast(ui, ctx.now_ms);
        ui.blocked = false;
        if let Some(action) = self.confirm.clone() {
            match modal_box(ui, ctx.strings, &ctx.tr("Discard this poster?\nIt is removed from your wall only."), &["Cancel", "OK"]) {
                Some(1) => {
                    self.confirm = None;
                    self.confirm_event_action(ctx, action);
                }
                Some(_) => self.confirm = None,
                None => {}
            }
        }
        nav
    }

    fn back(&mut self, ctx: &mut MenuContext) -> bool {
        if self.confirm.take().is_some() {
            return true;
        }
        if self.view != View::Wall {
            let v = View::Wall;
            self.set_view(ctx, v);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::net_kit::test_support::Harness;

    #[test]
    fn wall_to_detail_to_race_and_new_event_to_posted() {
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack {
            file: "JUNK.SIT".into(),
            name: "Scrapyard Run".into(),
            race_type: "circuit".into(),
            ..Default::default()
        });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        assert_eq!(h.data.mudroom.events.len(), 5);
        assert!(!h.data.mudroom.player_id.is_empty());
        assert!(h.data.mudroom.refresh);

        // Click the first wall flyer: its detail opens.
        let (_, _) = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Detail { id: FIRST_EVENT_ID.into() });

        // In its detail: a recorded ghost replay rides along with the race request (soft ghost).
        h.data.mudroom.event_mut(FIRST_EVENT_ID).unwrap().ghost_replay = Some("REPLAY TEXT".into());
        h.data.mudroom.event_mut(FIRST_EVENT_ID).unwrap().ghost_truck = Some("BIGFOOT.TRK".into());
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        let started = actions.iter().find_map(|a| match a {
            MenuAction::StartRace(req) => Some(req),
            _ => None,
        });
        let req = started.expect("RACE starts a race");
        assert_eq!(req.track, "JUNK.SIT");
        assert_eq!(req.laps, 1);
        assert_eq!(req.weather, Some(0));
        let ghost = req.ghost.as_ref().expect("soft ghost from the event replay");
        assert_eq!(ghost.truck, "BIGFOOT.TRK");
        assert_eq!(ghost.replay_text.as_deref(), Some("REPLAY TEXT"));
        assert_eq!(h.data.mudroom.pending_race.as_ref().map(|p| p.kind.as_str()), Some("event"));
        assert_eq!(h.data.mudroom.pending_race.as_ref().map(|p| p.event_id.as_str()), Some(FIRST_EVENT_ID));

        // Back to the wall, click NEW EVENT: the no-time editor opens.
        h.data.mudroom.open = MudroomOpen::Wall;
        let mut s2 = h.with(&net, |ctx| Mudroom::new(ctx)).0;
        let _ = h.frame(&mut s2, &net, Some([64.0, 200.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Make);
        assert!(h.data.mudroom.draft.time_ms.is_none());
        // The new-poster editor has no "NEW POSTER / NO TIME YET / SLOT 4 OF 8" banner: the flyer says it.
        assert!(!h.texts.iter().any(|t| t.contains("NO TIME YET") || t.contains("NEW POSTER") || t.contains("SLOT 4 OF 8")), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("SHUFFLE")), "the shuffle button is gone: {:?}", h.texts);

        // A recorded draft auto-saves to the wall: there is no Post Event button, and GO AGAIN is the primary action.
        {
            let d = &mut h.data.mudroom.draft;
            d.title = "BLOCK PARTY BRAWL".into();
            d.slots = 5;
            d.attempts = 2;
            d.laps = 20;
            d.track = "SIDEWINDER CANYON".into();
            d.condition = "SNOW".into();
            d.time_ms = Some(101_200);
            d.wheels_lost = 2;
            d.runs = 1;
        }
        let name = h.data.profiles.current_driver().name.clone();
        h.data.mudroom.save_draft(&name, 2_000_000);
        let (_, _) = h.frame(&mut s2, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "GO"), "the host's attempt is the primary action: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "1 Attempt Left"), "the editor shows attempts left by GO: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Share"), "the editor has the Share key too: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("SAVED ON THE WALL")), "no saved-on-the-wall note: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("POST EVENT")), "no Post Event button: {:?}", h.texts);
        let own = h.data.mudroom.events.first().expect("auto-saved event").clone();
        assert_eq!(own.title, "BLOCK PARTY BRAWL");
        assert!(own.local);
        assert_eq!(own.rules.slots, 5);
        assert_eq!(own.racers.len(), 1);
        assert!(h.data.mudroom.request_post.is_none(), "timed drafts stay local until Share is clicked");
        assert_eq!(h.data.mudroom.open, MudroomOpen::Make, "the editor stays on the big poster");

        // The posted page view still works (dev/legacy) and has no Copy Event.
        let id = h.data.mudroom.post_draft(&name, 2_000_100).expect("posted view");
        assert_eq!(id, own.id);
        let mut s3 = h.with(&net, |ctx| Mudroom::new(ctx)).0;
        let _ = h.frame(&mut s3, &net, None, "", vec![]);
        assert!(!h.texts.iter().any(|t| t.contains("COPY EVENT")), "Copy Event is gone: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Back"), "the posted page has Back under the boots: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Continue"), "the posted page has no Continue under the boots: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("BACK TO THE WALL")), "the big poster page has one Back under the boots, not a second back button");

        // A coincidental server wall event with the same title does not confirm the local event.
        let mut server = own.clone();
        server.id = "e-server".into();
        server.local = false;
        h.data.mudroom.merge_wall(vec![server.clone()]);
        assert!(h.data.mudroom.event(&own.id).is_some_and(|e| e.local), "the local event stays local until Share succeeds");
        // The successful post response replaces the local event in place.
        h.data.mudroom.replace_posted(&own.id, server);
        assert!(h.data.mudroom.event("e-server").is_some_and(|e| !e.local));
        assert!(h.data.mudroom.event(&own.id).is_none());
    }

    #[test]
    fn new_events_snapshot_shared_rules_and_race_with_them() {
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack { file: "TPARK.SIT".into(), name: "Farm Road 129".into(), race_type: "circuit".into(), ..Default::default() });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let net = NetView::default();
        h.data.settings.physics = omc_rules::settings::Physics::Cp4;
        h.data.settings.difficulty = 2;
        h.data.settings.loose_wheels = true;
        let (mut s, _) = h.with(&net, |ctx| {
            ctx.data.mudroom.open = MudroomOpen::Make;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        let cond = &h.data.mudroom.draft.conditions;
        assert_eq!(cond.physics(), Some(omc_rules::settings::Physics::Cp4));
        assert_eq!(cond.difficulty(), Some(2));
        assert_eq!(cond.rules().get("looseWheels"), Some(&serde_json::json!(true)));
        // GO RACE starts the race under the event's snapshot and difficulty.
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        let req = actions
            .iter()
            .find_map(|a| match a {
                MenuAction::StartRace(req) => Some(req),
                _ => None,
            })
            .expect("GO RACE starts a race");
        assert_eq!(req.difficulty, 2);
        assert_eq!(req.conditions.as_ref().and_then(|c| c.physics()), Some(omc_rules::settings::Physics::Cp4));
        assert_eq!(req.conditions.as_ref().and_then(|c| c.rules().get("looseWheels")), Some(&serde_json::json!(true)));
    }

    #[test]
    fn editor_attempts_offer_unlimited_instead_of_infinity() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.open = MudroomOpen::Make;
            mud.draft.attempts = -1;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t.contains("Unlimited Attempts")), "unlimited attempts wording: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "GO"), "the action key is just GO: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains('\u{221e}')), "no infinity glyph: {:?}", h.texts);
    }

    #[test]
    fn poster_shows_host_split_fastest_state_and_best_time_when_attempts_are_done() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            ctx.data.mudroom.open = MudroomOpen::Detail { id: FIRST_EVENT_ID.into() };
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Presented by MUD GOBLIN ("), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "+2.91"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == ")."), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Time to Beat"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Fastest, for now"), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("+0.00")), "fastest is named: {:?}", h.texts);
        // HEIGHTS HAVOC is full and all 8 racers used both attempts: finished poster wording.
        let (mut full, _) = h.with(&net, |ctx| {
            ctx.data.mudroom.open = MudroomOpen::Detail { id: "heights".into() };
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut full, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Presented by PRIYA ("), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Fastest"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == ")."), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Best Time"), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Time to Beat"), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Fastest, for now"), "{:?}", h.texts);
    }

    #[test]
    fn default_zoom_reproduces_the_old_4x3_crop_and_never_leaves_a_dark_mat() {
        let hero = [0.0, 0.0, 400.0, 200.0]; // 2:1 poster hero
        let tile = [0.0, 0.0, 400.0, 300.0]; // 4:3 picker tile
        // A 16:9 full-render capture: the hero defaults 4/3x in (old 4:3 cover), a 4:3 tile 1x (old 4:3 crop).
        assert!((photo_effective_zoom(640.0, 360.0, hero, 0, 1.0) - 4.0 / 3.0).abs() < 0.01);
        assert!((photo_effective_zoom(640.0, 360.0, tile, 0, 1.0) - 1.0).abs() < 0.01);
        // RaceCam is 1.3x tighter, and zooming out stops at whole-frame cover (effective 1x) with no dark area.
        assert!((photo_effective_zoom(640.0, 360.0, hero, 2, 1.0) - 4.0 / 3.0 * 1.3).abs() < 0.01);
        assert_eq!(photo_effective_zoom(640.0, 360.0, hero, 0, 0.5), 1.0);
        assert_eq!(photo_effective_zoom(640.0, 360.0, tile, 0, 0.5), 1.0);
        let fit = zoom_destination(640.0, 360.0, hero, 1.0);
        assert!(fit[0] <= 0.01 && fit[1] <= 0.01 && fit[0] + fit[2] >= 399.99 && fit[1] + fit[3] >= 199.99, "whole capture covers the hero: {fit:?}");
        let zin = zoom_destination(640.0, 360.0, hero, 2.0);
        assert!((zin[0] + 200.0).abs() < 0.01 && (zin[1] + 125.0).abs() < 0.01 && (zin[2] - 800.0).abs() < 0.01 && (zin[3] - 450.0).abs() < 0.01);
        // A legacy 4:3 screenshot keeps its 1x default and also never shrinks inside the frame.
        assert_eq!(photo_effective_zoom(480.0, 360.0, hero, 0, 1.0), 1.0);
        assert_eq!(photo_effective_zoom(480.0, 360.0, tile, 2, 1.0), 1.0);
        assert_eq!(photo_effective_zoom(480.0, 360.0, hero, 0, 0.5), 1.0);
    }

    #[test]
    fn scrolling_on_the_poster_or_picker_zooms_the_photo() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.draft.title = "ZOOM TIME".into();
            mud.finish_draft_run(99_000, 0);
            mud.photo_choices = (0..3)
                .map(|c| MudroomPhotoChoice {
                    camera: c,
                    time_ms: 1_000 + u32::from(c) * 500,
                    image: format!("data:image/png;base64,{}", ["AAAA", "BBBB", "CCCC"][c as usize]),
                })
                .collect();
            mud.photo_editing = true;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        // Wheel up over the big poster's shifted source photo zooms in; the picker zooms further.
        let shift = picker_poster_shift(&s.view, &h.data.mudroom);
        let source_at = [325.0, 113.0 + shift];
        let _ = h.frame_scroll(&mut s, &net, Some(source_at), -1.0, 0.0);
        let hero_zoom = s.photo_zoom;
        assert!(hero_zoom > 1.05, "wheel up over the poster photo zooms in: {hero_zoom}");
        let picker_at = [320.0, 130.0];
        let _ = h.frame_scroll(&mut s, &net, Some(picker_at), -1.0, 0.0);
        assert!(s.photo_zoom > hero_zoom, "wheel up over the picker zooms in too: {}", s.photo_zoom);
        // Wheel down zooms back out below 1x to the 0.5x minimum, showing the whole photo; elsewhere does nothing.
        for _ in 0..40 {
            let _ = h.frame_scroll(&mut s, &net, Some(picker_at), 2.0, 0.0);
        }
        assert_eq!(s.photo_zoom, PHOTO_ZOOM_MIN);
        for _ in 0..40 {
            let _ = h.frame_scroll(&mut s, &net, Some(source_at), -2.0, 0.0);
        }
        assert_eq!(s.photo_zoom, PHOTO_ZOOM_MAX);
        let _ = h.frame_scroll(&mut s, &net, Some([50.0, 250.0]), -1.0, 0.0);
        assert_eq!(s.photo_zoom, PHOTO_ZOOM_MAX, "scrolling outside the photo and picker leaves the zoom alone");
        assert!(h.texts.iter().any(|t| t == "scroll to zoom"), "the chooser shows a scroll hint: {:?}", h.texts);
        // Continue closes the chooser keeping the chosen zoom on the saved draft (and poster).
        let _ = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(!h.data.mudroom.photo_editing);
        assert_eq!(h.data.mudroom.draft.zoom, PHOTO_ZOOM_MAX, "the zoom chosen in the picker survives Continue");
        assert_eq!(s.photo_zoom, PHOTO_ZOOM_MAX);
        // Reopening the chooser picks the saved zoom back up.
        h.data.mudroom.photo_editing = true;
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert_eq!(s.photo_zoom, PHOTO_ZOOM_MAX);
    }

    #[test]
    fn a_non_presenter_zooms_their_own_lineup_photo_not_the_top_poster_photo() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            let ev = ctx.data.mudroom.events.iter_mut().find(|e| e.host_id != pid && e.racers.iter().any(|r| r.id == pid)).expect("a non-presenter event");
            let id = ev.id.clone();
            // The racer has their own photo in the lineup.
            let pic = ev.racers.iter_mut().find(|r| r.id == pid).unwrap();
            pic.shot_image = Some("data:image/png;base64,AAAA".into());
            let mud = &mut ctx.data.mudroom;
            mud.open = MudroomOpen::Detail { id: id.clone() };
            mud.photo_choices = (0..3)
                .map(|c| MudroomPhotoChoice { camera: c, time_ms: 1_000 + u32::from(c) * 500, image: format!("data:image/png;base64,{}", ["AAAA", "BBBB", "CCCC"][c as usize]) })
                .collect();
            mud.photo_editing = true;
            m
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        // The racer's photo target is their own lineup tile, never the presenter's top poster photo.
        let pid = h.data.mudroom.player_id.clone();
        let open = h.data.mudroom.open.clone();
        let MudroomOpen::Detail { id } = open else { panic!("detail") };
        let ev = h.data.mudroom.event(&id).unwrap();
        let i = ev.racers.iter().position(|r| r.id == pid).unwrap();
        let cell = lineup_cells(ev.rules.slots.clamp(2, 8))[i - 1];
        let pic = lineup_picture(cell);
        let own = [BIG_X + pic[0] * BIG_SCALE, BIG_Y + pic[1] * BIG_SCALE, pic[2] * BIG_SCALE, pic[3] * BIG_SCALE];
        let slot = slot_photo_rect(&s.view, &h.data.mudroom).expect("a photo slot");
        assert!((slot[0] - own[0]).abs() < 0.01 && (slot[1] - own[1]).abs() < 0.01 && (slot[2] - own[2]).abs() < 0.01, "the non-presenter targets their own lineup tile: {slot:?} vs {own:?}");
        assert!((slot[2] / slot[3] - own[2] / own[3]).abs() < 0.01);
        let lay = picker_layout_for(&s, &h.data.mudroom);
        let source = picker_source_rect(&s.view, &h.data.mudroom).expect("the lineup source photo");
        assert!(source[1] >= lay.panel[1] + lay.panel[3] + PICKER_SOURCE_GAP - 0.01, "the lineup source stays visible below the big view");
        assert!(source[1] + source[3] <= 480.0, "the shifted poster keeps the lineup source on screen: {source:?}");
        // Scrolling away from the photo and the big picker leaves the zoom alone.
        let _ = h.frame_scroll(&mut s, &net, Some([50.0, 380.0]), -1.0, 0.0);
        assert_eq!(s.photo_zoom, 1.0, "scrolling outside the photo and picker does not zoom");
        // Scrolling on the racer's own lineup tile zooms it (and the candidate photos).
        let at = [BIG_X + (pic[0] + pic[2] / 2.0) * BIG_SCALE, BIG_Y + (pic[1] + pic[3] / 2.0) * BIG_SCALE + picker_poster_shift(&s.view, &h.data.mudroom)];
        let _ = h.frame_scroll(&mut s, &net, Some(at), -1.0, 0.0);
        let zoom = s.photo_zoom;
        assert!(zoom > 1.05, "their own lineup photo zooms: {zoom}");
        // Continue keeps that zoom on the racer's saved lineup photo.
        let _ = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(!h.data.mudroom.photo_editing);
        let ev = h.data.mudroom.event(&id).unwrap();
        assert!((ev.racers.iter().find(|r| r.id == pid).unwrap().shot.as_ref().unwrap().zoom - zoom).abs() < 0.001);
    }

    fn picker_layout_for(screen: &Mudroom, mud: &MudroomData) -> PickerLayout {
        let slot = slot_photo_rect(&screen.view, mud).unwrap_or_else(big_hero_rect);
        picker_layout(slot[2] / slot[3].max(1.0))
    }

    fn rect_center(r: Rect) -> [f32; 2] {
        [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0]
    }

    #[test]
    fn one_at_a_time_photo_picker_uses_compact_rectangle_arrows_and_updates_the_poster() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.draft.title = "SHOW TIME".into();
            mud.finish_draft_run(99_000, 0);
            mud.photo_choices = (0..3)
                .map(|c| MudroomPhotoChoice {
                    camera: c,
                    time_ms: 1_000 + u32::from(c) * 500,
                    image: format!("data:image/png;base64,{}", ["AAAA", "BBBB", "CCCC"][c as usize]),
                })
                .collect();
            mud.photo_editing = true;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        let lay = picker_layout_for(&s, &h.data.mudroom);
        let slot = slot_photo_rect(&s.view, &h.data.mudroom).unwrap();
        assert!((lay.preview[2] / lay.preview[3] - slot[2] / slot[3]).abs() < 0.001, "the preview keeps the poster slot's aspect ratio");
        assert!(lay.preview[2] >= 360.0 && lay.preview[3] >= 180.0, "the hero preview is big across the top: {:?}", lay.preview);
        for b in [lay.prev, lay.next, lay.zoom_out, lay.zoom_in] {
            assert!(b[2] == PICKER_BTN_W, "all four rectangle buttons share the same width: {b:?}");
        }
        assert!(lay.prev[3] == PICKER_ARROW_H && lay.next[3] == PICKER_ARROW_H, "the left/right buttons are compact rectangles: {:?} {:?}", lay.prev, lay.next);
        assert!(lay.prev[3] <= 56.0 && lay.prev[2] / lay.prev[3] <= 1.6, "arrows are not stretched full-height keys: {:?}", lay.prev);
        assert!(lay.prev[1] >= lay.preview[1] && lay.prev[1] + lay.prev[3] < lay.zoom_out[1], "arrows sit above the zoom row: {:?} vs {:?}", lay.prev, lay.zoom_out);
        assert!(lay.prev[0] + lay.prev[2] <= lay.preview[0] && lay.next[0] >= lay.preview[0] + lay.preview[2], "previous/next sit left and right of the photo");
        assert!(lay.zoom_out[0] == lay.prev[0] && lay.zoom_in[0] == lay.next[0], "zoom-out aligns with previous, zoom-in with next");
        assert!(lay.zoom_out[1] > lay.prev[1] + lay.prev[3] && lay.zoom_in[1] > lay.next[1] + lay.next[3], "zoom buttons sit beneath the big arrows");
        assert!(lay.frame[0] <= lay.preview[0] && lay.frame[1] <= lay.preview[1] && lay.frame[0] + lay.frame[2] >= lay.preview[0] + lay.preview[2] && lay.frame[1] + lay.frame[3] >= lay.preview[1] + lay.preview[3], "the yellow rectangle surrounds just the big photo: {:?} vs {:?}", lay.frame, lay.preview);
        assert!(lay.frame[0] + lay.frame[2] < lay.next[0] && lay.prev[0] + lay.prev[2] < lay.frame[0], "the buttons sit outside the photo's yellow rectangle");

        assert!(h.texts.iter().any(|t| t == "PHOTO"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "1 / 3"), "one photo at a time with an index: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "scroll to zoom"), "the zoom hint lives subtly under the chooser: {:?}", h.texts);
        let source = picker_source_rect(&s.view, &h.data.mudroom).expect("the poster source photo");
        assert!(source[1] >= lay.panel[1] + lay.panel[3] + PICKER_SOURCE_GAP - 0.01, "the source photo stays visible below the big view");
        assert!(source[1] + source[3] <= 480.0 && source[0] >= 0.0 && source[0] + source[2] <= 640.0, "the source photo stays on screen: {source:?}");
        assert!(picker_poster_shift(&s.view, &h.data.mudroom) > 0.0, "the poster slides down to clear the big view");
        assert!(!h.texts.iter().any(|t| t.contains("KEEP") || t.contains("CLICK TO USE")), "no descriptive copy or keep button: {:?}", h.texts);
        assert!(
            !h.texts.iter().any(|t| t.contains("RIGHT") || t.contains("BIG FRONT") || t.contains("RACE CAM") || t.contains("00:01.") || t.contains("00:02.")),
            "the picker shows neither the camera view nor the timestamp: {:?}",
            h.texts
        );
        assert!(!h.texts.iter().any(|t| t.contains("USE THIS PHOTO")), "the chooser has no Use This Photo button: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Continue"), "after a race the lower-right button says Continue: {:?}", h.texts);
        // Right arrow steps to the second shot and updates the draft camera and photo without leaving the chooser.
        h.data.dirty.mudroom = false;
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.next)), "", vec![]);
        assert_eq!(h.data.mudroom.draft.cam, 1);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,BBBB"));
        assert!(h.data.mudroom.photo_editing);
        assert!(!h.data.dirty.mudroom, "stepping through photos does not rewrite mudroom.json every click");
        // The keyboard arrows (the app maps left/right to NavPress::Move) step the picker too.
        let _ = h.frame(&mut s, &net, None, "", vec![Key::Nav(NavPress::Move(Dir::Right))]);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,CCCC"), "keyboard right steps to the next photo");
        let _ = h.frame(&mut s, &net, None, "", vec![Key::Nav(NavPress::Move(Dir::Left))]);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,BBBB"), "keyboard left steps back");
        let _ = h.frame(&mut s, &net, None, "", vec![Key::Arrow(Dir::Right)]);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,CCCC"));
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.prev)), "", vec![]);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,BBBB"));
        // Continue in the lower-right corner closes the chooser (staying in the editor); Back returns to the wall.
        let _ = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(!h.data.mudroom.photo_editing);
        assert!(h.data.dirty.mudroom, "Continue persists the chosen photo");
        assert_eq!(h.data.mudroom.open, MudroomOpen::Make, "closing the chooser stays in the editor");
        let _ = h.frame(&mut s, &net, Some([66.0, 430.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Wall);
    }

    #[test]
    fn zoom_buttons_are_big_show_their_keybindings_on_hover_and_step_the_photo() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.draft.title = "ZOOM BUTTONS".into();
            mud.finish_draft_run(99_000, 0);
            mud.photo_choices = (0..3)
                .map(|c| MudroomPhotoChoice {
                    camera: c,
                    time_ms: 1_000 + u32::from(c) * 500,
                    image: format!("data:image/png;base64,{}", ["AAAA", "BBBB", "CCCC"][c as usize]),
                })
                .collect();
            mud.photo_editing = true;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        let lay = picker_layout_for(&s, &h.data.mudroom);
        assert!(lay.zoom_in[2] >= 60.0 && lay.zoom_in[3] >= 30.0 && lay.zoom_out[2] >= 60.0 && lay.zoom_out[3] >= 30.0, "the zoom buttons are big: {:?} {:?}", lay.zoom_out, lay.zoom_in);
        assert!(lay.zoom_out[0] == lay.prev[0] && lay.zoom_in[0] == lay.next[0], "left column aligns previous with zoom-out, right column aligns next with zoom-in");
        assert!(lay.zoom_out[1] > lay.prev[1] + lay.prev[3] && lay.zoom_in[1] > lay.next[1] + lay.next[3], "zoom buttons sit at the bottom of the side columns");
        // Hovering a zoom button tells its keyboard binding.
        let _ = h.frame_hover(&mut s, &net, rect_center(lay.zoom_in));
        assert!(h.texts.iter().any(|t| t == "Zoom in  (+ / = / Up)"), "zoom-in hover shows the keybinding: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("Zoom out")), "only the hovered button's tooltip shows: {:?}", h.texts);
        let _ = h.frame_hover(&mut s, &net, rect_center(lay.zoom_out));
        assert!(h.texts.iter().any(|t| t == "Zoom out  (- / Down)"), "zoom-out hover shows the keybinding: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("Zoom in")), "only the hovered button's tooltip shows: {:?}", h.texts);
        // Clicking the buttons zooms in and out without rewriting mudroom.json yet.
        h.data.dirty.mudroom = false;
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.zoom_in)), "", vec![]);
        assert!(s.photo_zoom > 1.2, "the zoom-in button enlarges the photo: {}", s.photo_zoom);
        assert_eq!(h.data.mudroom.draft.zoom, s.photo_zoom);
        let zoomed = s.photo_zoom;
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.zoom_out)), "", vec![]);
        assert!(s.photo_zoom < zoomed, "the zoom-out button shrinks the photo: {} vs {zoomed}", s.photo_zoom);
        assert!(!h.data.dirty.mudroom, "zoom button clicks defer the mudroom.json write until Continue");
        // The same zoom steps work from the keyboard (+ / = and -).
        let before = s.photo_zoom;
        let _ = h.frame(&mut s, &net, None, "", vec![Key::ZoomIn]);
        assert!(s.photo_zoom > before, "keyboard zoom-in works: {} vs {before}", s.photo_zoom);
        let zoomed = s.photo_zoom;
        let _ = h.frame(&mut s, &net, None, "", vec![Key::ZoomOut]);
        assert!(s.photo_zoom < zoomed, "keyboard zoom-out works: {} vs {zoomed}", s.photo_zoom);
        // Up and down arrow keys also zoom in and out.
        let before = s.photo_zoom;
        let _ = h.frame(&mut s, &net, None, "", vec![Key::Arrow(Dir::Up)]);
        assert!(s.photo_zoom > before, "keyboard up arrow zooms in: {} vs {before}", s.photo_zoom);
        let zoomed = s.photo_zoom;
        let _ = h.frame(&mut s, &net, None, "", vec![Key::Arrow(Dir::Down)]);
        assert!(s.photo_zoom < zoomed, "keyboard down arrow zooms out: {} vs {zoomed}", s.photo_zoom);
    }

    #[test]
    fn photo_picker_preview_matches_every_lineup_slot_layout() {
        // Each poster layout cell shape (2-slot wide, 3-slot portrait, 4..8 slot rows) has its own aspect ratio.
        for slots in SLOT_OPTS {
            let cells = lineup_cells(slots);
            for cell in cells {
                let pic = lineup_picture(cell);
                let aspect = pic[2] / pic[3];
                let lay = picker_layout(aspect);
                assert!((lay.preview[2] / lay.preview[3] - aspect).abs() < 0.001, "slots {slots}: preview keeps {aspect}");
            }
        }
        let hero = big_hero_rect();
        let lay = picker_layout(hero[2] / hero[3]);
        assert!((lay.preview[2] / lay.preview[3] - hero[2] / hero[3]).abs() < 0.001);
        assert!(lay.panel[0] >= 0.0 && lay.panel[0] + lay.panel[2] <= 640.0, "the big panel fits the screen width");
        assert!(lay.preview[2] >= 360.0, "the hero photo fills most of the top width");
        assert!(lay.prev[0] < lay.preview[0] && lay.next[0] > lay.preview[0], "arrows sit left and right of the photo");
        assert!(lay.prev[2] == lay.zoom_in[2] && lay.next[2] == lay.zoom_out[2], "previous/next and zoom buttons have the same width");
        assert!((lay.frame[2] - lay.preview[2] - 4.0).abs() < 0.01 && (lay.frame[3] - lay.preview[3] - 4.0).abs() < 0.01, "the yellow rectangle hugs just the big photo");
    }

    #[test]
    fn a_slower_attempt_keeps_the_best_photo_as_the_selected_chooser_option() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.draft.title = "OLD SHOT".into();
            mud.finish_draft_run(99_000, 0);
            mud.draft.photo_image = Some("data:image/png;base64,OLD".into());
            mud.draft.cam = 1;
            mud.photo_choices = (1..4)
                .map(|c| MudroomPhotoChoice {
                    camera: c,
                    time_ms: 1_000 + c as u32 * 500,
                    image: format!("data:image/png;base64,{}", ["NEW0", "NEW1", "NEW2"][c as usize - 1]),
                })
                .collect();
            // The stored better-run photo is the first chooser option (and matches the current photo: selected).
            mud.photo_choices.insert(0, MudroomPhotoChoice {
                camera: 1, time_ms: 99_000, image: "data:image/png;base64,OLD".into(),
            });
            mud.photo_editing = true;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        let lay = picker_layout_for(&s, &h.data.mudroom);
        assert!(h.texts.iter().any(|t| t == "PHOTO"), "the picker heading is a single word: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "1 / 4"), "the stored shot is the selected first option: {:?}", h.texts);
        assert_eq!(s.photo_index, 0, "the stored photo is selected by default");
        assert!(
            !h.texts.iter().any(|t| t.contains("BIG FRONT") || t.contains("RIGHT") || t.contains("RACE CAM")),
            "no camera view name in the picker: {:?}",
            h.texts
        );
        assert!(!h.texts.iter().any(|t| t == "BIG FRONT 01:39.00"), "no camera view and timestamp label: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("KEEP") || t.contains("NEW SHOTS") || t.contains("CLICK")), "no keep button or descriptive copy: {:?}", h.texts);
        // The stored best photo is current by default; stepping to another applies it, and the old option remains.
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,OLD"));
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.next)), "", vec![]);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,NEW0"));
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.prev)), "", vec![]);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,OLD"));
        // Continue closes the chooser keeping the stored photo; the editor uses the same one-word PHOTO button.
        let _ = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(!h.data.mudroom.photo_editing);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Make);
        assert_eq!(h.data.mudroom.draft.photo_image.as_deref(), Some("data:image/png;base64,OLD"));
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "PHOTO"), "the editor's gold button says PHOTO: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("CHANGE PHOTO") || t.contains("4:3 RACE SHOT")), "no longer caption: {:?}", h.texts);
    }

    #[test]
    fn the_event_name_updates_the_poster_while_typing() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.open = MudroomOpen::Make;
            mud.draft.title = "A".into();
            mud.draft.time_ms = Some(101_200);
            mud.draft.track = "FARM ROAD 29".into();
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);

        // Focus the EVENT NAME box and type a second character: the poster follows while the box is still edited.
        let _ = h.frame(&mut s, &net, Some([75.0, 137.0]), "", vec![]);
        let _ = h.frame(&mut s, &net, None, "b", vec![]);
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert_eq!(h.data.mudroom.draft.title, "A", "not committed until the field is left");
        assert!(h.texts.iter().any(|t| t == "AB"), "poster shows the uppercase typed title: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Ab"), "the input still shows its buffer: {:?}", h.texts);

        // Deleting the second character drops the poster back to "A".
        let _ = h.frame(&mut s, &net, None, "", vec![crate::bitmap::ui::Key::Backspace]);
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(!h.texts.iter().any(|t| t == "AB"), "poster no longer shows the old title: {:?}", h.texts);
        assert_eq!(h.data.mudroom.draft.title, "A");
    }

    #[test]
    fn draft_race_again_races_the_previous_run_as_a_soft_ghost() {
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack {
            file: "TPARK.SIT".into(),
            name: "Farm Road 29".into(),
            race_type: "circuit".into(),
            ..Default::default()
        });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        {
            let d = &mut h.data.mudroom.draft;
            d.title = "SOFT GHOST RUN".into();
            d.time_ms = Some(101_200);
            d.wheels_lost = 2;
            d.runs = 1;
            d.ghost_replay = Some("MY PREVIOUS RUN".into());
            d.ghost_truck = Some("BIGFOOT.TRK".into());
        }
        h.data.mudroom.open = MudroomOpen::Make;
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "GO"), "the action key is just GO: {:?}", h.texts);
        // GO AGAIN sits at the standard lower-right action spot.
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        let req = actions
            .iter()
            .find_map(|a| match a {
                MenuAction::StartRace(req) => Some(req),
                _ => None,
            })
            .expect("GO AGAIN starts a race");
        let ghost = req.ghost.as_ref().expect("previous run as soft ghost");
        assert_eq!(ghost.replay_text.as_deref(), Some("MY PREVIOUS RUN"));
        assert_eq!(ghost.truck, "BIGFOOT.TRK");
        assert_eq!(h.data.mudroom.pending_race.as_ref().map(|p| p.kind.as_str()), Some("draft"));
    }

    #[test]
    fn racing_an_event_carries_every_other_racers_ghost() {
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack { file: "JUNK.SIT".into(), name: "Scrapyard Run".into(), race_type: "circuit".into(), ..Default::default() });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let pid = h.data.mudroom.player_id.clone();
        {
            let ev = h.data.mudroom.event_mut(FIRST_EVENT_ID).unwrap();
            ev.racers[0].ghost_replay = Some("HOST GHOST".into());
            ev.racers[0].ghost_truck = Some("BIGFOOT.TRK".into());
            ev.racers[1].ghost_replay = Some("RABBIT GHOST".into());
            ev.racers[1].ghost_truck = Some("RABBIT.TRK".into());
            // My own racer row (fixture's SAM slot) has a ghost too; it must not be in my race.
            if let Some(me) = ev.racers.iter_mut().find(|r| r.id == pid) {
                me.ghost_replay = Some("MY OWN GHOST".into());
            }
        }
        let _ = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        let req = actions.iter().find_map(|a| match a {
            MenuAction::StartRace(req) => Some(req),
            _ => None,
        }).expect("RACE starts a race");
        let ghost = req.ghost.as_ref().expect("ghosts from the event's racers");
        assert_eq!(ghost.replay_text.as_deref(), Some("HOST GHOST"));
        assert_eq!(ghost.truck, "BIGFOOT.TRK");
        assert_eq!(ghost.extra.len(), 1);
        assert_eq!(ghost.extra[0].replay_text, "RABBIT GHOST");
        assert_eq!(ghost.extra[0].truck, "RABBIT.TRK");
    }

    #[test]
    fn hard_and_firm_events_send_solid_ghosts_with_their_modes() {
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack { file: "JUNK.SIT".into(), name: "Farm Road 29".into(), race_type: "circuit".into(), ..Default::default() });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack { file: "JUNK2.SIT".into(), name: "Scrapyard Run".into(), race_type: "circuit".into(), ..Default::default() });
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        for (mode, firm_expected, hard_expected, elastic_expected) in [
            ("soft", false, false, false),
            ("hard", false, true, false),
            ("firm", true, true, false),
            ("elastic_soft", false, false, true),
            ("elastic_hard", false, true, true),
            ("elastic_firm", true, true, true),
        ] {
            {
                let ev = h.data.mudroom.event_mut(FIRST_EVENT_ID).unwrap();
                ev.rules.track = "FARM ROAD 29".into();
                ev.rules.track_file = Some("JUNK.SIT".into());
                ev.rules.ghost = mode.into();
                ev.racers[0].ghost_replay = Some("HOST GHOST".into());
                ev.racers[0].ghost_truck = Some("BIGFOOT.TRK".into());
            }
            let _ = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
            let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
            let req = actions.iter().find_map(|a| match a {
                MenuAction::StartRace(req) => Some(req),
                _ => None,
            }).unwrap_or_else(|| panic!("GO starts a {mode} race"));
            let ghost = req.ghost.as_ref().expect("ghosts from the event");
            assert_eq!(ghost.hard, hard_expected, "HARD and FIRM (and their Elastic permutations) send solid ghosts: {mode}");
            assert_eq!(ghost.firm, firm_expected, "only FIRM ghosts (and Elastic Firm) are knockable off course: {mode}");
            assert_eq!(ghost.elastic, elastic_expected, "Elastic permutations warp recorded ghosts: {mode}");
            assert_eq!(ghost.replay_text.as_deref(), Some("HOST GHOST"));
            assert_eq!(ghost.live_slot.is_some(), hard_expected, "{mode} live-slot behavior");
            assert_eq!(ghost.grid_slots, if hard_expected { vec![0] } else { Vec::new() }, "{mode} ghost grid");
        }
    }

    #[test]
    fn a_new_draft_takes_track_laps_and_condition_from_the_races_screen() {
        use crate::bitmap::context::RaceConfig;
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack {
            file: "LEARNING.SIT".into(),
            name: "Learning To Fly".into(),
            race_type: "circuit".into(),
            default_laps: 2,
            ..Default::default()
        });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        h.race_config = Some(RaceConfig {
            mode: "circuit".into(),
            track: "LEARNING.SIT".into(),
            laps: 5,
            difficulty: 1,
            game_mode: "default".into(),
            opponents: Vec::new(),
            weather: Some(6),
            free_roam: false,
            spectator: false,
            playable: true,
        });
        h.data.mudroom.new_draft();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert_eq!(h.data.mudroom.draft.track, "LEARNING TO FLY");
        assert_eq!(h.data.mudroom.draft.track_file.as_deref(), Some("LEARNING.SIT"));
        assert_eq!(h.data.mudroom.draft.laps, 5);
        assert_eq!(h.data.mudroom.draft.condition, "DUSK");
        assert!(h.texts.iter().any(|t| t == "Back"), "before the first race the lower-left button says Back: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Continue"), "no Continue before a race: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "LEARNING TO FLY"), "the poster carries the Races setup: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t.contains("5 Laps") && t.contains("Dusk")), "{:?}", h.texts);
        // The GO RACE button starts a race on that exact Races setup.
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        let req = actions.iter().find_map(|a| match a {
            MenuAction::StartRace(req) => Some(req),
            _ => None,
        }).expect("GO RACE starts a race");
        assert_eq!(req.track, "LEARNING.SIT");
        assert_eq!(req.laps, 5);
        assert_eq!(req.weather, Some(6));
    }

    #[test]
    fn every_races_weather_name_stays_itself_and_snow_does_not_become_rain() {
        for (i, cond) in CONDITIONS.iter().enumerate() {
            assert_eq!(condition_for_weather(i as u32), *cond);
            assert_eq!(weather_index(cond), i as u32);
        }
        assert_eq!(clean_condition("Storm"), "RAIN");
        use crate::bitmap::context::RaceConfig;
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack {
            file: "LEARNING.SIT".into(),
            name: "Learning To Fly".into(),
            race_type: "circuit".into(),
            default_laps: 2,
            ..Default::default()
        });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        h.race_config = Some(RaceConfig {
            mode: "circuit".into(),
            track: "LEARNING.SIT".into(),
            laps: 3,
            difficulty: 1,
            game_mode: "default".into(),
            opponents: Vec::new(),
            weather: Some(5),
            free_roam: false,
            spectator: false,
            playable: true,
        });
        h.data.mudroom.new_draft();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert_eq!(h.data.mudroom.draft.condition, "SNOW");
        assert!(h.texts.iter().any(|t| t.contains("Snow")), "the poster says Snow: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t.contains("Rain") || t.contains("Weather")), "not Rain or a Weather suffix: {:?}", h.texts);
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        let req = actions.iter().find_map(|a| match a {
            MenuAction::StartRace(req) => Some(req),
            _ => None,
        }).expect("GO RACE starts a race");
        assert_eq!(req.weather, Some(5), "Snow stays weather 5");
    }

    #[test]
    fn a_new_event_keeps_its_entries_across_a_trip_to_the_races_screen() {
        use crate::bitmap::context::RaceConfig;
        let mut h = Harness::new();
        h.catalog.tracks.push(omc_rules::catalog::CatalogTrack {
            file: "LEARNING.SIT".into(),
            name: "Learning To Fly".into(),
            race_type: "circuit".into(),
            default_laps: 2,
            ..Default::default()
        });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            ctx.data.mudroom.new_draft();
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        // Type the event title in the editor and change settings.
        let _ = h.frame(&mut s, &net, Some([75.0, 142.0]), "", vec![]);
        let _ = h.frame(&mut s, &net, None, "TRACK DAY", vec![]);
        h.data.mudroom.draft.slots = 5;
        h.data.mudroom.draft.attempts = 2;
        h.data.mudroom.draft.ghost = "hard".into();
        // Back under the boots returns to the wall (still in the middle of the event).
        let _ = h.frame(&mut s, &net, Some([66.0, 430.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Wall);
        assert_eq!(h.data.mudroom.draft.title, "TRACK DAY", "the typed title is committed when leaving");
        assert_eq!(h.data.mudroom.draft.slots, 5);
        assert_eq!(h.data.mudroom.draft.attempts, 2);
        assert_eq!(h.data.mudroom.draft.ghost, "hard");
        // Go to Races and change track/laps/weather; coming back remakes the Mudroom screen from saved state.
        h.race_config = Some(RaceConfig {
            mode: "circuit".into(),
            track: "LEARNING.SIT".into(),
            laps: 5,
            difficulty: 1,
            game_mode: "default".into(),
            opponents: Vec::new(),
            weather: Some(5),
            free_roam: false,
            spectator: false,
            playable: true,
        });
        let mut s2 = h.with(&net, |ctx| Mudroom::new(ctx)).0;
        // The wall's NEW EVENT resumes the untimed draft instead of resetting it.
        let _ = h.frame(&mut s2, &net, Some([64.0, 200.0]), "", vec![]);
        let _ = h.frame(&mut s2, &net, None, "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Make);
        let d = &h.data.mudroom.draft;
        assert_eq!(d.title, "TRACK DAY");
        assert_eq!(d.slots, 5);
        assert_eq!(d.attempts, 2);
        assert_eq!(d.ghost, "hard");
        // Track, laps and weather follow the Races screen as usual.
        assert_eq!(d.track, "LEARNING TO FLY");
        assert_eq!(d.track_file.as_deref(), Some("LEARNING.SIT"));
        assert_eq!(d.laps, 5);
        assert_eq!(d.condition, "SNOW");
        assert!(h.texts.iter().any(|t| t == "TRACK DAY"), "the poster still shows the title: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Back"), "before the first race the lower-left button says Back: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Continue"), "no Continue before a race: {:?}", h.texts);
    }

    #[test]
    fn the_wall_scrolls_both_ways_and_the_arrows_work_over_posters() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let (_, _) = h.frame(&mut s, &net, None, "", vec![]);
        assert_eq!(s.wall_scroll, 0.0);
        // The right arrow sits over the third flyer's clipped corner: its click must still scroll the wall.
        let (_, _) = h.frame(&mut s, &net, Some([616.0, 388.0]), "", vec![]);
        assert!((s.wall_scroll - PITCH).abs() < 0.1, "right arrow scrolled to {}", s.wall_scroll);
        // The left arrow scrolls back.
        let (_, _) = h.frame(&mut s, &net, Some([24.0, 388.0]), "", vec![]);
        assert!(s.wall_scroll.abs() < 0.1, "left arrow scrolled to {}", s.wall_scroll);
        // Left and right arrow keys scroll too.
        let (_, _) = h.frame(&mut s, &net, None, "", vec![Key::Arrow(Dir::Right)]);
        assert!((s.wall_scroll - PITCH).abs() < 0.1, "right key scrolled to {}", s.wall_scroll);
        // A horizontal swipe/wheel right moves the flyers right (back toward the start); left moves them left.
        let (_, _) = h.frame_scroll(&mut s, &net, Some([300.0, 250.0]), 0.0, 1.0);
        assert!((s.wall_scroll - (PITCH - 64.0)).abs() < 0.1, "horizontal swipe right moved to {}", s.wall_scroll);
        let (_, _) = h.frame_scroll(&mut s, &net, Some([300.0, 250.0]), 0.0, -1.0);
        assert!((s.wall_scroll - PITCH).abs() < 0.1, "horizontal swipe left moved to {}", s.wall_scroll);
        // With the wall scrolled, the New Event plate has moved off to the left with the posters.
        let new_x = 7.0 - s.wall_scroll;
        assert!(new_x + 114.0 < 0.0, "New Event should be scrolled off: x={new_x}");
        // Clicking where the New Event plate used to be now hits the first flyer under it, not New Event.
        let (_, _) = h.frame(&mut s, &net, Some([60.0, 200.0]), "", vec![]);
        assert!(matches!(h.data.mudroom.open, MudroomOpen::Detail { .. }), "opened {:?}", h.data.mudroom.open);
    }

    #[test]
    fn the_wall_shows_a_disabled_go_until_an_event_is_selected() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        assert!(h.texts.iter().any(|t| t == "GO"), "the wall bar keeps its disabled GO key before an event is opened: {:?}", h.texts);
        assert!(!actions.iter().any(|a| matches!(a, MenuAction::StartRace(_))), "disabled GO starts nothing");
        for main in ["Driver Check-in", "Races", "Garage", "Multiplayer"] {
            assert!(h.texts.iter().any(|t| t == main), "the rest of the main bar stays: {main}: {:?}", h.texts);
        }
        // Selecting a race-able event opens its detail, where its GO key is active.
        let (_, _) = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "GO"), "the selected race-able event shows GO: {:?}", h.texts);
    }

    #[test]
    fn the_big_poster_page_is_full_height_with_continue_after_a_race() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let _ = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        assert!(matches!(h.data.mudroom.open, MudroomOpen::Detail { .. }));
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Back"), "an event the player has raced keeps Back under the boots: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Continue"), "no Continue under the boots: {:?}", h.texts);
        for main in ["Driver Check-in", "Garage", "Multiplayer"] {
            assert!(!h.texts.iter().any(|t| t == main), "no main menu buttons on the big poster page: {main}: {:?}", h.texts);
        }
        assert!(h.texts.iter().any(|t| t == "GO"), "the event action uses the same GO key: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "2 Attempts Left"), "the attempts left sits under GO: {:?}", h.texts);
        // Back under the boots returns to the wall.
        let _ = h.frame(&mut s, &net, Some([66.0, 430.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Wall);
    }

    #[test]
    fn a_full_event_shows_a_disabled_go_with_event_full_under_it() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            ctx.data.mudroom.open = MudroomOpen::Detail { id: "heights".into() };
            Mudroom::new(ctx)
        });
        // A stranger (not in the full lineup, not the host) sees the full event state.
        h.data.mudroom.player_id = "stranger".into();
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "GO"), "the standard GO key is drawn disabled: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "EVENT FULL"), "EVENT FULL sits under the key: {:?}", h.texts);
        let (_, actions) = h.frame(&mut s, &net, Some([567.0, 430.0]), "", vec![]);
        assert!(!actions.iter().any(|a| matches!(a, MenuAction::StartRace(_))), "the disabled GO starts nothing");
    }

    #[test]
    fn leaving_a_timed_draft_marks_it_dirty_so_the_local_save_keeps_it() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.draft.title = "WIP EVENT".into();
            mud.finish_draft_run(101_200, 0);
            Mudroom::new(ctx)
        });
        h.data.dirty.mudroom = false;
        let _ = h.frame(&mut s, &net, Some([66.0, 430.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Wall);
        assert!(h.data.mudroom.request_post.is_none(), "leaving the editor saves locally; upload waits for Share");
        assert!(h.data.dirty.mudroom, "and the local mudroom.json write must include the saved draft");
    }

    #[test]
    fn zero_attempts_left_stays_by_the_disabled_go_key() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            let ev = ctx.data.mudroom.events.iter_mut().find(|e| e.racer(&pid).is_some()).unwrap();
            let limit = ev.rules.attempts.max(1) as u32;
            let id = ev.id.clone();
            let me = ev.racers.iter_mut().find(|r| r.id == pid).unwrap();
            me.attempts = limit;
            ctx.data.mudroom.open = MudroomOpen::Detail { id };
            m
        });
        let (_, actions) = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(h.texts.iter().any(|t| t == "0 Attempts Left"), "zero attempts left sits above disabled GO: {:?}", h.texts);
        assert!(!actions.iter().any(|a| matches!(a, MenuAction::StartRace(_))), "disabled GO starts nothing");
    }

    #[test]
    fn the_bottom_server_line_and_share_follow_connection_state() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            ctx.data.mudroom.server = String::new();
            ctx.data.mudroom.online = None;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Connect to a server to share events on the internet."), "no-server bottom line: {:?}", h.texts);
        // Open an event already confirmed on the server: Share copies its link (disabled offline) with a prompt.
        h.data.mudroom.event_mut("scrapyard").unwrap().local = false;
        let _ = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Connect to a Mudroom server to share"), "offline Share prompt: {:?}", h.texts);
        let (_, actions) = h.frame(&mut s, &net, Some([565.0, 362.0]), "", vec![]);
        assert!(!actions.iter().any(|a| matches!(a, MenuAction::CopyText(_))), "disabled Share copies nothing");
        // A connected configured server shows its host and enables Share.
        let mut s2 = h.with(&net, |ctx| {
            ctx.data.mudroom.server = "http://example.com/".into();
            ctx.data.mudroom.online = Some(true);
            ctx.data.mudroom.open = MudroomOpen::Wall;
            Mudroom::new(ctx)
        }).0;
        let _ = h.frame(&mut s2, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Using example.com mudroom server for sharing"), "server bottom line: {:?}", h.texts);
        let _ = h.frame(&mut s2, &net, Some([200.0, 274.0]), "", vec![]);
        let (_, actions) = h.frame(&mut s2, &net, Some([565.0, 362.0]), "", vec![]);
        let copied = actions
            .iter()
            .find_map(|a| match a {
                MenuAction::CopyText(url) => Some(url.clone()),
                _ => None,
            })
            .expect("connected Share copies the event link");
        assert!(copied.starts_with("http://example.com/e/"), "{copied}");
        assert!(copied.contains("?v="), "Share appends a fresh cache-busting timestamp: {copied}");
        assert_eq!(s2.share_tag.as_ref().map(|(t, _)| t.as_str()), Some("Link Copied"), "the Share tag flashes Link Copied");
        let _ = h.frame(&mut s2, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Link Copied"), "Link Copied replaces the Share status tag: {:?}", h.texts);
    }

    #[test]
    fn a_blank_new_event_is_not_tagged_shared() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.open = MudroomOpen::Make;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(!h.texts.iter().any(|t| t == "SHARED"), "a blank new draft is not shared: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Share"));
        // Saving a timed draft locally still carries no SHARED tag until the server confirms it.
        h.data.mudroom.draft.title = "FRESH".into();
        h.data.mudroom.finish_draft_run(99_000, 0);
        let _ = h.frame(&mut s, &net, Some([565.0, 362.0]), "", vec![]);
        assert!(h.data.mudroom.request_post.is_none(), "new local draft Share is disabled with no saved event");
        assert!(!h.texts.iter().any(|t| t == "SHARED"));
    }

    #[test]
    fn local_events_show_local_and_share_requests_upload() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            ctx.data.mudroom.server = "http://example.com".into();
            ctx.data.mudroom.online = Some(true);
            let ev = ctx.data.mudroom.events.first_mut().unwrap();
            ev.id = "local-scrapyard-1".into();
            ev.host_id = pid;
            ev.local = true;
            ev.host_name = "Sam".into();
            ctx.data.mudroom.open = MudroomOpen::Detail { id: ev.id.clone() };
            m
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(!h.texts.iter().any(|t| t == "SHARED" || t.contains("LOCAL")), "local events carry no status label at all: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Share"));
        // Clicking Share uploads the local event instead of copying a non-server URL yet.
        let (_, actions) = h.frame(&mut s, &net, Some([565.0, 362.0]), "", vec![]);
        assert!(!actions.iter().any(|a| matches!(a, MenuAction::CopyText(_))));
        assert_eq!(
            h.data.mudroom.request_post,
            Some(MudroomPostRequest { event_id: "local-scrapyard-1".into(), share: true }),
            "Share uploads a local event and marks it for link copying"
        );
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "SHARING…"), "the Share tag shows the upload in progress: {:?}", h.texts);
        // A shared event shows SHARED in the same tag above Share, and no left-hand plate.
        // Before the server confirms an event (and with only local seeded fixtures), nothing is tagged SHARED.
        let mut h2 = Harness::new();
        let (mut s2, _) = h2.with(&net, |ctx| {
            ctx.data.mudroom.server = "http://example.com".into();
            ctx.data.mudroom.online = Some(true);
            let m = Mudroom::new(ctx);
            ctx.data.mudroom.open = MudroomOpen::Wall;
            m
        });
        let _ = h2.frame(&mut s2, &net, None, "", vec![]);
        assert!(!h2.texts.iter().any(|t| t == "SHARED"), "seeded local fixtures carry no SHARED tag: {:?}", h2.texts);
        // A server-confirmed event shows SHARED on its event page and wall flyer.
        h2.data.mudroom.events.iter_mut().find(|e| e.id == "heights").unwrap().local = false;
        h2.data.mudroom.open = MudroomOpen::Detail { id: "heights".into() };
        let _ = h2.frame(&mut s2, &net, None, "", vec![]);
        assert!(h2.texts.iter().any(|t| t == "SHARED"), "the event page tags its Share key SHARED: {:?}", h2.texts);
        assert!(!h2.texts.iter().any(|t| t == "SERVER EVENT" || t == "SERVER"));
        // The wall's shared small posters carry the compact SHARED tape-corner tag; local flyers carry none.
        h2.data.mudroom.open = MudroomOpen::Wall;
        let _ = h2.frame(&mut s2, &net, None, "", vec![]);
        assert!(!h2.texts.iter().any(|t| t.contains("LOCAL")), "local wall flyers carry no tag: {:?}", h2.texts);
        assert!(h2.texts.iter().any(|t| t == "SHARED"), "server-confirmed wall flyers are tagged SHARED: {:?}", h2.texts);
    }

    #[test]
    fn a_link_s_server_is_not_overwritten_by_the_default_server_setting() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            ctx.data.settings.net.mudroom_server = "https://default.example".into();
            ctx.data.mudroom.server = "https://link.example".into();
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert_eq!(h.data.mudroom.server, "https://link.example");
    }

    #[test]
    fn stepping_the_picker_on_an_event_updates_the_racers_shot() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            let ev = ctx.data.mudroom.events.iter_mut().find(|e| e.racer(&pid).is_some()).unwrap();
            let id = ev.id.clone();
            let me = ev.racers.iter_mut().find(|r| r.id == pid).unwrap();
            me.shot_image = None;
            let mud = &mut ctx.data.mudroom;
            mud.open = MudroomOpen::Detail { id };
            mud.photo_choices = (0..12)
                .map(|c| MudroomPhotoChoice {
                    camera: c % 3,
                    time_ms: 1_000 + c as u32 * 100,
                    image: format!("data:image/png;base64,{}", "B".repeat(8 + c as usize)),
                })
                .collect();
            mud.photo_editing = true;
            m
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        let lay = picker_layout_for(&s, &h.data.mudroom);
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.next)), "", vec![]);
        let _ = h.frame(&mut s, &net, Some(rect_center(lay.prev)), "", vec![]);
        let pid = h.data.mudroom.player_id.clone();
        let open = h.data.mudroom.open.clone();
        let MudroomOpen::Detail { id } = open else { panic!("detail") };
        let shot = h.data.mudroom.event(&id).and_then(|e| e.racer(&pid)).and_then(|r| r.shot_image.clone());
        assert_eq!(shot.as_deref(), Some(h.data.mudroom.photo_choices[0].image.as_str()));
    }

    #[test]
    fn the_photo_picker_clears_the_lower_right_continue_key() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            mud.draft.title = "FULL CHOOSER".into();
            mud.finish_draft_run(99_000, 0);
            mud.photo_choices = (0..12)
                .map(|c| MudroomPhotoChoice {
                    camera: c % 3,
                    time_ms: 1_000 + c as u32 * 100,
                    image: format!("data:image/png;base64,{}", "A".repeat(8 + c as usize)),
                })
                .collect();
            mud.photo_editing = true;
            Mudroom::new(ctx)
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Continue"), "{:?}", h.texts);
        let _ = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(!h.data.mudroom.photo_editing, "Continue below the 12-shot picker closes it");
    }

    #[test]
    fn own_events_toggle_cancel_and_server_posters_discard_with_confirmation() {
        let net = NetView::default();
        let action = [576.0, 81.0];
        let own_discard = [576.0, 113.0];
        let modal_ok = [459.0, 303.0];
        let mut h = Harness::new();
        let (mut s, _) = h.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            let ev = ctx.data.mudroom.events.first_mut().unwrap();
            ev.host_id = pid;
            ev.local = false;
            let id = ev.id.clone();
            ctx.data.mudroom.open = MudroomOpen::Detail { id };
            m
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Cancel Event"), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Discard Poster"), "an uncancelled own event only toggles Cancel Event");
        // The rectangular Cancel Event button toggles immediately: no confirmation dialog, stay on the event page.
        let _ = h.frame(&mut s, &net, Some(action), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Detail { id: "scrapyard".into() });
        assert_eq!(h.data.mudroom.request_cancel, Some(MudroomCancelRequest { event_id: "scrapyard".into(), cancelled: true }));
        assert!(h.data.mudroom.event("scrapyard").is_some());
        assert!(!h.data.mudroom.event("scrapyard").unwrap().cancelled, "the server's answer marks it cancelled");
        // The server answers cancelled: the poster stays, the button toggles to Uncancel Event, and Discard Poster appears below.
        let mut cancelled = h.data.mudroom.event("scrapyard").unwrap().clone();
        cancelled.cancelled = true;
        h.data.mudroom.put_event(cancelled);
        h.data.mudroom.request_cancel = None;
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Uncancel Event"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Discard Poster"), "{:?}", h.texts);
        // Toggling back asks the server to restore it.
        let _ = h.frame(&mut s, &net, Some(action), "", vec![]);
        assert_eq!(h.data.mudroom.request_cancel, Some(MudroomCancelRequest { event_id: "scrapyard".into(), cancelled: false }));
        let mut restored = h.data.mudroom.event("scrapyard").unwrap().clone();
        restored.cancelled = false;
        h.data.mudroom.put_event(restored);
        h.data.mudroom.request_cancel = None;
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Cancel Event"));

        // An unsynced own event toggles locally with no server request; when cancelled it can also be discarded.
        let mut hl = Harness::new();
        let (mut sl, _) = hl.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            let ev = ctx.data.mudroom.events.first_mut().unwrap();
            ev.host_id = pid;
            ev.local = true;
            let id = ev.id.clone();
            ctx.data.mudroom.open = MudroomOpen::Detail { id };
            m
        });
        let _ = hl.frame(&mut sl, &net, None, "", vec![]);
        let _ = hl.frame(&mut sl, &net, Some(action), "", vec![]);
        assert_eq!(hl.data.mudroom.open, MudroomOpen::Detail { id: "scrapyard".into() });
        assert!(hl.data.mudroom.event("scrapyard").unwrap().cancelled);
        assert!(hl.data.mudroom.request_cancel.is_none());
        let _ = hl.frame(&mut sl, &net, None, "", vec![]);
        assert!(hl.texts.iter().any(|t| t == "Uncancel Event"), "{:?}", hl.texts);
        let _ = hl.frame(&mut sl, &net, Some(action), "", vec![]);
        assert!(!hl.data.mudroom.event("scrapyard").unwrap().cancelled);
        // Cancel it again, then discard the cancelled local poster through the confirm dialog.
        let _ = hl.frame(&mut sl, &net, Some(action), "", vec![]);
        let _ = hl.frame(&mut sl, &net, None, "", vec![]);
        let _ = hl.frame(&mut sl, &net, Some(own_discard), "", vec![]);
        assert!(hl.data.mudroom.event("scrapyard").is_some(), "discard still asks first");
        let _ = hl.frame(&mut sl, &net, Some(modal_ok), "", vec![]);
        assert_eq!(hl.data.mudroom.open, MudroomOpen::Wall);
        assert!(hl.data.mudroom.event("scrapyard").is_none());

        // Discarding another presenter's server poster also confirms first, then removes only this client's copy.
        let mut h2 = Harness::new();
        let (mut s2, _) = h2.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            ctx.data.mudroom.open = MudroomOpen::Detail { id: "heights".into() };
            m
        });
        let _ = h2.frame(&mut s2, &net, None, "", vec![]);
        assert!(h2.texts.iter().any(|t| t == "Discard Poster"), "{:?}", h2.texts);
        let _ = h2.frame(&mut s2, &net, Some(action), "", vec![]);
        assert_eq!(h2.data.mudroom.open, MudroomOpen::Detail { id: "heights".into() });
        assert!(h2.data.mudroom.event("heights").is_some());
        let _ = h2.frame(&mut s2, &net, Some(modal_ok), "", vec![]);
        assert_eq!(h2.data.mudroom.open, MudroomOpen::Wall);
        assert!(h2.data.mudroom.request_cancel.is_none(), "discarding a server poster does not delete it for everyone");
        assert!(h2.data.mudroom.events.iter().all(|e| e.id != "heights"));
        assert!(!h2.data.mudroom.known.iter().any(|k| k == "heights" || k == "heights-havoc"));
    }

    #[test]
    fn a_cancelled_event_keeps_its_poster_but_go_is_disabled() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            ctx.data.mudroom.event_mut("heights").unwrap().cancelled = true;
            ctx.data.mudroom.open = MudroomOpen::Detail { id: "heights".into() };
            m
        });
        let _ = h.frame(&mut s, &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "CANCELLED"), "the disabled GO says the event is cancelled: {:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "Discard Poster"), "a cancelled server poster can still be discarded locally");
        assert!(!h.texts.iter().any(|t| t == "Cancel Event"), "an event already cancelled cannot be cancelled again");
        let (_, actions) = h.frame(&mut s, &net, Some([565.0, 430.0]), "", vec![]);
        assert!(!actions.iter().any(|a| matches!(a, MenuAction::StartRace(_))), "GO does not start a cancelled event");
        assert_eq!(h.data.mudroom.open, MudroomOpen::Detail { id: "heights".into() });
        assert!(h.data.mudroom.event("heights").is_some(), "the cancelled poster stays on the wall");

        // The presenter's own cancelled event has no Cancel Event key, but still gets Discard Poster to remove it.
        let mut h2 = Harness::new();
        let (mut s2, _) = h2.with(&net, |ctx| {
            let m = Mudroom::new(ctx);
            let pid = ctx.data.mudroom.player_id.clone();
            let ev = ctx.data.mudroom.event_mut("heights").unwrap();
            ev.host_id = pid;
            ev.cancelled = true;
            ctx.data.mudroom.open = MudroomOpen::Detail { id: "heights".into() };
            m
        });
        let _ = h2.frame(&mut s2, &net, None, "", vec![]);
        assert!(h2.texts.iter().any(|t| t == "Uncancel Event"), "an own cancelled event can be restored: {:?}", h2.texts);
        assert!(h2.texts.iter().any(|t| t == "Discard Poster"), "an own cancelled event can still be removed: {:?}", h2.texts);
        assert!(!h2.texts.iter().any(|t| t == "Cancel Event"));
    }

    #[test]
    fn the_back_button_returns_to_the_wall() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        let _ = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Detail { id: FIRST_EVENT_ID.into() });
        let (_, _) = h.frame(&mut s, &net, Some([66.0, 430.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Wall);
    }
}
