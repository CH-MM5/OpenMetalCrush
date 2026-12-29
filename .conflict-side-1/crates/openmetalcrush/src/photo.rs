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

/// The playback timeline window of a race: from green light to the player's finish when both are known, otherwise
/// the film's fractions. Both ends are clamped to the film.
pub fn capture_window(duration: f64, replay_start: f64, start_session: Option<f64>, finish_session: Option<f64>) -> (f64, f64) {
    let duration = duration.max(0.0);
    let lo = start_session.map_or(0.0, |s| (s - replay_start).clamp(0.0, duration));
    let hi = finish_session.map_or(duration, |s| (s - replay_start).clamp(lo, duration));
    (lo, hi)
}

/// `count` screenshot moments (seconds on the playback timeline) for a film of `duration` seconds whose first frame
/// is at `replay_start` on the session clock. With the race window known, they spread from green to finish;
/// otherwise they keep the film's fractions.
pub fn capture_times(duration: f64, replay_start: f64, start_session: Option<f64>, finish_session: Option<f64>, count: usize) -> Vec<f64> {
    let count = count.max(1);
    let (lo, hi) = capture_window(duration, replay_start, start_session, finish_session);
    let fractions: Vec<f64> = if count == 4 {
        vec![0.42, 0.58, 0.72, 0.86]
    } else if count == 1 {
        vec![0.62]
    } else {
        (0..count).map(|i| 0.22 + 0.72 * i as f64 / (count - 1) as f64).collect()
    };
    fractions.into_iter().map(|f| if hi > lo { lo + (hi - lo) * f } else { lo }).collect()
}

/// One sampled moment of a race replay for the action-aware photo chooser.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhotoSample {
    /// Playback seconds.
    pub t: f64,
    /// Speed over ground, ft/s.
    pub speed: f64,
    /// Absolute steering input.
    pub steer: f64,
    /// Absolute yaw rate, radians per second.
    pub yaw_rate: f64,
    /// Height above the truck's usual ground ride height, ft (positive while airborne).
    pub clearance: f64,
    /// Positive impact severity: deceleration plus a damage-code jump.
    pub impact: f64,
}

/// The action a poster photo moment should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoAction {
    Straight,
    Turn,
    Hit,
    Jump,
}

/// How high above the truck's usual ride height counts as a jump, ft.
pub const JUMP_CLEARANCE_FT: f64 = 2.0;
/// Deceleration / damage jump that counts as a hit.
pub const HIT_IMPACT: f64 = 14.0;
/// Yaw rate (rad/s) or steering input that counts as a turn.
pub const TURN_YAW: f64 = 0.28;
pub const TURN_STEER: f64 = 0.25;
/// A straight is a fast moment with little turning.
pub const STRAIGHT_YAW: f64 = 0.12;
pub const STRAIGHT_STEER: f64 = 0.20;

fn action_score(s: &PhotoSample, action: PhotoAction) -> Option<f64> {
    let air = s.clearance >= JUMP_CLEARANCE_FT;
    match action {
        PhotoAction::Jump => air.then_some(s.clearance),
        PhotoAction::Hit => (s.impact >= HIT_IMPACT).then_some(s.impact),
        PhotoAction::Turn => {
            (!air && s.speed >= 8.0 && (s.yaw_rate >= TURN_YAW || s.steer >= TURN_STEER)).then(|| {
                s.yaw_rate * 24.0 + s.steer * 10.0 + (s.speed / 40.0).min(1.0)
            })
        }
        PhotoAction::Straight => {
            (!air && s.speed >= 15.0 && s.yaw_rate <= STRAIGHT_YAW && s.steer <= STRAIGHT_STEER).then(|| {
                s.speed - s.yaw_rate * 90.0 - s.steer * 24.0
            })
        }
    }
}

/// Picks `count` replay moments that mix straights, turns, hits and jumps: the categories are requested in that
/// order, best-scoring first, keeping a minimum gap between picks, then returned in chronological order. A category
/// the race never shows falls back to the best remaining moment, then to evenly spaced times.
#[cfg(test)]
pub fn select_action_moments(samples: &[PhotoSample], lo: f64, hi: f64, count: usize) -> Vec<f64> {
    select_moments(samples, &[], &[], lo, hi, count)
}

