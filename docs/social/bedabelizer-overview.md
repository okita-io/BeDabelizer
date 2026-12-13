# BeDabelizer: posts for X

Checked against `README.md`, `docs/SPEC.md` and the v0.1.8 release notes, on main at `05c5a2d`.
Lengths are characters counted with Python `len`. X counts any link as 23 characters, so posts with the link count a little less on X than shown.

## Short post (255 characters; 219 on X)

BeDabelizer is an open-source batch image editor. Build a list of steps, see each one on a preview, then run it on a whole folder. Optional AI models cut out subjects and upscale images. Mac DMG: https://github.com/okita-io/BeDabelizer/releases/tag/v0.1.8

## Thread (6 posts, link in the last post only)

1/6 (152 characters)
I made BeDabelizer: an open-source batch image editor. You build a list of steps, check each one on a preview, then run the same list on a whole folder.

2/6 (148 characters)
Steps can pass results to each other. One step can pick a colour or mark an area, and later steps use it. The list shows where each input came from.

3/6 (103 characters)
You can work in layers, including one behind the picture. A before/after slider compares any two steps.

4/6 (139 characters)
Optional AI models, downloaded in Settings after you accept their licences: cut out a subject, remove a background, or enlarge an image 4x.

5/6 (146 characters)
It also opens video. Drag the slider and the raw frame shows right away. Let go and your steps run on that frame. A command line runs batches too.

6/6 (164 characters; 128 on X)
Mac DMG (Apple silicon): https://github.com/okita-io/BeDabelizer/releases/tag/v0.1.8 Windows: build from source. 15 calendar days from first commit to this release.

Suggested image for post 1: a screenshot of a stack with the preview. For post 3: the Compare slider.

## Reference: pitch

BeDabelizer is an open-source batch image editor in the spirit of the old DeBabelizer. You build a stack of operations, watch each step land on a preview, then run the same stack on every image in a folder. It also does AI cutouts and AI upscaling, and it can be driven from a command line or by an AI agent. It is independent and not affiliated with the original DeBabelizer.

## Reference: features (plain list)

- A list of steps you can reorder, switch off and undo. A run applies it to every image in a folder.
- Steps can hand a colour, a point or an area to later steps.
- A colour step sets the colour for the steps below it.
- Layers, including one behind the picture.
- Select an area by colour, grow it, fill it or delete it.
- Before/after slider between any two steps.
- Zoom, pan, colour picker, drag points and boxes on the preview.
- Batch runs with a dry run, cancel and a report. Originals are never changed.
- Command line (`bedabelizer run`) and saved stack files.
- Video: step through frames; the raw frame shows while you scrub, then your steps run on the frame you stop on (needs ffmpeg).
- AI cutouts and background removal: BiRefNet Lite, BiRefNet or BEN3.
- Background to alpha: turns a plain background into see-through, keeping glows.
- AI upscale and cleanup, 4x: Real-ESRGAN, SwinIR, Swin2SR. Real-CUGAN is not included.
- Settings: models download only after you accept the licence; files are checked by SHA-256; "Check for models" offers updates.
- Enable GPU (off by default): speeds up blurs, sharpens, drop shadow and glow.
- Agent control: an MCP server (16 tools) and a local socket for the open window; the socket is not on Windows yet.

## Reference: timespan (measured)

All dates are America/Los_Angeles.

| Item | Value | How measured |
| --- | --- | --- |
| Start | 2026-11-28 (01:04) | `git log --reverse`, first commit `3f5e07c` |
| End | 2026-12-12 (19:15) | latest commit on `origin/main`, `05c5a2d` |
| Calendar days | 15 counting both ends (14 days apart) | date difference |
| Commits | 78 | `git rev-list --count origin/main` |
| Pull requests | 19 (18 merged, 1 closed) | `gh pr list --state all --limit 200` |
| Releases | 8 | `gh release list`: v0.1.0 (11-30), 0.1.1 and 0.1.2 (12-01, 12-02), 0.1.3 and 0.1.4 (12-03), 0.1.5 (12-11), 0.1.6 (12-12), 0.1.8 (12-12); v0.1.7 has no release |
| Rust in `engine/` | 36,308 lines, 75 files | `git ls-files engine`, `*.rs`, `wc -l` |
| Dart in `app/` | 12,504 lines | `git ls-files app`, `*.dart`, `wc -l` |

Line counts include tests and blank lines. Release dates are the GitHub publish times converted from UTC. The v0.1.0 time is 2026-12-01 05:27 UTC, which is 11-30 in Los Angeles.

