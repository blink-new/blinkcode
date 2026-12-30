//! Tells the crate which release file belongs to the system it is built for.

fn main() {
    println!("cargo::rustc-env=BLINKCODE_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo::rerun-if-changed=build.rs");
}
