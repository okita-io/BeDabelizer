# Screenshots for the X posts

Captured 2026-12-12 from a separate copy of the BeDabelizer 0.1.8 app (the app in `BeDabelizer-0.1.8-macos-arm64.dmg`, a release build, so there is no DEBUG banner). The window was 1100 × 720 points, captured at 2200 × 1440 with `screencapture -o -l <window>` and scaled to 1600 px wide with `sips`. Dark theme. Stacks and images were loaded through the control socket (`bedabelizer app ...`) and the paste button. No source files were changed and nothing was written into the example-art folders.

Post numbers refer to the thread in `docs/social/bedabelizer-overview.md`.

| File | What it shows | Stack / image | Fits post |
| --- | --- | --- | --- |
| `01-stack-vignette-fireboar.png` | Stack list with 8 steps (Create layer, Set layer, Select ellipse, Invert selection, Color preset, Fill selected, Blur, Save) and the preview with the vignette applied. Line summaries show where inputs come from ("uses the mask from Select ellipse"). | `examples/vignette.bdstack` on `source-monsters/1-Base-Frames/fireboar.png` | 1 (stack + preview); also 2 (steps pass results to each other) |
| `02-compare-vignette-fireboar.png` | Compare on: Before = Original image, After = Output of line 8 (Save), with the reveal handle in the middle of the boar. | Same as 01 | 3 (before/after slider) |
| `03-layer-behind-goblin-mage.png` | A cut-out goblin with a purple disc painted on a layer created with Position `behind`; the disc shows through the transparent background, and the checkerboard shows where both are transparent. | `examples/lite-cutout.bdstack` plus four added lines (Create layer `backdrop` behind, Select ellipse, Color preset `#7b2fd0`, Fill selected) on `goblin-mage.png`. This stack was built in the window and not saved. | 3 (layers, including one behind the picture) |
| `04-ai-cutout-lite-goblin-mage.png` | Select subject (AI) with BiRefNet Lite, Soften selection, Mask to alpha: the goblin cut out on the checkerboard. | `examples/lite-cutout.bdstack` on `goblin-mage.png` | 4 (AI cutout) |
| `05-restoration-before-after.png` | Compare on at 100% zoom: Before = Original image (a soft, blocky 1024 px copy), After = Output of line 2 (Restore / upscale AI, Real-ESRGAN x4plus, Scale 4). Staircase edges on the staff and hand on the left become smooth lines on the right. Line summaries read "filter lanczos, percent 25" and "model realesrgan, scale 4, strength 1....". | `Resize (percent)` 25 % (lanczos) then `Restore / upscale (AI)` model `realesrgan`, Scale `4`, on `goblin-mage-soft.png`: `source-monsters/1-Base-Frames/goblin-mage.png` shrunk to 256 px and enlarged to 1024 px with `sips -z` (scratch copy). The resize line brings it back to 256 px so the 4x result is 1024 px, the same size as the original, which Compare needs. This shot uses the light theme. Preview appeared within about 20 s of the click on a CPU run (Core ML off). | 5 (before/after); also 3 (Compare slider) |
| `06-settings-components.png` | Settings, scrolled to Optional components: Check for models, ONNX Runtime 1.31.1, BiRefNet Lite and BEN3 installed with Remove, BiRefNet offered as "Download 973 MB", licence links. | No stack | 4 (models download only after you accept the licence) |
| `07-video-frame-scrub.png` | A video open with the frame slider at "Frame 21 of 39" and the vignette stack run on that frame; the batch button reads "Save frame". | `examples/vignette.bdstack` on `~/Downloads/Monster-Attack_00041_.mp4` | 5 (video) |

## Not captured

- **BEN3 cutout.** BEN3 is installed, but the Lite shot covers post 4, so BEN3 was not run.
- **firestorm_00001_.mp4** is not in `~/Downloads`; shot 07 uses `Monster-Attack_00041_.mp4` instead.

## Notes

- Shot 05 comes from a copy of the 0.1.8 app started with `BEDABELIZER_COMPONENTS` pointing at a scratch folder of links to the installed components and a `settings.json` with Core ML off. Real-ESRGAN x4plus was installed into the real components folder with `bedabelizer components install realesrgan_x4 --accept-license` (SHA-256 `5c586662929cbc686c1a5c38d9c060dbdb4ea5863a1f7672b8c0761e6b89c033`, 67,051,616 bytes, matches `engine/core/models.json`). Compare cannot overlay pictures of different sizes, so the before side is a soft 1024 px copy and the stack shrinks it first. The Before side is an enlarged copy, not a camera original. It shows the path of a scratch file, not a personal folder.
- The first cutout attempt stalled for over 8 minutes in "Compiling the model for Core ML". Shots 03 and 04 come from a copy started with `BEDABELIZER_COMPONENTS` pointing at a scratch folder that linked the installed components and had Core ML off, so the model ran on the CPU. The owner's settings were not changed.
- Shots 01 to 04 and 07 show "Agents can edit this window" under the stack, because control was on. Shot 06 comes from a copy started without control, so its socket path is not shown and its components folder is the real one.
- Shots 01 to 04 and 07 show the full path of the open file in the Image path field (`/Users/alexokita/...`). Crop the image or blur the path if that should not be public.
