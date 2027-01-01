//! `to_call_tool_result` attaches `structuredContent` only when asked: some clients give the model only
//! `structuredContent` when it is present, which would replace the TOON text with JSON two to three times its size.

use michi_core::toon::Value;
use michi_core::{AgentResponse, DomainError, ErrorCode, OutputFormat, StructuredContent};

fn response() -> AgentResponse {
    AgentResponse::new("items").items(vec![vec![Value::from("a")], vec![Value::from("b")]], &["name"]).hint("page on")
}

#[test]
fn omit_carries_the_text_and_no_structured_content() {
    let r = response();
    let omitted = r.to_call_tool_result(StructuredContent::Omit);
    assert_eq!(omitted.structured_content, None);
    assert_eq!(omitted.content[0].text, r.render(OutputFormat::Text));
    assert!(!omitted.is_error);
}

#[test]
fn include_adds_the_json_companion_and_changes_nothing_else() {
    let r = response();
    let included = r.to_call_tool_result(StructuredContent::Include);
    let omitted = r.to_call_tool_result(StructuredContent::Omit);
    let json = included.structured_content.as_ref().expect("Include attaches structuredContent");
    assert_eq!(json.as_str(), r.render(OutputFormat::Json));
    assert_eq!((included.content, included.is_error), (omitted.content, omitted.is_error));
}

#[test]
fn an_error_follows_the_same_choice() {
    let e = DomainError::new(ErrorCode::NotFound, "no item 7");
    let omitted = e.to_call_tool_result(StructuredContent::Omit);
    assert!(omitted.is_error);
    assert_eq!(omitted.structured_content, None);
    let included = e.to_call_tool_result(StructuredContent::Include);
    assert_eq!(included.structured_content.expect("included").as_str(), e.render(OutputFormat::Json));
}
