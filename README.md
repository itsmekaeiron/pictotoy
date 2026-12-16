# Pictotoy

Offline desktop image converter and AI upscaler for Windows, macOS and Linux, built with Tauri 2
(Rust) and React + TypeScript. No accounts, no network calls, no telemetry.

Free and open source under the [MIT License](LICENSE).

## Status

**Phase 1 — app shell (done).** Tauri 2 + React/TS + Vite + Tailwind scaffold, design tokens,
three-zone layout (queue · canvas · inspector), custom titlebar, light/dark themes that follow
the OS, shared spring motion tokens.

**Phase 2 — format registry + core pipeline (done).** JPEG, PNG, WebP, TIFF and AVIF read and
write. HEIC is read-only (see below). Bit depth, alpha, ICC, EXIF, XMP and orientation are kept.
Each loss is announced before converting, with an alternative. An optional Verify step
re-decodes the output.

**Phase 3 — batch queue (done).** Conversions run in parallel on a worker pool, with per-item
progress, pause, resume, cancel (per batch or per file) and retry. The queue can be reordered by
dragging or with Alt+↑/↓, and every change to it can be undone.

**Phase 4 — compare viewer (done).** A full-resolution, tiled canvas with synced zoom and pan up
to 3200%. Above 100% it samples nearest-neighbor, so you see the actual pixels. Space splits the
view into the original and the result, with a draggable divider. Pan and divider have momentum
and rubber-band edges.

