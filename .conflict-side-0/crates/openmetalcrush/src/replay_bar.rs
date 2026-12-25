//! The instant replay's controls' bar, ported from OpenMTM2 `src/ui/screens/replay.js` (`controls`: the VCR's buttons,
//! `scrub`, `time`, `speed`, `truckSelect`, `viewSelect`, Free camera, `freeLookToggle`, Save, Save to classic MTM2 and
//! Close, each button's title its tooltip) in its look (`styles/screens.css` `.replay-controls`: a bar along the bottom
//! of the view in rgba(8, 10, 8, 0.78), its controls 6 px apart and wrapping, 6 px by 10 px in, the text 13 px
//! semibold in #e8e8e8, a button or a list 3 px by 8 px in; `.replay-scrub` 200 px, at least 120; `.replay-time` and
//! `.replay-speed` 4.5 em wide; `styles/base.css` `button`). Drawn with egui over the replay as the pause menu is
//! (`pause_menu`); what is clicked comes back as `ReplayAction`s for `replay::ReplayView::act`.

use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Id, RichText, Stroke, Vec2};
use omc_rules::cameras::{camera_display_name, CAMERA_MODES};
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
    /// Mudroom photo picker: use the previewed screenshot.
    UsePhoto,
    /// Mudroom photo picker: skip the photo.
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

/// The three cameras the Mudroom screenshots offer: the game camera each uses and its label. Blimp cam is gone.
pub const PHOTO_CAMERAS: [(u32, &str); 3] = [(7, "RIGHT"), (0, "COCKPIT"), (4, "RACE CAM")];
const CAMERA_ORDER: [u8; 3] = [0, 1, 2];
const POSTER_FONT: &str = "omc-poster-bold";

/// One racer as the Mudroom poster draws them (host first).
#[derive(Clone, Debug, Default)]
pub struct PhotoRacer {
    pub name: String,
    pub best_ms: u32,
    pub shot: Option<omc_rules::mudroom::MudroomShot>,
    pub shot_image: Option<String>,
}

/// The real draft/event poster the post-race photo picker previews and edits on the big poster page: the replay
/// screenshot appears in the hero photo (presenter or new draft) or in the competitor's lineup tile (`live_slot`),
/// and the 4:3 preview texture is drawn cover into that same picture slot.
#[derive(Clone, Debug)]
pub struct PhotoPoster {
    pub title: String,
    pub placeholder_title: bool,
    pub host_name: String,
    pub rules: omc_rules::mudroom::MudroomRules,
    pub photo: omc_rules::mudroom::MudroomShot,
    pub time_ms: u32,
    pub racers: Vec<PhotoRacer>,
    pub hero_image: Option<String>,
    pub live_slot: Option<usize>,
    /// The presenter's poster camera index (0 RIGHT, 1 COCKPIT, 2 RACE CAM).
    pub cam: u8,
    /// True for competitors on someone else's event: the presenter's camera is fixed and cannot be changed.
    pub camera_locked: bool,
    /// The live 4:3 preview replaces the picture in `live_slot` (false for the static parity/dev render).
    pub preview: bool,
}

impl PhotoPoster {
    pub fn camera_label(&self) -> &'static str {
        PHOTO_CAMERAS[(self.cam as usize).min(PHOTO_CAMERAS.len() - 1)].1
    }

    /// The poster for an event, with `live_slot` (None: the hero; Some(index): that racer's tile) showing the live
    /// replay preview when `preview` is true. With `preview` false the poster is drawn from its stored photos (the
    /// reference render used by the poster parity tool).
    pub fn from_event(event: &omc_rules::mudroom::MudroomEvent, live_slot: Option<usize>, camera_locked: bool, preview: bool) -> PhotoPoster {
        PhotoPoster {
            title: event.title.clone(),
            placeholder_title: false,
            host_name: event.host_name.clone(),
            rules: event.rules.clone(),
            photo: event.photo.clone(),
            time_ms: event.best_ms(),
            racers: event
                .racers
                .iter()
                .map(|r| PhotoRacer { name: r.name.clone(), best_ms: r.best_ms, shot: r.shot.clone(), shot_image: r.shot_image.clone() })
                .collect(),
            hero_image: event.photo_image.clone(),
            live_slot,
            cam: event.photo.cam.min(2),
            camera_locked,
            preview,
        }
    }
}

