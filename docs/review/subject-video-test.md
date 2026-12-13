# Select subject (AI) / Remove background (AI) on video frames

Test date 2026-12-11, main at 87baefa. Read-only test: no source, tests or docs changed, nothing committed. Scratch (`/tmp/sv`) was deleted afterwards.

**Verdict: works.** A video frame is a normal picture once ffmpeg has written it, and both AI operations isolate the subject cleanly on all six frames tried. One real problem: with the owner's current settings (Core ML on) the first run in a headless process did not finish in 5 minutes (see Bug 1).

## What is installed

`bedabelizer components` (owner's folder `~/Library/Application Support/BeDabelizer/components`):

| Component | State |
|---|---|
| ONNX Runtime 1.31.1 | installed |
| BiRefNet Lite | installed |
| BiRefNet (full, 972 MB) | **not installed** |
| ffmpeg 7.1.1 | installed |

`settings.json` has `coreml: true, gpu: true`. Nothing was downloaded or installed.

## Method

- Binary: existing `engine/target/debug/bedabelizer` (built 01:54, before the CLI pipe fix `fa826bc`; the subject and video code is unchanged since). No release CLI binary exists, so timings below are from a debug build, but the model runs inside ONNX Runtime (optimised native code), so the time is dominated by the model.
- `bedabelizer run` only reads image files, so it cannot open a video. The frame was written with the installed ffmpeg and the exact arguments of `core/src/video.rs::frame_png` (`-accurate_seek -ss <frame/fps> -i … -frames:v 1 -f image2pipe -vcodec png`), then run through the CLI. The app's own `video_frame` bridge call was not used, because it needs the owner's app or a bridge host. Frame decoding and timestamps are therefore an exact copy, not the real call.
- A private components folder (`BEDABELIZER_COMPONENTS=/tmp/sv/comp`, symlinks to the owner's files, own `settings.json` with `coreml:false`) was used for the CPU runs. The owner's settings were not touched. The owner's app was not used.
- Stack A: `select_subject(model=auto)` → `mask_to_alpha` → `save`. Stack B: `remove_background(model=auto)` → `save`. One process per frame (time includes loading the model). One model at a time.
- Videos (all 1024x1024, h264 yuv420p bt709, 24 fps, 39 frames): `PuzzleExample/.../3-Death-Anims/goblin-archer-death.mp4`, `.../cerberus-death.mp4`, `~/Downloads/Monster-Attack_00040_.mp4`.
- Mask coverage is the mean alpha of the result (so soft edges count fractionally), measured with ffmpeg `alphaextract,signalstats`.
- Images: left = frame, middle = Stack A, right = Stack B, shown over magenta so transparency is visible.

## Results

| Frame | Time A / B | Coverage A / B | A vs B | Verdict |
|---|---|---|---|---|
| goblin-archer-death f5 (standing, bow, quiver) | 8 s / 8 s (first run 12.5 s, 3.7 GB peak RSS) | 10.1 % / 10.1 % | byte-identical | **pass** |
| goblin-archer-death f25 (lying down, bow on floor) | 9 s / 9 s | 10.9 % / 10.9 % | identical | **pass** |
| cerberus-death f5 (three heads) | 8 s / 8 s | 14.1 % / 14.1 % | identical | **pass** |
| cerberus-death f30 (lying, blood on floor) | 8 s / 9 s | 11.3 % / 11.3 % | identical | **pass** (note) |
| Monster-Attack_00040 f10 (cauldron snail) | 8 s / 9 s | 13.9 % / 13.9 % | identical | **pass** |
| Monster-Attack_00040 f11 (next frame) | 9 s / 9 s | 13.9 % / 13.9 % | identical | **pass** |

Images: `subject-video/goblin_f05.jpg`, `goblin_f25.jpg`, `cerb_f05.jpg`, `cerb_f30.jpg`, `atk40_f10.jpg`, `atk40_f11.jpg`.

### Evidence per frame

- **goblin f5**: whole goblin kept, including the bow string, arrow fletching, quiver, toes and ear tip. No grey background left; the frame's slightly noisy off-white background (h264 compression noise) is fully removed.
- **goblin f25**: lying pose, bow separated from the body is kept as part of the subject, hands and feet intact, no limb lost.
- **cerberus f5**: all three heads, fur edges and claws kept; no halo from the near-white background.
- **cerberus f30**: body and fur kept. The blood splatter on the floor (left of the head) is removed, and so is the faint light square behind the dog (a compression artefact in the video). Whether the blood should count as subject is a matter of taste; the model treats it as background.
- **snail f10**: the shell, cauldron contents, bubbles above it and slime drips are kept. Fine drips and bubbles are not cut off.
- **Consistency**: f10 and f11 of the same video give the same coverage (13.9 %) and a visually identical cut. The goblin frames 5 and 25 differ in pose but both pass. Coverage between standing and lying poses changes by under 1 point for the goblin, which matches the subject's size.
- **Stack A and Stack B are byte-identical** on every frame (`cmp`), so Remove background is the same model and mask as Select subject followed by Mask to alpha.
- **Alpha and colour**: output PNG is RGBA, 1024x1024, same size as the frame. Colours inside the subject match the frame (no tint, bt709 handled by ffmpeg), orientation correct (no flip or rotation). No bug found in alpha, orientation or colour handling.
- **Delete selected** note: `select_subject` followed by `Delete selected` removes the subject and keeps the background (alpha 89 % kept in the first try). That is the expected meaning of "delete selected", but anyone who wants to isolate the subject needs Mask to alpha or Remove background.

### Lite and Full

- `model=lite`: 8 s, result byte-identical to `auto` on goblin f5. On this computer, `auto` resolves to Lite because the full model is not installed.
- `model=full`: not testable. The run fails cleanly with "the BiRefNet model is not downloaded (Settings, Components)" and writes nothing. Not a bug.

### Not tested

- Hard negative (fire): `~/Downloads/firestorm_00001_.mp4` does not exist on this computer. No other fire or abstract clip was tested.
- The app's own `video_frame` path and the UI preview/Save frame.
- BiRefNet full, and a video that is not square, rotated (phone video) or 10-bit.
- Core ML (see Bug 1).

## Bugs and risks

1. **Core ML on (owner's current setting) hangs or takes more than 5 minutes on first use from the CLI.** With `coreml: true`, `select_subject` on goblin f5 ran for 317 s before it was stopped, with only 1.4 s CPU used (so it was waiting, not computing), and wrote nothing. With `coreml: false` the same frame takes 12.5 s cold and 8–9 s per frame. `ml.rs` comments that Core ML "compiles the model on first use" and README says Core ML was not tested. The app may behave differently from the CLI (and the compile may be cached after the first success), but the owner should expect the first Select subject in the app to stall, and a run in the app could look frozen. Suggestion: show progress or a note when Core ML is on, or default it off. Not confirmed in the app window.
2. **Memory**: 3.7 GB peak RSS (9.0 GB peak footprint) for BiRefNet Lite on one 1024x1024 frame. README says 4.3 GB. Fine, but close to the limit on a tight machine.
3. Every CLI process pays the model load (about 1.5–4 s); a batch in one process reuses the model.
4. The CLI cannot take a video as input (`run` reads images only), so frames from video through `run` need the app, the bridge `video_frame` call, or a pre-extracted PNG.
