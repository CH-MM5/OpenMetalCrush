//! Game-side Mudroom poster images: renders an event's flyer to a 456 x 620 PNG data URL that the server stores and
//! serves blindly (the server never draws posters from metadata). Uses the bundled high-resolution paper and badges,
//! the event's chosen replay photos and the same split-from-best lineup rule as the on-screen flyer.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use base64::Engine;
use omc_assets::image::Image as AssetImage;
use omc_rules::mudroom::{fmt_time, lineup_cells, lineup_footer_h, lineup_picture, split_text, MudroomEvent};
use std::sync::OnceLock;

const W: u32 = 456;
const H: u32 = 620;
const PAPER_FALLBACK: [u8; 4] = [239, 227, 200, 255];
const INK: [u8; 4] = [27, 23, 20, 255];
const DARK_RED: [u8; 4] = [168, 58, 20, 255];
const MUTED: [u8; 4] = [92, 76, 58, 255];
const RULE: [u8; 4] = [188, 168, 136, 255];

fn poster_font() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::try_from_slice(include_bytes!("../../../assets/fonts/open-sans-bold.ttf")).expect("embedded poster font"))
}

fn paper_image() -> Option<&'static AssetImage> {
    static IMG: OnceLock<Option<AssetImage>> = OnceLock::new();
    IMG.get_or_init(|| {
        let mut img = omc_assets::image::decode_png_rgba(include_bytes!("../../../assets/mudroom/PSTRBTN.png")).ok()?;
        crate::photo::tint_paper_image(&mut img);
        Some(img)
    })
    .as_ref()
}

fn badge(which: &str) -> Option<&'static AssetImage> {
    static GHOST: OnceLock<Option<AssetImage>> = OnceLock::new();
    static OPEN: OnceLock<Option<AssetImage>> = OnceLock::new();
    static FULL: OnceLock<Option<AssetImage>> = OnceLock::new();
    let slot = match which {
        "ghost" => &GHOST,
        "full" => &FULL,
        _ => &OPEN,
    };
    slot.get_or_init(|| {
        let bytes: &[u8] = match which {
            "ghost" => include_bytes!("../../../assets/mudroom/GHSTBTN.png"),
            "full" => include_bytes!("../../../assets/mudroom/EFULLBTN.png"),
            _ => include_bytes!("../../../assets/mudroom/EOPENBTN.png"),
        };
        omc_assets::image::decode_png_rgba(bytes).ok()
    })
    .as_ref()
}

