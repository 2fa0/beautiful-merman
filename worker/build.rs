fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(standalone_worker)");
    println!("cargo::rustc-cfg=standalone_worker");
}
