// Compiles the vendored MinHook (C, BSD-2-Clause, by Tsuda Kageyu) and the small SEH guard shim, so
// the whole patch comes from one `cargo build`.
fn main() {
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    println!("cargo:rerun-if-changed=minhook");
    println!("cargo:rerun-if-changed=shim/seh.c");
    let mut minhook = cc::Build::new();
    minhook.include("minhook/include");
    for entry in ["minhook/src/buffer.c", "minhook/src/hook.c", "minhook/src/trampoline.c", "minhook/src/hde/hde32.c", "minhook/src/hde/hde64.c"] {
        minhook.file(entry);
    }
    minhook.warnings(false).compile("minhook");
    // /EHa lets the __try in the shim catch hardware exceptions.
    cc::Build::new().file("shim/seh.c").flag_if_supported("/EHa").warnings(false).compile("seh");
}
