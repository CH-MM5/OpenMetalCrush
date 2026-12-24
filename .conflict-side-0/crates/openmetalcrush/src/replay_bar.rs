//! The instant replay's controls' bar, ported from OpenMTM2 `src/ui/screens/replay.js` (`controls`: the VCR's buttons,
//! `scrub`, `time`, `speed`, `truckSelect`, `viewSelect`, Free camera, `freeLookToggle`, Save, Save to classic MTM2 and
//! Close, each button's title its tooltip) in its look (`styles/screens.css` `.replay-controls`: a bar along the bottom
//! of the view in rgba(8, 10, 8, 0.78), its controls 6 px apart and wrapping, 6 px by 10 px in, the text 13 px
//! semibold in #e8e8e8, a button or a list 3 px by 8 px in; `.replay-scrub` 200 px, at least 120; `.replay-time` and
//! `.replay-speed` 4.5 em wide; `styles/base.css` `button`). Drawn with egui over the replay as the pause menu is
//! (`pause_menu`); what is clicked comes back as `ReplayAction`s for `replay::ReplayView::act`.

use egui::{Align2, Color32, CornerRadius, Id, RichText, Stroke, Vec2};
use omc_rules::cameras::{camera_display_name, CAMERA_MODES};
use omc_rules::mudroom::MudroomRules;
use omc_rules::strings::Strings;
use base64::Engine;
use std::collections::HashMap;

/// What a control asks of the replay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayAction {
    /// To the start (Home).
    ToStart,
    /// Rewind (R).
    Rewind,
    /// Frame back (,).
    FrameBack,
    /// Play or pause (Space).
    PlayPause,
    /// Frame forward (.).
    FrameForward,
    /// Fast forward (F).
    FastForward,
    /// To the end (End).
    ToEnd,
    /// Slower ([).
    Slower,
    /// Faster (]).
    Faster,
    /// The position slider moved to this share of the film, 0 to 1000 (`scrub`'s `input`).
    Seek(f64),
    /// The Truck list: the camera on this truck.
    Truck(usize),
    /// The Camera list: this view.
    Camera(u32),
    /// Free camera (B).
    FreeCamera,
    /// Free mouse look ticked or not.
    FreeLook(bool),
    /// Save: the whole replay.
    Save,
    /// Save to classic MTM2: the last 2240 records.
    SaveClassic,
    /// Hide the bar (H).
    Hide,
    /// Close (Esc).
    Close,
    /// Photo replay: use the current frame as the poster photo.
    UsePhoto,
    /// Photo replay: skip the photo.
    SkipPhoto,
}

/// What the bar shows this frame.
#[derive(Debug, Clone, Default)]
pub struct BarState {
    pub playing: bool,
    pub rate: f64,
    pub clock: f64,
    pub duration: f64,
    /// The truck the camera is on, and the list's lines (`1. Mark, Bigfoot`).
    pub focus: usize,
    pub trucks: Vec<String>,
    /// The view.
    pub view: u32,
    /// Options' "Free mouse look" (`replayFreeLook`).
    pub free_look: bool,
    /// The bar is hidden (Hide, or H): nothing is drawn of it.
    pub hidden: bool,
}

/// The play button's face (`refreshButtons`): pause while it plays, play while it does not.
pub fn play_face(playing: bool) -> &'static str {
    if playing { "\u{23f8}" } else { "\u{25b6}" }
}

/// The speed shown (`refreshButtons`): the way and the rate while it plays ("▶ 1x", "◀ 0.5x"), else "paused".
pub fn speed_text(playing: bool, rate: f64, tr: &dyn Fn(&str) -> String) -> String {
    if playing {
        format!("{} {}x", if rate < 0.0 { "\u{25c0}" } else { "\u{25b6}" }, rate.abs())
    } else {
        tr("paused")
    }
}

/// The position slider's value for the film's clock (the loop's `scrub.value`), 0 to 1000.
pub fn scrub_value(clock: f64, duration: f64) -> f64 {
    (clock / duration.max(1e-6) * 1000.0).round()
}

/// The VCR's buttons before the slider, in order: face, title (a message tag), action. The play button's face is
/// `play_face`'s.
pub fn vcr_buttons(playing: bool) -> [(&'static str, &'static str, ReplayAction); 9] {
    [
        ("\u{23ee}", "To the start (Home)", ReplayAction::ToStart),
        ("\u{23ea}", "Rewind (R)", ReplayAction::Rewind),
        ("\u{25c0}|", "Frame back (,)", ReplayAction::FrameBack),
        (play_face(playing), "Play or pause (Space)", ReplayAction::PlayPause),
        ("|\u{25b6}", "Frame forward (.)", ReplayAction::FrameForward),
        ("\u{23e9}", "Fast forward (F)", ReplayAction::FastForward),
        ("\u{23ed}", "To the end (End)", ReplayAction::ToEnd),
        ("\u{2212}", "Slower ([)", ReplayAction::Slower),
        ("+", "Faster (])", ReplayAction::Faster),
    ]
}

/// The buttons after the lists, in order, the Free mouse look box between the first and the rest: label and title
/// (message tags), action.
pub const TAIL_BUTTONS: [(&str, &str, ReplayAction); 5] = [
    ("Free camera", "Fly the camera free, as a spectator (B)", ReplayAction::FreeCamera),
    (
        "Save",
        "Save the whole replay as a .rpl file with OpenMTM2's extra detail: OpenMTM2 and Community Patch 3 play it all back; Monster Truck Madness 2 itself cannot load one this long",
        ReplayAction::Save,
    ),
    ("Save to classic MTM2", "Save the last 2240 records as a .rpl file, as much as Monster Truck Madness 2 itself plays back", ReplayAction::SaveClassic),
    ("Hide", "Hide this bar (H); H shows it again", ReplayAction::Hide),
    ("Close", "Back (Esc)", ReplayAction::Close),
];

