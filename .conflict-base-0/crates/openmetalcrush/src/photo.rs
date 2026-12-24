//! Turning a frame of the race replay into a Mudroom poster photo (OMC only): the caller's frame is cropped to
//! the flyer's hero picture (203 x 112, stored at 2x: 406 x 224), resampled, and encoded as a PNG data URL.

use base64::Engine;

/// The flyer hero's photo size at 2x the 203 x 112 picture.
pub const PHOTO_W: usize = 406;
pub const PHOTO_H: usize = 224;
/// The hero picture's aspect (203 / 112).
#[cfg(test)]
pub const PHOTO_ASPECT: f32 = 203.0 / 112.0;

/// The flyer's sheet size in stage pixels (its layout coordinates).
pub const SHEET_W: f32 = 228.0;
pub const SHEET_H: f32 = 310.0;
/// The warm manila paper the posters use (matches the server's `PAPER`).
pub const PAPER_RGB: [u8; 3] = [239, 227, 200];

/// The photo picker's poster sheet on a `w` x `h` screen: `(x, y, scale)` for the 228 x 310 sheet. It sits on the
/// wall above the controls' bar, with the hero picture at the poster's own photo slot.
pub fn sheet_rect(w: f32, h: f32) -> (f32, f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0, 0.1);
    }
    // A narrow (small-point) window wraps the controls onto two rows: leave room for both and a smaller sheet.
    let narrow = w < 560.0;
    let bar = if narrow { (h * 0.24).clamp(40.0, 72.0) } else { (h * 0.11).clamp(34.0, 56.0) };
    let frac = if narrow { 0.66 } else { 0.82 };
    let ps = ((h * frac) / SHEET_H).min((w * 0.52) / SHEET_W).max(0.1);
    let sw = SHEET_W * ps;
    let sh = SHEET_H * ps;
    let x = (w - sw) / 2.0;
    let y = ((h - bar - sh) * 0.5).max(4.0);
    (x, y, ps)
}

/// The poster's hero picture slot for the photo picker: `(x, y, w, h)` on a `w` x `h` screen (203 x 112 at 1x).
pub fn hero_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (sx, sy, ps) = sheet_rect(w, h);
    (sx + 12.0 * ps, sy + 16.0 * ps, 203.0 * ps, 112.0 * ps)
}

/// The photo area of racetrack index `index` (`racers[1..]`) on the poster: `(x, y, w, h)` on a `w` x `h` screen.
pub fn racer_slot_rect(w: f32, h: f32, slots: u8, index: usize) -> Option<(f32, f32, f32, f32)> {
    if index == 0 {
        return Some(hero_rect(w, h));
    }
    let slots = slots.clamp(2, 8) as usize;
    let mid = (slots - 1).min(3);
    let i = index - 1;
    let (sx, sy, ps) = sheet_rect(w, h);
    let lx = |v: f32| sx + v * ps;
    let ly = |v: f32| sy + v * ps;
    if i < mid {
        let cell_w = (204.0 - 8.0) / 3.0;
        let x = 16.0 + i as f32 * (cell_w + 4.0);
        Some((lx(x), ly(206.0), cell_w * ps, 44.0 * ps))
    } else {
        let j = i - mid;
        if j >= slots - 1 - mid {
            return None;
        }
        let scw = (204.0 - 12.0) / 4.0;
        let x = 16.0 + j as f32 * (scw + 4.0);
        Some((lx(x), ly(286.0), 18.0 * ps, 18.0 * ps))
    }
}

/// The photo picker's window inside a `w` x `h` screen for the chosen live slot (`None`: the poster hero): the scene
/// shows through this slot on the actual poster and the saved photo is this crop.
pub fn picker_rect(w: f32, h: f32, slots: u8, live_slot: Option<usize>) -> (f32, f32, f32, f32) {
    match live_slot {
        Some(index) => racer_slot_rect(w, h, slots, index).unwrap_or_else(|| hero_rect(w, h)),
        None => hero_rect(w, h),
    }
}

/// The centered crop rectangle `(x, y, w, h)` of a frame that fills the poster hero's aspect: the photo window.
#[cfg(test)]
pub fn crop_rect(w: usize, h: usize) -> (usize, usize, usize, usize) {
    crop_rect_for(w, h, 2, None)
}

