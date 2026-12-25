//! Embed the app icon in latch.exe as icon resource 1. Explorer and the
//! taskbar show an exe's first icon, and gpui's window class loads resource
//! 1, so the setup and settings windows get it too.

use std::path::Path;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/latch.ico");
    // Building for Windows on Windows only: a type-check from Linux or macOS
    // has no resource compiler and links nothing.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || !cfg!(windows) {
        return;
    }
    let root = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    // An absolute path, so rc.exe finds the icon whatever folder it runs in.
    let icon = Path::new(&root).join("assets").join("latch.ico");
    let icon = icon.display().to_string().replace('\\', "\\\\");
    let rc = Path::new(&out).join("latch.rc");
    fs::write(&rc, format!("1 ICON \"{icon}\"\n")).expect("could not write latch.rc");
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_required()
        .expect("could not embed the app icon (does this PC have the Windows SDK's rc.exe?)");
}
