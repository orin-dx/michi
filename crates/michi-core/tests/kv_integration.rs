use michi_core::kv::{render_kv, KvItem};
use michi_core::Value;

fn kv(items: &[KvItem]) -> String {
    render_kv(items).expect("valid items")
}

#[test]
fn single_item_renders() {
    let items = vec![KvItem::new("id", Value::from("abc-123"))];
    assert_eq!(kv(&items), "id: abc-123");
}

#[test]
fn multiple_items_render_in_order_with_one_space_after_each_colon() {
    let items = vec![
        KvItem::new("id", Value::from("abc-123")),
        KvItem::new("title", Value::from("Fix login")),
        KvItem::new("state", Value::from("open")),
        KvItem::new("count", Value::Int(3)),
    ];
    assert_eq!(kv(&items), "id: abc-123\ntitle: Fix login\nstate: open\ncount: 3");
}

#[test]
fn missing_value_renders_as_null() {
    let items = vec![KvItem::new("assignee", Value::Null)];
    assert_eq!(kv(&items), "assignee: null");
}

#[test]
fn bool_values_render_as_words() {
    let items = vec![KvItem::new("active", Value::Bool(true)), KvItem::new("archived", Value::Bool(false))];
    assert_eq!(kv(&items), "active: true\narchived: false");
}

#[test]
fn empty_slice_returns_empty_string() {
    assert_eq!(kv(&[]), "");
}
