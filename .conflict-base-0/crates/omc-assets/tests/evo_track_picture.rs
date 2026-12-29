//! A 4x4 Evolution 2 track's picture on the Races screen (OMC only, user 2026-12-14): `ART\<SIT>.TIF` in its own
//! archive (ASPEN.POD's `ART\ASPEN.TIF`, 256 x 256), looked up among EVO2's archives only. Skips without the install.

mod common;

use omc_assets::install::mount_file_as;
use omc_assets::pod_set::PodSet;
use omc_assets::ui_art::evo_track_picture;

#[test]
fn an_evo_track_shows_its_tif() {
    let Some(path) = omc_assets::install::find_case_insensitive(&common::games().join("evo2"), "ASPEN.POD") else {
        eprintln!("skipped: no 4x4 Evolution 2 install");
        return;
    };
    let vfs = PodSet::new(vec![mount_file_as(&path, "ASPEN.POD", "EVO2").unwrap()]);
    let img = evo_track_picture(&vfs, "EVO2", "aspen").expect("ART\\ASPEN.TIF");
    assert_eq!((img.width, img.height, img.rgba.len()), (256, 256, 256 * 256 * 4));
    assert!(evo_track_picture(&vfs, "EVO1", "ASPEN").is_none(), "another game's archives are not looked in");
    assert!(evo_track_picture(&vfs, "EVO2", "ALASKA1").is_none(), "a mission has no picture");
    assert!(evo_track_picture(&vfs, "EVO2", "..\\X").is_none());
}