impl Default for PhotoPoster {
    fn default() -> PhotoPoster {
        PhotoPoster {
            title: "NEW EVENT".into(),
            placeholder_title: true,
            host_name: "Driver".into(),
            rules: omc_rules::mudroom::MudroomRules::default(),
            photo: omc_rules::mudroom::MudroomShot::default(),
            time_ms: 0,
            racers: vec![PhotoRacer { name: "Driver".into(), ..Default::default() }],
            hero_image: None,
            live_slot: None,
            cam: 0,
            camera_locked: false,
            preview: true,
        }
    }
}

/// The decoded Mudroom art, replay photos and live 4:3 preview the photo picker draws, cached once per race.
#[derive(Default)]
pub struct PhotoUi {
    fonts_installed: bool,
    wall: Option<egui::TextureHandle>,
    paper: Option<egui::TextureHandle>,
    ghost: Option<egui::TextureHandle>,
    open_tag: Option<egui::TextureHandle>,
    full_tag: Option<egui::TextureHandle>,
    images: HashMap<u64, Option<egui::TextureHandle>>,
    preview: Option<(u64, egui::TextureHandle)>,
    /// The latest settled 4:3 camera view (480 x 360 RGBA), for the preview texture and the chosen PNG.
    pub preview_rgba: Vec<u8>,
    preview_serial: u64,
    /// Whether the replay camera/frame is still settling for the next preview.
    pub settling: bool,
}

fn sprite_image(bytes: &[u8]) -> Option<omc_assets::image::Image> {
    omc_assets::image::decode_png_rgba(bytes).ok()
}

fn upload_image(ctx: &egui::Context, name: &str, img: omc_assets::image::Image) -> egui::TextureHandle {
    let color = egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
    ctx.load_texture(name, color, egui::TextureOptions::LINEAR)
}

impl PhotoUi {
    /// Installs the poster's Arial-bold family (matching the bitmap big poster's ArialPx text) plus the control font,
    /// once for this race's egui context.
    pub fn ensure_fonts(&mut self, ctx: &egui::Context) {
        if self.fonts_installed {
            return;
        }
        self.fonts_installed = true;
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("omc-control-bold".into(), egui::FontData::from_static(include_bytes!("../../../assets/fonts/open-sans-bold.ttf")).into());
        let mut control = vec!["omc-control-bold".to_string()];
        if let Some(defaults) = fonts.families.get(&egui::FontFamily::Proportional) {
            control.extend(defaults.iter().cloned());
        }
        fonts.families.insert(egui::FontFamily::Name("omc-control-bold".into()), control);
        let bold = omc_ui::bitmap::ttf::system_font_bytes(omc_ui::bitmap::ttf::Family::Arial, true)
            .unwrap_or_else(|| include_bytes!("../../../assets/fonts/open-sans-bold.ttf").to_vec());
        fonts.font_data.insert(POSTER_FONT.into(), egui::FontData::from_owned(bold).into());
        let mut poster = vec![POSTER_FONT.to_string()];
        if let Some(defaults) = fonts.families.get(&egui::FontFamily::Proportional) {
            poster.extend(defaults.iter().cloned());
        }
        fonts.families.insert(egui::FontFamily::Name(POSTER_FONT.into()), poster);
        ctx.set_fonts(fonts);
    }

    /// The latest settled preview pixels, ready for the next rendered overlay frame.
    pub fn set_preview(&mut self, rgba: Vec<u8>) {
        self.preview_rgba = rgba;
        self.preview_serial = self.preview_serial.wrapping_add(1);
    }