/// A piece of a face the bar paints: egui's own fonts have none of the VCR's signs (⏮ ⏪ ⏸ ▶ ⏩ ⏭ ◀, in the browser
/// the system's), so they are drawn as the shapes they are, in the text's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Bar,
    Left,
    Right,
}

/// The signs a face is drawn with, or none for a face egui's fonts write ("−", "+").
pub fn signs_of(face: &str) -> Vec<Sign> {
    use Sign::*;
    let mut v = Vec::new();
    for c in face.chars() {
        match c {
            '\u{23ee}' => v.extend([Bar, Left, Left]),
            '\u{23ea}' => v.extend([Left, Left]),
            '\u{25c0}' => v.push(Left),
            '|' => v.push(Bar),
            '\u{23f8}' => v.extend([Bar, Bar]),
            '\u{25b6}' => v.push(Right),
            '\u{23e9}' => v.extend([Right, Right]),
            '\u{23ed}' => v.extend([Right, Right, Bar]),
            _ => return Vec::new(),
        }
    }
    v
}

/// Paint `signs` centred on `centre`, `h` points tall; their width.
fn paint_signs(painter: &egui::Painter, signs: &[Sign], centre: egui::Pos2, h: f32, color: Color32) -> f32 {
    let width = |s: &Sign| if *s == Sign::Bar { h * 0.28 } else { h * 0.8 };
    let gap = h * 0.12;
    let total: f32 = signs.iter().map(width).sum::<f32>() + gap * signs.len().saturating_sub(1) as f32;
    let (mut x, top, bottom) = (centre.x - total / 2.0, centre.y - h / 2.0, centre.y + h / 2.0);
    for s in signs {
        let w = width(s);
        match s {
            Sign::Bar => painter.rect_filled(egui::Rect::from_min_max(egui::pos2(x, top), egui::pos2(x + w, bottom)), 0.0, color),
            Sign::Left => painter.add(egui::Shape::convex_polygon(vec![egui::pos2(x + w, top), egui::pos2(x, centre.y), egui::pos2(x + w, bottom)], color, Stroke::NONE)),
            Sign::Right => painter.add(egui::Shape::convex_polygon(vec![egui::pos2(x, top), egui::pos2(x + w, centre.y), egui::pos2(x, bottom)], color, Stroke::NONE)),
        };
        x += w + gap;
    }
    total
}

const BAR: Color32 = Color32::from_rgba_premultiplied(6, 8, 6, 199);
const BAR_TEXT: Color32 = Color32::from_rgb(0xe8, 0xe8, 0xe8);
const PANEL: Color32 = Color32::from_rgb(0x17, 0x1c, 0x21);
const PANEL_EDGE: Color32 = Color32::from_rgb(0x2a, 0x32, 0x3a);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe4, 0xd8);
const ACCENT: Color32 = Color32::from_rgb(0xf2, 0xa5, 0x16);
/// The bar's text, 13 px.
const SIZE: f32 = 13.0;

/// What the bar did this frame: the controls used, and its height in points (the caption and the version mark sit over
/// it).
#[derive(Debug, Clone, Default)]
pub struct BarOut {
    pub actions: Vec<ReplayAction>,
    pub height: f32,
}

/// Draw the bar along the bottom of the window.
pub fn show(ctx: &egui::Context, strings: &Strings, s: &BarState) -> BarOut {
    let mut out = BarOut::default();
    if s.hidden {
        return out;
    }
    let screen = ctx.content_rect();
    let tr = |tag: &str| strings.tr(tag);
    let r = egui::Area::new(Id::unique("omc-replay-controls")).anchor(Align2::LEFT_BOTTOM, Vec2::ZERO).order(egui::Order::Middle).show(ctx, |ui| {
        egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(screen.width() - 20.0);
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
            let v = ui.visuals_mut();
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, PANEL_EDGE);
            v.widgets.inactive.weak_bg_fill = PANEL;
            v.widgets.hovered.weak_bg_fill = PANEL;
            v.widgets.active.weak_bg_fill = PANEL;
            v.override_text_color = Some(BAR_TEXT);
            ui.horizontal_wrapped(|ui| {
                let row = ui.ctx().fonts_mut(|f| f.row_height(&egui::FontId::proportional(SIZE)));
                let sign_h = (SIZE * 0.72).round();
                let button = |ui: &mut egui::Ui, face: &str, title: &str| {
                    let signs = signs_of(face);
                    let text = if signs.is_empty() { face } else { "" };
                    let mut b = egui::Button::new(RichText::new(text).size(SIZE).strong().color(TEXT)).fill(PANEL).stroke(Stroke::new(1.0, PANEL_EDGE)).corner_radius(CornerRadius::same(8));
                    if !signs.is_empty() {
                        let w: f32 = signs.iter().map(|s| if *s == Sign::Bar { 0.28 } else { 0.8 }).sum::<f32>() * sign_h + 0.12 * sign_h * (signs.len() - 1) as f32;
                        b = b.min_size(Vec2::new(w.ceil() + 16.0, row + 6.0));
                    }
                    let r = ui.add(b);
                    if !signs.is_empty() {
                        paint_signs(ui.painter(), &signs, r.rect.center(), sign_h, TEXT);
                    }
                    r.on_hover_text(tr(title)).clicked()
                };
                for (face, title, action) in vcr_buttons(s.playing) {
                    if button(ui, face, title) {
                        out.actions.push(action);
                    }
                }
                // The position, 0 to 1000 of the film: moved, the film goes there and stops.
                let mut at = scrub_value(s.clock, s.duration);
                ui.spacing_mut().slider_width = 200.0;
                let slider = ui.add(egui::Slider::new(&mut at, 0.0..=1000.0).step_by(1.0).show_value(false)).on_hover_text(tr("Position"));
                if slider.changed() {
                    out.actions.push(ReplayAction::Seek(at));
                }
                let em = SIZE * 4.5;
                ui.add_sized([em, row], egui::Label::new(RichText::new(omc_rules::race_setup::format_race_time(s.clock)).size(SIZE).strong()));
                // The speed: its way's sign painted, then the rate ("▶ 1x"), or "paused".
                let speed = speed_text(s.playing, s.rate, &tr);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(em, row), egui::Sense::hover());
                let mut chars = speed.chars();
                let (lead, rest) = match chars.next() {
                    Some(c @ ('\u{25b6}' | '\u{25c0}')) if s.playing => (signs_of(&c.to_string()), chars.as_str().to_string()),
                    _ => (Vec::new(), speed.clone()),
                };
                let mut x = rect.left();
                if !lead.is_empty() {
                    x += paint_signs(ui.painter(), &lead, egui::pos2(x + sign_h * 0.4, rect.center().y), sign_h, BAR_TEXT);
                }
                ui.painter().text(egui::pos2(x, rect.center().y), Align2::LEFT_CENTER, rest, egui::FontId::proportional(SIZE), BAR_TEXT);
                let shown = s.trucks.get(s.focus).cloned().unwrap_or_default();
                egui::ComboBox::from_id_salt("omc-replay-truck").selected_text(RichText::new(shown).size(SIZE).strong()).show_ui(ui, |ui| {
                    for (i, name) in s.trucks.iter().enumerate() {
                        if ui.selectable_label(i == s.focus, name.as_str()).clicked() {
                            out.actions.push(ReplayAction::Truck(i));
                        }
                    }
                })
                .response
                .on_hover_text(tr("Truck"));
                let view_name = CAMERA_MODES.iter().find(|m| m.id == s.view).map(|m| camera_display_name(m, strings)).unwrap_or_default();
                egui::ComboBox::from_id_salt("omc-replay-camera").selected_text(RichText::new(view_name).size(SIZE).strong()).show_ui(ui, |ui| {
                    for m in &CAMERA_MODES {
                        if ui.selectable_label(m.id == s.view, camera_display_name(m, strings)).clicked() {
                            out.actions.push(ReplayAction::Camera(m.id));
                        }
                    }
                })
                .response
                .on_hover_text(tr("Camera"));
                for (k, (label, title, action)) in TAIL_BUTTONS.iter().enumerate() {
                    if button(ui, &tr(label), title) {
                        out.actions.push(*action);
                    }
                    if k == 0 {
                        // Free mouse look on the outside cameras: off unless ticked.
                        let mut on = s.free_look;
                        let r = ui.checkbox(&mut on, RichText::new(tr("Free mouse look")).size(SIZE).strong()).on_hover_text(tr("The mouse looks round on the outside cameras"));
                        if r.changed() {
                            out.actions.push(ReplayAction::FreeLook(on));
                        }
                    }
                }
            });
        });
    });
    out.height = r.response.rect.height();
    out
}

