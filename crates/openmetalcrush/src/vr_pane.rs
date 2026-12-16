//! The game's menus on a pane in the headset, pointed at with the controllers' lasers as with the mouse.
//!
//! OMC's own (user 2026-12-12): OpenMTM2's headset shows a lobby board of its own between races, and its menus stay on
//! the flat screen (OpenMTM2 `docs/VR.md`, "Menus"; `src/game/vr/vr-lobby.js`). Here the game's own screens and panels
//! hang in front of the player instead, the same picture the window shows (`Renderer::draw_menu_pane`), and each truck
//! preview is a window in the pane onto the world, seen with its depth (`omc_render::xr::XrPane`, docs/VR.md "The
//! menus' pane"). Either laser points and its trigger clicks; the thumbstick scrolls; A or X is the menus' Accept, B or
//! Y their Back, and a thumbstick click recenters.

use omc_render::xr::{XrBeam, XrFrameState, XrPane, XrPaneWindow};
use omc_rules::vr::controls::XrHand;

/// The pane's height, metres, and where its centre hangs from the calibrated head (seat metres: x right, y up, -z
/// ahead). Its width is the window's shape.
pub const PANE_HEIGHT_M: f32 = 1.0;
pub const PANE_PLACE_M: [f32; 3] = [0.0, -0.1, -1.6];
/// The pane is this many egui points tall at the most: about as tall to the eye as a monitor, it has far fewer pixels to
/// it in the headset, so the panels are drawn larger there to read as well (`pane_zoom`).
pub const PANE_POINTS_TALL: f32 = 720.0;
/// How far a laser reaches, and how long it is drawn when it meets nothing, metres.
const REACH_M: f32 = 6.0;
const BEAM_M: f32 = 3.0;
/// Wheel lines a second with the thumbstick pushed all the way, and how far it must be pushed first.
const SCROLL_LINES_PER_S: f32 = 14.0;
const STICK_DEAD: f64 = 0.25;

/// The pane for a window `size` pixels big, and the previews' windows in it (`rect`s in window pixels).
pub fn pane(size: [u32; 2], previews: &[([f32; 4], omc_render::CameraInput, f64)]) -> XrPane {
    let [w, h] = size.map(|v| v.max(1) as f32);
    let windows = previews.iter().map(|&(r, camera, focus_ft)| XrPaneWindow { rect: [r[0] / w, r[1] / h, r[2] / w, r[3] / h], camera, focus_ft }).collect();
    XrPane { place_m: PANE_PLACE_M, size_m: [PANE_HEIGHT_M * w / h, PANE_HEIGHT_M], windows }
}

/// egui's zoom in the headset for a window `height_px` tall at `scale` pixels to the point: `PANE_POINTS_TALL` points
/// tall, never smaller than on the window.
pub fn pane_zoom(height_px: u32, scale: f64) -> f32 {
    (height_px as f32 / scale.max(0.1) as f32 / PANE_POINTS_TALL).max(1.0)
}

/// Where a laser meets the pane: its point in the pane (0..1 across and down) and in seat metres (`XrPane::pick`).
type PaneHit = ([f32; 2], [f32; 3]);

/// What the lasers did this frame, as the menus read the mouse and keys.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaneInput {
    /// Where the pointing laser meets the pane, window pixels.
    pub pointer: Option<[f32; 2]>,
    /// Its trigger went down on the pane, or came up (wherever the laser was).
    pub pressed: bool,
    pub released: bool,
    /// Wheel lines, down positive.
    pub wheel: f32,
    /// A or X: Accept; B or Y: Back; a thumbstick click: recenter.
    pub accept: bool,
    pub back: bool,
    pub recenter: bool,
    /// The lasers to draw, and where the pointing one meets the pane (seat metres).
    pub beams: Vec<XrBeam>,
    pub dot: Option<[f32; 3]>,
}

/// The lasers from one frame to the next.
#[derive(Debug, Default)]
pub struct PaneLasers {
    /// The hand that points (right: true), held while its trigger is.
    hand: Option<bool>,
    down: bool,
    /// Last frame's buttons: Accept, Back, recenter.
    held: [bool; 3],
    last_s: Option<f64>,
}

