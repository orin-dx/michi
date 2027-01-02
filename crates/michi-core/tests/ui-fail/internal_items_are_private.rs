// Implementation details kept out of the 1.0 surface (ADR 9): the error-code policy tables are crate-private, an
// unknown-code error can't be built from outside, and `ALL` is a slice, so its type does not name the variant count.
use michi_core::error::{ErrorCode, UnknownErrorCode};

fn main() {
    let _ = ErrorCode::Timeout.default_class();
    let _ = ErrorCode::Timeout.is_retryable_by_default();
    let _ = ErrorCode::Timeout.may_have_taken_effect();
    let _ = UnknownErrorCode("nope".to_owned());
    let _: [ErrorCode; 9] = ErrorCode::ALL;
}
