//! A track's own ambience (track format version 6, section "Ambience"; openmtm2.github.io
//! proposals/track-format-v6.md), ported from OpenMTM2 `src/game/ambience.js`: optional .TXV keys for its sky, haze and
//! light, in Clear weather. OpenPhotex reads the keys (`read_txv_ambience`); this builds the sky texture and scales the
//! haze to the view.
//!
//! ```text
//! skyTopColor=r,g,b        the sky straight up (0..255)
//! skyBottomColor=r,g,b     the sky at the horizon
//! skyHorizon=0..1          where between the horizon (0) and the zenith (1) the top colour is reached
//! skyImage=ART\X.PNG       a full-colour picture round the horizon, over the gradient (its alpha shows the gradient)
//! fogColor=r,g,b           the haze's colour
//! fogStartFt, fogEndFt     where the haze starts and where it is complete
//! lightTint=r,g,b          the light's hue as multipliers (scaled to a mean of 1: the scene's level is kept)
//! ```
//!
//! The haze's distances are scaled to the view: what the track asks between start and end is laid over the port's own
//! clear-day range, so a game made with a short view (Motorhead's 180 m) keeps its colour and its proportions without a
//! wall of fog at the bumper.

use openphotex::js::round;
pub use openphotex::mtm::txv::TxvAmbience as Ambience;
use openphotex::mtm::txv::{read_txv_ambience, TxvLine};

/// The ambience keys of a .TXV (OpenPhotex `read_txv_ambience`: colours 0..255, the tint scaled to a mean of 1), or
/// `None` (`readAmbience`).
pub fn read_ambience(txv: Option<&[TxvLine]>) -> Option<Ambience> {
    read_txv_ambience(txv)
}

/// The sky texture's side, as the level's skies are (256: the dome repeats it four times round, rows from the horizon
/// up to 67.5 degrees) (`SIDE`).
pub const SKY_SIDE: usize = 256;
/// How high the picture reaches up the texture (its rows from the horizon), and how much of its top fades into the
/// gradient (`IMAGE_ROWS`, `IMAGE_FADE`).
const IMAGE_ROWS: usize = 160;
const IMAGE_FADE: f64 = 0.25;

/// A picture for `ambient_sky`: RGBA8, `width` x `height`.
#[derive(Debug, Clone, Copy)]
pub struct SkyImage<'a> {
    pub width: usize,
    pub height: usize,
    pub rgba: &'a [u8],
}