    fn preview_tex(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        if self.preview_rgba.len() != crate::photo::PHOTO_W * crate::photo::PHOTO_H * 4 {
            return None;
        }
        if let Some((serial, tex)) = &self.preview {
            if *serial == self.preview_serial {
                return Some(tex.clone());
            }
        }
        let img = egui::ColorImage::from_rgba_unmultiplied([crate::photo::PHOTO_W, crate::photo::PHOTO_H], &self.preview_rgba);
        let tex = ctx.load_texture(format!("omc-photo-preview-{}", self.preview_serial), img, egui::TextureOptions::LINEAR);
        self.preview = Some((self.preview_serial, tex.clone()));
        Some(tex)
    }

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

fn poster_font(px: f32) -> FontId {
    FontId::new(px.max(1.0), FontFamily::Name(POSTER_FONT.into()))
}

fn fit_poster_size(painter: &egui::Painter, text: &str, max_w: f32, start: f32, min: f32) -> f32 {
    let mut size = start;
    while size > min {
        let galley = painter.layout_no_wrap(text.to_string(), poster_font(size), Color32::WHITE);
        if galley.size().x <= max_w {
            break;
        }
        size -= 0.5;
    }
    size.max(min)
}

fn accent_rgb(name: &str) -> [u8; 3] {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    const PALETTE: [[u8; 3]; 8] = [[205, 58, 48], [242, 183, 5], [98, 72, 190], [48, 150, 96], [214, 120, 36], [50, 132, 205], [196, 62, 138], [120, 120, 130]];
    PALETTE[(h as usize) % PALETTE.len()]
}

fn tint_color(condition: &str) -> Option<Color32> {
    match condition.to_uppercase().as_str() {
        "CLOUDY" => Some(Color32::from_rgba_unmultiplied(120, 145, 160, 70)),
        "DUSK" => Some(Color32::from_rgba_unmultiplied(26, 30, 74, 84)),
        "STORM" => Some(Color32::from_rgba_unmultiplied(24, 32, 44, 110)),
        _ => None,
    }
}

/// The painted fallback landscape matching the bitmap poster's `draw_landscape` (same rects and colors).
fn draw_landscape_egui(painter: &egui::Painter, r: egui::Rect, condition: &str, seed: usize) {
    let (x, y, w, h) = (r.left(), r.top(), r.width(), r.height());
    let sky = match condition.to_uppercase().as_str() {
        "DUSK" => [92u8, 62, 110],
        "STORM" => [58, 66, 78],
        "CLOUDY" => [118, 146, 168],
        _ => [116, 178, 220],
    };
    let fill = |painter: &egui::Painter, x: f32, y: f32, w: f32, h: f32, c: [u8; 3], a: u8| {
        let col = if a == 255 { Color32::from_rgb(c[0], c[1], c[2]) } else { Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a) };
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)), 0.0, col);
    };
    fill(painter, x, y, w, h, sky, 255);
    fill(painter, x, y + h * 0.42, w, h * 0.58, [sky[0].saturating_add(22), sky[1].saturating_add(18), sky[2].saturating_add(10)], 255);
    if condition.eq_ignore_ascii_case("DUSK") {
        fill(painter, x + w * 0.62, y + h * 0.34, w * 0.16, h * 0.16, [250, 190, 90], 255);
    } else if !condition.eq_ignore_ascii_case("STORM") {
        fill(painter, x + w * 0.70, y + h * 0.14, w * 0.12, h * 0.12, [255, 236, 170], 220);
    }
    let hill = [(60 + (seed * 37) % 120) as u8 + 46, (110 + (seed * 13) % 40) as u8, 52, 255];
    for i in 0..5 {
        let hw = w * 0.28;
        let hx = x + w * (i as f32 * 0.24) - w * 0.08;
        let hy = y + h * 0.42 - (8.0 + ((i * 7 + seed * 3) % 16) as f32) * r.height() / 112.0 * 1.0;
        fill(painter, hx, hy, hw, h * 0.22, [hill[0], hill[1], hill[2]], 255);
    }
    fill(painter, x, y + h * 0.62, w, h * 0.38, [74, 104, 56], 255);
    fill(painter, x, y + h * 0.80, w, h * 0.20, [116, 86, 54], 255);
    fill(painter, x + w * 0.24, y + h * 0.58, w * 0.28, h * 0.10, [152, 116, 74], 255);
    fill(painter, x + w * 0.44, y + h * 0.50, w * 0.16, h * 0.18, [166, 128, 82], 255);
    if condition.eq_ignore_ascii_case("STORM") {
        for i in 0..10 {
            fill(painter, x + w * (i as f32 + 0.3) / 10.0, y + h * 0.08, 1.0 * r.width() / 203.0, h * 0.30, [210, 220, 230], 90);
        }
    }
}

