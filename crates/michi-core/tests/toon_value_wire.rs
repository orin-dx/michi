//! `Value` serde must round-trip exactly, including non-finite floats in `Float` and `Fixed`, while the rendered TOON
//! keeps `null` for them, and its schema must describe that wire form. f32-origin floats render with f32's shortest
//! digits.

use michi_core::toon::{render_toon, ToonOptions, Value};

#[cfg(feature = "serde")]
fn round_trip(v: &Value) -> (String, Value) {
    let json = serde_json::to_string(v).expect("serializes");
    let back = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json} must deserialize: {e}"));
    (json, back)
}

#[cfg(feature = "serde")]
#[test]
fn non_finite_floats_serialize_as_named_strings_and_round_trip() {
    let (json, back) = round_trip(&Value::Float(f64::NAN));
    assert_eq!(json, r#"{"Float":"NaN"}"#);
    assert!(matches!(back, Value::Float(f) if f.is_nan()), "{back:?}");
    for (f, token) in [(f64::INFINITY, "Infinity"), (f64::NEG_INFINITY, "-Infinity")] {
        let (json, back) = round_trip(&Value::Float(f));
        assert_eq!(json, format!(r#"{{"Float":"{token}"}}"#));
        assert_eq!(back, Value::Float(f));
    }
    let (json, back) = round_trip(&Value::Float(1.25));
    assert_eq!(json, r#"{"Float":1.25}"#, "finite floats stay JSON numbers");
    assert_eq!(back, Value::Float(1.25));
    assert!(serde_json::from_str::<Value>(r#"{"Float":"nan"}"#).is_err());
}

#[cfg(feature = "serde")]
#[test]
fn fixed_serializes_as_a_struct_variant_and_round_trips() {
    let (json, back) = round_trip(&Value::fixed(1.25, 2));
    assert_eq!(json, r#"{"Fixed":{"value":1.25,"places":2}}"#);
    assert_eq!(back, Value::fixed(1.25, 2));
    let (json, back) = round_trip(&Value::fixed(f64::NAN, 2));
    assert_eq!(json, r#"{"Fixed":{"value":"NaN","places":2}}"#);
    assert!(matches!(back, Value::Fixed { value, places: 2 } if value.is_nan()), "{back:?}");
    for (f, token) in [(f64::INFINITY, "Infinity"), (f64::NEG_INFINITY, "-Infinity")] {
        let (json, back) = round_trip(&Value::fixed(f, 3));
        assert_eq!(json, format!(r#"{{"Fixed":{{"value":"{token}","places":3}}}}"#));
        assert_eq!(back, Value::fixed(f, 3));
    }
    let (_, back) = round_trip(&Value::fixed(-0.0, 0));
    assert!(matches!(back, Value::Fixed { value, places: 0 } if value == 0.0 && value.is_sign_negative()), "{back:?}");
    for bad in [
        r#"{"Fixed":{"value":"nan","places":2}}"#,
        r#"{"Fixed":{"value":"1.5","places":2}}"#,
        r#"{"Fixed":{"value":null,"places":2}}"#,
        r#"{"Fixed":{"value":1.5,"places":256}}"#,
    ] {
        assert!(serde_json::from_str::<Value>(bad).is_err(), "{bad} must be rejected");
    }
}

#[cfg(feature = "serde")]
#[test]
fn duration_uses_the_std_duration_form_and_round_trips() {
    let (json, back) = round_trip(&Value::Duration(std::time::Duration::from_millis(1500)));
    assert_eq!(json, r#"{"Duration":{"secs":1,"nanos":500000000}}"#);
    assert_eq!(back, Value::Duration(std::time::Duration::from_millis(1500)));
}

#[cfg(feature = "serde")]
#[test]
fn every_variant_round_trips() {
    for v in [
        Value::from("t"),
        Value::Int(-7),
        Value::UInt(u64::MAX),
        Value::Float(f64::MAX),
        Value::Float(5e-324),
        Value::fixed(f64::MAX, 255),
        Value::Duration(std::time::Duration::from_nanos(1)),
        Value::Bool(true),
        Value::Null,
    ] {
        assert_eq!(round_trip(&v).1, v);
    }
}

#[test]
#[allow(clippy::approx_constant)] // 3.14159 is a fixture value, not pi
fn fixed_and_duration_render_the_same_token_in_a_list_and_a_kv_block() {
    let cells = [
        (Value::fixed(3.14159, 2), "3.14"),
        (Value::fixed(1.5, 3), "1.5"),
        (Value::fixed(1e-300, 2), "0"),
        (Value::fixed(f64::NAN, 2), "null"),
        (Value::Duration(std::time::Duration::from_millis(1500)), "1.5s"),
    ];
    for (cell, token) in cells {
        let opts = ToonOptions::new("t", vec!["v".into()], vec![vec![cell.clone()]]).max_cell_len(1);
        assert_eq!(render_toon(&opts).unwrap(), format!("t[1]{{v}}:\n  {token}"), "{cell:?}: never cut");
        let kv = michi_core::render_kv(&[michi_core::KvItem::new("v", cell.clone())]).unwrap();
        assert_eq!(kv, format!("v: {token}"), "{cell:?}");
        assert_eq!(cell.to_string(), token, "{cell:?}");
    }
}

#[test]
fn non_finite_floats_still_render_as_null() {
    let opts =
        ToonOptions::new("t", vec!["v".into()], vec![vec![Value::Float(f64::NAN)], vec![Value::Float(f64::INFINITY)]]);
    assert_eq!(render_toon(&opts).unwrap(), "t[2]{v}:\n  null\n  null");
}

#[cfg(feature = "schemars")]
fn variant_schema<'a>(root: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    root["oneOf"]
        .as_array()
        .expect("externally tagged enum")
        .iter()
        .find_map(|s| s["properties"].get(name))
        .unwrap_or_else(|| panic!("{name} variant: {root:#}"))
}

#[cfg(feature = "schemars")]
fn assert_number_or_named_string(schema: &serde_json::Value) {
    let alternatives = schema["anyOf"].as_array().unwrap_or_else(|| panic!("number or named string: {schema:#}"));
    assert!(alternatives.iter().any(|a| a["type"] == "number"), "{schema:#}");
    assert!(
        alternatives.iter().any(|a| a["enum"] == serde_json::json!(["NaN", "Infinity", "-Infinity"])),
        "{schema:#}"
    );
}

#[cfg(feature = "schemars")]
#[test]
fn schema_allows_the_named_non_finite_strings_for_fixed() {
    let root = serde_json::to_value(schemars::schema_for!(Value)).expect("schema serializes");
    let fixed = variant_schema(&root, "Fixed");
    assert_number_or_named_string(&fixed["properties"]["value"]);
    assert_eq!(fixed["properties"]["places"]["maximum"], 255, "{fixed:#}");
}

#[cfg(feature = "schemars")]
#[test]
fn schema_allows_the_named_non_finite_strings_for_the_float() {
    let root = serde_json::to_value(schemars::schema_for!(Value)).expect("schema serializes");
    let float = root["oneOf"]
        .as_array()
        .expect("externally tagged enum")
        .iter()
        .find_map(|s| s["properties"].get("Float"))
        .unwrap_or_else(|| panic!("Float variant: {root:#}"));
    let alternatives = float["anyOf"].as_array().unwrap_or_else(|| panic!("number or named string: {float:#}"));
    assert!(alternatives.iter().any(|a| a["type"] == "number"), "{float:#}");
    assert!(alternatives.iter().any(|a| a["enum"] == serde_json::json!(["NaN", "Infinity", "-Infinity"])), "{float:#}");
}

#[test]
fn f32_values_render_with_f32_shortest_digits() {
    assert_eq!(Value::from(0.1f32).to_string(), "0.1");
    assert_eq!(Value::from(1.1f32).to_string(), "1.1");
    assert_eq!(Value::from(16_777_217f32).to_string(), "16777216");
    assert_eq!(Value::from(f32::NAN).to_string(), "null");
    assert_eq!(Value::from(f32::MAX).to_string(), "3.4028235e+38");
    assert_eq!(Value::from(1e-7f32).to_string(), "1e-7");
}

#[cfg(feature = "serde")]
#[test]
fn list_renders_f32_fields_with_f32_shortest_digits() {
    #[derive(serde::Serialize)]
    struct Row {
        ratio: f32,
    }
    let out = michi_core::toon::list("row", &[Row { ratio: 0.1 }, Row { ratio: 2.5 }]).unwrap();
    assert_eq!(out, "row[2]{ratio}:\n  0.1\n  2.5");
}
