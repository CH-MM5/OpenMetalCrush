//! Turning a frame of the race replay into a Mudroom poster photo (OMC only): the whole render area is scaled
//! aspect-preserved to the same detail as the old central 4:3 poster crop (e.g. `640 x 360` for a 16:9 view, `480 x
//! 360` for 4:3) and encoded as a PNG data URL. Poster views and the 456 x 620 poster PNG default-zoom that full
//! capture to the old centered 4:3 crop (and RaceCam's tighter crop), so zooming out reveals the whole render area
//! without stretching or black matting.

use base64::Engine;
use omc_rules::mudroom::MudroomPhotoChoice;
#[cfg(test)]
pub use omc_rules::mudroom::RACE_CAM_ZOOM;

/// The old 4:3 poster screenshot size (`480 x 360`), still the default central crop's detail in a full capture.
pub const PHOTO_W: usize = 480;
pub const PHOTO_H: usize = 360;
pub const PHOTO_ASPECT: f32 = 4.0 / 3.0;

/// The warm manila paper the posters use (matches the server's `PAPER`).
pub const PAPER_RGB: [u8; 3] = [239, 227, 200];

/// What the auto screenshot capture needs from the poster being edited: its camera and whether the presenter's
/// camera is locked (a competitor's run uses the presenter's chosen angle).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhotoCapture {
    pub cam: u8,
    pub locked: bool,
    /// The race's green-light time and the player's finish time on the session clock. When known, the screenshot
    /// moments stay between them (not in the countdown or after the finish).
    pub start_session: Option<f64>,
    pub finish_session: Option<f64>,
}

/// `count` screenshot moments (seconds on the playback timeline) for a film of `duration` seconds whose first frame
/// is at `replay_start` on the session clock. With the race window known, they spread from green to finish;
/// otherwise they keep the film's fractions.
pub fn capture_times(duration: f64, replay_start: f64, start_session: Option<f64>, finish_session: Option<f64>, count: usize) -> Vec<f64> {
    let count = count.max(1);
    let duration = duration.max(0.0);
    let lo = start_session.map_or(0.0, |s| (s - replay_start).clamp(0.0, duration));
    let hi = finish_session.map_or(duration, |s| (s - replay_start).clamp(lo, duration));
    let fractions: Vec<f64> = if count == 4 {
        vec![0.42, 0.58, 0.72, 0.86]
    } else if count == 1 {
        vec![0.62]
    } else {
        (0..count).map(|i| 0.22 + 0.72 * i as f64 / (count - 1) as f64).collect()
    };
    fractions.into_iter().map(|f| if hi > lo { lo + (hi - lo) * f } else { lo }).collect()
}

/// The centered 4:3 crop rectangle of a `w` x `h` camera view: the whole view's height (or width, when narrower than
/// 4:3) is kept and scaled into the 4:3 poster screenshot, never stretched.
pub fn crop_4x3_rect(w: usize, h: usize) -> (usize, usize, usize, usize) {
    if w == 0 || h == 0 {
        return (0, 0, 0, 0);
    }
    let (fw, fh) = (w as f32, h as f32);
    let (cw, ch) = if fw / fh > PHOTO_ASPECT {
        ((fh * PHOTO_ASPECT).round(), fh)
    } else {
        (fw, (fw / PHOTO_ASPECT).round())
    };
    let cw = (cw as usize).clamp(1, w);
    let ch = (ch as usize).clamp(1, h);
    ((w - cw) / 2, (h - ch) / 2, cw, ch)
}

/// The centered 4:3 crop of a frame zoomed by `zoom` (> 1 crops tighter around the frame's centre).
#[cfg(test)]
pub fn crop_4x3_zoom_rect(w: usize, h: usize, zoom: f32) -> (usize, usize, usize, usize) {
    let (_, _, cw, ch) = crop_4x3_rect(w, h);
    if cw == 0 || ch == 0 {
        return (0, 0, 0, 0);
    }
    let zoom = zoom.clamp(1.0, 4.0);
    let nw = ((cw as f32 / zoom).round() as usize).clamp(1, cw);
    let nh = ((nw as f32 / PHOTO_ASPECT).round() as usize).clamp(1, ch);
    let nw = ((nh as f32 * PHOTO_ASPECT).round() as usize).clamp(1, cw);
    ((w - nw) / 2, (h - nh) / 2, nw, nh)
}

