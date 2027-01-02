# michi-graph

## 0.15.1

_2027-01-02 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.15.0...michi-graph@0.15.1)_

- Released together with the `michi` fixed group.

## 0.15.0

_2027-01-01 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.14.0...michi-graph@0.15.0)_

- Released together with the `michi` fixed group.

## 0.14.0

_2027-01-01 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.13.0...michi-graph@0.14.0)_

- Released together with the `michi` fixed group.

## 0.13.0

_2026-12-31 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.12.0...michi-graph@0.13.0)_

### Minor Changes

- Released together with the `michi` fixed group.

### Patch Changes

- **Every michi package is now MIT.** `michi-core`, `michi-pipeline` and `@orin-dx/michi` move from FSL-1.1-MIT to MIT, so you can use them for any purpose with no restriction. `michi-graph` was already MIT. ([#174](https://github.com/orin-dx/michi/pull/174))

  - Why it matters: FSL-1.1-MIT was source-available and barred use for a competing product or service (the "Excluded Purpose"), becoming MIT only two years after each release. MIT has no such restriction and no waiting period.
  - Applies to: releases from 0.13.0 on, for the Rust crates and the npm package alike. The `license` field in `Cargo.toml` and `package.json` and the bundled `LICENSE` files now say MIT.
  - Limits: releases up to 0.12.x keep the license they shipped with. Nothing in the API or behavior changes, and there is nothing to do to adopt this.

## 0.12.0

_2026-12-28 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.11.0...michi-graph@0.12.0)_

### Minor Changes

- **`michi-graph` safety, ergonomics, and canonical kinded hashing.** Widens internal CSR offsets to `usize`, relaxes `Violations::display_with` to accept borrowing closures, and adds `Dag::canonical_edges`, `Graph::edges`, and `Violations::len` / `is_empty`.

  - **Canonical hashing for kinded DAGs:** `Dag::canonical_edges()` yields each node's key with its kept `(prerequisite, kind)` edges sorted by prerequisite key then kind (isolated nodes included), complementing `Dag::canonical()` which ignores edge kinds.
  - **Borrowing closures in `Violations::display_with`:** dropped the `'static` bound so formatters can borrow local lookup tables directly instead of cloning them into the closure.
  - **Read-only inspection helpers:** added `Graph::edges()` to iterate resolved `EdgeRef`s in declaration order and `Violations::len()` / `Violations::is_empty()`.
  - **Overflow-free CSR offsets:** widened `Csr` and `EdgeKinds` offset tables from `u32` to `usize`, matching `Layers`.

## 0.11.0

_2026-12-28 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.10.0...michi-graph@0.11.0)_

- Released together with the `michi` fixed group.

## 0.10.0

_2026-11-15 · [compare](https://github.com/orin-dx/michi/compare/michi-graph@0.9.0...michi-graph@0.10.0)_

- Released together with the `michi` fixed group.

## 0.9.0

- Released together with the `michi` fixed group.

## 0.8.0

- Breaking: `Dag::ready_by_edge` now takes `satisfied` first and `eligible` second, the same order as `Dag::ready`. In 0.7.0 it took `ready_by_edge(eligible, satisfied)` while `ready` took `ready(satisfied, eligible)`, an easy swap to make. Migration: swap the two arguments, `dag.ready_by_edge(eligible, satisfied)` becomes `dag.ready_by_edge(satisfied, eligible)`. A call left in the old order fails to compile because the closures' shapes differ (`satisfied` takes the edge kind too). `ready`'s signature is unchanged; its docs now name each closure's role.
- Docs: the README now scopes its TOON claims to what was measured (token savings on flat, uniform 100-row lists; retrieval accuracy within noise on single-hop questions), says TOON here is for models reading tool output, and states that `michi-pipeline` resume is at-least-once per step unless the step passes its idempotency key to a downstream that deduplicates. Adds a plain License section.

## 0.7.1

- Docs and doc comments match the 0.7 code: the READMEs, crate and module docs, and the Node package's API tables list every export (`parseRetryAfter`, `nextRetryDelay`, `isRetryableStatus`, `AgentResponse.renderFor`, `.hasHumanContent`), and several comments that described removed behavior are corrected. No behavior changes.

## 0.7.0

- michi-graph: a `Dag` keeps its edges' kinds. `Dag<K, E = ()>` gains `prerequisite_edges(ix)` (every kept edge to a prerequisite with its kind) and `ready_by_edge(eligible, satisfied)`, which judges each edge with its kind, for graphs where some kinds are satisfied earlier than others (a sibling publish needs a publish issued, a tag needs it confirmed). `Graph::validate` and `validate_filtered` now return `Dag<K, E>` and need `E: Clone`; code naming `Dag<K>` for graphs without kinds is unchanged.

## 0.6.0

- Released together with the `michi` fixed group.

## 0.5.0

- michi-graph: first release. An MIT, dependency-free (`no_std` + `alloc`) crate for deterministic dependency graphs: build with `GraphBuilder`, validate into a `Dag` that reports every problem at once (duplicate nodes, unknown dependencies, self-dependencies, and cycles with members and one shortest loop), then query the topological order, layers, ready sets, ancestors and descendants. Ties break by declaration order or by key, and every output follows the choice. Edge kinds and per-validation edge filters let one graph produce several dags. See `docs/spec/09-graph.md`.
- Joined the `michi` group at this version.

