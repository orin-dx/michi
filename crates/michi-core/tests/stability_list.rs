//! The Stability list in `docs/spec/01-overview-and-setup.md` and the `**Unstable:**` markers name the same items
//! (ADR 9): each marker has a row, and each item a row names has a marker.
//!
//! A marker is a doc line starting `**Unstable:**`. What it names:
//!
//! - `//!` in a crate's `src/lib.rs`: the crate (`michi-pipeline`). In `src/foo.rs` or `src/foo/mod.rs`: the module
//!   (`michi_core::foo`).
//! - A `//!` row of a `lib.rs` features table whose text has `**Unstable:**`: the feature in its first cell
//!   (`michi-core/schemars`).
//! - `///` before an item: the next `fn`, type, `const`, `static`, `mod` or enum variant after the doc and any
//!   attributes. A method or variant is named with its `impl` type or enum (`Dag::layers`, `UnknownTargets::Ignore`),
//!   a `pub mod x;` with its module path (`michi_core::x`), anything else by its bare name.
//! - A line starting `**Unstable:**` in `packages/michi-node/README.md`: the npm package (`@orin-dx/michi`).
//!
//! A row's first column holds only code spans, each naming one marked item: the bare name, or a path ending in it.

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

/// Code spans in the first column of each Stability table row, one `Vec` per row.
fn stability_rows(spec: &str) -> Vec<Vec<String>> {
    let section = spec.split("\n## Stability\n").nth(1).expect("spec 01 has a Stability section");
    let section = section.split("\n## ").next().unwrap_or(section);
    section
        .lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            let first = l.trim_start_matches('|').split('|').next().unwrap_or("");
            first.split('`').skip(1).step_by(2).map(str::to_owned).collect()
        })
        .collect()
}

/// How an item is named, which decides which row spans match it.
#[derive(Debug, Clone, PartialEq)]
enum Key {
    /// A free item: matches `name` or a module path ending `::name`.
    Bare(String),
    /// A method or variant: matches `Owner::name`, alone or at the end of a path.
    Member(String, String),
    /// A crate, module, feature or npm package: matches only the exact span.
    Exact(String),
}

impl Key {
    fn matches(&self, span: &str) -> bool {
        match self {
            Key::Bare(name) => {
                span == name
                    || span.strip_suffix(name.as_str()).and_then(|p| p.strip_suffix("::")).is_some_and(|prefix| {
                        // A module path, not a type: `michi_core::truncation::truncate_by_size` but not `Dag::layers`.
                        prefix.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == ':')
                    })
            }
            Key::Member(owner, name) => {
                let key = format!("{owner}::{name}");
                span == key || span.ends_with(&format!("::{key}"))
            }
            Key::Exact(name) => span == name,
        }
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Bare(name) | Key::Exact(name) => write!(f, "{name}"),
            Key::Member(owner, name) => write!(f, "{owner}::{name}"),
        }
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn ident(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_owned()
}

fn strip_visibility(mut l: &str) -> &str {
    loop {
        let before = l;
        for prefix in ["pub(crate) ", "pub(super) ", "pub ", "async ", "unsafe ", "extern \"C\" "] {
            l = l.strip_prefix(prefix).unwrap_or(l);
        }
        if let Some(rest) = l.strip_prefix("const ") {
            if ["fn ", "async ", "unsafe "].iter().any(|kw| rest.starts_with(kw)) {
                l = rest;
            }
        }
        if l == before {
            return l;
        }
    }
}

/// The module path a source file defines: `michi_core` for `lib.rs`, `michi_core::foo` for `foo.rs` or `foo/mod.rs`.
fn module_path(crate_dir: &str, src: &Path, path: &Path) -> String {
    let mut path_str = crate_dir.replace('-', "_");
    let rel = path.strip_prefix(src).expect("source file is under src");
    let mut parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let file = parts.pop().expect("a file name");
    if file != "lib.rs" && file != "mod.rs" {
        parts.push(file.trim_end_matches(".rs").to_owned());
    }
    for part in parts {
        path_str.push_str("::");
        path_str.push_str(&part);
    }
    path_str
}