fn data_image(data_url: &str) -> Option<AssetImage> {
    let bytes = data_url.strip_prefix("data:image/png;base64,")?;
    let raw = base64::engine::general_purpose::STANDARD.decode(bytes).ok()?;
    omc_assets::image::decode_png_rgba(&raw).ok()
}

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h * 4) as usize] }
    }

    fn pixel(&mut self, x: i32, y: i32, c: [u8; 4], cov: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let sa = (c[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
        if sa <= 0.002 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let da = self.px[i + 3] as f32 / 255.0;
        let out = sa + da * (1.0 - sa);
        for k in 0..3 {
            let v = (c[k] as f32 * sa + self.px[i + k] as f32 * da * (1.0 - sa)) / out;
            self.px[i + k] = v.round().clamp(0.0, 255.0) as u8;
        }
        self.px[i + 3] = (out * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: [u8; 4]) {
        let (x0, y0) = (x.round() as i32, y.round() as i32);
        let (x1, y1) = ((x + w).round() as i32, (y + h).round() as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                self.pixel(px, py, c, 1.0);
            }
        }
    }

    fn border(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, c: [u8; 4]) {
        self.fill(x, y, w, t, c);
        self.fill(x, y + h - t, w, t, c);
        self.fill(x, y, t, h, c);
        self.fill(x + w - t, y, t, h, c);
    }

    fn circle(&mut self, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
        let x0 = (cx - r).floor() as i32;
        let x1 = (cx + r).ceil() as i32;
        let y0 = (cy - r).floor() as i32;
        let y1 = (cy + r).ceil() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                if dx * dx + dy * dy <= r * r {
                    self.pixel(x, y, c, 1.0);
                }
            }
        }
    }

    fn bilinear(img: &AssetImage, sx: f32, sy: f32) -> [u8; 4] {
        if img.width == 0 || img.height == 0 {
            return [0; 4];
        }
        let x = sx.clamp(0.0, img.width as f32 - 1.0);
        let y = sy.clamp(0.0, img.height as f32 - 1.0);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(img.width - 1);
        let y1 = (y0 + 1).min(img.height - 1);
        let tx = x - x0 as f32;
        let ty = y - y0 as f32;
        let at = |xx: usize, yy: usize| {
            let o = (yy * img.width + xx) * 4;
            [img.rgba[o] as f32, img.rgba[o + 1] as f32, img.rgba[o + 2] as f32, img.rgba[o + 3] as f32]
        };
        let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        let mut out = [0u8; 4];
        for k in 0..4 {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bot = c[k] + (d[k] - c[k]) * tx;
            out[k] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    fn stretch(&mut self, img: &AssetImage, x: f32, y: f32, w: f32, h: f32) {
        let (dw, dh) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
        let (x0, y0) = (x.round() as i32, y.round() as i32);
        for py in 0..dh {
            let sy = (py as f32 + 0.5) * img.height as f32 / dh as f32 - 0.5;
            for px in 0..dw {
                let sx = (px as f32 + 0.5) * img.width as f32 / dw as f32 - 0.5;
                let c = Self::bilinear(img, sx, sy);
                self.pixel(x0 + px, y0 + py, c, 1.0);
            }
        }
    }

    /// Draws a captured photo with its saved zoom: the old centered 4:3 crop (RaceCam 1.3x tighter) at 1x, zoomed
    /// in/out from the full render-area screenshot, or a legacy 4:3 screenshot's whole frame, cover-fitted into the
    /// target box.
    fn cover(&mut self, img: &AssetImage, x: f32, y: f32, w: f32, h: f32, camera: u8, zoom: f32) {
        let (dw, dh) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
        let (x0, y0) = (x.round() as i32, y.round() as i32);
        let target = dw as f32 / dh as f32;
        let crop = omc_rules::mudroom::photo_zoom_crop(img.width as f32, img.height.max(1) as f32, target, camera, zoom);
        let (ox, oy, sw, sh) = (crop[0], crop[1], crop[2], crop[3]);
        for py in 0..dh {
            let sy = oy + (py as f32 + 0.5) * sh / dh as f32 - 0.5;
            for px in 0..dw {
                let sx = ox + (px as f32 + 0.5) * sw / dw as f32 - 0.5;
                let c = Self::bilinear(img, sx, sy);
                self.pixel(x0 + px, y0 + py, c, 1.0);
            }
        }
    }

    fn measure(text: &str, px: f32) -> f32 {
        let font = poster_font().as_scaled(PxScale::from(px));
        let mut w = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev {
                w += font.kern(p, gid);
            }
            w += font.h_advance(gid);
            prev = Some(gid);
        }
        w
    }

    fn fit(px: &mut f32, min: f32, max_w: f32, text: &str) {
        while *px > min && Self::measure(text, *px) > max_w {
            *px -= 1.0;
        }
    }

    /// Draws centered (`align=1`), left (`0`) or right (`2`) text with top at `top`; returns width.
    fn text(&mut self, text: &str, x: f32, top: f32, px: f32, align: u8, color: [u8; 4]) -> f32 {
        let w = Self::measure(text, px);
        let left = match align {
            1 => x - w / 2.0,
            2 => x - w,
            _ => x,
        };
        let font = poster_font().as_scaled(PxScale::from(px));
        let baseline = top + font.ascent();
        let mut cursor = left;
        let mut prev = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev {
                cursor += font.kern(p, gid);
            }
            let glyph = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(cursor, baseline));
            if let Some(outlined) = poster_font().outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    self.pixel(bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32, color, cov);
                });
            }
            cursor += font.h_advance(gid);
            prev = Some(gid);
        }
        w
    }
}

