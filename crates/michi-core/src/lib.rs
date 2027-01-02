#![warn(missing_docs)]
#![warn(clippy::unwrap_used, clippy::expect_used)]
#![warn(clippy::panic, clippy::map_err_ignore)]
#![warn(clippy::disallowed_types)]
#![warn(clippy::must_use_candidate, clippy::missing_errors_doc, clippy::missing_panics_doc)]
#![warn(missing_debug_implementations)]
#![cfg_attr(docsrs, feature(doc_cfg))]

//! # michi-core
//!
//! AXI response primitives for agent-ergonomic tools: TOON lists, key-value blocks, hints, structured errors, the
//! `AgentResponse` builder, truncation and retry policy. Async pipeline execution lives in
//! [`michi-pipeline`](https://docs.rs/michi-pipeline).
//!
//! michi turns structured data into token-efficient text an agent can read. Every agent-facing block (lists,
//! key-value items, errors, status, recovery hints) is a [TOON](https://github.com/toon-format/spec) document, so an
//! agent parses one format. The default build is synchronous and has no runtime dependency beyond `compact_str`.
//!
//! ## Quick start
//!
//! ```
//! use michi_core::toon::Value;
//! use michi_core::{AgentResponse, OutputFormat, Section};
//!
//! let issues = Section::toon(
//!     "issues",
//!     vec!["number".to_string(), "title".to_string(), "state".to_string()],
//!     vec![
//!         vec![Value::Int(51815), Value::from("[Bug]: Telegram plugin"), Value::from("open")],
//!         vec![Value::Int(51812), Value::from("dark mode request"), Value::from("open")],
//!     ],
//! )
//! .total_count(Some(8771));
//!
//! assert_eq!(
//!     AgentResponse::new("issues").section(issues).render(OutputFormat::Text),
//!     "issues[2]{number,title,state}:\n  51815,\"[Bug]: Telegram plugin\",open\n  51812,dark mode request,open\n\
//!      totalCount: 8771"
//! );
//! ```
//!
//! ## Where to start
//!
//! - [`toon`]: lists of rows, and `toon::list()` for `Serialize` types (`serde` feature).
//! - [`kv`]: one item as `key: value` lines.
//! - [`error`]: [`DomainError`] with a stable [`ErrorCode`] and agent-readable rendering.
//! - [`response`]: [`AgentResponse`], which composes the primitives into one reply.
//! - [`mcp`]: MCP `CallToolResult` assembly.
//! - [`resilience`]: retry delays, `Retry-After` parsing, retry budgets and idempotency keys.
//! - [`truncate`](mod@truncate): UTF-8 safe truncation of one string, with the cut reported outside the text.
//! - [`truncation`]: what a cap on a list cut ([`TruncationOutcome`]), however the survivors were chosen.
//!
//! ## Features
//!
//! | Feature | Adds |
//! | --- | --- |
//! | `serde` | `Serialize`/`Deserialize` on the data types, and `toon::list()` |
//! | `schemars` | `JsonSchema` on the DTO types, for MCP `outputSchema` (implies `serde`). **Unstable:** no consumer uses the schemas yet |
//! | `miette` | `miette::Diagnostic` for [`DomainError`]. **Unstable:** no consumer reports through miette yet |
//! | `napi` | Internal: builds the Node.js export surface for the unpublished `@orin-dx/michi` shim crate (needs a Node toolchain). It adds no public Rust API and is not for direct use. |
//!
//! No features are on by default.

/// Audience routing (`assistant` vs `user`).
///
/// **Unstable:** no consumer routes output by audience yet. Stable once a tool sends user-facing content through it.
pub mod audience;
/// Response-level budget summary.
pub mod budget;
/// Unified domain errors.
pub mod error;
#[cfg(feature = "serde")]
mod float_wire;
// Memory and render bounds for the napi layer; compiled for tests too, so its property tests run in every build.
#[cfg(any(feature = "napi", test))]
pub(crate) mod footprint;
/// Contextual usage hints (`help[]`).
pub mod hints;
#[cfg(feature = "schemars")]
mod int_schema;
mod json;
/// Key-value single-item rendering (`key: value`).
pub mod kv;
/// MCP `CallToolResult` mapping.
///
/// **Unstable:** no consumer builds an MCP `CallToolResult` with michi yet. Stable once an MCP server ships on it.
pub mod mcp;
/// NAPI export surface for the `@orin-dx/michi` npm package.
#[cfg(feature = "napi")]
mod napi;
/// Partial-success state for multi-step operations.
///
/// **Unstable:** no consumer reports partial success yet; the op types gained the op index without a caller. Stable
/// once a batch command reports through it.
pub mod partial_success;
/// Pipeline step definitions and run state.
///
/// **Unstable:** no consumer renders a pipeline table yet. Stable once a tool renders its pipeline through it.
pub mod pipeline;
/// Response-level provenance block.
pub mod provenance;
/// Structured recovery hints (`recovery[]`).
///
/// **Unstable:** no consumer writes recovery hints yet, and the shape of the parameter accessors may still change.
/// Stable once a tool ships `recovery` blocks.
pub mod recovery;
/// Best-effort redaction of known secrets and URL userinfo.
pub mod redact;
/// Retry delay calculation, `Retry-After` parsing, retry budgets and idempotency keys.
///
/// **Unstable:** no consumer retries or derives idempotency keys through michi yet. Stable once a tool's retries run on
/// it.
pub mod resilience;
/// `AgentResponse` builder.
pub mod response;
/// Repeatable response sections.
pub mod section;
/// Health and status response rendering.
///
/// **Unstable:** no consumer renders a status response yet. Stable once a health or status command ships on it.
pub mod status;
/// TOON list rendering, the token-optimized list format.
pub mod toon;
/// UTF-8 char-boundary-safe truncation within one string.
pub mod truncate;
/// List truncation: what a cap on a list cut, however the survivors were chosen.
pub mod truncation;

