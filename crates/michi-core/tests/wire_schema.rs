//! Generated JSON Schemas must describe what serde actually puts on the wire, checked against real serialized values.
#![cfg(all(feature = "serde", feature = "schemars"))]

use michi_core::kv::KvValue;
use michi_core::{Audience, CallToolResult, ContentBlock, DomainError, ErrorCode, RecoveryHint};
use std::collections::BTreeSet;

/// Resolve a `$ref` against the root schema's `$defs`, or return the schema itself. Under JSON Schema 2020-12 a
/// `$ref` sits next to sibling keywords such as `default`, with no `allOf` wrapper.
fn resolve<'a>(root: &'a serde_json::Value, schema: &'a serde_json::Value) -> &'a serde_json::Value {
    match schema.get("$ref").and_then(serde_json::Value::as_str) {
        Some(r) => {
            let name = r.strip_prefix("#/$defs/").unwrap_or_else(|| panic!("ref {r} points into $defs"));
            &root["$defs"][name]
        }
        None => schema,
    }
}

#[test]
fn schemas_are_json_schema_2020_12() {
    let root = serde_json::to_value(schemars::schema_for!(CallToolResult)).expect("schema serializes");
    assert_eq!(root["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert!(root.get("definitions").is_none(), "2020-12 keeps subschemas under $defs: {root:#}");
    assert!(root["$defs"].get("ContentBlock").is_some(), "{root:#}");
}

fn keys(v: &serde_json::Value) -> BTreeSet<String> {
    v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default()
}

/// Every key serde emits is a schema property, and every required property is emitted.
#[track_caller]
fn assert_object_matches(root: &serde_json::Value, schema: &serde_json::Value, value: &serde_json::Value) {
    let schema = resolve(root, schema);
    let props = keys(&schema["properties"]);
    assert_eq!(props, keys(value), "schema properties vs serialized keys\nschema: {schema:#}\nvalue: {value:#}");
    for req in schema["required"].as_array().into_iter().flatten() {
        let req = req.as_str().expect("required entries are strings");
        assert!(value.get(req).is_some(), "required `{req}` missing from serialized value {value:#}");
    }
}

#[test]
fn call_tool_result_schema_matches_its_wire_form() {
    let result = CallToolResult::new(
        vec![ContentBlock::new("body", vec![Audience::Assistant])],
        false,
        r#"{"body":"x","isError":false}"#.parse().ok(),
    );
    let value = serde_json::to_value(&result).expect("serializes");
    let root = serde_json::to_value(schemars::schema_for!(CallToolResult)).expect("schema serializes");

    assert_object_matches(&root, &root, &value);
    let structured = &resolve(&root, &root)["properties"]["structuredContent"];
    assert_ne!(structured["type"], "string", "structuredContent is parsed JSON on the wire, not a string");

    let content_items = &resolve(&root, &root)["properties"]["content"]["items"];
    assert_object_matches(&root, content_items, &value["content"][0]);
    let annotations = &resolve(&root, content_items)["properties"]["annotations"];
    assert_object_matches(&root, annotations, &value["content"][0]["annotations"]);
}

#[test]
fn call_tool_result_schema_requires_only_what_input_requires() {
    let root = serde_json::to_value(schemars::schema_for!(CallToolResult)).expect("schema serializes");
    assert_eq!(root["required"], serde_json::json!(["content"]), "isError and structuredContent are optional");
    assert_eq!(resolve(&root, &root)["properties"]["structuredContent"]["type"], "object");
    let block = serde_json::to_value(schemars::schema_for!(ContentBlock)).expect("schema serializes");
    assert_eq!(block["required"], serde_json::json!(["type", "text"]), "annotations are optional");
}

fn domain_errors() -> Vec<DomainError> {
    vec![
        DomainError::new(ErrorCode::NotFound, "missing"),
        DomainError::new(ErrorCode::RateLimited, "slow down")
            .cause("upstream returned 429")
            .cause("quota window: 60s\nremaining: 0")
            .hint("wait")
            .hint("then retry")
            .retry_after(std::time::Duration::from_secs(3))
            .recovery(
                RecoveryHint::new("list_items")
                    .param("limit", KvValue::Int(10))
                    .param("ratio", KvValue::Float(0.25, 2))
                    .param("nan", KvValue::Float(f64::NAN, 2))
                    .param("d", KvValue::Duration(std::time::Duration::from_millis(1500)))
                    .param("m", KvValue::Missing)
                    .reason("why"),
            ),
    ]
}

/// The schema advertised for MCP `outputSchema` must describe what `render(OutputFormat::Json)` emits.
#[test]
fn domain_error_schema_matches_render_json() {
    let root = serde_json::to_value(schemars::schema_for!(DomainError)).expect("schema serializes");
    let codes: Vec<&str> = ErrorCode::ALL.iter().map(ErrorCode::label).collect();
    let fields_schema = resolve(&root, &resolve(&root, &root)["properties"]["error"]);
    let error_schema = resolve(&root, &fields_schema["properties"]["code"]);
    // Documented variants become a `oneOf` of `const` values; undocumented ones would be a plain `enum`.
    let values: Vec<&serde_json::Value> = match error_schema["oneOf"].as_array() {
        Some(alts) => alts.iter().map(|a| &a["const"]).collect(),
        None => error_schema["enum"].as_array().into_iter().flatten().collect(),
    };
    let allowed: Vec<&str> = values.into_iter().filter_map(serde_json::Value::as_str).collect();
    assert_eq!(allowed, codes, "error codes are the snake_case labels\n{error_schema:#}");

    for err in domain_errors() {
        let value: serde_json::Value =
            serde_json::from_str(&err.render(michi_core::OutputFormat::Json)).expect("render_json is JSON");
        assert_object_matches(&root, &root, &value);
        assert_object_matches(&root, fields_schema, &value["error"]);
        let recovery = &resolve(&root, &root)["properties"]["recovery"];
        assert_eq!(recovery["type"], "array", "recovery is an array, as in every response: {recovery:#}");
        for hint in value["recovery"].as_array().expect("recovery is an array") {
            assert_object_matches(&root, &recovery["items"], hint);
        }
    }
}

/// Serializing a `DomainError` and calling `render(OutputFormat::Json)` produce the same JSON, so one schema covers both.
#[test]
fn domain_error_serializes_to_its_render_json_form() {
    let dup = RecoveryHint::new("t").param("x", KvValue::Int(1)).param("x", KvValue::Int(2));
    let mut errors = domain_errors();
    errors.push(DomainError::new(ErrorCode::Conflict, "a\nb \"q\"").retryable(true).recovery(dup));
    for err in errors {
        let rendered: serde_json::Value =
            serde_json::from_str(&err.render(michi_core::OutputFormat::Json)).expect("render_json is JSON");
        assert_eq!(serde_json::to_value(&err).expect("serializes"), rendered);
        assert_eq!(rendered["isError"], true);
    }
}

#[test]
fn content_block_rejects_a_non_text_type_instead_of_coercing_it() {
    let json = r#"{"type":"image","text":"x","annotations":{"audience":["user"]}}"#;
    assert!(serde_json::from_str::<ContentBlock>(json).is_err(), "an image block must not become a text block");
    let ok = r#"{"type":"text","text":"x","annotations":{"audience":["user"]}}"#;
    assert!(serde_json::from_str::<ContentBlock>(ok).is_ok());
}

#[test]
fn content_block_schema_matches_its_wire_form() {
    let value = serde_json::to_value(ContentBlock::new("t", vec![Audience::User])).expect("serializes");
    let root = serde_json::to_value(schemars::schema_for!(ContentBlock)).expect("schema serializes");
    assert_object_matches(&root, &root, &value);
}

/// Whether a JSON Schema `type` (one name or a list) admits `value`. `integer` is any number with no fractional part,
/// as JSON Schema defines it; `number` is any number.
fn type_admits(schema: &serde_json::Value, value: &serde_json::Value) -> bool {
    let names: Vec<&str> = match &schema["type"] {
        serde_json::Value::String(s) => vec![s.as_str()],
        serde_json::Value::Array(a) => a.iter().filter_map(serde_json::Value::as_str).collect(),
        _ => panic!("expected a `type` keyword in {schema:#}"),
    };
    names.iter().any(|name| match (*name, value) {
        ("string", serde_json::Value::String(_))
        | ("boolean", serde_json::Value::Bool(_))
        | ("null", serde_json::Value::Null)
        | ("number", serde_json::Value::Number(_))
        | ("object", serde_json::Value::Object(_))
        | ("array", serde_json::Value::Array(_)) => true,
        ("integer", serde_json::Value::Number(n)) => {
            n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.fract() == 0.0)
        }
        _ => false,
    })
}

/// Integers past i64 with no exact float form: rounding them would change their digits.
const LOSSY_INTEGERS: [&str; 2] = ["9223372036854775809", "18446744073709551615"];

/// The `params` value schema and the deserializer accept the same values at every numeric boundary, except
/// [`LOSSY_INTEGERS`].
#[test]
fn recovery_hint_param_schema_and_deserializer_agree() {
    let root = serde_json::to_value(schemars::schema_for!(RecoveryHint)).expect("schema serializes");
    let value_schema = &resolve(&root, &root)["properties"]["params"]["additionalProperties"];
    for param in [
        "0",
        "-9223372036854775808",
        "9223372036854775807",
        "9223372036854775808",
        "9223372036854775809",
        "18446744073709551615",
        "18446744073709551616",
        "-9223372036854775809",
        "1e19",
        "0.1",
        "1e-300",
        "5e-324",
        "-5e-324",
        "1.7976931348623157e308",
        "\"s\"",
        "true",
        "null",
        "[1]",
        "{\"a\":1}",
    ] {
        let json = format!(r#"{{"tool":"t","params":{{"x":{param}}}}}"#);
        let value: serde_json::Value = serde_json::from_str(param).expect("valid JSON");
        let parsed = serde_json::from_str::<RecoveryHint>(&json);
        // The one deliberate gap: JSON Schema cannot say "an integer past i64 only if it has an exact float form",
        // so the schema admits these and says so in its description, while the deserializer rejects them rather than
        // rounding (integers keep their exact digits).
        if LOSSY_INTEGERS.contains(&param) {
            assert!(type_admits(value_schema, &value), "{param}");
            assert!(parsed.is_err(), "{param} must be rejected, not rounded: {parsed:?}");
            continue;
        }
        assert_eq!(
            type_admits(value_schema, &value),
            parsed.is_ok(),
            "schema and deserializer disagree on {param}: {parsed:?}\nschema: {value_schema:#}"
        );
        if let Ok(hint) = parsed {
            // Whatever is accepted keeps the value a JSON reader sees, and survives another round trip with it.
            let back = serde_json::to_string(&hint).expect("serializes");
            let again: RecoveryHint = serde_json::from_str(&back).expect("its own output deserializes");
            let again = serde_json::to_value(&again).expect("serializes");
            match value.as_f64() {
                Some(expected) => {
                    let got = again["params"]["x"].as_f64().expect("still a number");
                    assert_eq!(got.to_bits(), expected.to_bits(), "{param} came back as {back}");
                }
                None => assert_eq!(again["params"]["x"], value, "{param} came back as {back}"),
            }
        }
    }
}

/// Every float a `RecoveryHint` can hold serializes to JSON its own deserializer accepts, with the same value.
#[test]
fn recovery_hint_float_params_round_trip() {
    // Integral values above i64::MAX print as plain integer digits at 0 decimals; the rest need their places.
    for (f, decimals) in [
        (1e19, 0),
        (9_223_372_036_854_775_808.0, 0),
        (1.5e300, 0),
        (-2.5, 1),
        (0.25, 2),
        (1e-300, KvValue::FULL_PRECISION),
        (5e-324, KvValue::FULL_PRECISION),
    ] {
        let hint = RecoveryHint::new("t")
            .param("x", KvValue::Float(f, decimals))
            .param("y", KvValue::Float(f, KvValue::FULL_PRECISION));
        let json = serde_json::to_string(&hint).expect("serializes");
        let back: RecoveryHint = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json} rejected: {e}"));
        for (key, value) in back.params() {
            let KvValue::Float(got, _) = value else { panic!("{key} of {json} read back as {value:?}") };
            assert_eq!(got.to_bits(), f.to_bits(), "{key} of {json}");
        }
    }
}

/// The schema of variant `name` in an externally tagged enum's `oneOf`.
fn variant<'a>(root: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    root["oneOf"]
        .as_array()
        .and_then(|alts| alts.iter().find(|a| a["properties"].get(name).is_some()))
        .map(|a| &a["properties"][name])
        .unwrap_or_else(|| panic!("no variant {name} in {root:#}"))
}

/// One integer position: the root schema it lives in (its `$ref`s resolve against that root's `$defs`), its schema,
/// the bounds serde enforces, and a probe that deserializes a number there.
struct IntCase<'a> {
    root: &'a serde_json::Value,
    schema: &'a serde_json::Value,
    min: &'static str,
    max: &'static str,
    below: &'static str,
    above: &'static str,
    accepts: fn(&str) -> bool,
}

