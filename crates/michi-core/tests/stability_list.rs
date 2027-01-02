//! The Stability list in `docs/spec/01-overview-and-setup.md` and the `**Unstable:**` rustdoc lines name the same items
//! (ADR 9): each marker has a row, and each row has a marker.

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("source directory is readable") {
        let path = entry.expect("directory entry is readable").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Rows of the Stability table: the first column's text.
fn stability_rows(spec: &str) -> Vec<String> {
    let section = spec.split("## Stability").nth(1).expect("spec 01 has a Stability section");
    let section = section.split("\n## ").next().unwrap_or(section);
    section
        .lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| l.trim_start_matches('|').split('|').next().unwrap_or("").trim().to_owned())
        .collect()
}

#[test]
fn every_unstable_marker_has_a_stability_row_and_back() {
    let root = workspace_root();
    let spec = std::fs::read_to_string(root.join("docs/spec/01-overview-and-setup.md")).expect("spec 01 is readable");
    let rows = stability_rows(&spec);
    let mut files = Vec::new();
    for krate in ["michi-core", "michi-pipeline", "michi-graph"] {
        rust_files(&root.join("crates").join(krate).join("src"), &mut files);
    }
    let markers: Vec<(PathBuf, String)> = files
        .iter()
        .flat_map(|path| {
            let text = std::fs::read_to_string(path).expect("source file is readable");
            let lines: Vec<String> = text.lines().map(str::to_owned).collect();
            lines
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    l.trim_start().starts_with("//! **Unstable:**") || l.trim_start().starts_with("/// **Unstable:**")
                })
                .map(|(i, l)| {
                    // A crate-level marker names the crate; an item marker names the first `fn`/type after the doc.
                    let item = if l.trim_start().starts_with("//!") {
                        path.components().rev().nth(2).map(|c| c.as_os_str().to_string_lossy().into_owned())
                    } else {
                        lines[i..].iter().find_map(|l| {
                            let l = l.trim_start().trim_start_matches("pub ").trim_start_matches("const ");
                            ["fn ", "struct ", "enum ", "trait ", "type "].iter().find_map(|kw| {
                                l.strip_prefix(kw).map(|r| {
                                    r.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_owned()
                                })
                            })
                        })
                    };
                    (path.clone(), item.expect("an Unstable marker documents a crate or an item"))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    for (path, item) in &markers {
        assert!(
            rows.iter().any(|row| row.contains(&format!("`{item}`")) || row.ends_with(&format!("::{item}`"))),
            "{} marks `{item}` unstable but spec 01's Stability list has no row for it",
            path.display()
        );
    }
    for row in &rows {
        assert!(
            markers.iter().any(|(_, item)| row.contains(&format!("`{item}`")) || row.ends_with(&format!("::{item}`"))),
            "spec 01's Stability row {row} has no **Unstable:** marker in the sources"
        );
    }
    assert!(!rows.is_empty(), "the Stability list parsed as empty");
}
