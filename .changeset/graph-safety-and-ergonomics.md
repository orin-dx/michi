---
michi-graph: minor
---

**`michi-graph` safety, ergonomics, and canonical kinded hashing.** Widens internal CSR offsets to `usize`, relaxes `Violations::display_with` to accept borrowing closures, and adds `Dag::canonical_edges`, `Graph::edges`, and `Violations::len` / `is_empty`.

- **Canonical hashing for kinded DAGs:** `Dag::canonical_edges()` yields each node's key with its kept `(prerequisite, kind)` edges sorted by prerequisite key then kind (isolated nodes included), complementing `Dag::canonical()` which ignores edge kinds.
- **Borrowing closures in `Violations::display_with`:** dropped the `'static` bound so formatters can borrow local lookup tables directly instead of cloning them into the closure.
- **Read-only inspection helpers:** added `Graph::edges()` to iterate resolved `EdgeRef`s in declaration order and `Violations::len()` / `Violations::is_empty()`.
- **Overflow-free CSR offsets:** widened `Csr` and `EdgeKinds` offset tables from `u32` to `usize`, matching `Layers`.
