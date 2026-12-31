---
michi-core: patch
michi-pipeline: patch
---

**Error text now redacts AWS access key ids, JWTs and PEM private keys.** `redact::redact_common_shapes` replaces each with `[REDACTED]` wherever it appears in the text, not only under a secret-named key or header.

- Why it matters: `DomainError::from_error` and `from_error_with_causes` apply this to the error text they copy, and `michi-pipeline` applies it when it converts a step error. A key, token or private key pasted into an error message no longer reaches the agent.
- What is matched:
  - AWS access key ids: `AKIA` or `ASIA` followed by 16 uppercase letters or digits.
  - JWTs: three or five dot-joined base64url segments, the first starting `eyJ`.
  - PEM private key blocks: from `-----BEGIN ... PRIVATE KEY-----` through its `END` line, or to the end of the text if the block is never closed. The whole block becomes one `[REDACTED]`.
- Limits: certificates and public keys are kept. Error text that held one of these strings now renders differently; there is nothing to change in your code. This is Rust-only: `@orin-dx/michi` does not expose redaction.