fn accent(name: &str) -> [u8; 4] {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    const PALETTE: [[u8; 3]; 8] = [[205, 58, 48], [242, 183, 5], [98, 72, 190], [48, 150, 96], [214, 120, 36], [50, 132, 205], [196, 62, 138], [120, 120, 130]];
    let c = PALETTE[(h as usize) % PALETTE.len()];
    [c[0], c[1], c[2], 255]
}

fn fallback_picture(c: &mut Canvas, event: &MudroomEvent, x: f32, y: f32, w: f32, h: f32) {
    let cond = omc_rules::mudroom::clean_condition(&event.rules.condition);
    let (top, bottom, ground) = match cond.as_str() {
        "DUSK" => ([64, 42, 92, 255], [188, 120, 96, 255], [58, 84, 52, 255]),
        "CLOUDY" => ([96, 126, 150, 255], [176, 192, 200, 255], [64, 98, 52, 255]),
        "FOGGY" => ([130, 134, 138, 255], [190, 192, 194, 255], [72, 92, 62, 255]),
        "DENSE FOG" => ([140, 142, 144, 255], [198, 200, 201, 255], [76, 94, 66, 255]),
        "RAIN" => ([46, 54, 66, 255], [96, 108, 120, 255], [48, 76, 48, 255]),
        "SNOW" => ([130, 138, 150, 255], [210, 214, 220, 255], [96, 112, 96, 255]),
        "NIGHT" => ([18, 22, 34, 255], [48, 56, 76, 255], [36, 46, 34, 255]),
        "PITCH BLACK" => ([6, 7, 10, 255], [18, 20, 26, 255], [20, 24, 20, 255]),
        _ => ([72, 142, 208, 255], [180, 216, 234, 255], [72, 104, 54, 255]),
    };
    for row in 0..h as u32 {
        let t = (row as f32 / (h * 0.62)).min(1.0);
        let col = [
            (top[0] as f32 + (bottom[0] as f32 - top[0] as f32) * t).round() as u8,
            (top[1] as f32 + (bottom[1] as f32 - top[1] as f32) * t).round() as u8,
            (top[2] as f32 + (bottom[2] as f32 - top[2] as f32) * t).round() as u8,
            255,
        ];
        c.fill(x, y + row as f32, w, 1.0, col);
    }
    if matches!(cond.as_str(), "CLEAR" | "CLOUDY" | "DUSK") {
        c.circle(x + w * 0.72, y + h * 0.26, 22.0, [250, 232, 170, 255]);
    }
    c.fill(x, y + h * 0.62, w, h * 0.38, ground);
    c.fill(x, y + h * 0.80, w, h * 0.20, [118, 88, 56, 255]);
    let truck = [26, 26, 32, 255];
    let (tx, ty) = (x + w * 0.38, y + h * 0.34);
    c.fill(tx, ty, 92.0, 26.0, truck);
    c.fill(tx + 18.0, ty - 22.0, 40.0, 24.0, truck);
    c.fill(tx + 4.0, ty + 26.0, 24.0, 22.0, truck);
    c.fill(tx + 64.0, ty + 26.0, 24.0, 22.0, truck);
    c.fill(tx + 22.0, ty - 16.0, 14.0, 12.0, [244, 222, 150, 255]);
    c.fill(tx + 4.0, ty + 6.0, 84.0, 4.0, accent(&event.host_name));
}

