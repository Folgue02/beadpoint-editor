//! Gives the Windows program its icon. `scripts/icon.py` writes `app.res`, the
//! same as `rc /fo app.res app.rc` makes from `assets/app.rc`.

fn main() {
    let var = |name| std::env::var(name).unwrap_or_default();
    let res = std::path::Path::new(&var("CARGO_MANIFEST_DIR")).join("../../assets/app.res");
    println!("cargo:rerun-if-changed={}", res.display());
    println!("cargo:rerun-if-changed=build.rs");
    if var("CARGO_CFG_TARGET_OS") == "windows" && var("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}
