//! Mudroom Events (OMC only): the cinder-block wall of async multiplayer event flyers, an event's page, the flyer
//! editor (both flows of `FLOWS.md`) and the posted page. The art pack (`MUDROOM.POD` in `assets/mudroom`) supplies the
//! wall, blank sheet, ghost and status badges, New Event plate and Mudroom key; live data is drawn here: the track
//! picture (stock track preview or a painted fallback), title, presenter, time to beat, settings, and the lineup with
//! drawn helmet portraits and open slots.

use super::Screen;
use crate::bitmap::context::{GhostRaceParams, MenuAction, MenuContext, RaceRequest};
use crate::bitmap::menus::Nav;
use crate::bitmap::nav::Rect;
use crate::bitmap::stage::{frame, Bar, BarAction, FrameSpec};
use crate::bitmap::ui::{Align, ButtonStyle, FontKind, Ui, PRESS_SOUND};
use omc_rules::mudroom::*;

const WALL_CLIP: Rect = [124.0, 119.0, 516.0, 310.0];
const SHEET_W: f32 = 228.0;
const SHEET_H: f32 = 310.0;
const PITCH: f32 = 233.0;

const INK: [u8; 4] = [27, 23, 20, 255];
const PAPER: [u8; 4] = [251, 241, 218, 255];
const DARK_RED: [u8; 4] = [168, 58, 20, 255];
const MUTED_INK: [u8; 4] = [92, 76, 58, 255];
const GOLD: [u8; 4] = [242, 183, 5, 255];

#[derive(Debug, Clone, PartialEq)]
enum View {
    Wall,
    Detail(String),
    Make,
    Posted(String),
}

pub struct Mudroom {
    view: View,
    wall_scroll: f32,
    shuffle_at: Option<usize>,
    toast: Option<(String, f64)>,
}

impl Default for Mudroom {
    fn default() -> Mudroom {
        Mudroom { view: View::Wall, wall_scroll: 0.0, shuffle_at: None, toast: None }
    }
}

impl Mudroom {
    pub fn new(ctx: &mut MenuContext) -> Mudroom {
        let name = player_name(ctx);
        let mud = &mut ctx.data.mudroom;
        if mud.player_id.is_empty() {
            let n = (ctx.now_ms as u64) ^ (name.bytes().fold(0u64, |a, b| a.wrapping_mul(131).wrapping_add(b as u64)) << 7);
            mud.player_id = format!("p-{n:010x}");
        }
        mud.ensure_seeded(&name);
        mud.refresh = true;
        let mut m = Mudroom::default();
        m.view = match &mud.open {
            MudroomOpen::Wall => View::Wall,
            MudroomOpen::Detail { id } => View::Detail(id.clone()),
            MudroomOpen::Make => View::Make,
            MudroomOpen::Posted { id } => View::Posted(id.clone()),
        };
        // A dev check for screenshots (`OMC_MUDROOM_VIEW=detail:creek|make|make-creek|make-time|posted`).
        if let Ok(v) = std::env::var("OMC_MUDROOM_VIEW") {
            let mud = &mut ctx.data.mudroom;
            if let Some(id) = v.strip_prefix("detail:") {
                m.view = View::Detail(id.to_string());
            } else if v == "make" {
                mud.new_draft();
                m.view = View::Make;
            } else if v == "make-creek" {
                mud.finish_creek_run(&name, 100_550, 1);
                mud.draft.title = "SUNDAY SUNDAY SUNDAY".into();
                m.view = View::Make;
            } else if v == "make-time" {
                mud.new_draft();
                mud.draft.title = "BLOCK PARTY BRAWL".into();
                mud.draft.slots = 5;
                mud.draft.attempts = 2;
                mud.draft.laps = 20;
                mud.draft.track = "BARN YARD".into();
                mud.draft.condition = "STORM".into();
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
                }
                mud.finish_draft_run(99_900, 0);
                if let Some(id) = mud.post_draft(&name, now_unix_ms()) {
                    mud.request_post = true;
                    m.view = View::Posted(id);
                }
            }
        }
        // A wall with no events at all (a server with an empty wall) still shows the blank New Event plate.
        m
    }

    fn set_view(&mut self, ctx: &mut MenuContext, view: View) {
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

    fn share(&mut self, ctx: &mut MenuContext, slug: &str) {
        let base = server_base(&ctx.data.mudroom.server);
        let url = format!("{base}/e/{slug}");
        ctx.actions.push(MenuAction::CopyText(url));
        self.toast("Link copied — paste it on the forum or in any chat.", ctx.now_ms);
    }
}

fn player_name(ctx: &MenuContext) -> String {
    let n = ctx.data.profiles.current_driver().name.trim().to_string();
    if n.is_empty() { "DRIVER".into() } else { n.to_uppercase() }
}

fn server_base(server: &str) -> String {
    let s = server.trim().trim_end_matches('/');
    if s.is_empty() { DEFAULT_SERVER.to_string() } else { s.to_string() }
}

