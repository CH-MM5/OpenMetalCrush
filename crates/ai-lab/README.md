# ai-lab: headless AI racing lab

Runs OpenMetalCrush's race simulation (`omc-sim` + `omc-assets`) with no window, renderer or GPU. It mounts the
MTM2 install and an add-on POD, builds the track, runs the computer trucks, and scores completion and speed.

## Commands

Run from the OpenMetalCrush repository root (`../MTM2` is the default install and `../MTM2/offlineraceabletracks`
the default track folder):

```sh
cargo run --release -p ai-lab -- list
cargo run --release -p ai-lab -- inspect --only ArizonaDreaming
cargo run --release -p ai-lab -- run --single --profiles ai-lab-out/profiles_single.json
cargo run --release -p ai-lab -- run --profiles ai-lab-out/profiles_multi.json
cargo run --release -p ai-lab -- trace --only farmroad129 --truck 0 --max-seconds 200
cargo run --release -p ai-lab -- export --single --profiles ai-lab-out/profiles_single.json --only ArizonaDreaming --out ai-lab-out/arizona_dreaming.json
python3 crates/ai-lab/plot_case.py ai-lab-out/arizona_dreaming.json ai-lab-out/arizona_dreaming_case.html
python3 crates/ai-lab/plot_tuning.py ai-lab-out/profiles_single.json ai-lab-out/profiles_multi.json ai-lab-out/tuning_parameters.html
cargo run --release -p ai-lab -- tune --single --trials 120 --profiles-out ai-lab-out/profiles_single.json
cargo run --release -p ai-lab -- tune --trials 60 --profiles ai-lab-out/profiles_single.json --profiles-out ai-lab-out/profiles_multi.json
cargo run --release -p ai-lab -- report --out ai-lab-out/results_multi.json --history ai-lab-out/history_final.jsonl
python3 crates/ai-lab/make_history.py --out ai-lab-out/history_final.jsonl "baseline multi=ai-lab-out/baseline_multi_final.json" "tuned multi final=ai-lab-out/results_multi.json"
```

`run` writes `ai-lab-out/results.json` and a self-contained dashboard (completion rate, speed in MPH, failure
classes, failure fingerprints, speed vs length, history, per-track table and tiles).

## Tuning model

The tuning lives in `SessionInit.ai_tuning` (`omc-sim/src/cpu_pace.rs`), absent for normal game sessions:

- `segmentPace`: a per-course-segment multiplier on the autopilot target speed (the learned racing line pace).
- pace learning and control figures: floor/drop/gain, slip/yaw/oversteer figures, obstacle avoidance figures.
- `useControl`, `useRecovery`, `usePace` (and `extraDrivers: false`): which computer-driver layers run.

`ai-lab tune` runs parallel batches of rollouts per track, scores completion first and average MPH second, and
mutates both global figures and the per-segment pace profile. Profiles are JSON keyed by track name.

## Telemetry and failure classes

Each failed run is classified from its telemetry: missed checkpoint, missed + rescue, needed rescue, repeated
rescue, stuck/flipped, bypassed gate/lost, slow/timeout, never started. The dashboard groups them so a fix can
target a whole class.
