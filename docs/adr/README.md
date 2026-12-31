# Architecture decision records

ADRs record decisions that shape the workspace and would be costly or confusing to reverse. Current behavior belongs in [`docs/spec/`](../spec/README.md); workspace structure belongs in [`ARCHITECTURE.md`](../../ARCHITECTURE.md).

Write an ADR when a decision changes crate boundaries, dependencies, public contracts, licensing, security, or another cross-cutting constraint. Do not record local implementation choices or every resolved API detail.

Use `Proposed` while a decision is under review and `Accepted` once it is implemented. To change an accepted decision, add a new ADR that names the one it supersedes; preserve the old record. Cite the source and alternatives considered.

## Decisions

| ADR | Decision | Status |
| --- | --- | --- |
| [0001](0001-async-pipeline-separate-crate.md) | Keep async pipeline execution in its own crate. | Accepted; dependency detail amended by ADR 5 |
| [0002](0002-consumer-integration-before-crates-io.md) | Require an external consumer integration before the first crates.io release. | Superseded by ADR 4 |
| [0003](0003-fsl-1-1-mit-license.md) | License the workspace under FSL-1.1-MIT. | Superseded by ADR 11 |
| [0004](0004-publish-before-consumer-integration.md) | Publish an initial version before requiring downstream integration. | Accepted |
| [0005](0005-two-crates-one-version.md) | Publish `michi-core` and `michi-pipeline` on one version; no facade. Amends ADR 1's dependency detail. | Accepted; amended: `michi-graph` joined the group |
| [0006](0006-toon-4-4-conformance.md) | Every agent-facing block is TOON 4.4 encoder output; no michi dialect. | Accepted |
| [0007](0007-pipeline-plans-records-replay.md) | Run pipelines from a validated plan into a strict run record, with one replay rule for retries and resume. | Accepted; amended in 0.5 |
| [0008](0008-capacity-limits.md) | Cap core document shapes and give every NAPI call a length and byte budget. | Accepted |
| [0009](0009-v1-positioning-and-criteria.md) | Position michi as a response contract with a pluggable body encoding, and earn 1.0 by use. | Proposed; envelope deferral superseded by ADR 10 |
| [0010](0010-response-envelope-accepted.md) | Build the multi-section response envelope (sections, budget, provenance) now. Supersedes ADR 9's "stays a proposal" line. | Accepted |
| [0011](0011-mit-license.md) | License every michi package under MIT from 0.13.0 on. Supersedes ADR 3. | Accepted |
