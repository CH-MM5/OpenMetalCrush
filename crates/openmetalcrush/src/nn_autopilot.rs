//! Neural-network autopilot option for OpenMetalCrush (OMC addition, like the embedded ai-lab tuned drivers).
//!
//! The final policy JSON is embedded (`assets/nn_autopilot.json`). Options, Advanced, Computer trucks: the "Neural
//! autopilot" checkbox drives the computer trucks with it. A `--nn-policy <file.json>` command line option overrides
//! the embedded policy and `--nn-trucks player|cpu|both` overrides who it drives for that run.
//!
//! At race init the map-signature heads (setup, pace, line) are probed once from a single-truck session, exactly as
//! `ai-lab run` does, and the selected trucks are driven by the neural policy. Replays and network races skip it.

use crate::cli::Args;
use omc_sim::init::{SessionInit, TruckSetupInit};
use omc_sim::neural_driver::NeuralPolicy;
use omc_sim::Session;
use std::sync::OnceLock;

const EMBEDDED_POLICY: &str = include_str!("../assets/nn_autopilot.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Player,
    Cpu,
    Both,
}

impl Who {
    pub fn parse(s: &str) -> Option<Who> {
        match s.to_ascii_lowercase().as_str() {
            "player" => Some(Who::Player),
            "cpu" => Some(Who::Cpu),
            "both" => Some(Who::Both),
            _ => None,
        }
    }
    fn drives_player(self) -> bool {
        matches!(self, Who::Player | Who::Both)
    }
    fn drives_cpu(self) -> bool {
        matches!(self, Who::Cpu | Who::Both)
    }
    fn from_setting(on: bool) -> Option<Who> {
        on.then_some(Who::Cpu)
    }
}

struct Runtime {
    external_policy: Option<NeuralPolicy>,
    cli_who: Option<Who>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static EMBEDDED: OnceLock<Option<NeuralPolicy>> = OnceLock::new();

/// Read the CLI neural options once at startup. An invalid policy file is a startup error so a typo never silently
/// leaves the game on the old driver.
pub fn init(args: &Args) -> Result<(), String> {
    let cli_who = match args.nn_trucks.as_str() {
        "" => None,
        s => Some(Who::parse(s).ok_or_else(|| format!("--nn-trucks must be player, cpu or both (got {s})"))?),
    };
    let external_policy = match &args.nn_policy {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("--nn-policy {path}: {e}"))?;
            let p: NeuralPolicy = serde_json::from_str(&text).map_err(|e| format!("--nn-policy {path}: {e}"))?;
            if !p.valid() {
                return Err(format!("--nn-policy {path}: invalid neural policy"));
            }
            Some(p)
        }
        None => None,
    };
    let _ = RUNTIME.set(Runtime { external_policy, cli_who });
    Ok(())
}

fn embedded() -> Option<&'static NeuralPolicy> {
    EMBEDDED
        .get_or_init(|| {
            let p: NeuralPolicy = serde_json::from_str(EMBEDDED_POLICY).ok()?;
            p.valid().then_some(p)
        })
        .as_ref()
}

/// Resolve who the neural option drives: an explicit `--nn-policy` file uses its CLI truck choice (player by
/// default); `--nn-trucks` alone overrides who drives the embedded policy; otherwise the Options setting decides.
fn resolve_who(setting: bool, has_external_policy: bool, cli_who: Option<Who>) -> Option<Who> {
    if has_external_policy {
        return Some(cli_who.unwrap_or(Who::Player));
    }
    cli_who.or_else(|| Who::from_setting(setting))
}

/// The neural policy and truck selection for a race, or None when off.
fn active(setting: bool) -> Option<(Who, &'static NeuralPolicy)> {
    let rt = RUNTIME.get();
    let has_external = rt.is_some_and(|r| r.external_policy.is_some());
    let who = resolve_who(setting, has_external, rt.and_then(|r| r.cli_who))?;
    if let Some(r) = rt {
        if let Some(p) = r.external_policy.as_ref() {
            return Some((who, p));
        }
    }
    Some((who, embedded()?))
}

fn mask_for(n: usize, player_slot: Option<usize>, who: Who) -> Vec<bool> {
    (0..n)
        .map(|i| {
            let is_player = Some(i) == player_slot;
            (is_player && who.drives_player()) || (!is_player && who.drives_cpu())
        })
        .collect()
}

/// Whether the neural option is active for a race with these settings.
pub fn enabled(setting: bool) -> bool {
    active(setting).is_some()
}

