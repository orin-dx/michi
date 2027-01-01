// 0.4 API hygiene: these enums are `#[non_exhaustive]`, so a match outside michi-core needs a wildcard arm.
fn value(v: michi_core::toon::Value) {
    match v {
        michi_core::toon::Value::Str(_) => {}
        michi_core::toon::Value::Int(_) => {}
        michi_core::toon::Value::UInt(_) => {}
        michi_core::toon::Value::Float(_) => {}
        michi_core::toon::Value::Fixed { .. } => {}
        michi_core::toon::Value::Duration(_) => {}
        michi_core::toon::Value::Bool(_) => {}
        michi_core::toon::Value::Null => {}
    }
}

fn retry_config_error(e: michi_core::RetryConfigError) {
    match e {
        michi_core::RetryConfigError::MaxDelayIsZero => {}
        michi_core::RetryConfigError::BaseDelayExceedsMaxDelay { .. } => {}
        michi_core::RetryConfigError::JitterFactorOutOfRange { .. } => {}
    }
}

fn main() {
    value(michi_core::toon::Value::Null);
    retry_config_error(michi_core::RetryConfigError::MaxDelayIsZero);
}
