fn main() {
    // CI passes the commit/tag the binary is built from; rebuild when it changes.
    println!("cargo:rerun-if-env-changed=SIMPLEWHISPER_BUILD");
    tauri_build::build()
}
