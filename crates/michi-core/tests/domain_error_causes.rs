//! `DomainError` cause chains: diagnosis kept apart from `help[]` guidance (docs/spec/06-decisions.md, "Cause chains
//! are their own field, not hints").

use michi_core::{DomainError, ErrorCode, OutputFormat};

mod support;
use support::toon_parser::{decode, Node, Prim};

#[derive(Debug, thiserror::Error)]
#[error("permission denied")]
struct Denied;

#[derive(Debug, thiserror::Error)]
#[error("io error")]
struct Io {
    #[source]
    source: Denied,
}

#[derive(Debug, thiserror::Error)]
#[error("walk failed")]
struct Walk {
    #[source]
    source: Io,
}

fn walk() -> Walk {
    Walk { source: Io { source: Denied } }
}

#[track_caller]
fn conformant(out: &str) -> support::toon_parser::Doc {
    decode(out).unwrap_or_else(|e| panic!("not conformant TOON 4.4 encoder output: {e}\n{out}"))
}

fn causes(e: &DomainError) -> Vec<&str> {
    e.causes().iter().map(String::as_str).collect()
}

// --- from_error ------------------------------------------------------------------------------------------------------

#[test]
fn from_error_with_causes_keeps_the_message_and_one_cause_per_link_outermost_first() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk());
    assert_eq!(e.code(), ErrorCode::ExternalFailure);
    assert_eq!(e.message(), "walk failed");
    assert_eq!(causes(&e), ["io error", "permission denied"]);
    assert!(e.hints().is_empty(), "causes are diagnosis, never hints");
    assert!(!e.is_retryable(), "retryable still defaults from the code (external_failure: not retryable)");
}

#[test]
fn from_error_with_causes_without_a_source_has_no_causes() {
    let e = DomainError::from_error_with_causes(ErrorCode::Forbidden, &Denied);
    assert_eq!(e.message(), "permission denied");
    assert!(e.causes().is_empty());
    assert_eq!(e.render(OutputFormat::Text), "error: forbidden\nmessage: permission denied\nexit_code: 1");
}

#[derive(Debug, thiserror::Error)]
#[error("io error: {0}")]
struct IoEmbeds(#[source] Denied);

#[derive(Debug, thiserror::Error)]
#[error("walk failed: {0}")]
struct WalkEmbeds(#[source] Io);

#[derive(Debug, thiserror::Error)]
#[error("walk failed: {0}")]
struct WalkEmbedsAll(#[source] IoEmbeds);

#[test]
fn from_error_with_causes_skips_a_link_whose_text_the_previous_text_already_contains() {
    // `walk failed: io error` already says `io error`; `permission denied` is new.
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &WalkEmbeds(Io { source: Denied }));
    assert_eq!(e.message(), "walk failed: io error");
    assert_eq!(causes(&e), ["permission denied"]);

    // Every link embeds its source, so the message already holds the whole chain.
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &WalkEmbedsAll(IoEmbeds(Denied)));
    assert_eq!(e.message(), "walk failed: io error: permission denied");
    assert!(e.causes().is_empty(), "got {:?}", e.causes());
}

/// A link that does not embed its source keeps the next one, even when an earlier text did.
#[test]
fn from_error_with_causes_compares_against_the_last_text_kept() {
    #[derive(Debug, thiserror::Error)]
    #[error("parse failed: {0}")]
    struct Parse(#[source] Read);
    #[derive(Debug, thiserror::Error)]
    #[error("read config")]
    struct Read(#[source] Denied);

    let e = DomainError::from_error_with_causes(ErrorCode::InvalidInput, &Parse(Read(Denied)));
    assert_eq!(e.message(), "parse failed: read config");
    assert_eq!(causes(&e), ["permission denied"]);
}

/// A message that spells out the whole chain drops every link it contains, even past a link that does not embed its
/// own source: the comparison is with the last text kept (here the message), not with the previous link.
#[test]
fn from_error_with_causes_skips_links_the_message_already_spells_out() {
    #[derive(Debug, thiserror::Error)]
    #[error("walk failed: {0}: {inner}", inner = .0.source)]
    struct WalkSpellsOut(#[source] Io);

    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &WalkSpellsOut(Io { source: Denied }));
    assert_eq!(e.message(), "walk failed: io error: permission denied");
    assert!(e.causes().is_empty(), "got {:?}", e.causes());
}

#[derive(Debug)]
struct Cycle;

impl std::fmt::Display for Cycle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cycle")
    }
}

static CYCLE: Cycle = Cycle;

impl std::error::Error for Cycle {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&CYCLE)
    }
}

