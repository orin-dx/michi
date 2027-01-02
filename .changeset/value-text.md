---
michi-core: minor
---

**`Value::Str` now holds a michi `Text` instead of a `compact_str::CompactString`, so no third-party type is left in michi-core's public API.** A `compact_str` upgrade can no longer break your code. Rendered output and the serde and schemars wire forms are unchanged.

**Breaking:** code that names `CompactString` to build or read a `Value` changes:

- `Value::Str(CompactString::from("x"))` -> `Value::from("x")` or `Value::Str(Text::from("x"))`. `Text` is `michi_core::Text` (also `michi_core::toon::Text`).
- `Value::from(compact)` with a `CompactString` -> `Value::from(compact.as_str())`; `From<CompactString> for Value` is gone.
- `match v { Value::Str(s) => … }` now gives a `Text`. It derefs to `str`, so `&*s`, `s.as_str()`, `s.len()` and `s == "x"` work; `s.into_string()` gives a `String`. Code that passed `s` on as a `CompactString` converts it with `CompactString::from(s.as_str())`.

`Text` converts from `&str`, `&String`, `String`, `Box<str>` and `Cow<str>`, and it compares, hashes and orders like a `str`, so a map keyed by `Text` can be read with a `&str`.