/// Attach the selected neural policy and its per-truck mask to a session init. `player_slot` is the truck index of
/// the player (`None` for a spectator/demo without one). Does nothing when no policy/selection was made.
pub fn apply_to_init(init: &mut SessionInit, player_slot: Option<usize>, setting: bool) {
    let Some((who, base)) = active(setting) else { return };
    let mask = mask_for(init.trucks.len(), player_slot, who);
    if !mask.iter().any(|x| *x) {
        return;
    }
    let mut policy = base.clone();
    // Probe the map's single-truck signature for the setup/pace/line heads, as ai-lab's `run_track` does.
    let mut probe_init = init.clone();
    probe_init.trucks.truncate(1);
    if let Ok(probe) = Session::new(probe_init) {
        let feats = probe.neural_features(0);
        if policy.has_setup_selector() {
            if let Some((transfer, tire_cut, suspension)) = policy.setup_choice(&feats) {
                if let Ok(setup) = serde_json::from_value::<TruckSetupInit>(serde_json::json!({
                    "transferSetting": transfer, "tireCut": tire_cut, "suspension": suspension
                })) {
                    for (i, t) in init.trucks.iter_mut().enumerate() {
                        if mask[i] {
                            t.setup = Some(setup.clone());
                        }
                    }
                }
            }
        }
        if policy.has_pace_selector() {
            if let Some(b) = policy.pace_choice(&feats) {
                policy.pace_fixed = Some(b);
            }
        }
        if policy.has_line_selector() {
            if let Some(b) = policy.line_choice(&feats) {
                policy.line_fixed = Some(b);
            }
        }
    }
    if let Some(i) = player_slot {
        if mask.get(i).copied().unwrap_or(false) {
            init.trucks[i].autopilot = true;
        }
    }
    eprintln!("neural autopilot: driving {} of {} truck(s)", mask.iter().filter(|m| **m).count(), mask.len());
    init.ai_neural = Some(policy);
    init.ai_neural_mask = Some(mask);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_and_setting_map() {
        assert_eq!(Who::parse("player"), Some(Who::Player));
        assert_eq!(Who::parse("CPU"), Some(Who::Cpu));
        assert_eq!(Who::parse("both"), Some(Who::Both));
        assert_eq!(Who::parse("nobody"), None);
        assert!(Who::Player.drives_player() && !Who::Player.drives_cpu());
        assert!(!Who::Cpu.drives_player() && Who::Cpu.drives_cpu());
        assert!(Who::Both.drives_player() && Who::Both.drives_cpu());
        assert_eq!(Who::from_setting(false), None);
        assert_eq!(Who::from_setting(true), Some(Who::Cpu));
    }

    #[test]
    fn embedded_policy_and_options_setting_work() {
        let p = embedded().expect("embedded neural policy parses and validates");
        assert!(p.has_setup_selector());
        assert!(p.has_pace_selector());
        assert!(p.has_line_selector());
        // Capability with the CLI silent: the Options setting switches the embedded policy on.
        let _ = RUNTIME.set(Runtime { external_policy: None, cli_who: None });
        assert!(!enabled(false));
        assert!(enabled(true));
        let (who, p) = active(true).expect("setting enables embedded policy");
        assert_eq!(who, Who::Cpu);
        assert!(p.has_setup_selector() && p.has_pace_selector() && p.has_line_selector());
        // Precedence: a CLI policy file uses its truck choice; --nn-trucks overrides the embedded setting.
        assert_eq!(resolve_who(false, true, None), Some(Who::Player));
        assert_eq!(resolve_who(false, true, Some(Who::Cpu)), Some(Who::Cpu));
        assert_eq!(resolve_who(true, false, Some(Who::Both)), Some(Who::Both));
        assert_eq!(resolve_who(false, false, None), None);
    }

    #[test]
    fn options_setting_round_trips_in_settings_json() {
        let mut s: omc_rules::settings::Settings = serde_json::from_value(serde_json::json!({ "nnAutopilot": true })).unwrap();
        assert!(s.nn_autopilot);
        assert!(!omc_rules::settings::Settings::default().nn_autopilot);
        s.nn_autopilot = false;
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v.get("nnAutopilot").and_then(|x| x.as_bool()), Some(false));
    }

    #[test]
    fn mask_selection_covers_player_cpu_and_both() {
        assert_eq!(mask_for(3, Some(1), Who::Player), vec![false, true, false]);
        assert_eq!(mask_for(3, Some(1), Who::Cpu), vec![true, false, true]);
        assert_eq!(mask_for(3, Some(1), Who::Both), vec![true, true, true]);
        assert_eq!(mask_for(2, None, Who::Player), vec![false, false]);
        assert_eq!(mask_for(2, None, Who::Cpu), vec![true, true]);
    }
}