/// The three cameras the Mudroom photo picker offers: the game camera each uses and its label. Blimp cam is gone.
pub const PHOTO_CAMERAS: [(u32, &str); 3] = [(7, "RIGHT"), (0, "COCKPIT"), (4, "RACE CAM")];
const CAMERA_ORDER: [u8; 3] = [0, 1, 2];

/// One racer as the photo picker's actual poster preview draws them (host first).
#[derive(Clone, Debug, Default)]
pub struct PhotoRacer {
    pub name: String,
    pub best_ms: u32,
    pub shot_image: Option<String>,
}

/// The poster whose picture the post-race photo picker shows live: the real draft/event poster on the wall, with the
/// replay frame showing through the slot the chosen photo will actually fill (`live_slot`: None = hero picture,
/// Some(index) = `racers[index]` in the lineup).
#[derive(Clone, Debug)]
pub struct PhotoPoster {
    pub title: String,
    pub host_name: String,
    pub rules: MudroomRules,
    pub time_ms: u32,
    pub racers: Vec<PhotoRacer>,
    pub hero_image: Option<String>,
    pub live_slot: Option<usize>,
    /// The presenter's poster camera index (0 RIGHT, 1 COCKPIT, 2 RACE CAM).
    pub cam: u8,
    /// True for competitors on someone else's event: the presenter's camera is fixed and cannot be changed.
    pub camera_locked: bool,
}

impl PhotoPoster {
    /// The replay view id for the poster's presenter camera.
    pub fn camera_view(&self) -> u32 {
        PHOTO_CAMERAS[(self.cam as usize).min(PHOTO_CAMERAS.len() - 1)].0
    }
    pub fn camera_label(&self) -> &'static str {
        PHOTO_CAMERAS[(self.cam as usize).min(PHOTO_CAMERAS.len() - 1)].1
    }
}

impl Default for PhotoPoster {
    fn default() -> PhotoPoster {
        PhotoPoster {
            title: "NEW EVENT".into(),
            host_name: "Driver".into(),
            rules: MudroomRules::default(),
            time_ms: 0,
            racers: vec![PhotoRacer { name: "Driver".into(), ..Default::default() }],
            hero_image: None,
            live_slot: None,
            cam: 0,
            camera_locked: false,
        }
    }
}

/// The decoded Mudroom art and replay photos the photo picker draws, cached once per race.
#[derive(Default)]
pub struct PhotoUi {
    wall: Option<egui::TextureHandle>,
    paper: Option<egui::TextureHandle>,
    ghost: Option<egui::TextureHandle>,
    open_tag: Option<egui::TextureHandle>,
    full_tag: Option<egui::TextureHandle>,
    images: HashMap<u64, Option<egui::TextureHandle>>,
}

fn sprite_image(bytes: &[u8]) -> Option<omc_assets::image::Image> {
    omc_assets::image::decode_png_rgba(bytes).ok()
}

fn upload_image(ctx: &egui::Context, name: &str, img: omc_assets::image::Image) -> egui::TextureHandle {
    let color = egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
    ctx.load_texture(name, color, egui::TextureOptions::LINEAR)
}

impl PhotoUi {
    fn wall_tex(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.wall.is_none() {
            let img = sprite_image(include_bytes!("../../../assets/mudroom/MUDROOM.png"))?;
            self.wall = Some(upload_image(ctx, "omc-photo-wall", img));
        }
        self.wall.clone()
    }

