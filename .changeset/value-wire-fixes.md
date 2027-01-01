---
michi-core: patch
---

**A recovery hint with an unsigned parameter above `i64::MAX` now reads back from its own JSON, and the `Value::Duration` schema matches what deserializing accepts.**

- A JSON integer that fits `u64` now deserializes as the exact `Value::UInt`. Before, a `RecoveryHint` param above `i64::MAX` serialized to JSON that did not read back as the same value.
- With the `schemars` feature, the `Value::Duration` schema requires `secs` (a `u64`) and `nanos` (below 1,000,000,000) and allows no other field, so it no longer accepts values deserializing rejects.
- Documented: `Value::Fixed` (and JS `decimalsVal`) rounds an exact tie to the even digit, unlike JavaScript's `toFixed`. `0.125` at 2 places renders `0.12`.