/// The `impl` type, enum or trait a member at `line` sits in, if it is indented inside one.
fn owner(lines: &[&str], line: usize) -> Option<String> {
    let depth = indent(lines[line]);
    if depth == 0 {
        return None;
    }
    // Past a `where` clause and its lone `{` to the header itself.
    let header = lines[..line]
        .iter()
        .rev()
        .find(|l| !matches!(l.trim(), "" | "{" | "where") && indent(l) < depth && !l.trim_start().starts_with("//"))?;
    let header = strip_visibility(header.trim_start());
    if let Some(rest) = header.strip_prefix("impl") {
        let mut rest = rest.trim_start();
        if rest.starts_with('<') {
            let mut level = 0;
            let end = rest
                .char_indices()
                .find_map(|(i, c)| {
                    level += match c {
                        '<' => 1,
                        '>' => -1,
                        _ => 0,
                    };
                    (level == 0).then_some(i + 1)
                })
                .expect("impl generics close");
            rest = rest[end..].trim_start();
        }
        let rest = rest.rsplit(" for ").next().unwrap_or(rest).trim_start().trim_start_matches('&');
        // `&'a Violations<K>`: past the lifetime to the type.
        let rest = if rest.starts_with('\'') { rest.split_once(' ').map_or(rest, |(_, r)| r) } else { rest };
        return Some(ident(rest.trim_start()));
    }
    ["enum ", "trait "].iter().find_map(|kw| header.strip_prefix(kw).map(ident))
}

/// What the `///` doc at `marker` documents: the first item line after the doc and its attributes.
fn documented_item(lines: &[&str], marker: usize, module: &str) -> Option<Key> {
    let mut attr_depth = 0i32;
    for (i, raw) in lines.iter().enumerate().skip(marker) {
        let l = raw.trim_start();
        if attr_depth > 0 || l.starts_with("#[") {
            attr_depth += l.matches('[').count() as i32 - l.matches(']').count() as i32;
            continue;
        }
        if l.starts_with("///") || l.starts_with("//") || l.is_empty() {
            continue;
        }
        let l = strip_visibility(l);
        if let Some(name) = l.strip_prefix("mod ").map(ident) {
            return Some(Key::Exact(format!("{module}::{name}")));
        }
        let owner = owner(lines, i);
        let name = ["fn ", "struct ", "enum ", "trait ", "type ", "const ", "static ", "union "]
            .iter()
            .find_map(|kw| l.strip_prefix(kw).map(ident))
            .or_else(|| {
                // An enum variant: an upper-case name, then `,`, `(`, `{`, `=` or the end of the line.
                let name = ident(l);
                let rest = l[name.len()..].trim_start();
                let variant = name.starts_with(|c: char| c.is_ascii_uppercase())
                    && (rest.is_empty() || rest.starts_with([',', '(', '{', '=']));
                (variant && owner.is_some()).then_some(name)
            })?;
        return Some(match owner {
            Some(owner) => Key::Member(owner, name),
            None => Key::Bare(name),
        });
    }
    None
}

/// Every `**Unstable:**` marker: where it is and the item it names.
fn markers(root: &Path) -> Vec<(String, Key)> {
    let mut out = Vec::new();
    for krate in ["michi-core", "michi-pipeline", "michi-graph"] {
        let src = root.join("crates").join(krate).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path).expect("source file is readable");
            let lines: Vec<&str> = text.lines().collect();
            let module = module_path(krate, &src, &path);
            for (i, line) in lines.iter().enumerate() {
                let l = line.trim_start();
                let key = if l.starts_with("//! **Unstable:**") {
                    Some(if path == src.join("lib.rs") {
                        Key::Exact(krate.to_owned())
                    } else {
                        Key::Exact(module.clone())
                    })
                } else if l.starts_with("//! | `") && l.contains("**Unstable:**") && path == src.join("lib.rs") {
                    let feature = l.split('`').nth(1).expect("a feature row names the feature in code");
                    Some(Key::Exact(format!("{krate}/{feature}")))
                } else if l.starts_with("/// **Unstable:**") {
                    Some(documented_item(&lines, i, &module).unwrap_or_else(|| {
                        panic!("{}:{}: an Unstable marker documents no item", path.display(), i + 1)
                    }))
                } else {
                    None
                };
                if let Some(key) = key {
                    out.push((format!("{}:{}", path.display(), i + 1), key));
                }
            }
        }
    }
    let node = root.join("packages/michi-node");
    let readme = std::fs::read_to_string(node.join("README.md")).expect("the npm README is readable");
    let manifest = std::fs::read_to_string(node.join("package.json")).expect("package.json is readable");
    let name =
        manifest.split("\"name\": \"").nth(1).and_then(|r| r.split('"').next()).expect("package.json has a name");
    for (i, line) in readme.lines().enumerate() {
        if line.starts_with("**Unstable:**") {
            out.push((format!("{}:{}", node.join("README.md").display(), i + 1), Key::Exact(name.to_owned())));
        }
    }
    out
}

