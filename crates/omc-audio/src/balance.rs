//! Changes to the OpenMTM2 audio-engine.js mix. Meter the
//! decoded recordings, keeping RPM, travel and collision dynamics intact.
use crate::mixer::Bus;
use kira::{effect::Effect, info::Info, Frame};

#[derive(Default, Clone, Copy)]
pub(crate) struct Levels {
    sustained: f64,
    transient: f64,
}
fn energy(f: &Frame) -> f64 {
    0.5 * (f64::from(f.left).powi(2) + f64::from(f.right).powi(2))
}
impl Levels {
    // Once per decoded clip. A delayed hit can peak after the attack window.
    pub fn measure(frames: &[Frame], rate: u32, region: (usize, usize)) -> Self {
        if frames.is_empty() || rate == 0 {
            return Self::default();
        }
        let segment = &frames[region.0..region.1];
        let sustained = (segment.iter().map(energy).sum::<f64>() / segment.len().max(1) as f64).sqrt();
        let width = (rate as usize / 10).max(1).min(frames.len());
        let attack = (rate as usize / 5).max(1).min(frames.len());
        let mut sum = 0.0;
        let mut best = 0.0_f64;
        for (i, f) in frames.iter().enumerate() {
            sum += energy(f);
            if i >= width {
                sum -= energy(&frames[i - width]);
            }
            best = best.max(sum);
        }
        let onset = (frames[..attack].iter().map(energy).sum::<f64>() / attack as f64).sqrt();
        Self { sustained, transient: onset.max(0.45 * (best / width as f64).sqrt()) }
    }

    pub fn correction(self, bus: Bus) -> f64 {
        let (reference, actual) = match bus {
            Bus::Motor => (0.20, self.sustained),
            Bus::Crash => (0.135, self.transient),
            Bus::Suspension => (0.078, self.transient),
            _ => return 1.,
        };
        if actual.is_finite() && actual > 0.001 {
            (reference / actual).clamp(0.125, 6.)
        } else {
            1.
        }
    }
}

// This last stage catches peaks faster than the main compressor can react.
// Stereo-linked, no lookahead, no allocation on the render thread.
pub(crate) struct Ceiling(pub f32);
impl Ceiling {
    fn apply(&mut self, input: &mut [Frame], dt: f64) {
        let recovery = (-dt / 0.06).exp() as f32;
        for f in input {
            let peak = f.left.abs().max(f.right.abs());
            let allowed = 0.97 / peak.max(0.97);
            self.0 = allowed.min(1. - (1. - self.0) * recovery);
            f.left *= self.0;
            f.right *= self.0;
        }
    }
}
impl Effect for Ceiling {
    fn process(&mut self, input: &mut [Frame], dt: f64, _: &Info<'_>) {
        self.apply(input, dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibration_uses_loop_and_preserves_quiet_assets() {
        let mut clip = vec![Frame::from_mono(0.05); 100];
        clip[0] = Frame::from_mono(1.);
        let l = Levels::measure(&clip, 100, (1, 100));
        assert!((l.correction(Bus::Motor) - 4.).abs() < 1e-5);
        assert_eq!(l.correction(Bus::Effects), 1.);
        assert_eq!(Levels::default().correction(Bus::Motor), 1.);
    }
    #[test]
    fn ceiling_preserves_stereo_and_recovers() {
        let mut limiter = Ceiling(1.);
        let mut frames = [Frame::new(-4., 2.), Frame::new(0.1, 0.1)];
        limiter.apply(&mut frames, 1. / 48000.);
        assert!(frames[0].left.abs() <= 0.971);
        assert_eq!(frames[0].left, -2. * frames[0].right);
        assert!(frames[1].left > 0.024 && frames[1].left < 0.025);
    }
}
