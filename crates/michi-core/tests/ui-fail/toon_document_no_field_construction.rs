fn main() {
    // The field is private -- struct-literal construction must fail
    // (cannot construct with struct literal syntax due to private fields).
    let _direct = michi_core::toon::ToonDocument {};
}
