//! Track-tuned computer-driver profiles from ai-lab, embedded for normal races.
//!
//! Enabled by Options, Advanced, Computer trucks: "Tuned computer drivers" (`Settings::ai_tuning`, on by default), and
//! applied only when the race runs under the OpenMTM2 physics (and not a replay). The profiles are keyed by level file
//! name so a track in any mounted archive finds its profile.

use omc_sim::cpu_pace::AiTuning;
use omc_rules::settings::Physics;
use std::collections::HashMap;
use std::sync::OnceLock;

const PROFILES_JSON: &str = include_str!("../assets/ai_tuning.json");

fn profiles() -> &'static HashMap<String, AiTuning> {
    static CACHE: OnceLock<HashMap<String, AiTuning>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut out = HashMap::new();
        let Ok(value) = serde_json::from_str::<serde_json::Value>(PROFILES_JSON) else { return out };
        let Some(obj) = value.get("profiles").unwrap_or(&value).as_object() else { return out };
        for (key, val) in obj {
            let Some(base) = key.rsplit('/').next() else { continue };
            let base = base.replace('\\', "/").rsplit('/').next().unwrap_or(base).to_uppercase();
            if let Ok(t) = serde_json::from_value::<AiTuning>(val.clone()) {
                out.insert(base, t);
            }
        }
        out
    })
}

/// A tuned profile for a level's SIT path (`WORLD\TPARK.SIT`), if one was tuned.
pub fn profile_for(sit: &str) -> Option<AiTuning> {
    let base = sit.replace('/', "\\").rsplit('\\').next()?.to_uppercase();
    profiles().get(&base).cloned()
}

/// Apply the embedded tuning to a session init when enabled and the race's physics is OpenMTM2.
pub fn apply(init: &mut omc_sim::SessionInit, sit: &str, enabled: bool, physics: Physics) {
    if !enabled || physics != Physics::Omtm2 {
        return;
    }
    if let Some(profile) = profile_for(sit) {
        init.ai_tuning = Some(profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_profile_loads_and_only_applies_under_omtm2_when_enabled() {
        assert!(omc_rules::settings::Settings::default().ai_tuning);
        assert!(profile_for("WORLD\\TPARK.SIT").is_some());
        assert!(profile_for("world/tpark.sit").is_some());
        let mut init: omc_sim::SessionInit = serde_json::from_value(serde_json::json!({ "trucks": [], "boxes": [] })).unwrap();
        apply(&mut init, "WORLD\\TPARK.SIT", true, Physics::Omtm2);
        assert!(init.ai_tuning.is_some());
        let mut off: omc_sim::SessionInit = serde_json::from_value(serde_json::json!({ "trucks": [], "boxes": [] })).unwrap();
        apply(&mut off, "WORLD\\TPARK.SIT", false, Physics::Omtm2);
        assert!(off.ai_tuning.is_none());
        let mut cp4: omc_sim::SessionInit = serde_json::from_value(serde_json::json!({ "trucks": [], "boxes": [] })).unwrap();
        apply(&mut cp4, "WORLD\\TPARK.SIT", true, Physics::Cp4);
        assert!(cp4.ai_tuning.is_none());
    }
}