/// The smallest damage score that counts as bad damage worth guaranteeing a photo of.
pub const BAD_DAMAGE_SCORE: u32 = 4;

/// The wheel-loss event in `[lo, hi]` with the most wheels missing (the first one at that peak).
pub fn peak_wheel_loss(wheel_losses: &[(f64, u8)], lo: f64, hi: f64) -> Option<f64> {
    wheel_losses
        .iter()
        .filter(|&&(t, lost)| lost > 0 && t >= lo - 1e-9 && t <= hi + 1e-9)
        .fold(None, |best: Option<(f64, u8)>, &(t, lost)| match best {
            Some((_, peak)) if peak >= lost => best,
            _ => Some((t.clamp(lo, hi), lost)),
        })
        .map(|(t, _)| t)
}

/// The worst bad-damage event in `[lo, hi]` (parts off/hanging, axles gone, heavy body damage), first at that peak.
pub fn peak_damage(damage_peaks: &[(f64, u32)], lo: f64, hi: f64) -> Option<f64> {
    damage_peaks
        .iter()
        .filter(|&&(t, score)| score >= BAD_DAMAGE_SCORE && t >= lo - 1e-9 && t <= hi + 1e-9)
        .fold(None, |best: Option<(f64, u32)>, &(t, score)| match best {
            Some((_, peak)) if peak >= score => best,
            _ => Some((t.clamp(lo, hi), score)),
        })
        .map(|(t, _)| t)
}

