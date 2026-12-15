use omc_rules::settings::Settings;
use omc_rules::visuals::track_visuals;

#[test]
fn tree_snapping_defaults_on_and_preserves_opt_out() {
    let mut settings = Settings::from_json("{}");
    assert!(Settings::default().snap_trees_to_hitboxes);
    assert!(track_visuals(&settings, 0, None).snap_trees_to_hitboxes);
    settings.snap_trees_to_hitboxes = false;
    let saved = Settings::from_json(&settings.to_json());
    assert!(!track_visuals(&saved, 0, None).snap_trees_to_hitboxes);
}
