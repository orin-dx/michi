---
michi-core: patch
michi-pipeline: patch
michi-graph: patch
michi-node: patch
---

**Every michi package is now MIT.** `michi-core`, `michi-pipeline` and `@orin-dx/michi` move from FSL-1.1-MIT to MIT, so you can use them for any purpose with no restriction. `michi-graph` was already MIT.

- Why it matters: FSL-1.1-MIT was source-available and barred use for a competing product or service (the "Excluded Purpose"), becoming MIT only two years after each release. MIT has no such restriction and no waiting period.
- Applies to: releases from 0.13.0 on, for the Rust crates and the npm package alike. The `license` field in `Cargo.toml` and `package.json` and the bundled `LICENSE` files now say MIT.
- Limits: releases up to 0.12.x keep the license they shipped with. Nothing in the API or behavior changes, and there is nothing to do to adopt this.
