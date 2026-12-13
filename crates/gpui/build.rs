fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    // CARGO_CFG_TARGET_OS is the *target* platform (build scripts run
    // on the host, so #[cfg(windows)] would be wrong for xwin builds).
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let rc_path = format!("{out_dir}/appicon.rc");
    let res_path = format!("{out_dir}/appicon.res");
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let icon = cwd.join("assets/app.ico");
    let rc_text = format!("1 ICON \"{}\"\n", icon.display());
    if let Err(e) = std::fs::write(&rc_path, &rc_text) {
        println!("cargo:warning=app icon: cannot write rc file: {e}");
        return;
    }
    // Resource compiler: llvm-rc (cross builds) or rc.exe (native MSVC).
    let mut last_err = String::new();
    for cc in ["llvm-rc", "rc", "rc.exe"] {
        match std::process::Command::new(cc)
            .args(["/FO", &res_path, &rc_path])
            .status()
        {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg-bins={res_path}");
                return;
            }
            Ok(s) => last_err = format!("{cc} exited {s}"),
            Err(e) => last_err = format!("{cc}: {e}"),
        }
    }
    println!("cargo:warning=app icon not embedded (no working rc compiler): {last_err}");
}
