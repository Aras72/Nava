fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=app.rc");

    // Embed the application icon into the .exe resources (Explorer / taskbar icon).
    // On Windows this uses rc.exe / windres through embed-resource.
    // Cross-compiling from Linux without a Windows resource compiler simply skips this step:
    // the app still loads the same icon bytes at runtime for its window and tray icon.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    let host_os = std::env::var("HOST").unwrap_or_default();
    if !host_os.contains("windows") && std::env::var_os("RC").is_none() {
        println!("cargo:warning=skipping .exe icon resource embedding (no Windows resource compiler on this host)");
        return;
    }
    match embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional() {
        Ok(()) => {}
        Err(e) => {
            println!("cargo:warning=resource embedding skipped: {:?}", e);
        }
    }
}
