# Pictotoy

Offline desktop image converter and AI upscaler for Windows, macOS and Linux, built with Tauri 2
(Rust) and React + TypeScript. No accounts, no network calls, no telemetry.

## Status

**Phase 1 — app shell (done).** Tauri 2 + React/TS + Vite + Tailwind scaffold, design tokens,
three-zone layout (queue · canvas · inspector), custom titlebar, light/dark themes that follow
the OS, shared spring motion tokens.

**Phase 2 — format registry + core pipeline (done).** JPEG, PNG, WebP, TIFF and AVIF read and
write. HEIC is read-only (see below). Bit depth, alpha, ICC, EXIF, XMP and orientation are kept.
Each loss is announced before converting, with an alternative. An optional Verify step
re-decodes the output.

## How conversion keeps detail

- **One registry** ([registry.rs](src-tauri/src/registry.rs)) says what each format can hold:
  bit depths, alpha, lossless and lossy modes, and metadata. The inspector, the file dialogs and
  the planner are all built from it.
- **Planner** ([pipeline.rs](src-tauri/src/pipeline.rs) `plan`). Before anything is written, it
  lists each loss for the current target with a severity (info / warn / block) and a suggested
  format. Possible losses: bit-depth reduction, flattened alpha, dropped metadata, lossy
  encoding, 4:2:0 chroma, flattened animation, and HDR to SDR (blocked; AVIF suggested).
- **Pixels.** Pixels stay at source precision end to end, and nothing is resampled. Orientation
  is applied to the pixels and EXIF orientation is reset to 1.
- **Defaults.** Encoding defaults to lossless. JPEG uses mozjpeg at q95 with 4:4:4 chroma.
- **Color.** ICC profiles are never stripped. If a source describes its color only with CICP
  (AVIF/HEIC), lcms2 builds an equivalent ICC profile. A gray profile is converted to an
  equivalent RGB one for RGB-only targets.
- **Metadata.** EXIF, XMP and ICC are carried into every target that can hold them. GPS
  removal is on by default and wipes the coordinates in EXIF and XMP.
- **Verify.** Verify re-decodes the written file and reports pixel identity (or PSNR), plus
  whether the profile, EXIF, XMP and GPS were kept.
- **Writes.** Files are written atomically (temp file + rename). The source is never
  overwritten. When a name is taken: keep both / skip / replace.

## HEIC decoding

HEIC is decoded with the **operating system's codec first**, falling back to **libheif +
libde265**:

| Platform | First choice | Fallback |
| --- | --- | --- |
| Windows | Windows Imaging Component (needs the HEIF/HEVC Image Extensions from the Store) | libheif + libde265 |
| macOS | Apple ImageIO | libheif + libde265 |
| Linux | — | libheif + libde265 |

- **Container facts.** libheif always reads them: ICC, CICP, EXIF, XMP, bit depth and gain-map
  presence.
- **Pixels.** The OS decoder supplies them for 8-bit HEIC. 10/12-bit HEIC goes to libheif so
  no precision is lost.
- **Errors.** If every decoder fails, the error lists why each one failed.

HEIC **writing** is disabled: no license-compatible HEVC encoder exists (x265 is GPL). AVIF is
the suggested lossless/HDR alternative and is written by libheif with **aom** (BSD-2-Clause).

### Licensing of the native libraries

- libheif and libde265 are **LGPL-3.0** and are linked **dynamically**. aom is **BSD-2-Clause**.
- libheif must be built **without x265** (GPL). vcpkg's libheif port enables x265 by default
  through its `hevc` feature, so install it with the explicit features shown below.
- The installers (Phase 8) will ship the DLLs with their license notices and a pointer to the
  sources.

The libheif path is the default cargo feature `libheif`. With `--no-default-features` the app
reads HEIC through the OS codecs only and can't write AVIF.

## Development setup