**Phase 5 — remaining formats (done).** Camera raws, JPEG XL, PSD, SVG, PDF, OpenEXR,
ICO/CUR/ICNS, GIF/APNG/animated WebP, BMP, QOI, TGA, DDS, PNM, Radiance HDR and JPEG XR. See
[Formats](#formats).

**Phase 6 — upscaling (done).** 2×, 3× or 4× with Real-ESRGAN on any Vulkan GPU (photo and
illustration models), with a denoise strength, or with Lanczos3 when no GPU is available. Large
images are processed in overlapping tiles with seamless blending. See
[How upscaling works](#how-upscaling-works).

**Phase 7 — presets, commands and accessibility (done).** Presets (Default, Web, Archive ·
Lossless, Social, iPhone → Windows, Print, plus your own), a size limit (long edge, Lanczos3 in
linear light), a command palette, right-click menus, clipboard paste, and a keyboard,
reduced-motion and contrast pass. See [Keyboard and commands](#keyboard-and-commands).

**Phase 8 — packaging (done on Windows).** NSIS and MSI installers that carry every native
library, the Visual C++ runtime, PDFium and the AI upscaler. They also install
THIRD_PARTY_NOTICES.txt. An About screen lists all third-party software with full license
texts. It also holds the update check, which is off by default. macOS (DMG) and Linux
(AppImage, deb) targets are configured but not yet built or tested. See
[Installers](#installers) and [Updates and network use](#updates-and-network-use).

## Keyboard and commands

| Keys | Does |
| --- | --- |
| Ctrl+K (⌘K) | Command palette: every action, format, setting and preset, searchable |
| Ctrl+O / Ctrl+Shift+O | Add images / add a folder |
| Ctrl+V | Paste copied files, or a copied picture (saved as a PNG in Pictures\Pictotoy\Pasted) |
| Enter | Convert what's ready |
| Space | Compare with the result |
| Delete | Remove the selected image (cancels it if converting) |
| Ctrl+Z | Undo a queue change |
| ↑ / ↓, Alt+↑ / Alt+↓ | Select the previous or next image / move it |
| Ctrl+0, Ctrl+1, Ctrl+= / Ctrl+− | Fit, actual pixels, zoom in / out |
| Esc | Cancel the running conversion (or close the palette or a menu) |
| Shift+F10 or right-click | Menu for a queue item or the preview |

Presets are stored in this computer's local app storage, nowhere else. A preset holds every
conversion setting: format, compression, size limit, upscaling, metadata and verify. The
inspector shows which preset the current settings match, or "Custom settings".

| Preset | Settings |
| --- | --- |
| Default | Lossless PNG, metadata kept, GPS removed |
| Web | WebP quality 82, long edge ≤ 2560 px, metadata removed |
| Archive · Lossless | Lossless JPEG XL (PNG if unavailable), everything kept, GPS included |
| Social | JPEG quality 90, long edge ≤ 2048 px, metadata removed |
| iPhone → Windows | JPEG quality 95, metadata and location kept |
| Print | Lossless TIFF (16-bit kept), GPS removed |

Accessibility: every control has a label, and radio groups move with the arrow keys. Focus
rings are visible. Text tokens meet WCAG AA (4.5:1) on every surface, in light and dark themes.
With "reduce motion" set in the OS, springs, CSS transitions and spinners stop.

## Formats

| Format | Read | Write | Notes |
| --- | --- | --- | --- |
| JPEG | ✓ | ✓ | mozjpeg, q95 4:4:4 by default. Ultra HDR gain maps are detected. |
| PNG / APNG | ✓ | ✓ | 8/16-bit; animation kept with exact frame timing. |
| WebP | ✓ | ✓ | Lossless or lossy; animation kept. |
| AVIF | ✓ | ✓ | Written through libheif + aom. |
| JPEG XL | ✓ | ✓ | Read with jxl-oxide, written with libjxl (lossless keeps the original profile). |
| TIFF | ✓ | ✓ | |
| GIF | ✓ | ✓ | 256-color palette; animation kept. |
| BMP, QOI | ✓ | ✓ | No profile slot: pixels are converted to sRGB. |
| ICO | ✓ | ✓ | Every size from 16 to 256 px that fits the source, Lanczos3 in linear light. |
| ICNS | ✓ | ✓ | 16 to 1024 px, retina variants included. |
| OpenEXR | ✓ | ✓ | Written as linear BT.709 32-bit float. |
| PDF | ✓ | ✓ | Each page is its own queue item, rendered at 300 dpi by PDFium. Written as one page holding the image, its ICC profile, alpha and XMP. |
| HEIC | ✓ | — | See [HEIC decoding](#heic-decoding). Live Photos give their still. |
| Camera raw | ✓ | — | LibRaw, developed with the camera's white balance into 16-bit Rec. 2020; EXIF rebuilt from the raw's tags. DNG/ProRAW, CR2/CR3, NEF, ARW, RAF, ORF, RW2 and more. ProRAW from the iPhone 16 Pro on (DNG 1.7, JPEG XL tiles) is developed by our own decoder (see below). |
| PSD / PSB | ✓ | — | The flattened composite, at its bit depth, with alpha, ICC, EXIF and XMP. CMYK is converted with its embedded profile. |
| SVG / SVGZ | ✓ | — | resvg at 300 dpi. External files are never loaded. |
| CUR, TGA, DDS, PNM, Radiance HDR | ✓ | — | |
| JPEG XR | ✓ | — | Windows only (WIC). |

Formats whose library is missing from a build show as unavailable, with the reason.

### iPhone ProRAW with JPEG XL tiles

Since the iPhone 16 Pro, ProRAW is DNG 1.7: already-demosaiced linear RGB in 1008 px tiles,
each compressed with JPEG XL. LibRaw reads these only when built with Adobe's DNG SDK, so
[dng.rs](src-tauri/src/codecs/dng.rs) develops them by the DNG spec:

1. Decode the tiles with jxl-oxide, then apply the LinearizationTable.
2. Convert camera RGB to XYZ using the interpolated ColorMatrix, AnalogBalance and the
   as-shot white.
3. Apply BaselineExposure, then the ProfileGainTableMap (Apple's local tone mapping), in linear
   ProPhoto.
4. Apply the ProfileToneCurve, hue-preserving.
5. Output 16-bit Rec. 2020, like the LibRaw path.

Against the JPEG preview Apple embeds, our render matches tone and brightness (about 26–28 dB
PSNR). It is slightly warmer: Apple neutralizes mixed lighting further than the file's as-shot
white balance does.

## How upscaling works

[upscale.rs](src-tauri/src/upscale.rs) runs **Real-ESRGAN ncnn-vulkan** as a sidecar process.
It runs on any GPU with Vulkan (NVIDIA, AMD, Intel, Apple through MoltenVK).

| Method | Model | Use for |
| --- | --- | --- |
| AI · Photo | realesrgan-x4plus | photographs |
| AI · Illustration | realesrgan-x4plus-anime | drawings, illustrations, anime |
| Lanczos3 (no AI) | — | anything; works without a GPU, and keeps float/HDR values |

- **GPU detection.** At start-up the app runs the sidecar once on a 16 px image, off the UI
  thread. The inspector then shows the GPU it found, or why AI is off: not installed, no Vulkan
  GPU, or the GPU failed. The sidecar has no CPU mode, so without a GPU the AI methods are
  disabled and Lanczos3 remains.
- **Tiles.** The image is cut into 256 px tiles, each with 16 px of overlap on its shared sides.
  Each tile's result is cross-faded into its neighbors with weights that sum to exactly one, so
  there are no seams. The output is assembled band by band, so memory stays at one band plus
  the result. The sidecar processes the whole tile folder in one run, picking its internal tile
  size from the GPU memory it finds. Only one AI job uses the GPU at a time, so tiles never
  compete for video memory.
- **2× and 3×.** The models are 4× only, so 2× and 3× run the model and then reduce with Lanczos3
  in linear light.
- **Precision and denoise.** The sidecar works in 8-bit RGB. For each tile, the model's output is
  reduced back to the source size and compared with the source. The small part of that
  difference (8-bit rounding, plus the tonal precision of 16-bit sources) is always restored.
  The rest is what the model removed (noise, grain, compression artifacts), and the **Denoise**
  slider sets how much of it stays removed. Output keeps the source's bit depth, alpha (resized
  with Lanczos3), color profile and metadata.
- **Pipeline.** Upscaling runs after decoding and before encoding, as its own progress stage
  with per-tile progress, and cancelling stops the sidecar. Verify checks the file against the
  upscaled pixels. The compare view shows the result over the source at the same on-screen size,
  so zooming reveals the added detail.

## How the viewer works

- **Views.** Rust ([viewer.rs](src-tauri/src/viewer.rs)) decodes the image once. lcms2 converts
  it from the image's own profile (ICC, or one built from CICP) into the canvas's color space:
  Display P3 when the screen and webview support it, otherwise sRGB.
- **Tiles.** Each view becomes a pyramid of half-size levels, averaged in linear light and
  weighted by alpha. The webview asks for 256 px tiles of the level that matches the zoom. While
  sharp tiles load, the coarsest level stands in, so panning a 100 MP image costs about the same
  as a small one.
- **Result side.** After a conversion with the current settings, it shows the saved file.
  Before that, it shows what the current settings produce:
  - **Lossy targets:** an in-memory encode decoded again, labelled with its size and PSNR.
  - **Lossless targets:** the prepared pixels. Lossless encoders reproduce them exactly, as the
    round-trip tests show, so this view skips the encoder.
- **Motion.** Zoom uses springs. Releasing a pan or the divider glides with momentum, and a
  spring pulls it back past an edge ([glide.ts](src/viewer/glide.ts)). With reduced motion, all
  of these become instant.

**Viewer shortcuts:**

| Key / gesture | Action |
| --- | --- |
| Space | Compare original and result |
| Ctrl/⌘+0, Ctrl/⌘+1 | Fit, actual pixels (100% = one image pixel per screen pixel) |
| Ctrl/⌘+= / Ctrl/⌘+− | Zoom in / out |
| Mouse wheel, pinch | Zoom around the pointer |
| Trackpad scroll, drag | Pan |
| Double-click | Toggle fit and actual pixels at the pointer |
| ←/→ on the divider (Shift for bigger steps), Home/End | Move the compare divider |

## How batches run

- **Scheduler.** One scheduler ([jobs.rs](src-tauri/src/jobs.rs)) serves every batch. It runs
  on a dedicated rayon pool with one worker per core, up to 8.
- **Admission.** Each batch's dispatcher admits items in queue order. An item starts only when
  a worker is free and its estimated peak memory fits the budget (half of physical RAM). The
  estimate is a measured multiple of the decoded size: about 8× for PNG/TIFF/JPEG, 10× for
  WebP, 14× for AVIF. An item bigger than the whole budget runs alone instead of stalling.
- **Checkpoints.** Items check in between stages (read, decode, encode, verify, write). That is
  where progress is reported, a paused batch waits, and a cancelled item stops. A stage that
  has started always finishes, and nothing is written after a cancel.
- **Output names.** A batch claims output names as it goes, so two sources called `photo.png` in
  different folders become `photo.png` and `photo (1).png`. With "Replace", only files that
  existed before the batch are replaced. The final step is a no-clobber hard link: a file that
  appears in the meantime is never overwritten.
- **Events.** Progress arrives as `batch://item` / `batch://finished` events. The UI applies
  them once per animation frame and smooths progress bars with springs.

**Queue shortcuts:**

| Key | Action |
| --- | --- |
| Enter | Convert pending items |
| Esc | Cancel the running conversion |
| Delete | Remove the selected item (and cancel it if running) |
| ↑ / ↓ | Select the previous / next item |
| Alt+↑ / Alt+↓ | Move the selected item |
| Ctrl/⌘+Z | Undo the last queue change (add, remove, clear, reorder) |
| Ctrl/⌘+O, Ctrl/⌘+Shift+O | Add images / add a folder |

## How conversion keeps detail

- **One registry** ([registry.rs](src-tauri/src/registry.rs)) says what each format can hold:
  bit depths, alpha, lossless and lossy modes, and metadata. The inspector, the file dialogs and
  the planner are all built from it.
- **Planner** ([pipeline.rs](src-tauri/src/pipeline.rs) `plan`). Before anything is written, it
  lists each loss for the current target with a severity (info / warn / block) and a suggested
  format. Possible losses: bit-depth reduction, flattened alpha, dropped metadata, lossy
  encoding, 4:2:0 chroma, flattened animation, and HDR to SDR (blocked; AVIF suggested).
  Phase 5 adds: vectors rasterized, raw development, palette reduction, icon sizes, CMYK and
  color conversion, float clamping and linear-light sources.
- **Pixels.** Pixels stay at source precision end to end. Only icons are resampled (Lanczos3 in
  gamma-correct, premultiplied linear light). Orientation is applied to the pixels and EXIF
  orientation is reset to 1.
- **Defaults.** Encoding defaults to lossless. JPEG uses mozjpeg at q95 with 4:4:4 chroma.
- **Color.** ICC profiles are never stripped. If a source describes its color only with CICP
  (AVIF/HEIC), lcms2 builds an equivalent ICC profile. A gray profile is converted to an
  equivalent RGB one for RGB-only targets. Targets without a profile slot (GIF, BMP, ICO,
  ICNS, QOI) get their pixels converted to sRGB. Linear float sources (EXR, HDR, JXR) get the sRGB
  curve for integer targets, and EXR output is linear BT.709.
- **Metadata.** EXIF, XMP and ICC are carried into every target that can hold them. GPS
  removal is on by default and wipes the coordinates in EXIF and XMP.
- **Verify.** Verify re-decodes the written file and reports pixel identity (or PSNR), plus
  whether the profile, EXIF, XMP, GPS and every animation frame were kept.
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
- libjxl is **BSD-3-Clause**. LibRaw is dual-licensed **CDDL-1.0 / LGPL-2.1**; Pictotoy uses it
  under CDDL-1.0, linked dynamically. Its dependency jasper is under the JasPer License 2.0.
- PDFium (BSD-3/Apache-2.0) is loaded at runtime from the
  [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) build. Without it, PDF reading
  is unavailable; PDF writing doesn't need it.
- The installers ship these as separate DLLs, so users can replace them, together with their
  license texts and links to their exact source code: the upstream release plus vcpkg's build
  patches (see [Source code of LGPL and CDDL libraries](#source-code-of-lgpl-and-cddl-libraries)).

The native libraries are default cargo features: `libheif`, `libjxl` (JPEG XL writing) and
`libraw` (camera raws). With `--no-default-features` the app reads HEIC through the OS codecs
only and can't write AVIF or JPEG XL or read raws.

## Development setup

Requirements: Node.js 20+, Rust (stable, via [rustup](https://rustup.rs)), and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your OS.

### Windows

```powershell
git clone https://github.com/microsoft/vcpkg C:\dev\vcpkg
C:\dev\vcpkg\bootstrap-vcpkg.bat -disableMetrics
# explicit features only: the default ones pull in GPL x265
C:\dev\vcpkg\vcpkg install "libheif[core,libde265,aom]:x64-windows" libjxl:x64-windows libraw:x64-windows
setx VCPKG_ROOT C:\dev\vcpkg   # then open a new terminal
# PDFium: extract pdfium-win-x64.tgz from github.com/bblanchon/pdfium-binaries
setx PDFIUM_DIR C:\dev\pdfium   # the folder that holds bin\pdfium.dll
# AI upscaler: from realesrgan-ncnn-vulkan-20220424-windows.zip (Real-ESRGAN v0.2.5.0 release),
# put realesrgan-ncnn-vulkan.exe, vcomp140.dll and models\realesrgan-x4plus*.{param,bin} in:
setx UPSCALER_DIR C:\dev\realesrgan
```

`src-tauri/build.rs` compiles the small C shims in `src-tauri/native` against the vcpkg
headers and copies the DLLs (libheif, libjxl, LibRaw and their dependencies, plus
`pdfium.dll`) next to the built executable. The vcpkg libraries link the dynamic Visual C++
runtime, so it also copies `msvcp140.dll`, `vcruntime140.dll` and `vcruntime140_1.dll` from
the newest Visual Studio redist folder (or from `VCREDIST_DIR`). It copies the upscaler into
`upscaler/` there. Everything is also staged in `src-tauri/natives/` for the installers. Without `UPSCALER_DIR`, AI upscaling shows as not installed; Lanczos3 still
works.

### macOS

```sh
brew install libheif jpeg-xl libraw
```

Homebrew's libheif is built with x265. That's fine for local development, but a release build
must bundle a libheif built without x265, as on Windows.

### Linux (Debian/Ubuntu)

```sh
sudo apt install libheif-dev libde265-dev libaom-dev libjxl-dev libraw-dev
```

On macOS and Linux, set `VCPKG_ROOT` to a vcpkg tree with libjxl and libraw (the shims build
against it), `PDFIUM_DIR` to an extracted pdfium-binaries build, and `UPSCALER_DIR` to the
contents of the Real-ESRGAN macOS or Ubuntu zip (the binary and the two x4plus models).

### Run

```sh
npm install
npm run tauri dev        # desktop app
npm run build            # type-check + build the frontend
cd src-tauri && cargo test
```

### Installers

```sh
npm run tauri build      # Windows: NSIS (.exe) and MSI in src-tauri/target/release/bundle/
```

With `VCPKG_ROOT`, `PDFIUM_DIR` and `UPSCALER_DIR` set as above, the release build:

- regenerates the third-party notices (`npm run licenses`, below);
- builds the frontend and the release binary;
- packs the binary, `natives/` (codec DLLs, Visual C++ runtime, PDFium, `upscaler/`) and
  THIRD_PARTY_NOTICES.txt into both installers.

The NSIS installer installs for the current user and needs no administrator rights. The MSI
installs per machine. Installing a newer version over an older one upgrades it in place. On
first use, the Tauri CLI downloads NSIS and WiX into its cache.

On a Mac, `npm run tauri build -- --target universal-apple-darwin` builds a universal app and
DMG. On Linux, `npm run tauri build` builds an AppImage and a .deb. Neither has been built
yet, and their native libraries aren't bundled yet (see Known limitations).

`npm run licenses` (`scripts/licenses.mjs`) rebuilds the notices from what actually ships:

- the Rust crates linked into the app for the target platform (normal dependencies only);
- the npm packages bundled into the UI;
- the vcpkg libraries and PDFium, from their own copyright files;
- the upscaler, ncnn and the models;
- the Visual C++ runtime.

It writes `src-tauri/licenses/THIRD_PARTY_NOTICES.txt` and `src/generated/licenses.json` (the
About screen). It fails if any component is GPL-only. For libheif, libde265 and LibRaw it also
records the exact source archives and the vcpkg commit that built them (below).

The installers also install Pictotoy's own `LICENSE` as LICENSE.txt.

## Updates and network use

Pictotoy makes no network calls except one, and only if you allow it: the update check. It is
off by default. You can turn on "Check for updates once a day" or press "Check now" in About
(the ⓘ button in the titlebar, or "Check for updates" in Ctrl+K).

The check asks the GitHub API for this repository's latest release, using the operating
system's own TLS. It sends a generic User-Agent and nothing about you or your files. If a newer
version exists, a "Download" link opens the release page; installing it upgrades the app in
place. Nothing downloads or installs on its own.

The Windows installer may download Microsoft's WebView2 runtime during setup, if the system
lacks it. Windows 11 and up-to-date Windows 10 already include it.

**What `cargo test` checks:**
- Every synthetic source layout goes through every writable target: 8/16-bit, gray, alpha
  and float.
- Lossless round trips must be pixel-identical.
- Lossy ones must clear a PSNR floor.
- Metadata, GPS stripping, orientation, CICP→ICC, alpha flattening, planner warnings and the
  never-overwrite rule are covered.
- Batches: parallel items never claim the same output name, "Replace" never replaces a
  sibling's output, and a paused batch starts nothing until resumed. A cancelled batch writes
  nothing, and cancelling one file spares the rest. A damaged file fails on its own, and the
  memory budget runs oversized items one at a time.
- Upscaling: cross-fade weights sum to one everywhere, Lanczos tiles meet without seams at
  8/16-bit, gray+alpha and float (HDR values kept), and cancelling stops it. A whole conversion
  upscales, names and verifies the result, and the planner blocks AI on float images. With the
  sidecar installed and a GPU present, both models run for real: the result reduced back matches
  the source above 30 dB, edges stay sharp, and 16-bit gradients keep more than 256 levels.
- Formats: profile-less targets store sRGB exactly, icons hold every size, GIF stays close,
  animations keep every frame and its timing, EXR round-trips linear light, PSD composites,
  SVG and PDF render at 300 dpi, page paths round-trip and Ultra HDR gain maps are detected.

To re-measure the memory factors, run the ignored probe and watch the process's peak working
set: `PICTOTOY_MEASURE=big.png PICTOTOY_MEASURE_FORMAT=avif cargo test measure_one_conversion -- --ignored`.

Set `PICTOTOY_FIXTURES=/path/to/folder` (default `../fixtures`) to also convert real
HEIC/AVIF/JPEG files. For HEIC, the test checks that the OS decoder and libheif agree. Set
`PICTOTOY_RAW=/path/to/folder` to develop real camera raws and check their size, orientation
and camera metadata (CC0 samples from [raw.pixls.us](https://raw.pixls.us) work well).

## Known limitations

- Inspecting a file decodes it fully, and its thumbnail decodes it again. That is fine for
  photos but slow for folders of very large images; a header-only probe would fix it.
- Progress inside one stage is not reported: a long AVIF encode shows as one step.
- HDR (PQ/HLG) images are shown without tone mapping, and the caption says so.
- The result preview for a lossy target re-encodes the whole image. For a very large image at
  a slow setting (lossy AVIF), it can take seconds to appear.

- The macOS ImageIO decode path is written but not yet compiled or tested on a Mac.
- TIFF output keeps ICC and XMP but not EXIF. The planner says so and suggests PNG.
- CMYK JPEG is converted naively and its profile is dropped. The planner warns about it.
- There is no HDR tone mapping yet: PQ/HLG sources can be converted to AVIF only.
- Lossy WebP is always 4:2:0. The planner warns and offers lossless WebP.
- WIC's 180° orientation can't be cross-checked against libheif. Rotations by 90° are checked
  through the dimensions.
- PSD: only the flattened composite is read, not layers. Lab PSDs are not supported.
- SVG and PDF are rasterized at a fixed 300 dpi (capped at 200 MP). SVG text uses system fonts.
- JPEG XL output is a still image; animated sources should go to WebP, PNG or GIF.
- JPEG XR reads only on Windows. HEIC can't be written (see above).
- Raws are developed with fixed settings (camera white balance, no exposure or noise controls).
- AI upscaling needs a Vulkan GPU (the sidecar has no CPU mode); without one, only Lanczos3 is
  offered. Float/HDR images can be upscaled with Lanczos3 only.
- Animations aren't upscaled when the target keeps them animated.
- The compare view holds the whole upscaled result in memory. For very large results (4× of a
  24 MP photo is 384 MP), opening it takes time and memory.
- The installers aren't code-signed yet, so Windows SmartScreen warns before the first run
  ("More info" → "Run anyway").
- macOS and Linux packaging is configured but untested. The libheif/libjxl/LibRaw dylibs and .so
  files, PDFium and the upscaler still need bundling on those platforms.
- Updates are found, not installed: the download link opens the release page.
- A pasted picture arrives as 8-bit sRGB (the clipboard carries no profile or depth); paste
  the file itself to keep everything.
- JPEG XL DNGs: opcode lists (lens corrections) and ProfileHueSatMap/LookTable are not applied.
  Apple's ProRAW files use neither in the main image.

## Project layout

```
src/                     React UI
  index.css              design tokens (spacing, type, weights, sizes, colors, light/dark)
  motion.ts              the only spring presets (snappy / smooth / gentle) + reduced-motion hook
  Titlebar.tsx           custom titlebar (macOS overlay traffic lights; drawn caption buttons elsewhere)
  App.tsx                queue · canvas · inspector, context menus
  CommandPalette.tsx     Ctrl+K palette and the commands it offers
  AboutDialog.tsx        version, update check, third-party licenses
  generated/licenses.json  notices for the About screen (npm run licenses)
  presets.ts             built-in presets, custom presets in local storage
  store.ts               Zustand queue state; inspection, planning and conversion
  ipc.ts                 typed wrappers for the Rust commands
  viewer/                canvas viewer: tiles, pan/zoom/compare, glide physics
src-tauri/src/
  registry.rs            format capabilities (drives the UI)
  pipeline.rs            plan → prepare → encode → verify → no-clobber write
  jobs.rs                scheduler, batches, pause/cancel, progress events
  codecs/                decoders and encoders (generic, heif, os_heic, jpeg, png, webp, tiff,
                         jxl, raw, psd, svg, pdf, icons, anim, simple)
  resize.rs              Lanczos3 in linear light (icon sizes)
  upscale.rs             Real-ESRGAN sidecar, GPU probe, tiling and seamless blending, Lanczos3
                         upscale, fit to a long edge
  clipboard.rs           paste: copied files or a copied picture
  update.rs              the optional update check
src-tauri/licenses/      THIRD_PARTY_NOTICES.txt and license texts not shipped by the sources
src-tauri/natives/       (generated) everything installed beside the executable
scripts/licenses.mjs     third-party notices generator
LICENSE                  MIT License for Pictotoy itself
src-tauri/native/        C shims for libjxl and LibRaw
  metadata/              EXIF/XMP parsing, orientation, GPS stripping, EXIF writer (raws)
  color.rs               lcms2: CICP→ICC, gray→RGB profiles, profile descriptions
  preview.rs             color-tagged thumbnails
  viewer.rs              tiled full-resolution views: color conversion, pyramid, result views
  commands.rs            Tauri commands
  tests.rs               cross-format round-trip tests
```

## Third-party licenses

- **Frontend:** Tailwind CSS (MIT), Motion (MIT), Radix UI (MIT), Lucide (ISC), Zustand (MIT),
  Inter (OFL-1.1), @tauri-apps/plugin-dialog and plugin-opener (MIT/Apache-2.0).
- **Rust:**
  - Tauri and its plugins (MIT/Apache-2.0), `windows` (MIT/Apache-2.0), objc2 crates
    (Zlib/Apache-2.0/MIT).
  - image, png, tiff (MIT/Apache-2.0), mozjpeg (IJG/BSD/Zlib), libwebp via `webp` (BSD-3),
    oxipng (MIT), lcms2 (MIT), libheif-sys (MIT), thiserror, rayon (MIT/Apache-2.0).
  - jxl-oxide (MIT/Apache-2.0), resvg (Apache-2.0/MIT), pdfium-render (MIT/Apache-2.0), icns
    (MIT), libwebp-sys (MIT), flate2 (MIT/Apache-2.0), cc (MIT/Apache-2.0), arboard
    (MIT/Apache-2.0) with clipboard-win (BSL-1.0) and x11rb (MIT/Apache-2.0).
- **Native:** libheif (LGPL-3.0), libde265 (LGPL-3.0), aom (BSD-2-Clause), libjxl
  (BSD-3-Clause) with highway (Apache-2.0) and brotli (MIT), LibRaw (CDDL-1.0) with jasper
  (JasPer 2.0), libjpeg-turbo (IJG/BSD-3) and zlib, Little CMS (MIT), PDFium
  (BSD-3/Apache-2.0); all dynamically linked or loaded.
- **Upscaler (separate process):** Real-ESRGAN ncnn-vulkan (MIT) and the realesrgan-x4plus /
  realesrgan-x4plus-anime models (BSD-3-Clause), built on ncnn (BSD-3-Clause). On Windows its
  OpenMP runtime `vcomp140.dll` comes under the Microsoft Visual C++ redistributable terms.
- **Runtime (Windows):** `msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`, shipped
  app-local as Visual Studio "Distributable Code".
- **Update check:** ureq (MIT/Apache-2.0) over native-tls (MIT/Apache-2.0).

The full list, with every license text, is in the app (About → Third-party software) and in
`THIRD_PARTY_NOTICES.txt`, installed with the app. The upscaler release zip also contains a
debug `vcomp140d.dll`; it is not redistributable and is never shipped. Only models that allow
redistribution are shipped; no non-commercial models.

### Source code of LGPL and CDDL libraries

libheif and libde265 (LGPL-3.0) and LibRaw (CDDL-1.0) require that anyone who receives the
binaries can get their complete source code. THIRD_PARTY_NOTICES.txt and the About screen link
to it for each build:

- the upstream release archive (for example `strukturag/libheif` tag `v1.23.7`);
- the vcpkg port at the exact vcpkg commit used, which holds the build patches.

When publishing a GitHub Release, also attach those archives so the source stays available
from the same place as the installers. vcpkg keeps them in `$VCPKG_ROOT/downloads`
(`strukturag-libheif-v*.tar.gz`, `strukturag-libde265-v*.tar.gz`, `LibRaw-LibRaw-*.tar.gz`,
`LibRaw-LibRaw-cmake-*.tar.gz`); add the three port folders from `$VCPKG_ROOT/ports` for the
patches.

## License

Pictotoy is released under the [MIT License](LICENSE), Copyright (c) 2026 Kaei. Third-party
components keep their own licenses, listed above and in THIRD_PARTY_NOTICES.txt.
