/// Strict test-only TOON decoder and encoder-conformance oracle.
pub mod toon_parser;

/// A hand-written error type for `source()` chain tests.
#[allow(dead_code)]
pub mod chain;

/// The reserved root keys, as the library reports them.
#[allow(dead_code)]
pub mod reserved;
