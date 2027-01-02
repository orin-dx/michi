//! `just feature-isolation` runs the same one-feature-at-a-time clippy builds as CI's Feature isolation job, so
//! `just check` catches what that job catches.

use std::collections::BTreeSet;
use std::path::Path;

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel))
        .expect("repo file is readable")
}

fn ci_features(ci: &str) -> BTreeSet<String> {
    ci.lines()
        .filter(|l| l.contains("cargo clippy -p michi-core") && l.contains("--no-default-features --features "))
        .filter_map(|l| l.split("--features ").nth(1)?.split_whitespace().next().map(str::to_owned))
        .collect()
}

fn justfile_features(justfile: &str) -> BTreeSet<String> {
    let recipe = justfile.split("\nfeature-isolation:").nth(1).expect("the justfile has a feature-isolation recipe");
    let line =
        recipe.lines().find(|l| l.trim_start().starts_with("for f in ")).expect("the recipe loops over features");
    let list = line.trim_start().trim_start_matches("for f in ").split(';').next().unwrap_or("");
    list.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn just_feature_isolation_runs_the_ci_feature_builds() {
    let ci = ci_features(&read(".github/workflows/ci.yml"));
    assert!(!ci.is_empty(), "found no Feature isolation clippy lines in ci.yml");
    assert_eq!(
        justfile_features(&read("justfile")),
        ci,
        "justfile feature-isolation and ci.yml Feature isolation differ"
    );
    assert!(
        read("justfile").lines().any(|l| l.starts_with("check:") && l.contains(" feature-isolation ")),
        "just check must run feature-isolation"
    );
}
