//! ai-lab: headless computer-truck racing lab for OpenMetalCrush.
//!
//! `ai-lab list` lists the levels inside track PODs.
//! `ai-lab run` mounts each POD over the MTM2 install, builds the track without a window or GPU, runs the race
//! session with every truck on autopilot, and writes JSON results.
//! `ai-lab tune` searches small steering/speed tunings and per-segment pace profiles per track using many rollouts.
//! `ai-lab report` turns JSON results into a self-contained HTML dashboard.
//! `ai-lab trace` / `inspect` show a race timeline and a track's course and checkpoints.

use omc_assets::install::{find_case_insensitive, mount_file, mount_install};
use omc_assets::pod_set::PodSet;
use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_sim::session::Session;
use omc_sim::{SessionInit, StepInput};
use openphotex_sim::mtm2::{hypot2, Mtm2Ground};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

mod report;
mod tuning;

const BIGFOOT: &str = "BIGFOOT.TRK";
pub const FT_S_TO_MPH: f64 = 3600.0 / 5280.0;

#[derive(Clone, Debug)]
pub struct Args {
    pub cmd: String,
    pub install: PathBuf,
    pub tracks: PathBuf,
    pub out: PathBuf,
    pub only: Option<String>,
    pub laps: f64,
    pub max_seconds: f64,
    pub workers: usize,
    pub rules: String,
    pub difficulty: i32,
    pub ai_speed: f64,
    pub single: bool,
    pub trials: usize,
    pub report: Option<PathBuf>,
    pub history: Option<PathBuf>,
    pub truck: usize,
    pub trace_every: f64,
    pub tune: Tuning,
    pub profiles: Option<PathBuf>,
    pub profiles_out: Option<PathBuf>,
    pub seed: u64,
    pub tune_timeout: Option<f64>,
    pub tire_cut: Option<i32>,
    pub suspension: Option<i32>,
    pub transfer: Option<i32>,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            cmd: String::new(),
            install: PathBuf::from("../MTM2"),
            tracks: PathBuf::from("../MTM2/offlineraceabletracks"),
            out: PathBuf::from("ai-lab-out/results.json"),
            only: None,
            laps: 1.0,
            max_seconds: 600.0,
            workers: 0,
            rules: "omtm2".into(),
            difficulty: 2,
            ai_speed: 100.0,
            single: false,
            trials: 60,
            report: Some(PathBuf::from("ai-lab-out/report.html")),
            history: Some(PathBuf::from("ai-lab-out/history.jsonl")),
            truck: 0,
            trace_every: 1.0,
            tune: Tuning::default(),
            profiles: None,
            profiles_out: None,
            seed: 1,
            tune_timeout: None,
            tire_cut: None,
            suspension: None,
            transfer: None,
        }
    }
}

fn parse_args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    a.cmd = it.next().unwrap_or_else(|| "run".into());
    while let Some(k) = it.next() {
        let mut val = |name: &str| it.next().unwrap_or_else(|| panic!("{name} needs a value"));
        match k.as_str() {
            "--install" => a.install = PathBuf::from(val("--install")),
            "--tracks" => a.tracks = PathBuf::from(val("--tracks")),
            "--out" => a.out = PathBuf::from(val("--out")),
            "--only" => a.only = Some(val("--only")),
            "--laps" => a.laps = val("--laps").parse().expect("laps"),
            "--max-seconds" => a.max_seconds = val("--max-seconds").parse().expect("max seconds"),
            "--workers" => a.workers = val("--workers").parse().expect("workers"),
            "--rules" => a.rules = val("--rules"),
            "--difficulty" => a.difficulty = val("--difficulty").parse().expect("difficulty"),
            "--ai-speed" => a.ai_speed = val("--ai-speed").parse().expect("ai speed"),
            "--trials" => a.trials = val("--trials").parse().expect("trials"),
            "--report" => a.report = Some(PathBuf::from(val("--report"))),
            "--history" => a.history = Some(PathBuf::from(val("--history"))),
            "--truck" => a.truck = val("--truck").parse().expect("truck"),
            "--trace-every" => a.trace_every = val("--trace-every").parse().expect("trace every"),
            "--pace" => a.tune.pace_scale = Some(val("--pace").parse().expect("pace")),
            "--pace-floor" => a.tune.pace_floor = Some(val("--pace-floor").parse().expect("pace floor")),
            "--pace-drop" => a.tune.pace_drop = Some(val("--pace-drop").parse().expect("pace drop")),
            "--pace-gain" => a.tune.pace_gain = Some(val("--pace-gain").parse().expect("pace gain")),
            "--avoid-steer" => a.tune.avoid_steer = Some(val("--avoid-steer").parse().expect("avoid steer")),
            "--avoid-look" => a.tune.avoid_look_s = Some(val("--avoid-look").parse().expect("avoid look")),
            "--avoid-margin" => a.tune.avoid_margin_ft = Some(val("--avoid-margin").parse().expect("avoid margin")),
            "--no-pace-learn" => a.tune.pace_learn = Some(false),
            "--no-extra" => a.tune.extra_drivers = Some(false),
            "--no-control" => { a.tune.extra_drivers = Some(true); a.tune.use_control = Some(false); }
            "--no-recovery" => { a.tune.extra_drivers = Some(true); a.tune.use_recovery = Some(false); }
            "--no-pace" => { a.tune.extra_drivers = Some(true); a.tune.use_pace = Some(false); }
            "--profiles" => a.profiles = Some(PathBuf::from(val("--profiles"))),
            "--profiles-out" => a.profiles_out = Some(PathBuf::from(val("--profiles-out"))),
            "--seed" => a.seed = val("--seed").parse().expect("seed"),
            "--tune-timeout" => a.tune_timeout = Some(val("--tune-timeout").parse().expect("tune timeout")),
            "--tire-cut" => a.tire_cut = Some(val("--tire-cut").parse().expect("tire cut")),
            "--suspension" => a.suspension = Some(val("--suspension").parse().expect("suspension")),
            "--transfer" => a.transfer = Some(val("--transfer").parse().expect("transfer")),
            "--single" => a.single = true,
            other => panic!("unknown option {other}"),
        }
    }
    a
}

