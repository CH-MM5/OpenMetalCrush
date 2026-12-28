//! The About screen's text and its credits roll, ported from OpenMTM2 `src/game/about.js` and `src/app/credits.js`
//! (MONSTER_EXE_ANALYSIS.md 1, "About screen"). The product's name and version are the app's (`product.rs`); the
//! credits roll is OpenMTM2's, then the installed game's `CREDLIST.BMP`. OpenMTM2's sentence about running in a
//! browser is worded for the desktop build.

/// The game's credits box on the 640 x 480 art: x, y, height; the width is the strip's.
pub const CREDITS_BOX: (u32, u32, u32) = (384, 127, 254);
/// The roll's speed in pixels per second, and the wait before it moves.
pub const CREDITS_SPEED: f64 = 24.0;
pub const CREDITS_DELAY_MS: f64 = 500.0;
pub const AUTHOR: &str = "Juan Pablo Utreras";

/// How far the roll has moved, in pixels, `ms` after the screen opened.
pub fn credits_offset(ms: f64) -> f64 {
    (ms - CREDITS_DELAY_MS).max(0.0) * CREDITS_SPEED / 1000.0
}

/// True once the roll's last box height is in the box: the screen then leaves by itself.
pub fn credits_done(offset: f64, roll_height: f64) -> bool {
    offset >= roll_height - CREDITS_BOX.2 as f64
}

fn version_parts(v: &str) -> Vec<u32> {
    v.split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (version_parts(a), version_parts(b));
    for i in 0..a.len().max(b.len()) {
        let o = a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0));
        if o.is_ne() {
            return o;
        }
    }
    std::cmp::Ordering::Equal
}

/// `buildKind` (install/exe-version.js): "retail", "beta", "patch" (a community patch), or "unknown".
pub fn build_kind(version: Option<&str>) -> &'static str {
    match version {
        None => "unknown",
        Some(v) if compare_versions(v, "2.00.42").is_gt() => "patch",
        Some(v) if compare_versions(v, "2.00.41").is_lt() => "beta",
        Some(_) => "retail",
    }
}

/// The skin the menus use by default (`defaultSkin`): classic for retail, beta and unread builds, modern for a
/// community patch; `resolveSkin` keeps the player's choice when it is one.
pub fn resolve_skin(choice: &str, version: Option<&str>) -> &'static str {
    match choice {
        "classic" => "classic",
        "modern" => "modern",
        _ if build_kind(version) == "patch" => "modern",
        _ => "classic",
    }
}

/// The installed game's build as shown.
pub fn installed_version_text(version: Option<&str>) -> String {
    match (version, build_kind(version)) {
        (None, _) => "Monster Truck Madness 2, version unknown".into(),
        (Some(v), "patch") => format!("Monster Truck Madness 2, Version {v} (community patch)"),
        (Some(v), "beta") => format!("Monster Truck Madness 2, Version {v} (beta)"),
        (Some(v), _) => format!("Monster Truck Madness 2, Version {v}"),
    }
}

/// `originalLegalLines`: `LEGAL.TXT`'s lines without its product and version lines, runs of blank lines kept to one.
pub fn original_legal_lines(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else { return Vec::new() };
    let raw = raw.split('\x1a').next().unwrap_or("");
    let raw = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = raw.split('\n').map(|l| l.trim_end().to_string()).collect();
    let blank = lines.iter().position(|l| l.trim().is_empty()).unwrap_or(lines.len());
    if lines[..blank].iter().any(|l| l.contains("<<1>>")) {
        lines.drain(..blank);
    }
    lines.retain(|l| !l.contains("<<1>>"));
    let mut out: Vec<String> = Vec::new();
    for l in lines {
        if l.trim().is_empty() && out.last().is_none_or(|p| p.trim().is_empty()) {
            continue;
        }
        out.push(l);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out
}

/// What the About screen writes: the caption and value pairs at the top right, and the text box's paragraphs.
pub struct AboutText {
    pub pairs: Vec<(String, String)>,
    pub text: Vec<String>,
}

/// `aboutText`, with the product's own name and version.
pub fn about_text(product: &str, version: &str, exe_version: Option<&str>, legal_raw: Option<&str>) -> AboutText {
    let legal = original_legal_lines(legal_raw);
    let installed = installed_version_text(exe_version);
    let mut text = vec![
        format!("{product} {version}"),
        format!("Installed version: {installed}"),
        String::new(),
        format!("{product} is an open-source reimplementation of Monster Truck Madness 2 that plays from your own copy of the game. Apache License 2.0."),
    ];
    if !legal.is_empty() {
        text.push(String::new());
        text.push("Original game".into());
        text.extend(legal);
    }
    AboutText { pairs: vec![(product.into(), format!("Version {version}")), ("Installed version:".into(), installed)], text }
}

/// A line of the credits roll's own part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreditKind {
    Title,
    Heading,
    Name,
    Text,
    Gap,
}

