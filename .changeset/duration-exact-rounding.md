---
michi-core: patch
---

**A `Value::Duration` now rounds its exact value to tenths of a second.** Before, it was printed from an `f64`, which holds most tenths slightly low, so `150ms` rendered `0.1s` and `350ms` rendered `0.3s`. They now render `0.2s` and `0.4s`; an exact tie still rounds to the even digit (`250ms` is `0.2s`), as `Value::Fixed` does. Durations past 2^53 seconds also keep their whole seconds.
