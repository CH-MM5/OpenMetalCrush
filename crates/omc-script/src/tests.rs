use super::*;

fn script(source: &str) -> Script {
    Script::new(source, 1).unwrap()
}

#[test]
fn a_hook_reads_the_block_and_its_settings_and_changes_its_results() {
    let mut s = script(
        "let n = 0;
         export default {
           beforeDrive(wheel, truck, game) { n++; if (!wheel.front && truck.handbrake && game.settings.on) wheel.brake = 1; wheel.torqueScale = n; wheel.force = 9; },
           afterDrive(wheel, truck) { wheel.force = wheel.drive * 0.5; wheel.spin = truck.gearRatio; },
         };",
    );
    assert!(s.has(Stage::BeforeDrive) && s.has(Stage::AfterDrive));
    s.set_settings(r#"{"on":true}"#).unwrap();
    s.block()[slot::WHEEL] = 2.0;
    s.block()[slot::HANDBRAKE] = 1.0;
    s.block()[slot::GEAR_RATIO] = -3.0;
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!((s.block()[slot::BRAKE], s.block()[slot::TORQUE_SCALE], s.block()[slot::FORCE]), (1.0, 1.0, 0.0));
    s.block()[slot::DRIVE] = 400.0;
    s.block()[slot::GRIP_SCALE] = 1.0;
    s.call(Stage::AfterDrive).unwrap();
    assert_eq!((s.block()[slot::FORCE], s.block()[slot::SPIN], s.block()[slot::GRIP_SCALE]), (200.0, -3.0, 1.0));
    // Its variables keep their values.
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::TORQUE_SCALE], 2.0);
}

#[test]
fn after_drive_alone_still_knows_its_wheel() {
    let mut s = script("export default { afterDrive(wheel, truck) { wheel.spin = wheel.index + truck.throttle; } }");
    assert!(!s.has(Stage::BeforeDrive));
    s.block()[slot::WHEEL] = 3.0;
    s.block()[slot::THROTTLE] = 0.5;
    s.call(Stage::AfterDrive).unwrap();
    assert_eq!(s.block()[slot::SPIN], 3.5);
}

#[test]
fn a_failed_call_gives_the_results_back_as_they_were() {
    for (body, said) in [
        ("wheel.brake = 7; throw new Error('no such gear')", "no such gear (MAIN.JS, line 1)"),
        ("wheel.brake = NaN", "it gave a number that cannot be used"),
        ("wheel.brake = 1e300", "it gave a number that cannot be used"),
        ("wheel.brake = 7; for (;;);", "it did not finish in the time it has"),
        ("try { for (;;); } finally { for (;;); }", "it did not finish in the time it has"),
        ("/(a+)+b/.test('a'.repeat(40))", "it did not finish in the time it has"),
        ("const f = () => f() + 1; f()", "Maximum call stack size exceeded (MAIN.JS, line 1)"),
    ] {
        let mut s = script(&format!("export default {{ beforeDrive(wheel) {{ {body} }} }}"));
        s.block()[slot::BRAKE] = 0.25;
        assert_eq!(s.call(Stage::BeforeDrive).unwrap_err(), said, "{body}");
        assert_eq!(s.block()[slot::BRAKE], 0.25, "{body}");
    }
    let mut hog = script("export default { beforeDrive() { const a = []; for (;;) a.push(new Array(1000).fill(1)); } }");
    assert!(hog.call(Stage::BeforeDrive).is_err());
}

#[test]
fn the_box_has_the_language_and_nothing_else() {
    let mut s = script(
        "const gone = ['Date', 'performance', 'fetch', 'setTimeout', 'process', 'require', 'std', 'os', 'print', 'console'].filter((n) => n in globalThis);
         export default { beforeDrive(wheel) { wheel.brake = gone.length; wheel.torqueRpm = Math.random(); } };",
    );
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::BRAKE], 0.0);
    // The host's own start, so two machines draw the same numbers.
    let first = s.block()[slot::TORQUE_RPM];
    assert!((0.0..1.0).contains(&first) && first == 0.6270739405881613);
}

#[test]
fn code_that_cannot_start_says_why() {
    let why = |source: &str| Script::new(source, 1).err().expect("it started");
    assert!(why("export default {").contains("MAIN.JS, line 1"));
    assert_eq!(why("throw new Error('bad day')"), "bad day (MAIN.JS, line 1)");
    assert_eq!(why("const a = 1;"), "MAIN.JS has no default export");
    assert_eq!(why("export default 4;"), "MAIN.JS has no default export");
    assert_eq!(why("export default { beforeDrive: 4 };"), "beforeDrive is not a function");
    assert_eq!(why("export default { tick() {} };"), "this version of the game cannot run tick");
    assert_eq!(why("await new Promise(() => {}); export default {};"), "MAIN.JS must not wait at its top level");
    assert_eq!(why("for (;;); export default {};"), "it did not finish in the time it has");
    assert!(!why("import x from 'fs'; export default {};").is_empty());
    // A chain of small jobs that never ends: none is run.
    assert!(Script::new("const f = () => Promise.resolve().then(f); f(); export default {};", 1).is_ok());
}

#[test]
fn a_script_runs_on_another_thread_than_the_one_that_made_it() {
    // QuickJS limits native stack bytes, not JavaScript recursion depth. Keep this well below the
    // limit on every platform: this test is about moving the runtime, not how deep it can recurse.
    let mut s = script(
        "let calls = 0; const deep = (n) => n ? deep(n - 1) + 1 : 0;
         export default { beforeDrive(w) { w.brake = deep(16) + ++calls; } };",
    );
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::BRAKE], 17.0);
    let mut s = std::thread::spawn(move || {
        s.block()[slot::BRAKE] = 0.0;
        s.call(Stage::BeforeDrive).unwrap();
        s
    })
    .join()
    .unwrap();
    assert_eq!(s.block()[slot::BRAKE], 18.0);
    s.block()[slot::BRAKE] = 0.0;
    s.call(Stage::BeforeDrive).unwrap();
    assert_eq!(s.block()[slot::BRAKE], 19.0);
}

#[test]
fn the_stack_limit_still_applies_after_moving_a_script_to_another_thread() {
    let mut s = script("const f = () => f() + 1; export default { beforeDrive(wheel, truck) { wheel.brake = 7; if (truck.handbrake) f(); } };");
    std::thread::spawn(move || {
        s.call(Stage::BeforeDrive).unwrap();
        assert_eq!(s.block()[slot::BRAKE], 7.0);
        s.block()[slot::BRAKE] = 0.25;
        s.block()[slot::HANDBRAKE] = 1.0;
        assert_eq!(
            s.call(Stage::BeforeDrive).unwrap_err(),
            "Maximum call stack size exceeded (MAIN.JS, line 1)"
        );
        assert_eq!(s.block()[slot::BRAKE], 0.25);
    })
    .join()
    .unwrap();
}
