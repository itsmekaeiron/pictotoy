# Pictotoy

Offline desktop image converter and AI upscaler for Windows, macOS and Linux, built with Tauri 2
(Rust) and React + TypeScript. No accounts, no network calls, no telemetry.

## Status

**Phase 1 — app shell (done).** Tauri 2 + React/TS + Vite + Tailwind scaffold, design tokens,
three-zone layout (queue · canvas · inspector), custom titlebar, light/dark themes that follow
the OS, shared spring motion tokens. Conversion is disabled until Phase 2.

Also in place early: the HEIC decoder front-end (below), because it decides native dependencies.

## HEIC decoding

HEIC is decoded with the **operating system's codec first**, falling back to **libheif +
libde265**:

| Platform | First choice | Fallback |
| --- | --- | --- |
| Windows | Windows Imaging Component (needs the HEIF/HEVC Image Extensions from the Store) | libheif + libde265 |
| macOS | Apple ImageIO | libheif + libde265 |
| Linux | — | libheif + libde265 |

If every decoder fails, the error lists why each one failed. See
[src-tauri/src/heic.rs](src-tauri/src/heic.rs). This currently yields an 8-bit RGBA preview;
the Phase 2 pipeline decodes at full bit depth with ICC/EXIF.

### Licensing of the fallback

libheif and libde265 are **LGPL-3.0** and are linked **dynamically**. libheif must be built
**without x265** (GPL): vcpkg's libheif port enables x265 by default via its `hevc` feature,
so install it with explicit features as shown below. Installers (Phase 8) will ship the DLLs
with their license notices and a pointer to the corresponding sources.

The libheif fallback is the default cargo feature `libheif`. Build with
`--no-default-features` to use only OS codecs (no native library needed).

## Development setup

Requirements: Node.js 20+, Rust (stable, via [rustup](https://rustup.rs)), and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your OS.

### Windows

```powershell
git clone https://github.com/microsoft/vcpkg C:\dev\vcpkg
C:\dev\vcpkg\bootstrap-vcpkg.bat -disableMetrics
# core + libde265 only: do NOT use the default features (they pull in GPL x265)
C:\dev\vcpkg\vcpkg install "libheif[core,libde265]:x64-windows"
setx VCPKG_ROOT C:\dev\vcpkg   # then open a new terminal
```

`src-tauri/build.rs` copies `heif.dll` and `libde265.dll` next to the built executable.

### macOS

```sh
brew install libheif
```

Homebrew's libheif is built with x265, which is fine for local development; release builds
(Phase 8) must bundle a libheif built without x265, as on Windows.

### Linux (Debian/Ubuntu)

```sh
sudo apt install libheif-dev libde265-dev
```

### Run

```sh
npm install
npm run tauri dev        # desktop app
npm run build            # type-check + build the frontend
cd src-tauri && cargo test
```

Set `PICTOTOY_HEIC_SAMPLE=/path/to/photo.heic` to make `cargo test` decode a real file with both
the OS decoder and libheif and check that they agree.

## Project layout

```
src/                 React UI
  index.css          design tokens (spacing, type, weights, sizes, colors, light/dark)
  motion.ts          the only spring presets (snappy / smooth / gentle) + reduced-motion hook
  Titlebar.tsx       custom titlebar (macOS overlay traffic lights; drawn caption buttons on Windows/Linux)
  App.tsx            three-zone shell
  store.ts           Zustand queue state
src-tauri/
  src/heic.rs        HEIC decode: OS codec → libheif fallback
  tauri.*.conf.json  per-platform window chrome
```

## Third-party licenses (so far)

Frontend: Tailwind CSS (MIT), Motion (MIT), Radix UI (MIT), Lucide (ISC), Zustand (MIT),
Inter (OFL-1.1). Rust: Tauri (MIT/Apache-2.0), libheif-rs (MIT), `windows` (MIT/Apache-2.0),
objc2 crates (Zlib/Apache-2.0/MIT). Native: libheif (LGPL-3.0), libde265 (LGPL-3.0), dynamically
linked.