/// The crop rectangle `(x, y, w, h)` for the live slot (`None`: hero; `Some(index)`: a lineup photo area).
pub fn crop_rect_for(w: usize, h: usize, slots: u8, live_slot: Option<usize>) -> (usize, usize, usize, usize) {
    if w == 0 || h == 0 {
        return (0, 0, 0, 0);
    }
    let (x, y, vw, vh) = picker_rect(w as f32, h as f32, slots, live_slot);
    let cw = (vw.round() as usize).clamp(1, w);
    let ch = (vh.round() as usize).clamp(1, h);
    let cx = (x.round() as usize).min(w - cw);
    let cy = (y.round() as usize).min(h - ch);
    (cx, cy, cw, ch)
}

/// Crops the frame to the hero aspect and resamples it to `PHOTO_W` x `PHOTO_H` RGBA (bilinear).
#[cfg(test)]
pub fn crop_and_resize(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let (cx, cy, cw, ch) = crop_rect(w, h);
    crop_and_resize_rect(w, h, rgba, (cx, cy, cw, ch))
}

/// Crops `rgba` to `(cx, cy, cw, ch)` and resamples it to `PHOTO_W` x `PHOTO_H` RGBA (bilinear).
pub fn crop_and_resize_rect(w: usize, h: usize, rgba: &[u8], (cx, cy, cw, ch): (usize, usize, usize, usize)) -> Vec<u8> {
    let mut out = vec![0u8; PHOTO_W * PHOTO_H * 4];
    if w == 0 || h == 0 || cw == 0 || ch == 0 || rgba.len() < w * h * 4 {
        return out;
    }
    let cx = cx.min(w - 1);
    let cy = cy.min(h - 1);
    let cw = cw.min(w - cx);
    let ch = ch.min(h - cy);
    let sample = |x: usize, y: usize, c: usize| -> f32 {
        let x = x.min(w - 1);
        let y = y.min(h - 1);
        rgba[(y * w + x) * 4 + c] as f32
    };
    for oy in 0..PHOTO_H {
        for ox in 0..PHOTO_W {
            // Center of the destination pixel in source crop coordinates.
            let sx = cx as f32 + ((ox as f32 + 0.5) * cw as f32 / PHOTO_W as f32) - 0.5;
            let sy = cy as f32 + ((oy as f32 + 0.5) * ch as f32 / PHOTO_H as f32) - 0.5;
            let x0 = sx.floor().max(0.0) as usize;
            let y0 = sy.floor().max(0.0) as usize;
            let tx = (sx - x0 as f32).clamp(0.0, 1.0);
            let ty = (sy - y0 as f32).clamp(0.0, 1.0);
            let x1 = (x0 + 1).min(cx + cw - 1).min(w - 1);
            let y1 = (y0 + 1).min(cy + ch - 1).min(h - 1);
            let o = (oy * PHOTO_W + ox) * 4;
            for c in 0..3 {
                let a = sample(x0, y0, c);
                let b = sample(x1, y0, c);
                let d = sample(x0, y1, c);
                let e = sample(x1, y1, c);
                let top = a + (b - a) * tx;
                let bot = d + (e - d) * tx;
                out[o + c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
            }
            out[o + 3] = 255;
        }
    }
    out
}

/// Recolors the blank white paper of the bundled `PSTRBTN` sheet to the warm manila poster paper (tape and shading kept).
pub fn tint_paper_image(img: &mut omc_assets::image::Image) {
    for px in img.rgba.chunks_exact_mut(4) {
        if px[3] > 0 && px[0] >= 225 && px[1] >= 220 && px[2] >= 205 {
            for c in 0..3 {
                px[c] = ((px[c] as u16 * PAPER_RGB[c] as u16) / 255) as u8;
            }
        }
    }
}

/// Encodes RGBA rows top first as a PNG.
pub fn encode_png(width: usize, height: usize, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, width as u32, height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(buf)
}

/// A `data:image/png;base64,...` URL from PNG bytes.
pub fn data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

/// What the post-race photo replay hands back: the chosen photo (None when skipped), the race replay as text for
/// soft ghosts, and the truck file the replay was recorded with.
#[derive(Clone, Debug, Default)]
pub struct PhotoResult {
    pub data_url: Option<String>,
    pub replay_text: String,
    pub truck: String,
    /// The Mudroom camera index of the chosen frame (0 RIGHT, 1 COCKPIT, 2 RACE CAM).
    pub cam: u8,
}

/// A frame's pixels as the poster photo data URL (None when the frame is empty or encoding fails).
#[cfg(test)]
pub fn photo_from_frame(w: usize, h: usize, rgba: &[u8]) -> Option<String> {
    photo_from_frame_at(w, h, rgba, 2, None)
}

/// A frame's pixels cropped at the actual poster slot (`live_slot`: `None` hero, `Some(index)` lineup slot).
pub fn photo_from_frame_at(w: usize, h: usize, rgba: &[u8], slots: u8, live_slot: Option<usize>) -> Option<String> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let rect = crop_rect_for(w, h, slots, live_slot);
    let scaled = crop_and_resize_rect(w, h, rgba, rect);
    let png = encode_png(PHOTO_W, PHOTO_H, &scaled).ok()?;
    Some(data_url(&png))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_fits_the_hero_aspect_and_centres() {
        // The crop is the actual poster hero slot on the Mudroom wall (on the sheet the picker shows).
        let (x, y, w, h) = crop_rect(1280, 720);
        assert_eq!((x, y, w, h), (446, 67, 387, 213));
        assert!((w as f32 / h as f32 - PHOTO_ASPECT).abs() < 0.01);
        assert!(x > 0 && x + w < 1280 && y > 0 && y + h < 720);
        let (x, y, w, h) = crop_rect(720, 1280);
        assert!(x > 0 && y > 0 && x + w < 720 && y + h < 1280);
        assert!((w as f32 / h as f32 - PHOTO_ASPECT).abs() < 0.01);
        assert_eq!(crop_rect(0, 0), (0, 0, 0, 0));
        // A lineup slot is inside the poster sheet, to the right/below the hero.
        let (hx, hy, hw, hh) = hero_rect(1280.0, 720.0);
        let (_, sy0, ps) = sheet_rect(1280.0, 720.0);
        let (sx, sy, sw, sh) = racer_slot_rect(1280.0, 720.0, 8, 1).unwrap();
        assert!(sx >= hx && sy > hy + hh && sx + sw <= hx + hw + 1.0 && sy + sh < sy0 + 310.0 * ps);
        let (_, _, ssw, ssh) = racer_slot_rect(1280.0, 720.0, 8, 4).unwrap();
        assert!(ssw < 40.0 && ssh < 40.0, "small lineup slot stays compact");
        assert!(racer_slot_rect(1280.0, 720.0, 4, 4).is_none());
    }

    #[test]
    fn paper_tint_makes_the_sheet_warm_manila_and_keeps_tape() {
        let mut img = omc_assets::image::Image {
            width: 2,
            height: 1,
            rgba: vec![253, 253, 253, 255, 236, 200, 88, 255],
        };
        tint_paper_image(&mut img);
        let paper = &img.rgba[0..4];
        assert!(paper[0] < 253 && paper[2] < paper[0] && paper[0] == ((PAPER_RGB[0] as u16 * 253) / 255) as u8);
        assert_eq!(&img.rgba[4..8], &[236, 200, 88, 255], "tape color is kept");
    }

    #[test]
    fn a_frame_becomes_a_406_by_224_png_data_url() {
        let (w, h) = (64, 48);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                rgba[o] = (x * 4) as u8;
                rgba[o + 1] = (y * 5) as u8;
                rgba[o + 2] = 128;
                rgba[o + 3] = 255;
            }
        }
        let out = crop_and_resize(w, h, &rgba);
        assert_eq!(out.len(), PHOTO_W * PHOTO_H * 4);
        assert_eq!(out[3], 255);
        let png = encode_png(PHOTO_W, PHOTO_H, &out).unwrap();
        assert_eq!(&png[..8], &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), PHOTO_W as u32);
        assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), PHOTO_H as u32);
        let url = photo_from_frame(w, h, &rgba).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(photo_from_frame(0, 0, &[]).is_none());
    }
}
