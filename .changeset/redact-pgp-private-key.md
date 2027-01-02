---
michi-core: patch
---

**Secret redaction now hides PGP private keys.** A `-----BEGIN PGP PRIVATE KEY BLOCK-----` block is redacted through its `-----END` line, or to the end of the text when it is cut short, like other private key blocks. PGP public keys, signatures and messages are kept.
