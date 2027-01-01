//! Every napi export uses `#[napi(catch_unwind)]` so a Rust panic becomes a JS exception instead of killing the Node
//! process. That only works while panics unwind: with `panic = "abort"` the process aborts before `catch_unwind` runs,
//! and nothing else would notice. This pins the strategy for every build that ships the addon.

use std::path::Path;

fn workspace_file(rel: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

/// The `panic` settings in every `[profile.*]` table of a Cargo manifest, as `(profile, value)`.
fn profile_panic_settings(manifest: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut profile: Option<String> = None;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            profile = line.strip_prefix("[profile.").and_then(|s| s.strip_suffix(']')).map(str::to_owned);
            continue;
        }
        let Some(name) = &profile else { continue };
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "panic" {
                found.push((name.clone(), value.trim().trim_matches('"').to_owned()));
            }
        }
    }
    found
}

#[test]
fn no_cargo_profile_aborts_on_panic() {
    for rel in ["Cargo.toml", "packages/michi-node/Cargo.toml"] {
        for (profile, value) in profile_panic_settings(&workspace_file(rel)) {
            assert_eq!(
                value, "unwind",
                "{rel}: [profile.{profile}] sets panic = \"{value}\"; napi catch_unwind needs unwind"
            );
        }
    }
}

#[test]
fn no_build_flag_or_config_aborts_on_panic() {
    // A rustflag or cargo config can switch the strategy without touching a profile.
    let mut sources = vec![
        ".github/workflows/callisto-release.yml".to_owned(),
        ".github/workflows/ci.yml".to_owned(),
        "justfile".to_owned(),
        "packages/michi-node/package.json".to_owned(),
    ];
    for cfg in [".cargo/config.toml", ".cargo/config", "packages/michi-node/.cargo/config.toml"] {
        if Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(cfg).exists() {
            sources.push(cfg.to_owned());
        }
    }
    for rel in sources {
        let text: String = workspace_file(&rel).chars().filter(|c| !c.is_whitespace()).collect();
        for needle in ["panic=abort", "panic=\"abort\"", "panic-abort", "-Zpanic-abort"] {
            assert!(!text.contains(needle), "{rel} contains `{needle}`; napi catch_unwind needs panics to unwind");
        }
    }
}

#[test]
fn the_parser_sees_a_profile_panic_setting() {
    // Guards the scan itself: an abort setting must be found, or the tests above would pass vacuously.
    let manifest = "[package]\npanic = \"abort\"\n[profile.release]\nlto = true\npanic = \"abort\"\n[profile.dev]\n";
    assert_eq!(profile_panic_settings(manifest), vec![("release".to_owned(), "abort".to_owned())]);
}
