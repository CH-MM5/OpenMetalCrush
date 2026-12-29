//! A race from the menus, as OpenMTM2's race screen starts one from its params (`src/ui/screens/race.js`: who races
//! by `game/race-setup.js` `raceDrivers` then `seatDrivers`, the weather resolved against the track's mask, the
//! physics by `resolvePhysics`, the player's Garage setup, the computer trucks' AI, a drag weekend's pass in its lanes
//! with its launches), over the same track build and
//! session init as `load.rs`. The archives are mounted once, when the menus open.
//!
//! An extension mode (race.js's `extension`, game/extensions/race-loader.js): resolved for the track, its weather and
//! detail level, the party grid filled (`fillGrid`), its race data prepared with the dialog's picks, its simulation
//! payload handed to the session and, in a room, whether this machine decides it.

use crate::app::Race;
use crate::load::LoadTimes;
use crate::track_scene::{adapt_with_pbr, Look, PbrAdapt};
use omc_assets::pod_set::PodSet;
use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_rules::cameras::Straight;
use omc_rules::catalog::Catalog;
use omc_rules::race_setup::{cpu_names, race_drivers, seat_drivers, DriversInput, Entrant, Opponents};
use omc_rules::settings::{resolve_ai_behaviour, resolve_physics, Settings};
use omc_rules::weather::{allowed_weathers, resolve_weather};
use omc_ui::bitmap::context::RaceRequest;
use std::time::Instant;

/// What the race was built from, for the results.
#[derive(Debug, Clone)]
pub struct Built {
    /// The race's drivers in the session's order (race.js `entrants`: the player first), each with its grid `slot`.
    pub entrants: Vec<Entrant>,
    /// The player's index among `entrants` and the session's trucks (`None` watching); the session drives truck 0.
    pub player_slot: Option<usize>,
    /// The level's own SIT text, for Save race (`trackSit`).
    pub sit_text: Option<String>,
    /// The race's laps as run.
    pub laps: u32,
    /// Whether the ground tiles overlap (the console's `overlap`).
    pub tile_overlap: bool,
    /// Each grid slot's start position, game feet (a network host's start positions, race.js `sendPositions`).
    pub grid: Vec<[f64; 3]>,
    /// A network race's entrants in the session's order, beside `entrants` (race.js `entrants` with `vehicle`,
    /// `remote`, `computer`, `member`).
    pub net: Vec<omc_ui::bitmap::context::NetEntrant>,
    /// The extension mode the race plays and what it draws (`extension`, `extensionDress`), none for the track's race.
    pub mode: Option<(&'static omc_rules::extensions::Manifest, Option<serde_json::Value>)>,
    /// The models of the recorded trucks the ghosts are drawn with, in ghost order: `(truck file, model)`.
    pub ghost_models: Vec<(String, usize)>,
    /// Session truck indexes of the hard ghosts appended after the normal entrants (Mudroom HARD/FIRM races), in ghost order.
    pub ghost_trucks: Vec<usize>,
}

/// Puts the player on an exact recorded grid slot (`slot`) even when fewer entrants fill the grid: the slot's
/// occupant, if any, takes the player's old slot so every entrant keeps its own.
fn place_player_at_slot(seated: &mut [Entrant], slots: usize, slot: usize) {
    if slots == 0 {
        return;
    }
    let Some(me) = seated.iter().position(|e| e.player) else { return };
    let want = slot.min(slots - 1);
    if let Some(other) = seated.iter().enumerate().position(|(i, e)| i != me && e.slot == want) {
        seated[other].slot = seated[me].slot;
    }
    seated[me].slot = want;
}

fn lap(times: &mut LoadTimes, stage: &'static str, since: &mut Instant) {
    let now = Instant::now();
    times.stages.push((stage, (now - *since).as_secs_f64() * 1e3));
    *since = now;
}

/// The `(truck file, driver name)` pairs in a replay text's header, read before its records are parsed.
fn replay_vehicles_header(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = text.lines().map(str::trim).take(64).collect();
    let Some(at) = lines.iter().position(|l| *l == "vehicleCount") else { return Vec::new() };
    let count = lines.get(at + 1).and_then(|c| c.parse::<usize>().ok()).unwrap_or(0).min(32);
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let truck = lines.get(at + 2 + k * 2).copied().unwrap_or("").to_string();
        let driver = lines.get(at + 3 + k * 2).copied().unwrap_or("").to_string();
        if !truck.is_empty() || !driver.is_empty() {
            out.push((truck, driver));
        }
    }
    out
}

