//! `#[non_exhaustive]` on `ContentBlock`/`CallToolResult`/`StatusResponse`
//! prevents struct-literal construction from outside this crate, and on `Audience`
//! rejects an exhaustive match without a wildcard arm (E0004).
//! `ErrorClass`/`ErrorCode` are
//! `#[non_exhaustive]`, so an exhaustive match without a wildcard arm fails
//! to compile (E0004).
//! `DomainError`'s builder methods are `#[must_use]`, so
//! discarding their return value under `#![deny(unused_must_use)]` fails.
//! `StepStatus` is `#[non_exhaustive]`, so an
//! exhaustive match without a wildcard arm fails to compile (E0004).
//! 0.4 API hygiene: `FailedOp`, `CompletedOp`, `SkippedOp`, `PartialSuccess`, `KvItem`, `StatusItem`, `RecoveryHint`,
//! `PipelineStep` and `Pipeline` reject struct literals (E0639), and `Value` and `RetryConfigError` reject a match
//! without a wildcard arm (E0004).
//! Envelope integrity: `Section` has no assignable count, total or cut flag and no `truncated(bool)` setter, and
//! `BudgetSummary` has no hand-typed per-section roll-up (`SectionCost` is gone).
//! Implementation details stay private: `ErrorCode`'s policy helpers, `UnknownErrorCode`'s field, and `ALL` as an array.

#[test]
fn non_exhaustive_and_no_serde_types_reject_the_forbidden_construction() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui-fail/content_block_struct_literal.rs");
    t.compile_fail("tests/ui-fail/call_tool_result_struct_literal.rs");
    t.compile_fail("tests/ui-fail/status_response_struct_literal.rs");
    t.compile_fail("tests/ui-fail/audience_exhaustive_match.rs");
    t.compile_fail("tests/ui-fail/error_class_exhaustive_match.rs");
    t.compile_fail("tests/ui-fail/error_code_exhaustive_match.rs");
    t.compile_fail("tests/ui-fail/domain_error_must_use.rs");
    t.compile_fail("tests/ui-fail/step_status_exhaustive_match.rs");
    t.compile_fail("tests/ui-fail/api_hygiene_struct_literals.rs");
    t.compile_fail("tests/ui-fail/api_hygiene_exhaustive_match.rs");
    t.compile_fail("tests/ui-fail/section_facts_are_derived.rs");
    t.compile_fail("tests/ui-fail/internal_items_are_private.rs");
}
