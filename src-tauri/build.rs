//! Native pieces: the LibRaw and libjxl C shims, and copying the dynamically linked libraries
//! (libheif, libjxl, LibRaw from vcpkg; PDFium; the Visual C++ runtime they need) and the AI
//! upscaler next to the executable on Windows.
//!
//! Everything that ships beside the executable is also staged in `natives/`, which the
//! installers take as resources (see tauri.windows.conf.json).

use std::{
    env,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-env-changed=VCPKG_ROOT");
    println!("cargo:rerun-if-env-changed=PDFIUM_DIR");
    println!("cargo:rerun-if-env-changed=UPSCALER_DIR");
    println!("cargo:rerun-if-env-changed=VCREDIST_DIR");
    // Always present (the bundler refuses a missing resource folder); empty when nothing is staged.
    let _ = std::fs::create_dir_all(natives_dir());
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
        // The vcpkg libraries link the dynamic Visual C++ runtime; ship it app-local so the app
        // runs without the VC++ redistributable installed.
        if !dlls.is_empty() {
            match vc_redist() {
                Some(dir) => copy_dlls(&dir, &["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"]),
                None => println!(
                    "cargo:warning=the Visual C++ redistributable folder wasn't found; set VCREDIST_DIR to its Microsoft.VC14x.CRT folder"
                ),
            }
        }
    }

    // The Real-ESRGAN sidecar and its two models go to upscaler/ beside the executable. Without
    // them AI upscaling is unavailable (Lanczos3 still works).
    match env::var("UPSCALER_DIR") {
        Ok(dir) => copy_upscaler(&PathBuf::from(dir)),
        Err(_) => println!("cargo:warning=UPSCALER_DIR is not set; AI upscaling will be unavailable (see README)"),
    }

    tauri_build::build()
}

/// Staging for the installers: `src-tauri/natives`, whatever the target directory.
fn natives_dir() -> PathBuf {
    PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("natives")
}

/// The newest `VC/Redist/MSVC/<version>/x64/Microsoft.VC14x.CRT` of any Visual Studio install.
#[cfg(windows)]
fn vc_redist() -> Option<PathBuf> {
    if let Ok(dir) = env::var("VCREDIST_DIR") {
        return Some(PathBuf::from(dir));
    }
    let children = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir).map(|it| it.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
    };
    let mut found: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for base in [r"C:\Program Files\Microsoft Visual Studio", r"C:\Program Files (x86)\Microsoft Visual Studio"] {
        for release in children(Path::new(base)) {
            for edition in children(&release) {
                for version in children(&edition.join(r"VC\Redist\MSVC")) {
                    let number: Vec<u32> = version
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.split('.').filter_map(|p| p.parse().ok()).collect())
                        .unwrap_or_default();
                    if let Some(crt) = children(&version.join("x64")).into_iter().find(|p| {
                        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("Microsoft.VC14") && n.ends_with(".CRT"))
                    }) {
                        found.push((number, crt));
                    }
                }
            }
        }
    }
    found.into_iter().max_by(|a, b| a.0.cmp(&b.0)).map(|(_, dir)| dir)
}

fn profile_dir() -> Option<PathBuf> {
    // OUT_DIR is target/<profile>/build/<pkg>-<hash>/out (or .../build/<pkg>/<hash>/out in
    // newer cargo layouts); the profile directory is the parent of `build`.
    let out_dir = PathBuf::from(env::var("OUT_DIR").ok()?);
    out_dir
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "build"))
        .and_then(|build| build.parent())
        .map(Path::to_path_buf)
}

/// Copy unless the destination already has the same size (the models are ~40 MB).
fn copy_if_changed(src: &Path, dst: &Path) {
    println!("cargo:rerun-if-changed={}", src.display());
    let same = |a: &Path, b: &Path| matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(x), Ok(y)) if x.len() == y.len());
    if same(src, dst) {
        return;
    }
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = std::fs::copy(src, dst) {
        println!("cargo:warning=could not copy {}: {error}", src.display());
    }
}

fn copy_upscaler(from: &Path) {
    let Some(profile) = profile_dir() else {
        println!("cargo:warning=could not locate the target profile directory from OUT_DIR");
        return;
    };
    let targets = [profile.join("upscaler"), natives_dir().join("upscaler")];
    let exe = if cfg!(windows) { "realesrgan-ncnn-vulkan.exe" } else { "realesrgan-ncnn-vulkan" };
    let mut files = vec![exe.to_string()];
    if cfg!(windows) {
        files.push("vcomp140.dll".into()); // the OpenMP runtime it links (release build only)
    }
    for model in ["realesrgan-x4plus", "realesrgan-x4plus-anime"] {
        files.push(format!("models/{model}.param"));
        files.push(format!("models/{model}.bin"));
    }
    for file in files {
        for to in &targets {
            copy_if_changed(&from.join(&file), &to.join(&file));
        }
    }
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
    let Some(profile_dir) = profile_dir() else {
        println!("cargo:warning=could not locate the target profile directory from OUT_DIR");
        return;
    };
    for dll in names {
        let src = from.join(dll);
        println!("cargo:rerun-if-changed={}", src.display());
        for dir in [&profile_dir, &natives_dir()] {
            if let Err(error) = std::fs::copy(&src, dir.join(dll)) {
                println!("cargo:warning=could not copy {}: {error}", src.display());
            }
        }
    }
}