/// The PNG size of a full render-area capture of `w` x `h`: the whole frame at the detail the old central 4:3
/// crop had (`480 x 360` for 4:3, `640 x 360` for 16:9), never stretching.
pub fn full_photo_size(w: usize, h: usize) -> (usize, usize) {
    if w == 0 || h == 0 {
        return (0, 0);
    }
    let (_, _, cw, ch) = crop_4x3_rect(w, h);
    if cw == 0 || ch == 0 {
        return (0, 0);
    }
    let scale = (PHOTO_W as f32 / cw as f32).min(PHOTO_H as f32 / ch as f32);
    (((w as f32 * scale).round() as usize).max(1), ((h as f32 * scale).round() as usize).max(1))
}

/// Crops the frame to 4:3 and resamples it to `PHOTO_W` x `PHOTO_H` RGBA (bilinear).
#[cfg(test)]
pub fn crop_and_resize(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let rect = crop_4x3_rect(w, h);
    crop_and_resize_rect(w, h, rgba, rect)
}

/// Crops `rgba` to `(cx, cy, cw, ch)` and resamples it to `PHOTO_W` x `PHOTO_H` RGBA (bilinear).
#[cfg(test)]
pub fn crop_and_resize_rect(w: usize, h: usize, rgba: &[u8], rect: (usize, usize, usize, usize)) -> Vec<u8> {
    resize_rect(w, h, rgba, rect, (PHOTO_W, PHOTO_H))
}