/// `CONTENT_CREDITS` (v0.8.0): everyone whose work the free pack is made from, by section, `(heading tag, lines)`; a
/// line is shown as written (names, titles). The CC BY works carry the credit their license asks for.
pub const CONTENT_CREDITS: [(&str, &[&str]); 7] = [
    ("Trucks", &["Cale (HD Truck Pack 2.1)"]),
    ("Tracks", &["ZooN (Zo0NeTTe EURO)", "Winterkill (Cliffside, Wake Up!)", "Oops (Gollypop)", "JDAK (JDAK's Jaunt)", "Malibu350 (textures)", "VJ (Lakebed Extreme)", "Nrrivas (La Julia)"]),
    ("Skies and 3D cockpit", &["Fila"]),
    ("Music", &["Kevin MacLeod (incompetech.com), Creative Commons: By Attribution 4.0", "vitalezzz (OpenGameArt, CC0)"]),
    ("Sounds", &["Freesound's contributors (CC0)", "Lap bell: \"Boxing Bell 1\" by Benboncan (CC BY 4.0)", "Damaged landings: \"HEAVY_SMASH_002\" by JoelAudio (CC BY 4.0)"]),
    ("Pictures", &["Loading screen: \"Razin Kane Monster Truck\" by William Andrus (CC BY 2.0)", "Start screen: \"Untitled\" by Filipe Fortes (CC BY-SA 2.0)", "Poly Haven and ambientCG (CC0)"]),
    ("Fonts", &["Russo One by Jovanny Lemonad (OFL)", "League Spartan (OFL)"]),
];

/// The team's lines (`TEAM_CREDITS`, user 2026-12-15): `(tag, name)`, the tag translated, the name shown as written.
pub const TEAM_CREDITS: [(&str, &str); 2] = [("Lead dev: <<1>>", "JP Utreras (Kmaster)"), ("Enhanced Graphics, XR, PBR: <<1>>", "Loren Burkholder")];
/// Who tested it (`TESTERS`, user 2026-12-15), shown as written inside the translated sentence.
pub const TESTERS: &str = "OG_RuDeE, KimikoFan2, Ford-chan and LegendOfWii";
/// The tag that thanks the testers.
pub const TESTERS_TAG: &str = "Thanks to <<1>> for testing";

/// A roll line made from a tag and a name (`TEAM_CREDITS`, the testers' thanks): the tag and the name, to translate it.
pub fn credit_with_name(line: &str) -> Option<(&'static str, &'static str)> {
    TEAM_CREDITS.iter().copied().chain([(TESTERS_TAG, TESTERS)]).find(|(tag, name)| tag.replace("<<1>>", name) == line)
}

/// `openmtm2Credits`: the game and its team, then the free pack's `CONTENT_CREDITS`, each section after a gap: its
/// heading (a tag) and its lines as text (wrapped to the box, shown as written); then the testers.
pub fn openmtm2_credits() -> Vec<(String, CreditKind)> {
    let mut lines = vec![
        ("OpenMTM2".into(), CreditKind::Title),
        ("Open source MTM2 engine".into(), CreditKind::Text),
        (String::new(), CreditKind::Gap),
        ("OpenMetalCrush is the native Win/Mac/Linux rust version of OMTM2".into(), CreditKind::Text),
        (String::new(), CreditKind::Gap),
    ];
    lines.extend(TEAM_CREDITS.iter().map(|(tag, name)| (tag.replace("<<1>>", name), CreditKind::Text)));
    lines.push(("& the rest of the OMTM2/OMC contributors".into(), CreditKind::Text));
    lines.push((String::new(), CreditKind::Gap));
    lines.push(("Built on OpenPhotex technology.".into(), CreditKind::Text));
    for (heading, names) in CONTENT_CREDITS {
        lines.push((String::new(), CreditKind::Gap));
        lines.push((heading.into(), CreditKind::Heading));
        lines.extend(names.iter().map(|n| (n.to_string(), CreditKind::Text)));
    }
    lines.push((String::new(), CreditKind::Gap));
    lines.push(("Testing".into(), CreditKind::Heading));
    lines.push((TESTERS_TAG.replace("<<1>>", TESTERS), CreditKind::Text));
    lines
}

