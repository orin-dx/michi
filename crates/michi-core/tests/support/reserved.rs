//! The root keys michi reserves, read from the library's own error message so a test never keeps a second list that
//! can drift from `toon::RESERVED_ROOT_KEYS` (which is crate-private).

use michi_core::toon::{render_toon, ToonOptions};
use std::sync::LazyLock;

static KEYS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let err = render_toon(&ToonOptions::new("help", Vec::new(), Vec::new())).expect_err("`help` is a reserved key");
    let msg = err.to_string();
    let list = msg
        .rsplit_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .unwrap_or_else(|| panic!("InvalidTypeName lists the reserved keys in parentheses: {msg}"));
    list.split(", ").map(String::from).collect()
});

/// Every reserved root key, in the library's order.
pub fn reserved_root_keys() -> &'static [String] {
    &KEYS
}

/// Whether `name` is a reserved root key.
pub fn is_reserved_root_key(name: &str) -> bool {
    KEYS.iter().any(|k| k == name)
}
