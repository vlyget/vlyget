//! Refuses to make a release with the helpers for tests.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is_release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    if is_release && std::env::var_os("CARGO_FEATURE_TEST_HOOKS").is_some() {
        panic!("a release can't have the test-hooks feature, because that only works in a folder for tests");
    }
}