fn title_case(name: &str) -> String {
    name.split_whitespace()
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn text_center(ui: &mut Ui, font: FontKind, cx: f32, y: f32, text: &str, color: [u8; 4]) -> f32 {
    let w = ui.text_width(font, text);
    ui.text_clipped(font, (cx - w / 2.0).round(), y, text, color, None);
    w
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
    match condition.to_uppercase().as_str() {
        "CLOUDY" => Some([120, 145, 160, 70]),
        "DUSK" => Some([26, 30, 74, 84]),
        "STORM" => Some([24, 32, 44, 110]),
        _ => None,
    }
}

/// The painted fallback landscape for a hero photo when the install has no track preview picture.
fn draw_landscape(ui: &mut Ui, r: Rect, condition: &str, seed: usize) {
    let [x, y, w, h] = r;
    let sky = match condition.to_uppercase().as_str() {
        "DUSK" => [92, 62, 110, 255],
        "STORM" => [58, 66, 78, 255],
        "CLOUDY" => [118, 146, 168, 255],
        _ => [116, 178, 220, 255],
    };
    ui.fill(r, sky);
    // A lower sky band and the sun or a storm cloud.
    ui.fill([x, y + h * 0.42, w, h * 0.58], [sky[0].saturating_add(22), sky[1].saturating_add(18), sky[2].saturating_add(10), 255]);
    if matches!(condition.to_uppercase().as_str(), "DUSK") {
        ui.fill([x + w * 0.62, y + h * 0.34, w * 0.16, h * 0.16], [250, 190, 90, 255]);
    } else if !matches!(condition.to_uppercase().as_str(), "STORM") {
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
    if matches!(condition.to_uppercase().as_str(), "STORM") {
        for i in 0..10 {
            let rx = x + w * (i as f32 + 0.3) / 10.0;
            ui.fill([rx, y + h * 0.08, 1.0, h * 0.30], [210, 220, 230, 90]);
        }
    }
}

fn draw_photo(ui: &mut Ui, ctx: &mut MenuContext, r: Rect, shot: &MudroomShot, track: &str, smooth: bool) {
    let old_clip = ui.clip_push(r);
    let stem = {
        let file = mudroom_track_for(ctx, track);
        ctx.catalog
            .track(&file)
            .and_then(|t| omc_rules::menu_data::track_preview_bmp(Some(t)).map(String::from))
            .unwrap_or_else(|| track_stem(track).to_string())
    };
    let img = ctx.art.track_picture(&stem);
    let mut real = false;
    if let Some(img) = img {
        real = true;
        // Cover: centre-crop the picture to the frame's aspect.
        let target = r[2] / r[3].max(1.0);
        let src_aspect = img.width as f32 / img.height.max(1) as f32;
        let (sw, sh) = if src_aspect > target { (img.height as f32 * target, img.height as f32) } else { (img.width as f32, img.width as f32 / target) };
        let sx = (img.width as f32 - sw) / 2.0;
        let sy = (img.height as f32 - sh) / 2.0;
        ui.image(&img, [sx, sy, sw, sh], r, smooth);
    } else {
        draw_landscape(ui, r, &shot.condition, (track.len() + shot.cam as usize) % 7);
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

fn draw_badge_tag(ui: &mut Ui, ctx: &mut MenuContext, r: Rect, full: bool) {
    let name = if full { "EFULLBTN" } else { "EOPENBTN" };
    if let Some(img) = ctx.art.ui_image(name) {
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], r, false);
    } else {
        let bg = if full { [176, 34, 34, 255] } else { [242, 205, 32, 255] };
        ui.fill(r, bg);
        ui.frame_rect(r, [20, 20, 20, 255]);
        ui.text_in(FontKind::ArialPx(9, true), r, if full { "EVENT FULL" } else { "OPEN EVENT" }, [20, 20, 20, 255], Align::Centre);
    }
}

fn draw_ghost_badge(ui: &mut Ui, ctx: &mut MenuContext, r: Rect) {
    if let Some(img) = ctx.art.ui_image("GHSTBTN") {
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], r, false);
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
        let c = match s.condition.to_uppercase().as_str() {
            "CLOUDY" => [86, 104, 118, 255],
            "DUSK" => [62, 42, 78, 255],
            "STORM" => [44, 52, 64, 255],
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

fn draw_image_cover(ui: &mut Ui, img: &crate::bitmap::draw::Image, r: Rect, smooth: bool) {
    let old = ui.clip_push(r);
    let target = r[2] / r[3].max(1.0);
    let src_aspect = img.width as f32 / img.height.max(1) as f32;
    let (sw, sh) = if src_aspect > target { (img.height as f32 * target, img.height as f32) } else { (img.width as f32, img.width as f32 / target) };
    let sx = (img.width as f32 - sw) / 2.0;
    let sy = (img.height as f32 - sh) / 2.0;
    ui.image(img, [sx, sy, sw, sh], r, smooth);
    ui.clip_pop(old);
}

#[derive(Clone)]
struct SheetRacer {
    name: String,
    best_ms: u32,
    wheels_lost: u8,
    shot: Option<MudroomShot>,
    /// The photo captured from that racer's replay (a PNG data URL).
    shot_image: Option<String>,
}

struct Sheet {
    title: String,
    host_name: String,
    rules: MudroomRules,
    photo: MudroomShot,
    has_photo: bool,
    time_ms: Option<u32>,
    /// The presenter's replay photo (data URL), shown instead of the drawn track picture when present.
    photo_image: Option<String>,
    /// Everyone in event order (host first).
    racers: Vec<SheetRacer>,
}

impl Sheet {
    fn from_event(e: &MudroomEvent) -> Sheet {
        Sheet {
            title: e.title.clone(),
            host_name: e.host_name.clone(),
            rules: e.rules.clone(),
            photo: e.photo.clone(),
            has_photo: true,
            time_ms: Some(e.best_ms()),
            photo_image: e.photo_image.clone(),
            racers: e
                .racers
                .iter()
                .map(|r| SheetRacer { name: r.name.clone(), best_ms: r.best_ms, wheels_lost: r.wheels_lost, shot: r.shot.clone(), shot_image: r.shot_image.clone() })
                .collect(),
        }
    }

    fn full(&self) -> bool {
        self.racers.len() >= self.rules.slots as usize
    }
}

/// Draws a flyer sheet at `(ox, oy)` scaled by `scale`; `compact` omits lineup times/wheels for the wall summary.
fn draw_sheet(ui: &mut Ui, ctx: &mut MenuContext, s: &Sheet, ox: f32, oy: f32, scale: f32, compact: bool, placeholder_title: bool) -> Rect {
    let rect = [ox, oy, SHEET_W * scale, SHEET_H * scale];
    let lx = |v: f32| ox + v * scale;
    let ly = |v: f32| oy + v * scale;
    let fp = |px: f32| (px * scale).round().clamp(6.0, 48.0) as u8;
    // Paper and tape (PSTRBTN), or a code-drawn sheet.
    if let Some(img) = ctx.art.ui_image("PSTRBTN") {
        ui.image(&img, [0.0, 0.0, img.width as f32, img.height as f32], rect, false);
    } else {
        ui.fill([lx(2.0), ly(4.0), 224.0 * scale, 304.0 * scale], [0, 0, 0, 90]);
        ui.fill(rect, PAPER);
        for (tx, ty, rot) in [(4.0, 4.0, 0.0), (196.0, 4.0, 1.0), (4.0, 286.0, 2.0), (196.0, 286.0, 3.0)] {
            let _ = rot;
            ui.fill([lx(tx), ly(ty), 28.0 * scale, 12.0 * scale], [236, 200, 88, 220]);
        }
    }
    let hero = [lx(12.0), ly(16.0), 203.0 * scale, 112.0 * scale];
    if s.has_photo {
        let replay_photo = s.photo_image.as_deref().and_then(|data| ctx.art.decode_photo(data));
        if let Some(img) = replay_photo.as_ref() {
            draw_image_cover(ui, img, hero, scale > 1.1);
        } else {
            draw_photo(ui, ctx, hero, &s.photo, &s.rules.track, scale > 1.1);
        }
        draw_ghost_badge(ui, ctx, [lx(12.0), ly(16.0), 50.0 * scale, 45.0 * scale]);
        draw_badge_tag(ui, ctx, [lx(139.0), ly(15.0), 76.0 * scale, 22.0 * scale], s.full());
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
        text_center(ui, FontKind::ArialPx(fp(13.0), true), hero[0] + hero[2] / 2.0, hero[1] + hero[3] * 0.34, "NO PHOTO YET", [120, 104, 84, 255]);
        let sub = FontKind::ArialPx(fp(7.0), false);
        text_center(ui, sub, hero[0] + hero[2] / 2.0, hero[1] + hero[3] * 0.56, "SET A TIME TO GET YOUR RACE SHOT", [140, 124, 100, 255]);
        // NO TIME stamp where the status tag sits.
        let r = [lx(139.0), ly(15.0), 76.0 * scale, 22.0 * scale];
        ui.fill(r, [246, 232, 196, 255]);
        ui.frame_rect(r, [140, 120, 96, 255]);
        ui.text_in(FontKind::ArialPx(fp(9.0), true), r, "NO TIME", [120, 104, 84, 255], Align::Centre);
    }
    // Title (over the flyer under the photo), auto-fitted.
    let title = if s.title.trim().is_empty() {
        if placeholder_title { "EVENT NAME".into() } else { "UNTITLED EVENT".into() }
    } else {
        s.title.trim().to_uppercase()
    };
    let title_color = if s.title.trim().is_empty() && placeholder_title { [150, 132, 106, 255] } else { INK };
    let tpx = fit_font(ui, &title, 204.0 * scale, fp(15.0), fp(7.0), true);
    text_center(ui, FontKind::ArialPx(tpx, true), lx(114.0), ly(131.0), &title, title_color);
    // Presenter line.
    let presenter = format!("Presented by {}.", title_case(&s.host_name));
    text_center(ui, FontKind::ArialPx(fp(8.0), true), lx(114.0), ly(148.0), &presenter, INK);
    // Rule lines.
    ui.fill([lx(14.0), ly(160.0), 200.0 * scale, 1.0 * scale], [188, 168, 136, 255]);
    ui.text_clipped(FontKind::ArialPx(fp(8.0), true), lx(16.0), ly(164.0), "Time to Beat", INK, None);
    let time_text = s.time_ms.map(fmt_time).unwrap_or_else(|| "—".into());
    let tfont = FontKind::ArialPx(fp(12.0), true);
    let tw = ui.text_width(tfont, &time_text);
    ui.text_clipped(tfont, lx(70.0), ly(162.0), &time_text, if s.time_ms.is_some() { DARK_RED } else { MUTED_INK }, None);
    let _ = tw;
    let track = s.rules.track.clone();
    let trpx = fit_font(ui, &track, 86.0 * scale, fp(8.0), fp(6.0), true);
    let trw = ui.text_width(FontKind::ArialPx(trpx, true), &track);
    ui.text_clipped(FontKind::ArialPx(trpx, true), lx(214.0) - trw, ly(164.0), &track, INK, None);
    // Settings line.
    let line = s.rules.settings_line();
    let setpx = fit_font(ui, &line, 200.0 * scale, fp(7.0), fp(5.0), true);
    text_center(ui, FontKind::ArialPx(setpx, true), lx(114.0), ly(178.0), &line, INK);
    ui.fill([lx(14.0), ly(190.0), 200.0 * scale, 1.0 * scale], [188, 168, 136, 255]);
    ui.text_clipped(FontKind::ArialPx(fp(8.0), true), lx(16.0), ly(194.0), "THE LINEUP", INK, None);
    // Medium slots: up to min(3, slots - 1).
    let slots = s.rules.slots.clamp(2, 8) as usize;
    let mid = (slots - 1).min(3);
    let small = slots - 1 - mid;
    let gap = 4.0;
    let cell_w = (204.0 - gap * 2.0) / 3.0;
    let photo_h = 44.0;
    let full = s.full();
    for i in 0..mid {
        let cx = 16.0 + i as f32 * (cell_w + gap);
        let cell = [lx(cx), ly(206.0), cell_w * scale, photo_h * scale];
        let racer = s.racers.get(1 + i);
        if let Some(r) = racer {
            match r.shot_image.as_deref().and_then(|data| ctx.art.decode_photo(data)) {
                Some(img) => draw_image_cover(ui, &img, cell, false),
                None => draw_helmet(ui, cell, &r.name, r.shot.as_ref(), false),
            }
            let name = r.name.to_uppercase();
            let npx = fit_font(ui, &name, cell_w * scale, fp(8.0), fp(6.0), true);
            text_center(ui, FontKind::ArialPx(npx, true), cell[0] + cell[2] / 2.0, ly(253.0), &name, INK);
            if !compact {
                let t = fmt_time(r.best_ms);
                text_center(ui, FontKind::ArialPx(fp(7.0), true), cell[0] + cell[2] / 2.0, ly(264.0), &t, DARK_RED);
                let wl = if r.wheels_lost == 1 { "1 WHEEL LOST".into() } else { format!("{} WHEELS LOST", r.wheels_lost) };
                text_center(ui, FontKind::ArialPx(fp(6.0), true), cell[0] + cell[2] / 2.0, ly(273.0), &wl, MUTED_INK);
            }
        } else if !full {
            // Dashed open slot.
            let dash = [150, 132, 106, 255];
            for k in 0..6 {
                let t = k as f32 / 6.0;
                ui.fill([cell[0] + cell[2] * t, cell[1], cell[2] / 12.0, 1.0 * scale], dash);
                ui.fill([cell[0] + cell[2] * t, cell[1] + cell[3] - 1.0 * scale, cell[2] / 12.0, 1.0 * scale], dash);
                ui.fill([cell[0], cell[1] + cell[3] * t, 1.0 * scale, cell[3] / 12.0], dash);
                ui.fill([cell[0] + cell[2] - 1.0 * scale, cell[1] + cell[3] * t, 1.0 * scale, cell[3] / 12.0], dash);
            }
            draw_helmet_outline(ui, cell, scale);
            text_center(ui, FontKind::ArialPx(fp(7.0), true), cell[0] + cell[2] / 2.0, ly(253.0), "OPEN SLOT", MUTED_INK);
            if !compact {
                text_center(ui, FontKind::ArialPx(fp(6.0), false), cell[0] + cell[2] / 2.0, ly(264.0), "PHOTO", MUTED_INK);
            }
        }
    }
    // Small slots: slots - 1 - mid, up to 4 across.
    if small > 0 {
        let scw = (204.0 - 3.0 * 4.0) / 4.0;
        for j in 0..small {
            let cx = 16.0 + j as f32 * (scw + 4.0);
            let cell = [lx(cx), ly(286.0), scw * scale, 18.0 * scale];
            let racer = s.racers.get(1 + mid + j);
            if let Some(r) = racer {
                match r.shot_image.as_deref().and_then(|data| ctx.art.decode_photo(data)) {
                    Some(img) => draw_image_cover(ui, &img, cell, false),
                    None => draw_helmet(ui, cell, &r.name, r.shot.as_ref(), true),
                }
                // name beside the icon
                let name = r.name.to_uppercase();
                let npx = fit_font(ui, &name, (scw - 22.0) * scale, fp(6.0), fp(5.0), true);
                ui.text_clipped(FontKind::ArialPx(npx, true), cell[0] + 20.0 * scale, cell[1] - 1.0 * scale, &name, INK, None);
                if !compact {
                    let wl = format!("LOST {}", r.wheels_lost);
                    ui.text_clipped(FontKind::ArialPx(fp(5.0), true), cell[0] + 20.0 * scale, cell[1] + 8.0 * scale, &wl, DARK_RED, None);
                }
            } else if !full {
                let dash = [150, 132, 106, 255];
                // Dashed helmet outline or slot box.
                let b = [cell[0], cell[1], 16.0 * scale, 12.0 * scale];
                ui.frame_rect(b, dash);
                text_center(ui, FontKind::ArialPx(fp(6.0), true), cell[0] + (15.0 + scw) / 2.0 * scale, cell[1] + 2.0 * scale, "OPEN SLOT", MUTED_INK);
            }
        }
    }
    rect
}

fn draw_helmet_outline(ui: &mut Ui, cell: Rect, scale: f32) {
    // A small dashed dome inside the open medium cell.
    let cx = cell[0] + cell[2] / 2.0;
    let cy = cell[1] + cell[3] * 0.58;
    let r = cell[3] * 0.26;
    let c = [160, 142, 116, 255];
    for k in 0..8 {
        let a = k as f32 / 8.0 * std::f32::consts::TAU;
        ui.fill([cx + a.cos() * r - 1.0 * scale, cy + a.sin() * r * 0.85 - 1.0 * scale, 2.4 * scale, 2.4 * scale], c);
    }
    ui.fill([cx - r * 0.8, cy + r * 0.1, r * 1.6, 1.4 * scale], c);
}

impl Mudroom {
    /// The wall: art backdrop, New Event plate, scrolling flyer row and the wall's scroll buttons.
    fn wall(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::Main, current: Some(BarAction::Mudroom), ..Default::default() });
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
        let now = ctx.now_ms;
        let name = player_name(ctx);
        let mud = &mut ctx.data.mudroom;
        mud.ensure_seeded(&name);
        let mut open_new = false;
        let mut open_event: Option<String> = None;
        // New Event plate (fixed at 7,127,114,168).
        let new_img = ctx.art.ui_image("NEWEVBTN");
        let new_rect: Rect = [7.0, 127.0, 114.0, 168.0];
        let new_click = if new_img.is_some() {
            ui.button_art("mudroom.new", new_rect, "New Event", ButtonStyle::Hotspot, true, PRESS_SOUND, new_img.as_ref())
        } else {
            let hover = ui.hovered_rect(new_rect);
            ui.round_box(new_rect, 5.0, 2.0, [200, 204, 210, 255], [150, 156, 164, 255], [70, 76, 84, 255], None);
            ui.text_shadowed(FontKind::ArialPx(30, true), 48.0, 156.0, "+", [246, 214, 36, 255], crate::bitmap::ui::HARD_SHADOW);
            text_center(ui, FontKind::ArialPx(15, true), 64.0, 206.0, "NEW", INK);
            text_center(ui, FontKind::ArialPx(15, true), 64.0, 224.0, "EVENT", INK);
            let _ = hover;
            ui.button_art("mudroom.new", new_rect, "New Event", ButtonStyle::Hotspot, true, PRESS_SOUND, None)
        };
        if new_click {
            open_new = true;
        }
        // Scrolling flyer row.
        let n = mud.events.len() as f32;
        let max_scroll = (125.0 + (n - 1.0) * PITCH + SHEET_W - 640.0).max(0.0);
        // Wheel over the row scrolls it; the small arrows below do too.
        let wheel = ui.wheel_over(WALL_CLIP);
        if wheel != 0.0 {
            self.wall_scroll += wheel * 64.0;
        }
        self.wall_scroll = self.wall_scroll.clamp(0.0, max_scroll);
        ui.clip_to(Some(WALL_CLIP));
        let events = mud.events.clone();
        for (i, ev) in events.iter().enumerate() {
            let x = 125.0 + i as f32 * PITCH - self.wall_scroll;
            if x + SHEET_W < WALL_CLIP[0] || x > WALL_CLIP[0] + WALL_CLIP[2] {
                continue;
            }
            let clipped_x = x.max(WALL_CLIP[0]);
            let clipped_w = (x + SHEET_W).min(WALL_CLIP[0] + WALL_CLIP[2]) - clipped_x;
            if clipped_w <= 0.0 {
                continue;
            }
            let hit = [clipped_x, 119.0, clipped_w, SHEET_H];
            let hovered = ui.hovered_rect(hit);
            let sheet = Sheet::from_event(ev);
            draw_sheet(ui, ctx, &sheet, x, 119.0, 1.0, true, false);
            if hovered {
                ui.frame_rect([x + 1.0, 120.0, SHEET_W - 2.0, SHEET_H - 2.0], [255, 222, 96, 200]);
            }
            if ui.hit_button(&format!("mudroom.event.{}", ev.id), hit, true) {
                open_event = Some(ev.id.clone());
            }
        }
        ui.clip_to(None);
        // Scroll arrows beside the row's lower edge.
        if max_scroll > 0.0 {
            let can_left = self.wall_scroll > 0.5;
            let can_right = self.wall_scroll < max_scroll - 0.5;
            for (key, r, label, on, delta) in [
                ("mudroom.scroll.left", [88.0, 392.0, 26.0, 26.0], "‹", can_left, -PITCH),
                ("mudroom.scroll.right", [590.0, 392.0, 26.0, 26.0], "›", can_right, PITCH),
            ] {
                let mut r: Rect = r;
                if key == "mudroom.scroll.right" {
                    r[0] = 606.0;
                }
                ui.round_box(r, 6.0, 1.0, [10, 14, 18, 220], [10, 14, 18, 220], if on { GOLD } else { [90, 96, 100, 255] }, None);
                ui.text_in(FontKind::ArialPx(16, true), r, label, if on { [255, 255, 255, 255] } else { [130, 136, 140, 255] }, Align::Centre);
                if on && ui.hit_button(key, r, true) {
                    self.wall_scroll = (self.wall_scroll + delta).clamp(0.0, max_scroll);
                }
            }
        }
        // Status line above the bar (server or local wall).
        let status = ctx.data.mudroom.status.clone();
        if !status.is_empty() {
            let f = FontKind::ArialPx(8, true);
            let w = ui.text_width(f, &status);
            ui.fill([632.0 - w - 8.0, 101.0, w + 8.0, 13.0], [0, 0, 0, 130]);
            ui.text_clipped(f, 632.0 - w - 4.0, 102.0, &status, [232, 228, 216, 255], None);
        }
        if open_new {
            let name = player_name(ctx);
            let mud = &mut ctx.data.mudroom;
            mud.new_draft();
            ctx.data.dirty.mudroom = true;
            self.shuffle_at = None;
            self.toast("New event — pick a time and build the flyer.", now);
            self.set_view(ctx, View::Make);
            let _ = name;
        } else if let Some(id) = open_event {
            self.set_view(ctx, View::Detail(id));
        }
        Nav::Stay
    }

    fn detail(&mut self, ui: &mut Ui, ctx: &mut MenuContext, id: &str) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::Main, current: Some(BarAction::Mudroom), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        if out.back {
            return Nav::Back;
        }
        ui.fill([0.0, 0.0, 640.0, 432.0], [6, 10, 8, 168]);
        // The event is looked up at the start; actions modify data after drawing.
        let Some(ev) = ctx.data.mudroom.event(id).cloned() else {
            self.set_view(ctx, View::Wall);
            return Nav::Stay;
        };
        let name = player_name(ctx);
        let pid = ctx.data.mudroom.player_id.clone();
        let mine = ctx.data.mudroom.events.iter().find(|e| e.id == id).map_or(false, |e| e.is_mine(&pid));
        let sheet = Sheet::from_event(&ev);
        draw_sheet(ui, ctx, &sheet, 44.0, 20.0, 1.3, false, false);
        // Side panel (below the top-right corner controls).
        let px = 372.0;
        let panel = [px, 60.0, 252.0, 368.0];
        ui.round_box(panel, 6.0, 1.0, [18, 22, 26, 244], [12, 15, 18, 244], [120, 132, 140, 200], None);
        let mut toast_msg = None;
        // Header.
        let title = ev.title.clone();
        let tpx = fit_font(ui, &title, 232.0, 15, 8, true);
        ui.text_clipped(FontKind::ArialPx(tpx, true), px + 10.0, 70.0, &title, [255, 236, 180, 255], None);
        ui.text_clipped(FontKind::ArialPx(9, true), px + 10.0, 88.0, &format!("Hosted by {}.", title_case(&ev.host_name)), [232, 228, 216, 255], None);
        // Trucks-in plate (paper and ink).
        let plate = [px + 10.0, 104.0, 232.0, 22.0];
        ui.fill(plate, [232, 222, 200, 255]);
        ui.frame_rect(plate, [90, 76, 58, 255]);
        ui.text_in(FontKind::ArialPx(10, true), plate, &ev.trucks_in(), INK, Align::Centre);
        // Best time line.
        ui.text_clipped(FontKind::ArialPx(8, true), px + 10.0, 132.0, "TIME TO BEAT", [200, 196, 184, 255], None);
        ui.text_clipped(FontKind::ArialPx(14, true), px + 10.0, 142.0, &fmt_time(ev.best_ms()), [244, 112, 78, 255], None);
        let settings = ev.rules.settings_line();
        let spx = fit_font(ui, &settings, 232.0, 8, 5, true);
        ui.text_clipped(FontKind::ArialPx(spx, true), px + 10.0, 160.0, &settings, [232, 228, 216, 255], None);
        let mut y = 178.0;
        // ← WALL.
        if ui.button("mudroom.back", [px + 10.0, y, 110.0, 24.0], "← WALL", ButtonStyle::Normal, true) {
            self.set_view(ctx, View::Wall);
        }
        y += 34.0;
        let me = ev.racer(&pid);
        let joined = me.is_some();
        let can_race = !mine && (joined || !ev.full());
        let mut racing = false;
        if can_race {
            let attempts = me.map_or(0, |r| r.attempts);
            let limit = ev.rules.attempts;
            let left = limit < 0 || (attempts as i32) < limit;
            let label = if !left {
                "OUT OF ATTEMPTS".to_string()
            } else if limit < 0 {
                "▶ RACE THE GHOST".to_string()
            } else {
                format!("▶ RACE · ATTEMPT {} OF {}", attempts + 1, limit)
            };
            if ui.button("mudroom.race", [px + 10.0, y, 232.0, 34.0], &label, ButtonStyle::Primary, left) {
                match self.start_race(ctx, &ev, "event", &name) {
                    Ok(()) => {}
                    Err(m) => toast_msg = Some(m),
                }
            }
            if !left {
                ui.text_clipped(FontKind::ArialPx(8, true), px + 10.0, y + 38.0, "BEST LAP STAYS ON THE POSTER", [190, 186, 176, 255], None);
            } else if ev.ghost_replay.is_some() {
                ui.text_clipped(FontKind::ArialPx(7, true), px + 10.0, y + 37.0, "SOFT GHOST · PASS RIGHT THROUGH IT", [150, 200, 150, 255], None);
            }
            y += 50.0;
            racing = true;
        }
        if mine || can_race {
            if ui.button("mudroom.share", [px + 10.0, y, 232.0, 32.0], "↗ SHARE", if racing { ButtonStyle::Normal } else { ButtonStyle::Primary }, true) {
                self.share(ctx, &ev.slug);
            }
            y += 40.0;
        } else if !mine {
            if ui.button("mudroom.share", [px + 10.0, y, 232.0, 34.0], "↗ SHARE", ButtonStyle::Primary, true) {
                self.share(ctx, &ev.slug);
            }
            y += 42.0;
        }
        if mine {
            if ui.button("mudroom.copy", [px + 10.0, y, 232.0, 28.0], "COPY EVENT", ButtonStyle::Normal, true) {
                let mud = &mut ctx.data.mudroom;
                if mud.copy_event(&ev.id) {
                    ctx.data.dirty.mudroom = true;
                    self.shuffle_at = None;
                    self.set_view(ctx, View::Make);
                }
            }
            y += 38.0;
        } else if !can_race {
            ui.text_clipped(FontKind::ArialPx(8, true), px + 10.0, y + 2.0, "EVENT FULL", [244, 112, 78, 255], None);
            y += 18.0;
        }
        // Lineup details in the panel: who is in (host + joiners).
        let lineup_y = y.max(310.0);
        ui.text_clipped(FontKind::ArialPx(8, true), px + 10.0, lineup_y, "THE LINEUP", [200, 196, 184, 255], None);
        let mut ly = lineup_y + 14.0;
        for (i, r) in ev.racers.iter().enumerate().skip(1).take(6) {
            if ly > panel[1] + panel[3] - 16.0 {
                break;
            }
            let line = format!("{}  {}  ·  {} WHEELS LOST", r.name, fmt_time(r.best_ms), r.wheels_lost);
            let _ = i;
            ui.text_clipped(FontKind::ArialPx(8, true), px + 10.0, ly, &line, [232, 228, 216, 255], None);
            ly += 12.0;
        }
        if let Some(m) = toast_msg {
            self.toast(m, ctx.now_ms);
        }
        Nav::Stay
    }

    /// Starts a Mudroom race: Flow A (Creek) or the draft's `SET A TIME` / `RACE AGAIN`.
    fn start_race(&mut self, ctx: &mut MenuContext, ev: &MudroomEvent, kind: &str, name: &str) -> Result<(), String> {
        let rules = ev.rules.clone();
        let track_file = mudroom_track_for(ctx, &rules.track);
        let Some(track) = ctx.catalog.track(&track_file).cloned() else {
            return Err(format!("{} is not in this install: add the track to race this event.", rules.track));
        };
        let Some(truck) = ctx.player_truck() else {
            return Err("No truck is available to race.".into());
        };
        let driver = ctx.data.profiles.current_driver().clone();
        let ghost = ev.ghost_replay.as_ref().filter(|r| !r.is_empty()).map(|text| GhostRaceParams {
            replay_id: String::new(),
            truck: ev.ghost_truck.clone().unwrap_or_else(|| truck.clone()),
            conditions: None,
            replay_text: Some(text.clone()),
        });
        let req = RaceRequest {
            track: track.file.clone(),
            mode: if track.race_type.is_empty() { "circuit".into() } else { track.race_type.clone() },
            laps: rules.laps as u32,
            difficulty: 1,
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
        };
        // The mode must be one the race loader supports (a track with a rally script races as rally).
        let req = if req.mode == "freeroam" { RaceRequest { mode: "circuit".into(), ..req } } else { req };
        let _ = name;
        let mud = &mut ctx.data.mudroom;
        mud.pending_race = Some(MudroomPendingRace { kind: kind.into(), event_id: ev.id.clone() });
        mud.open = MudroomOpen::Detail { id: ev.id.clone() };
        ctx.data.dirty.mudroom = true;
        ctx.actions.push(MenuAction::StartRace(req));
        Ok(())
    }

    /// Starts the draft's race (`SET A TIME` / `RACE AGAIN`).
    fn start_draft_race(&mut self, ctx: &mut MenuContext, name: &str) -> Result<(), String> {
        if !ctx.data.mudroom.draft.can_run() {
            return Err("Out of attempts on this event.".into());
        }
        let rules = ctx.data.mudroom.draft.rules();
        let track_file = mudroom_track_for(ctx, &rules.track);
        let Some(track) = ctx.catalog.track(&track_file).cloned() else {
            return Err(format!("{} is not in this install: add the track to race this event.", rules.track));
        };
        let Some(truck) = ctx.player_truck() else {
            return Err("No truck is available to race.".into());
        };
        let driver = ctx.data.profiles.current_driver().clone();
        let ghost = ctx
            .data
            .mudroom
            .draft
            .ghost_replay
            .as_ref()
            .filter(|r| !r.is_empty() && ctx.data.mudroom.draft.runs > 0)
            .map(|text| GhostRaceParams {
                replay_id: String::new(),
                truck: ctx.data.mudroom.draft.ghost_truck.clone().unwrap_or_else(|| truck.clone()),
                conditions: None,
                replay_text: Some(text.clone()),
            });
        let req = RaceRequest {
            track: track.file.clone(),
            mode: if track.race_type.is_empty() || track.race_type == "freeroam" { "circuit".into() } else { track.race_type.clone() },
            laps: rules.laps as u32,
            difficulty: 1,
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
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::Main, current: Some(BarAction::Mudroom), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        if out.back {
            return Nav::Back;
        }
        ui.fill([0.0, 0.0, 640.0, 432.0], [6, 10, 8, 178]);
        let now = ctx.now_ms;
        let name = player_name(ctx);
        let server = ctx.data.mudroom.server.clone();
        // Snapshot the draft for drawing the preview; edit the real draft through controls.
        let draft = ctx.data.mudroom.draft.clone();
        let editing_racers: Vec<SheetRacer> = draft
            .edit_id
            .as_deref()
            .and_then(|id| ctx.data.mudroom.event(id))
            .map(|e| {
                e.racers
                    .iter()
                    .skip(1)
                    .map(|r| SheetRacer { name: r.name.clone(), best_ms: r.best_ms, wheels_lost: r.wheels_lost, shot: r.shot.clone(), shot_image: r.shot_image.clone() })
                    .collect()
            })
            .unwrap_or_default();
        let mut racers = Vec::new();
        racers.push(SheetRacer { name: name.clone(), best_ms: draft.time_ms.unwrap_or(0), wheels_lost: draft.wheels_lost, shot: Some(draft.shot()), shot_image: draft.photo_image.clone() });
        racers.extend(editing_racers);
        let preview = Sheet {
            title: draft.title.clone(),
            host_name: name.clone(),
            rules: draft.rules(),
            photo: draft.shot(),
            has_photo: draft.has_time(),
            time_ms: draft.time_ms,
            photo_image: draft.photo_image.clone(),
            racers,
        };
        draw_sheet(ui, ctx, &preview, 10.0, 118.0, 1.0, false, true);
        // Banner and controls panel on the right.
        let px = 248.0;
        let pw = 382.0;
        let banner = [px, 8.0, 300.0, 80.0];
        ui.round_box(banner, 6.0, 1.0, [18, 22, 26, 236], [12, 15, 18, 236], [120, 132, 140, 200], None);
        let has_time = draft.has_time();
        let tag = draft.banner_tag();
        let tag_w = ui.text_width(FontKind::ArialPx(9, true), tag) + 14.0;
        let tag_r = [px + 8.0, 14.0, tag_w, 16.0];
        let tag_bg = if has_time { [242, 183, 5, 255] } else { [232, 222, 200, 255] };
        ui.fill(tag_r, tag_bg);
        ui.text_in(FontKind::ArialPx(9, true), tag_r, tag, [27, 23, 20, 255], Align::Centre);
        if has_time {
            let line = draft.slot_line();
            ui.text_clipped(FontKind::ArialPx(13, true), px + 8.0, 34.0, &line, [255, 255, 255, 255], None);
            ui.text_clipped(FontKind::ArialPx(8, true), px + 8.0, 54.0, &draft.attempt_line(), [232, 228, 216, 255], None);
            // RACE AGAIN inside the banner's right side? Put it in the panel below; a compact state hint here.
            let hint = match draft.source.as_str() { "creek" => "YOUR CREEK LAP IS IN — TITLE IT AND POST.", "copy" => "EDITING A POSTED EVENT.", _ => "TIME SET — TITLE IT AND POST." };
            ui.text_clipped(FontKind::ArialPx(7, true), px + 8.0, 68.0, hint, [190, 186, 176, 255], None);
        } else {
            ui.text_clipped(FontKind::ArialPx(13, true), px + 8.0, 34.0, "NO TIME YET", [255, 255, 255, 255], None);
            ui.text_clipped(FontKind::ArialPx(7, true), px + 8.0, 54.0, "PICK TRACK, LAPS & WEATHER — THEN HIT SET A TIME", [232, 228, 216, 255], None);
            ui.text_clipped(FontKind::ArialPx(7, true), px + 8.0, 68.0, "NO PHOTO UNTIL YOU RACE.", [190, 186, 176, 255], None);
        }
        let panel = [px, 92.0, pw, 336.0];
        ui.round_box(panel, 6.0, 1.0, [18, 22, 26, 228], [12, 15, 18, 228], [120, 132, 140, 200], None);
        // We need to draw controls and then mutate; collect flags instead.
        let mut do_shuffle = false;
        let mut do_race_again = false;
        let mut do_set_time = false;
        let mut do_post = false;
        let mut do_back = false;
        let label_f = FontKind::ArialPx(8, true);
        let label_c = [200, 196, 184, 255];
        // Title row.
        let mud = &mut ctx.data.mudroom;
        let title_r = [px + 96.0, 100.0, 214.0, 22.0];
        ui.text_clipped(label_f, px + 8.0, 106.0, "EVENT NAME", label_c, None);
        if ui.text_field_styled("mudroom.title", title_r, &mut mud.draft.title, 24, FontKind::ArialPx(11, true), [27, 23, 20, 255], [242, 183, 5, 255], 4.0) {
            mud.draft.title = mud.draft.title.to_uppercase().chars().take(24).collect();
        }
        if ui.button("mudroom.shuffle", [px + 316.0, 100.0, 58.0, 22.0], "SHUFFLE", ButtonStyle::Normal, true) {
            do_shuffle = true;
        }
        // Photo row: the poster picture is always a frame the player chose from their race replay.
        if has_time {
            ui.text_clipped(label_f, px + 8.0, 132.0, "PHOTO", label_c, None);
            let (msg, color) = if mud.draft.photo_image.is_some() {
                ("CHOSEN FROM YOUR RACE REPLAY ✓", [150, 220, 150, 255])
            } else {
                ("NO PHOTO — RACE AGAIN TO CAPTURE ONE", [190, 186, 176, 255])
            };
            ui.text_clipped(FontKind::ArialPx(8, true), px + 50.0, 132.0, msg, color, None);
        } else {
            ui.text_clipped(label_f, px + 8.0, 132.0, "NO PHOTO YET · SET A TIME, THEN PICK A SHOT FROM THE REPLAY", [150, 146, 136, 255], None);
        }
        // Stat line.
        let time_text = mud.draft.time_ms.map(fmt_time).unwrap_or_else(|| "—".into());
        let wheels_text = if has_time { mud.draft.wheels_lost.to_string() } else { "—".into() };
        let stat = format!("TIME  {time_text}    WHEELS LOST  {wheels_text}    TRACK  {}", mud.draft.track);
        ui.text_clipped(FontKind::ArialPx(10, true), px + 8.0, 152.0, &stat, [255, 236, 180, 255], None);
        // Row 1 selects: SLOTS, ATTEMPTS, GHOST (always editable).
        let slots_opts: Vec<String> = SLOT_OPTS.iter().map(|n| n.to_string()).collect();
        let mut slots_i = (mud.draft.slots.clamp(2, 8) - 2) as usize;
        ui.text_clipped(label_f, px + 8.0, 176.0, "SLOTS", label_c, None);
        if ui.select("mudroom.slots", [px + 46.0, 170.0, 46.0, 22.0], &slots_opts, &mut slots_i, true) {
            mud.draft.slots = SLOT_OPTS[slots_i];
        }
        let attempts_opts: Vec<String> = vec!["1".into(), "2".into(), "3".into(), "∞".into()];
        let mut attempts_i = match mud.draft.attempts { 1 => 0, 2 => 1, 3 => 2, _ => 3 };
        ui.text_clipped(label_f, px + 104.0, 176.0, "ATTEMPTS", label_c, None);
        if ui.select("mudroom.attempts", [px + 158.0, 170.0, 46.0, 22.0], &attempts_opts, &mut attempts_i, true) {
            mud.draft.attempts = match attempts_i { 0 => 1, 1 => 2, 2 => 3, _ => -1 };
        }
        let ghost_opts: Vec<String> = GHOSTS.iter().map(|g| g.to_uppercase()).collect();
        let mut ghost_i = if mud.draft.ghost == "hard" { 1 } else { 0 };
        ui.text_clipped(label_f, px + 214.0, 176.0, "GHOST", label_c, None);
        if ui.select("mudroom.ghost", [px + 258.0, 170.0, 60.0, 22.0], &ghost_opts, &mut ghost_i, true) {
            mud.draft.ghost = if ghost_i == 1 { "hard".into() } else { "soft".into() };
        }
        // Row 2: TRACK, LAPS, condition — dark/yellow selects only while there is no time; light plain values once recorded.
        if !has_time {
            let track_opts: Vec<String> = TRACKS.iter().map(|t| t.to_string()).collect();
            let mut track_i = TRACKS.iter().position(|t| *t == mud.draft.track).unwrap_or(0);
            ui.text_clipped(label_f, px + 8.0, 204.0, "TRACK", label_c, None);
            if ui.select("mudroom.track", [px + 46.0, 198.0, 122.0, 22.0], &track_opts, &mut track_i, true) {
                mud.draft.track = TRACKS[track_i].into();
            }
            let lap_opts: Vec<String> = (1..=LAP_OPTS).map(|n| n.to_string()).collect();
            let mut lap_i = (mud.draft.laps.clamp(1, LAP_OPTS) - 1) as usize;
            ui.text_clipped(label_f, px + 180.0, 204.0, "LAPS", label_c, None);
            if ui.select("mudroom.laps", [px + 214.0, 198.0, 46.0, 22.0], &lap_opts, &mut lap_i, true) {
                mud.draft.laps = lap_i as u8 + 1;
            }
            let cond_opts: Vec<String> = CONDITIONS.iter().map(|c| c.to_string()).collect();
            let mut cond_i = CONDITIONS.iter().position(|c| *c == mud.draft.condition).unwrap_or(0);
            ui.text_clipped(label_f, px + 270.0, 204.0, "COND", label_c, None);
            if ui.select("mudroom.condition", [px + 304.0, 198.0, 68.0, 22.0], &cond_opts, &mut cond_i, true) {
                mud.draft.condition = CONDITIONS[cond_i].into();
            }
        } else {
            let locked = format!("TRACK {} · LAPS {} · {}", mud.draft.track, mud.draft.laps, mud.draft.condition);
            ui.text_clipped(FontKind::ArialPx(9, true), px + 8.0, 203.0, &locked, [236, 232, 220, 255], None);
        }
        // RACE AGAIN (recorded draft only).
        let mut y = 228.0;
        if has_time {
            let can = mud.draft.can_run();
            let label = mud.draft.race_again_label();
            if ui.button("mudroom.again", [px + 8.0, y, pw - 16.0, 26.0], &label, ButtonStyle::Normal, can) {
                do_race_again = true;
            }
            y += 32.0;
        }
        if has_time {
            let enabled = mud.draft.can_post();
            if ui.button("mudroom.post", [px + 8.0, y, pw - 16.0, 32.0], "POST EVENT ▶", ButtonStyle::Primary, enabled) {
                do_post = true;
            }
            if !enabled {
                ui.text_clipped(FontKind::ArialPx(7, true), px + 10.0, y + 36.0, "TYPE AN EVENT NAME (2+ CHARACTERS) TO POST.", [200, 196, 184, 255], None);
            }
            y += 44.0;
        } else {
            if ui.button("mudroom.set_time", [px + 8.0, y, pw - 16.0, 32.0], "SET A TIME ▶", ButtonStyle::Primary, true) {
                do_set_time = true;
            }
            y += 40.0;
        }
        let _ = (y + 36.0, y + 40.0);
        // Footer: back button and server hint.
        if ui.button("mudroom.make_back", [px + 8.0, 390.0, 110.0, 26.0], "← WALL", ButtonStyle::Normal, true) {
            do_back = true;
        }
        let server_line = if server.trim().is_empty() {
            "LOCAL WALL · SET A SERVER TO SHARE".to_string()
        } else {
            format!("SERVER {server}")
        };
        let hp = FontKind::ArialPx(7, true);
        let hw = ui.text_width(hp, &server_line);
        ui.text_clipped(hp, px + pw - 10.0 - hw, 399.0, &server_line, [160, 156, 146, 255], None);
        let hint = match (has_time, mud.draft.source.as_str()) {
            (true, "creek") => "RACE AGAIN RUNS YOUR DRAFT — IT NEVER SPENDS CREEK ATTEMPTS.",
            (true, "copy") => "COPY EVENT — EDITING KEEPS THE RECORDED RUN LOCKED.",
            (true, _) => "ATTEMPTS AND GHOST STAY EDITABLE; TRACK, LAPS AND WEATHER ARE LOCKED.",
            (false, _) => "BUILD THE FLYER, THEN SET A TIME TO GET YOUR RACE SHOT.",
        };
        ui.text_clipped(FontKind::ArialPx(7, true), px + 8.0, 368.0, hint, [170, 166, 156, 255], None);
        let draft_edit_actions = (do_shuffle, do_race_again, do_set_time, do_post, do_back);
        // Apply the simple control edits now that the borrow of ctx.data has ended.
        let (shuffle, race_again, set_time, post, back) = draft_edit_actions;
        let mut toast_msg: Option<String> = None;
        if shuffle {
            let mud = &mut ctx.data.mudroom;
            let at = self.shuffle_at.map(|a| (a + 1) % SUGGEST.len()).unwrap_or(0);
            self.shuffle_at = Some(at);
            mud.draft.title = SUGGEST[at].to_string();
            ctx.data.dirty.mudroom = true;
        }
        if back {
            self.set_view(ctx, View::Wall);
        }
        if race_again || set_time {
            match self.start_draft_race(ctx, &name) {
                Ok(()) => {}
                Err(m) => toast_msg = Some(m),
            }
        }
        if post {
            let name_now = player_name(ctx);
            let now_ms = now_unix_ms();
            let mud = &mut ctx.data.mudroom;
            if let Some(id) = mud.post_draft(&name_now, now_ms) {
                mud.request_post = true;
                ctx.data.dirty.mudroom = true;
                self.set_view(ctx, View::Posted(id));
                self.toast("Posted. Friends are grabbing slots.", now);
            }
        }
        if let Some(m) = toast_msg {
            self.toast(m, ctx.now_ms);
        }
        // Mark changed fields dirty.
        ctx.data.dirty.mudroom = true;
        Nav::Stay
    }

    fn posted(&mut self, ui: &mut Ui, ctx: &mut MenuContext, id: &str) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Mudroom Events", backdrop: Some("MUDROOM"), bar: Bar::Main, current: Some(BarAction::Mudroom), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        if out.back {
            return Nav::Back;
        }
        ui.fill([0.0, 0.0, 640.0, 432.0], [6, 10, 8, 168]);
        let Some(ev) = ctx.data.mudroom.event(id).cloned() else {
            self.set_view(ctx, View::Wall);
            return Nav::Stay;
        };
        let sheet = Sheet::from_event(&ev);
        draw_sheet(ui, ctx, &sheet, 44.0, 20.0, 1.3, false, false);
        // ★ MINE flag above the poster.
        let flag = [44.0, 2.0, 64.0, 15.0];
        ui.fill(flag, GOLD);
        ui.text_in(FontKind::ArialPx(9, true), flag, "★ MINE", INK, Align::Centre);
        let px = 372.0;
        let panel = [px, 60.0, 252.0, 368.0];
        ui.round_box(panel, 6.0, 1.0, [18, 22, 26, 244], [12, 15, 18, 244], [120, 132, 140, 200], None);
        ui.text_clipped(FontKind::ArialPx(16, true), px + 10.0, 70.0, "EVENT POSTED!", [255, 236, 180, 255], None);
        let host = ev.host_name.clone();
        let cap = format!("Who's in? {} set {} — first {} racers get a slot.", title_case(&host), fmt_time(ev.best_ms()), ev.rules.slots);
        let cpx = 8u8;
        let mut y = 94.0;
        for line in wrap_text(ui, FontKind::ArialPx(cpx, true), &cap, 228.0) {
            ui.text_clipped(FontKind::ArialPx(cpx, true), px + 10.0, y, &line, [232, 228, 216, 255], None);
            y += 11.0;
        }
        y += 8.0;
        let plate = [px + 10.0, y, 232.0, 22.0];
        ui.fill(plate, [232, 222, 200, 255]);
        ui.frame_rect(plate, [90, 76, 58, 255]);
        ui.text_in(FontKind::ArialPx(10, true), plate, &ev.trucks_in(), INK, Align::Centre);
        y += 34.0;
        if ui.button("mudroom.posted.share", [px + 10.0, y, 232.0, 34.0], "↗ SHARE", ButtonStyle::Primary, true) {
            self.share(ctx, &ev.slug);
        }
        y += 42.0;
        if ui.button("mudroom.copy", [px + 10.0, y, 232.0, 28.0], "COPY EVENT", ButtonStyle::Normal, true) {
            let mud = &mut ctx.data.mudroom;
            if mud.copy_event(&ev.id) {
                ctx.data.dirty.mudroom = true;
                self.shuffle_at = None;
                self.set_view(ctx, View::Make);
            }
        }
        y += 38.0;
        if ui.button("mudroom.posted.wall", [px + 10.0, y, 232.0, 28.0], "← WALL", ButtonStyle::Normal, true) {
            self.set_view(ctx, View::Wall);
        }
        y += 40.0;
        let link = format!("{}/e/{}", server_base(&ctx.data.mudroom.server), ev.slug);
        for line in wrap_text(ui, FontKind::ArialPx(7, true), &link, 228.0) {
            ui.text_clipped(FontKind::ArialPx(7, true), px + 10.0, y, &line, [150, 180, 220, 255], None);
            y += 10.0;
        }
        if ev.local && ctx.data.mudroom.online != Some(true) {
            y += 4.0;
            for line in wrap_text(ui, FontKind::ArialPx(7, true), "SAVED ON THIS PC — START THE MUDROOM SERVER TO PUT IT ON THE SHARED WALL.", 228.0) {
                ui.text_clipped(FontKind::ArialPx(7, true), px + 10.0, y, &line, [190, 186, 176, 255], None);
                y += 10.0;
            }
        }
        y += 6.0;
        for (i, r) in ev.racers.iter().enumerate().skip(1).take(5) {
            if y > panel[1] + panel[3] - 14.0 {
                break;
            }
            let line = format!("{} took slot {} · {}", r.name, i + 1, fmt_time(r.best_ms));
            ui.text_clipped(FontKind::ArialPx(8, true), px + 10.0, y, &line, [232, 228, 216, 255], None);
            y += 12.0;
        }
        Nav::Stay
    }
}

