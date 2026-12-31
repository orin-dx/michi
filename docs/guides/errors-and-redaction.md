# Errors, Retries, and Redaction

This guide explains how to build agent-readable errors with `DomainError`, classify HTTP retries safely, generate deterministic idempotency keys, and understand the exact boundaries of michi's trust model and redaction helpers.

## Structured errors (`DomainError`)

`DomainError` separates **why it happened** (`causes`) from **what the agent should do next** (`hints` and `recovery`). Its fields are private so the retry flag and built-in hints stay consistent for the life of the value:

```rust
use std::time::Duration;
use michi_core::kv::KvValue;
use michi_core::{DomainError, ErrorCode, OutputFormat, RecoveryHint};

let err = DomainError::new(ErrorCode::RateLimited, "GitHub API rate limit reached")
    .cause("x-ratelimit-remaining: 0")
    .retry_after(Some(Duration::from_secs(60)))
    .hint("Wait 60 seconds or narrow the query with `state=open`")
    .recovery(RecoveryHint::new("list_issues").param("state", KvValue::Text("open".into())));

let text = err.render(OutputFormat::Text);
let json = err.render(OutputFormat::Json);
```

### Default retryability and `Timeout` ambiguity

`is_retryable()` means "calling again is expected to help **without repeating a side effect**." Only `ErrorCode::RateLimited` and `ErrorCode::Unavailable` default to `retryable: true`, because they mean the request was not processed.

Every other code — including `Timeout` and `ExternalFailure` — defaults to `retryable: false`:

- A fresh `Timeout` has `ErrorClass::Ambiguous` and automatically carries `MAY_HAVE_TAKEN_EFFECT_HINT` (_"the operation may have taken effect; verify whether it completed before retrying, unless it is idempotent"_).
- If the operation is safe to repeat (a read, or a write carrying an idempotency key), call `.retryable(true)`. That moves the error to `ErrorClass::Transient` and removes `MAY_HAVE_TAKEN_EFFECT_HINT`.
- Use `.context("fetching user profile")` to prepend context to `message` while keeping `causes`, `hints`, `recovery`, and `retryable` intact.

## HTTP retry rules and `Retry-After`

### Why HTTP 500 is not retryable

`michi_core::resilience::is_retryable_status(status)` returns `true` only for **429, 502, 503, and 504**:

