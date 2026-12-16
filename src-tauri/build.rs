fn main() {
    #[cfg(all(windows, feature = "libheif"))]
    copy_vcpkg_dlls();

    tauri_build::build()
}

/// libheif/libde265 are LGPL and linked dynamically. On Windows the DLLs must sit next to the
/// executable, so copy them from the vcpkg tree into the target profile directory (where
/// `cargo run`, `cargo test` and `tauri dev` load them from).
#[cfg(all(windows, feature = "libheif"))]
fn copy_vcpkg_dlls() {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-env-changed=VCPKG_ROOT");
    let Ok(root) = env::var("VCPKG_ROOT") else {
        println!("cargo:warning=VCPKG_ROOT is not set; libheif DLLs were not copied (see README)");
        return;
    };
    let bin = PathBuf::from(root).join("installed").join("x64-windows").join("bin");
    // OUT_DIR is target/<profile>/build/<pkg>-<hash>/out (or .../build/<pkg>/<hash>/out in
    // newer cargo layouts); the profile directory is the parent of `build`.
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let Some(profile_dir) = out_dir
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "build"))
        .and_then(|build| build.parent())
    else {
        println!("cargo:warning=could not locate the target profile directory from OUT_DIR");
        return;
    };
    // heif.dll links libde265 (HEVC decode) and aom (AV1 decode + encode).
    for dll in ["heif.dll", "libde265.dll", "aom.dll"] {
        let src = bin.join(dll);
        println!("cargo:rerun-if-changed={}", src.display());
        if let Err(error) = fs::copy(&src, profile_dir.join(dll)) {
            println!("cargo:warning=could not copy {}: {error}", src.display());
        }
    }
}