impl PaneLasers {
    /// The lasers on `pane` this frame, for a window `size` pixels big.
    pub fn step(&mut self, xf: &XrFrameState, pane: &XrPane, size: [u32; 2]) -> PaneInput {
        let dt = self.last_s.map_or(0.0, |t| (xf.display_time_s - t).clamp(0.0, 0.1)) as f32;
        self.last_s = Some(xf.display_time_s);
        let hands = [(true, xf.hands.right), (false, xf.hands.left)];
        let ray = |h: &XrHand| Some((h.aim_origin?.map(|v| v as f32), h.aim_dir?.map(|v| v as f32)));
        let hits: Vec<(bool, Option<PaneHit>)> = hands.iter().map(|(right, h)| (*right, h.as_ref().and_then(ray).and_then(|(o, d)| pane.pick(o, d, REACH_M)))).collect();
        let hit_of = |right: bool| hits.iter().find(|(r, _)| *r == right).and_then(|(_, h)| *h);
        let hand_of = |right: bool| hands.iter().find(|(r, _)| *r == right).and_then(|(_, h)| *h);
        // The hand that points: the one already pointing while its trigger is held, else one pulling its trigger at the
        // pane, else the one that pointed before, else the right, else the left.
        let pulling = hits.iter().find(|(r, h)| h.is_some() && hand_of(*r).is_some_and(|h| h.trigger_pressed)).map(|(r, _)| *r);
        let pointing = match self.hand {
            Some(r) if self.down => Some(r),
            before => pulling.or(before.filter(|r| hit_of(*r).is_some())).or_else(|| hits.iter().find(|(_, h)| h.is_some()).map(|(r, _)| *r)),
        };
        self.hand = pointing;
        let mut out = PaneInput::default();
        for (right, h) in &hands {
            let Some((o, d)) = h.as_ref().and_then(ray) else { continue };
            let hit = hit_of(*right).filter(|_| pointing == Some(*right));
            let length = hit.map_or(BEAM_M, |(_, p)| ((p[0] - o[0]).powi(2) + (p[1] - o[1]).powi(2) + (p[2] - o[2]).powi(2)).sqrt());
            out.beams.push(XrBeam { origin_m: o, dir: d, length_m: length });
            if let Some((uv, p)) = hit {
                out.pointer = Some([uv[0] * size[0] as f32, uv[1] * size[1] as f32]);
                out.dot = Some(p);
            }
        }
        let trigger = pointing.and_then(hand_of).is_some_and(|h| h.trigger_pressed);
        out.pressed = trigger && !self.down && out.pointer.is_some();
        out.released = !trigger && self.down;
        self.down = (trigger && self.down) || out.pressed;
        if let Some(h) = pointing.and_then(hand_of).filter(|h| h.stick[1].abs() > STICK_DEAD) {
            out.wheel = h.stick[1] as f32 * SCROLL_LINES_PER_S * dt;
        }
        let any = |f: fn(&XrHand) -> bool| hands.iter().filter_map(|(_, h)| h.as_ref()).any(f);
        let now = [any(|h| h.face_low), any(|h| h.face_high), any(|h| h.stick_pressed)];
        [out.accept, out.back, out.recenter] = std::array::from_fn(|k| now[k] && !self.held[k]);
        self.held = now;
        out
    }

    /// The lasers start over (the pane came up again).
    pub fn reset(&mut self) {
        *self = PaneLasers::default();
    }