#[test]
fn from_error_with_causes_stops_on_a_cyclic_source_chain() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &Cycle);
    assert_eq!(e.message(), "cycle");
    assert!(e.causes().is_empty(), "every link repeats the message");
}

#[test]
fn from_error_with_causes_keeps_the_chain_as_text_only() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk());
    assert!(std::error::Error::source(&e).is_none(), "the chain is preserved as text, not as a stored source");
}

// --- builder and render ----------------------------------------------------------------------------------------------

#[test]
fn cause_builder_appends_in_call_order() {
    let e = DomainError::new(ErrorCode::NotFound, "m").cause("a").cause(String::from("b"));
    assert_eq!(causes(&e), ["a", "b"]);
    assert!(DomainError::new(ErrorCode::NotFound, "m").causes().is_empty());
}

#[test]
fn render_puts_causes_after_the_message_as_an_inline_array() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk())
        .hint("check the directory permissions");
    let out = e.render(OutputFormat::Text);
    assert_eq!(
        out,
        "error: external_failure\nmessage: walk failed\ncauses[2]: io error,permission denied\nexit_code: 1\n\
         help[1]: check the directory permissions"
    );
    let doc = conformant(&out);
    assert_eq!(doc.get("causes"), Some(&Node::Inline(vec![Prim::str("io error"), Prim::str("permission denied")])));
    assert_eq!(doc.get("help"), Some(&Node::Inline(vec![Prim::str("check the directory permissions")])));
}

#[test]
fn a_multi_line_cause_renders_as_one_escaped_entry() {
    let e = DomainError::new(ErrorCode::ExternalFailure, "build failed").cause("line one\nline two, with: punctuation");
    let out = e.render(OutputFormat::Text);
    assert_eq!(
        out,
        "error: external_failure\nmessage: build failed\ncauses[1]: \"line one\\nline two, with: punctuation\"\nexit_code: 1"
    );
    let doc = conformant(&out);
    assert_eq!(doc.get("causes"), Some(&Node::Inline(vec![Prim::str("line one\nline two, with: punctuation")])));
}

#[test]
fn empty_and_quoted_causes_are_conformant() {
    let e = DomainError::new(ErrorCode::Conflict, "m").cause("").cause("\"q\"").cause("-dash").cause("42");
    let out = e.render(OutputFormat::Text);
    let doc = conformant(&out);
    assert_eq!(
        doc.get("causes"),
        Some(&Node::Inline(vec![Prim::str(""), Prim::str("\"q\""), Prim::str("-dash"), Prim::str("42")]))
    );
}

#[test]
fn github_annotation_stays_message_only() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk());
    assert_eq!(e.render_github_annotation(), "::error title=external_failure::walk failed");
}

// --- JSON ------------------------------------------------------------------------------------------------------------

#[test]
fn render_json_carries_causes_and_an_empty_array_when_there_are_none() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk());
    let json = e.render(OutputFormat::Json);
    assert!(json.contains(",\"message\":\"walk failed\",\"causes\":[\"io error\",\"permission denied\"],"), "{json}");
    let none = DomainError::new(ErrorCode::NotFound, "m").render(OutputFormat::Json);
    assert!(none.contains(",\"message\":\"m\",\"causes\":[],"), "{none}");
    let escaped = DomainError::new(ErrorCode::NotFound, "m").cause("a\n\"b\"").render(OutputFormat::Json);
    assert!(escaped.contains("\"causes\":[\"a\\n\\\"b\\\"\"]"), "{escaped}");
}