fn draw_helmet(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, name: &str) {
    c.fill(x, y, w, h, [30, 28, 26, 255]);
    let col = accent(name);
    let (cx, cy) = (x + w / 2.0, y + h * 0.52);
    let r = (w.min(h) * 0.32).clamp(12.0, 70.0);
    c.circle(cx, cy, r, [40, 38, 36, 255]);
    c.circle(cx, cy, (r - 2.0).max(1.0), col);
    c.fill(cx - r * 0.82, cy - r * 0.18, r * 1.64, r * 0.40, [20, 24, 34, 255]);
    c.fill(cx - r * 0.64, cy - r * 0.30, r * 1.05, r * 0.14, [230, 238, 248, 255]);
    if let Some(ch) = name.chars().next() {
        let s = ch.to_uppercase().to_string();
        let px = (r * 0.85).max(10.0);
        c.text(&s, cx - px * 0.30, cy + r * 0.05, px, 0, [255, 250, 240, 255]);
    }
}

fn poster_canvas(event: &MudroomEvent) -> Canvas {
    let mut c = Canvas::new(W, H);
    if let Some(paper) = paper_image() {
        // The bundled sheet carries the paper and tape with transparent margins: keep them transparent so the tape
        // shape shows against the green wall on the server or any page embedding the PNG.
        c.stretch(paper, 0.0, 0.0, W as f32, H as f32);
    } else {
        c.fill(6.0, 6.0, W as f32 - 12.0, H as f32 - 12.0, PAPER_FALLBACK);
        c.border(6.0, 6.0, W as f32 - 12.0, H as f32 - 12.0, 2.0, [214, 198, 170, 255]);
    }
    // Hero picture.
    let (hx, hy, hw, hh) = (24.0f32, 44.0f32, 406.0f32, 204.0f32);
    if let Some(img) = event.photo_image.as_deref().and_then(data_image) {
        c.cover(&img, hx, hy, hw, hh, event.photo.cam, event.photo.zoom);
    } else {
        fallback_picture(&mut c, event, hx, hy, hw, hh);
    }
    c.border(hx, hy, hw, hh, 3.0, [24, 20, 18, 255]);
    if let Some(img) = badge("ghost") {
        c.stretch(img, 24.0, 44.0, 100.0, 90.0);
    }
    let full = event.racers.len() >= event.rules.slots as usize;
    if let Some(img) = badge(if full { "full" } else { "open" }) {
        c.stretch(img, 278.0, 42.0, 152.0, 44.0);
    }
    // Title, presenter, best time in red, track and settings.
    let title = event.title.trim().to_uppercase();
    let mut ts = 32.0f32;
    Canvas::fit(&mut ts, 16.0, 408.0, &title);
    c.text(&title, 228.0, 245.0, ts, 1, INK);
    let attempts_done = event.attempts_done();
    let best = event.best_ms();
    let host_split = event.host().filter(|r| r.best_ms > 0 && best > 0).map(|r| split_text(r.best_ms, best, attempts_done));
    if let Some(host_split) = host_split {
        let prefix = format!("Presented by {} (", event.host_name);
        let suffix = ").";
        let presenter = format!("{prefix}{host_split}{suffix}");
        let mut ps = 16.0f32;
        Canvas::fit(&mut ps, 11.0, 408.0, &presenter);
        let total = Canvas::measure(&prefix, ps) + Canvas::measure(&host_split, ps) + Canvas::measure(suffix, ps);
        let x = 228.0 - total / 2.0;
        let w1 = c.text(&prefix, x, 282.0, ps, 0, INK);
        let w2 = c.text(&host_split, x + w1, 282.0, ps, 0, DARK_RED);
        c.text(suffix, x + w1 + w2, 282.0, ps, 0, INK);
    } else {
        let presenter = format!("Presented by {}.", event.host_name);
        let mut ps = 16.0f32;
        Canvas::fit(&mut ps, 11.0, 408.0, &presenter);
        c.text(&presenter, 228.0, 282.0, ps, 1, INK);
    }
    c.fill(24.0, 302.0, 408.0, 1.0, RULE);
    c.text(if attempts_done { "BEST TIME" } else { "TIME TO BEAT" }, 26.0, 309.0, 15.0, 0, INK);
    let best_text = if best > 0 { fmt_time(best) } else { "—".into() };
    c.text(&best_text, 166.0, 306.0, 21.0, 0, DARK_RED);
    let track = event.rules.track.to_uppercase();
    let mut trs = 15.0f32;
    Canvas::fit(&mut trs, 10.0, 162.0, &track);
    c.text(&track, 432.0, 309.0, trs, 2, INK);
    let first = format!(
        "{} TRUCKS · {} {} · {}",
        event.rules.slots,
        event.rules.laps,
        if event.rules.laps == 1 { "LAP" } else { "LAPS" },
        if event.rules.attempts < 0 { "UNLIMITED ATTEMPTS".to_string() } else if event.rules.attempts == 1 { "1 ATTEMPT".into() } else { format!("{} ATTEMPTS", event.rules.attempts) }
    );
    let weather = omc_rules::weather::weather_name(omc_rules::mudroom::weather_index(&event.rules.condition) as i32).to_uppercase();
    let second = format!(
        "{} · {}",
        match event.rules.ghost.as_str() {
            "hard" => "HARD GHOST",
            "firm" => "FIRM GHOST",
            "elastic" => "ELASTIC GHOST",
            _ => "SOFT GHOST",
        },
        weather
    );
    let mut f1 = 15.0f32;
    Canvas::fit(&mut f1, 10.0, 408.0, &first);
    c.text(&first, 228.0, 328.0, f1, 1, INK);
    let mut f2 = 13.0f32;
    Canvas::fit(&mut f2, 10.0, 408.0, &second);
    c.text(&second, 228.0, 345.0, f2, 1, INK);
    c.fill(24.0, 364.0, 408.0, 1.0, RULE);
    let slots = event.rules.slots.clamp(2, 8);
    let cells = lineup_cells(slots);
    for (i, cell) in cells.iter().enumerate() {
        let tile = [cell[0] * 2.0, cell[1] * 2.0, cell[2] * 2.0, cell[3] * 2.0];
        let pic = lineup_picture(*cell);
        let image = [pic[0] * 2.0, pic[1] * 2.0, pic[2] * 2.0, pic[3] * 2.0];
        let fh = lineup_footer_h(cell[3]) * 2.0;
        let footer_y = tile[1] + image[3];
        let wide = cell[2] >= 80.0;
        let tall = cell[3] >= 80.0;
        if let Some(r) = event.racers.get(1 + i) {
            if let Some(img) = r.shot_image.as_deref().and_then(data_image) {
                let shot = r.shot.as_ref();
                c.cover(&img, image[0], image[1], image[2], image[3], shot.map_or(0, |s| s.cam), shot.map_or(1.0, |s| s.zoom));
            } else {
                draw_helmet(&mut c, image[0], image[1], image[2], image[3], &r.name);
            }
            c.fill(tile[0], footer_y, tile[2], fh, [246, 237, 216, 255]);
            c.fill(tile[0], footer_y, tile[2], 2.0, [188, 168, 136, 255]);
            let split = split_text(r.best_ms, best, attempts_done);
            let (name_y, split_y, name_px, split_px) = if tall { (footer_y + 2.0, footer_y + 18.0, 16.0, 14.0) } else { (footer_y + 1.0, footer_y + 15.0, 14.0, 12.0) };
            let mut ns = name_px;
            Canvas::fit(&mut ns, 8.0, tile[2] - 8.0, &r.name);
            let mut ss = split_px;
            Canvas::fit(&mut ss, 8.0, tile[2] - 8.0, &split);
            c.text(&r.name, tile[0] + tile[2] / 2.0, name_y, ns, 1, INK);
            c.text(&split, tile[0] + tile[2] / 2.0, split_y, ss, 1, DARK_RED);
        } else if !full {
            c.fill(tile[0], tile[1], tile[2], tile[3], [232, 219, 192, 255]);
            c.fill(image[0], image[1], image[2], image[3], [224, 208, 179, 255]);
            c.fill(tile[0], footer_y, tile[2], fh, [244, 234, 211, 255]);
            let (cx, cy) = (image[0] + image[2] / 2.0, image[1] + image[3] / 2.0);
            let rad = (image[2].min(image[3]) * 0.17).clamp(10.0, 32.0);
            c.circle(cx, cy, rad, [203, 185, 156, 255]);
            let arm = rad * 0.62;
            let th = (rad * 0.28).max(3.0);
            c.fill(cx - arm, cy - th / 2.0, arm * 2.0, th, [112, 94, 72, 255]);
            c.fill(cx - th / 2.0, cy - arm, th, arm * 2.0, [112, 94, 72, 255]);
            let mut lpx = if wide { 14.0 } else { 12.0 };
            Canvas::fit(&mut lpx, 8.0, tile[2] - 8.0, "OPEN SLOT");
            c.text("OPEN SLOT", tile[0] + tile[2] / 2.0, footer_y + if tall { 10.0 } else { 9.0 }, lpx, 1, MUTED);
            c.border(tile[0], tile[1], tile[2], tile[3], 2.5, [150, 132, 106, 255]);
        }
    }
    c
}

