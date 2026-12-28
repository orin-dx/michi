//! NAPI export surface for the `@orin-dx/michi` npm package (`packages/michi-node`).
//!
//! `packages/michi-node/src/lib.rs` re-exports this module (`pub use michi_core::napi::*;`) rather than defining
//! `#[napi]` items directly, so the export logic can be unit-tested here alongside the rest of the crate.
//! `packages/michi-node` remains a separate Cargo crate only because `crate-type = ["cdylib"]` cannot coexist with a
//! regular `[lib]` in one `Cargo.toml` (see "NAPI" in `docs/spec/04-mcp-and-napi.md`).
//!
//! The exports live in submodules by concern, and nothing but `num` is public: the `#[napi]` items register
//! themselves with the addon, and no Rust caller needs them by name. Each export converts its untyped JS arguments
//! through `input` (which bounds them) and then calls a private function that renders; the limits live in `input`
//! only.
//!
//! | Module | Exports |
//! | --- | --- |
//! | `toon` | `renderToon`, `renderKv` |
//! | `hints` | `renderHints`, `appendHints`, `renderRecovery` |
//! | `outcome` | `renderGithubAnnotation`, and the outcome types `AgentResponse` takes |
//! | `resilience` | `parseRetryAfter`, `nextRetryDelay`, `isRetryableStatus`, `truncate` |
//! | `response` | the `AgentResponse` class and `toCallToolResult` |
//! | `value` | the `ToonValue` cell and `KvItem`, shared by the rest |
//!
//! Every export uses `#[napi(catch_unwind)]` so a Rust panic cannot crash the host Node.js process, and every export
//! that accepts caller-controlled collection sizes validates them against hard limits before doing any work, since a
//! single crafted call from untrusted JS is otherwise able to force unbounded synchronous allocation on Node's
//! single-threaded event loop. `AgentResponse` checks `michi-core`'s own `Footprint` on every
//! mutation against two caps: held memory (`input::MAX_HELD_BYTES`) and worst-case rendered string size
//! (`input::MAX_RENDER_BYTES`, under V8's string limit). `renderToon` checks the same render bound before allocating.
//!
//! This is the one module in the crate exempted from the workspace's
//! `unsafe_code = "deny"` lint (`[workspace.lints.rust]` in the root
//! `Cargo.toml`): `#[napi(catch_unwind)]` expands to macro-generated FFI glue
//! that needs `unsafe` to call into the N-API C ABI. No unsafe is hand-written
//! in this file; the only hand-written `unsafe` is in the `num` submodule's
//! `FromNapiValue`/`ToNapiValue` impls, which those napi traits require.
#![allow(unsafe_code)]
// napi-derive registers the exports only outside test builds, so in a test build they look unused.
#![cfg_attr(test, allow(dead_code))]
#![deny(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

/// Validating newtypes for the NAPI numeric boundary (shared kernel for
/// both the rendering and resilience domains).
pub mod num;

/// Bounded, incremental conversion of the exports' collection and string arguments.
mod input;

mod hints;
mod outcome;
mod resilience;
mod response;
mod toon;
mod value;

#[cfg(test)]
mod tests {
    /// Every source file of the module tree, checked below for `catch_unwind`.
    const SOURCES: [(&str, &str); 8] = [
        ("napi.rs", include_str!("napi.rs")),
        ("napi/hints.rs", include_str!("napi/hints.rs")),
        ("napi/input.rs", include_str!("napi/input.rs")),
        ("napi/outcome.rs", include_str!("napi/outcome.rs")),
        ("napi/resilience.rs", include_str!("napi/resilience.rs")),
        ("napi/response.rs", include_str!("napi/response.rs")),
        ("napi/toon.rs", include_str!("napi/toon.rs")),
        ("napi/value.rs", include_str!("napi/value.rs")),
    ];

    #[test]
    fn every_napi_attributed_fn_has_catch_unwind() {
        let mut checked = 0;
        for (name, src) in SOURCES {
            let lines: Vec<&str> = src.lines().map(str::trim).collect();
            for (i, line) in lines.iter().enumerate() {
                if !line.starts_with("pub fn") {
                    continue;
                }
                // The attribute and doc lines directly above the fn, including a multi-line `#[napi(...)]`
                // (its inner lines are read bottom-up from the closing `)]` to the opening `#[`).
                let mut attrs: Vec<&str> = Vec::new();
                let mut j = i;
                let mut open = false;
                while j > 0 {
                    let prev = lines[j - 1];
                    if open || prev.starts_with("#[") || prev.starts_with(")]") || prev.starts_with("///") {
                        open = (open || prev.starts_with(")]")) && !prev.starts_with("#[");
                        attrs.push(prev);
                        j -= 1;
                    } else {
                        break;
                    }
                }
                let attrs = attrs.join("\n");
                if attrs.contains("#[napi") {
                    checked += 1;
                    assert!(
                        attrs.contains("catch_unwind"),
                        "{name}:{}: `{line}` is a #[napi] fn without catch_unwind",
                        i + 1
                    );
                }
            }
        }
        assert!(
            checked >= 29,
            "expected to check at least 29 #[napi]-attributed fns/methods, only checked {checked} \
             (a change to how attributes are written may have broken this scan's detection)"
        );
    }
}
