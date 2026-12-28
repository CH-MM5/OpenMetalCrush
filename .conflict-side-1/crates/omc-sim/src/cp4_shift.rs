//! Community Patch 4 beta 0.55's shift rule (OpenMTM2 `src/game/cp4-shift.js`, CP4_EXE_ANALYSIS.md 24.5), an option
//! (`cp4LowSpeedNeutral`): with manual shifting, First to Neutral and Neutral to Reverse may be selected only at up to
//! `LOW_SPEED_NEUTRAL_FT_S` (30 mph) forward.
//!
//! OMC's own manual gearbox (vendor/openphotex `drivetrain.rs`, an OMC change) takes those shifts at any speed, so here
//! the rule refuses them above that speed; OpenMTM2's gearbox takes them only when not rolling forward, so there it lets
//! them through up to it. Either way the shift happens at up to 44 ft/s forward, as in the game. Requests in automatic
//! are left to the gearbox. Runs on the controls after the keys and before the truck step.

use openphotex_sim::mtm2::{gear, ControlState};

/// The highest forward speed at which First to Neutral and Neutral to Reverse are taken, ft/s.
pub const LOW_SPEED_NEUTRAL_FT_S: f64 = 44.0;

/// Drop a pending manual downshift out of First or Neutral above the rule's speed. Returns whether it was dropped.
pub fn refuse_fast_neutral(controls: &mut ControlState, auto_shift: bool, forward_speed: f64) -> bool {
    if auto_shift || controls.shift_request >= 0 || (controls.gear != gear::FIRST && controls.gear != gear::NEUTRAL) {
        return false;
    }
    if forward_speed <= LOW_SPEED_NEUTRAL_FT_S {
        return false;
    }
    controls.shift_request = 0;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex_sim::mtm2::create_control_state;

    fn box_in(g: i32, request: i32) -> ControlState {
        let mut c = create_control_state(g);
        c.shift_request = request;
        c
    }

    // OpenMTM2 tests/cp4-shift.test.mjs.
    #[test]
    fn first_to_neutral_and_neutral_to_reverse_only_at_up_to_44_ft_s() {
        let mut c = box_in(gear::FIRST, -1);
        assert!(refuse_fast_neutral(&mut c, false, 44.5));
        assert_eq!((c.gear, c.shift_request), (gear::FIRST, 0));
        let mut c = box_in(gear::NEUTRAL, -1);
        assert!(!refuse_fast_neutral(&mut c, false, LOW_SPEED_NEUTRAL_FT_S));
        assert_eq!(c.shift_request, -1);
        for (g, request, auto) in [(gear::FIRST, -1, true), (gear::REVERSE, -1, false), (gear::SECOND, -1, false), (gear::FIRST, 1, false)] {
            let mut c = box_in(g, request);
            assert!(!refuse_fast_neutral(&mut c, auto, 80.0));
            assert_eq!(c.shift_request, request);
        }
    }
}
