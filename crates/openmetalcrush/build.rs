//! The Windows exe's resources: the version information Explorer's Properties shows and, when the packaging script
//! names one (`OMC_WIN_ICON`, a .ico built from OpenMTM2's icon art by tools/release/package-windows.sh), the icon.
//! Other targets get nothing. Cross builds compile the script with llvm-rc (`RC` or on the PATH). The name and version
//! come from src/product.rs.

use std::{env, fs, path::PathBuf};

// The name and version from their one place.
#[allow(dead_code)]
#[path = "src/product.rs"]
mod product;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=OMC_WIN_ICON");
    build_number();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let (name, version) = (product::NAME, product::VERSION);
    let part = |name: &str| env::var(name).ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    let numbers = format!("{},{},{},0", part("CARGO_PKG_VERSION_MAJOR"), part("CARGO_PKG_VERSION_MINOR"), part("CARGO_PKG_VERSION_PATCH"));
    let icon = env::var("OMC_WIN_ICON").ok().filter(|p| !p.is_empty()).map(PathBuf::from);
    let mut rc = String::new();
    if let Some(icon) = &icon {
        println!("cargo:rerun-if-changed={}", icon.display());
        let path = icon.canonicalize().unwrap_or_else(|e| panic!("OMC_WIN_ICON {}: {e}", icon.display()));
        // The first icon in the file is the one Explorer shows for the exe.
        rc.push_str(&format!("1 ICON \"{}\"\n", path.display().to_string().replace('\\', "\\\\")));
    }
    rc.push_str(&format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{name}, an OpenMTM2 port"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "openmetalcrush"
      VALUE "OriginalFilename", "openmetalcrush.exe"
      VALUE "ProductName", "{name}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    ));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("openmetalcrush.rc");
    fs::write(&out, rc).unwrap();
    // A release (an icon asked for) must get its resources; a development build without a resource compiler goes on
    // without them.
    let result = embed_resource::compile(&out, embed_resource::NONE);
    if icon.is_some() {
        result.manifest_required().unwrap();
    } else if let Err(e) = result.manifest_optional() {
        panic!("{e}");
    }
}

/// `OMC_BUILD` for `product::BUILD`: the newest `v<version>_b<n>` tag reachable from HEAD, as `b<n>`, with `+<k>` when
/// HEAD is k commits past it. Nothing is set outside a git checkout or without such a tag.
fn build_number() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("../..");
    for watched in [".git/HEAD", ".git/refs/tags", ".git/packed-refs"] {
        let p = root.join(watched);
        if p.exists() {
            println!("cargo:rerun-if-changed={}", p.display());
        }
    }
    // HEAD's branch moving (a commit) changes the distance too.
    if let Ok(head) = fs::read_to_string(root.join(".git/HEAD")) {
        if let Some(r) = head.trim().strip_prefix("ref: ") {
            let p = root.join(".git").join(r);
            if p.exists() {
                println!("cargo:rerun-if-changed={}", p.display());
            }
        }
    }
    let pattern = format!("v{}_b*", product::VERSION);
    let Ok(out) = std::process::Command::new("git").arg("-C").arg(&root).args(["describe", "--tags", "--long", "--match", &pattern]).output() else {
        return;
    };
    if !out.status.success() {
        return;
    }
    // v0.7.5_b10-16-g8fb4637
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let Some(rest) = text.strip_prefix(&format!("v{}_", product::VERSION)) else {
        return;
    };
    let mut parts = rest.rsplitn(3, '-');
    let (_hash, ahead, tag) = (parts.next(), parts.next().unwrap_or("0"), parts.next().unwrap_or(""));
    if tag.is_empty() {
        return;
    }
    let build = if ahead == "0" { tag.to_string() } else { format!("{tag}+{ahead}") };
    println!("cargo:rustc-env=OMC_BUILD={build}");
}
