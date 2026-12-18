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