/// The event's poster as PNG bytes (`456 x 620`).
pub fn poster_png(event: &MudroomEvent) -> Option<Vec<u8>> {
    let canvas = poster_canvas(event);
    crate::photo::encode_png(W as usize, H as usize, &canvas.px).ok()
}

/// The event's poster as a PNG data URL, ready to upload to the Mudroom server.
pub fn poster_png_data_url(event: &MudroomEvent) -> Option<String> {
    poster_png(event).map(|png| crate::photo::data_url(&png))
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::mudroom::{fixtures, MudroomEvent};

    fn png_size(png: &[u8]) -> (u32, u32) {
        (u32::from_be_bytes([png[16], png[17], png[18], png[19]]), u32::from_be_bytes([png[20], png[21], png[22], png[23]]))
    }

    #[test]
    fn renders_a_full_size_poster_png() {
        let ev: MudroomEvent = fixtures("Sam", "sam").remove(0);
        let png = poster_png(&ev).expect("poster PNG");
        if let Ok(out) = std::env::var("OMC_POSTER_OUT") {
            let _ = std::fs::write(out, &png);
        }
        assert_eq!(&png[..8], &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(png_size(&png), (W, H));
        assert!(png.len() > 8_000);
        let img = omc_assets::image::decode_png_rgba(&png).expect("decoded poster");
        let alpha = |x: u32, y: u32| img.rgba[((y * W + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0, "the tape/paper margin is transparent, not a filled rectangle");
        assert_eq!(alpha(W - 1, H - 1), 0, "the opposite corner is transparent too");
        assert_eq!(alpha(228, 420), 255, "the paper itself stays opaque");
        let url = poster_png_data_url(&ev).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn fastest_time_and_splits_follow_the_best_time() {
        let ev = fixtures("Sam", "sam").remove(0);
        assert_eq!(ev.best_ms(), 99_950, "Priya's faster time is the poster's best");
        assert!(!ev.attempts_done(), "four racers of eight, attempts remain");
        assert_eq!(ev.split_text(99_950), "Fastest, for now");
        assert_eq!(ev.split_text(105_550), "+5.60");
        assert_eq!(ev.split_text(0), "DNF");
        let full = fixtures("Sam", "sam").remove(1);
        assert!(full.attempts_done(), "HEIGHTS HAVOC: everyone used their 2 attempts");
        assert_eq!(full.split_text(101_800), "Fastest");
        assert_eq!(full.split_text(108_200), "+6.40");
        let open_done = fixtures("Sam", "sam").into_iter().find(|e| e.id == "canyon").unwrap();
        assert!(open_done.attempts_done(), "every truck in CANYON RUN used both attempts even with open slots");
        assert_eq!(open_done.split_text(103_080), "Fastest");
    }
}