#[test]
fn every_unstable_marker_has_a_stability_row_and_back() {
    let root = workspace_root();
    let spec = std::fs::read_to_string(root.join("docs/spec/01-overview-and-setup.md")).expect("spec 01 is readable");
    let rows = stability_rows(&spec);
    let markers = markers(&root);
    for (at, key) in &markers {
        assert!(
            rows.iter().flatten().any(|span| key.matches(span)),
            "{at} marks `{key}` unstable but spec 01's Stability list has no row for it"
        );
    }
    for span in rows.iter().flatten() {
        assert!(
            markers.iter().any(|(_, key)| key.matches(span)),
            "spec 01's Stability list names `{span}`, which has no **Unstable:** marker in the sources"
        );
    }
    assert!(rows.iter().all(|r| !r.is_empty()), "a Stability row's first column names no item in code");
    assert!(!rows.is_empty(), "the Stability list parsed as empty");
}

#[test]
fn documented_item_names_each_kind() {
    let cases: &[(&str, Key)] = &[
        ("/// **Unstable:** x.\npub async fn run() {}", Key::Bare("run".into())),
        ("/// **Unstable:** x.\npub const LIMIT: usize = 1;", Key::Bare("LIMIT".into())),
        ("/// **Unstable:** x.\npub static NAME: &str = \"\";", Key::Bare("NAME".into())),
        ("/// **Unstable:** x.\npub const fn f() {}", Key::Bare("f".into())),
        ("/// **Unstable:** x.\n#[cfg(feature = \"serde\")]\n#[cfg_attr(\n    docsrs,\n    doc(cfg(feature = \"serde\"))\n)]\npub fn list() {}", Key::Bare("list".into())),
        ("/// **Unstable:** x.\npub mod status;", Key::Exact("michi_core::status".into())),
        ("impl<K: Ord> Dag<K> {\n    /// **Unstable:** x.\n    #[must_use]\n    pub fn layers(&self) {}\n}", Key::Member("Dag".into(), "layers".into())),
        ("impl fmt::Display for Graph {\n    /// **Unstable:** x.\n    fn fmt(&self) {}\n}", Key::Member("Graph".into(), "fmt".into())),
        ("impl<K, F> Show for With<'_, K, F>\nwhere\n    K: Ord,\n{\n    /// **Unstable:** x.\n    fn show() {}\n}", Key::Member("With".into(), "show".into())),
        ("pub enum UnknownTargets {\n    Error,\n    /// **Unstable:** x.\n    Ignore,\n}", Key::Member("UnknownTargets".into(), "Ignore".into())),
        ("pub enum E {\n    /// **Unstable:** x.\n    Json { pretty: bool },\n}", Key::Member("E".into(), "Json".into())),
    ];
    for (src, want) in cases {
        let lines: Vec<&str> = src.lines().collect();
        let marker = lines.iter().position(|l| l.trim_start().starts_with("/// **Unstable:**")).expect("a marker");
        assert_eq!(documented_item(&lines, marker, "michi_core").as_ref(), Some(want), "{src}");
    }
}

#[test]
fn keys_match_only_their_own_spans() {
    let bare = Key::Bare("pipeline".into());
    assert!(bare.matches("pipeline") && bare.matches("michi_core::pipeline"));
    assert!(!bare.matches("AgentResponse::pipeline"), "a free item does not match a method of the same name");
    let member = Key::Member("AgentResponse".into(), "pipeline".into());
    assert!(member.matches("AgentResponse::pipeline") && member.matches("michi_core::AgentResponse::pipeline"));
    assert!(!member.matches("michi_core::pipeline") && !member.matches("pipeline"));
    let module = Key::Exact("michi_core::pipeline".into());
    assert!(module.matches("michi_core::pipeline") && !module.matches("AgentResponse::pipeline"));
    assert_eq!(module_path("michi-core", Path::new("src"), Path::new("src/lib.rs")), "michi_core");
    assert_eq!(module_path("michi-core", Path::new("src"), Path::new("src/mcp.rs")), "michi_core::mcp");
    assert_eq!(module_path("michi-core", Path::new("src"), Path::new("src/toon/mod.rs")), "michi_core::toon");
}
