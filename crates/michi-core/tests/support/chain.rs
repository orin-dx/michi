//! A hand-written error with a fixed message and an optional source, standing in for a derived error type in tests
//! of `source()` chains.

/// An error whose `Display` is `message` and whose `source()` is `source`.
#[derive(Debug)]
pub struct Chain {
    message: String,
    source: Option<Box<Chain>>,
}

/// An error with this message and no source.
pub fn err(message: impl Into<String>) -> Chain {
    Chain { message: message.into(), source: None }
}

impl Chain {
    /// The same error, with `source` as its `source()`.
    pub fn caused_by(mut self, source: Chain) -> Self {
        self.source = Some(Box::new(source));
        self
    }
}

impl std::fmt::Display for Chain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Chain {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref().map(|s| s as &(dyn std::error::Error + 'static))
    }
}
