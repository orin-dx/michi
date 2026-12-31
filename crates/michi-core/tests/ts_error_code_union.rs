//! The npm package's TypeScript types spell the `ErrorCode` labels out as a string union, written by hand in the napi
//! exports' `ts_args_type` and copied into `index.d.ts` by `napi build`. Nothing ties that text to the Rust enum, so
//! this checks every union against `ErrorCode::ALL`, in order: a code added in Rust without the union would type-check
//! in TypeScript as invalid. The napi sources are the source of truth and are always checked. `index.d.ts` is
//! generated and gitignored, so it is checked only where a local build left one, which catches a stale copy.

use michi_core::ErrorCode;
use std::path::Path;

/// Each `code: 'a' | 'b' ...` union in `text`, as its labels. Line continuations (`\` and a newline, inside a Rust
/// string) and blanks between the labels are skipped.
fn code_unions(text: &str) -> Vec<Vec<String>> {
    let mut unions = Vec::new();
    for (start, _) in text.match_indices("code: '") {
        let mut labels = Vec::new();
        let mut rest = &text[start + "code: ".len()..];
        loop {
            rest = rest.trim_start_matches([' ', '\t', '\n', '\r', '\\', '|']);
            let Some(quoted) = rest.strip_prefix('\'') else { break };
            let end = quoted.find('\'').expect("an unclosed label in a code union");
            labels.push(quoted[..end].to_owned());
            rest = &quoted[end + 1..];
        }
        unions.push(labels);
    }
    unions
}

#[test]
fn every_typescript_code_union_matches_error_code_all() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let expected: Vec<String> = ErrorCode::ALL.iter().map(|c| c.label().to_owned()).collect();
    let generated = "packages/michi-node/index.d.ts";
    let mut files = vec![("crates/michi-core/src/napi/outcome.rs", 1), ("crates/michi-core/src/napi/response.rs", 1)];
    if root.join(generated).exists() {
        files.push((generated, 2));
    }
    for (file, at_least) in files {
        let text = std::fs::read_to_string(root.join(file)).unwrap_or_else(|err| panic!("cannot read {file}: {err}"));
        let unions = code_unions(&text);
        assert!(unions.len() >= at_least, "{file}: expected at least {at_least} code unions, found {}", unions.len());
        for union in unions {
            assert_eq!(union, expected, "{file}: a `code:` union differs from ErrorCode::ALL");
        }
    }
}
