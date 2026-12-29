//! Each diagram type is a feature. A build that names none of them gets every type.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(every_diagram)");
    if !std::env::vars().any(|(name, _)| name.starts_with("CARGO_FEATURE_")) {
        println!("cargo::rustc-cfg=every_diagram");
    }
}