fn draw_small_helmet_egui(painter: &egui::Painter, cell: egui::Rect, name: &str, shot: Option<&omc_rules::mudroom::MudroomShot>, unit: f32) {
    let a = accent_rgb(name);
    let bg = Color32::from_rgb(32, 30, 28);
    painter.rect_filled(cell, 0.0, bg);
    if let Some(s) = shot {
        let c = match s.condition.to_uppercase().as_str() {
            "CLOUDY" => Color32::from_rgb(86, 104, 118),
            "DUSK" => Color32::from_rgb(62, 42, 78),
            "STORM" => Color32::from_rgb(44, 52, 64),
            _ => Color32::from_rgb(84, 124, 150),
        };
        painter.rect_filled(cell, 0.0, c);
        if let Some(t) = tint_color(&s.condition) {
            painter.rect_filled(cell, 0.0, t);
        }
    }
    let cx = cell.center().x;
    let cy = cell.top() + cell.height() * 0.52;
    let rad = cell.width().min(cell.height()) * 0.34;
    for i in 0..10 {
        let t = i as f32 / 10.0;
        let half = rad * (1.0 - (t * 2.0 - 1.0).powi(2)).max(0.0).sqrt();
        let y = cy - rad + t * rad * 2.0;
        let color = Color32::from_rgb(a[0].saturating_add((t * 30.0) as u8), a[1], a[2]);
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(cx - half, y), egui::vec2(half * 2.0, rad * 2.0 / 10.0 + 0.6 * unit / 1.0)), 0.0, color);
    }
    painter.rect_filled(egui::Rect::from_min_size(egui::pos2(cx - rad * 0.78, cy - rad * 0.20), egui::vec2(rad * 1.56, rad * 0.34)), 0.0, Color32::from_rgb(20, 24, 34));
    painter.rect_filled(egui::Rect::from_min_size(egui::pos2(cx - rad * 0.55, cy - rad * 0.28), egui::vec2(rad * 0.9, rad * 0.10)), 0.0, Color32::from_rgba_unmultiplied(230, 238, 248, 180));
    painter.rect_filled(egui::Rect::from_min_size(egui::pos2(cx - rad * 0.10, cy - rad * 0.95), egui::vec2(rad * 0.20, rad * 0.70)), 0.0, Color32::from_rgba_unmultiplied(250, 250, 250, 220));
}