- **429 and 503** signal that the server did not process the request and you should try later. (Note: if a non-idempotent request sits behind a proxy or CDN that returns 503 after the origin committed, treat it as ambiguous instead — see [Resumable pipelines](resumable-pipelines.md#handling-503-behind-a-proxy-or-cdn).)
- **502 and 504** are retryable only for **idempotent** requests (`GET`, `PUT`, `DELETE`, or requests with an idempotency key), because the upstream may have applied the request before the gateway failed (RFC 9110 §15.6).
- **500** (and other 5xx codes) is **not** retryable by default: a server error says nothing about whether the request already took effect, and repeating a broken request often either duplicates side effects or hits the same bug again.
- **4xx** codes other than 429 (including 408) are not retryable by default.

### Parsing `Retry-After` and computing backoff

`parse_retry_after(header_value)` (and `parse_retry_after_at(header_value, now)` for deterministic tests) parses RFC 9110 `Retry-After` headers in all four standard formats:

- **Delay-seconds:** ASCII digits only, e.g. `"120"` (saturates at `u64::MAX` seconds; leading `+` is rejected).
- **IMF-fixdate:** `"Sun, 06 Nov 1994 08:49:37 GMT"` (fixed-width digit fields).
- **RFC 850:** `"Sunday, 06-Nov-94 08:49:37 GMT"` (two-digit years resolve within 50 years of `now`).
- **asctime:** `"Sun Nov  6 08:49:37 1994"` (interpreted as GMT).

A date in the past (including before 1970) returns `Some(Duration::ZERO)`. Malformed strings return `None`.

Feed the parsed delay into `next_retry_delay`:

```rust
use std::time::Duration;
use michi_core::{next_retry_delay, parse_retry_after, RetryBudget, RetryConfig};

let cfg = RetryConfig::try_new(3, Duration::from_millis(500), Duration::from_secs(30), 0.2)?;
let retry_after = parse_retry_after("5");
let jitter_seed = 0.42; // supply a fresh random f64 in [0.0, 1.0] per call

if let Some(wait) = next_retry_delay(&cfg, 0, jitter_seed, retry_after) {
    // `wait` is max(exponential_backoff + jitter, retry_after), capped at cfg.max_delay()
    let _ = wait;
}

// Cap total retries across a batch so an outage doesn't trigger a retry storm:
let mut budget = RetryBudget::new(0.1, 10, 100);
budget.deposit();          // call after each success
let can_retry = budget.try_withdraw();
```

Use `RetryConfig::try_new` in Rust when you want explicit validation errors (`RetryConfigError`), or `RetryConfig::new` when silent clamping is preferred.

## Deterministic idempotency keys (`IdempotencyKey`)

`IdempotencyKey::from_hash(operation, data)` returns `"{operation}:{16 lowercase hex digits}"` computed with **64-bit FNV-1a**:

```rust
use michi_core::IdempotencyKey;

let key = IdempotencyKey::from_hash("create_issue", b"repo=orin-dx/michi&title=bug");
assert!(key.as_str().starts_with("create_issue:"));
```

- **Deterministic across processes and platforms:** unlike `std::collections::hash_map::DefaultHasher`, FNV-1a produces the exact same 16-hex-digit digest on every run, OS, and Rust version.
- **Not cryptographic:** FNV-1a is a fast, non-cryptographic 64-bit hash. Use it for deterministic deduplication keys over trusted or structured inputs — never for security tokens, password hashing, HMACs, or resisting intentional hash-collision attacks from untrusted input. If you need collision resistance against adversarial inputs, hash with SHA-256 and pass the result to `IdempotencyKey::new(...)`.

## Trust model and redaction

### Tool-author text vs. untrusted data

michi enforces a strict **syntactic** guarantee: values placed in TOON cells cannot inject extra lines, fields, or forged `help[]`/`error:` blocks. It does **not** defend against prompt injection inside cell text.

Keep these channels separate:

- **Untrusted data** (file contents, HTTP response bodies, issue titles, user input) goes in **cells**.
- **Tool-author text** (hints, recovery hints, error messages, section names, field names, KV keys, truncation hints) comes from your code — never interpolate untrusted data directly into a hint or error message.

### Converting `std::error::Error` safely

`DomainError::from_error(code, &err)` copies only the top-level `Display` string and drops the `source()` chain, because lower-level errors frequently carry connection strings, tokens, or internal paths. Opt in to the cause chain with `DomainError::from_error_with_causes(code, &err)` only when the full chain is safe to expose.

Both constructors pass every copied string through `michi_core::redact::redact_common_shapes` as a safety net (`DomainError::new`, `.cause()`, and `.hint()` take tool-author text and do **not** run redaction).

### What `michi_core::redact` covers — and what it misses

| Function | What it replaces with `[REDACTED]` |
| --- | --- |
| `redact_secrets(text, &[...])` | Every literal occurrence of secrets you already know (longest match first; idempotent when no secret contains `[`). Exact for known values. |
| `redact_url_userinfo(text)` | `user:password@` in `scheme://`, JSON-escaped `scheme:\/\/`, and percent-encoded `scheme%3A%2F%2F` URLs (up to the last `@` or `%40`, including passwords containing `@`, `/`, or quotes). Deliberately over-redacts paths containing `@` such as `https://host/pkg@1.2`. |
| `redact_common_shapes(text)` | Everything in `redact_url_userinfo`, plus values of `key=value` / `Key: value` pairs (query strings, forms, headers, JSON, fullwidth `＝`/`：`) whose key names a secret (`key`, `sig`, `auth`, `pwd`, `*_key`, `*_sig`, `*_auth`, `auth_*`, or containing `token`, `secret`, `passw`, `signature`, `apikey`, `api_key`, `credential`, `authoriz`, `cookie`), auth scheme credentials (`Basic`, `Bearer`, `Token`, `Negotiate`, `NTLM`, `Bot`, `Digest`), `Cookie:`/`Set-Cookie:` headers, well-known token prefixes (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`, `github_pat_`, `npm_`, `pypi-`, and `Bearer ` followed by 16+ token characters), and, anywhere in the text, AWS access key ids (`AKIA`/`ASIA` + 16), JWTs (`eyJ...`) and PEM private key blocks (certificates and public keys are kept). |

**What `redact_common_shapes` does NOT cover:**

- Secrets containing whitespace (e.g. `token=part1 part2` only redacts `part1`)
- Values on the line following their key (such as multi-line YAML)
- Command-line flags (`--password hunter2`)
- Percent-encoded separators (`token%3Dsecret`)
- AWS secret access keys, or other clouds' keys, outside a secret-named key/header
- Connection strings without `://`, secrets embedded in URL path segments, or values under non-matching key names (such as `session=`)
- Keys obfuscated with lookalike Unicode letters or zero-width characters, or split/encoded secrets

Treat `redact_common_shapes` as a **second line of defense**: keep secrets out of error messages first, use `redact_secrets` for any secret value your process holds, and never assume a redacted string is proven secret-free.
