//! The product's name and version: the one place they are set. Whether OpenMTM2 and OpenMetalCrush share one
//! name at 1.0.0 is still open, so nothing else spells the name out.

/// The name shown to the player.
pub const NAME: &str = "OpenMetalCrush";

/// The version: always that of the OpenMTM2 release this build matches (docs/PARITY.md).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The build of this version: the newest `v<version>_b<n>` tag (`b10`), with the commits since it when the build is
/// past the tag (`b10+16`), as build.rs reads it from git; "dev" outside a git checkout (README: the build number counts
/// test builds of the version).
pub const BUILD: &str = match option_env!("OMC_BUILD") {
    Some(b) => b,
    None => "dev",
};

/// The watermark, as OpenMTM2 shows "OpenMTM2 v0.8.0" (`src/app/version.js`).
pub fn watermark() -> String {
    format!("{NAME} v{VERSION}")
}