/// The in-renderer photo picker: the same full-height big poster as the menu big poster page, fixed left, with the
/// live 4:3 camera preview drawn into its picture slot and the scrub/camera controls on the right. Continue (bottom
/// right) keeps the previewed 4:3 screenshot; Skip closes without one.
pub fn show_photo(ctx: &egui::Context, strings: &Strings, s: &BarState, poster: &PhotoPoster, ui_art: &mut PhotoUi) -> BarOut {
    let mut out = BarOut::default();
    let screen = ctx.content_rect();
    let tr = |tag: &str| strings.tr(tag);
    let inter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, Id::unique("omc-photo-poster")));
    let full_uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let map = omc_ui::bitmap::ui::StageMap::fit(screen.width(), screen.height());
    let u = map.scale;
    let sr = |x: f32, y: f32, w: f32, h: f32| -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(screen.left() + map.offset[0] + x * map.scale, screen.top() + map.offset[1] + y * map.scale),
            egui::vec2(w * map.scale, h * map.scale),
        )
    };
    let stage = sr(0.0, 0.0, 640.0, 480.0);
    // The big poster page's backdrop: the Mudroom wall dimmed, no main-menu buttons.
    inter.rect_filled(screen, 0.0, Color32::from_rgb(11, 13, 18));
    if let Some(wall) = ui_art.wall_tex(ctx) {
        inter.image(wall.id(), stage, full_uv, Color32::WHITE);
    }
    inter.rect_filled(sr(0.0, 0.0, 640.0, 432.0), 0.0, Color32::from_rgba_unmultiplied(6, 10, 8, 168));

    let ps = omc_rules::mudroom::BIG_POSTER_SCALE * map.scale;
    let sx = screen.left() + map.offset[0] + omc_rules::mudroom::BIG_POSTER_X * map.scale;
    let sy = screen.top() + map.offset[1] + omc_rules::mudroom::BIG_POSTER_Y * map.scale;
    let lx = |v: f32| sx + v * ps;
    let ly = |v: f32| sy + v * ps;
    let sheet = egui::Rect::from_min_size(egui::pos2(sx, sy), egui::vec2(omc_rules::mudroom::POSTER_W * ps, omc_rules::mudroom::POSTER_H * ps));
    if let Some(paper) = ui_art.paper_tex(ctx) {
        inter.image(paper.id(), sheet, full_uv, Color32::WHITE);
    } else {
        inter.rect_filled(sheet, 0.0, Color32::from_rgb(crate::photo::PAPER_RGB[0], crate::photo::PAPER_RGB[1], crate::photo::PAPER_RGB[2]));
    }
    let ink = Color32::from_rgb(27, 23, 20);
    let dark_red = Color32::from_rgb(168, 58, 20);
    let muted = Color32::from_rgb(92, 76, 58);
    let rule = Color32::from_rgb(188, 168, 136);
    let gold = Color32::from_rgb(242, 183, 5);
    let preview_tex = if poster.preview { ui_art.preview_tex(ctx) } else { None };

    // Hero picture.
    let hero = egui::Rect::from_min_size(egui::pos2(lx(12.0), ly(16.0)), egui::vec2(203.0 * ps, 112.0 * ps));
    let hero_tex = if poster.preview && poster.live_slot.is_none() {
        preview_tex.clone()
    } else {
        poster.hero_image.as_deref().and_then(|u| ui_art.data_tex(ctx, u))
    };
    if let Some(tex) = hero_tex {
        draw_cover(&inter, &tex, hero);
    } else {
        let seed = (poster.rules.track.len() + poster.photo.cam as usize) % 7;
        draw_landscape_egui(&inter, hero, &poster.photo.condition, seed);
        if let Some(t) = tint_color(&poster.photo.condition) {
            inter.rect_filled(hero, 0.0, t);
        }
    }
    if let Some(ghost) = ui_art.badge_tex(ctx, "ghost") {
        let r = egui::Rect::from_min_size(egui::pos2(lx(12.0), ly(16.0)), egui::vec2(50.0 * ps, 45.0 * ps));
        inter.image(ghost.id(), r, full_uv, Color32::WHITE);
    }
    let slots = poster.rules.slots.clamp(2, 8);
    let full = poster.racers.len() >= slots as usize;
    if let Some(tag) = ui_art.badge_tex(ctx, if full { "full" } else { "open" }) {
        let r = egui::Rect::from_min_size(egui::pos2(lx(139.0), ly(15.0)), egui::vec2(76.0 * ps, 22.0 * ps));
        inter.image(tag.id(), r, full_uv, Color32::WHITE);
    }

    // Text and rules, matching the bitmap big poster's coordinates and Arial-bold sizes.
    let fs = |px: f32| px * omc_rules::mudroom::BIG_POSTER_SCALE * map.scale;
    let title = if poster.title.trim().is_empty() {
        if poster.placeholder_title { "EVENT NAME".to_string() } else { "UNTITLED EVENT".to_string() }
    } else {
        poster.title.trim().to_uppercase()
    };
    let title_color = if poster.title.trim().is_empty() && poster.placeholder_title { Color32::from_rgb(150, 132, 106) } else { ink };
    let tpx = fit_poster_size(&inter, &title, 204.0 * ps, fs(15.0), fs(7.0));
    inter.text(egui::pos2(lx(114.0), ly(131.0)), Align2::CENTER_TOP, &title, poster_font(tpx), title_color);
    let presenter = format!("Presented by {}.", poster.host_name);
    inter.text(egui::pos2(lx(114.0), ly(148.0)), Align2::CENTER_TOP, &presenter, poster_font(fs(8.0)), ink);
    inter.line_segment([egui::pos2(lx(14.0), ly(160.0)), egui::pos2(lx(214.0), ly(160.0))], Stroke::new((1.0 * ps).max(1.0), rule));
    inter.text(egui::pos2(lx(16.0), ly(164.0)), Align2::LEFT_TOP, "Time to Beat", poster_font(fs(8.0)), ink);
    let time_text = if poster.time_ms > 0 { omc_rules::mudroom::fmt_time(poster.time_ms) } else { "—".into() };
    inter.text(egui::pos2(lx(70.0), ly(162.0)), Align2::LEFT_TOP, &time_text, poster_font(fs(12.0)), if poster.time_ms > 0 { dark_red } else { muted });
    let track = poster.rules.track.to_uppercase();
    let trpx = fit_poster_size(&inter, &track, 86.0 * ps, fs(8.0), fs(6.0));
    inter.text(egui::pos2(lx(214.0), ly(164.0)), Align2::RIGHT_TOP, &track, poster_font(trpx), ink);
    let settings = poster.rules.settings_line();
    let sepx = fit_poster_size(&inter, &settings, 200.0 * ps, fs(7.0), fs(5.0));
    inter.text(egui::pos2(lx(114.0), ly(178.0)), Align2::CENTER_TOP, &settings, poster_font(sepx), ink);
    inter.line_segment([egui::pos2(lx(14.0), ly(190.0)), egui::pos2(lx(214.0), ly(190.0))], Stroke::new((1.0 * ps).max(1.0), rule));

    // Picture-tile lineup: one row of 3 larger tiles, then a row of 4 smaller ones; no "THE LINEUP" heading.
    let cells = omc_rules::mudroom::lineup_cells(slots);
    let border_t = (1.2 * omc_rules::mudroom::BIG_POSTER_SCALE * map.scale).max(1.0);
    for (i, cell) in cells.iter().enumerate() {
        let pic = omc_rules::mudroom::lineup_picture(*cell);
        let fh = omc_rules::mudroom::lineup_footer_h(cell[3]);
        let tile = egui::Rect::from_min_size(egui::pos2(lx(cell[0]), ly(cell[1])), egui::vec2(cell[2] * ps, cell[3] * ps));
        let image = egui::Rect::from_min_size(egui::pos2(lx(pic[0]), ly(pic[1])), egui::vec2(pic[2] * ps, pic[3] * ps));
        let footer = egui::Rect::from_min_size(egui::pos2(lx(cell[0]), ly(cell[1] + pic[3])), egui::vec2(cell[2] * ps, fh * ps));
        let wide = cell[2] >= 80.0;
        let tall = cell[3] >= 80.0;
        let racer = poster.racers.get(1 + i);
        let live = poster.preview && poster.live_slot == Some(1 + i);
        if let Some(r) = racer {
            let tex = if live { preview_tex.clone() } else { r.shot_image.as_deref().and_then(|u| ui_art.data_tex(ctx, u)) };
            if let Some(tex) = tex {
                draw_cover(&inter, &tex, image);
            } else {
                draw_small_helmet_egui(&inter, image, &r.name, r.shot.as_ref(), map.scale);
            }
            inter.rect_filled(footer, 0.0, Color32::from_rgb(246, 237, 216));
            inter.rect_filled(egui::Rect::from_min_size(footer.left_top(), egui::vec2(footer.width(), (1.0 * ps).max(1.0))), 0.0, rule);
            let split = omc_rules::mudroom::split_text(r.best_ms, poster.time_ms);
            let npx = fit_poster_size(&inter, &r.name, cell[2] * ps - 4.0 * ps, fs(if wide { 8.0 } else { 7.0 }), fs(5.0));
            let spx = fit_poster_size(&inter, &split, cell[2] * ps - 4.0 * ps, fs(if wide { 7.0 } else { 6.0 }), fs(5.0));
            let y_name = ly(cell[1] + pic[3] + if tall { 1.0 } else { 0.0 });
            let y_split = ly(cell[1] + pic[3] + if tall { 9.0 } else { 7.0 });
            inter.text(egui::pos2(tile.center().x, y_name), Align2::CENTER_TOP, &r.name, poster_font(npx), ink);
            inter.text(egui::pos2(tile.center().x, y_split), Align2::CENTER_TOP, &split, poster_font(spx), dark_red);
        } else if !full {
            inter.rect_filled(tile, 0.0, Color32::from_rgb(232, 219, 192));
            inter.rect_filled(image, 0.0, Color32::from_rgb(224, 208, 179));
            inter.rect_filled(footer, 0.0, Color32::from_rgb(244, 234, 211));
            let small = image.width().min(image.height());
            let med = (small * 0.17).clamp(5.0 * omc_rules::mudroom::BIG_POSTER_SCALE * map.scale, 16.0 * omc_rules::mudroom::BIG_POSTER_SCALE * map.scale);
            let c = image.center();
            inter.circle_filled(c, med, Color32::from_rgb(203, 185, 156));
            let arm = med * 0.62;
            let th = (med * 0.28).max(1.5 * omc_rules::mudroom::BIG_POSTER_SCALE * map.scale);
            inter.rect_filled(egui::Rect::from_center_size(c, egui::vec2(arm * 2.0, th)), 0.0, Color32::from_rgb(112, 94, 72));
            inter.rect_filled(egui::Rect::from_center_size(c, egui::vec2(th, arm * 2.0)), 0.0, Color32::from_rgb(112, 94, 72));
            let label = "OPEN SLOT";
            let fpx = fit_poster_size(&inter, label, cell[2] * ps - 4.0 * ps, fs(if wide { 7.0 } else { 6.0 }), fs(5.0));
            let lh = inter.layout_no_wrap(label.into(), poster_font(fpx), Color32::WHITE).size().y;
            let y = footer.top() + (footer.height() - lh) * 0.5 - ps;
            inter.text(egui::pos2(tile.center().x, y), Align2::CENTER_TOP, label, poster_font(fpx), muted);
        }
        let border = if racer.is_some() { Color32::from_rgb(78, 62, 46) } else { Color32::from_rgb(150, 132, 106) };
        inter.rect_stroke(tile, 0.0, Stroke::new(border_t, border), egui::StrokeKind::Inside);
    }
    if poster.preview {
        // A thin accent outline on the slot the live preview is filling.
        let live_rect = match poster.live_slot {
            None => hero,
            Some(index) => cells.get(index - 1).map(|cell| {
                let pic = omc_rules::mudroom::lineup_picture(*cell);
                egui::Rect::from_min_size(egui::pos2(lx(pic[0]), ly(pic[1])), egui::vec2(pic[2] * ps, pic[3] * ps))
            }).unwrap_or(hero),
        };
        inter.rect_stroke(live_rect, 0.0, Stroke::new((2.0 * map.scale).max(2.0), ACCENT), egui::StrokeKind::Outside);
    }

    // Right-hand controls panel: scrub, cameras, skip; Continue sits bottom-right like the menu big poster's bar.
    let panel = sr(360.0, 8.0, 270.0, 392.0);
    let mut bar_actions = Vec::new();
    let mut continue_clicked = false;
    egui::Area::new(Id::unique("omc-photo-panel")).fixed_pos(panel.left_top()).order(egui::Order::Middle).show(ctx, |ui| {
        egui::Frame::new().fill(PANEL).corner_radius(CornerRadius::same((8.0 * u).round().max(1.0) as u8)).stroke(Stroke::new((1.0 * u).max(1.0), PANEL_EDGE)).inner_margin(egui::Margin::same((10.0 * u).round() as i8)).show(ui, |ui| {
            ui.set_width(panel.width() - 20.0 * u);
            let v = ui.visuals_mut();
            v.widgets.hovered.bg_stroke = Stroke::new((1.0 * u).max(1.0), ACCENT);
            v.widgets.inactive.bg_stroke = Stroke::new((1.0 * u).max(1.0), PANEL_EDGE);
            v.widgets.inactive.weak_bg_fill = PANEL;
            v.override_text_color = Some(TEXT);
            ui.label(RichText::new(tr("Choose a photo from your replay")).size(12.5 * u).strong().color(TEXT));
            ui.label(RichText::new("4:3 RACE SCREENSHOT · AUTO-SAVED").size(8.0 * u).strong().color(Color32::from_rgb(170, 166, 156)));
            ui.add_space(5.0 * u);
            let gold_label = Color32::from_rgb(255, 214, 40);
            ui.label(RichText::new("DRAG THE BIG YELLOW SLIDER").size(10.5 * u).strong().color(gold_label));
            ui.label(RichText::new(if ui_art.settling { tr("Camera settling...") } else { "PICK THE FRAME FOR YOUR POSTER PHOTO".to_string() }).size(8.0 * u).strong().color(Color32::from_rgb(232, 228, 216)));
            ui.add_space(2.0 * u);
            let mut at = scrub_value(s.clock, s.duration);
            // A big, unmistakable slider styled after the classic garage transfer slider (blue rail, black groove,
            // bright active bar and blue-rimmed thumb), with the lime fill changed to yellow.
            let (rail, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0 * u), egui::Sense::click_and_drag());
            if resp.clicked() || resp.dragged() || resp.is_pointer_button_down_on() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let t = ((p.x - rail.left()) / rail.width().max(1.0)).clamp(0.0, 1.0) as f64;
                    let next = (t * 1000.0).round();
                    if (next - at).abs() >= 0.5 {
                        at = next;
                        bar_actions.push(ReplayAction::Seek(at));
                    }
                }
            }
            let blue = Color32::from_rgb(22, 66, 224);
            let yellow = Color32::from_rgb(255, 214, 40);
            let groove = Color32::from_rgb(5, 7, 11);
            let rad = |px: f32| CornerRadius::same((px * u).round().clamp(1.0, 255.0) as u8);
            let p = ui.painter();
            p.rect_filled(rail, rad(7.0), blue);
            p.rect_filled(rail.shrink(4.0 * u), rad(4.0), groove);
            let inner = rail.shrink(4.0 * u);
            let t = (at / 1000.0).clamp(0.0, 1.0) as f32;
            let thumb_w = 24.0 * u;
            let thumb_x = inner.left() + t * (inner.width() - thumb_w).max(0.0);
            let thumb = egui::Rect::from_min_size(egui::pos2(thumb_x, rail.top() + 2.0 * u), egui::vec2(thumb_w, rail.height() - 4.0 * u));
            let center = thumb.center().x;
            if center > inner.left() {
                p.rect_filled(egui::Rect::from_min_max(inner.left_top(), egui::pos2(center, inner.bottom())), rad(3.0), yellow);
            }
            p.rect_filled(thumb, rad(4.0), blue);
            let center_in = thumb.shrink2(egui::vec2(4.0 * u, 4.0 * u));
            let lit = resp.hovered() || resp.dragged() || resp.is_pointer_button_down_on();
            p.rect_filled(center_in, rad(3.0), if lit { Color32::WHITE } else { yellow });
            for dx in [-3.0f32, 3.0] {
                p.rect_filled(
                    egui::Rect::from_center_size(egui::pos2(center + dx * u, thumb.center().y), egui::vec2(1.6 * u, thumb.height() * 0.44)),
                    0.0,
                    Color32::from_rgb(22, 66, 224),
                );
            }
            if lit {
                p.rect_stroke(rail.expand(2.0 * u), rad(8.0), Stroke::new((2.0 * u).max(1.5), Color32::WHITE), egui::StrokeKind::Outside);
            }
            ui.add_space(2.0 * u);
            ui.label(RichText::new(omc_rules::race_setup::format_race_time(s.clock)).size(14.0 * u).strong().color(TEXT));
            ui.add_space(4.0 * u);
            ui.label(RichText::new("Camera").size(10.5 * u).strong().color(TEXT));
            if poster.camera_locked {
                ui.label(RichText::new(format!("CAM {}", poster.camera_label())).size(11.0 * u).strong().color(TEXT));
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0 * u, 3.0 * u);
                    ui.spacing_mut().button_padding = Vec2::new(5.0 * u, 2.0 * u);
                    for idx in CAMERA_ORDER {
                        let (id, label) = PHOTO_CAMERAS[idx as usize];
                        let active = s.view == id;
                        let b = egui::Button::new(RichText::new(label).size(9.5 * u).strong().color(if active { Color32::from_rgb(0x1a, 0x12, 0x06) } else { TEXT }))
                            .fill(if active { ACCENT } else { PANEL })
                            .stroke(Stroke::new((1.0 * u).max(1.0), if active { ACCENT } else { PANEL_EDGE }))
                            .corner_radius(CornerRadius::same((5.0 * u).round().max(1.0) as u8));
                        if ui.add(b).clicked() {
                            bar_actions.push(ReplayAction::Camera(id));
                        }
                    }
                });
            }
            ui.add_space(4.0 * u);
            ui.label(RichText::new("The whole 4:3 view is placed in the poster's photo slot.").size(8.5 * u).color(Color32::from_rgb(170, 166, 156)));
            ui.add_space(5.0 * u);
            let skip = egui::Button::new(RichText::new(tr("Skip photo")).size(10.5 * u).strong().color(TEXT))
                .fill(PANEL)
                .stroke(Stroke::new((1.0 * u).max(1.0), PANEL_EDGE))
                .corner_radius(CornerRadius::same((5.0 * u).round().max(1.0) as u8));
            if ui.add(skip).on_hover_text(tr("Close")).clicked() {
                bar_actions.push(ReplayAction::SkipPhoto);
            }
        });
    });
    // Continue: the big poster page's lone bottom-right button.
    let cont = sr(508.0, 408.0, 118.0, 44.0);
    let ready = !poster.preview || preview_tex.is_some();
    egui::Area::new(Id::unique("omc-photo-continue")).fixed_pos(cont.left_top()).order(egui::Order::Middle).show(ctx, |ui| {
        let b = egui::Button::new(RichText::new("Continue").size(16.0 * u).strong().color(if ready { Color32::from_rgb(0x1a, 0x12, 0x06) } else { Color32::from_rgb(90, 86, 78) }))
            .fill(if ready { gold } else { Color32::from_rgb(70, 66, 58) })
            .stroke(Stroke::new((1.0 * u).max(1.0), if ready { Color32::from_rgb(255, 230, 140) } else { PANEL_EDGE }))
            .corner_radius(CornerRadius::same((6.0 * u).round().max(1.0) as u8));
        if ui.add_enabled_ui(ready, |ui| ui.add_sized([cont.width(), cont.height()], b)).inner.clicked() {
            continue_clicked = true;
        }
    });
    if continue_clicked {
        bar_actions.push(ReplayAction::UsePhoto);
    }
    out.actions = bar_actions;
    out.height = 0.0;
    out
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
    fn photo_cameras_are_three_without_blimp() {
        assert_eq!(PHOTO_CAMERAS, [(7, "RIGHT"), (0, "COCKPIT"), (4, "RACE CAM")]);
        assert!(PHOTO_CAMERAS.iter().all(|(_, label)| *label != "BLIMP"));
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
