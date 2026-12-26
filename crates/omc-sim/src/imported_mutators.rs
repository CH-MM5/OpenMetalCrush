//! Imported mutators in the race session (OpenMTM2 `src/worker/imported-mutators.js`): their scripts (`omc-script`)
//! started for a race, and the wheel hook that puts them in a truck's step (OpenPhotex `WheelHook`). They run in the
//! order given, each on what the one before it left. One that fails is off for the rest of the race, and the race goes on.

use omc_rules::extensions::format::Affects;
use omc_rules::extensions::mutators::RaceMutator;
use omc_rules::strings::Notice;
use omc_script::{slot, Script, Stage};
use openphotex_sim::mtm2::{Mtm2Rules, WheelDrive, WheelForce, WheelHook};
use std::cell::{Cell, RefCell};

struct Running {
    name: String,
    affects: Affects,
    /// Off once it failed.
    on: Cell<bool>,
    script: RefCell<Script>,
}

/// The race's imported mutators.
pub struct ImportedMutators {
    /// The MTM physics numbers they change, a later one's over an earlier one's.
    rules: Vec<(&'static str, f64)>,
    running: Vec<Running>,
    messages: RefCell<Vec<Notice>>,
}

impl ImportedMutators {
    /// Start `list` (`startMutators`). One that cannot start is left out, and said. None for an empty list.
    pub fn start(list: &[RaceMutator], seed: u32) -> Option<ImportedMutators> {
        if list.is_empty() {
            return None;
        }
        let mut all = ImportedMutators { rules: Vec::new(), running: Vec::new(), messages: RefCell::default() };
        for m in list {
            let started = m.source.as_deref().map(|source| {
                let mut script = Script::new(source, seed)?;
                script.set_settings(&serde_json::to_string(&m.settings).unwrap_or_default())?;
                Ok::<_, String>(script)
            });
            match started.transpose() {
                Ok(script) => {
                    all.running.extend(script.map(|s| Running { name: m.name.clone(), affects: m.affects, on: Cell::new(true), script: RefCell::new(s) }));
                    all.rules.extend(&m.rules);
                }
                Err(reason) => all.messages.get_mut().push(Notice::with("<<1>> could not start: <<2>>", &[m.name.clone(), reason])),
            }
        }
        Some(all)
    }

    /// The race's rules with the numbers they change.
    pub fn over(&self, mut rules: Mtm2Rules) -> Mtm2Rules {
        for &(key, v) in &self.rules {
            match key {
                "airPitchControl" => rules.air_pitch_control = Some(v),
                "airRotationDamping" => rules.air_rotation_damping = Some(v),
                "groundYawDamping" => rules.ground_yaw_damping = Some(v),
                _ => {}
            }
        }
        rules
    }

    /// What to tell the player since the last call.
    pub fn take_messages(&self) -> Vec<Notice> {
        self.messages.take()
    }

    /// The hook for one truck's step, or None when no script is for it. A truck another machine drives has none: the
    /// caller does not ask.
    pub fn hook(&self, truck: HookTruck) -> Option<MutatorHook<'_>> {
        let hook = MutatorHook { mutators: self, truck };
        self.running.iter().any(|m| hook.mine(m)).then_some(hook)
    }
}

/// What the scripts are told of the truck beside its wheels.
#[derive(Debug, Clone, Copy)]
pub struct HookTruck {
    /// The player's own truck, driven by the player.
    pub player: bool,
    pub tire_radius_ft: f64,
    pub transfer_ratio: f64,
    pub auto_shift: bool,
    /// Its driver holds the handbrake key.
    pub handbrake: bool,
}

pub struct MutatorHook<'a> {
    mutators: &'a ImportedMutators,
    truck: HookTruck,
}

impl MutatorHook<'_> {
    fn mine(&self, m: &Running) -> bool {
        m.on.get()
            && match m.affects {
                Affects::All => true,
                Affects::Player => self.truck.player,
                Affects::Computers => !self.truck.player,
            }
    }

    fn fill(&self, b: &mut [f64; slot::COUNT], w: &WheelDrive) {
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        b[slot::WHEEL] = w.wheel as f64;
        b[slot::ON_GROUND] = flag(w.on_ground);
        b[slot::DT] = w.dt;
        b[slot::SPEED] = w.speed;
        b[slot::FORWARD_SPEED] = w.forward_speed;
        b[slot::ROAD_SPEED] = w.road_speed;
        b[slot::GEAR_RATIO] = w.gear_ratio;
        b[slot::THROTTLE] = w.throttle;
        b[slot::RPM] = w.rpm;
        b[slot::PREVIOUS_SPIN] = w.previous_spin;
        b[slot::TIRE_RADIUS] = self.truck.tire_radius_ft;
        b[slot::TRANSFER_RATIO] = self.truck.transfer_ratio;
        b[slot::MANUAL_GEARS] = flag(!self.truck.auto_shift);
        b[slot::HANDBRAKE] = flag(self.truck.handbrake);
        b[slot::BRAKE] = w.brake;
        b[slot::TORQUE_RPM] = w.torque_rpm;
        b[slot::TORQUE_SCALE] = w.torque_scale;
    }

    /// Call every script of this truck that has `stage` on `v`, each on what the one before it left: `fill` writes the
    /// block from it and `take` reads it back.
    fn each<V>(&self, stage: Stage, v: &mut V, fill: impl Fn(&mut [f64; slot::COUNT], &V), take: impl Fn(&[f64; slot::COUNT], &mut V)) {
        for m in self.mutators.running.iter().filter(|m| self.mine(m)) {
            let mut script = m.script.borrow_mut();
            if !script.has(stage) {
                continue;
            }
            fill(script.block(), v);
            match script.call(stage) {
                Ok(()) => take(script.block(), v),
                Err(reason) => {
                    m.on.set(false);
                    self.mutators.messages.borrow_mut().push(Notice::with("<<1>> was turned off for this race: <<2>>", &[m.name.clone(), reason]));
                }
            }
        }
    }
}

impl WheelHook for MutatorHook<'_> {
    fn before_drive(&self, w: &mut WheelDrive) {
        self.each(Stage::BeforeDrive, w, |b, w| self.fill(b, w), |b, w| {
            w.brake = b[slot::BRAKE];
            w.torque_rpm = b[slot::TORQUE_RPM];
            w.torque_scale = b[slot::TORQUE_SCALE];
        });
    }

    fn after_drive(&self, w: &WheelDrive, f: &mut WheelForce) {
        let fill = |b: &mut [f64; slot::COUNT], f: &WheelForce| {
            self.fill(b, w);
            b[slot::DRIVE] = f.drive;
            b[slot::DRAG] = f.drag;
            b[slot::LIMIT] = f.limit;
            b[slot::FORCE] = f.force;
            b[slot::SPIN] = f.spin;
            b[slot::GRIP_SCALE] = f.grip_scale;
        };
        self.each(Stage::AfterDrive, f, fill, |b, f| {
            f.force = b[slot::FORCE];
            f.spin = b[slot::SPIN];
            f.grip_scale = b[slot::GRIP_SCALE];
        });
    }
}