/// Wraps a line of text in a font to `max_w` (word wrap, with a hard break for a single long word).
fn wrap_text(ui: &Ui, font: FontKind, text: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let trial = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if ui.text_width(font, &trial) <= max_w || cur.is_empty() {
            cur = trial;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The track file a Mudroom display track races on, falling back to the first circuit track in the catalogue.
fn mudroom_track_for(ctx: &MenuContext, track_name: &str) -> String {
    let wanted = track_file(track_name);
    if ctx.catalog.track(wanted).is_some() {
        return wanted.to_string();
    }
    ctx.catalog
        .tracks
        .iter()
        .find(|t| !t.hidden && !t.free_roam_only && t.race_type != "drag" && t.race_type != "freeroam")
        .map(|t| t.file.clone())
        .unwrap_or_else(|| wanted.to_string())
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
        nav
    }

    fn back(&mut self, ctx: &mut MenuContext) -> bool {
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
            file: "TPARK.SIT".into(),
            name: "Farm Road 29".into(),
            race_type: "circuit".into(),
            ..Default::default()
        });
        h.catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let net = NetView::default();
        let (mut s, _) = h.with(&net, |ctx| Mudroom::new(ctx));
        assert_eq!(h.data.mudroom.events.len(), 5);
        assert!(!h.data.mudroom.player_id.is_empty());
        assert!(h.data.mudroom.refresh);

        // Click the first wall flyer: Creek's detail opens.
        let (_, _) = h.frame(&mut s, &net, Some([200.0, 274.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Detail { id: "creek".into() });

        // In Creek's detail: a recorded ghost replay rides along with the race request (soft ghost).
        h.data.mudroom.event_mut("creek").unwrap().ghost_replay = Some("REPLAY TEXT".into());
        h.data.mudroom.event_mut("creek").unwrap().ghost_truck = Some("BIGFOOT.TRK".into());
        let (_, actions) = h.frame(&mut s, &net, Some([450.0, 228.0]), "", vec![]);
        let started = actions.iter().find_map(|a| match a {
            MenuAction::StartRace(req) => Some(req),
            _ => None,
        });
        let req = started.expect("RACE starts a race");
        assert_eq!(req.track, "TPARK.SIT");
        assert_eq!(req.laps, 1);
        assert_eq!(req.weather, Some(0));
        let ghost = req.ghost.as_ref().expect("soft ghost from the event replay");
        assert_eq!(ghost.truck, "BIGFOOT.TRK");
        assert_eq!(ghost.replay_text.as_deref(), Some("REPLAY TEXT"));
        assert_eq!(h.data.mudroom.pending_race.as_ref().map(|p| p.kind.as_str()), Some("event"));
        assert_eq!(h.data.mudroom.pending_race.as_ref().map(|p| p.event_id.as_str()), Some("creek"));

        // Back to the wall, click NEW EVENT: the no-time editor opens.
        h.data.mudroom.open = MudroomOpen::Wall;
        let mut s2 = h.with(&net, |ctx| Mudroom::new(ctx)).0;
        let _ = h.frame(&mut s2, &net, Some([64.0, 200.0]), "", vec![]);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Make);
        assert!(h.data.mudroom.draft.time_ms.is_none());

        // Fill a recorded draft (Flow B) and click POST EVENT.
        {
            let d = &mut h.data.mudroom.draft;
            d.title = "BLOCK PARTY BRAWL".into();
            d.slots = 5;
            d.attempts = 2;
            d.laps = 20;
            d.track = "BARN YARD".into();
            d.condition = "STORM".into();
            d.time_ms = Some(101_200);
            d.wheels_lost = 2;
            d.runs = 1;
        }
        let (_, _) = h.frame(&mut s2, &net, None, "", vec![]);
        let (_, _) = h.frame(&mut s2, &net, Some([300.0, 276.0]), "", vec![]);
        let own = h.data.mudroom.events.first().expect("posted event").clone();
        assert_eq!(own.title, "BLOCK PARTY BRAWL");
        assert!(own.local);
        assert_eq!(own.rules.slots, 5);
        assert_eq!(own.racers.len(), 1);
        assert!(h.data.mudroom.request_post);
        assert_eq!(h.data.mudroom.open, MudroomOpen::Posted { id: own.id.clone() });

        // A server copy replaces the local event in place.
        let mut server = own.clone();
        server.id = "e-server".into();
        server.local = false;
        h.data.mudroom.merge_wall(vec![server]);
        assert_eq!(h.data.mudroom.events.first().map(|e| e.id.as_str()), Some("e-server"));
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
        // RACE AGAIN sits at (256, 228, 366, 26) in the editor.
        let (_, actions) = h.frame(&mut s, &net, Some([300.0, 240.0]), "", vec![]);
        let req = actions
            .iter()
            .find_map(|a| match a {
                MenuAction::StartRace(req) => Some(req),
                _ => None,
            })
            .expect("RACE AGAIN starts a race");
        let ghost = req.ghost.as_ref().expect("previous run as soft ghost");
        assert_eq!(ghost.replay_text.as_deref(), Some("MY PREVIOUS RUN"));
        assert_eq!(ghost.truck, "BIGFOOT.TRK");
        assert_eq!(h.data.mudroom.pending_race.as_ref().map(|p| p.kind.as_str()), Some("draft"));
    }
}
