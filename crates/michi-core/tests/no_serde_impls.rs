//! Types that are never serialized have no serde or schema impls, even with the `serde` and `schemars` features on:
//! `Health`, `StatusItem` and `StatusResponse` have no `Serialize` or `Deserialize`, and these and `ToonOptions`,
//! `ErrorClass`, `KvItem`, `OutputFormat`, `Pipeline` and `PipelineStep` have no `JsonSchema`, which would describe a
//! wire form that does not exist.
//!
//! These used to be trybuild snapshots. Those pin the text rustc prints about the trait's source, so a compiler
//! release that reformats that quote broke them without any change here. This check never looks at compiler output: a
//! type that gains one of the impls makes this file stop compiling.
#![cfg(feature = "serde")]

/// Fails to compile when `$ty` implements the trait bound `$($bound)+`.
///
/// `<$ty as AmbiguousIfImpl<_>>::some_item` has one candidate impl (`A = ()`) while the bound does not hold. Once
/// it holds there are two, the inferred `A` is ambiguous, and rustc reports E0283.
macro_rules! assert_not_impl {
    ($ty:ty: $($bound:tt)+) => {
        const _: fn() = || {
            trait AmbiguousIfImpl<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
            impl<T: ?Sized + $($bound)+> AmbiguousIfImpl<u8> for T {}
            let _ = <$ty as AmbiguousIfImpl<_>>::some_item;
        };
    };
}

assert_not_impl!(michi_core::Health: serde::Serialize);
assert_not_impl!(michi_core::StatusItem: serde::Serialize);
assert_not_impl!(michi_core::StatusResponse: serde::Serialize);
assert_not_impl!(michi_core::Health: for<'de> serde::Deserialize<'de>);
assert_not_impl!(michi_core::StatusItem: for<'de> serde::Deserialize<'de>);
assert_not_impl!(michi_core::StatusResponse: for<'de> serde::Deserialize<'de>);

#[cfg(feature = "schemars")]
mod no_schema {
    assert_not_impl!(michi_core::StatusResponse: schemars::JsonSchema);
    assert_not_impl!(michi_core::StatusItem: schemars::JsonSchema);
    assert_not_impl!(michi_core::Health: schemars::JsonSchema);
    assert_not_impl!(michi_core::toon::ToonOptions: schemars::JsonSchema);
    assert_not_impl!(michi_core::ErrorClass: schemars::JsonSchema);
    assert_not_impl!(michi_core::KvItem: schemars::JsonSchema);
    assert_not_impl!(michi_core::OutputFormat: schemars::JsonSchema);
    assert_not_impl!(michi_core::pipeline::Pipeline: schemars::JsonSchema);
    assert_not_impl!(michi_core::pipeline::PipelineStep: schemars::JsonSchema);
}

/// The assertions above run at compile time; this keeps the file visible in the test list.
#[test]
fn unserialized_types_have_no_serde_or_schema_impls() {}
