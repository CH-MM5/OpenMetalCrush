//! Turning a frame of the race replay into a Mudroom poster photo (OMC only): the caller's frame is cropped to
//! the flyer's hero picture (203 x 112, stored at 2x: 406 x 224), resampled, and encoded as a PNG data URL.

use base64::Engine;

/// The flyer hero's photo size at 2x the 203 x 112 picture.
pub const PHOTO_W: usize = 406;
pub const PHOTO_H: usize = 224;
/// The hero picture's aspect (203 / 112).
pub const PHOTO_ASPECT: f32 = 203.0 / 112.0;

/// The photo picker's window inside a `w` x `h` screen (same proportions in stage points or frame pixels): the scene
/// is masked to this small centered window on the Mudroom wall, and the poster photo is exactly this crop.
pub fn window_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let vw = (w * 0.66).min(h * 0.70 * PHOTO_ASPECT).max(1.0);
    let vh = (vw / PHOTO_ASPECT).max(1.0);
    let x = (w - vw) / 2.0;
    let y = ((h - vh) * 0.32).max(0.0);
    (x, y, vw, vh)
}

/// The centered crop rectangle `(x, y, w, h)` of a frame that fills the poster hero's aspect: the photo window.
pub fn crop_rect(w: usize, h: usize) -> (usize, usize, usize, usize) {
    if w == 0 || h == 0 {
        return (0, 0, 0, 0);
    }
    let (x, y, vw, vh) = window_rect(w as f32, h as f32);
    let cw = (vw.round() as usize).clamp(1, w);
    let ch = (vh.round() as usize).clamp(1, h);
    let cx = (x.round() as usize).min(w - cw);
    let cy = (y.round() as usize).min(h - ch);
    (cx, cy, cw, ch)
}

/// Crops the frame to the hero aspect and resamples it to `PHOTO_W` x `PHOTO_H` RGBA (bilinear).
pub fn crop_and_resize(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return vec![0; PHOTO_W * PHOTO_H * 4];
    }
    let (cx, cy, cw, ch) = crop_rect(w, h);
    let mut out = vec![0u8; PHOTO_W * PHOTO_H * 4];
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
}

/// A frame's pixels as the poster photo data URL (None when the frame is empty or encoding fails).
pub fn photo_from_frame(w: usize, h: usize, rgba: &[u8]) -> Option<String> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let scaled = crop_and_resize(w, h, rgba);
    let png = encode_png(PHOTO_W, PHOTO_H, &scaled).ok()?;
    Some(data_url(&png))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_fits_the_hero_aspect_and_centres() {
        // The crop is the photo picker's small window: about two thirds of the width, centered, above middle.
        let (x, y, w, h) = crop_rect(1280, 720);
        assert_eq!((x, y, w, h), (218, 81, 845, 466));
        assert!((w as f32 / h as f32 - PHOTO_ASPECT).abs() < 0.01);
        assert!(x > 0 && x + w < 1280 && y > 0 && y + h < 720);
        let (x, y, w, h) = crop_rect(720, 1280);
        assert!(x > 0 && y > 0 && x + w < 720 && y + h < 1280);
        assert!((w as f32 / h as f32 - PHOTO_ASPECT).abs() < 0.01);
        assert_eq!(crop_rect(0, 0), (0, 0, 0, 0));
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