/// Whether an integer schema's bounds admit `n`, compared exactly (the bounds are powers of two or small integers, so
/// their f64 form is exact).
fn bounds_admit(schema: &serde_json::Value, n: &str) -> bool {
    let n: i128 = n.parse().expect("integer");
    #[allow(clippy::cast_possible_truncation)]
    let bound = |key: &str| schema[key].as_f64().map(|f| f as i128);
    bound("minimum").is_none_or(|b| n >= b)
        && bound("maximum").is_none_or(|b| n <= b)
        && bound("exclusiveMaximum").is_none_or(|b| n < b)
}

/// Integer bounds in the schema are exactly the ones serde enforces: the bounds pass, one past them fails, in both
/// the schema and serde. Without bounds, the schema admitted `{"Int": 9223372036854775808}` and a decimals value of
/// 256, which serde rejects.
#[test]
fn integer_schemas_carry_the_bounds_serde_enforces() {
    let kv = serde_json::to_value(schemars::schema_for!(KvValue)).expect("schema serializes");
    let value = serde_json::to_value(schemars::schema_for!(michi_core::toon::Value)).expect("schema serializes");
    let (i64_min, i64_max) = ("-9223372036854775808", "9223372036854775807");
    let (i64_below, i64_above) = ("-9223372036854775809", "9223372036854775808");
    let cases = [
        IntCase {
            root: &kv,
            schema: variant(&kv, "Int"),
            min: i64_min,
            max: i64_max,
            below: i64_below,
            above: i64_above,
            accepts: |n| serde_json::from_str::<KvValue>(&format!(r#"{{"Int":{n}}}"#)).is_ok(),
        },
        IntCase {
            root: &kv,
            schema: &variant(&kv, "Float")["prefixItems"][1],
            min: "0",
            max: "255",
            below: "-1",
            above: "256",
            accepts: |n| serde_json::from_str::<KvValue>(&format!(r#"{{"Float":[1.5,{n}]}}"#)).is_ok(),
        },
        IntCase {
            root: &value,
            schema: variant(&value, "Int"),
            min: i64_min,
            max: i64_max,
            below: i64_below,
            above: i64_above,
            accepts: |n| serde_json::from_str::<michi_core::toon::Value>(&format!(r#"{{"Int":{n}}}"#)).is_ok(),
        },
        IntCase {
            root: &value,
            schema: variant(&value, "UInt"),
            min: "0",
            max: "18446744073709551615",
            below: "-1",
            above: "18446744073709551616",
            accepts: |n| serde_json::from_str::<michi_core::toon::Value>(&format!(r#"{{"UInt":{n}}}"#)).is_ok(),
        },
    ];
    for c in cases {
        let schema = resolve(c.root, c.schema);
        for n in [c.min, c.max, c.below, c.above] {
            assert_eq!(bounds_admit(schema, n), (c.accepts)(n), "schema and serde disagree on {n}: {schema}");
        }
        assert!((c.accepts)(c.min) && (c.accepts)(c.max), "serde accepts the bounds {}..={}", c.min, c.max);
        assert!(!(c.accepts)(c.below) && !(c.accepts)(c.above), "serde rejects {} and {}", c.below, c.above);
    }
}

/// Every key `AgentResponse::render(OutputFormat::Json)` emits is a declared property of `schema_for!(AgentResponse)`,
/// every required property is emitted, and every section variant matches its discriminated `kind` branch.
#[test]
fn agent_response_output_schema_matches_render_json() {
    use michi_core::kv::KvItem;
    use michi_core::toon::Value;
    use michi_core::{AgentResponse, BudgetSummary, OutputFormat, ProvenanceBlock, Section};

    let root = serde_json::to_value(schemars::schema_for!(AgentResponse)).expect("schema serializes");
    assert_eq!(root["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert_eq!(root["type"], "object");

    let required: BTreeSet<&str> =
        root["required"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
    assert_eq!(required, BTreeSet::from(["body", "hints", "isError", "recovery"]));

    let all_props = keys(&root["properties"]);
    assert_eq!(
        all_props,
        BTreeSet::from([
            "body".to_string(),
            "budget".to_string(),
            "error".to_string(),
            "hints".to_string(),
            "isError".to_string(),
            "provenance".to_string(),
            "recovery".to_string(),
            "sections".to_string(),
        ])
    );

    let full = AgentResponse::new("brief")
        .error(DomainError::new(ErrorCode::ExternalFailure, "partial").cause("upstream 503"))
        .section(
            Section::toon(
                "symbols",
                vec!["name".into(), "line".into(), "score".into(), "ok".into()],
                vec![vec![Value::from("Foo"), Value::Int(12), Value::Float(f64::NAN), Value::Bool(true)]],
            )
            .total_count(Some(40)),
        )
        .section(
            Section::kv(
                "meta",
                vec![
                    KvItem::new("k", KvValue::Text("v".into())),
                    KvItem::new("dur", KvValue::Duration(std::time::Duration::from_millis(1500))),
                    KvItem::new("missing", KvValue::Missing),
                    KvItem::new("nan", KvValue::Float(f64::NAN, 2)),
                ],
            )
            .total_count(Some(10)),
        )
        .section(Section::text("summary", "all good"))
        .budget(BudgetSummary::new().tokens_used(812).max_tokens(1000))
        .provenance(ProvenanceBlock::new().entry("analyzer", "ra").fingerprint("abc123"))
        .hint("narrow query")
        .recovery_hint(RecoveryHint::new("search").param("limit", KvValue::Int(5)).reason("smaller page"));

    let validation_failure = AgentResponse::new("help");
    let kv_failure =
        AgentResponse::new("t").kv_items(vec![KvItem::new("a", KvValue::Int(1)), KvItem::new("a", KvValue::Int(2))]);
    let minimal = AgentResponse::new("items");

    let section_schema = resolve(&root, &root["properties"]["sections"]["items"]);
    let section_branches = section_schema["oneOf"].as_array().expect("section schema has oneOf branches");
    assert_eq!(section_branches.len(), 3, "toon, kv, text branches: {section_schema:#}");

    let error_schema = resolve(&root, &root["properties"]["error"]);
    let budget_schema = resolve(&root, &root["properties"]["budget"]);
    let provenance_schema = resolve(&root, &root["properties"]["provenance"]);
    let recovery_item_schema = resolve(&root, &root["properties"]["recovery"]["items"]);

    for resp in [minimal, full, validation_failure, kv_failure] {
        let value: serde_json::Value =
            serde_json::from_str(&resp.render(OutputFormat::Json)).expect("render(Json) is valid JSON");
        let obj_keys = keys(&value);
        for k in &obj_keys {
            assert!(all_props.contains(k), "emitted key `{k}` missing from schema properties: {all_props:?}");
        }
        for req in &required {
            assert!(value.get(*req).is_some(), "required key `{req}` missing from {value:#}");
        }
        assert!(type_admits(&root["properties"]["body"], &value["body"]));
        assert!(type_admits(&root["properties"]["isError"], &value["isError"]));
        assert!(type_admits(&root["properties"]["hints"], &value["hints"]));
        assert!(type_admits(&root["properties"]["recovery"], &value["recovery"]));

        if let Some(err) = value.get("error") {
            assert_object_matches(&root, error_schema, err);
        }
        if let Some(budget) = value.get("budget") {
            let b_props = keys(&budget_schema["properties"]);
            for k in keys(budget) {
                assert!(b_props.contains(&k), "budget key `{k}` missing from {budget_schema:#}");
            }
            assert!(budget.get("truncated").is_some());
        }
        if let Some(prov) = value.get("provenance") {
            let p_props = keys(&provenance_schema["properties"]);
            for k in keys(prov) {
                assert!(p_props.contains(&k), "provenance key `{k}` missing from {provenance_schema:#}");
            }
            assert!(prov.get("entries").is_some());
        }
        for rec in value["recovery"].as_array().expect("recovery array") {
            assert_object_matches(&root, recovery_item_schema, rec);
        }
        if let Some(sections) = value.get("sections").and_then(serde_json::Value::as_array) {
            for sec in sections {
                let kind = sec["kind"].as_str().expect("section has string kind");
                let branch = section_branches
                    .iter()
                    .find(|b| resolve(&root, b)["properties"]["kind"]["const"] == kind)
                    .unwrap_or_else(|| panic!("no schema branch for section kind `{kind}` in {section_schema:#}"));
                let branch = resolve(&root, branch);
                let b_props = keys(&branch["properties"]);
                for k in keys(sec) {
                    assert!(b_props.contains(&k), "section `{kind}` key `{k}` missing from {branch:#}");
                }
                for req in branch["required"].as_array().into_iter().flatten() {
                    let req = req.as_str().expect("string");
                    assert!(sec.get(req).is_some(), "section `{kind}` missing required `{req}`: {sec:#}");
                }
                match kind {
                    "toon" => {
                        let cell_schema = &branch["properties"]["rows"]["items"]["items"];
                        for row in sec["rows"].as_array().expect("rows") {
                            for cell in row.as_array().expect("row") {
                                assert!(type_admits(cell_schema, cell), "cell {cell} rejected by {cell_schema:#}");
                            }
                        }
                    }
                    "kv" => {
                        let item_schema = resolve(&root, &branch["properties"]["items"]["items"]);
                        let val_schema = &item_schema["properties"]["value"];
                        for item in sec["items"].as_array().expect("items") {
                            assert_object_matches(&root, item_schema, item);
                            assert!(type_admits(val_schema, &item["value"]), "kv value rejected: {item}");
                        }
                    }
                    "text" => {
                        assert!(type_admits(&branch["properties"]["text"], &sec["text"]));
                    }
                    other => panic!("unexpected section kind `{other}`"),
                }
            }
        }
    }
}

// Real JSON Schema 2020-12 validation. The structural checks above compare keys by hand; these run every published
// schema through a validator, so `type`, `const`, `oneOf`, `required`, integer bounds and `$ref`s are all enforced the
// way an MCP client would enforce them.

/// `T`'s published schema, checked against the 2020-12 meta-schema and compiled into a validator.
fn validator<T: schemars::JsonSchema>() -> jsonschema::Validator {
    let schema = serde_json::to_value(schemars::schema_for!(T)).expect("schema serializes");
    let name = std::any::type_name::<T>();
    if let Err(e) = jsonschema::draft202012::meta::validate(&schema) {
        panic!("{name}: schema is not valid JSON Schema 2020-12: {e}\n{schema:#}");
    }
    jsonschema::draft202012::new(&schema).unwrap_or_else(|e| panic!("{name}: schema does not compile: {e}"))
}

#[track_caller]
fn assert_valid(v: &jsonschema::Validator, instance: &serde_json::Value) {
    let errors: Vec<String> = v.iter_errors(instance).map(|e| e.to_string()).collect();
    assert!(errors.is_empty(), "schema rejects the wire form: {errors:#?}\n{instance:#}");
}

#[track_caller]
fn assert_invalid(v: &jsonschema::Validator, instance: &serde_json::Value) {
    assert!(!v.is_valid(instance), "schema accepts a value that is not the wire form: {instance:#}");
}

fn json<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).expect("serializes")
}

/// Responses covering every top-level block, every section kind and every failure path that still renders JSON.
fn responses() -> Vec<michi_core::AgentResponse> {
    use michi_core::kv::KvItem;
    use michi_core::toon::Value;
    use michi_core::{
        AgentResponse, BudgetSummary, CompletedOp, FailedOp, PartialSuccess, ProvenanceBlock, Section, SkippedOp,
        StatusItem, StatusResponse,
    };

    let full = AgentResponse::new("brief")
        .error(DomainError::new(ErrorCode::ExternalFailure, "partial").cause("upstream 503"))
        .section(
            Section::toon(
                "symbols",
                vec!["name".into(), "line".into(), "big".into(), "score".into(), "ok".into(), "none".into()],
                vec![vec![
                    Value::from("Foo"),
                    Value::Int(-12),
                    Value::UInt(u64::MAX),
                    Value::Float(f64::NAN),
                    Value::Bool(true),
                    Value::Null,
                ]],
            )
            .total_count(Some(40)),
        )
        .section(Section::kv(
            "meta",
            vec![
                KvItem::new("k", KvValue::Text("v".into())),
                KvItem::new("dur", KvValue::Duration(std::time::Duration::from_millis(1500))),
                KvItem::new("missing", KvValue::Missing),
                KvItem::new("nan", KvValue::Float(f64::NAN, 2)),
                KvItem::new("on", KvValue::Bool(false)),
            ],
        ))
        .section(Section::text("summary", "all good"))
        .budget(BudgetSummary::new().tokens_used(812).max_tokens(1000).bytes_used(3).max_bytes(9).max_items(2))
        .provenance(ProvenanceBlock::new().entry("analyzer", "ra").fingerprint("abc123"))
        .hint("narrow query")
        .recovery_hint(RecoveryHint::new("search").param("limit", KvValue::Int(5)).reason("smaller page"));
    let partial = PartialSuccess::try_new(
        vec![CompletedOp::new(0, "a")],
        vec![FailedOp::new(1, "b", "boom").recovery(RecoveryHint::new("retry_b"))],
        vec![SkippedOp::new(2, "c").reason("after b")],
    )
    .expect("distinct op indices");
    vec![
        AgentResponse::new("items"),
        full,
        AgentResponse::new("t").items(vec![vec![Value::from("x"), Value::Int(1)]], &["name", "n"]),
        AgentResponse::new("t").kv_items(vec![KvItem::new("a", KvValue::Int(1))]),
        AgentResponse::new("t").status(StatusResponse::new(
            "tool",
            "desc",
            vec![StatusItem::new("up", KvValue::Bool(true))],
        )),
        AgentResponse::new("t").already_done("deploy", "deployed earlier"),
        AgentResponse::new("t").partial_success("batch", partial),
        AgentResponse::new("t").truncation_hint("ask for fewer"),
        // Validation failures still render a JSON document; it must match the schema too.
        AgentResponse::new("help"),
        AgentResponse::new("t").kv_items(vec![KvItem::new("a", KvValue::Int(1)), KvItem::new("a", KvValue::Int(2))]),
        AgentResponse::new("t").section(Section::toon("error", vec!["a".into()], vec![vec![Value::from("x")]])),
    ]
}

#[test]
fn agent_response_json_and_call_tool_result_validate_against_their_schemas() {
    let response_schema = validator::<michi_core::AgentResponse>();
    let result_schema = validator::<CallToolResult>();
    let block_schema = validator::<ContentBlock>();
    let audience_schema = validator::<Audience>();
    for resp in responses() {
        let rendered: serde_json::Value =
            serde_json::from_str(&resp.render(michi_core::OutputFormat::Json)).expect("render(Json) is JSON");
        assert_valid(&response_schema, &rendered);

        let result = resp.to_call_tool_result(michi_core::StructuredContent::Include);
        let structured: serde_json::Value =
            serde_json::from_str(result.structured_content.as_ref().expect("structured content").as_str())
                .expect("structured content is JSON");
        assert_valid(&response_schema, &structured);
        let wire = json(&result);
        assert_valid(&result_schema, &wire);
        for block in &result.content {
            assert_valid(&block_schema, &json(block));
        }
        for audience in wire["content"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|b| b["annotations"]["audience"].as_array().cloned().unwrap_or_default())
        {
            assert_valid(&audience_schema, &audience);
        }
    }
}

#[test]
fn domain_error_and_recovery_hint_validate_against_their_schemas() {
    let error_schema = validator::<DomainError>();
    let hint_schema = validator::<RecoveryHint>();
    let code_schema = validator::<ErrorCode>();
    for err in domain_errors() {
        let rendered: serde_json::Value =
            serde_json::from_str(&err.render(michi_core::OutputFormat::Json)).expect("render_json is JSON");
        assert_valid(&error_schema, &rendered);
        assert_valid(&error_schema, &json(&err));
        for hint in rendered["recovery"].as_array().expect("recovery is an array") {
            assert_valid(&hint_schema, hint);
        }
    }
    for code in ErrorCode::ALL {
        assert_valid(&code_schema, &serde_json::json!(code.label()));
        let err: serde_json::Value =
            serde_json::from_str(&DomainError::new(code, "m").render(michi_core::OutputFormat::Json)).expect("JSON");
        assert_valid(&error_schema, &err);
    }
}

#[test]
fn value_types_validate_against_their_schemas() {
    use michi_core::toon::Value;
    use michi_core::{BudgetSummary, Hint, ProvenanceBlock, ProvenanceEntry};

    let kv = validator::<KvValue>();
    for value in [
        KvValue::Text("t\n\"q\"".into()),
        KvValue::Int(i64::MIN),
        KvValue::Int(i64::MAX),
        KvValue::Float(0.25, 2),
        KvValue::Float(f64::NAN, 0),
        KvValue::Float(f64::INFINITY, 255),
        KvValue::Bool(true),
        KvValue::Duration(std::time::Duration::new(u64::MAX, 999_999_999)),
        KvValue::Missing,
    ] {
        assert_valid(&kv, &json(&value));
    }

    let toon = validator::<Value>();
    for value in [
        Value::from("s"),
        Value::Int(i64::MIN),
        Value::UInt(u64::MAX),
        Value::Float(f64::NEG_INFINITY),
        Value::Float(-0.5),
        Value::Bool(false),
        Value::Null,
    ] {
        assert_valid(&toon, &json(&value));
    }

    let budget = validator::<BudgetSummary>();
    assert_valid(&budget, &json(&BudgetSummary::new()));
    let all = BudgetSummary::new().max_tokens(1).max_bytes(2).max_items(3).tokens_used(4).bytes_used(u64::MAX);
    assert_valid(&budget, &json(&all.truncated(true)));

    let provenance = validator::<ProvenanceBlock>();
    assert_valid(&provenance, &json(&ProvenanceBlock::new()));
    assert_valid(&provenance, &json(&ProvenanceBlock::new().entry("a", "1").entry("b", "2").fingerprint("f")));
    assert_valid(&validator::<ProvenanceEntry>(), &json(&ProvenanceEntry::new("a", "1")));

    assert_valid(&validator::<Hint>(), &json(&Hint::new("try again")));
    let audience = validator::<Audience>();
    for a in [Audience::Assistant, Audience::User] {
        assert_valid(&audience, &json(&a));
    }
}

#[test]
fn step_status_and_its_reasons_validate_against_their_schemas() {
    use michi_core::pipeline::{NotRunReason, SkipReason, StepStatus, UnknownCause};

    let status = validator::<StepStatus>();
    let (skip, not_run, unknown) =
        (validator::<SkipReason>(), validator::<NotRunReason>(), validator::<UnknownCause>());
    for s in StepStatus::ALL {
        assert_valid(&status, &json(&s));
        match s {
            StepStatus::Skipped(r) => assert_valid(&skip, &json(&r)),
            StepStatus::NotRun(r) => assert_valid(&not_run, &json(&r)),
            StepStatus::OutcomeUnknown(r) => assert_valid(&unknown, &json(&r)),
            _ => {}
        }
    }
}

/// The validator is not vacuous: values that are not the wire form fail it.
#[test]
fn schemas_reject_values_that_are_not_the_wire_form() {
    use michi_core::pipeline::StepStatus;
    use michi_core::toon::Value;
    use serde_json::json as j;

    let response = validator::<michi_core::AgentResponse>();
    let rendered: serde_json::Value =
        serde_json::from_str(&michi_core::AgentResponse::new("b").render(michi_core::OutputFormat::Json))
            .expect("JSON");
    assert_valid(&response, &rendered);
    let mut wrong_flag = rendered.clone();
    wrong_flag["isError"] = j!("no");
    assert_invalid(&response, &wrong_flag);
    let mut no_body = rendered;
    no_body.as_object_mut().expect("object").remove("body");
    assert_invalid(&response, &no_body);
    assert_invalid(
        &response,
        &j!({"body": "b", "hints": [], "recovery": [], "isError": false,
        "sections": [{"kind": "toon", "name": "x"}]}),
    );

    let error = validator::<DomainError>();
    let mut bad_code: serde_json::Value =
        serde_json::from_str(&DomainError::new(ErrorCode::NotFound, "m").render(michi_core::OutputFormat::Json))
            .expect("JSON");
    bad_code["error"]["code"] = j!("exploded");
    assert_invalid(&error, &bad_code);
    assert_invalid(&validator::<ErrorCode>(), &j!("NotFound"));

    assert_invalid(&validator::<CallToolResult>(), &j!({"content": [{"type": "image", "text": "x"}]}));
    assert_invalid(&validator::<ContentBlock>(), &j!({"type": "text"}));
    assert_invalid(&validator::<Audience>(), &j!("robot"));
    assert_invalid(&validator::<RecoveryHint>(), &j!({"params": {}}));
    assert_invalid(&validator::<KvValue>(), &j!({"Int": 1.5}));
    assert_invalid(&validator::<KvValue>(), &j!({"Float": [1.5, 256]}));
    assert_invalid(&validator::<Value>(), &j!({"UInt": -1}));
    assert_invalid(&validator::<Value>(), &j!({"Int": 9_223_372_036_854_775_808_u64}));
    assert_invalid(&validator::<michi_core::BudgetSummary>(), &j!({"maxTokens": 1}));
    assert_invalid(&validator::<michi_core::ProvenanceBlock>(), &j!({"fingerprint": "f"}));
    assert_invalid(&validator::<michi_core::Hint>(), &j!(1));
    assert_invalid(&validator::<StepStatus>(), &j!("exploded"));
    assert_invalid(&validator::<StepStatus>(), &j!({"skipped": "exploded"}));
}