    fn paper_tex(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.paper.is_none() {
            let mut img = sprite_image(include_bytes!("../../../assets/mudroom/PSTRBTN.png"))?;
            crate::photo::tint_paper_image(&mut img);
            self.paper = Some(upload_image(ctx, "omc-photo-paper", img));
        }
        self.paper.clone()
    }

    fn badge_tex(&mut self, ctx: &egui::Context, which: &str) -> Option<egui::TextureHandle> {
        let (slot, bytes): (&mut Option<egui::TextureHandle>, &[u8]) = match which {
            "ghost" => (&mut self.ghost, include_bytes!("../../../assets/mudroom/GHSTBTN.png")),
            "open" => (&mut self.open_tag, include_bytes!("../../../assets/mudroom/EOPENBTN.png")),
            _ => (&mut self.full_tag, include_bytes!("../../../assets/mudroom/EFULLBTN.png")),
        };
        if slot.is_none() {
            let img = sprite_image(bytes)?;
            *slot = Some(upload_image(ctx, &format!("omc-photo-{which}"), img));
        }
        slot.clone()
    }

    fn data_tex(&mut self, ctx: &egui::Context, data_url: &str) -> Option<egui::TextureHandle> {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in data_url.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        if let Some(cached) = self.images.get(&h) {
            return cached.clone();
        }
        let b64 = data_url.strip_prefix("data:image/png;base64,")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
        let img = omc_assets::image::decode_png_rgba(&bytes).ok()?;
        let tex = upload_image(ctx, &format!("omc-photo-data-{h:016x}"), img);
        self.images.insert(h, Some(tex.clone()));
        Some(tex)
    }
}

/// Draws a texture into `dest`, cropped to cover it (centre crop).
fn draw_cover(painter: &egui::Painter, tex: &egui::TextureHandle, dest: egui::Rect) {
    let size = tex.size();
    let (iw, ih) = (size[0].max(1) as f32, size[1].max(1) as f32);
    let target = dest.width() / dest.height().max(1.0);
    let src = iw / ih;
    let (u0, v0, u1, v1) = if src > target {
        let w = target / src;
        ((1.0 - w) / 2.0, 0.0, 1.0 - (1.0 - w) / 2.0, 1.0)
    } else {
        let h = src / target;
        (0.0, (1.0 - h) / 2.0, 1.0, 1.0 - (1.0 - h) / 2.0)
    };
    let uv = egui::Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u1, v1));
    painter.image(tex.id(), dest, uv, Color32::WHITE);
}

/// Draws a texture into `dest` except `hole`, which stays transparent (the replay shows through it).
fn draw_with_hole(painter: &egui::Painter, tex: &egui::TextureHandle, dest: egui::Rect, hole: egui::Rect) {
    let h = hole.intersect(dest);
    if h.width() <= 0.5 || h.height() <= 0.5 {
        let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(tex.id(), dest, full, Color32::WHITE);
        return;
    }
    let w = dest.width().max(1.0);
    let hh = dest.height().max(1.0);
    let uv = |r: egui::Rect| {
        egui::Rect::from_min_max(
            egui::pos2((r.left() - dest.left()) / w, (r.top() - dest.top()) / hh),
            egui::pos2((r.right() - dest.left()) / w, (r.bottom() - dest.top()) / hh),
        )
    };
    for r in [
        egui::Rect::from_min_max(dest.left_top(), egui::pos2(dest.right(), h.top())),
        egui::Rect::from_min_max(egui::pos2(dest.left(), h.bottom()), dest.right_bottom()),
        egui::Rect::from_min_max(egui::pos2(dest.left(), h.top()), egui::pos2(h.left(), h.bottom())),
        egui::Rect::from_min_max(egui::pos2(h.right(), h.top()), egui::pos2(dest.right(), h.bottom())),
    ] {
        if r.width() > 0.5 && r.height() > 0.5 {
            painter.image(tex.id(), r, uv(r), Color32::WHITE);
        }
    }
}

fn fit_text_size(painter: &egui::Painter, text: &str, max_w: f32, start: f32, min: f32) -> f32 {
    let mut size = start;
    while size > min {
        let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(size), Color32::WHITE);
        if galley.size().x <= max_w {
            break;
        }
        size -= 0.5;
    }
    size.max(min)
}