    /// The lasers start over on a pane that came up over the race: a trigger or button the player still holds from
    /// driving (the throttle, the Pause press) does nothing on it until let go.
    pub fn arm(&mut self, xf: &XrFrameState) {
        *self = PaneLasers::default();
        let hands = [(true, xf.hands.right), (false, xf.hands.left)];
        if let Some((right, _)) = hands.iter().find(|(_, h)| h.is_some_and(|h| h.trigger_pressed)) {
            self.hand = Some(*right);
            self.down = true;
        }
        let any = |f: fn(&XrHand) -> bool| hands.iter().filter_map(|(_, h)| h.as_ref()).any(f);
        self.held = [any(|h| h.face_low), any(|h| h.face_high), any(|h| h.stick_pressed)];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::vr::controls::XrHands;

    fn frame(t: f64, right: Option<XrHand>, left: Option<XrHand>) -> XrFrameState {
        XrFrameState { hands: XrHands { left, right }, display_time_s: t, ..Default::default() }
    }

    fn aiming(at: [f64; 3], trigger: bool) -> XrHand {
        XrHand { aim_origin: Some([0.0, -0.1, -0.3]), aim_dir: Some(at), trigger_pressed: trigger, trigger: if trigger { 1.0 } else { 0.0 }, ..Default::default() }
    }

    #[test]
    fn the_pane_takes_the_windows_shape_and_its_previews_rectangles() {
        let cam = omc_render::CameraInput { position: [0.0; 3], forward: [0.0, 0.0, 1.0], up: [0.0, 1.0, 0.0], fov_deg: 60.0 };
        let p = pane([1600, 900], &[([400.0, 450.0, 800.0, 225.0], cam, 20.0)]);
        assert!((p.size_m[0] - PANE_HEIGHT_M * 16.0 / 9.0).abs() < 1e-5);
        assert_eq!(p.windows[0].rect, [0.25, 0.5, 0.5, 0.25]);
    }

    #[test]
    fn a_laser_clicks_where_it_points() {
        let p = pane([1000, 1000], &[]);
        let mut l = PaneLasers::default();
        let ahead = [0.0, 0.0, -1.0];
        let a = l.step(&frame(0.0, Some(aiming(ahead, false)), None), &p, [1000, 1000]);
        let at = a.pointer.expect("on the pane");
        assert!((at[0] - 500.0).abs() < 1.0, "{at:?}");
        assert!(!a.pressed && a.dot.is_some() && a.beams.len() == 1);
        let b = l.step(&frame(0.01, Some(aiming(ahead, true)), None), &p, [1000, 1000]);
        assert!(b.pressed && !b.released);
        let c = l.step(&frame(0.02, Some(aiming(ahead, true)), None), &p, [1000, 1000]);
        assert!(!c.pressed && !c.released, "held");
        // Let go off the pane: the press still ends.
        let d = l.step(&frame(0.03, Some(aiming([0.0, 0.0, 1.0], false)), None), &p, [1000, 1000]);
        assert!(d.released && d.pointer.is_none());
        // A trigger pulled away from the pane is no click.
        let e = l.step(&frame(0.04, Some(aiming([0.0, 0.0, 1.0], true)), None), &p, [1000, 1000]);
        assert!(!e.pressed);
    }

    #[test]
    fn the_hand_that_pulls_points_and_keeps_pointing_while_held() {
        let p = pane([1000, 1000], &[]);
        let mut l = PaneLasers::default();
        let (ahead, aside) = ([0.0, 0.0, -1.0], [0.1, 0.0, -1.0]);
        let a = l.step(&frame(0.0, Some(aiming(ahead, false)), Some(aiming(aside, true))), &p, [1000, 1000]);
        assert!(a.pressed);
        assert!(a.pointer.expect("left points")[0] > 500.0);
        let b = l.step(&frame(0.01, Some(aiming(ahead, true)), Some(aiming(aside, true))), &p, [1000, 1000]);
        assert!(!b.pressed && b.pointer.expect("still left")[0] > 500.0);
    }

    #[test]
    fn the_thumbstick_scrolls_and_the_buttons_press_once() {
        let p = pane([1000, 1000], &[]);
        let mut l = PaneLasers::default();
        let mut h = aiming([0.0, 0.0, -1.0], false);
        l.step(&frame(0.0, Some(h), None), &p, [1000, 1000]);
        h.stick = [0.0, -1.0];
        h.face_high = true;
        let a = l.step(&frame(0.1, Some(h), None), &p, [1000, 1000]);
        assert!(a.wheel < 0.0 && a.back);
        let b = l.step(&frame(0.2, Some(h), None), &p, [1000, 1000]);
        assert!(!b.back, "once a press");
    }

    #[test]
    fn what_the_player_held_driving_does_nothing_on_a_pane_that_came_up() {
        let p = pane([1000, 1000], &[]);
        let mut l = PaneLasers::default();
        let mut h = aiming([0.0, 0.0, -1.0], true);
        h.face_low = true;
        l.arm(&frame(0.0, Some(h), None));
        let a = l.step(&frame(0.01, Some(h), None), &p, [1000, 1000]);
        assert!(!a.pressed && !a.accept && a.pointer.is_some());
        h.trigger_pressed = false;
        h.face_low = false;
        let b = l.step(&frame(0.02, Some(h), None), &p, [1000, 1000]);
        assert!(b.released && !b.pressed);
        h.trigger_pressed = true;
        let c = l.step(&frame(0.03, Some(h), None), &p, [1000, 1000]);
        assert!(c.pressed, "a new pull clicks");
    }
}
