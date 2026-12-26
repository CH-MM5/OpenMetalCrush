//! Imported extensions from their POD into a race (OpenMTM2 tests/imported-extensions.test.mjs), with MTM Drivetrain
//! (openmtm2.github.io proposals/examples) as the real one, and the same race as OpenMTM2 drove with it
//! (`tools/extension-trace.mjs`).

use omc_assets::extension_store::*;
use omc_assets::install::mount_file_as;
use omc_assets::pod_set::{Mount, PodSet};
use omc_rules::extensions::format::{manifest_with_defaults, Affects, ExtensionPod};
use omc_rules::extensions::mutators::{set_extension_enabled, RaceMutator};
use omc_rules::settings::Settings;
use omc_sim::session::{Keys, StepInput};
use omc_sim::{Session, SessionInit};
use openphotex::pod::{write_pod1, Pod1Entry};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn sample() -> Mount {
    mount_file_as(&fixture("MTMDRIVE.POD"), "MTMDRIVE.POD", "MTM2").expect("the sample")
}

fn pod(name: &str) -> ExtensionPod {
    ExtensionPod { key: name.into(), name: name.into(), removable: true }
}

/// An archive written to a file of its own and mounted from it.
fn written(name: &str, bytes: &[u8]) -> Mount {
    let path = std::env::temp_dir().join(format!("omc-ext-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let m = mount_file_as(&path, name, "MTM2").unwrap();
    let _ = std::fs::remove_file(&path);
    m
}

fn session(rules: &str, mutators: Vec<RaceMutator>) -> Session {
    let scrape: Vec<[f64; 3]> = [9.2, -9.2].iter().flat_map(|&z| [-3.67, 3.67].into_iter().flat_map(move |x| [0.0, 2.56, -1.0].map(|y| [x, y, z]))).collect();
    let mut init: SessionInit = serde_json::from_value(json!({
        "heights": vec![20u8; 65536], "weather": 0, "difficulty": 1, "rules": rules,
        "trucks": [{ "truck": { "scrapePoints": scrape }, "start": { "pos": [4000, 46, 4000], "heading": 0 }, "autopilot": false }],
    }))
    .expect("the init");
    init.mutators = mutators;
    init.mutator_seed = 1;
    Session::new(init).expect("the session")
}

/// The race of `tools/extension-trace.mjs`: a row a second.
fn drive(s: &mut Session) -> Vec<Vec<f64>> {
    let mut rows = Vec::new();
    for i in 1..=240 {
        let t = i as f64 / 30.0;
        let keys = Keys { accelerate: t < 4.0 || t > 5.5, left: t > 2.5 && t < 5.0, handbrake: t > 4.0 && t < 5.0, brake: t > 5.0 && t < 5.5, ..Default::default() };
        s.advance(t, &mut StepInput { keys: Some(keys), ..Default::default() }, None);
        if i % 30 == 0 {
            let st = &s.trucks[0].state;
            rows.push(st.pos.iter().chain(&st.bvel).copied().chain(st.tires.iter().map(|w| w.spin)).chain([st.rpm]).collect());
        }
    }
    rows
}

fn script(name: &str, source: &str) -> RaceMutator {
    RaceMutator { id: name.into(), name: name.into(), affects: Affects::All, rules: Vec::new(), settings: Default::default(), source: Some(source.into()) }
}

#[test]
fn a_race_with_mtm_drivetrain_goes_as_in_openmtm2() {
    let theirs: Value = serde_json::from_slice(&std::fs::read(fixture("mtmdrive-trace.json")).unwrap()).unwrap();
    for rules in ["mtm1", "mtm2", "omtm2", "cp4"] {
        let chosen = race_mutators(&PodSet::new(vec![sample()]), &Settings::default(), "0.8.2", rules);
        assert_eq!(chosen.len(), 1);
        let mut s = session(rules, chosen);
        let ours = drive(&mut s);
        assert!(s.take_extension_messages().is_empty());
        for (second, (a, b)) in ours.iter().zip(theirs[rules].as_array().unwrap()).enumerate() {
            for (i, (a, b)) in a.iter().zip(b.as_array().unwrap()).enumerate() {
                let b = b.as_f64().unwrap();
                assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{rules}, second {}, figure {i}: {a} here, {b} in OpenMTM2", second + 1);
            }
        }
        assert_ne!(drive(&mut session(rules, Vec::new())), ours, "{rules}: it changes the race");
    }
}

#[test]
fn it_runs_for_the_physics_it_names_and_while_it_is_on() {
    let pods = PodSet::new(vec![sample()]);
    let mut s = Settings::default();
    assert!(race_mutators(&pods, &s, "0.8.2", "evo2").is_empty());
    set_extension_enabled(&mut s, "mtm-drivetrain", false);
    assert!(race_mutators(&pods, &s, "0.8.2", "mtm2").is_empty());
}

#[test]
fn a_script_that_fails_is_off_its_call_undone_the_player_told_and_the_next_runs_on() {
    let stock = drive(&mut session("mtm2", Vec::new()));
    for (body, reason) in [("throw new Error('no gear')", "no gear (MAIN.JS, line 1)"), ("w.brake = NaN", "number"), ("for (;;);", "finish")] {
        let mut s = session("mtm2", vec![script("X", &format!("export default {{ beforeDrive(w) {{ w.torqueScale = 3; {body} }} }}"))]);
        assert_eq!(drive(&mut s), stock, "{body}");
        let said = s.take_extension_messages();
        assert_eq!(said.len(), 1, "{body}");
        assert!(said[0].english().starts_with("X was turned off for this race") && said[0].english().contains(reason), "{}", said[0].english());
        assert!(s.take_extension_messages().is_empty());
    }
    let mut s = session("mtm2", vec![script("A", "export default { afterDrive() { throw 1 } }"), script("B", "export default { beforeDrive(w) { w.torqueScale *= 2 } }")]);
    assert_ne!(drive(&mut s), stock);
    assert_eq!(s.take_extension_messages().len(), 1);
    let mut s = session("mtm2", vec![script("C", "export default {")]);
    assert!(s.take_extension_messages()[0].english().starts_with("C could not start"));
}

#[test]
fn a_computer_truck_is_left_alone_by_a_players_mutator_and_a_players_by_a_computers() {
    let stock = drive(&mut session("mtm2", Vec::new()));
    let only = |affects| RaceMutator { affects, ..script("X", "export default { beforeDrive(w) { w.torqueScale = 3 } }") };
    assert_eq!(drive(&mut session("mtm2", vec![only(Affects::Computers)])), stock);
    assert_ne!(drive(&mut session("mtm2", vec![only(Affects::Player)])), stock);
}

#[test]
fn the_archives_are_read_the_second_copy_hidden_and_an_export_is_the_same_extension() {
    let base = json!({ "format": 1, "api": 1, "id": "old-thing", "name": "Old Thing", "version": "1.2.0", "author": "Ann", "description": "A thing.", "kind": "mutator" });
    let mut copy = base.clone();
    copy["id"] = json!("mtm-drivetrain");
    let (base, copy) = (base.to_string(), copy.to_string());
    let files: Vec<(&str, &[u8])> = vec![("EXT\\COPY\\EXT.JSON", copy.as_bytes()), ("EXT\\OLD\\EXT.JSON", base.as_bytes()), ("EXT\\OLD\\MAIN.JS", b"export default {}"), ("WORLD\\A.SIT", b"x")];
    let entries: Vec<Pod1Entry> = files.iter().map(|(name, data)| Pod1Entry { name, data, palette_name: None }).collect();
    let mounts = [sample(), written("MORE.POD", &write_pod1("more", &entries).unwrap())];
    let records = installed_extensions([(&mounts[0], pod("MTMDRIVE.POD")), (&mounts[1], pod("MORE.POD"))]);
    let seen: Vec<_> = records.iter().map(|r| (r.folder.as_str(), r.hidden_by.as_deref(), r.has_code, r.other_files)).collect();
    assert_eq!(seen, [("mtmdrive", None, true, 0), ("copy", Some("MTMDRIVE.POD"), false, 3), ("old", None, true, 2)]);

    let m = records[0].manifest.clone().unwrap();
    let mine = json!({ "handbrake": false });
    let bytes = export_extension(&mounts[0], "mtmdrive", &m, |source| manifest_with_defaults(source, &m.settings, Some(&mine))).unwrap();
    let out = written("OUT.POD", &bytes);
    let again = installed_extensions([(&out, pod("OUT.POD"))]);
    let mut theirs = again[0].manifest.clone().unwrap();
    assert_ne!(theirs.settings, m.settings);
    theirs.settings = m.settings.clone();
    assert_eq!(theirs, m);
    assert_eq!(extension_code(&out, "mtmdrive"), extension_code(&mounts[0], "mtmdrive"));
    let old = export_extension(&mounts[1], "old", records[2].manifest.as_ref().unwrap(), |_| None).unwrap();
    assert_eq!(installed_extensions([(&written("OLD.POD", &old), pod("OLD.POD"))])[0].other_files, 0);
}