pub type Tuning = omc_sim::cpu_pace::AiTuning;

/// Put a tuning into a session init.
pub fn apply_tuning(init: &mut SessionInit, t: &Tuning) {
    init.ai_tuning = Some(t.clone());
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Profiles {
    /// Track name (pod/level) to tuning. A JSON object keyed by track name also loads.
    #[serde(default)]
    pub profiles: BTreeMap<String, Tuning>,
}

pub fn load_profiles(path: &Path) -> Profiles {
    let Ok(text) = std::fs::read_to_string(path) else { return Profiles::default() };
    if let Ok(p) = serde_json::from_str::<Profiles>(&text) {
        if !p.profiles.is_empty() {
            return p;
        }
    }
    if let Ok(map) = serde_json::from_str::<BTreeMap<String, Tuning>>(&text) {
        return Profiles { profiles: map };
    }
    Profiles::default()
}

/// Levels (`WORLD\*.SIT/SI2/SI3`, not nested) named by an archive.
fn levels_of(entries: &[openphotex::pod::PodEntry]) -> Vec<String> {
    let mut out = Vec::new();
    for e in entries {
        let n = e.name.replace('/', "\\");
        let u = n.to_uppercase();
        if u.starts_with("WORLD\\") && !u[6..].contains('\\') && [".SIT", ".SI2", ".SI3"].iter().any(|x| u.ends_with(x)) && !out.contains(&n) {
            out.push(n);
        }
    }
    out.sort();
    out
}

fn pods_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pod")))
        .collect();
    v.sort();
    v
}

/// The install's mounts plus the add-on POD first, as the POD manager mounts one.
fn mounted_with(install_folder: &Path, pod: &Path) -> Result<(PodSet, Vec<String>), String> {
    let install = mount_install(install_folder).map_err(|e| format!("install: {e}"))?;
    let name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let addon = mount_file(pod, &name).map_err(|e| format!("{name}: {e}"))?;
    let levels = levels_of(&addon.archive.entries);
    let mut mounts = vec![addon];
    for key in &install.ini.keys {
        if let Some(path) = find_case_insensitive(&install.folder, key) {
            if let Ok(m) = mount_file(&path, key) {
                mounts.push(m);
            }
        }
    }
    Ok((PodSet::new(mounts), levels))
}

pub fn only_matches(name: &str, only: &Option<String>) -> bool {
    match only {
        None => true,
        Some(o) => o.split(',').any(|w| !w.trim().is_empty() && name.to_lowercase().contains(&w.trim().to_lowercase())),
    }
}