#[test]
#[cfg(feature = "serde")]
fn render_json_causes_round_trip_exactly() {
    let e = DomainError::new(ErrorCode::NotFound, "m").cause("a\nb").cause("c\td");
    let parsed: serde_json::Value = serde_json::from_str(&e.render(OutputFormat::Json)).expect("render_json is JSON");
    assert_eq!(parsed["error"]["causes"], serde_json::json!(["a\nb", "c\td"]));
    assert_eq!(serde_json::to_value(&e).expect("serializes"), parsed);
}

// --- miette ----------------------------------------------------------------------------------------------------------

#[test]
#[cfg(feature = "miette")]
fn miette_help_lists_hints_then_causes() {
    use miette::Diagnostic;
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk())
        .hint("check the directory permissions");
    let help = e.help().map(|h| h.to_string());
    assert_eq!(
        help.as_deref(),
        Some("check the directory permissions\ncaused by: io error\ncaused by: permission denied")
    );

    let causes_only = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk());
    assert_eq!(
        causes_only.help().map(|h| h.to_string()).as_deref(),
        Some("caused by: io error\ncaused by: permission denied")
    );
    assert!(DomainError::new(ErrorCode::NotFound, "m").help().is_none());
}

// --- from_error is safe by default -----------------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
#[error("GET https://api.example.com/v1/items?token=sk-live-123 returned 401 for /home/ci/.netrc")]
struct Upstream;

#[derive(Debug, thiserror::Error)]
#[error("sync failed")]
struct Sync {
    #[source]
    source: Upstream,
}

#[test]
fn from_error_keeps_only_the_top_level_message() {
    let e = DomainError::from_error(ErrorCode::ExternalFailure, &Sync { source: Upstream });
    assert_eq!(e.message(), "sync failed");
    assert!(e.causes().is_empty(), "the cause chain is opt-in");
    let out = e.render(OutputFormat::Text);
    assert_eq!(out, "error: external_failure\nmessage: sync failed\nexit_code: 1");
    assert!(!out.contains("sk-live-123"), "a token in a cause must not reach the agent: {out}");
    assert!(!e.render(OutputFormat::Json).contains("sk-live-123"));
}

#[test]
fn from_error_with_causes_renders_the_chain_as_causes_not_hints() {
    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &Sync { source: Upstream });
    assert_eq!(
        e.render(OutputFormat::Text),
        "error: external_failure\nmessage: sync failed\n\
         causes[1]: \"GET https://api.example.com/v1/items?token=[REDACTED] returned 401 for /home/ci/.netrc\"\n\
         exit_code: 1"
    );
    assert!(e.hints().is_empty());
}

#[test]
fn from_error_with_causes_is_from_error_plus_the_chain() {
    let plain = DomainError::from_error(ErrorCode::ExternalFailure, &walk());
    let full = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &walk());
    assert_eq!(plain.message(), full.message());
    assert!(plain.causes().is_empty());
    assert_eq!(causes(&full), ["io error", "permission denied"]);
}

#[test]
fn from_error_with_causes_redacts_bearer_and_json_password_in_nested_sources() {
    #[derive(Debug, thiserror::Error)]
    #[error(r#"body {{"user":"alice","password":"super-secret-password"}}"#)]
    struct JsonBody;

    #[derive(Debug, thiserror::Error)]
    #[error("rejected header BEARER  eyJhbGciOiJIUzI1NiJ9.secret.sig")]
    struct AuthHeader(#[source] JsonBody);

    #[derive(Debug, thiserror::Error)]
    #[error("request failed")]
    struct Outer(#[source] AuthHeader);

    let e = DomainError::from_error_with_causes(ErrorCode::ExternalFailure, &Outer(AuthHeader(JsonBody)));
    assert_eq!(causes(&e), ["rejected header BEARER  [REDACTED]", r#"body {"user":"alice","password":"[REDACTED]"}"#]);
    let text = e.render(OutputFormat::Text);
    let json = e.render(OutputFormat::Json);
    for secret in ["eyJhbGciOiJIUzI1NiJ9.secret.sig", "super-secret-password"] {
        assert!(!text.contains(secret), "leaked in text: {text}");
        assert!(!json.contains(secret), "leaked in json: {json}");
    }
}
