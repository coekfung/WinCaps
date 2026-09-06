use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/app.manifest");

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