pub fn track_key(pod: &Path, level: &str) -> String {
    let pod_name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = pod_name.trim_end_matches(".pod").trim_end_matches(".POD");
    format!("{}/{}", stem, level.rsplit('\\').next().unwrap_or(level))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TruckRun {
    pub finished: bool,
    pub race_time: f64,
    pub best_lap: f64,
    pub laps: u32,
    pub top_mph: f64,
    pub avg_mph: f64,
    pub missed_events: u32,
    pub heli_events: u32,
    pub heli_s: f64,
    pub stuck_s: f64,
    pub air_s: f64,
    pub rescued: u32,
    pub wraps: u32,
    pub distance_ft: f64,
    pub final_checkpoint: usize,
    pub final_segment: usize,
    pub final_speed_mph: f64,
    pub final_missed: bool,
    pub out_of_race: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct TrackResult {
    pub track: String,
    pub pod: String,
    pub status: String,
    pub error: Option<String>,
    pub course_ft: f64,
    pub checkpoints: usize,
    pub segments: usize,
    pub laps: f64,
    pub trucks: usize,
    pub finished_count: usize,
    /// Truck 0: the AI truck the score is about.
    pub truck: TruckRun,
    pub all: Vec<TruckRun>,
    pub build_ms: f64,
    pub sim_ms: f64,
    pub steps: u64,
    /// Failure label for the analysis (empty when finished).
    pub failure: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RunMeta {
    pub label: String,
    pub ai_speed: f64,
    pub rules: String,
    pub difficulty: i32,
    pub max_seconds: f64,
    pub laps: f64,
    pub tuning: Tuning,
    pub timestamp: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunFile {
    pub meta: RunMeta,
    pub results: Vec<TrackResult>,
    /// Aggregate: completion rate and mean speed in MPH over finished tracks.
    pub completion_rate: f64,
    pub mean_mph: f64,
    pub median_mph: f64,
    pub finished: usize,
    #[serde(default)]
    pub all_finished_avg: f64,
}

pub fn course_length_ft(course: &[openphotex_sim::mtm2::CourseSegment]) -> f64 {
    use openphotex_sim::mtm2::CourseSegment::*;
    course
        .iter()
        .map(|s| match s {
            Straight(st) => {
                let dx = st.end[0] - st.start[0];
                let dy = st.end[1] - st.start[1];
                let dz = st.end[2] - st.start[2];
                (dx * dx + dy * dy + dz * dz).sqrt()
            }
            Arc(a) => {
                let mut span = (a.exit_angle - a.entry_angle) % (std::f64::consts::PI * 2.0);
                if span > std::f64::consts::PI {
                    span -= std::f64::consts::PI * 2.0;
                }
                if span < -std::f64::consts::PI {
                    span += std::f64::consts::PI * 2.0;
                }
                a.radius * span.abs()
            }
        })
        .sum()
}

pub fn world_speed_ft_s(s: &openphotex_sim::mtm2::Mtm2TruckState) -> f64 {
    let (m, b) = (&s.matrix, &s.bvel);
    let vx = m[0] * b[0] + m[1] * b[1] + m[2] * b[2];
    let vz = m[6] * b[0] + m[7] * b[1] + m[8] * b[2];
    hypot2(vx, vz)
}

/// A built track's init template, reused across tuning trials.
pub struct TrackTemplate {
    pub track: String,
    pub pod: String,
    pub init: SessionInit,
    pub course_ft: f64,
    pub segments: usize,
    pub checkpoints: usize,
    pub build_ms: f64,
}

pub fn build_template(args: &Args, pod: &Path, level: &str) -> Result<TrackTemplate, String> {
    let t0 = std::time::Instant::now();
    let pod_name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (vfs, _) = mounted_with(&args.install, pod)?;
    let opts = BuildOptions { truck_files: vec![BIGFOOT.into()], ..Default::default() };
    let build = build_track(&vfs, level, &opts).map_err(|e| format!("build: {e}"))?;
    let io = InitOptions { laps: args.laps, autopilot: true, ai_speed: args.ai_speed, ..Default::default() };
    let mut init = session_init(&build, &args.rules, args.difficulty, &io)?;
    if init.trucks.is_empty() {
        return Err("no start grid".into());
    }
    if args.tire_cut.is_some() || args.suspension.is_some() || args.transfer.is_some() {
        let mut setup = serde_json::Map::new();
        if let Some(v) = args.tire_cut { setup.insert("tireCut".into(), serde_json::json!(v)); }
        if let Some(v) = args.suspension { setup.insert("suspension".into(), serde_json::json!(v)); }
        if let Some(v) = args.transfer { setup.insert("transferSetting".into(), serde_json::json!(v)); }
        let setup: omc_sim::init::TruckSetupInit = serde_json::from_value(serde_json::Value::Object(setup)).map_err(|e| format!("setup: {e}"))?;
        for t in init.trucks.iter_mut() {
            t.setup = Some(setup.clone());
        }
    }
    let segments = build.sim.course.len().max(1);
    let checkpoints = init.race.as_ref().map_or(0, |r| r.checkpoints.len()).max(1);
    // The true built course length (arcs included) comes from a Session; build once quickly.
    let mut probe = init.clone();
    if args.single && probe.trucks.len() > 1 {
        probe.trucks.truncate(1);
    }
    let course_ft = Session::new(probe).map(|s| course_length_ft(&s.world.course)).unwrap_or(0.0);
    Ok(TrackTemplate {
        track: track_key(pod, level),
        pod: pod_name,
        init,
        course_ft,
        segments,
        checkpoints,
        build_ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

pub struct SimResult {
    pub stats: Vec<TruckRun>,
    pub course_ft: f64,
    pub steps: u64,
    pub sim_ms: f64,
    pub n: usize,
    pub clock: f64,
    pub progress: Vec<f64>,
    pub final_progress: Vec<f64>,
    /// Truck 0: time spent per course segment.
    pub seg_time: Vec<f64>,
    /// Truck 0: incidents counted per segment (missed, heli, stuck, air).
    pub seg_bad: Vec<f64>,
}

/// Run one built session to finish or timeout, collecting per-truck telemetry.
pub fn simulate(init: SessionInit, max_seconds: f64, stop_after: Option<f64>) -> Result<SimResult, String> {
    let mut s = Session::new(init).map_err(|e| format!("session: {e}"))?;
    let n = s.trucks.len();
    let course_ft = course_length_ft(&s.world.course);
    let nseg = s.world.course.len();
    let n_cp = s.race.as_ref().map_or(1, |r| r.checkpoints.len().max(1));
    let race_laps = s.race.as_ref().map_or(1, |r| r.laps.max(1)) as f64;
    let mut stats: Vec<TruckRun> = vec![TruckRun::default(); n];
    let mut progress = vec![0.0f64; n];
    let mut max_progress = vec![0.0f64; n];
    let mut prev_missed = vec![false; n];
    let mut prev_heli = vec![false; n];
    let mut prev_pos: Vec<[f64; 2]> = s.trucks.iter().map(|t| [t.state.pos[0], t.state.pos[2]]).collect();
    let mut seg_time = vec![0.0f64; nseg];
    let mut seg_bad = vec![0.0f64; nseg];
    let mut input = StepInput::default();
    let mut steps = 0u64;
    let mut sim_ms = 0.0;
    let mut clock = 0.0f64;
    loop {
        let t0 = std::time::Instant::now();
        s.step(&mut input);
        sim_ms += t0.elapsed().as_secs_f64() * 1000.0;
        steps += 1;
        let Some(view) = s.race_view() else { break };
        clock = view.clock;
        if view.started {
            let dt = s.world.step;
            let race_snapshot: Vec<(f64, u32, usize)> = s
                .race
                .as_ref()
                .map(|r| r.trucks.iter().map(|rt| (rt.passed as f64 + rt.progress, rt.laps, rt.checkpoint)).collect())
                .unwrap_or_default();
            for i in 0..n {
                let t = &s.trucks[i];
                let v = world_speed_ft_s(&t.state);
                let mph = v * FT_S_TO_MPH;
                let st = &mut stats[i];
                if mph > st.top_mph {
                    st.top_mph = mph;
                }
                let [px, pz] = prev_pos[i];
                st.distance_ft += hypot2(t.state.pos[0] - px, t.state.pos[2] - pz);
                prev_pos[i] = [t.state.pos[0], t.state.pos[2]];
                if let Some(&(p, _laps, _cp)) = race_snapshot.get(i) {
                    let frac = (p / (n_cp as f64 * race_laps)).min(1.0);
                    progress[i] = frac;
                    if frac > max_progress[i] {
                        max_progress[i] = frac;
                    }
                }
                let vt = &view.trucks[i];
                if vt.finished || vt.out_of_race {
                    if vt.finished {
                        max_progress[i] = 1.0;
                    }
                    continue;
                }
                if vt.missed && !prev_missed[i] {
                    st.missed_events += 1;
                    if i == 0 && t.state.ap.segment < nseg {
                        seg_bad[t.state.ap.segment] += 1.0;
                    }
                }
                prev_missed[i] = vt.missed;
                let heli = t.state.heli_timer > 0.0 || t.in_flight();
                if heli && !prev_heli[i] {
                    st.heli_events += 1;
                    if i == 0 && t.state.ap.segment < nseg {
                        seg_bad[t.state.ap.segment] += 3.0;
                    }
                }
                if heli {
                    st.heli_s += dt;
                }
                prev_heli[i] = heli;
                if v < 5.0 && !heli {
                    st.stuck_s += dt;
                    if i == 0 && t.state.ap.segment < nseg {
                        seg_bad[t.state.ap.segment] += dt * 0.05;
                    }
                }
                if t.state.tires.iter().filter(|w| w.on_ground).count() == 0 {
                    st.air_s += dt;
                }
                if i == 0 && t.state.ap.segment < nseg {
                    seg_time[t.state.ap.segment] += dt;
                }
            }
        }
        if view.started {
            let all_done = view.trucks.iter().all(|t| t.finished || t.out_of_race);
            if all_done || view.clock >= max_seconds {
                break;
            }
            if let Some(limit) = stop_after {
                if view.clock > limit {
                    break;
                }
            }
        }
        if steps > 60 * 60 * 30 {
            break;
        }
    }
    let Some(view) = s.race_view() else { return Err("no race view".into()) };
    for i in 0..n {
        let vt = &view.trucks[i];
        let st = &mut stats[i];
        st.finished = vt.finished;
        st.race_time = vt.race_time;
        st.best_lap = vt.best;
        st.laps = vt.laps;
        st.final_checkpoint = vt.checkpoint;
        st.final_segment = s.trucks[i].state.ap.segment;
        st.final_speed_mph = world_speed_ft_s(&s.trucks[i].state) * FT_S_TO_MPH;
        st.final_missed = vt.missed;
        st.out_of_race = vt.out_of_race;
        st.rescued = s.trucks[i].rescued;
        st.wraps = s.trucks[i].wraps;
        let time = if vt.finished && vt.best > 0.0 {
            vt.best
        } else if vt.finished && vt.race_time > 0.0 {
            vt.race_time
        } else {
            view.clock
        };
        st.avg_mph = if time > 0.0 && course_ft > 0.0 { (course_ft / time) * FT_S_TO_MPH } else { 0.0 };
        if vt.finished && st.laps > 1 && vt.race_time > 0.0 {
            st.avg_mph = (course_ft * st.laps as f64 / vt.race_time) * FT_S_TO_MPH;
        }
        if vt.finished {
            max_progress[i] = 1.0;
            progress[i] = 1.0;
        }
    }
    Ok(SimResult {
        stats,
        course_ft,
        steps,
        sim_ms,
        n: n.max(1),
        clock,
        progress: max_progress,
        final_progress: progress,
        seg_time,
        seg_bad,
    })
}

/// Classify a failed truck from its telemetry.
pub fn classify(t: &TruckRun, finished: bool, course_ft: f64) -> String {
    if finished {
        return String::new();
    }
    if t.final_missed || t.missed_events > 0 {
        if t.stuck_s > 40.0 {
            return "missed + stuck".into();
        }
        if t.heli_events > 0 {
            return "missed + rescue".into();
        }
        return "missed checkpoint".into();
    }
    if t.heli_events > 2 {
        return "repeated rescue (falls/stuck)".into();
    }
    if t.heli_events > 0 {
        return "needed rescue".into();
    }
    if t.stuck_s > 30.0 {
        return "stuck / flipped".into();
    }
    if course_ft > 0.0 && t.distance_ft > course_ft * 1.4 {
        return "bypassed gate / lost".into();
    }
    if t.top_mph < 20.0 {
        return "never started / flipped at start".into();
    }
    "slow / timeout".into()
}

pub fn result_from_sim(tmpl: &TrackTemplate, tuning: &Tuning, args: &Args, sim: std::result::Result<SimResult, String>, wall_ms: f64) -> TrackResult {
    let mut res = TrackResult {
        track: tmpl.track.clone(),
        pod: tmpl.pod.clone(),
        laps: args.laps,
        course_ft: tmpl.course_ft,
        checkpoints: tmpl.checkpoints,
        segments: tmpl.segments,
        ..Default::default()
    };
    match sim {
        Ok(sr) => {
            res.build_ms = tmpl.build_ms;
            res.sim_ms = wall_ms;
            res.steps = sr.steps;
            res.trucks = sr.n;
            res.finished_count = sr.stats.iter().filter(|t| t.finished).count();
            res.truck = sr.stats.first().cloned().unwrap_or_default();
            res.all = sr.stats;
            res.status = if res.truck.finished { "finished".into() } else { "timeout".into() };
            res.failure = classify(&res.truck, res.truck.finished, res.course_ft);
        }
        Err(e) => {
            res.status = "error".into();
            res.error = Some(e);
            res.failure = "runtime error".into();
        }
    }
    let _ = tuning;
    res
}

fn run_track(args: &Args, pod: &Path, level: &str, profiles: &Profiles) -> TrackResult {
    let pod_name = pod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let key = track_key(pod, level);
    let tmpl = match build_template(args, pod, level) {
        Ok(t) => t,
        Err(e) => {
            return TrackResult {
                track: key,
                pod: pod_name,
                status: "error".into(),
                error: Some(e),
                failure: "load error".into(),
                laps: args.laps,
                ..Default::default()
            }
        }
    };
    let tuning = profiles.profiles.get(&tmpl.track).cloned().unwrap_or_else(|| args.tune.clone());
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, &tuning);
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    let t_sim = std::time::Instant::now();
    let sim = simulate(init, args.max_seconds, None);
    let wall_ms = t_sim.elapsed().as_secs_f64() * 1000.0;
    result_from_sim(&tmpl, &tuning, args, sim, wall_ms)
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn median(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = s.len();
    if n % 2 == 1 { s[n / 2] } else { (s[n / 2 - 1] + s[n / 2]) / 2.0 }
}

pub fn summarize(meta: RunMeta, results: Vec<TrackResult>) -> RunFile {
    let finished: Vec<f64> = results.iter().filter(|r| r.status == "finished").map(|r| r.truck.avg_mph).filter(|x| *x > 0.0).collect();
    let n = results.len();
    let fin = results.iter().filter(|r| r.status == "finished").count();
    let all_frac = mean(&results.iter().map(|r| if r.trucks > 0 { r.finished_count as f64 / r.trucks as f64 } else { 0.0 }).collect::<Vec<_>>());
    RunFile {
        meta,
        completion_rate: if n > 0 { fin as f64 / n as f64 } else { 0.0 },
        mean_mph: mean(&finished),
        median_mph: median(&finished),
        finished: fin,
        results,
        all_finished_avg: all_frac,
    }
}

pub fn now_stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    secs.to_string()
}

pub fn selected_jobs(args: &Args) -> Vec<(PathBuf, String, String)> {
    let mut jobs = Vec::new();
    for pod in pods_in(&args.tracks) {
        let name = pod.file_name().unwrap().to_string_lossy().into_owned();
        let key_stem = name.trim_end_matches(".pod").trim_end_matches(".POD");
        if !only_matches(key_stem, &args.only) && !only_matches(&name, &args.only) {
            continue;
        }
        let Ok(m) = mount_file(&pod, &name) else { continue };
        let levels = levels_of(&m.archive.entries);
        for l in levels {
            let key = track_key(&pod, &l);
            if only_matches(&key, &args.only) {
                jobs.push((pod.clone(), l, key));
            }
        }
    }
    jobs
}

fn write_history(path: Option<&Path>, out: &RunFile) {
    let Some(h) = path else { return };
    // Only whole-track-set runs go in the progression history, not one-track experiments.
    if out.results.len() < 50 {
        return;
    }
    if let Some(parent) = h.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(h) {
        let line = serde_json::json!({
            "label": out.meta.label, "timestamp": out.meta.timestamp, "rules": out.meta.rules,
            "difficulty": out.meta.difficulty, "ai_speed": out.meta.ai_speed, "laps": out.meta.laps,
            "tuning": out.meta.tuning, "completion_rate": out.completion_rate, "mean_mph": out.mean_mph,
            "median_mph": out.median_mph, "finished": out.finished, "total": out.results.len(),
        });
        let _ = writeln!(f, "{}", line);
    }
}

/// Build one track and return its session (used by trace).
fn open_session(args: &Args, pod: &Path, level: &str) -> Result<(Session, f64), String> {
    let tmpl = build_template(args, pod, level)?;
    let tuning = args
        .profiles
        .as_ref()
        .map(|p| load_profiles(p))
        .and_then(|p| p.profiles.get(&tmpl.track).cloned())
        .unwrap_or_else(|| args.tune.clone());
    let mut init = tmpl.init;
    apply_tuning(&mut init, &tuning);
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    let s = Session::new(init).map_err(|e| format!("session: {e}"))?;
    let len = course_length_ft(&s.world.course);
    Ok((s, len))
}

fn first_matching_pod(args: &Args) -> (PathBuf, String, String) {
    let only = args.only.clone().unwrap_or_else(|| panic!("needs --only <pod substring>"));
    let sub = only.split(',').next().unwrap_or("").trim().to_lowercase();
    let pod = pods_in(&args.tracks)
        .into_iter()
        .find(|p| p.file_name().unwrap().to_string_lossy().to_lowercase().contains(&sub))
        .expect("a matching pod");
    let name = pod.file_name().unwrap().to_string_lossy().into_owned();
    let m = mount_file(&pod, &name).expect("pod");
    let level = levels_of(&m.archive.entries).into_iter().next().expect("a level");
    (pod, level, name)
}

fn trace_track(args: &Args) {
    let (pod, level, name) = first_matching_pod(args);
    let (mut s, len) = open_session(args, &pod, &level).expect("session");
    let truck = args.truck.min(s.trucks.len().saturating_sub(1));
    let n_cp = s.race.as_ref().map_or(0, |r| r.checkpoints.len());
    eprintln!("trace {} {} len={:.0}ft trucks={} checkpoints={} truck={}", name, level, len, s.trucks.len(), n_cp, truck);
    let mut input = StepInput::default();
    let mut prev_seg = usize::MAX;
    let mut prev_cp = usize::MAX;
    let mut prev_missed = false;
    let mut prev_heli = false;
    let mut next_print = 0.0f64;
    loop {
        s.step(&mut input);
        let Some(view) = s.race_view() else { break };
        let t = &s.trucks[truck];
        let vt = &view.trucks[truck];
        let st = &t.state;
        let mph = world_speed_ft_s(st) * FT_S_TO_MPH;
        let heading = omc_sim::cpu_pace::segment_heading(s.world.course.get(st.ap.segment), &st.pos);
        let herr = heading.map(|h| omc_sim::cpu_pace::wrap_pi(h - st.euler[2]) * 180.0 / std::f64::consts::PI).unwrap_or(0.0);
        let heli = st.heli_timer > 0.0 || t.in_flight();
        if view.started && (vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp || st.ap.segment != prev_seg) {
            if vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp {
                eprintln!(
                    "  * t={:6.1} seg={:3} cp={:2} missed={} heli={} pos=({:.0},{:.0},{:.0}) v={:.1}mph",
                    view.clock, st.ap.segment, vt.checkpoint + 1, vt.missed, heli, st.pos[0], st.pos[1], st.pos[2], mph
                );
            }
            prev_seg = st.ap.segment;
            prev_cp = vt.checkpoint;
            prev_missed = vt.missed;
            prev_heli = heli;
        }
        if view.started && view.clock >= next_print {
            next_print += args.trace_every;
            let c = &st.controls;
            let (cpdist, cptxt) = s.race.as_ref().and_then(|r| r.checkpoints.get(vt.checkpoint)).map_or((0.0, String::new()), |cp| {
                let dx = cp.gate.pos[0] - st.pos[0];
                let dz = cp.gate.pos[2] - st.pos[2];
                (hypot2(dx, dz), format!(" cp@({:.0},{:.0})", cp.gate.pos[0], cp.gate.pos[2]))
            });
            eprintln!(
                "t={:6.1} seg={:3} cp={:2}{} cpdist={:5.0} pos=({:5.0},{:5.0},{:5.0}) v={:5.1} tgt={:5.1} mph | herr={:6.1} xt={:6.1} | steer={:+.2} thr={:.2} brk={:.2}/{:.2} gear={:2} | down={} h={:5.1} place={} laps={} fin={} heli={}",
                view.clock, st.ap.segment, vt.checkpoint + 1, cptxt, cpdist, st.pos[0], st.pos[1], st.pos[2], mph, st.ap.target * FT_S_TO_MPH,
                herr, st.ap.cross_track, c.steer, c.throttle, c.brake_front, c.brake_rear, c.gear,
                st.tires.iter().filter(|w| w.on_ground).count(), st.pos[1], vt.place, vt.laps, vt.finished, heli
            );
        }
        if view.started && (vt.finished || view.clock >= args.max_seconds) {
            eprintln!("END t={:.1} finished={} cp={} laps={} pos=({:.0},{:.0},{:.0}) v={:.1}mph", view.clock, vt.finished, vt.checkpoint + 1, vt.laps, st.pos[0], st.pos[1], st.pos[2], mph);
            break;
        }
        if view.clock >= args.max_seconds + 5.0 {
            break;
        }
    }
}

fn export_track(args: &Args) {
    let (pod, level, name) = first_matching_pod(args);
    let tmpl = build_template(args, &pod, &level).expect("build");
    let tuning = args
        .profiles
        .as_ref()
        .map(|p| load_profiles(p))
        .and_then(|p| p.profiles.get(&tmpl.track).cloned())
        .unwrap_or_else(|| args.tune.clone());
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, &tuning);
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    let mut s = Session::new(init).map_err(|e| format!("session: {e}")).expect("session");
    let mut input = StepInput::default();
    let mut traj = Vec::new();
    let mut events = Vec::new();
    let mut next_t = 0.0f64;
    let mut prev_seg = usize::MAX;
    let mut prev_cp = usize::MAX;
    let mut prev_missed = false;
    let mut prev_heli = false;
    let truck = args.truck.min(s.trucks.len().saturating_sub(1));
    loop {
        s.step(&mut input);
        let Some(view) = s.race_view() else { break };
        let st = &s.trucks[truck].state;
        let vt = &view.trucks[truck];
        let mph = world_speed_ft_s(st) * FT_S_TO_MPH;
        let heli = st.heli_timer > 0.0 || s.trucks[truck].in_flight();
        if view.started && (vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp || st.ap.segment != prev_seg) {
            if vt.missed != prev_missed || heli != prev_heli || vt.checkpoint != prev_cp {
                events.push(serde_json::json!({
                    "t": view.clock, "seg": st.ap.segment, "cp": vt.checkpoint, "missed": vt.missed, "heli": heli,
                    "pos": st.pos, "mph": mph
                }));
            }
            prev_seg = st.ap.segment;
            prev_cp = vt.checkpoint;
            prev_missed = vt.missed;
            prev_heli = heli;
        }
        if view.started && view.clock >= next_t {
            next_t += 0.1;
            traj.push(serde_json::json!({
                "t": view.clock, "pos": st.pos, "mph": mph, "seg": st.ap.segment, "cp": vt.checkpoint,
                "missed": vt.missed, "heli": heli, "finished": vt.finished
            }));
        }
        if view.started && (vt.finished || view.clock >= args.max_seconds) {
            break;
        }
        if view.clock >= args.max_seconds + 5.0 {
            break;
        }
    }
    let course: Vec<serde_json::Value> = s
        .world
        .course
        .iter()
        .enumerate()
        .map(|(i, seg)| match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => serde_json::json!({
                "i": i, "kind": "straight", "start": st.start, "end": st.end, "speed": st.speed, "width": st.track_width
            }),
            openphotex_sim::mtm2::CourseSegment::Arc(a) => serde_json::json!({
                "i": i, "kind": "arc", "centre": a.centre, "radius": a.radius, "entry": a.entry_angle, "exit": a.exit_angle, "speed": a.speed
            }),
        })
        .collect();
    let checkpoints: Vec<serde_json::Value> = s
        .race
        .as_ref()
        .map(|r| {
            r.checkpoints
                .iter()
                .enumerate()
                .map(|(i, cp)| {
                    serde_json::json!({
                        "i": i,
                        "gate_pos": cp.gate.pos, "gate_half": cp.gate.half, "psi": cp.psi,
                        "det_pos": cp.detector.pos, "det_half": cp.detector.half,
                        "center": [cp.gate.pos[0], cp.gate.pos[2]], "half": [cp.gate.half[0], cp.gate.half[2]],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let boxes: Vec<serde_json::Value> = s
        .level_boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let ib = &tmpl.init.boxes.get(i);
            serde_json::json!({
                "i": i, "pos": b.pos, "half": b.half, "matrix": b.matrix, "box_type": b.box_type, "mass": b.mass,
                "dynamic": b.dynamic, "model": ib.and_then(|x| x.model_name.clone()),
                "ghost": ib.map_or(false, |x| x.ghost), "priority": ib.and_then(|x| x.src.priority),
            })
        })
        .collect();
    let out = serde_json::json!({
        "track": tmpl.track, "level": name, "course": course, "checkpoints": checkpoints, "boxes": boxes,
        "trajectory": traj, "events": events, "trucks": s.trucks.len(), "truck": truck,
        "course_ft": tmpl.course_ft, "result": { "status": if traj.last().and_then(|p| p["finished"].as_bool()).unwrap_or(false) { "finished" } else { "timeout" } }
    });
    if let Some(parent) = args.out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&args.out, serde_json::to_string_pretty(&out).unwrap()).expect("write export");
    eprintln!("export: {} ({} course segs, {} boxes, {} traj points) -> {}", tmpl.track, course.len(), boxes.len(), traj.len(), args.out.display());
    let _ = level;
}

fn inspect_track(args: &Args) {
    let (pod, level, name) = first_matching_pod(args);
    let tmpl = build_template(args, &pod, &level).expect("build");
    let mut init = tmpl.init.clone();
    apply_tuning(&mut init, &args.tune);
    if args.single && init.trucks.len() > 1 {
        init.trucks.truncate(1);
    }
    let s = Session::new(init).expect("session");
    let len = course_length_ft(&s.world.course);
    if let Some(seg) = s.world.course.get(args.truck) {
        let p = match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => st.start,
            openphotex_sim::mtm2::CourseSegment::Arc(a) => [a.centre[0] + a.entry_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.entry_angle.cos() * a.radius],
        };
        for (i, b) in tmpl.init.boxes.iter().enumerate() {
            if hypot2(b.src.position_ft.unwrap_or([0.0; 3])[0] - p[0], b.src.position_ft.unwrap_or([0.0; 3])[2] - p[2]) < 500.0 {
                println!("  sitbox {i:4} pos={:?} model={:?}", b.src.position_ft, b.model_name);
            }
        }
    }
    println!("{} {} len={:.0}ft trucks={} segments={}", name, level, len, s.trucks.len(), s.world.course.len());
    for (i, seg) in s.world.course.iter().enumerate() {
        match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => {
                let l = ((st.end[0] - st.start[0]).powi(2) + (st.end[2] - st.start[2]).powi(2)).sqrt();
                let mut max_step = 0.0f64;
                let mut max_at = (0.0, 0.0);
                let mut prev_h = s.world.ground.height(st.start[0], st.start[2]);
                let steps = (l / 10.0).ceil().max(1.0) as usize;
                for k in 1..=steps {
                    let u = k as f64 / steps as f64;
                    let (x, z) = (st.start[0] + (st.end[0] - st.start[0]) * u, st.start[2] + (st.end[2] - st.start[2]) * u);
                    let h = s.world.ground.height(x, z);
                    if (h - prev_h).abs() / (l / steps as f64) > max_step {
                        max_step = (h - prev_h).abs() / (l / steps as f64);
                        max_at = (x, z);
                    }
                    prev_h = h;
                }
                println!("seg {i:3} STR {:6.0}ft speed={:5.1}mph width={:.0} dec={:.0} start=({:.0},{:.0}) end=({:.0},{:.0}) maxslope={:.2}@{:.0},{:.0}", l, st.speed * FT_S_TO_MPH, st.track_width, st.dec_point, st.start[0], st.start[2], st.end[0], st.end[2], max_step, max_at.0, max_at.1);
                if args.truck == i && l > 10.0 {
                    let mut htxt = String::new();
                    for k in 0..=8 {
                        let u = k as f64 / 8.0;
                        let (x, z) = (st.start[0] + (st.end[0] - st.start[0]) * u, st.start[2] + (st.end[2] - st.start[2]) * u);
                        htxt.push_str(&format!(" {:.0}ft:{:.0}", u * l, s.world.ground.height(x, z)));
                    }
                    println!("   heights along seg {i}:{htxt}");
                }
            }
            openphotex_sim::mtm2::CourseSegment::Arc(a) => {
                println!("seg {i:3} ARC r={:5.1} speed={:5.1}mph centre=({:.0},{:.0}) bank={:.2}", a.radius, a.speed * FT_S_TO_MPH, a.centre[0], a.centre[2], a.bank);
            }
        }
    }
    if let Some(seg) = s.world.course.get(args.truck) {
        let p = match seg {
            openphotex_sim::mtm2::CourseSegment::Straight(st) => st.start,
            openphotex_sim::mtm2::CourseSegment::Arc(a) => [a.centre[0] + a.entry_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.entry_angle.cos() * a.radius],
        };
        println!("boxes near seg {} start ({:.0},{:.0},{:.0}):", args.truck, p[0], p[1], p[2]);
        for (k, b) in s.level_boxes.iter().enumerate() {
            let d = hypot2(b.pos[0] - p[0], b.pos[2] - p[2]);
            if d < 160.0 {
                println!("  box {:4} type={} mass={:.0} d={:5.0} pos=({:.0},{:.0},{:.0}) half=({:.1},{:.1},{:.1}) dynamic={} x_axis=({:.2},{:.2}) z_axis=({:.2},{:.2})", k, b.box_type, b.mass, d, b.pos[0], b.pos[1], b.pos[2], b.half[0], b.half[1], b.half[2], b.dynamic, b.matrix[0], b.matrix[2], b.matrix[6], b.matrix[8]);
            }
        }
    }
    if let Some(race) = &s.race {
        for (i, cp) in race.checkpoints.iter().enumerate() {
            let p = cp.gate.pos;
            let mut best = (f64::INFINITY, 0usize, 0.0);
            for (k, seg) in s.world.course.iter().enumerate() {
                if let Some(sp) = omc_sim::heli_flight::spot_on_segment(seg, &p) {
                    if sp.u > 0.0001 && sp.u < 0.9999 && sp.distance < best.0 {
                        best = (sp.distance, k, sp.u);
                    }
                }
            }
            let mut best_line = (f64::INFINITY, 0usize);
            for (k, seg) in s.world.course.iter().enumerate() {
                if let Some(sp) = omc_sim::heli_flight::spot_on_segment(seg, &p) {
                    if sp.distance < best_line.0 {
                        best_line = (sp.distance, k);
                    }
                }
            }
            println!(
                "cp {:2} pos=({:6.0},{:5.0},{:6.0}) size=({:.0},{:.0},{:.0}) psi={:5.1}deg nearest_seg={:3} dist={:6.1}ft (interior seg={:3} dist={:6.1}ft) det=({:5.0},{:5.0},{:5.0})",
                i + 1, p[0], p[1], p[2], cp.gate.half[0] * 2.0, cp.gate.half[1] * 2.0, cp.gate.half[2] * 2.0,
                cp.psi.to_degrees(), best_line.1, best_line.0, best.1, best.0,
                cp.detector.half[0] * 2.0, cp.detector.half[1] * 2.0, cp.detector.half[2] * 2.0
            );
        }
    }
}

fn main() {
    let args = parse_args();
    match args.cmd.as_str() {
        "inspect" => inspect_track(&args),
        "export" => export_track(&args),
        "trace" => trace_track(&args),
        "list" => {
            for pod in pods_in(&args.tracks) {
                let name = pod.file_name().unwrap().to_string_lossy().into_owned();
                match mount_file(&pod, &name) {
                    Ok(m) => println!("{name}: {}", levels_of(&m.archive.entries).join(", ")),
                    Err(e) => println!("{name}: ERROR {e}"),
                }
            }
        }
        "run" => {
            let profiles = args.profiles.as_ref().map(|p| load_profiles(p)).unwrap_or_default();
            let jobs = selected_jobs(&args);
            let workers = if args.workers > 0 { args.workers } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) };
            let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().expect("thread pool");
            let done = AtomicUsize::new(0);
            let total = jobs.len();
            eprintln!("ai-lab: {} levels on {} workers ({} profiles)", total, workers, profiles.profiles.len());
            let mut results: Vec<TrackResult> = pool.install(|| {
                use rayon::prelude::*;
                jobs.par_iter()
                    .map(|(pod, level, _key)| {
                        let r = run_track(&args, pod, level, &profiles);
                        let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                        eprintln!(
                            "[{k}/{total}] {:<42} {:<8} {:>6.1} mph {:>7.1}s  {}",
                            r.track, r.status, r.truck.avg_mph, r.truck.race_time,
                            if r.failure.is_empty() { String::new() } else { r.failure.clone() }
                        );
                        r
                    })
                    .collect()
            });
            results.sort_by(|a, b| a.track.cmp(&b.track));
            let label = match args.profiles.as_ref().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                Some(p) => format!("profiled-{}", p),
                None => format!("baseline-{}-d{}{}", args.rules, args.difficulty, if args.single { "-single" } else { "" }),
            };
            let meta = RunMeta {
                label,
                ai_speed: args.ai_speed,
                rules: args.rules.clone(),
                difficulty: args.difficulty,
                max_seconds: args.max_seconds,
                laps: args.laps,
                tuning: args.tune.clone(),
                timestamp: now_stamp(),
            };
            let out = summarize(meta, results);
            if let Some(parent) = args.out.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&args.out, serde_json::to_string_pretty(&out).unwrap()).expect("write results");
            write_history(args.history.as_deref(), &out);
            eprintln!(
                "completion {}/{} ({:.1}%)  mean {:.1} mph  median {:.1} mph  all-trucks {:.1}%",
                out.finished, out.results.len(), out.completion_rate * 100.0, out.mean_mph, out.median_mph, out.all_finished_avg * 100.0
            );
            if let Some(rep) = &args.report {
                report::write_report(&out, rep, args.history.as_deref());
                eprintln!("report: {}", rep.display());
            }
        }
        "report" => {
            let text = std::fs::read_to_string(&args.out).expect("results json");
            let out: RunFile = serde_json::from_str(&text).expect("parse results");
            let rep = args.report.clone().unwrap();
            report::write_report(&out, &rep, args.history.as_deref());
            eprintln!("report: {}", rep.display());
        }
        "tune" => tuning::tune(&args),
        other => panic!("unknown command {other}"),
    }
}
