# Performance

Press **Ctrl+Alt+P** in the app to show the performance overlay. Each row is timed from the
action to pixels on screen; see `src/perf.ts`.

| Row | From → to | Target |
| --- | --- | --- |
| Edit → preview | a look or retouch change → the new picture fully drawn | ≤ 16 ms (looks, adjustments, crop) |
| Release → settled | the last change of a drag → the final picture (full resolution) | ≤ 300 ms |
| Switch photo | selecting a photo → its first pixels | ≤ 50 ms (cached) |
| Look tiles ready | a photo's look tiles requested → shown | ≤ 500 ms |
| Frame gap / in batch | time between frames | no frame over 50 ms |

## Baseline (P0, 2026-12-18)

Release build of 0.2.0 plus the overlay, on the development PC (RTX 4070, 165 Hz screen,
1456×929 window). Photos: six 6000×4000 PNGs (24 MP), a 1920×1536 group photo with 7 faces.
Median / p95 / max in ms; n = samples.

| Measure | Result | Target | Meets |
| --- | --- | --- | --- |
| Pick a look (24 MP) | 88.7 / 101 / 101 (n 6) | ≤ 16 | no |
| Drag Strength (24 MP), while dragging | 85.8 / 101 / 1139 (n 27, incl. the picks) | ≤ 16 | no |
| Look: release → settled | 88.7 / 101 / 101 (n 10) | ≤ 300 | yes |
| Retouch on (7 faces) → preview | 409 (n 1) | not targeted | — |
| Retouch drag, while dragging | 1297 / 1499 / 1499 (n 5) | not targeted | — |
| Retouch: release → settled | 848 / 896 / 896 (n 5) | ≤ 300 | no |
| Switch photo, first visit (24 MP) | 166 / 179 / 179 (n 7) | — | — |
| Switch photo, cached | 18.5 / 23.5 / 23.5 (n 7) | ≤ 50 | yes |
| Look tiles ready (uncached 24 MP) | 228 / 254 / 254 (n 9) | ≤ 500 | yes |
| Frame gap, idle and editing | max 36.4, 0 over 50 | ≤ 50 | yes |
| Frame gap during an 8-photo batch | 6.2 p95, max 18.2, 0 over 50 | ≤ 50 | yes (500-photo run: P3) |

What this says:

- Looks are ~5× too slow for "instant": each change grades new tiles in Rust and sends them
  over IPC. That is what P3's LUT on WebGL2 replaces.
- Retouch is spatial and stays on the CPU, but it lags a drag by over a second and settles in
  ~850 ms for 7 faces: worth a look in P3 even outside the 16 ms target.
- Switching to a photo already seen and the look tiles already meet their targets. A first visit
  to a 24 MP photo is ~170 ms (decoding); prefetching neighbors (P3) hides it.

## P1: Frame tab (release build, same machine)

A 6000×4000 JPEG (24 MP) turned a quarter, straightened 16.1° and cropped 1:1, plus the group
photo with the faces anchor. The crop overlay moves on its own layer: the photo isn't redrawn
while dragging, and the crop is saved when the pointer lifts.

| Measure | Result | Target | Meets |
| --- | --- | --- | --- |
| Frame gap while dragging the crop (90-step drag, held) | 6.1 / 6.1 / 6.2 | no frame > 16 | yes |
| Frame gap over five drags incl. release and saving | max 6.2 (one 127 ms frame on the very first drag, see below) | no frame > 16 | once no |
| Frame gap leaving the tab and opening the comparison (framed result encoded) | max 24.2 | ≤ 50 | yes |
| Frame gap while straightening | not measured (overlay was closed) | ≤ 50 | — |
| Frame gap during the 2-photo framed batch | max 6.2 | ≤ 50 | yes |
| Switch to a framed photo, first visit (1920×1536) | 26 | — | — |

The one long frame came with the first drag on a photo following the default framing: that
release gives the photo its own framing, re-plans, and shows a notice. That path was only
exercised once, so it's an open item; P2 (history) changes the same code and will re-measure it.

## P2: history (release build)

| Measure | Result | Target | Meets |
| --- | --- | --- | --- |
| First crop drag on a photo following the default (gives it its own framing, files the entry, shows the notice) | max 12.2 ms, 0 frames over 16 | no frame > 16 | yes |
| Undo that selects another photo (switch recorded) | 20.6 / 23.7 / 23.7 (n 2) | ≤ 50 | yes |
| Undo bringing back a removed photo (switch) | 24.0 max (n 4 in total) | ≤ 50 | yes |

The 127 ms frame seen once in P1 on the first drag didn't recur on the same path.

## P3: live editing (release build)

Looks now preview on the GPU. The viewer draws the photo as before, and a WebGL2 layer runs
every screen pixel through the look's 65³ table, baked in Rust (`looks::bake_lut`, ~9 ms),
then applies strength, the gamut fit and the display curve (`src/viewer/gpuLook.ts`). Moving
the strength slider changes one uniform. Another look swaps the table, which is cached (eight
tables) and starts baking when the pointer reaches the look's card. The CPU path stays: it's
used for HDR, for the comparison, when WebGL2 is missing, and when the run-time check fails.

Accuracy: `lut::tests::the_gpu_preview_matches_the_cpu_within_delta_e_1` runs the shader's
math (tetrahedral interpolation of sRGB-encoded values) for every look, at 100% and 50%,
on sRGB and Display P3, color and gray, against `grade_tile`. It fails above ΔE2000 p99 1.0.
Worst case: 0.646 (Sumie, 100%, P3; max 1.46). A 33³ draft table reached 1.095, so there is
no draft. In the app, `checkGpu` renders Rust's probe colors on the real GPU once and has Rust
compare them; above 1.0 the preview goes back to the CPU. The overlay shows the result.

| Measure | Result | Target | Meets |
| --- | --- | --- | --- |
| Pick a look, table cached (24 MP) | 10.8 median (n 5) | ≤ 16 | yes |
| Pick a look, first table of the session | 80.1 (n 1; WebGL setup and the first table) | ≤ 16 | no, see below |
| Drag Strength (24 MP), while dragging | 1.8 / 2.3 / 2.5 (n 20) | ≤ 16 | yes (P0: 85.8) |
| Strength: release → settled | 2.3 | ≤ 300 | yes |
| Frame gap while picking and dragging | max 6.2 dragging, 30.3 with picks | ≤ 50 | yes |
| Adding 500 files (inspection) | max 36.4, 0 over 50 | ≤ 50 | yes (before: max 382, 223 over) |
| Converting 500 files, first 148 measured | 6.1 / 6.2 / 24.2, 0 over 50 | ≤ 50 | yes (before: p95 91, max 182, 308 over) |
| Starting the 500-file batch | max 30.2 | ≤ 50 | yes (before: 303) |

The 500-file fixes: inspection results are applied once per frame instead of once per file,
queue rows are memoized, and past 60 files the queue renders only the rows on screen. Motion's
Reorder keeps unrendered values in place, so drag and Alt+Arrow reordering still work.

Also in P3:
- Neighbors are prefetched: 250 ms after a photo shows, the next and previous photos are
  decoded in the background. Rust shares a decode that's already running (`Views::open`).
- Stale retouch previews are cancelled: each preview carries a ticket, and Rust gives up on an
  older one before it starts or between faces.

Not measured yet (the window was covered partway through the session, which throttles frames):
- the 500-file batch after file 148 (all 500 converted);
- the run-time GPU check on this machine;
- the first look pick with the WebGL program built up front and the hover prefetch;
- adjustment sliders, which bake a table per step;
- switching to a prefetched photo;
- retouch with cancellation.
