fn main() {
    // CI passes the commit/tag the binary is built from; rebuild when it changes.
    println!("cargo:rerun-if-env-changed=SIMPLEWHISPER_BUILD");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_clang_runtime();
    }
    tauri_build::build()
}

/// ggml-metal uses `@available`, which compiles to `__isPlatformVersionAtLeast` from clang's
/// compiler runtime. rustc links with `-nodefaultlibs`, so that runtime is not linked and the final
/// link fails with an undefined symbol. whisper-rs-sys does not add it, so link it here.
fn link_clang_runtime() {
    let out = std::process::Command::new("clang")
        .arg("--print-runtime-dir")
        .output()
        .expect("clang is required to build for macOS");
    let dir = String::from_utf8(out.stdout).expect("clang printed a non-UTF-8 path");
    println!("cargo:rustc-link-search=native={}", dir.trim());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