/// Resamples the source rectangle `(cx, cy, cw, ch)` of `rgba` to `(ow, oh)` RGBA with bilinear filtering.
pub fn resize_rect(
    w: usize, h: usize, rgba: &[u8], (cx, cy, cw, ch): (usize, usize, usize, usize), (ow, oh): (usize, usize),
) -> Vec<u8> {
    if ow == 0 || oh == 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; ow * oh * 4];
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
    for oy in 0..oh {
        for ox in 0..ow {
            // Center of the destination pixel in source crop coordinates.
            let sx = cx as f32 + ((ox as f32 + 0.5) * cw as f32 / ow as f32) - 0.5;
            let sy = cy as f32 + ((oy as f32 + 0.5) * ch as f32 / oh as f32) - 0.5;
            let x0 = sx.floor().max(0.0) as usize;
            let y0 = sy.floor().max(0.0) as usize;
            let tx = (sx - x0 as f32).clamp(0.0, 1.0);
            let ty = (sy - y0 as f32).clamp(0.0, 1.0);
            let x1 = (x0 + 1).min(cx + cw - 1).min(w - 1);
            let y1 = (y0 + 1).min(cy + ch - 1).min(h - 1);
            let o = (oy * ow + ox) * 4;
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

/// What the automatic post-race screenshot capture hands back: the default chosen photo, every captured full
/// render-area screenshot candidate (for the big poster's photo editor), the race replay as text for soft ghosts and
/// the truck file the replay was recorded with.
#[derive(Clone, Debug, Default)]
pub struct PhotoResult {
    pub data_url: Option<String>,
    pub choices: Vec<MudroomPhotoChoice>,
    pub replay_text: String,
    pub truck: String,
    /// The Mudroom camera index of the default chosen frame (0 RIGHT, 1 BIG FRONT, 2 RACE CAM).
    pub cam: u8,
}

/// A frame's whole render area scaled into a poster screenshot data URL (None when the frame is empty or encoding
/// fails). The entire frame is kept at the old central 4:3 crop's detail; poster views and the poster PNG apply the
/// old 4:3 (and RaceCam) crop as their default zoom from the camera metadata, so zooming out reveals the rest.
pub fn photo_from_frame_for_cam(w: usize, h: usize, rgba: &[u8], _cam: u8) -> Option<String> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let (ow, oh) = full_photo_size(w, h);
    if ow == 0 || oh == 0 {
        return None;
    }
    let scaled = resize_rect(w, h, rgba, (0, 0, w, h), (ow, oh));
    let png = encode_png(ow, oh, &scaled).ok()?;
    Some(data_url(&png))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_are_4_by_3_and_preserve_the_whole_view() {
        assert_eq!((PHOTO_W, PHOTO_H), (480, 360));
        assert!((PHOTO_W as f32 / PHOTO_H as f32 - PHOTO_ASPECT).abs() < 1e-6);
        assert_eq!(full_photo_size(960, 540), (640, 360), "a 16:9 render keeps its whole width at the old 4:3 detail");
        assert_eq!(full_photo_size(640, 480), (480, 360), "a 4:3 render is 480 x 360");
        assert_eq!(full_photo_size(1280, 720), (640, 360));
        assert_eq!(full_photo_size(0, 0), (0, 0));
        // A 16:9 camera view keeps its full height and is scaled to 4:3 (no squashing, truck fully in frame).
        let (x, y, w, h) = crop_4x3_rect(960, 540);
        assert_eq!((x, y, w, h), (120, 0, 720, 540));
        assert!((w as f32 / h as f32 - PHOTO_ASPECT).abs() < 0.01);
        // A 4:3 view is the whole frame; a tall view keeps its full width.
        assert_eq!(crop_4x3_rect(640, 480), (0, 0, 640, 480));
        let (x, y, w, h) = crop_4x3_rect(480, 800);
        assert_eq!((x, y, w, h), (0, 220, 480, 360));
        assert_eq!(crop_4x3_rect(0, 0), (0, 0, 0, 0));
    }

    #[test]
    fn screenshot_moments_stay_between_start_and_finish() {
        // Film starts at session 0.5 s; green at 3.0 s; player finishes 20 s later (session 23.0).
        let times = capture_times(90.0, 0.5, Some(3.0), Some(23.0), 4);
        assert_eq!(times.len(), 4);
        assert_eq!(times[0], 2.5 + 0.42 * 20.0);
        assert_eq!(times[3], 2.5 + 0.86 * 20.0);
        assert!(times.iter().all(|&t| t >= 2.5 && t <= 22.5 && t < 90.0), "{times:?}");
        assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
        // A locked competitor gets 12 moments of the one presenter camera, all inside the race window too.
        let twelve = capture_times(90.0, 0.5, Some(3.0), Some(23.0), 12);
        assert_eq!(twelve.len(), 12);
        assert!(twelve.iter().all(|&t| t >= 2.5 && t <= 22.5), "{twelve:?}");
        assert!(twelve.windows(2).all(|w| w[0] < w[1]), "{twelve:?}");
        // Unknown race window keeps the film fractions (dev --replay capture).
        let raw = capture_times(90.0, 0.5, None, None, 4);
        assert_eq!(raw[0], 90.0 * 0.42);
        assert_eq!(raw[3], 90.0 * 0.86);
        // A missing finish still starts at green.
        let open = capture_times(90.0, 0.0, Some(3.0), None, 4);
        assert!(open.iter().all(|&t| t >= 3.0 && t <= 90.0), "{open:?}");
    }

    #[test]
    fn race_cam_screenshots_crop_tighter_around_the_centered_truck() {
        let (w, h) = (960, 540);
        let full = crop_4x3_rect(w, h);
        let tight = crop_4x3_zoom_rect(w, h, RACE_CAM_ZOOM);
        assert_eq!(full, (120, 0, 720, 540));
        assert!(tight.2 < full.2 && tight.3 < full.3, "RaceCam crops tighter than the whole 4:3 view: {tight:?}");
        assert!((tight.2 as f32 / tight.3 as f32 - PHOTO_ASPECT).abs() < 0.01, "still 4:3: {tight:?}");
        assert!((tight.0 + tight.2 / 2).abs_diff(w / 2) <= 1 && (tight.1 + tight.3 / 2).abs_diff(h / 2) <= 1, "centered: {tight:?}");
        // 1.3x tighter makes the centered truck fill about 30% more of the picture.
        assert!(tight.2 as f32 <= full.2 as f32 / 1.25 && tight.2 as f32 >= full.2 as f32 / 1.35);
        assert_eq!(crop_4x3_zoom_rect(0, 0, 1.3), (0, 0, 0, 0));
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
    fn a_frame_becomes_a_480_by_360_png_data_url() {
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
        let url = photo_from_frame_for_cam(w, h, &rgba, 0).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(photo_from_frame_for_cam(0, 0, &[], 0).is_none());
        // A centered truck on a wide view stays in the captured frame.
        let (w, h) = (128, 72);
        let mut rgba = vec![40u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                rgba[o + 3] = 255;
                if (40..88).contains(&x) && (10..62).contains(&y) {
                    rgba[o] = 220;
                    rgba[o + 1] = 160;
                    rgba[o + 2] = 30;
                }
            }
        }
        let url = photo_from_frame_for_cam(w, h, &rgba, 0).unwrap();
        let png = base64::engine::general_purpose::STANDARD.decode(url.strip_prefix("data:image/png;base64,").unwrap()).unwrap();
        assert_eq!(&png[..8], &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        let (ow, oh) = full_photo_size(w, h);
        assert_eq!((ow, oh), (640, 360), "the wide capture keeps the whole render area");
        assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), ow as u32);
        assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), oh as u32);
    }
}
