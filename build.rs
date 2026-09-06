use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/tray.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/tray.ico")
            .set("ProductName", "WinCaps")
            .set("FileDescription", "WinCaps - CapsLock utility")
            .set("CompanyName", "Zhuofeng Wang")
            .set("LegalCopyright", "Copyright (c) 2026 Zhuofeng Wang")
            .set("OriginalFilename", "wincaps.exe")
            .set("InternalName", "wincaps")
            .compile()
            .expect("Failed to compile Windows resources");
    }

    let target = env::var("TARGET").expect("Cargo must provide TARGET");
    if target.ends_with("-pc-windows-msvc") {
        let manifest = PathBuf::from(
            env::var_os("CARGO_MANIFEST_DIR").expect("Cargo must provide CARGO_MANIFEST_DIR"),
        )
        .join("assets/app.manifest");

        println!("cargo:rustc-link-arg-bin=wincaps=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=wincaps=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