Requirements: Node.js 20+, Rust (stable, via [rustup](https://rustup.rs)), and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your OS.

### Windows

```powershell
git clone https://github.com/microsoft/vcpkg C:\dev\vcpkg
C:\dev\vcpkg\bootstrap-vcpkg.bat -disableMetrics
# explicit features only: the default ones pull in GPL x265
C:\dev\vcpkg\vcpkg install "libheif[core,libde265,aom]:x64-windows"
setx VCPKG_ROOT C:\dev\vcpkg   # then open a new terminal
```

`src-tauri/build.rs` copies `heif.dll`, `libde265.dll` and `aom.dll` next to the built
executable.

### macOS

```sh
brew install libheif
```

Homebrew's libheif is built with x265. That's fine for local development, but release builds
(Phase 8) must bundle a libheif built without x265, as on Windows.

### Linux (Debian/Ubuntu)

```sh
sudo apt install libheif-dev libde265-dev libaom-dev
```

### Run

```sh
npm install
npm run tauri dev        # desktop app
npm run build            # type-check + build the frontend
cd src-tauri && cargo test
```

**What `cargo test` checks:**
- Every synthetic source layout goes through every writable target: 8/16-bit, gray, alpha
  and float.
- Lossless round trips must be pixel-identical.
- Lossy ones must clear a PSNR floor.
- Metadata, GPS stripping, orientation, CICP→ICC, alpha flattening, planner warnings and the
  never-overwrite rule are covered.

Set `PICTOTOY_FIXTURES=/path/to/folder` (default `../fixtures`) to also convert real
HEIC/AVIF/JPEG files. For HEIC, the test checks that the OS decoder and libheif agree.

## Known limitations (Phase 2)

- The macOS ImageIO decode path is written but not yet compiled or tested on a Mac.
- TIFF output keeps ICC and XMP but not EXIF. The planner says so and suggests PNG.
- CMYK JPEG is converted naively and its profile is dropped. The planner warns about it.
- There is no HDR tone mapping yet: PQ/HLG sources can be converted to AVIF only.
- Lossy WebP is always 4:2:0. The planner warns and offers lossless WebP.
- WIC's 180° orientation can't be cross-checked against libheif. Rotations by 90° are checked
  through the dimensions.

## Project layout

```
src/                     React UI
  index.css              design tokens (spacing, type, weights, sizes, colors, light/dark)
  motion.ts              the only spring presets (snappy / smooth / gentle) + reduced-motion hook
  Titlebar.tsx           custom titlebar (macOS overlay traffic lights; drawn caption buttons elsewhere)
  App.tsx                queue · canvas · inspector
  store.ts               Zustand queue state; inspection, planning and conversion
  ipc.ts                 typed wrappers for the Rust commands
src-tauri/src/
  registry.rs            format capabilities (drives the UI)
  pipeline.rs            plan → prepare → encode → atomic write → verify
  codecs/                decoders and encoders (generic, heif, os_heic, jpeg, png, webp, tiff)
  metadata/              EXIF/XMP parsing, orientation, GPS stripping
  color.rs               lcms2: CICP→ICC, gray→RGB profiles, profile descriptions
  preview.rs             color-tagged previews and thumbnails
  commands.rs            Tauri commands
  tests.rs               cross-format round-trip tests
```

## Third-party licenses

- **Frontend:** Tailwind CSS (MIT), Motion (MIT), Radix UI (MIT), Lucide (ISC), Zustand (MIT),
  Inter (OFL-1.1), @tauri-apps/plugin-dialog (MIT/Apache-2.0).
- **Rust:**
  - Tauri and its plugins (MIT/Apache-2.0), `windows` (MIT/Apache-2.0), objc2 crates
    (Zlib/Apache-2.0/MIT).
  - image, png, tiff (MIT/Apache-2.0), mozjpeg (IJG/BSD/Zlib), libwebp via `webp` (BSD-3),
    oxipng (MIT), lcms2 (MIT), libheif-sys (MIT), thiserror, rayon (MIT/Apache-2.0).
- **Native:** libheif (LGPL-3.0), libde265 (LGPL-3.0), aom (BSD-2-Clause), dynamically linked.