/// Like `select_action_moments`, plus an extra moment at the worst wheel loss and at the worst bad damage when
/// either happened during the race, so the chooser always offers a photo of the truck's worst state.
pub fn select_moments(
    samples: &[PhotoSample], wheel_losses: &[(f64, u8)], damage_peaks: &[(f64, u32)], lo: f64, hi: f64, count: usize,
) -> Vec<f64> {
    let count = count.max(1);
    let (lo, hi) = if hi >= lo { (lo, hi) } else { (hi, lo) };
    let span = (hi - lo).max(0.0);
    let wheel_peak = peak_wheel_loss(wheel_losses, lo, hi);
    let damage_peak = peak_damage(damage_peaks, lo, hi).filter(|&dt| wheel_peak.is_none_or(|wt| (dt - wt).abs() >= 0.25));
    let peaks: Vec<f64> = [wheel_peak, damage_peak].into_iter().flatten().collect();
    let total = count + peaks.len();
    let even = |n: usize| -> Vec<f64> {
        if span <= 0.0 {
            vec![lo; n]
        } else {
            (0..n).map(|i| lo + span * (i as f64 + 0.5) / n as f64).collect()
        }
    };
    if samples.is_empty() {
        let mut times = even(count);
        times.extend(peaks);
        times.sort_by(|a, b| a.total_cmp(b));
        return times;
    }
    let min_gap = (span / total as f64 * 0.45).clamp(0.2, 1.4);
    let order = [PhotoAction::Straight, PhotoAction::Turn, PhotoAction::Hit, PhotoAction::Jump];
    let mut chosen_idx: Vec<usize> = Vec::new();
    let mut times: Vec<f64> = Vec::with_capacity(total);
    times.extend(peaks);
    let choose = |action: Option<PhotoAction>, gap: f64, chosen: &[usize], times: &[f64]| -> Option<usize> {
        samples
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                !chosen.contains(i)
                    && s.t >= lo - 1e-9
                    && s.t <= hi + 1e-9
                    && times.iter().all(|&t| (s.t - t).abs() >= gap)
                    && action.is_none_or(|a| action_score(s, a).is_some())
            })
            .max_by(|(_, a), (_, b)| {
                let score = |s: &PhotoSample| {
                    action
                        .and_then(|a| action_score(s, a))
                        .unwrap_or_else(|| order.iter().filter_map(|&a| action_score(s, a)).fold(s.speed * 0.01, f64::max))
                };
                score(a).total_cmp(&score(b))
            })
            .map(|(i, _)| i)
    };
    for k in 0..count {
        let want = order[k % order.len()];
        let pick = choose(Some(want), min_gap, &chosen_idx, &times)
            .or_else(|| choose(Some(want), 0.0, &chosen_idx, &times))
            .or_else(|| choose(None, min_gap, &chosen_idx, &times))
            .or_else(|| choose(None, 0.0, &chosen_idx, &times));
        match pick {
            Some(i) => {
                chosen_idx.push(i);
                times.push(samples[i].t);
            }
            None => times.push(if span > 0.0 { lo + span * (k as f64 + 0.5) / count as f64 } else { lo }),
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    times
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
    fn action_moments_mix_straights_turns_hits_and_jumps() {
        let sample = |t: f64, action: PhotoAction| match action {
            PhotoAction::Straight => PhotoSample { t, speed: 55.0, steer: 0.02, yaw_rate: 0.02, clearance: 0.0, impact: 0.0 },
            PhotoAction::Turn => PhotoSample { t, speed: 30.0, steer: 0.45, yaw_rate: 0.7, clearance: 0.0, impact: 0.0 },
            PhotoAction::Hit => PhotoSample { t, speed: 24.0, steer: 0.0, yaw_rate: 0.1, clearance: 0.0, impact: 42.0 },
            PhotoAction::Jump => PhotoSample { t, speed: 38.0, steer: 0.0, yaw_rate: 0.05, clearance: 6.5, impact: 0.0 },
        };
        // Several samples per action, plus slow/idle noise that should never be picked as an action.
        let mut samples: Vec<PhotoSample> = (0..40)
            .map(|i| {
                let t = i as f64 * 0.25 + 1.0;
                match i % 10 {
                    0 | 1 | 2 | 3 => sample(t, PhotoAction::Straight),
                    4 | 5 | 6 => sample(t, PhotoAction::Turn),
                    7 | 8 => sample(t, PhotoAction::Hit),
                    9 => sample(t, PhotoAction::Jump),
                    _ => unreachable!(),
                }
            })
            .collect();
        samples[1].speed = 2.0; // slow straight candidate, should lose to the fast one
        let four = select_action_moments(&samples, 1.0, 10.75, 4);
        assert_eq!(four.len(), 4);
        assert!(four.windows(2).all(|w| w[0] < w[1]), "chronological: {four:?}");
        let kinds: Vec<PhotoAction> = four
            .iter()
            .map(|&t| {
                let i = ((t - 1.0) / 0.25).round() as usize;
                match i % 10 {
                    0..=3 => PhotoAction::Straight,
                    4..=6 => PhotoAction::Turn,
                    7..=8 => PhotoAction::Hit,
                    _ => PhotoAction::Jump,
                }
            })
            .collect();
        for want in [PhotoAction::Straight, PhotoAction::Turn, PhotoAction::Hit, PhotoAction::Jump] {
            assert!(kinds.contains(&want), "the four moments include a {want:?}: {kinds:?}");
        }
        let twelve = select_action_moments(&samples, 1.0, 10.75, 12);
        assert_eq!(twelve.len(), 12);
        assert!(twelve.windows(2).all(|w| w[0] < w[1]), "chronological: {twelve:?}");
        let jump_count = twelve.iter().filter(|&&t| ((t - 1.0) / 0.25).round() as usize % 10 == 9).count();
        assert!(jump_count >= 3, "jumps repeat across the 12 locked-camera moments: {jump_count}");
        // Missing action categories fall back cleanly to evenly spaced times.
        let fallback = select_action_moments(&[], 2.0, 6.0, 4);
        assert_eq!(fallback, vec![2.5, 3.5, 4.5, 5.5]);
        let flat = vec![PhotoSample { t: 1.0, speed: 0.0, ..Default::default() }; 3];
        let flat_times = select_action_moments(&flat, 0.0, 3.0, 4);
        assert_eq!(flat_times.len(), 4);
        assert!(flat_times.iter().all(|&t| (0.0..=3.0).contains(&t)));
    }

    #[test]
    fn a_wheel_loss_adds_the_moment_the_most_wheels_were_missing() {
        let sample = |t: f64, action: PhotoAction| match action {
            PhotoAction::Straight => PhotoSample { t, speed: 55.0, steer: 0.02, yaw_rate: 0.02, clearance: 0.0, impact: 0.0 },
            PhotoAction::Turn => PhotoSample { t, speed: 30.0, steer: 0.45, yaw_rate: 0.7, clearance: 0.0, impact: 0.0 },
            PhotoAction::Hit => PhotoSample { t, speed: 24.0, steer: 0.0, yaw_rate: 0.1, clearance: 0.0, impact: 42.0 },
            PhotoAction::Jump => PhotoSample { t, speed: 38.0, steer: 0.0, yaw_rate: 0.05, clearance: 6.5, impact: 0.0 },
        };
        let samples: Vec<PhotoSample> = (0..40)
            .map(|i| {
                let t = i as f64 * 0.25 + 1.0;
                let action = match i % 10 {
                    0..=3 => PhotoAction::Straight,
                    4..=6 => PhotoAction::Turn,
                    7..=8 => PhotoAction::Hit,
                    _ => PhotoAction::Jump,
                };
                sample(t, action)
            })
            .collect();
        // Lost a wheel at 3.0, lost three at 7.0, lost one more at 8.0: the peak is 3 wheels at 7.0.
        let losses = [(3.0, 1), (7.0, 3), (8.0, 1)];
        let times = select_moments(&samples, &losses, &[], 1.0, 10.75, 4);
        assert_eq!(times.len(), 5, "the four action moments plus the peak wheel-loss moment");
        assert!(times.iter().any(|&t| (t - 7.0).abs() < 1e-9), "the moment the most wheels were missing is always included: {times:?}");
        assert!(times.windows(2).all(|w| w[0] < w[1]), "chronological: {times:?}");
        // The other four categories stay covered even with the extra wheel moment.
        let kinds: Vec<PhotoAction> = times
            .iter()
            .filter(|t| (**t - 7.0).abs() > 1e-9)
            .map(|&t| {
                let i = ((t - 1.0) / 0.25).round() as usize;
                match i % 10 {
                    0..=3 => PhotoAction::Straight,
                    4..=6 => PhotoAction::Turn,
                    7..=8 => PhotoAction::Hit,
                    _ => PhotoAction::Jump,
                }
            })
            .collect();
        for want in [PhotoAction::Straight, PhotoAction::Turn, PhotoAction::Hit, PhotoAction::Jump] {
            assert!(kinds.contains(&want), "the action mix still has a {want:?}: {kinds:?}");
        }
        // Bad damage (parts off/hanging, axles, heavy body damage) also gets its own worst-damage moment.
        let damage = [(2.5, 2), (6.0, 9), (9.0, 5)];
        let with_damage = select_moments(&samples, &[], &damage, 1.0, 10.75, 4);
        assert_eq!(with_damage.len(), 5, "the four action moments plus the worst-damage moment");
        assert!(with_damage.iter().any(|&t| (t - 6.0).abs() < 1e-9), "the worst damage moment is included: {with_damage:?}");
        // A peak near the worst wheel loss does not duplicate the same moment.
        let near = select_moments(&samples, &losses, &[(7.05, 9)], 1.0, 10.75, 4);
        assert_eq!(near.len(), 5);
        assert!(!near.iter().any(|&t| (t - 7.05).abs() < 1e-9), "a damage peak at the wheel-loss moment is folded into it: {near:?}");
        // Events outside the race window do not count, and no losses/damage keeps the original count.
        assert!(peak_wheel_loss(&losses, 8.5, 10.0).is_none());
        assert!(peak_damage(&damage, 6.5, 8.5).is_none());
        assert_eq!(select_moments(&samples, &[], &[], 1.0, 10.75, 4).len(), 4);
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