#[cfg(test)]
pub(crate) mod test_support;

pub use audience::Audience;
pub use budget::BudgetSummary;
pub use error::{DomainError, ErrorClass, ErrorCode, MAY_HAVE_TAKEN_EFFECT_HINT};
pub use hints::{append_hints, render_hints, Hint};
pub use kv::{render_kv, KvError, KvItem};
pub use mcp::{CallToolResult, ContentBlock, JsonObject, StructuredContent, StructuredContentError};
pub use partial_success::{CompletedOp, DuplicateOpIndex, FailedOp, PartialSuccess, SkippedOp};
pub use provenance::{ProvenanceBlock, ProvenanceEntry};
pub use recovery::{append_recovery, render_recovery, RecoveryHint};
pub use response::{AgentResponse, OutputFormat};
pub use section::{Section, SectionBody};
pub use status::{Health, StatusItem, StatusResponse};
pub use toon::{Text, Value};

// Explicit lists, not globs: a glob would silently re-export every item later added to these modules at the crate
// root, and could shadow or clash with another root name in a minor release.
pub use resilience::{
    is_retryable_status, next_retry_delay, parse_retry_after, parse_retry_after_at, IdempotencyKey, RetryBudget,
    RetryConfig, RetryConfigError,
};
pub use truncate::{truncate, Truncated};
pub use truncation::{truncate_by_count, truncate_by_size, TruncationOutcome};

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync_static<T: Send + Sync + 'static>() {}

    #[test]
    fn crate_root_carries_deny_unsafe_and_warn_missing_docs() {
        // Scoped to the crate-attribute prologue (lines before the first `//!`
        // doc comment) -- a bare `contains` over the whole file is vacuous,
        // since include_str! also pulls in this very test module, whose own
        // assertion text contains both literal attribute strings.
        let src = include_str!("lib.rs");
        let prologue: Vec<&str> = src.lines().take_while(|l| !l.starts_with("//!")).collect();
        assert!(
            prologue.iter().any(|l| l.trim() == "#![warn(missing_docs)]"),
            "missing #![warn(missing_docs)] in prologue"
        );

        // unsafe_code = "deny" lives in the workspace root's
        // [workspace.lints.rust] (Cargo.toml), not a #![deny(unsafe_code)]
        // attribute here -- see the root Cargo.toml's comment on why only
        // unsafe_code is centralized this way.
        // Both manifests are read from the workspace: the packaged crate has no root manifest, and cargo rewrites its
        // own Cargo.toml with the workspace lints inlined.
        let Some(root_cargo_toml) = crate::test_support::workspace_file("Cargo.toml") else { return };
        assert!(
            root_cargo_toml.contains("unsafe_code = \"deny\""),
            "root Cargo.toml's [workspace.lints.rust] must set unsafe_code = \"deny\""
        );
        let Some(own_cargo_toml) = crate::test_support::workspace_file("crates/michi-core/Cargo.toml") else { return };
        assert!(
            own_cargo_toml.contains("[lints]\nworkspace = true"),
            "this crate's Cargo.toml must opt into workspace lints via [lints]\\nworkspace = true"
        );
    }

    #[test]
    #[cfg(feature = "serde")]
    fn positive_half_types_round_trip_under_serde_feature() {
        let audience = Audience::Assistant;
        let json = serde_json::to_string(&audience).expect("Audience serializes");
        assert_eq!(serde_json::from_str::<Audience>(&json).expect("Audience deserializes"), audience);

        let hint = Hint::from("x");
        let json = serde_json::to_string(&hint).expect("Hint serializes");
        assert_eq!(serde_json::from_str::<Hint>(&json).expect("Hint deserializes"), hint);

        let recovery = RecoveryHint::new("t");
        let json = serde_json::to_string(&recovery).expect("RecoveryHint serializes");
        assert_eq!(serde_json::from_str::<RecoveryHint>(&json).expect("RecoveryHint deserializes"), recovery);

        let block = ContentBlock::new("t", vec![]);
        let json = serde_json::to_string(&block).expect("ContentBlock serializes");
        assert_eq!(serde_json::from_str::<ContentBlock>(&json).expect("ContentBlock deserializes"), block);

        let result = CallToolResult::new(vec![], false, Some(JsonObject::try_new("{}").expect("an object")));
        let json = serde_json::to_string(&result).expect("CallToolResult serializes");
        assert!(serde_json::from_str::<CallToolResult>(&json).is_ok(), "CallToolResult deserializes");
    }

    #[test]
    fn test_auto_traits() {
        assert_send_sync_static::<Audience>();
        assert_send_sync_static::<DomainError>();
        assert_send_sync_static::<ErrorClass>();
        assert_send_sync_static::<ErrorCode>();
        assert_send_sync_static::<Hint>();
        assert_send_sync_static::<KvItem>();
        assert_send_sync_static::<Value>();
        assert_send_sync_static::<ContentBlock>();
        assert_send_sync_static::<CallToolResult>();
        assert_send_sync_static::<RecoveryHint>();
        assert_send_sync_static::<AgentResponse>();
        assert_send_sync_static::<OutputFormat>();
        assert_send_sync_static::<Health>();
        assert_send_sync_static::<StatusItem>();
        assert_send_sync_static::<StatusResponse>();
        assert_send_sync_static::<TruncationOutcome<String>>();
    }
}
