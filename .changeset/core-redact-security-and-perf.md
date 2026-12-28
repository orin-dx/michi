---
michi-core: patch
---

**Hardened secret redaction and cut allocations on clean text.** Fixes three bypasses in `redact_url_userinfo` and `redact_common_shapes` and removes redundant passes and allocations when text contains no secrets.

- JSON-escaped quotes inside URL passwords (such as `{"url":"postgres://user:p\"w@host/db"}`) no longer prevent userinfo redaction.
- Quoted credentials after authentication scheme headers (such as `Authorization: Bearer "..."` and `Authorization: Basic '...'`) now redact the secret inside the quotes instead of redacting the scheme word.
- `Bearer` token redaction now matches ASCII case-insensitively across spaces and tabs, and JSON-in-JSON values containing `\\\"` no longer terminate early and leak the trailing secret.
- Clean text now runs in a single pass with zero intermediate allocations in `redact_common_shapes`, stack-normalized key checks in `redact_secret_pairs`, and a first-byte bitset with bulk span copying in `redact_secrets`.
