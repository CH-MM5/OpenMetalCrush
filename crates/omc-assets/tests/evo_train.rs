//! 4x4 Evolution 2's trains ride the ground under them, the solid boxes they run over too (EVO2_EXE_ANALYSIS.md 5,
//! CTrain): FM109's train crosses its valley on the bridge's deck, a collision box whose top is 508 ft, not on the
//! terrain 70 ft under it. Skips when the game's files are absent.

mod common;

use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_sim::session::Session;
use omc_sim::StepInput;
use openphotex_sim::mtm2::world::ground::Mtm2Ground;

#[test]
fn fm109s_train_stays_on_its_bridge() {
    let Some(t) = common::ref_track("FM109") else { return };
    let Some((vfs, sit)) = common::mount_track(&t) else {
        eprintln!("no 4x4 Evolution 2 install");
        return;
    };
    let build = build_track(&vfs, &sit, &BuildOptions::default()).unwrap();
    let mut init = session_init(&build, "omtm2", 2, &InitOptions { vehicles: t.vehicles.clone(), ..Default::default() }).unwrap();
    // One truck: the train is what is watched.
    init.trucks.truncate(1);
    let mut session = Session::new(init).unwrap();
    // The locomotive (FR3LOCO, a CTrain at (2976, 516.8, 5112), -60 ft/s on z): the level box nearest its SIT place.
    let start = [2976.13, 516.77, 5112.15];
    let d = |p: &[f64; 3]| (p[0] - start[0]).powi(2) + (p[2] - start[2]).powi(2);
    let k = (0..session.level_boxes.len()).min_by(|&a, &b| d(&session.level_boxes[a].pos).total_cmp(&d(&session.level_boxes[b].pos))).unwrap();
    let half = session.level_boxes[k].half[1];
    let mut input = StepInput::default();
    let (mut crossed, mut over_valley) = (false, f64::INFINITY);
    for _ in 0..(40.0 / session.world.step) as usize {
        session.step(&mut input);
        let b = &session.level_boxes[k];
        // Over the valley (the deck runs z 3284 to 3984 at x 2976), where the terrain falls up to 70 ft.
        if (3400.0..3900.0).contains(&b.pos[2]) {
            crossed = true;
            let terrain = session.world.ground.terrain_ground().height(b.pos[0], b.pos[2]);
            assert!(terrain < 500.0, "the valley floor ({terrain:.1} ft)");
            over_valley = over_valley.min(b.pos[1] - half);
        }
    }
    assert!(crossed, "the train reached the bridge");
    assert!((over_valley - 508.0).abs() < 0.5, "on the deck all the way across, its lowest {over_valley:.1} ft");
}