/// Builds the race `req` asks for.
/// `tile_overlap`: the ground tiles' overlap set for this race (the console's `overlap`, race.js `params.tileOverlap`).
pub fn build_with(
    vfs: &PodSet, catalog: &Catalog, settings: &Settings, player_name: &str, req: &RaceRequest, random: &mut dyn FnMut() -> f64, tile_overlap: Option<bool>,
) -> Result<(Race, LoadTimes, Built), String> {
    let mut times = LoadTimes::default();
    let mut clock = Instant::now();
    let track = catalog.track(&req.track).ok_or_else(|| format!("{} is not installed.", req.track))?.clone();
    // The extension mode it plays (`resolveRaceExtension`), never in a demo; an extension never runs as free roam.
    let extension = crate::race_mode::resolve(&req.game_mode, &track, req.demo);
    let keeps_race = omc_rules::extensions::race_loader::extension_keeps_race(extension);
    let free_roam = req.free_roam && extension.is_none();
    // Who races: drawn for a full grid, seated once the track says how many slots it has.
    let names = cpu_names(&settings.ai_names.iter().map(|n| Some(n.clone())).collect::<Vec<_>>());
    let opponents = if free_roam { Opponents::Files(Vec::new()) } else { Opponents::Files(req.opponents.clone()) };
    let input = DriversInput { player_truck: &req.truck, trucks: &catalog.trucks, slots: 8, opponents, player_name, spectator: req.spectator || req.demo, names: &names };
    // A drag weekend's pass brings its own two, each in its lane (`params.drag`; a drag strip's grid slot is the lane).
    // A network race's drivers are the session's, this player first, each in its vehicle number's grid slot (race.js
    // `drivers` from `net.entrants`, `slot: d.vehicle - 1`).
    let mut net_entrants: Vec<omc_ui::bitmap::context::NetEntrant> = req.net.as_ref().map(|n| n.entrants.clone()).unwrap_or_default();
    net_entrants.sort_by_key(|e| !e.local);
    let drivers = match (&req.drag, &req.net) {
        (Some(pass), _) => pass.entrants.iter().map(|e| Entrant { name: e.name.clone(), file: e.file.clone(), player: e.player, slot: e.slot }).collect(),
        (None, Some(_)) => net_entrants.iter().map(|e| Entrant { name: e.name.clone(), file: e.file.clone(), player: e.local, slot: (e.vehicle as usize).saturating_sub(1) }).collect(),
        (None, None) => race_drivers(&input, random),
    };
    // A demo's truck is the player's own, driving itself: it keeps the player's name.
    let drivers: Vec<Entrant> = if req.demo { drivers.into_iter().enumerate().map(|(i, mut d)| { if i == 0 { d.name = player_name.into(); } d }).collect() } else { drivers };
    // An extension may lock the weather (`extension.weather`).
    let weather = match (extension.and_then(|e| e.weather), req.weather) {
        (Some(w), _) => w as i32,
        (None, Some(w)) => resolve_weather(w as i32, track.weather_mask),
        (None, None) => {
            let list = allowed_weathers(track.weather_mask);
            list[((random() * list.len() as f64).floor() as usize).min(list.len() - 1)]
        }
    };
    let fallback = "BIGFOOT.TRK".to_string();
    let mut truck_files = vec![fallback.clone()];
    truck_files.extend(drivers.iter().map(|d| d.file.clone()));
    // A ghost race builds each recorded truck's model too, for the ghosts.
    if let Some(g) = &req.ghost {
        for truck in std::iter::once(&g.truck).chain(g.extra.iter().map(|x| &x.truck)) {
            if !truck_files.iter().any(|f| f.eq_ignore_ascii_case(truck)) {
                truck_files.push(truck.clone());
            }
        }
    }
    let sit = track.path.clone();
    // What the track is built with for the port's scenery (race.js `trackVisuals`).
    let visuals = omc_rules::visuals::track_visuals(settings, weather, track.weather_mask);
    let detail_level = extension.and_then(|e| e.detail_level).unwrap_or(settings.detail_level);
    let opts = BuildOptions { truck_files, weather, race_type: req.mode.clone(), detail_level: detail_level as f64, tile_overlap, visuals, hd_texture_limit: settings.texture_size as usize, smooth_tiles: settings.look.as_str() != "classic", waterfalls: settings.cp4_waterfalls, veg_grass: omc_rules::options_lists::grass_level(settings) > 0, original_backdrops: settings.original_backdrops, ..Default::default() };
    let mut build = build_track(vfs, &sit, &opts).map_err(|e| format!("{sit}: {e}"))?;
    // Community Patch 4's 3D cockpits (worker/cockpit3d.js), where the install has them and the Options want them.
    if settings.cockpit3d {
        omc_assets::cockpit3d::add_truck_cockpits(vfs, &mut build.render, &omc_assets::palette::PaletteResolver::new(vfs, "MTM2", None));
    }
    if !build.problems.is_empty() {
        eprintln!("{sit}: {} missing files ({})", build.problems.len(), build.problems.iter().take(6).cloned().collect::<Vec<_>>().join(", "));
    }
    for (stage, ms) in &build.timings {
        times.stages.push((stage, *ms));
    }
    lap(&mut times, "build", &mut clock);

    // Where a party mode sets a truck down: the drivable surface (ground boxes, road and track meshes), not only the
    // terrain (game/spawn-ground.js).
    let sit_slots = build.sim.grid.len();
    let spawn = extension.and_then(|_| crate::combat_layout::spawn_ground(&build));
    // A party mode on a track with fewer start slots than trucks gets a grid round the first (`fillGrid`), set on that
    // ground; a room fills all eight.
    if extension.is_some() {
        use omc_rules::race_setup::{fill_grid, GridSlot};
        let want = if req.net.is_some() { 8 } else { drivers.len().min(8) };
        let grid: Vec<GridSlot> = build.sim.grid.iter().map(|g| GridSlot { pos: g.pos, heading: g.heading, filled: false }).collect();
        let ground = spawn.as_ref().map(|g| move |x: f64, z: f64, r: f64| g.height_at(x, z, Some(r)));
        let height_at = ground.as_ref().map(|g| g as &dyn Fn(f64, f64, f64) -> f64);
        for slot in fill_grid(&grid, want, height_at, None).into_iter().skip(build.sim.grid.len()) {
            build.sim.grid.push(omc_assets::sim_data::GridSlot { file: String::new(), pos: slot.pos, heading: slot.heading });
        }
    }
    // A HARD/FIRM race gives every racer a grid slot by lineup order. If the track has fewer start slots than that order
    // reaches, add rows behind the first slot so every participant has a real, distinct spot.
    if let Some(g) = req.ghost.as_ref().filter(|g| g.hard) {
        let need = (g.live_slot.unwrap_or(0) + 1).max(g.grid_slots.iter().copied().max().map_or(0, |m| m + 1));
        if need > build.sim.grid.len() {
            let slots: Vec<omc_rules::race_setup::GridSlot> = build.sim.grid.iter().map(|s| omc_rules::race_setup::GridSlot { pos: s.pos, heading: s.heading, filled: true }).collect();
            for s in omc_rules::race_setup::fill_grid(&slots, need, None, None).into_iter().skip(build.sim.grid.len()) {
                build.sim.grid.push(omc_assets::sim_data::GridSlot { file: String::new(), pos: s.pos, heading: s.heading });
            }
        }
    }
    let slots = build.sim.grid.len().max(1);
    let place = if req.spectator || req.demo { 0 } else { settings.start_place };
    let mut seated: Vec<Entrant> = if req.drag.is_some() || req.net.is_some() { drivers.into_iter().filter(|e| e.slot < slots).collect() } else { seat_drivers(drivers, slots, random, place) };
    // A HARD/FIRM race starts the live player on their own lineup grid slot. Other ghost races start the player on the
    // recorded human truck's own grid slot (`startSlot` in the conditions).
    if let Some(slot) = req.ghost.as_ref().and_then(|g| g.live_slot) {
        place_player_at_slot(&mut seated, slots, slot);
    } else if let Some(slot) = req.ghost.as_ref().and_then(|g| g.conditions.as_ref()).and_then(|c| c.start_slot()) {
        place_player_at_slot(&mut seated, slots, slot);
    }
    // Who drives each seated truck in the session (none offline).
    let net_seated: Vec<omc_ui::bitmap::context::NetEntrant> = seated.iter().filter_map(|e| net_entrants.iter().find(|n| (n.vehicle as usize).saturating_sub(1) == e.slot).cloned()).collect();
    // The session init makes one truck per grid slot; each slot's vehicle is the driver seated there.
    let slot_files: Vec<String> = (0..slots).map(|s| seated.iter().find(|e| e.slot == s).map_or_else(|| fallback.clone(), |e| e.file.clone())).collect();
    let physics = resolve_physics(settings.physics, Some(&req.truck), Some(&track.game));
    let rules = physics.as_str().to_string();
    let mode = if free_roam { "freeroam".to_string() } else { req.mode.clone() };
    let o = InitOptions {
        vehicles: Some(slot_files),
        fallback_truck: fallback.clone(),
        weather,
        laps: req.laps as f64,
        mode,
        ai_behaviour: resolve_ai_behaviour(settings.ai_behaviour, physics).as_str().to_string(),
        autopilot: false,
        opponent_fps: settings.opponent_fps as f64,
        ai_speed: req.ai_speed.unwrap_or(settings.ai_speed as f64),
        cpr_skill: settings.cpr_skill.as_str().to_string(),
    };
    let mut init = session_init(&build, &rules, req.difficulty as i32, &o)?;
    // Free roam has no race runtime, countdown, lap scoring or finish.
    if free_roam {
        init.race = None;
        init.checkpoint_gates = None;
    }
    if init.trucks.is_empty() {
        return Err(format!("{} has no start grid.", track.name));
    }
    // race.js `trucks: entrants.map(...)`: the trucks in the drivers' order (the player first, the one the session
    // drives as truck 0), each starting from its own grid slot (`grid[e.slot]`, its lane `e.slot`).
    let grid_trucks = std::mem::take(&mut init.trucks);
    let grid: Vec<[f64; 3]> = grid_trucks.iter().map(|t| t.start.pos).collect();
    let grid_starts: Vec<omc_sim::init::StartInit> = grid_trucks.iter().map(|t| t.start.clone()).collect();
    init.trucks = seated.iter().filter_map(|e| grid_trucks.get(e.slot).cloned()).collect();
    if init.trucks.is_empty() {
        init.trucks = grid_trucks.into_iter().take(1).collect();
    }
    let by_slot = seated;
    let player_slot = by_slot.iter().position(|e| e.player);
    let garage_setup = req.setup.as_ref().and_then(|g| serde_json::to_value(g).ok()).and_then(|v| serde_json::from_value::<omc_sim::init::TruckSetupInit>(v).ok());
    for (i, t) in init.trucks.iter_mut().enumerate() {
        t.autopilot = Some(i) != player_slot;
        // A network race: another machine's truck is driven by its updates (worker/sim-worker.js `applyRemote`), and
        // another machine's computer truck is one a CP4 room lets this client drive when its packets stop coming.
        let net = net_seated.get(i);
        let remote = net.is_some_and(|n| !n.owned);
        if remote {
            t.autopilot = false;
            t.remote = true;
            t.remote_computer = net.is_some_and(|n| n.computer);
        }
        // A drag weekend's computer driver: its launch and how deep it stages.
        if let Some(e) = req.drag.as_ref().and_then(|p| p.entrants.iter().find(|e| Some(e.slot) == by_slot.get(i).map(|b| b.slot))) {
            t.lane = Some(e.slot);
            t.launch = e.launch;
            t.stage_depth = e.stage_depth;
        }
        // The player's whole Garage setup (MTM2's, the Evo garage's, the CPR car's), the computer trucks' too
        // (Community Patch 4 2.0.52.4, race.js): the object as OpenMTM2 stores it, read as the session reads it.
        // A network race's other humans bring their own.
        if let (Some(setup), false) = (&garage_setup, remote) {
            t.setup = Some(setup.clone());
        }
    }
    // The extension's race data (`prepareExtensionRace`): its own settings (the owner's in a room), the dialog's picks
    // offline; its simulation payload goes to the session (`init.extension`).
    let ext_race = extension.and_then(|e| {
        let own = omc_rules::extension_settings::settings_for_extension(&settings.extensions, e.id);
        let pick_entrants: Vec<omc_rules::extensions::PickEntrant> = by_slot.iter().map(|d| omc_rules::extensions::PickEntrant { file: d.file.clone(), player: d.player }).collect();
        let picks = if req.net.is_none() { omc_rules::extensions::entrant_team_picks(settings, e.id, &pick_entrants) } else { None };
        let ctx = omc_rules::extensions::race_loader::PrepareCtx { entrants: init.trucks.len(), length: req.laps, settings: &own, picks: picks.as_deref() };
        // Deathmatch's spawn spots on the spawn ground, each truck's start on one by its grid slot.
        if e.id == "deathmatch" {
            let slots: Vec<usize> = by_slot.iter().map(|d| d.slot).collect();
            return Some(Ok(crate::combat_layout::prepare_deathmatch_race(e, &ctx, &build, &mut init, spawn.as_ref(), &slots, &track.race_type, sit_slots)));
        }
        // With the track for the modes that read it (Hockey's rink, Soccer's pitch), and what they change of the race.
        crate::party_layout::prepare(e, &ctx, &build, &mut init, random).transpose()
    });
    let ext_race = ext_race.transpose()?;
    if let Some(x) = &ext_race {
        init.extension = Some(x.simulation.clone());
    }
    // A party mode that does not keep the track's race comes with its runtime (race.js `{ checkpoints: [], laps: 1,
    // mode: "circuit" }`).
    if extension.is_some() && !keeps_race {
        crate::race_mode::own_race(&mut init);
    }
    // A network race: how remote trucks follow their updates, and in a room who decides an extension's state
    // (race.js `net: { policy, authority }`: the owner's machine, the others follow).
    if let Some(n) = &req.net {
        let rooms = n.rooms && n.policy != "cp4";
        let authority = (ext_race.is_some() && rooms).then(|| if n.host { "owner" } else { "follower" }.to_string());
        init.net = Some(omc_sim::init::NetInit { policy: Some(n.policy.clone()), authority });
    }
    // Wheels damage (Options, Game; loader.js `looseWheelsFor`): the mutator's payload. Online, the room's rule (its
    // owner's settings), and only in a room: the classic game's packets (and a CP4 room's) cannot carry wheels.
    let loose = match &req.net {
        Some(n) => match (n.policy != "legacy" && n.policy != "cp4", n.wheels) {
            (true, Some((true, repair_s))) => {
                let mut room = settings.clone();
                room.loose_wheels = true;
                room.crash_damage = true;
                room.loose_wheels_repair_s = repair_s.max(0.0) as u32;
                omc_rules::extensions::loose_wheels_for(&room, extension, physics.as_str(), false)
            }
            _ => None,
        },
        None => omc_rules::extensions::loose_wheels_for(settings, extension, physics.as_str(), false),
    };
    init.loose_wheels = omc_sim::init::LooseWheels(loose.map(|repair_s| serde_json::json!({ "mode": "loose-wheels", "repairS": repair_s })));
    // The settings the session takes (Options: driving, steering, Full Autopilot; `race_settings`).
    crate::race_settings::apply_to_init(&mut init, settings, req.demo, player_slot);
    // A mode's trucks at another size (Tiny trucks; race.js `truckScale`).
    let truck_scale = omc_rules::extensions::extension_truck_scale(extension);
    init.truck_scale = Some(truck_scale);
    let render_index = |file: &str| build.render.trucks.iter().position(|t| t.file.eq_ignore_ascii_case(&omc_assets::truck::truck_key(file)));
    let fallback_index = render_index(&fallback).unwrap_or(0);
    // HARD/FIRM ghost trucks: one extra real session truck per submitted ghost, appended after the normal entrants. The
    // simulation thread drives them from their replays; they use the recorded truck's real model, mass and hull.
    let hard_ghosts: Vec<(String, String)> = req
        .ghost
        .as_ref()
        .filter(|g| g.hard)
        .map(|g| {
            std::iter::once((g.truck.clone(), g.replay_text.as_deref()))
                .chain(g.extra.iter().map(|x| (x.truck.clone(), Some(x.replay_text.as_str()))))
                .map(|(truck, replay)| {
                    let driver = replay
                        .and_then(|text| replay_vehicles_header(text).into_iter().next())
                        .map(|(_, driver)| driver.trim().to_string())
                        .filter(|driver| !driver.is_empty())
                        .unwrap_or_else(|| "Ghost".to_string());
                    (truck, driver)
                })
                .collect()
        })
        .unwrap_or_default();
    let ghost_trucks: Vec<usize> = (init.trucks.len()..init.trucks.len() + hard_ghosts.len()).collect();
    if !hard_ghosts.is_empty() {
        let base = init.trucks[0].clone();
        let grid_slots = req.ghost.as_ref().map(|g| g.grid_slots.clone()).unwrap_or_default();
        for (k, (file, _)) in hard_ghosts.iter().enumerate() {
            let model = omc_assets::session::truck_model_init(&build, file).unwrap_or_else(|| base.truck.clone());
            // The ghost's owner's lineup slot, not the live player's / first slot.
            let slot = grid_slots.get(k).copied().unwrap_or(0);
            let start = grid_starts.get(slot).cloned().unwrap_or_else(|| base.start.clone());
            init.trucks.push(omc_sim::init::TruckInit {
                truck: model,
                start,
                autopilot: false,
                remote: false,
                remote_computer: false,
                lane: None,
                setup: base.setup.clone(),
                stage_depth: None,
                launch: None,
            });
        }
    }
    let normal_models: Vec<usize> = by_slot.iter().take(init.trucks.len() - hard_ghosts.len()).map(|e| render_index(&e.file).unwrap_or(fallback_index)).collect();
    let mut slot_models = normal_models;
    for (file, _) in &hard_ghosts {
        slot_models.push(render_index(file).unwrap_or(fallback_index));
    }
    let straights: Vec<Straight> = init.course.as_ref().map(|c| c.iter().map(|s| Straight { start_ft: s.start_ft, end_ft: s.end_ft }).collect()).unwrap_or_default();
    let line_straights = crate::track_scene::line_straights(init.course.as_deref());
    let checkpoints = init.race.as_ref().map(|r| r.checkpoints.len()).unwrap_or(0);
    let terrain = crate::debug_scene::terrain_of(&init);
    lap(&mut times, "session init", &mut clock);
    let hud_course = crate::race_hud::map_course(&build.sim.course, init.course.as_deref());
    let summit_race = init.race.as_ref().and_then(|r| r.mode.as_deref()) == Some("summit");
    let mut session = omc_sim::Session::new(init).map_err(|e| format!("{sit}: {e}"))?;
    let ghost_firm = req.ghost.as_ref().is_some_and(|g| g.firm);
    for &i in &ghost_trucks {
        if let Some(t) = session.trucks.get_mut(i) {
            t.autopilot = false;
            t.ghost = true;
            t.ghost_rail = true;
            t.ghost_firm = ghost_firm;
            t.collidable = false;
        }
    }
    // The models the session registered as CP4 surface boxes and their mesh (race.js `surfaceBoxes`,
    // `surfaceModelsFromBuild`; CP4 beta 0.54 hotfix 4).
    let surface_boxes = session.surface_box_sources().to_vec();
    let surface_models = omc_assets::surface_models::surface_models_from_build(&build.sim.boxes, &build.sim.collision_soups, &surface_boxes, session.world.world_ft)
        .map(std::sync::Arc::new);
    lap(&mut times, "session", &mut clock);
    let look = if settings.look.as_str() == "classic" { Look::Classic } else { Look::Enhanced };
    // The sky is kept in every weather: the renderer hides it where the weather shows fog alone, and with "Volumetric
    // weather" draws it veiled in every weather (weather-scene.js `skyShown`).
    let pbr_packs = settings.pbr_materials.then(|| {
        let install = crate::game_folder::game_folder(&settings.mounts);
        crate::storage::Storage::new().load_material_packs(settings, &[], Some(&install))
    });
    let pbr_adapt = pbr_packs.as_ref().map(|packs| PbrAdapt { packs, track: Some(&sit) });
    let mut adapted = adapt_with_pbr(&build.render, look, true, settings.reflections, settings.cp4_normal_map_strength, pbr_adapt.as_ref());
    // MTM2's blimp on a Circuit or a Rally at detail 2 or more (race.js `hasBlimp` by the track's type and the stored
    // detail level), unless Options leave it out.
    let blimp = adapted.scene.blimp.is_some() && settings.mtm2_blimp && omc_rules::blimp::has_blimp(settings.detail_level, &track.race_type);
    if !blimp {
        adapted.scene.blimp = None;
    }
    // Options' "Roofed arenas lit as outdoors" (`cp4ShadowShells`, render/sun-shadows.js `enableSunShadows`).
    if !settings.cp4_shadow_shells {
        adapted.scene.shadow_shells.clear();
    }
    // Top-crush cars that dent (race.js `createTrackWorld`'s `crushedCars`).
    let crushed = settings.realistic_crush.then(|| crate::crushed_cars::split_crush_cars(&build.render, &mut adapted.scene, session.world.world_ft)).flatten();
    // The ground in the weather begins in the race's (render/ground-surface.js `set` at the start).
    adapted.scene.ground_weather.weather = weather;
    crate::track_scene::move_tile_stacks(&mut build.render.terrain.atlas.stacks, &mut adapted.scene);
    adapted.scene.weather = crate::weather_art::weather_art(vfs, &build.render, look == Look::Enhanced);
    // The land in "Reflective water" takes each cell's colour from the texture it wears (omc-render water_land.rs).
    if let Some(w) = adapted.scene.water.as_mut() {
        w.land_tones = crate::track_scene::land_tones(&build.render, &build.sim.clr);
        w.detail = crate::track_scene::water_detail(&build.render, &omc_rules::settings::cp4_normals_of(settings));
    }
    // Community Patch 4's waterfalls only while Options' "Waterfalls" is on (the engine's `[Graphics] waterfalls`).
    if !settings.cp4_waterfalls {
        if let Some(w) = adapted.scene.water.as_mut() {
            w.falls = None;
        }
    }
    // Their droplets with Options' "Waterfall droplets" (cp4-falls.js `droplets`).
    if let (true, Some(fs), Some(m)) = (settings.cp4_waterfall_droplets, adapted.scene.water.as_mut().and_then(|w| w.falls.as_mut()), build.render.falls.as_ref()) {
        fs.droplets = m.falls.clone();
    }
    // MTM2's truck reflections in the race's weather (Options, Advanced; render/truck-reflection.js).
    adapted.scene.truck_env = crate::track_scene::truck_env(vfs, weather);
    // 4x4 Evolution's grass by the Evo grass slider and AI life's birds by Options' "Evo AI life".
    let evo = crate::evo_scenery::prepare((&mut build.render.evo_grass, &mut build.render.evo_life, build.render.water_level_ft), &mut adapted.scene, omc_rules::options_lists::grass_level(settings), settings.evo_life, look == Look::Enhanced);
    // With Smooth terrain the ground drawn is not quite the ground driven on (race.js `relief`): made once, here.
    let ground = crate::race_ground::RaceGround::from_build(&build.render, &build.sim).map(std::sync::Arc::new);
    let seats: Vec<_> = crate::race_ground::seats(&build.render, &build.sim).into_iter().map(|s| s.scaled(truck_scale)).collect();
    // A drag race's strip lines (render/drag-beams.js), shown while Options' Drag beam lines is on.
    let ground_at = |x: f64, z: f64| match &ground {
        Some(g) => g.ground_at(x, z),
        None => terrain.as_ref().map(|t| openphotex_sim::mtm2::terrain_height_at(t, x, z)).unwrap_or(0.0),
    };
    // Community Patch 3's racing line (race.js `createRaceLine`), in a race of the menus' (a free roam is neither a
    // Circuit nor a Rally), on the surface models as CP4 beta 0.54 hotfix 4 lays it, else on the drawn ground
    // (`createLineHeights(ground, surfaceSight)`).
    let sight = surface_models.as_deref().map(|m| move |a: [f64; 3], b: [f64; 3]| m.segment_hit(&a, &b));
    let mut heights = omc_rules::surface_models::LineHeights::new(&ground_at, sight.as_ref().map(|f| f as omc_rules::cameras::BlockedFn));
    adapted.scene.lines.extend(crate::track_scene::race_line(settings.race_line && !free_roam, &req.mode, &line_straights, &mut |x, z, c| heights.height(x, z, c)));
    if req.mode == "drag" {
        // On the drawn ground (race.js `createDragBeams(..., ground)`).
        adapted.scene.drag_beams = crate::track_scene::drag_beams_mesh(&build.sim.checkpoints, &ground_at);
        adapted.looks.drag_beams = adapted.scene.drag_beams.is_some();
    }
    lap(&mut times, "scene", &mut clock);
    let names: Vec<String> = by_slot.iter().map(|e| e.name.clone()).chain(hard_ghosts.iter().map(|(_, name)| name.clone())).collect();
    let entrants: Vec<(String, String)> = by_slot.iter().map(|e| (e.file.clone(), e.name.clone())).collect();
    // The announcer and truck voices know the solid ghosts as their recorded drivers, in session-truck order.
    let sound_entrants: Vec<(String, String)> = entrants.iter().cloned().chain(hard_ghosts.iter().cloned()).collect();
    let world_ft = session.world.world_ft;
    let sound = crate::race_audio::prepare(vfs, &build, &sit, weather, &sound_entrants, world_ft);
    let effects = crate::race_effects::prepare(vfs, &build, true);
    let mut replay = crate::replay::race_replay_with_detail(&sit, weather, detail_level as f64, entrants, &build.replay, &build.sim.checkpoints);
    let start_slot = player_slot.and_then(|i| by_slot.get(i)).map(|e| e.slot);
    replay.conditions = Some(omc_rules::race_conditions::RaceConditions::from_settings(settings, physics, req.difficulty, start_slot));
    let name = build.render.track_name.clone().or(build.render.title.clone()).unwrap_or_else(|| track.name.clone());
    let hud = crate::race_hud::HudRace::new(
        crate::hud_art::HudArt::load(vfs, weather, if summit_race { "summit" } else { "circuit" }, Some(&sit)).with_system_font(settings.system_font),
        &hud_course,
        &build.sim.checkpoints,
        build.sim.course_open,
        slot_models.iter().map(|&m| build.render.trucks.get(m).map(|t| t.name.clone()).unwrap_or_default()).collect(),
        world_ft,
    );
    let race = Race {
        name,
        session,
        scene: adapted.scene,
        trucks: adapted.trucks,
        slot_models,
        names,
        sky_average: adapted.sky_average,
        ambience: adapted.ambience.clone(),
        filtered: look == Look::Enhanced,
        crushed,
        terrain,
        ground,
        seats,
        evo_engines: build.render.trucks.iter().map(|t| t.evo_engine.clone()).collect(),
        hood_eyes: build.render.trucks.iter().map(|t| t.driver_head.map(omc_rules::cameras::evo_hood_eye)).collect(),
        straights,
        checkpoints,
        weather,
        world_ft,
        scene_triangles: adapted.triangles,
        replay,
        sound,
        hud,
        looks: adapted.looks,
        effects,
        sky_source: build.render.sky_source.clone(),
        evo,
        collision_boxes: crate::track_scene::collision_boxes(&build.sim),
        sight_boxes: crate::name_sight::sight_boxes(&build.sim),
        mode_dress: None,
        notices: crate::load::truck_notices(&build.render.trucks),
        track_notices: crate::load::track_notices(&build),
        surface_boxes,
        surface_models,
        blimp,
    };
    let sit_text = vfs.read(&sit).ok().flatten().map(|b| openphotex::text::decode_latin1(&b));
    let tile_overlap = build.render.tile_overlap;
    let mode = extension.map(|e| (e, ext_race.map(|x| x.dress)));
    // The recorded trucks of the ghosts (Hall of Fame or Mudroom events) and the model each is drawn with.
    let ghost_models: Vec<(String, usize)> = req
        .ghost
        .as_ref()
        .map(|g| {
            let mut out: Vec<(String, usize)> = Vec::new();
            for truck in std::iter::once(&g.truck).chain(g.extra.iter().map(|x| &x.truck)) {
                if out.iter().any(|(t, _)| t.eq_ignore_ascii_case(truck)) {
                    continue;
                }
                out.push((truck.clone(), render_index(truck).unwrap_or(fallback_index)));
            }
            out
        })
        .unwrap_or_default();
    Ok((race, times, Built { entrants: by_slot, player_slot, sit_text, laps: req.laps, tile_overlap, grid, net: net_seated, mode, ghost_models, ghost_trucks }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::settings::Settings;

    /// A Circuit from the menus on the stock install: the player and the opponents picked, each on a slot of their own.
    #[test]
    fn a_menu_race_on_the_stock_install() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let Ok(install) = omc_assets::install::mount_install(&root.join("mtm2")) else { return };
        let catalog = omc_assets::catalog::build_catalog(&install.pods);
        if catalog.track("TPARK.SIT").is_none() || catalog.truck("BIGFOOT.TRK").is_none() {
            return;
        }
        let opponents: Vec<String> = catalog.trucks.iter().filter(|t| !t.hidden && t.file != "BIGFOOT.TRK" && t.is_mtm()).take(2).map(|t| t.file.clone()).collect();
        let req = RaceRequest {
            track: "TPARK.SIT".into(),
            mode: "circuit".into(),
            laps: 2,
            difficulty: 1,
            opponents: opponents.clone(),
            weather: Some(0),
            free_roam: false,
            truck: "BIGFOOT.TRK".into(),
            setup: Some(omc_rules::profile::default_garage()),
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode: String::new(),
            ghost: None,
            conditions: None,
        };
        let mut s = 7u64;
        let mut random = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        let (race, _, built) = build_with(&install.pods, &catalog, &Settings::default(), "Sam", &req, &mut random, None).unwrap();
        assert_eq!(built.entrants.len(), 1 + opponents.len());
        assert_eq!(race.slot_models.len(), built.entrants.len());
        // The player is the session's truck 0, the one the keys drive (race.js `entrants`), whatever its grid slot.
        let me = built.player_slot.unwrap();
        assert_eq!(me, 0);
        assert!(!race.session.trucks[0].autopilot);
        assert!(race.session.trucks[1..].iter().all(|t| t.autopilot));
        assert_eq!(built.entrants[me].name, "Sam");
        assert_eq!(race.names[me], "Sam");
        let mut slots: Vec<usize> = built.entrants.iter().map(|e| e.slot).collect();
        slots.sort();
        assert_eq!(slots, (0..built.entrants.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_hard_race_appends_real_ghost_trucks_on_lineup_grid_slots() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let Ok(install) = omc_assets::install::mount_install(&root.join("mtm2")) else { return };
        let catalog = omc_assets::catalog::build_catalog(&install.pods);
        if catalog.track("TPARK.SIT").is_none() || catalog.truck("BIGFOOT.TRK").is_none() || catalog.truck("CRUSHER.TRK").is_none() {
            return;
        }
        let req = RaceRequest {
            track: "TPARK.SIT".into(),
            mode: "circuit".into(),
            laps: 1,
            difficulty: 1,
            opponents: Vec::new(),
            weather: Some(0),
            free_roam: false,
            truck: "BIGFOOT.TRK".into(),
            setup: Some(omc_rules::profile::default_garage()),
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode: String::new(),
            ghost: Some(omc_ui::bitmap::context::GhostRaceParams {
                replay_id: String::new(),
                truck: "BIGFOOT.TRK".into(),
                conditions: None,
                replay_text: Some("demoLevel\r\ntpark.sit\r\nweather\r\n0\r\nvehicleCount\r\n1\r\nBIGFOOT.TRK\r\nHost Racer\r\ndetailLevel\r\n2\r\n".into()),
                extra: vec![omc_ui::bitmap::context::GhostRaceRun { truck: "CRUSHER.TRK".into(), replay_text: "demoLevel\r\ntpark.sit\r\nweather\r\n0\r\nvehicleCount\r\n1\r\nCRUSHER.TRK\r\nGuest Racer\r\ndetailLevel\r\n2\r\n".into() }],
                hard: true,
                firm: false,
                elastic: false,
                live_slot: Some(1),
                grid_slots: vec![0, 2],
            }),
            conditions: None,
        };
        let mut s = 7u64;
        let mut random = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        let (race, _, built) = build_with(&install.pods, &catalog, &Settings::default(), "Sam", &req, &mut random, None).unwrap();
        assert_eq!(built.entrants.len(), 1);
        assert_eq!(built.ghost_trucks.len(), 2, "primary + extra hard ghosts");
        assert_eq!(race.session.trucks.len(), 3, "one live truck and two appended ghost trucks");
        assert_eq!(race.slot_models.len(), race.names.len(), "rendering arrays cover every session truck");
        assert_eq!(race.slot_models.len(), 3);
        assert_eq!(race.names, ["Sam", "Host Racer", "Guest Racer"], "hard ghosts use their recorded driver names");
        let spoken: Vec<&str> = race.sound.drivers.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(spoken, ["Sam", "Host Racer", "Guest Racer"], "commentary has a driver entry for every ghost truck");
        assert_eq!(race.sound.drivers.len(), 3, "its truck voices cover the ghosts too");
        for &i in &built.ghost_trucks {
            assert!(race.session.trucks[i].ghost);
            assert!(!race.session.trucks[i].autopilot);
            assert!(!race.session.trucks[i].collidable, "a hard ghost is off until the sim arms it clear of the player");
        }
        assert!(!race.session.trucks[0].ghost);
        assert!(race.session.trucks[0].collidable);
        // HARD/FIRM racers sit on their lineup grid slots: the second live racer (slot 1) starts on slot 1, the host
        // ghost on slot 0 and the next ghost on slot 2, so they do not overlap at the beginning.
        let starts: Vec<[f64; 3]> = race.session.trucks.iter().map(|t| t.state.pos).collect();
        let near = |a: [f64; 3], b: [f64; 3]| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() < 0.01;
        assert!(near(starts[0], built.grid[1]), "live player on its lineup slot 1");
        assert!(near(starts[1], built.grid[0]), "first ghost on its owner's slot 0");
        assert!(near(starts[2], built.grid[2]), "second ghost on its owner's slot 2");
        for i in 0..starts.len() {
            for j in i + 1..starts.len() {
                let d = ((starts[i][0] - starts[j][0]).powi(2) + (starts[i][2] - starts[j][2]).powi(2)).sqrt();
                assert!(d > 4.0, "solid ghost trucks {} and {} share a grid spot ({:?} vs {:?})", i, j, starts[i], starts[j]);
            }
        }
    }

    /// A ghost race gives the player the recorded grid slot directly, even when the field has fewer trucks than the
    /// recording's grid had slots before it (a solo ghost race in slot 5 stays in slot 5, beside any occupant swapped out).
    #[test]
    fn a_ghost_race_places_the_player_on_the_recorded_grid_slot() {
        let entrant = |name: &str, player: bool, slot: usize| Entrant { name: name.into(), file: "BIGFOOT.TRK".into(), player, slot };
        let mut solo = vec![entrant("You", true, 0)];
        place_player_at_slot(&mut solo, 8, 4);
        assert_eq!(solo[0].slot, 4, "the player starts in the recording's own grid slot, not slot 0");
        let mut field = vec![entrant("You", true, 1), entrant("A", false, 0), entrant("B", false, 4)];
        place_player_at_slot(&mut field, 8, 4);
        assert_eq!(field[0].slot, 4);
        let mut slots: Vec<usize> = field.iter().map(|e| e.slot).collect();
        slots.sort();
        assert_eq!(slots, vec![0, 1, 4], "every entrant keeps a unique grid slot");
        // A recording on a grid slot past the track's own slots is clamped, never out of range.
        let mut past = vec![entrant("You", true, 0)];
        place_player_at_slot(&mut past, 2, 9);
        assert_eq!(past[0].slot, 1);
    }
}
