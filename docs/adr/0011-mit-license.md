# 11. License every michi package under MIT

Status: Accepted. Supersedes [ADR 3](0003-fsl-1-1-mit-license.md).

## Context

ADR 3 put the workspace under FSL-1.1-MIT so that FSL-licensed suite tools could link michi without the AGPL conflict. `michi-graph` was later carved out as MIT, because permissive crates depend on it. That left a split: one MIT crate inside a source-available family, a CI check to keep the split honest, and a non-compete clause ("Excluded Purpose") that a consumer has to read, and often ask counsel about, before depending on `michi-core`.

michi is a library other tools build on: its value grows with the number of tools that adopt it, and ADR 9 makes 1.0 depend on independent consumers. A source-available license is a reason for some of them not to start. FSL is not an OSI license, so organisations that allow only OSI licenses cannot use michi at all, and FSL code cannot be combined into Apache-2.0 or GPL projects the way MIT code can.

Every commit by a person is the maintainer's, so the maintainer can relicense without anyone else's agreement.

## Decision

Every michi package is MIT from 0.13.0 on: `michi-core`, `michi-pipeline`, `michi-graph` and `@orin-dx/michi` with its six platform packages. Each ships the same `LICENSE` file, and `crates/michi-core/tests/license_copies.rs` keeps the copies equal.

Releases up to 0.12.x keep the license they shipped with. FSL-1.1-MIT already turns each of them into MIT two years after its release.

No published crate may depend on a non-permissive crate. `just check-graph-license` and its CI job now check `michi-core` and `michi-pipeline` as well as `michi-graph`, and `deny.toml` no longer allows FSL-1.1-MIT.

## Alternatives

- **Keep FSL-1.1-MIT, with `michi-graph` as the MIT exception.** Keeps the non-compete clause, which is a reason for tools to pass on michi, for little protection: michi is a library, not a hosted service someone could resell.
- **`MIT OR Apache-2.0`, the usual dual license for Rust crates.** Adds Apache-2.0's explicit patent grant. Rejected for now because MIT alone already avoids the conflicts that prompted the change, and one license is simpler to state across crates.io and npm. Adding Apache-2.0 later is a widening the maintainer can still choose.
- **Apache-2.0 alone.** Its patent and NOTICE terms are heavier than a small library needs, and it is incompatible with GPL-2.0-only projects.

## Consequences

- The license split, its CI check written for one crate and the "Excluded Purpose" paragraph in the README are gone.
- A competitor may offer michi's functionality commercially. That was the protection FSL gave, and it is given up deliberately.
- Lumen and Wisp, FSL tools that link michi, are unaffected: FSL code may depend on MIT code.

## Sources

- [ADR 3](0003-fsl-1-1-mit-license.md) and `docs/spec/06-decisions.md`, "Resolved 2026-09-04 — License changed from AGPL-3.0-or-later to FSL-1.1-MIT" and "Resolved 2026-10-22 — michi-graph: an MIT leaf crate"
- [Rust API Guidelines, C-PERMISSIVE](https://rust-lang.github.io/api-guidelines/necessities.html#crate-and-its-dependencies-have-a-permissive-license-c-permissive)
- [Functional Source License 1.1](https://fsl.software/)
