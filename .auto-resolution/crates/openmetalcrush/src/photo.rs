//! Turning a frame of the race replay into a Mudroom poster photo (OMC only): the whole camera view is scaled into
//! a 4:3 picture (`480 x 360`), centered and aspect-preserved, and encoded as a PNG data URL. Every poster view and
//! the 456 x 620 poster PNG draw it aspect-preserved (cover), so it is never stretched or squashed.

use base64::Engine;
use omc_rules::mudroom::MudroomPhotoChoice;

/// Every poster screenshot is 4:3 (`480 x 360`), whatever the window's shape.
pub const PHOTO_W: usize = 480;
pub const PHOTO_H: usize = 360;
pub const PHOTO_ASPECT: f32 = 4.0 / 3.0;
/// RaceCam stands back down the straight, so its poster screenshot crops in around the centered truck to make it
/// fill the picture like the chase-camera shots.
pub const RACE_CAM_ZOOM: f32 = 1.3;
/// The Mudroom camera index of RaceCam (`PHOTO_CAMERAS`).
pub const RACE_CAM_INDEX: u8 = 2;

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

/// Crops the frame to 4:3 and resamples it to `PHOTO_W` x `PHOTO_H` RGBA (bilinear).
#[cfg(test)]
pub fn crop_and_resize(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let rect = crop_4x3_rect(w, h);
    crop_and_resize_rect(w, h, rgba, rect)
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

/// What the automatic post-race screenshot capture hands back: the default chosen photo, every captured 4:3
/// screenshot candidate (for the big poster's photo editor), the race replay as text for soft ghosts and the truck
/// file the replay was recorded with.
#[derive(Clone, Debug, Default)]
pub struct PhotoResult {
    pub data_url: Option<String>,
    pub choices: Vec<MudroomPhotoChoice>,
    pub replay_text: String,
    pub truck: String,
    /// The Mudroom camera index of the default chosen frame (0 RIGHT, 1 BIG FRONT, 2 RACE CAM).
    pub cam: u8,
}

/// A frame's pixels scaled into a 4:3 poster screenshot data URL for Mudroom poster camera `cam` (None when the
/// frame is empty or encoding fails): RaceCam crops tighter around its centered truck; the chase cameras keep the
/// whole 4:3 view.
pub fn photo_from_frame_for_cam(w: usize, h: usize, rgba: &[u8], cam: u8) -> Option<String> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let rect = if cam.min(RACE_CAM_INDEX) == RACE_CAM_INDEX {
        crop_4x3_zoom_rect(w, h, RACE_CAM_ZOOM)
    } else {
        crop_4x3_rect(w, h)
    };
    let scaled = crop_and_resize_rect(w, h, rgba, rect);
    let png = encode_png(PHOTO_W, PHOTO_H, &scaled).ok()?;
    Some(data_url(&png))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshots_are_4_by_3_and_preserve_the_whole_view() {
        assert_eq!((PHOTO_W, PHOTO_H), (480, 360));
        assert!((PHOTO_W as f32 / PHOTO_H as f32 - PHOTO_ASPECT).abs() < 1e-6);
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
        assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), PHOTO_W as u32);
        assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), PHOTO_H as u32);
    }
}
