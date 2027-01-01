---
michi-core: patch
michi-node: patch
---

**Secret redaction now catches AWS key ids, JWTs, GitHub and npm tokens and PEM private keys that sit right after a JSON escape, a non-ASCII letter or a JWT-style prefix.** Before, these passed through unchanged.

- JSON-escaped text is covered: a shape right after `\n`, `\t`, `\r` or `\u003c` (as in `{"msg":"bad creds\nAKIA…"}`, or a private key block after a certificate in the same JSON string) is redacted. A PEM private key block is redacted wherever it starts.
- A shape right next to a non-ASCII letter (`密钥AKIA…`, `令牌eyJ…`) is redacted. A shape glued to an ASCII word (`myAKIA…`) is still kept.
- A JWT after `-`, `_` or `.` (`id-eyJ…`) is redacted, a `.txt` after one is kept (`saved to [REDACTED].txt`), and two tokens joined by `.` are both redacted.
