//! Native pieces: the LibRaw and libjxl C shims, and copying the dynamically linked libraries
//! (libheif, libjxl, LibRaw from vcpkg; PDFium) next to the executable on Windows.

use std::{
    env,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-env-changed=VCPKG_ROOT");
    println!("cargo:rerun-if-env-changed=PDFIUM_DIR");
    let vcpkg = env::var("VCPKG_ROOT").ok().map(|root| PathBuf::from(root).join("installed").join(triplet()));
    let features = |name: &str| env::var(format!("CARGO_FEATURE_{}", name.to_uppercase())).is_ok();

    if features("libjxl") {
        shim("jxl_shim", vcpkg.as_deref(), &["jxl", "jxl_threads"]);
    }
    if features("libraw") {
        shim("raw_shim", vcpkg.as_deref(), &["raw_r"]);
    }

    #[cfg(windows)]
    {
        let mut dlls: Vec<&str> = Vec::new();
        if features("libheif") {
            // heif.dll links libde265 (HEVC decode) and aom (AV1 decode + encode).
            dlls.extend(["heif.dll", "libde265.dll", "aom.dll"]);
        }
        if features("libjxl") {
            dlls.extend([
                "jxl.dll",
                "jxl_threads.dll",
                "jxl_cms.dll",
                "hwy.dll",
                "brotlicommon.dll",
                "brotlienc.dll",
                "brotlidec.dll",
                "lcms2-2.dll",
            ]);
        }
        if features("libraw") {
            dlls.extend(["raw_r.dll", "jasper.dll", "jpeg62.dll", "libz.dll", "lcms2-2.dll"]);
        }
        dlls.sort_unstable();
        dlls.dedup();
        match &vcpkg {
            Some(root) => copy_dlls(&root.join("bin"), &dlls),
            None if !dlls.is_empty() => {
                println!("cargo:warning=VCPKG_ROOT is not set; native DLLs were not copied (see README)")
            }
            None => {}
        }
        // PDFium is loaded at run time (pdfium-render binds it dynamically), so a missing copy
        // only disables opening PDFs.
        match env::var("PDFIUM_DIR") {
            Ok(dir) => copy_dlls(&PathBuf::from(dir).join("bin"), &["pdfium.dll"]),
            Err(_) => println!("cargo:warning=PDFIUM_DIR is not set; PDF input will be unavailable (see README)"),
        }
    }

    tauri_build::build()
}

fn triplet() -> &'static str {
    if cfg!(windows) {
        "x64-windows"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { "arm64-osx" } else { "x64-osx" }
    } else {
        "x64-linux"
    }
}

/// Compile `native/<name>.c` against the vcpkg headers and link the libraries it wraps.
fn shim(name: &str, vcpkg: Option<&Path>, libs: &[&str]) {
    let source = PathBuf::from("native").join(format!("{name}.c"));
    println!("cargo:rerun-if-changed={}", source.display());
    let Some(root) = vcpkg else {
        panic!("{name} needs VCPKG_ROOT (or build with --no-default-features); see README");
    };
    cc::Build::new().file(&source).include(root.join("include")).warnings(true).compile(name);
    println!("cargo:rustc-link-search=native={}", root.join("lib").display());
    for lib in libs {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
}

/// Windows loads DLLs from the executable's folder: copy them into the target profile
/// directory, where `cargo run`, `cargo test` and `tauri dev` run from.
#[cfg(windows)]
fn copy_dlls(from: &Path, names: &[&str]) {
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
    for dll in names {
        let src = from.join(dll);
        println!("cargo:rerun-if-changed={}", src.display());
        if let Err(error) = std::fs::copy(&src, profile_dir.join(dll)) {
            println!("cargo:warning=could not copy {}: {error}", src.display());
        }
    }
}
