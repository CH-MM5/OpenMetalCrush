//! Exercise the real install when present, including model overrides.
mod common;
use omc_assets::{install::mount_install, track::{build_track, BuildOptions}};

#[test]
fn tree_snapping_only_moves_drawn_trees() {
    let path = common::games().join("mtm2");
    if !path.join("POD.INI").exists() { return }
    let vfs = mount_install(&path).unwrap().pods;
    for track in [
        "TPARK", "AZTEC", "CRAZY98", "GRAVEY", "ALASKA", "MAIN", "AUSSIE", "BAJA",
        "JUNK", "ROCKQRY", "SNAKE", "SUMMIT1", "SUMMIT2", "SUMMIT3", "WAR",
    ] {
        let sit = format!("WORLD\\{track}.SIT");
        if vfs.read(&sit).unwrap().is_none() { continue }
        let mut opts = BuildOptions::default();
        opts.visuals.snap_trees_to_hitboxes = false;
        let off = build_track(&vfs, &sit, &opts).unwrap();
        opts.visuals.snap_trees_to_hitboxes = true;
        let on = build_track(&vfs, &sit, &opts).unwrap();
        assert_eq!(off.sim.boxes, on.sim.boxes);
        assert_eq!(off.render.objects.len(), on.render.objects.len());
        let mut changed = 0;
        let mut cacti = 0;
        for (before, after) in off.render.objects.iter().zip(&on.render.objects) {
            if before == after { continue }
            assert!(before.billboard && !before.moving);
            let name = off.render.models[before.model].name.to_ascii_uppercase();
            assert!(!name.starts_with("GYCHK"), "moved checkpoint {name}");
            if name == "02CACTUS.BIN" { cacti += 1; }
            let mut expected = before.clone();
            for i in [12, 14] { expected.matrix[i] = after.matrix[i]; }
            assert_eq!(expected, *after);
            changed += 1;
        }
        if track == "TPARK" { assert!(changed > 0); }
        if track == "AUSSIE" && off.render.models.iter().any(|m| m.name.eq_ignore_ascii_case("02CACTUS.BIN")) {
            assert!(cacti > 0, "expected a cactus with a matching trunk box");
        }
        println!("{track}: {changed} snapped");
    }
}