/// The photo picker on the real Mudroom wall and poster: the 3D replay shows through the poster's actual photo slot,
/// the poster carries its live title, presenter, time, track, settings and lineup (the chosen frame previewed right
/// where it will sit), and the compact controls below pick the camera and frame.
pub fn show_photo(ctx: &egui::Context, strings: &Strings, s: &BarState, poster: &PhotoPoster, ui_art: &mut PhotoUi) -> BarOut {
    let mut out = BarOut::default();
    let screen = ctx.content_rect();
    let tr = |tag: &str| strings.tr(tag);
    let inter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, Id::unique("omc-photo-guide")));
    let full_uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

    // The actual Mudroom wall behind everything. Nothing is painted in the live slot, so the 3D replay shows through.
    let wall_col = Color32::from_rgb(3, 20, 8);
    let (hx, hy, hw, hh) = crate::photo::picker_rect(screen.width(), screen.height(), poster.rules.slots, poster.live_slot);
    let hole = egui::Rect::from_min_size(egui::pos2(screen.left() + hx, screen.top() + hy), egui::vec2(hw, hh));
    if let Some(wall) = ui_art.wall_tex(ctx) {
        let size = wall.size();
        let (iw, ih) = (size[0].max(1) as f32, size[1].max(1) as f32);
        let scale = (screen.width() / iw).min(screen.height() / ih);
        let (dw, dh) = (iw * scale, ih * scale);
        let dest = egui::Rect::from_min_size(
            egui::pos2(screen.left() + (screen.width() - dw) / 2.0, screen.top() + (screen.height() - dh) / 2.0),
            egui::vec2(dw, dh),
        );
        // Fill only the bars outside the 4:3 wall picture (the live slot is inside the picture and stays clear).
        for bar in [
            egui::Rect::from_min_max(screen.left_top(), egui::pos2(dest.left(), screen.bottom())),
            egui::Rect::from_min_max(egui::pos2(dest.right(), screen.top()), screen.right_bottom()),
            egui::Rect::from_min_max(egui::pos2(dest.left(), screen.top()), egui::pos2(dest.right(), dest.top())),
            egui::Rect::from_min_max(egui::pos2(dest.left(), dest.bottom()), egui::pos2(dest.right(), screen.bottom())),
        ] {
            if bar.width() > 0.5 && bar.height() > 0.5 {
                inter.rect_filled(bar, 0.0, wall_col);
            }
        }
        draw_with_hole(&inter, &wall, dest, hole);
    }

    // The poster sheet on the wall, with the same hole at the live slot.
    let (sx, sy, ps) = crate::photo::sheet_rect(screen.width(), screen.height());
    let sheet = egui::Rect::from_min_size(egui::pos2(screen.left() + sx, screen.top() + sy), egui::vec2(crate::photo::SHEET_W * ps, crate::photo::SHEET_H * ps));
    let lx = |v: f32| sheet.left() + v * ps;
    let ly = |v: f32| sheet.top() + v * ps;
    if let Some(paper) = ui_art.paper_tex(ctx) {
        draw_with_hole(&inter, &paper, sheet, hole);
    } else {
        let paper = Color32::from_rgb(crate::photo::PAPER_RGB[0], crate::photo::PAPER_RGB[1], crate::photo::PAPER_RGB[2]);
        for (r, inside) in [
            (egui::Rect::from_min_max(sheet.left_top(), egui::pos2(sheet.right(), hole.top())), true),
            (egui::Rect::from_min_max(egui::pos2(sheet.left(), hole.bottom()), sheet.right_bottom()), true),
            (egui::Rect::from_min_max(egui::pos2(sheet.left(), hole.top()), egui::pos2(hole.left(), hole.bottom())), true),
            (egui::Rect::from_min_max(egui::pos2(hole.right(), hole.top()), egui::pos2(sheet.right(), hole.bottom())), true),
        ] {
            let _ = inside;
            if r.width() > 0.5 && r.height() > 0.5 {
                inter.rect_filled(r, 0.0, paper);
            }
        }
    }

    let ink = Color32::from_rgb(27, 23, 20);
    let dark_red = Color32::from_rgb(168, 58, 20);
    let muted = Color32::from_rgb(92, 76, 58);
    let rule = Color32::from_rgb(188, 168, 136);

    // The poster's hero picture, unless the live replay is showing through the hero itself.
    let hero = egui::Rect::from_min_size(egui::pos2(lx(12.0), ly(16.0)), egui::vec2(203.0 * ps, 112.0 * ps));
    if poster.live_slot.is_some() {
        if let Some(url) = poster.hero_image.as_deref().and_then(|u| ui_art.data_tex(ctx, u)) {
            draw_cover(&inter, &url, hero);
        } else {
            // Painted fallback picture in the poster's condition palette.
            let (top, bottom, ground) = match poster.rules.condition.as_str() {
                "DUSK" => (Color32::from_rgb(64, 42, 92), Color32::from_rgb(188, 120, 96), Color32::from_rgb(58, 84, 52)),
                "STORM" => (Color32::from_rgb(46, 54, 66), Color32::from_rgb(96, 108, 120), Color32::from_rgb(48, 76, 48)),
                "CLOUDY" => (Color32::from_rgb(96, 126, 150), Color32::from_rgb(176, 192, 200), Color32::from_rgb(64, 98, 52)),
                _ => (Color32::from_rgb(72, 142, 208), Color32::from_rgb(180, 216, 234), Color32::from_rgb(72, 104, 54)),
            };
            let mid = hero.top() + hero.height() * 0.45;
            inter.rect_filled(egui::Rect::from_min_max(hero.left_top(), egui::pos2(hero.right(), mid)), 0.0, top);
            inter.rect_filled(egui::Rect::from_min_max(egui::pos2(hero.left(), mid), egui::pos2(hero.right(), hero.top() + hero.height() * 0.68)), 0.0, bottom);
            inter.rect_filled(egui::Rect::from_min_max(egui::pos2(hero.left(), hero.top() + hero.height() * 0.62), hero.right_bottom()), 0.0, ground);
            let bike = Color32::from_rgb(26, 26, 32);
            inter.rect_filled(egui::Rect::from_min_size(egui::pos2(hero.left() + hero.width() * 0.36, hero.top() + hero.height() * 0.34), egui::vec2(hero.width() * 0.28, hero.height() * 0.17)), 0.0, bike);
            inter.rect_filled(egui::Rect::from_min_size(egui::pos2(hero.left() + hero.width() * 0.42, hero.top() + hero.height() * 0.23), egui::vec2(hero.width() * 0.13, hero.height() * 0.13)), 0.0, bike);
            for wx in [0.42, 0.57] {
                inter.rect_filled(egui::Rect::from_min_size(egui::pos2(hero.left() + hero.width() * wx, hero.top() + hero.height() * 0.48), egui::vec2(hero.width() * 0.06, hero.height() * 0.16)), 0.0, bike);
            }
        }
    }

    // Badges over the picture's corners.
    if let Some(ghost) = ui_art.badge_tex(ctx, "ghost") {
        let r = egui::Rect::from_min_size(egui::pos2(lx(12.0), ly(16.0)), egui::vec2(50.0 * ps, 45.0 * ps));
        inter.image(ghost.id(), r, full_uv, Color32::WHITE);
    }
    let full = poster.racers.len() >= poster.rules.slots as usize;
    if let Some(tag) = ui_art.badge_tex(ctx, if full { "full" } else { "open" }) {
        let r = egui::Rect::from_min_size(egui::pos2(lx(139.0), ly(15.0)), egui::vec2(76.0 * ps, 22.0 * ps));
        inter.image(tag.id(), r, full_uv, Color32::WHITE);
    }

    // Live poster lettering.
    let title = if poster.title.trim().is_empty() { "UNTITLED EVENT".to_string() } else { poster.title.trim().to_uppercase() };
    let ts = fit_text_size(&inter, &title, 204.0 * ps, 15.0 * ps, 7.0 * ps);
    inter.text(egui::pos2(lx(114.0), ly(134.0)), Align2::CENTER_CENTER, &title, egui::FontId::proportional(ts), ink);
    let presenter = format!("Presented by {}.", poster.host_name);
    let prs = fit_text_size(&inter, &presenter, 204.0 * ps, 8.0 * ps, 5.0 * ps);
    inter.text(egui::pos2(lx(114.0), ly(149.0)), Align2::CENTER_CENTER, &presenter, egui::FontId::proportional(prs), ink);
    inter.line_segment([egui::pos2(lx(14.0), ly(160.0)), egui::pos2(lx(214.0), ly(160.0))], Stroke::new((1.0 * ps).max(1.0), rule));
    inter.text(egui::pos2(lx(16.0), ly(167.0)), Align2::LEFT_CENTER, "Time to Beat", egui::FontId::proportional(8.0 * ps), ink);
    let time_text = if poster.time_ms > 0 { omc_rules::mudroom::fmt_time(poster.time_ms) } else { "—".into() };
    inter.text(egui::pos2(lx(70.0), ly(167.0)), Align2::LEFT_CENTER, &time_text, egui::FontId::proportional(12.0 * ps), dark_red);
    let track = poster.rules.track.to_uppercase();
    let trs = fit_text_size(&inter, &track, 86.0 * ps, 8.0 * ps, 5.0 * ps);
    inter.text(egui::pos2(lx(214.0), ly(167.0)), Align2::RIGHT_CENTER, &track, egui::FontId::proportional(trs), ink);
    let settings = poster.rules.settings_line();
    let srs = fit_text_size(&inter, &settings, 200.0 * ps, 7.0 * ps, 5.0 * ps);
    inter.text(egui::pos2(lx(114.0), ly(181.0)), Align2::CENTER_CENTER, &settings, egui::FontId::proportional(srs), ink);
    inter.line_segment([egui::pos2(lx(14.0), ly(190.0)), egui::pos2(lx(214.0), ly(190.0))], Stroke::new((1.0 * ps).max(1.0), rule));
    inter.text(egui::pos2(lx(16.0), ly(195.0)), Align2::LEFT_CENTER, "THE LINEUP", egui::FontId::proportional(8.0 * ps), ink);

    let slots = poster.rules.slots.clamp(2, 8) as usize;
    let mid = (slots - 1).min(3);
    let cell_w = (204.0 - 8.0) / 3.0;
    let full_event = poster.racers.len() >= slots;
    for i in 0..slots - 1 {
        let racer = poster.racers.get(1 + i);
        let live = poster.live_slot == Some(1 + i);
        if i < mid {
            let x = lx(16.0 + i as f32 * (cell_w + 4.0));
            let y = ly(206.0);
            let cell = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(cell_w * ps, 44.0 * ps));
            if let Some(r) = racer {
                if !live {
                    if let Some(tex) = r.shot_image.as_deref().and_then(|u| ui_art.data_tex(ctx, u)) {
                        draw_cover(&inter, &tex, cell);
                    } else {
                        draw_small_helmet(&inter, cell, &r.name);
                    }
                }
                let npx = fit_text_size(&inter, &r.name, cell.width(), 8.0 * ps, 5.0 * ps);
                inter.text(egui::pos2(cell.center().x, ly(253.0)), Align2::CENTER_CENTER, &r.name, egui::FontId::proportional(npx), ink);
                let split = omc_rules::mudroom::split_text(r.best_ms, poster.time_ms);
                inter.text(egui::pos2(cell.center().x, ly(264.0)), Align2::CENTER_CENTER, &split, egui::FontId::proportional(7.0 * ps), dark_red);
            } else if !full_event {
                inter.rect_stroke(cell, 0.0, Stroke::new((1.0 * ps).max(1.0), rule), egui::StrokeKind::Inside);
                inter.text(egui::pos2(cell.center().x, ly(253.0)), Align2::CENTER_CENTER, "OPEN SLOT", egui::FontId::proportional(7.0 * ps), muted);
                inter.text(egui::pos2(cell.center().x, ly(265.0)), Align2::CENTER_CENTER, "PHOTO", egui::FontId::proportional(6.0 * ps), muted);
            }
        } else {
            let j = i - mid;
            let scw = (204.0 - 12.0) / 4.0;
            let cx = lx(16.0 + j as f32 * (scw + 4.0));
            let cy = ly(286.0);
            let icon = egui::Rect::from_min_size(egui::pos2(cx, cy), egui::vec2(18.0 * ps, 18.0 * ps));
            if let Some(r) = racer {
                if !live {
                    if let Some(tex) = r.shot_image.as_deref().and_then(|u| ui_art.data_tex(ctx, u)) {
                        draw_cover(&inter, &tex, icon);
                    } else {
                        draw_small_helmet(&inter, icon, &r.name);
                    }
                }
                let npx = fit_text_size(&inter, &r.name, (scw - 22.0) * ps, 6.0 * ps, 4.0 * ps);
                inter.text(egui::pos2(cx + 20.0 * ps, cy + 4.0 * ps), Align2::LEFT_CENTER, &r.name, egui::FontId::proportional(npx), ink);
                let split = omc_rules::mudroom::split_text(r.best_ms, poster.time_ms);
                inter.text(egui::pos2(cx + 20.0 * ps, cy + 13.0 * ps), Align2::LEFT_CENTER, &split, egui::FontId::proportional(5.0 * ps), dark_red);
            } else if !full_event {
                inter.rect_stroke(icon, 0.0, Stroke::new((1.0 * ps).max(1.0), rule), egui::StrokeKind::Inside);
                inter.text(egui::pos2(cx + (20.0 + (scw - 22.0) / 2.0) * ps, cy + 8.0 * ps), Align2::CENTER_CENTER, "OPEN SLOT", egui::FontId::proportional(6.0 * ps), muted);
            }
        }
    }
    // The live slot's outline on the poster.
    inter.rect_stroke(hole, 0.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);

    let compact = screen.width() < 1100.0;
    let size = if compact { 11.0 } else { SIZE };
    let r = egui::Area::new(Id::unique("omc-photo-bar")).anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, if compact { -4.0 } else { -8.0 })).order(egui::Order::Middle).show(ctx, |ui| {
        egui::Frame::new().fill(BAR).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(if compact { 6 } else { 12 }, if compact { 4 } else { 7 })).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(if compact { 4.0 } else { 7.0 });
            ui.spacing_mut().button_padding = Vec2::new(if compact { 5.0 } else { 8.0 }, if compact { 2.0 } else { 4.0 });
            ui.set_max_width((screen.width() - 24.0).max(120.0));
            let v = ui.visuals_mut();
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, PANEL_EDGE);
            v.widgets.inactive.weak_bg_fill = PANEL;
            v.widgets.hovered.weak_bg_fill = PANEL;
            v.widgets.active.weak_bg_fill = PANEL;
            v.override_text_color = Some(BAR_TEXT);
            ui.horizontal_wrapped(|ui| {
                let row = ui.ctx().fonts_mut(|f| f.row_height(&egui::FontId::proportional(size)));
                let mut at = scrub_value(s.clock, s.duration);
                ui.spacing_mut().slider_width = if screen.width() < 560.0 { 70.0 } else if compact { 90.0 } else { 260.0 };
                let slider = ui.add(egui::Slider::new(&mut at, 0.0..=1000.0).step_by(1.0).show_value(false)).on_hover_text(tr("Position"));
                if slider.changed() {
                    out.actions.push(ReplayAction::Seek(at));
                }
                ui.add_sized([size * 4.2, row], egui::Label::new(RichText::new(omc_rules::race_setup::format_race_time(s.clock)).size(size).strong()));
                if poster.camera_locked {
                    ui.add(egui::Label::new(RichText::new(format!("CAM {}", poster.camera_label())).size(size).strong().color(TEXT)));
                } else {
                    for idx in CAMERA_ORDER {
                        let (id, label) = PHOTO_CAMERAS[idx as usize];
                        let active = s.view == id;
                        let b = egui::Button::new(RichText::new(label).size(size).strong().color(if active { Color32::from_rgb(0x1a, 0x12, 0x06) } else { TEXT }))
                            .fill(if active { ACCENT } else { PANEL })
                            .stroke(Stroke::new(1.0, if active { ACCENT } else { PANEL_EDGE }))
                            .corner_radius(CornerRadius::same(6));
                        if ui.add(b).clicked() {
                            out.actions.push(ReplayAction::Camera(id));
                        }
                    }
                }
                let use_btn = egui::Button::new(RichText::new(tr("Use this photo")).size(size).strong().color(Color32::from_rgb(0x1a, 0x12, 0x06)))
                    .fill(ACCENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(6));
                if ui.add(use_btn).clicked() {
                    out.actions.push(ReplayAction::UsePhoto);
                }
                let skip = egui::Button::new(RichText::new(tr("Skip photo")).size(size).strong().color(TEXT))
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, PANEL_EDGE))
                    .corner_radius(CornerRadius::same(6));
                if ui.add(skip).on_hover_text(tr("Close")).clicked() {
                    out.actions.push(ReplayAction::SkipPhoto);
                }
            });
        });
    });
    out.height = r.response.rect.height();
    out
}

