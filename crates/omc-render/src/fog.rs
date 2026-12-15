//! The weather's fog and clear colour at the classic look, ported from OpenMTM2 `src/render/weather-scene.js`
//! (`applyFog`) with the race's draw distance (`src/ui/screens/race.js`): a weather with a fog of its own fades to its
//! colour from its start to its end; a clear day's haze starts close and thickens to the edge of what is drawn, in the
//! sky's average colour. Under water, the backdrops and the fog as a volume come with later phases.

use omc_rules::weather::weather_look;

/// A linear fog in the view's depth, feet, and the clear colour (sRGB, 0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    pub color: [f32; 3],
    pub near: f32,
    pub far: f32,
}

/// `applyFog`: `sky_average` the sky art's mean colour (sRGB 0..1, `skyColor`), `draw_distance_ft` the view's range.
pub fn weather_fog(weather: i32, sky_average: [f32; 3], draw_distance_ft: f32) -> Fog {
    let w = weather_look(weather);
    let shade = (w.fog_shade / 255.0) as f32;
    let color = w.fog_color.map(|c| c as f32 * shade);
    match w.fog_end_ft {
        Some(end) => Fog { color, near: (w.fog_start_ft as f32).min(draw_distance_ft * 0.5), far: (end as f32).min(draw_distance_ft) },
        None => Fog { color: sky_average, near: 1200f32.min(draw_distance_ft * 0.15), far: 7000f32.min(draw_distance_ft * 0.97) },
    }
}

/// `applyFog` with the track's own haze (omc-rules `ambience::ambient_fog`, game/ambience.js; its .TXV's `fogColor`,
/// `fogStartFt`, `fogEndFt`): in Clear weather, where the weather brings no fog of its own, the track's colour over the
/// same clear-day range, `min(7000, drawDistance * 0.97)`; else `weather_fog`.
pub fn track_fog(weather: i32, sky_average: [f32; 3], draw_distance_ft: f32, ambience: Option<&omc_rules::ambience::Ambience>) -> Fog {
    if weather == 0 && weather_look(weather).fog_end_ft.is_none() {
        if let Some(haze) = omc_rules::ambience::ambient_fog(ambience, 7000f64.min(draw_distance_ft as f64 * 0.97)) {
            return Fog { color: haze.color.map(|c| (c / 255.0) as f32), near: haze.start_ft as f32, far: haze.end_ft as f32 };
        }
    }
    weather_fog(weather, sky_average, draw_distance_ft)
}

/// The average colour of the sky art (track-scene.js `skyColor`), sRGB 0..1; the default blue without a sky.
pub fn sky_average(rgba: &[u8]) -> [f32; 3] {
    if rgba.len() < 4 {
        return [0x8f as f32 / 255.0, 0xb6 as f32 / 255.0, 0xd8 as f32 / 255.0];
    }
    let n = (rgba.len() / 4) as f64;
    let mut s = [0f64; 3];
    for p in rgba.as_chunks::<4>().0 {
        for k in 0..3 {
            s[k] += p[k] as f64;
        }
    }
    s.map(|v| (v / n / 255.0) as f32)
}

/// sRGB to linear, for colours the shaders mix.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_haze_and_foggy() {
        let f = weather_fog(0, [0.5; 3], 4096.0);
        assert!((f.near - 614.4).abs() < 1e-3 && (f.far - 3973.12).abs() < 1e-2);
        let f = weather_fog(2, [0.5; 3], 4096.0);
        assert_eq!((f.near, f.far), (0.0, 320.0));
    }

    /// The track's own haze in Clear weather only, over the clear-day range (weather-scene.js `applyFog`).
    #[test]
    fn a_tracks_own_haze_in_clear_weather() {
        let a = omc_rules::ambience::Ambience {
            sky_top: None,
            sky_bottom: None,
            sky_horizon: 0.25,
            sky_image: None,
            fog_color: Some([255.0, 0.0, 51.0]),
            fog_start_ft: Some(100.0),
            fog_end_ft: Some(400.0),
            light_tint: None,
            sky: false,
        };
        let f = track_fog(0, [0.5; 3], 4096.0, Some(&a));
        assert_eq!(f.color, [1.0, 0.0, 0.2]);
        assert!((f.far - 3973.12).abs() < 1e-2 && (f.near - 3973.12 / 4.0).abs() < 1e-2);
        assert_eq!(track_fog(2, [0.5; 3], 4096.0, Some(&a)), weather_fog(2, [0.5; 3], 4096.0));
        assert_eq!(track_fog(0, [0.5; 3], 4096.0, None), weather_fog(0, [0.5; 3], 4096.0));
    }
}
