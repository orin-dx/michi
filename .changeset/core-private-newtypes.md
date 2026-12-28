---
michi-core: minor
---

**Encapsulated `Hint`, `IdempotencyKey`, and `Sensitive<T>` representations.** Their inner tuple fields are now private behind constructors and explicit accessors.

**Breaking:** `Hint(s)`, `IdempotencyKey(s)`, `Sensitive(v)`, and `.0` field access no longer compile. Use `Hint::new(s)` / `.as_str()` / `.into_inner()`, `IdempotencyKey::new(s)` / `.as_str()` / `.into_inner()`, and `Sensitive::new(v)` / `.expose()` / `.into_inner()`.

- `Hint` now derives `Eq` and `Hash` and implements `AsRef<str>`.
- `IdempotencyKey` now implements `Display` and `AsRef<str>`.
- `Sensitive<T>` implements `From<T>` and requires `.expose()` or `.into_inner()` before reading the wrapped value.