/// A small helmet portrait on the poster's lineup when a racer has no chosen replay photo.
fn draw_small_helmet(painter: &egui::Painter, cell: egui::Rect, name: &str) {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    const PALETTE: [[u8; 3]; 8] = [[205, 58, 48], [242, 183, 5], [98, 72, 190], [48, 150, 96], [214, 120, 36], [50, 132, 205], [196, 62, 138], [120, 120, 130]];
    let p = PALETTE[(h as usize) % PALETTE.len()];
    let bg = Color32::from_rgb(30, 28, 26);
    painter.rect_filled(cell, 0.0, bg);
    let cx = cell.center().x;
    let cy = cell.center().y + cell.height() * 0.02;
    let r = (cell.width().min(cell.height()) * 0.36).max(3.0);
    painter.circle_filled(egui::pos2(cx, cy), r, Color32::from_rgb(p[0], p[1], p[2]));
    painter.rect_filled(egui::Rect::from_center_size(egui::pos2(cx, cy - r * 0.12), egui::vec2(r * 1.2, r * 0.4)), 0.0, Color32::from_rgb(20, 24, 34));
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    painter.text(egui::pos2(cx, cy + r * 0.45), Align2::CENTER_CENTER, initial, egui::FontId::proportional((r * 0.85).max(6.0)), Color32::from_rgb(255, 250, 240));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_has_replay_js_controls_in_order_with_their_titles() {
        let titles: Vec<&str> = vcr_buttons(true).iter().map(|b| b.1).collect();
        assert_eq!(
            titles,
            ["To the start (Home)", "Rewind (R)", "Frame back (,)", "Play or pause (Space)", "Frame forward (.)", "Fast forward (F)", "To the end (End)", "Slower ([)", "Faster (])"]
        );
        assert_eq!(vcr_buttons(true)[3].0, "\u{23f8}", "pause while it plays");
        assert_eq!(vcr_buttons(false)[3].0, "\u{25b6}", "play while it does not");
        let tail: Vec<&str> = TAIL_BUTTONS.iter().map(|b| b.0).collect();
        assert_eq!(tail, ["Free camera", "Save", "Save to classic MTM2", "Hide", "Close"]);
    }

    #[test]
    fn the_bar_lies_along_the_bottom_and_every_face_is_drawn() {
        let ctx = egui::Context::default();
        let strings = Strings::default();
        let s = BarState { playing: true, rate: 1.0, clock: 3.0, duration: 60.0, trucks: vec!["1. Mark, Bigfoot".into()], view: 2, ..Default::default() };
        for (w, h) in [(1280.0, 720.0), (640.0, 480.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut bar = BarOut::default();
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_pass(input, |ctx| bar = show(ctx, &strings, &s));
                out.textures_delta.clear();
            }
            let rect = ctx.memory(|m| m.area_rect(Id::unique("omc-replay-controls"))).expect("the bar");
            assert!((rect.bottom() - h).abs() < 1.0 && rect.left().abs() < 1.0 && rect.width() <= w + 1.0, "{w}x{h}: {rect:?}");
            assert!(bar.height > 20.0 && bar.height < h / 2.0, "{w}x{h}: {}", bar.height);
            assert!(bar.actions.is_empty());
        }
        // Hidden: nothing drawn, and the mark and the caption go down to the edge.
        let mut bar = BarOut { height: 1.0, ..Default::default() };
        let mut o = ctx.run_pass(egui::RawInput::default(), |ctx| bar = show(ctx, &strings, &BarState { hidden: true, ..s.clone() }));
        o.textures_delta.clear();
        assert_eq!(bar.height, 0.0);
        // Every face is painted, or written in egui's own fonts.
        for face in vcr_buttons(true).iter().map(|b| b.0).chain([play_face(false), "\u{25c0}", "\u{25b6}"]) {
            let written = ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(SIZE), face));
            assert!(written || !signs_of(face).is_empty(), "{face}");
        }
        assert_eq!(signs_of("\u{23ee}"), [Sign::Bar, Sign::Left, Sign::Left]);
        assert_eq!(signs_of("|\u{25b6}"), [Sign::Bar, Sign::Right]);
        assert!(signs_of("\u{2212}").is_empty() && signs_of("+").is_empty());
    }

    #[test]
    fn every_tag_is_in_the_spanish_table() {
        let es = include_str!("../../omc-rules/assets/lang/es.json");
        let mut tags: Vec<&str> = vcr_buttons(true).iter().map(|b| b.1).collect();
        for (label, title, _) in &TAIL_BUTTONS {
            tags.push(label);
            tags.push(title);
        }
        tags.extend(["Position", "paused", "Truck", "Camera", "Free mouse look", "The mouse looks round on the outside cameras", "Replay saved", "Press H to show the controls", "<<1>> of <<2>>"]);
        for tag in tags {
            let quoted = serde_json::to_string(tag).unwrap();
            assert!(es.contains(&format!("\"tag\": {quoted}")), "{tag}");
        }
    }

    #[test]
    fn the_photo_bar_fits_and_offers_use_and_skip() {
        let ctx = egui::Context::default();
        let strings = Strings::default();
        let s = BarState { playing: false, rate: 1.0, clock: 30.0, duration: 60.0, trucks: vec!["1. Me, Bigfoot".into()], view: 2, ..Default::default() };
        for (w, h) in [(1280.0, 720.0), (960.0, 540.0), (640.0, 480.0), (480.0, 270.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut bar = BarOut::default();
            let poster = PhotoPoster::default();
            let mut art = PhotoUi::default();
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_pass(input, |ctx| bar = show_photo(ctx, &strings, &s, &poster, &mut art));
                out.textures_delta.clear();
            }
            let rect = ctx.memory(|m| m.area_rect(Id::unique("omc-photo-bar"))).expect("the photo bar");
            assert!((rect.bottom() - h).abs() <= 10.0 && (rect.center().x - w / 2.0).abs() < 1.0 && rect.width() <= w + 1.0, "{w}x{h}: {rect:?}");
            assert!(bar.height > 20.0 && bar.height < h / 2.0, "{w}x{h}: {}", bar.height);
            assert!(bar.actions.is_empty());
        }
        // Three poster cameras (RIGHT, COCKPIT, RACE CAM); BLIMP is gone. A locked poster (someone else's event)
        // keeps the presenter's camera and clamps out-of-range indices.
        assert_eq!(PHOTO_CAMERAS.len(), 3);
        assert!(PHOTO_CAMERAS.iter().all(|(_, label)| *label != "BLIMP"));
        let mut poster = PhotoPoster::default();
        for (cam, view, label) in [(0, 7, "RIGHT"), (1, 0, "COCKPIT"), (2, 4, "RACE CAM"), (9, 4, "RACE CAM")] {
            poster.cam = cam;
            assert_eq!(poster.camera_view(), view);
            assert_eq!(poster.camera_label(), label);
        }
        poster.cam = 1;
        poster.camera_locked = true;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 540.0));
        let mut bar = BarOut::default();
        let mut art = PhotoUi::default();
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out = ctx.run_pass(input, |ctx| bar = show_photo(ctx, &strings, &s, &poster, &mut art));
            out.textures_delta.clear();
        }
        assert!(bar.actions.is_empty());
        let es = include_str!("../../omc-rules/assets/lang/es.json");
        for tag in ["Choose a photo from your replay", "Use this photo", "Skip photo", "Poster picture"] {
            let quoted = serde_json::to_string(tag).unwrap();
            assert!(es.contains(&format!("\"tag\": {quoted}")), "{tag}");
        }
    }

    #[test]
    fn the_speed_and_the_position_read_as_replay_js_writes_them() {
        let tr = |s: &str| s.to_string();
        assert_eq!(speed_text(true, 1.0, &tr), "\u{25b6} 1x");
        assert_eq!(speed_text(true, -0.25, &tr), "\u{25c0} 0.25x");
        assert_eq!(speed_text(false, 2.0, &tr), "paused");
        assert_eq!(scrub_value(30.0, 60.0), 500.0);
        assert_eq!(scrub_value(0.0, 0.0), 0.0);
        assert_eq!(omc_rules::race_setup::format_race_time(65.5), "01:05.50");
    }
}