/// Whether a credits line is one of `CONTENT_CREDITS`' names, shown as written and never translated.
pub fn is_content_credit(line: &str) -> bool {
    CONTENT_CREDITS.iter().any(|(_, names)| names.contains(&line))
}

/// The heading before the game's own credits.
pub const GAME_CREDITS_HEADING: &str = "Monster Truck Madness 2 credits";

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/about.test.mjs.
    use super::*;

    const LEGAL: &str = "Microsoft\u{ae} Monster Truck Madness\u{99} 2\r\nVersion <<1>> MMX\r\n\r\nCopyright \u{a9} & (p) 1998 Microsoft Corporation. All rights reserved.\r\n\r\nCopyright \u{a9} 1998 Terminal Reality Inc. All rights reserved.\r\n\r\nWarning: protected by copyright law.\r\n";

    #[test]
    fn the_box_and_the_roll() {
        assert_eq!(CREDITS_BOX, (384, 127, 254));
        assert_eq!(credits_offset(0.0), 0.0);
        assert_eq!(credits_offset(500.0), 0.0);
        assert_eq!(credits_offset(1500.0), 24.0);
        assert_eq!(credits_offset(10500.0), 240.0);
        assert!(!credits_done(0.0, 1000.0));
        assert!(!credits_done(745.0, 1000.0));
        assert!(credits_done(746.0, 1000.0));
    }

    #[test]
    fn the_installed_build() {
        assert_eq!(installed_version_text(Some("2.00.42")), "Monster Truck Madness 2, Version 2.00.42");
        assert_eq!(installed_version_text(Some("2.00.52")), "Monster Truck Madness 2, Version 2.00.52 (community patch)");
        assert_eq!(installed_version_text(Some("2.00.30")), "Monster Truck Madness 2, Version 2.00.30 (beta)");
        assert_eq!(installed_version_text(None), "Monster Truck Madness 2, version unknown");
        assert_eq!(resolve_skin("auto", Some("2.00.52")), "modern");
        assert_eq!(resolve_skin("auto", Some("2.00.42")), "classic");
        assert_eq!(resolve_skin("modern", None), "modern");
    }

    #[test]
    fn the_legal_text() {
        let lines = original_legal_lines(Some(LEGAL));
        assert_eq!(lines[0], "Copyright \u{a9} & (p) 1998 Microsoft Corporation. All rights reserved.");
        assert!(lines.contains(&"Copyright \u{a9} 1998 Terminal Reality Inc. All rights reserved.".to_string()));
        assert!(!lines.iter().any(|l| l.contains("MMX") || l.contains("<<1>>")));
        assert!(original_legal_lines(None).is_empty());
    }

    #[test]
    fn the_product_first() {
        let a = about_text("OpenMetalCrush", "0.7.5", Some("2.00.42"), Some(LEGAL));
        assert_eq!(a.text[0], "OpenMetalCrush 0.7.5");
        assert_eq!(a.text[1], "Installed version: Monster Truck Madness 2, Version 2.00.42");
        assert_eq!(a.pairs[0], ("OpenMetalCrush".to_string(), "Version 0.7.5".to_string()));
        assert!(a.text.contains(&"Original game".to_string()));
        assert!(!about_text("X", "1", None, None).text.contains(&"Original game".to_string()));
        let roll = openmtm2_credits();
        assert_eq!(roll.len(), 10 + CONTENT_CREDITS.iter().map(|(_, n)| 2 + n.len()).sum::<usize>() + 3);
        let text: Vec<&str> = roll.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            &text[..10],
            [
                "OpenMTM2",
                "Open source MTM2 engine",
                "",
                "OpenMetalCrush is the native Win/Mac/Linux rust version of OMTM2",
                "",
                "Lead dev: JP Utreras (Kmaster)",
                "Enhanced Graphics, XR, PBR: Loren Burkholder",
                "& the rest of the OMTM2/OMC contributors",
                "",
                "Built on OpenPhotex technology."
            ]
        );
        assert_eq!(roll[11], ("Trucks".to_string(), CreditKind::Heading));
        assert_eq!(&text[text.len() - 2..], ["Testing", "Thanks to OG_RuDeE, KimikoFan2, Ford-chan and LegendOfWii for testing"]);
        assert!(text.contains(&"Nrrivas (La Julia)"));
        assert_eq!(credit_with_name("Lead dev: JP Utreras (Kmaster)"), Some(("Lead dev: <<1>>", "JP Utreras (Kmaster)")));
        assert!(is_content_credit("Fila") && !is_content_credit("Fonts"));
    }
}
