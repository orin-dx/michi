---
michi-core: minor
michi-node: minor
---

**One value type for every cell: list cells, KV items, status items and recovery-hint parameters now all take `Value`.** A fixed-decimal number or a duration renders the same token wherever you put it, instead of only where the old KV type allowed it.

- Why it matters: precision and duration used to work in KV items only, so a value moved between a list and a KV block could render differently. One type removes that gap.
- Limits: rendered output is unchanged, with one Rust exception: a `Duration` status value is never cut by `truncate_cells_at` (below). In JS, only list cells change (below).

**Rust (`michi-core`)**

**Breaking:** `kv::KvValue` is removed. `toon::Value` (also `michi_core::Value`) replaces it in `KvItem`, `StatusItem` and `RecoveryHint` parameters. `RecoveryHint::params()` now returns `&[(String, Value)]`. Replace each variant:

- `KvValue::Text(s)` -> `Value::Str(s.into())`, or pass the string directly.
- `KvValue::Int(n)` -> `Value::Int(n)`; `KvValue::Bool(b)` -> `Value::Bool(b)`; `KvValue::Missing` -> `Value::Null`.
- `KvValue::Float(f, KvValue::FULL_PRECISION)` -> `Value::Float(f)`. `KvValue::FULL_PRECISION` is gone.
- `KvValue::Float(f, d)` -> `Value::fixed(f, d)` (the variant is `Value::Fixed { value, places }`).
- `KvValue::Duration(d)` -> `Value::Duration(d)`, or `d.into()`.

`KvItem::new`, `StatusItem::new` and `RecoveryHint::param` now take `impl Into<Value>`, so `.param("state", "open")` works without wrapping.

- New: `Value::UInt` is accepted in KV items, status items and recovery-hint parameters. `Value::Fixed` and `Value::Duration` are accepted in list cells.
- Rendered change: a `Duration` status value is no longer cut by `AgentResponse::truncate_cells_at`. It renders whole (`1.5s`, not `1.…`) and is not listed in the `truncated` block, as numbers never were. Only a cap shorter than the duration shows it (the default cap is 200).
- Recovery-hint parameters read from JSON keep an integer past `i64::MAX` exactly, as `Value::UInt`. Before, one with an exact float form became a `Float` (so `9223372036854775808` rendered `9223372036854776000`) and any other was rejected.
- `Value` is `#[non_exhaustive]`: an exhaustive `match` on it gains arms for `Fixed` and `Duration`.

**Breaking:** with the `serde` feature, `KvValue`'s serialized forms (`Text`, `Missing`, the `[f64, u8]` tuple) are gone. Serialized `KvValue` JSON you stored no longer deserializes; rewrite it to the `Value` form. `Value` gains `{"Fixed":{"value":...,"places":...}}` and `{"Duration":{"secs":...,"nanos":...}}`. A non-finite `value` is written as `"NaN"`, `"Infinity"` or `"-Infinity"`.

**JS (`@orin-dx/michi`)**

**Breaking:** a list cell (`items()` rows and `renderToon`) with `decimalsVal` now rounds to it: `3.14159` with `decimalsVal: 2` renders `3.14`. Before, lists ignored `decimalsVal` and rendered the full value. Drop `decimalsVal` from list cells where you want the full number. KV and status values are unchanged, and no API shapes change. An exact tie rounds to the even digit, as KV values always did: `0.125` with `decimalsVal: 2` renders `0.12`, where `toFixed(2)` gives `0.13`.