/// The sky texture for an ambience (`ambientSky`), `SKY_SIDE` square RGBA8: the gradient from the bottom colour at the
/// horizon to the top colour at `skyHorizon` of the way up, and the picture (scaled to the texture's width, its bottom
/// row on the horizon) over it. The texture's name is "AMBIENCE".
pub fn ambient_sky(ambience: &Ambience, image: Option<SkyImage>) -> Vec<u8> {
    let top = ambience.sky_top.or(ambience.sky_bottom).unwrap_or([140.0, 180.0, 220.0]);
    let bottom = ambience.sky_bottom.unwrap_or(top);
    let mut rgba = vec![0u8; SKY_SIDE * SKY_SIDE * 4];
    for row in 0..SKY_SIDE {
        // Row SIDE - 1 is the horizon, row 0 is 67.5 degrees up (0.75 of the way to the zenith).
        let up = ((SKY_SIDE - 1 - row) as f64 / (SKY_SIDE - 1) as f64) * 0.75;
        let t = (up / ambience.sky_horizon).min(1.0);
        let c = [0, 1, 2].map(|k| round(bottom[k] + (top[k] - bottom[k]) * t) as u8);
        for x in 0..SKY_SIDE {
            rgba[(row * SKY_SIDE + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    if let Some(image) = image.filter(|i| i.width > 0 && i.height > 0 && !i.rgba.is_empty()) {
        let rows = SKY_SIDE.min(IMAGE_ROWS);
        for r in 0..rows {
            let row = SKY_SIDE - 1 - r; // from the horizon up
            let sy = (image.height - 1).min((((rows - 1 - r) as f64 / rows as f64) * image.height as f64).floor() as usize);
            let fade = if r as f64 > rows as f64 * (1.0 - IMAGE_FADE) { (rows - r) as f64 / (rows as f64 * IMAGE_FADE) } else { 1.0 };
            for x in 0..SKY_SIDE {
                let sx = (image.width - 1).min(((x as f64 / SKY_SIDE as f64) * image.width as f64).floor() as usize);
                let (s, d) = ((sy * image.width + sx) * 4, (row * SKY_SIDE + x) * 4);
                let a = (image.rgba[s + 3] as f64 / 255.0) * fade;
                for k in 0..3 {
                    rgba[d + k] = round(rgba[d + k] as f64 * (1.0 - a) + image.rgba[s + k] as f64 * a) as u8;
                }
            }
        }
    }
    rgba
}

/// The haze for Clear weather (`ambientFog`): the track's colour (0..255), its start and end in feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmbientFog {
    pub color: [f64; 3],
    pub start_ft: f64,
    pub end_ft: f64,
}

/// The haze for Clear weather (`ambientFog`): the track's colour, its start and end scaled so its end is the port's
/// clear-day range `range_ft`. `None` when the track gives no haze.
pub fn ambient_fog(ambience: Option<&Ambience>, range_ft: f64) -> Option<AmbientFog> {
    let ambience = ambience?;
    let color = ambience.fog_color?;
    let end = ambience.fog_end_ft.unwrap_or(range_ft);
    let start = end.min(ambience.fog_start_ft.unwrap_or(0.0));
    Some(AmbientFog { color, start_ft: (start / end) * range_ft, end_ft: range_ft })
}

/// OpenMTM2's tests/ambience.test.mjs.
#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::mtm::txv::parse_txv_as_engine;

    const TXV: &str = "formatVersion=2\r\nskyTopColor=71,13,14\r\nskyBottomColor=129,38,15\r\nskyHorizon=0.24\r\nfogColor=130,39,16\r\nfogStartFt=157\r\nfogEndFt=785\r\nlightTint=0.89,1.19,1.34\r\n";

    fn read(txv: &str) -> Option<Ambience> {
        read_ambience(Some(&parse_txv_as_engine(txv.as_bytes())))
    }

    fn px(sky: &[u8], x: usize, row: usize) -> [u8; 3] {
        let i = (row * SKY_SIDE + x) * 4;
        [sky[i], sky[i + 1], sky[i + 2]]
    }

    #[test]
    fn the_keys_are_read_a_txv_without_them_has_no_ambience() {
        let a = read(TXV).unwrap();
        assert_eq!(a.sky_top, Some([71.0, 13.0, 14.0]));
        assert!(a.sky);
        assert_eq!(read("formatVersion=1\r\n"), None);
        assert_eq!(read_ambience(None), None);
    }

    #[test]
    fn the_sky_texture_bottom_colour_on_the_horizon_top_colour_from_sky_horizon_up() {
        let sky = ambient_sky(&read(TXV).unwrap(), None);
        assert_eq!(sky.len(), 256 * 256 * 4);
        assert_eq!(px(&sky, 0, 255), [129, 38, 15]); // the horizon (the texture's bottom row)
        assert_eq!(px(&sky, 0, 0), [71, 13, 14]); // 67.5 degrees up, past skyHorizon
    }

    #[test]
    fn the_picture_sits_on_the_horizon_its_top_fading_into_the_gradient() {
        let white = [255u8; 16];
        let sky = ambient_sky(&read(TXV).unwrap(), Some(SkyImage { width: 2, height: 2, rgba: &white }));
        assert_eq!(px(&sky, 10, 255), [255, 255, 255]);
        assert_eq!(px(&sky, 10, 0), [71, 13, 14]); // above the picture
    }

    #[test]
    fn the_haze_keeps_its_colour_and_proportions_over_the_views_range() {
        let a = read(TXV).unwrap();
        let haze = ambient_fog(Some(&a), 7000.0).unwrap();
        assert_eq!(haze.color, [130.0, 39.0, 16.0]);
        assert_eq!(haze.end_ft, 7000.0);
        assert!((haze.start_ft - (157.0 / 785.0) * 7000.0).abs() < 1e-9);
        assert_eq!(ambient_fog(None, 7000.0), None);
    }
}
