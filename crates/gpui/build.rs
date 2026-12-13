#[cfg(windows)]
fn main() {
    // Embed the app icon into the EXE resource so Explorer, the
    // taskbar (pinned/running) and the uninstaller show OmniBar's
    // icon instead of the generic placeholder.
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/app.ico");
    res.compile().expect("failed to embed app icon resource");
    println!("cargo:rerun-if-changed=assets/app.ico");
}

#[cfg(not(windows))]
fn main() {}
