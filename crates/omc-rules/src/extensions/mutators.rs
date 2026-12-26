//! Which imported mutators a race runs (OpenMTM2 `src/game/extensions/mutators.js`). Pure.

use super::format::{effective_settings, why_not, Affects, ImportedManifest, InstalledExtension};
use crate::settings::Settings;
use serde_json::{Map, Value};

/// Whether an extension, built in or imported, is switched on: every one is until the player switches it off.
pub fn extension_enabled(settings: &Settings, id: &str) -> bool {
    !settings.disabled_extensions.iter().any(|d| d == id)
}

/// Switch an extension on or off.
pub fn set_extension_enabled(settings: &mut Settings, id: &str, on: bool) {
    settings.disabled_extensions.retain(|d| d != id);
    if !on {
        settings.disabled_extensions.push(id.to_string());
    }
}

/// Whether two extensions' manifests say they cannot run side by side: one naming the other is enough.
pub fn in_conflict(a: &ImportedManifest, b: &ImportedManifest) -> bool {
    a.id != b.id && (a.conflicts.contains(&b.id) || b.conflicts.contains(&a.id))
}

/// A mutator as a race runs it, its settings as its code is given them.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceMutator {
    pub id: String,
    pub name: String,
    pub affects: Affects,
    pub rules: Vec<(&'static str, f64)>,
    pub settings: Map<String, Value>,
    /// Its MAIN.JS; None when it only changes numbers.
    pub source: Option<String>,
}

/// The mutators a race under `physics` runs, in the order they were mounted (`mutatorsFor`): those that are on and
/// usable by this version. One that cannot run beside an earlier one is left out. Their code is the caller's to read.
pub fn mutators_for(records: &[InstalledExtension], settings: &Settings, version: &str, physics: &str) -> Vec<RaceMutator> {
    let mut taken: Vec<&ImportedManifest> = Vec::new();
    for record in records {
        let Some(m) = record.manifest.as_ref().filter(|m| extension_enabled(settings, &m.id) && why_not(record, version).is_none()) else { continue };
        if m.physics.as_ref().is_some_and(|p| !p.iter().any(|p| p == physics)) || taken.iter().any(|t| in_conflict(t, m)) {
            continue;
        }
        taken.push(m);
    }
    let run = |m: &ImportedManifest| RaceMutator {
        id: m.id.clone(),
        name: m.name.clone(),
        affects: m.affects,
        rules: m.rules.clone(),
        settings: effective_settings(&m.settings, settings.extensions.get(&m.id)),
        source: None,
    };
    taken.into_iter().map(run).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::format::Kind;

    fn record(id: &str, conflicts: &[&str], physics: Option<&[&str]>) -> InstalledExtension {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let manifest = ImportedManifest { id: id.into(), name: id.into(), version: "1.0.0".into(), kind: Some(Kind::Mutator), conflicts: own(conflicts), physics: physics.map(own), ..Default::default() };
        InstalledExtension { id: Some(id.into()), manifest: Some(manifest), has_code: true, ..Default::default() }
    }

    #[test]
    fn a_race_runs_what_is_on_fits_its_physics_and_has_no_conflict() {
        let records = [record("a", &[], None), record("b", &["a"], None), record("c", &[], Some(&["evo1"])), record("d", &[], None)];
        let ids = |s: &Settings, physics: &str| mutators_for(&records, s, "0.8.2", physics).into_iter().map(|m| m.id).collect::<Vec<_>>();
        let mut s = Settings::default();
        assert_eq!(ids(&s, "mtm2"), ["a", "d"]);
        set_extension_enabled(&mut s, "a", false);
        assert_eq!(ids(&s, "evo1"), ["b", "c", "d"]);
        set_extension_enabled(&mut s, "a", true);
        assert_eq!(ids(&s, "mtm2"), ["a", "d"]);
    }
}
