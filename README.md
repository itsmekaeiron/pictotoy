# Pictotoy

An offline photo converter for the desktop, with color looks, skin retouch, smart framing and
AI upscaling. Convert between dozens of formats without losing detail, and enlarge images 2×, 3×
or 4× on your own GPU. Your photos never leave your computer: no accounts, no uploads, no
telemetry.

![Pictotoy with the Momiji look, comparing the original and the result](docs/screenshots/looks.png)

Free and open source under the [MIT License](LICENSE). If Pictotoy is useful to you, you can
[buy me a coffee](https://buymeacoffee.com/kaei).

## Download

Get the latest installer from the [Releases page](https://github.com/itsmekaeiron/pictotoy/releases/latest):

- **Pictotoy_x.y.z_x64-setup.exe**: recommended. Installs for your user account only, without
  administrator rights.
- **Pictotoy_x.y.z_x64_en-US.msi**: installs for every user of the PC; needs administrator
  rights.

Pictotoy runs on 64-bit Windows 10 and 11. AI upscaling needs a GPU with Vulkan support (most
recent NVIDIA, AMD and Intel GPUs); without one, Pictotoy upscales with Lanczos3
instead. macOS and Linux versions are planned.

The installers aren't code-signed yet, so Windows SmartScreen warns about an unknown publisher.
Click **More info**, then **Run anyway**. Each release lists SHA-256 checksums for its files.

To update, run the newer installer; it upgrades the app in place.

## Features

- **Many formats.** JPEG, PNG, WebP, AVIF, JPEG XL, TIFF, GIF, BMP, ICO, ICNS, OpenEXR and PDF
  are read and written. HEIC, camera raws (including iPhone ProRAW), PSD, SVG, Radiance HDR and
  more are read. See [Formats](#formats).
- **Nothing lost without warning.** Bit depth, transparency, color profiles, EXIF and XMP are
  kept. Before converting, Pictotoy lists anything the target format can't hold and suggests a
  format that can. An optional Verify step re-reads each saved file to confirm it.
- **Seasonal looks.** Twenty color looks inspired by Japan's seasons, from Sakura in spring to
  Sumi-e ink painting in winter, shown live on your photo. Each look opens up into the controls
  it is made of (light, color, toning and selective color), so you can adjust any part of it
  or build your own. Use one look for every photo or give each photo its own. See
  [Seasonal looks](#seasonal-looks).
- **Skin retouch.** Finds the faces in a photo and retouches only their skin: smoothing that
  keeps pores, even tone, brightening, warmth and a soft "glass skin" glow. Choose who gets
  retouched, or draw a box around a face it missed. Eyes, brows, lips and hair stay sharp. See
  [Skin retouch](#skin-retouch).
- **Frame and reframe.** Crop, turn, mirror and straighten. Pick a shape (1:1, 5:4, 3:2, 16:9
  or free) and the crop goes around the people in the photo, or else around what stands out. When
  a photo doesn't fit the shape, keep all of it and fill the rest with a blur of the photo, its
  edges mirrored or a color. Nothing is made up.
- **More versions of each photo.** One convert can also save a web copy, a square, a 9:16 story
  or a thumbnail, each with its own format, size and shape.
- **Watch a folder.** Photos copied or saved into a folder are added and converted with your
  settings while Pictotoy is open. Or right-click photos and folders in Explorer and choose
  **Convert with Pictotoy** (on Windows 11, under **Show more options**).
- **Drag converted files out** of the window to a folder, a chat or another app.
- **Undo everything, edit many at once.** Every change can be undone and redone by name. Select
  several photos to give them the same look, retouch or framing, or copy one photo's edits and
  paste them on others.
- **Start from a goal.** Open on Windows, Share online, Make smaller, Keep a perfect copy, Print
  or Bigger & sharper set the right format and size; the details stay under More options. Your
  photos and their edits are offered back when you reopen Pictotoy.
- **AI upscaling.** 2×, 3× or 4× with Real-ESRGAN (photo and illustration models) and an
  adjustable denoise, or Lanczos3 without a GPU. See [How upscaling works](#how-upscaling-works).
- **Batches.** Convert whole folders in parallel, with pause, resume, cancel, retry and undo.
  Existing files are never overwritten unless you choose to replace them.
- **Compare viewer.** Zoom to 3200% on full-resolution images and drag a divider between the
  original and the result.
- **Presets and resizing.** Web, Archive, Social, iPhone → Windows and Print presets, plus your
  own. Limit the long edge to resize as you convert.
- **Keyboard-first.** A command palette (Ctrl+K), shortcuts for everything, right-click menus,
  and pasting images straight from the clipboard.
- **Accessible.** Screen-reader labels, visible focus, WCAG AA contrast in light and dark
  themes, and reduced motion when the OS asks for it.

| | |
| --- | --- |
| ![Skin retouch, comparing the original and the Glass skin style, zoomed in](docs/screenshots/retouch.png) | ![The Frame tab: a 1:1 shape with the rest filled by a blur of the photo](docs/screenshots/frame.png) |
| **Skin retouch** smooths and evens skin while keeping its texture. | **Frame** a photo to any shape, cropped or filled. |
| ![More versions: a square and a 9:16 story saved with each photo](docs/screenshots/versions.png) | ![The start screen with goal cards](docs/screenshots/welcome.png) |
| **More versions** from one convert. | **Start from a goal**, or keep every setting. |

<sub>Photos in the screenshots: "Lake Khövsgöl, Mongolia" by Bernard Gagnon and "Face portrait"
by William Stitt, both released under CC0 (via Wikimedia Commons).</sub>

## Privacy

Pictotoy makes no network connections, with one optional exception: the update check. It is
**off by default**. You can turn on "Check for updates once a day", or press "Check now", in
About (the ⓘ button in the titlebar, or "Check for updates" in Ctrl+K).

The check asks the GitHub API for this repository's latest release, using the operating
system's own TLS. It sends a generic User-Agent and nothing about you or your files. If a newer
version exists, a "Download" link opens the release page. Nothing downloads or installs on its
own.

During setup, the Windows installer downloads Microsoft's WebView2 runtime only if the system
lacks it. Windows 11 and up-to-date Windows 10 already include it.

Presets and settings are stored on this computer only. Face detection for skin retouch runs on
this computer, with a model built into the app; faces are never sent anywhere or saved.

## Keyboard and commands

| Keys | Does |
| --- | --- |
| Ctrl+K (⌘K) | Command palette: every action, format, setting and preset, searchable |
| Ctrl+O / Ctrl+Shift+O | Add images / add a folder |
| Ctrl+V | Paste copied files, or a copied picture (saved as a PNG in Pictures\Pictotoy\Pasted) |
| Enter | Convert what's ready |
| Space | Compare with the result |
| Delete | Remove the selected image (cancels it if converting) |
| Ctrl+Z | Undo a queue change (add, remove, clear, reorder) |
| ↑ / ↓, Alt+↑ / Alt+↓ | Select the previous or next image / move it |
| Ctrl+0, Ctrl+1, Ctrl+= / Ctrl+− | Fit, actual pixels, zoom in / out |
| Esc | Cancel the running conversion (or close the palette or a menu) |
| Shift+F10 or right-click | Menu for a queue item or the preview |

**In the viewer:**

| Key / gesture | Action |
| --- | --- |
| Mouse wheel, pinch | Zoom around the pointer |
| Trackpad scroll, drag | Pan |
| Double-click | Toggle fit and actual pixels at the pointer |
| ←/→ on the divider (Shift for bigger steps), Home/End | Move the compare divider |

### Presets

A preset holds every conversion setting: format, compression, size limit, upscaling, metadata
and verify. The inspector shows which preset the current settings match, or "Custom settings".
The inspector has four tabs: **Convert** (preset, format, size, upscaling, metadata, where to
save), **Look**, **Retouch**, and **Details** (the selected image and what converting it changes; a badge
counts its warnings).

| Preset | Settings |
| --- | --- |
| Default | Lossless PNG, metadata kept, GPS removed |
| Web | WebP quality 82, long edge ≤ 2560 px, metadata removed |
| Archive · Lossless | Lossless JPEG XL (PNG if unavailable), everything kept, GPS included |
| Social | JPEG quality 90, long edge ≤ 2048 px, metadata removed |
| iPhone → Windows | JPEG quality 95, metadata and location kept |
| Print | Lossless TIFF (16-bit kept), GPS removed |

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
| Camera raw | ✓ | — | LibRaw, developed with the camera's white balance into 16-bit Rec. 2020; EXIF rebuilt from the raw's tags. DNG/ProRAW, CR2/CR3, NEF, ARW, RAF, ORF, RW2 and more. ProRAW from the iPhone 16 Pro on (DNG 1.7, JPEG XL tiles) is developed by Pictotoy's own decoder (see below). |
| PSD / PSB | ✓ | — | The flattened composite, at its bit depth, with alpha, ICC, EXIF and XMP. CMYK is converted with its embedded profile. |
| SVG / SVGZ | ✓ | — | resvg at 300 dpi. External files are never loaded. |
| CUR, TGA, DDS, PNM, Radiance HDR | ✓ | — | |
| JPEG XR | ✓ | — | Windows only (WIC). |

Formats whose library is missing from a build show as unavailable, with the reason.

### HEIC decoding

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

Against the JPEG preview Apple embeds, the render matches tone and brightness (about 26–28 dB
PSNR). It is slightly warmer: Apple neutralizes mixed lighting further than the file's as-shot
white balance does.

## Seasonal looks

Open the **Look** tab in the inspector and pick a look; filter by season if you like. Each tile
previews the selected photo with that look, and the main view shows the look on the full image
as soon as you pick it, at any zoom. Press Space to compare the original with the exact
converted result. **Strength** blends between the original (0%) and the full look (100%).
**Original** removes the look.

| Season | Look | Meaning | Character |
| --- | --- | --- | --- |
| 春 Spring | Sakura 桜 | Cherry blossom | Airy and bright; blossoms turn soft pink, gentle contrast, calm greens |
| | Hanagasumi 花霞 | Blossom haze | Soft pastels, faded blacks, pale highlights |
| 梅雨 Early summer, rainy season | Shinryoku 新緑 | Fresh green | Clear and luminous; young leaves glow yellow-green |
| | Ajisai 紫陽花 | Hydrangea | Cool and moody; deeper blues and violets over teal shadows |
| 夏 Summer | Natsuzora 夏空 | Summer sky | Crisp contrast, deep clear blues, turquoise water, natural skin |
| | Hanabi 花火 | Fireworks | Summer nights; blue-black shadows and warm, glowing lights |
| 秋 Autumn | Momiji 紅葉 | Autumn leaves | Rich maple reds and ginkgo golds, greens toward olive |
| | Akibare 秋晴れ | Clear skies | Golden low light, mellow contrast, warm highlights over cool shadows |
| 冬 Winter | Yukigeshiki 雪景色 | Snowscape | Clean bright whites, cool blue shadows, quiet colors |
| | Fuyu no Akari 冬の灯 | Winter lights | Warm illuminations glowing against cool blue shadows |

More looks for each season:

| Season | Look | Meaning | Character |
| --- | --- | --- | --- |
| 春 Spring | Ume 梅 | Plum blossom | Crisp early-spring air; deep magenta-pink blossoms, clean whites |
| | Nanohana 菜の花 | Rapeseed | Sunny and warm; glowing yellows, fresh greens, clear blue sky |
| 梅雨 Rainy season | Kosame 小雨 | Light rain | Soft gray-teal light, low contrast, quiet colors |
| | Hotaru 蛍 | Fireflies | Dark teal dusk with small yellow-green glows |
| 夏 Summer | Umi 海 | The sea | Airy and bright; turquoise water, sun-bleached sand |
| | Yūyake 夕焼け | Sunset glow | Warm orange and rose light over violet shadows |
| 秋 Autumn | Ichō 銀杏 | Ginkgo gold | Luminous yellows, soft warm light, olive greens |
| | Tsukimi 月見 | Moon viewing | Deep indigo night, pale gold moonlight |
| 冬 Winter | Hatsuhinode 初日の出 | First sunrise | Gold and rose light over deep blue shadows |
| | Sumi-e 墨絵 | Ink painting | Black and white with warm paper whites and cool ink shadows |

### Adjusting a look

Switch from **Looks** to **Adjust** to see what the current look is made of. Every slider
starts at the look's own value (marked on the track), and the photo updates as you drag:

- **Light:** exposure, contrast, fade blacks, soften whites.
- **Color:** temperature, tint, saturation, vibrance (spares skin tones), clean highlights.
- **Toning:** a hue and amount for the shadows and for the highlights.
- **Selective color:** the colors the look changes (for example Sakura's pinks, reds, greens
  and blues), each with hue shift, saturation and lightness, plus which hues it targets. Add
  up to eight colors or remove any.

Double-click a slider or use its reset button to return it to the look's value; **Reset to
<look>** undoes every change. A changed look is marked **Edited** and named "(adjusted)" in
the preview and the conversion notes. **Custom** starts from the original with every control
at rest and a row for each main color, to build your own look. Picking another look replaces
your changes, with **Undo** in the notification.

Looks are also in the command palette (Ctrl+K, then type a look or season name), and presets
remember the look, its strength and your adjustments.

### A look for each photo

A look applies to every photo by default. To give one photo its own, select it and choose
**This photo** at the top of the Look tab: it starts from the default, and whatever you change
from then on (look, strength, adjustments) applies to that photo only. The queue marks it with
a palette icon. **All photos** returns it to the default (Undo brings its own back), and **Use
for all photos** makes its look the new default. Skin retouch works the same way in the
Retouch tab. A batch converts each photo with its own look and retouch.

How a look is applied ([looks.rs](src-tauri/src/looks.rs)):

- **Where.** Right after decoding, before upscaling and resizing, as its own progress step. The
  compare view and Verify both work on the graded image.
- **Color space.** Pixels are converted from the image's own profile to linear light. White
  balance and exposure are applied there; tone, saturation and hue adjustments run in OKLab,
  which is perceptually uniform, so a color keeps its hue as it gets lighter or richer. The
  result is converted back to the original profile.
- **Quality.** The original bit depth, alpha and color profile are kept. The tone curve is
  strictly increasing (tones never invert). Out-of-gamut colors are pulled toward their own
  lightness, keeping hue, instead of being clipped per channel. Vibrance spares skin tones.
  8-bit output is dithered so smooth gradients don't band. Gray images get only the tonal part
  and stay gray. Float (HDR) values above 1 are kept.
- **Grades, not LUTs.** Each look is a small set of parameters written for Pictotoy, with no
  third-party presets or lookup tables.

## Skin retouch

Open the **Retouch** tab and turn on **Retouch skin**. Pictotoy finds the faces in the selected
photo and numbers them left to right, both in the panel and on the photo. Click a face (in the
panel or on the photo) to include it or leave it out; **All** and **None** choose everyone or
no one. If a face wasn't found (a profile, or one partly hidden), click **Add a face** and drag
a box around it. Each photo remembers its own choice. In a batch, photos you haven't looked at
have every face found retouched.

Pick a style, then fine-tune it:

| Style | Character |
| --- | --- |
| Natural | Clears blemishes and evens tone; skin texture stays |
| Soft | Smoother and a little brighter, still with pores |
| Glass skin | Clear, even and dewy, with a soft glow on the high points |

- **Smooth skin** softens blemishes, bumps and uneven texture.
- **Keep texture** sets how much of the finest texture (pores) stays under the smoothing, so
  skin still looks like skin.
- **Even tone** evens out redness, blotches and dark patches.
- **Brighten** lifts and clears the skin, more in the midtones than in the highlights.
- **Glow** adds a soft, dewy sheen on the cheeks, nose and forehead.
- **Warmth** makes skin cooler (pinker) or warmer (more golden).

The photo updates as you drag: first at a reduced size, then at full resolution once you stop.
Retouching is applied before the look, so the two combine. Space compares with the original.

How it works ([faces.rs](src-tauri/src/faces.rs), [retouch.rs](src-tauri/src/retouch.rs)):

- **Finding faces.** The [YuNet](https://github.com/opencv/opencv_zoo/tree/main/models/face_detection_yunet)
  face detector (MIT) runs on the CPU through [tract](https://github.com/sonos/tract), over the
  whole photo and then over overlapping tiles so small faces in group photos are found too.
  It also finds the eyes, nose tip and mouth corners.
- **Finding skin.** Each face's own skin color is measured on its cheeks and nose, and only
  similar colors within the face and neck are retouched. Eyes, brows and lips are cut out
  using the face's landmarks, and the edges follow the photo's own edges, so hair and
  background stay untouched.
- **Natural results.** Smoothing works on the middle-sized detail where blemishes are and
  leaves the finest texture alone. Every size is measured against the face's width, so a small
  face in a group photo and a full-frame portrait get the same look.
- **Quality.** Bit depth, alpha and color profile are kept, as with looks. HDR (PQ/HLG) and
  animated images aren't retouched yet; the planner says so.

## Known limitations

- **Platforms.** Windows only for now. macOS and Linux packaging is configured but untested:
  the native libraries, PDFium and the upscaler still need bundling there, and the macOS
  ImageIO decode path hasn't been compiled on a Mac yet.
- **Updates** are found, not installed: the download link opens the release page.
- **HDR.** PQ/HLG images are shown without tone mapping (the caption says so) and can be
  converted to AVIF only. Seasonal looks and skin retouch aren't applied to them yet; the
  planner says so.
- **Formats:**
  - HEIC can't be written (see above). JPEG XR is read on Windows only.
  - TIFF output keeps ICC and XMP but not EXIF. The planner says so and suggests PNG.
  - CMYK JPEG is converted naively and its profile is dropped. The planner warns about it.
  - Lossy WebP is always 4:2:0. The planner warns and offers lossless WebP.
  - JPEG XL output is a still image; animated sources should go to WebP, PNG or GIF.
  - PSD: only the flattened composite is read, not layers. Lab PSDs are not supported.
  - SVG and PDF are rasterized at a fixed 300 dpi (capped at 200 MP). SVG text uses system fonts.
  - Raws are developed with fixed settings (camera white balance, no exposure or noise
    controls).
  - JPEG XL DNGs: opcode lists (lens corrections) and ProfileHueSatMap/LookTable are not
    applied. Apple's ProRAW files use neither in the main image.
  - WIC's 180° orientation can't be cross-checked against libheif. Rotations by 90° are
    checked through the dimensions.
- **Upscaling:**
  - AI upscaling needs a Vulkan GPU (the upscaler has no CPU mode); without one, only Lanczos3
    is offered. Float/HDR images can be upscaled with Lanczos3 only.
  - Animations aren't upscaled when the target keeps them animated.
  - The compare view holds the whole upscaled result in memory. For very large results (4× of a
    24 MP photo is 384 MP), opening it takes time and memory.
- **Performance:**
  - Inspecting a file decodes it fully, and its thumbnail decodes it again. That is fine for
    photos but slow for folders of very large images.
  - Progress inside one stage is not reported: a long AVIF encode shows as one step.
  - The result preview for a lossy target re-encodes the whole image. For a very large image
    at a slow setting (lossy AVIF), it can take seconds to appear.
- **Clipboard.** A pasted picture arrives as 8-bit sRGB (the clipboard carries no profile or
  depth); paste the file itself to keep everything.

## How it works

### How conversion keeps detail

- **One registry** ([registry.rs](src-tauri/src/registry.rs)) says what each format can hold:
  bit depths, alpha, lossless and lossy modes, and metadata. The inspector, the file dialogs and
  the planner are all built from it.
- **Planner** ([pipeline.rs](src-tauri/src/pipeline.rs) `plan`). Before anything is written, it
  lists each loss for the current target with a severity (info / warn / block) and a suggested
  format. Possible losses: bit-depth reduction, flattened alpha, dropped metadata, lossy
  encoding, 4:2:0 chroma, flattened animation, HDR to SDR (blocked; AVIF suggested), vectors
  rasterized, raw development, palette reduction, icon sizes, CMYK and color conversion, float
  clamping and linear-light sources.
- **Pixels.** Pixels stay at source precision end to end. Icons and size limits are resampled
  with Lanczos3 in gamma-correct, premultiplied linear light. Orientation is applied
  to the pixels and EXIF orientation is reset to 1.
- **Defaults.** Encoding defaults to lossless. JPEG uses mozjpeg at q95 with 4:4:4 chroma.
- **Color.** ICC profiles are never stripped. If a source describes its color only with CICP
  (AVIF/HEIC), lcms2 builds an equivalent ICC profile. A gray profile is converted to an
  equivalent RGB one for RGB-only targets. Targets without a profile slot (GIF, BMP, ICO,
  ICNS, QOI) get their pixels converted to sRGB. Linear float sources (EXR, HDR, JXR) get the
  sRGB curve for integer targets, and EXR output is linear BT.709.
- **Metadata.** EXIF, XMP and ICC are carried into every target that can hold them. GPS
  removal is on by default and wipes the coordinates in EXIF and XMP.
- **Verify.** Verify re-decodes the written file and reports pixel identity (or PSNR), plus
  whether the profile, EXIF, XMP, GPS and every animation frame were kept.
- **Writes.** Files are written atomically (temp file + rename). The source is never
  overwritten. When a name is taken: keep both / skip / replace.

### How upscaling works

[upscale.rs](src-tauri/src/upscale.rs) runs **Real-ESRGAN ncnn-vulkan** as a separate process.
It runs on any GPU with Vulkan (NVIDIA, AMD, Intel, Apple through MoltenVK).

| Method | Model | Use for |
| --- | --- | --- |
| AI · Photo | realesrgan-x4plus | photographs |
| AI · Illustration | realesrgan-x4plus-anime | drawings, illustrations, anime |
| Lanczos3 (no AI) | — | anything; works without a GPU, and keeps float/HDR values |

- **GPU detection.** At start-up the app runs the upscaler once on a 16 px image, off the UI
  thread. The inspector then shows the GPU it found, or why AI is off: not installed, no Vulkan
  GPU, or the GPU failed. The upscaler has no CPU mode, so without a GPU the AI methods are
  disabled and Lanczos3 remains.
- **Tiles.** The image is cut into 256 px tiles, each with 16 px of overlap on its shared sides.
  Each tile's result is cross-faded into its neighbors with weights that sum to exactly one, so
  there are no seams. The output is assembled band by band, so memory stays at one band plus
  the result. Only one AI job uses the GPU at a time, so tiles never compete for video memory.
- **2× and 3×.** The models are 4× only, so 2× and 3× run the model and then reduce with
  Lanczos3 in linear light.
- **Precision and denoise.** The upscaler works in 8-bit RGB. For each tile, the model's output
  is reduced back to the source size and compared with the source. The small part of that
  difference (8-bit rounding, plus the tonal precision of 16-bit sources) is always restored.
  The rest is what the model removed (noise, grain, compression artifacts), and the **Denoise**
  slider sets how much of it stays removed. Output keeps the source's bit depth, alpha (resized
  with Lanczos3), color profile and metadata.
- **Pipeline.** Upscaling runs after decoding and before encoding, as its own progress stage
  with per-tile progress, and cancelling stops the upscaler. Verify checks the file against the
  upscaled pixels. The compare view shows the result over the source at the same on-screen size,
  so zooming reveals the added detail.

### How the viewer works

- **Views.** Rust ([viewer.rs](src-tauri/src/viewer.rs)) decodes the image once. lcms2 converts
  it from the image's own profile (ICC, or one built from CICP) into the canvas's color space:
  Display P3 when the screen and webview support it, otherwise sRGB.
- **Tiles.** Each view becomes a pyramid of half-size levels, averaged in linear light and
  weighted by alpha. The webview asks for 256 px tiles of the level that matches the zoom. While
  sharp tiles load, the coarsest level stands in, so panning a 100 MP image costs about the same
  as a small one. Above 100% it samples nearest-neighbor, so you see the actual pixels.
- **Result side.** After a conversion with the current settings, it shows the saved file.
  Before that, it shows what the current settings produce:
  - **Lossy targets:** an in-memory encode decoded again, labelled with its size and PSNR.
  - **Lossless targets:** the prepared pixels. Lossless encoders reproduce them exactly, as the
    round-trip tests show, so this view skips the encoder.
- **Motion.** Zoom uses springs. Releasing a pan or the divider glides with momentum, and a
  spring pulls it back past an edge ([glide.ts](src/viewer/glide.ts)). With reduced motion, all
  of these become instant.

### How batches run

- **Scheduler.** One scheduler ([jobs.rs](src-tauri/src/jobs.rs)) serves every batch. It runs
  on a dedicated rayon pool with one worker per core, up to 8.
- **Admission.** Each batch's dispatcher admits items in queue order. An item starts only when
  a worker is free and its estimated peak memory fits the budget (half of physical RAM). The
  estimate is a measured multiple of the decoded size: about 8× for PNG/TIFF/JPEG, 10× for
  WebP, 14× for AVIF. An item bigger than the whole budget runs alone instead of stalling.
- **Checkpoints.** Items check in between stages (read, decode, upscale, encode, verify, write).
  That is where progress is reported, a paused batch waits, and a cancelled item stops. A stage
  that has started always finishes, and nothing is written after a cancel.
- **Output names.** A batch claims output names as it goes, so two sources called `photo.png` in
  different folders become `photo.png` and `photo (1).png`. With "Replace", only files that
  existed before the batch are replaced. The final step is a no-clobber hard link: a file that
  appears in the meantime is never overwritten.
- **Events.** Progress arrives as `batch://item` / `batch://finished` events. The UI applies
  them once per animation frame and smooths progress bars with springs.

## Building from source

Pictotoy is built with [Tauri 2](https://tauri.app) (Rust) and React + TypeScript, with Vite,
Tailwind, Radix UI and Motion.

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

libheif must be built **without x265**, which is GPL. vcpkg's libheif port enables x265 by
default through its `hevc` feature, which is why the command above lists features explicitly.

`src-tauri/build.rs` compiles the small C shims in `src-tauri/native` against the vcpkg
headers and copies the DLLs (libheif, libjxl, LibRaw and their dependencies, plus
`pdfium.dll`) next to the built executable. The vcpkg libraries link the dynamic Visual C++
runtime, so it also copies `msvcp140.dll`, `vcruntime140.dll` and `vcruntime140_1.dll` from
the newest Visual Studio redist folder (or from `VCREDIST_DIR`). It copies the upscaler into
`upscaler/` there. Everything is also staged in `src-tauri/natives/` for the installers.
Without `UPSCALER_DIR`, AI upscaling shows as not installed; Lanczos3 still works.

The native libraries are default cargo features: `libheif`, `libjxl` (JPEG XL writing) and
`libraw` (camera raws). With `--no-default-features` the app reads HEIC through the OS codecs
only and can't write AVIF or JPEG XL or read raws. Without PDFium, PDF reading is unavailable;
PDF writing doesn't need it.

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
npm run release-build    # Windows: NSIS (.exe) and MSI in src-tauri/target/release/bundle/
```

`release-build` runs `tauri build` (options after `--` are passed on) with your home, Cargo,
rustup and checkout folders remapped, so the binaries don't carry your user name in their
source paths. `npm run tauri build` works too, without the remapping.

With `VCPKG_ROOT`, `PDFIUM_DIR` and `UPSCALER_DIR` set as above, the release build:

- regenerates the third-party notices (`npm run licenses`, below);
- builds the frontend and the release binary;
- packs the binary, `natives/` (codec DLLs, Visual C++ runtime, PDFium, `upscaler/`),
  THIRD_PARTY_NOTICES.txt and LICENSE.txt into both installers.

On first use, the Tauri CLI downloads NSIS and WiX into its cache.

On a Mac, `npm run tauri build -- --target universal-apple-darwin` builds a universal app and
DMG. On Linux, `npm run tauri build` builds an AppImage and a .deb. Neither has been built
yet, and their native libraries aren't bundled yet.

`npm run licenses` (`scripts/licenses.mjs`) rebuilds the notices from what actually ships:

- the Rust crates linked into the app for the target platform (normal dependencies only);
- the npm packages bundled into the UI;
- the vcpkg libraries and PDFium, from their own copyright files;
- the upscaler, ncnn and the models;
- the YuNet face detection model;
- the Visual C++ runtime.

It writes `src-tauri/licenses/THIRD_PARTY_NOTICES.txt` and `src/generated/licenses.json` (the
About screen). It fails if any component is GPL-only. For libheif, libde265 and LibRaw it also
records the exact source archives and the vcpkg commit that built them (see
[Source code of LGPL and CDDL libraries](#source-code-of-lgpl-and-cddl-libraries)).

### Tests

`cargo test` (in `src-tauri`) checks:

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
  upscaler installed and a GPU present, both models run for real: the result reduced back
  matches the source above 30 dB, edges stay sharp, and 16-bit gradients keep more than 256
  levels.
- Looks: the color conversions alone are lossless at 16-bit (sRGB, ICC and linear float),
  every look keeps tones in order and stays within a sensible strength, strength 0 changes
  nothing, each look does what its name says on characteristic colors (maple red, blossom
  pink, snow, sky), skin is spared, gray stays gray, alpha and HDR values survive.
- Formats: profile-less targets store sRGB exactly, icons hold every size, GIF stays close,
  animations keep every frame and its timing, EXR round-trips linear light, PSD composites,
  SVG and PDF render at 300 dpi, page paths round-trip and Ultra HDR gain maps are detected.

Set `PICTOTOY_FIXTURES=/path/to/folder` (default `../fixtures`) to also convert real
HEIC/AVIF/JPEG files. For HEIC, the test checks that the OS decoder and libheif agree. Set
`PICTOTOY_RAW=/path/to/folder` to develop real camera raws and check their size, orientation
and camera metadata (CC0 samples from [raw.pixls.us](https://raw.pixls.us) work well).

To tune the looks by eye, render a contact sheet of every look for a photo:
`PICTOTOY_LOOK_SHEET=photo.jpg PICTOTOY_LOOK_OUT=sheet.png cargo test contact_sheet -- --ignored`.

To re-measure the memory factors, run the ignored probe and watch the process's peak working
set: `PICTOTOY_MEASURE=big.png PICTOTOY_MEASURE_FORMAT=avif cargo test measure_one_conversion -- --ignored`.

### Project layout

```
src/                     React UI
  index.css              design tokens (spacing, type, weights, sizes, colors, light/dark)
  motion.ts              the only spring presets (snappy / smooth / gentle) + reduced-motion hook
  Titlebar.tsx           custom titlebar (macOS overlay traffic lights; drawn caption buttons elsewhere)
  App.tsx                queue · canvas · inspector tabs (Convert, Look, Details), context menus
  LookStudio.tsx         Look tab: look picker, strength and the look editor
  controls.tsx           shared form controls (segmented choice, checkbox)
  inspector.ts           which inspector tab is open
  CommandPalette.tsx     Ctrl+K palette and the commands it offers
  AboutDialog.tsx        version, update check, third-party licenses
  generated/licenses.json  notices for the About screen (npm run licenses)
  presets.ts             built-in presets, custom presets in local storage
  looks.ts               look names, seasons, descriptions and hue names for the picker and editor
  store.ts               Zustand queue state; inspection, planning and conversion
  ipc.ts                 typed wrappers for the Rust commands
  viewer/                canvas viewer: tiles, pan/zoom/compare, glide physics
src-tauri/src/
  registry.rs            format capabilities (drives the UI)
  pipeline.rs            plan → prepare → encode → verify → no-clobber write
  jobs.rs                scheduler, batches, pause/cancel, progress events
  codecs/                decoders and encoders (generic, heif, os_heic, jpeg, png, webp, tiff,
                         jxl, raw, dng, psd, svg, pdf, icons, anim, simple)
  metadata/              EXIF/XMP parsing, orientation, GPS stripping, EXIF writer (raws)
  color.rs               lcms2: CICP→ICC, gray→RGB profiles, profile descriptions
  looks.rs               seasonal looks: grades in linear light and OKLab, previews
  resize.rs              Lanczos3 in linear light
  upscale.rs             Real-ESRGAN process, GPU probe, tiling and seamless blending, Lanczos3
                         upscale, fit to a long edge
  preview.rs             color-tagged thumbnails
  viewer.rs              tiled full-resolution views: color conversion, pyramid, result views
  clipboard.rs           paste: copied files or a copied picture
  update.rs              the optional update check
  commands.rs            Tauri commands
  tests.rs               cross-format round-trip tests
src-tauri/native/        C shims for libjxl and LibRaw
src-tauri/licenses/      THIRD_PARTY_NOTICES.txt and license texts not shipped by the sources
src-tauri/natives/       (generated) everything installed beside the executable
scripts/licenses.mjs     third-party notices generator
LICENSE                  MIT License for Pictotoy itself
```

## Third-party licenses

Pictotoy is built on open-source software. None of it is GPL, and every library that needs it
is linked dynamically or runs as a separate program.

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
  - Update check: ureq (MIT/Apache-2.0) over native-tls (MIT/Apache-2.0).
- **Native:** libheif (LGPL-3.0), libde265 (LGPL-3.0), aom (BSD-2-Clause), libjxl
  (BSD-3-Clause) with highway (Apache-2.0) and brotli (MIT), LibRaw (used under CDDL-1.0, from
  its CDDL-1.0 / LGPL-2.1 dual license) with jasper (JasPer 2.0), libjpeg-turbo (IJG/BSD-3)
  and zlib, Little CMS (MIT), PDFium (BSD-3/Apache-2.0, from
  [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)).
- **Upscaler (separate program):** Real-ESRGAN ncnn-vulkan (MIT) and the realesrgan-x4plus /
  realesrgan-x4plus-anime models (BSD-3-Clause), built on ncnn (BSD-3-Clause). On Windows its
  OpenMP runtime `vcomp140.dll` comes under the Microsoft Visual C++ redistributable terms.
  Only models that allow redistribution are shipped; no non-commercial models.
- **Runtime (Windows):** `msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll`, shipped
  app-local as Visual Studio "Distributable Code". The upscaler's release zip also contains a
  debug `vcomp140d.dll`; it is not redistributable and is never shipped.

The full list, with every license text, is in the app (About → Third-party software) and in
`THIRD_PARTY_NOTICES.txt`, installed with the app.

### Source code of LGPL and CDDL libraries

libheif and libde265 (LGPL-3.0) and LibRaw (CDDL-1.0) are shipped as separate DLLs, so you can
replace them with your own builds. Their licenses require that anyone who receives the binaries
can get their complete source code:

- Each [release](https://github.com/itsmekaeiron/pictotoy/releases) attaches the exact source
  archives and the vcpkg build patches used for its installers.
- THIRD_PARTY_NOTICES.txt and the About screen link to the same sources: the upstream release
  archive (for example `strukturag/libheif` tag `v1.23.7`) and the vcpkg port at the exact
  vcpkg commit used.

When publishing a release, attach the archives from `$VCPKG_ROOT/downloads`
(`strukturag-libheif-v*.tar.gz`, `strukturag-libde265-v*.tar.gz`, `LibRaw-LibRaw-*.tar.gz`,
`LibRaw-LibRaw-cmake-*.tar.gz`) and a zip of the three port folders from `$VCPKG_ROOT/ports`.

## Support

Pictotoy is free and always will be. If it saves you time, you can support its development at
[buymeacoffee.com/kaei](https://buymeacoffee.com/kaei). Thank you!

## License

Pictotoy is released under the [MIT License](LICENSE), Copyright (c) 2026 Kaei. Third-party
components keep their own licenses, listed above and in THIRD_PARTY_NOTICES.txt.

The MIT License covers the code. It doesn't cover the name "Pictotoy" or the Totoy logo, which
belong to Kaei. You're welcome to fork, modify and share Pictotoy, but please give your
version its own name and icon, so nobody mistakes it for the official app.
