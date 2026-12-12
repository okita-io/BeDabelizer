# BeDabelizer Specification

Status: draft 1. This document turns [README.md](../README.md) into testable requirements. The task list is in [TASKS.md](TASKS.md). Where this file and the README disagree, fix both in the same change.

Words: **must** is required for the first release. **should** is wanted but can slip. **may** is optional.

## 1. Glossary

| Term | Meaning |
| --- | --- |
| Line | One operation in the stack, with an id, parameters, an enabled flag and optional input bindings. |
| Stack | Ordered list of lines. The document. |
| Value | A typed result a line produces for later lines: `Color`, `Point`, `Rect`, `Number`, `String`, `Mask`, `ColorList`, `PointList`, `LineList`, `RectList`. |
| Slot | A named input or output of an operation. |
| Binding | The link from an input slot to the line that produces its value. |
| Alert | A reason a line cannot run. Has a stable code. |
| Backend | `native`, `magick` or `ffmpeg`. |
| Proxy | A downscaled copy of the source image used for interactive preview. |
| Run | One execution of the stack on one source image. |
| Batch | Runs over every readable image in a directory. |

## 2. Scope

In the first release: everything in the README catalog, the stack model, typed data flow, alerts, preview, batch, `.bdstack` files, the command-line runner, and the Flutter desktop app on macOS, Windows and Linux.

Out of scope for the first release: SVG, editing animated images (first frame only), runtime plugins, cloud features, accounts, telemetry.

## 3. Functional requirements

IDs are stable. Tasks and tests refer to them.

### 3.1 Stack editing (FR-STK)

| ID | Requirement |
| --- | --- |
| FR-STK-1 | Inserting an operation places it directly below the selected line and selects it. With no lines it becomes line 1. |
| FR-STK-2 | The remove button removes the selected line and selects the new last line. With an empty stack nothing is selected. |
| FR-STK-3 | The trash icon on a line removes that line and selects the line that followed it, or the new last line when it was last. |
| FR-STK-4 | Dragging a line moves it and keeps it selected. |
| FR-STK-5 | Each line has an enabled flag. Disabled lines are skipped in preview and batch and keep their position. |
| FR-STK-6 | Every edit is undoable and redoable, with unlimited depth bounded only by memory. Selecting a line is not an edit. |
| FR-STK-7 | A Note line stores text and has no effect on image or values. |
| FR-STK-8 | Line ids are unique and never reused within a stack, including after undo. |

### 3.2 Typed data flow (FR-FLOW)

| ID | Requirement |
| --- | --- |
| FR-FLOW-1 | An input slot with no explicit binding binds to the nearest enabled line above it that produces the slot's type. An optional `Mask` input is not bound to a mask that a terminal action (delete, fill, mask to alpha) has already used up, so an old selection does not quietly limit a later color tool. An explicit binding still reaches it. |
| FR-FLOW-2 | An explicit binding names a line id. It is valid only if that line is enabled, above the consumer, and produces the slot's type. |
| FR-FLOW-3 | Alert `E_NO_PRODUCER`: a required input has no valid producer. |
| FR-FLOW-4 | Alert `E_BINDING_BROKEN`: an explicit binding points to a line that is missing, disabled, below the consumer, or of the wrong type. |
| FR-FLOW-5 | Alert `E_MASK_STALE`: a `Mask` consumer is separated from its producer by an enabled line that changes image size or content position (resize, crop, rotate, move, flip, extend canvas, trim, shear, perspective, mirror, tile, round corners, scale from anchor, liquid rescale, deskew). An operation that changes the canvas only under a setting (drop shadow with Expand) counts only while that setting is on. |
| FR-FLOW-6 | Alert `E_PARAM_INVALID`: a parameter violates its range, enum or required-ness. |
| FR-FLOW-7 | Alert `E_BACKEND_MISSING`: the operation's backend is not installed. |
| FR-FLOW-8 | Alert `E_UNKNOWN_FN`: the operation id is not in the registry. |
| FR-FLOW-9 | Alert `E_FILE_MISSING`: a `Path` parameter points to a file that does not exist. |
| FR-FLOW-10 | Optional inputs without a producer raise no alert. The operation applies to the whole image. |
| FR-FLOW-11 | In preview, a line with an alert is skipped and the preview returns the alert list. In batch, the run does not start while any enabled line has an alert. |
| FR-FLOW-12 | Producing lines are evaluated once per source image. |
| FR-FLOW-13 | Alerts are recomputed after every stack edit, and the list is deterministic: sorted by line position, then by alert code. |

### 3.3 Operations (FR-OP)

| ID | Requirement |
| --- | --- |
| FR-OP-1 | Every operation is described by a spec: id, name, category, backend, parameters, input slots, output slots, and a list of variants if it is a variant family. |
| FR-OP-2 | The catalog panel and options dialog are generated from specs. No UI code names a specific operation. |
| FR-OP-3 | Unit and source variants are separate catalog entries with separate ids. |
| FR-OP-4 | Operations are pure with respect to the stack. They read the current image, parameters and bound values and write the image and output values. They have no side effects except `Save`. |
| FR-OP-5 | Operations whose backend is unavailable are hidden from the catalog and shown with an alert in existing stacks. |
| FR-OP-6 | Operations with an optional `Mask` input (all of Color and tone, all of Filters and effects) apply only where the mask is selected, scaled by mask value. |
| FR-OP-7 | Images are processed as 8-bit RGBA by default. 16-bit and floating-point sources are preserved where the operation and output format allow, and are otherwise converted with the conversion noted in the operation's doc. Operations that only rearrange pixels (flip, rotate, crop, move, extend, tile, mirror, resize, round corners) keep 16-bit depth. Color and filter operations work in 8-bit, so a 16-bit image is converted at that line and the file's batch report says which line did it. |
| FR-OP-8 | An out-of-bounds geometry parameter is clamped by default. The batch setting "fail the file" turns it into the error `E_OUT_OF_BOUNDS` for that file. |

### 3.4 Naming and output (FR-OUT)

| ID | Requirement |
| --- | --- |
| FR-OUT-1 | `Set name` and `Set format` update output state. `Save` reads the state current at its position. State from a later line never affects an earlier `Save`. |
| FR-OUT-2 | A `Set name` or `Set format` with no later `Save` shows an info marker and raises no alert. |
| FR-OUT-3 | Filename = `prefix + base + suffix + [separator + number] + "." + extension`. `base` is `Rename`, else the `String` input, else the original base name. |
| FR-OUT-4 | The number starts at `start`, adds `step` per processed file, and is zero-padded to `padding` digits. The counter belongs to the `Set name` line. |
| FR-OUT-5 | With no `Set name` above, `Save` uses the original base name. With no `Set format` above, `Save` uses the original format, or PNG if that format cannot be written. |
| FR-OUT-6 | `Save` with "if the file exists" = skip leaves the file and records `skipped_exists`. "overwrite" replaces it. "add a number" appends `-2`, `-3`, and so on, to the first free name. When several source files in one run map to the same path under "overwrite", the file last in discovery order keeps the path and the earlier files are reported `skipped_exists`. |
| FR-OUT-7 | Output is written to a temporary name in the output directory and renamed on success. A failed or cancelled write leaves no partial file. |
| FR-OUT-8 | Formats without alpha flatten transparency onto the Set format background color (default white). |
| FR-OUT-9 | Metadata is kept by default and stripped when the Save option says so or a Strip metadata line ran. EXIF orientation is applied on load, and the orientation tag is then reset in kept metadata. Formats without a metadata slot (BMP, TGA, GIF, ICO, QOI, PNM, EXR, HDR, TIFF in this release) drop it. |
| FR-OUT-10 | Multiple `Save` lines in one stack each produce one file per source image. |

### 3.5 Formats and backends (FR-FMT)

| ID | Requirement |
| --- | --- |
| FR-FMT-1 | Native read and write: PNG, JPEG, WebP, GIF (first frame), BMP, TIFF, TGA, ICO, QOI, PNM, AVIF, OpenEXR, Radiance HDR. |
| FR-FMT-2 | With ffmpeg: read HEIC, HEIF, JPEG XL, video stills and other ffmpeg-readable images, and write ffmpeg-writable formats, by bridging through an intermediate image. |
| FR-FMT-3 | With ImageMagick: read and write formats ImageMagick supports. |
| FR-FMT-4 | The engine detects `magick` and `ffmpeg` on `PATH` once at startup, records version strings, and exposes a capability report. A settings override sets explicit binary paths. |
| FR-FMT-5 | External tools are invoked with an argument vector, never through a shell. File paths are passed as arguments. |
| FR-FMT-6 | An external tool call has a timeout (default 120 s) and is killed on cancel. |
| FR-FMT-7 | Format detection uses file content first and extension second. |

### 3.6 Preview (FR-PRV)

| ID | Requirement |
| --- | --- |
| FR-PRV-1 | The preview for line N is the source with every enabled line up to and including N applied. |
| FR-PRV-2 | The engine caches the image and values after each line, keyed by the hash of the source file identity and the canonical form of lines 1..N (ids excluded, bindings resolved). |
| FR-PRV-3 | Editing line K invalidates cache entries for lines K and below only. |
| FR-PRV-4 | Interactive edits (slider drag, box drag) render on a proxy no larger than a configurable size (default 1600 px on the long edge). A final full-resolution render follows when the edit settles. A proxy is its own cache entry. A source already within the proxy size renders once for both qualities. Every parameter measured in source pixels is declared as such in its operation spec, and a proxy render scales it by the proxy factor, so a new operation with a pixel parameter must declare it. |
| FR-PRV-5 | Preview computation is cancellable. A newer request cancels an older one for the same stack. Any edit to the document also cancels the running render. Work stops at the next line boundary or render stage, and lines that already finished stay cached. A single operation call is not interrupted part way. A cancelled request returns `E_CANCELLED`. |
| FR-PRV-6 | The cache has a memory cap (default 512 MB) with least-recently-used eviction. |
| FR-PRV-7 | Preview exposes image size, step index and total, per-line timing, and the alert list. |

### 3.7 Batch (FR-BAT)

| ID | Requirement |
| --- | --- |
| FR-BAT-1 | The output directory must differ from the input directory and must not be inside it. The check compares resolved real paths, including symlinks. A run may instead name a list of images (dropped on the window). It processes exactly those, in the order given. With a list and no output folder, each result is saved in its original's folder, and a result that would replace its original is refused before anything is written. A folder run always needs an output folder. |
| FR-BAT-2 | Files are discovered by content sniffing. Unreadable files are recorded as `skipped_unreadable` with a reason. |
| FR-BAT-3 | Subfolders are off by default. When on, the source tree is mirrored in the output directory. |
| FR-BAT-4 | Files run in parallel on a worker pool of N threads. Default N is the number of physical cores. |
| FR-BAT-5 | A failing file records `failed` with an error code and message, and the run continues. |
| FR-BAT-6 | `Skip if` ending a file records `skipped_by_rule` with the rule name. |
| FR-BAT-7 | Cancel stops starting new files, lets in-flight writes finish or roll back per FR-OUT-7, and returns a report. Files that did not start are reported as `cancelled`. Progress and cancel are available from another call while the batch runs. |
| FR-BAT-8 | A dry run computes every output path, reports collisions and the effect of "if the file exists", and writes nothing. |
| FR-BAT-9 | The report lists, per source file: status, output paths, duration, and error if any. It can be exported as plain text and JSON. |
| FR-BAT-10 | Input files are never modified. |
| FR-BAT-11 | The suffix counter assigns numbers in discovery order (sorted by path, natural sort) so output is deterministic regardless of thread scheduling. |
| FR-BAT-12 | Progress events are emitted at least once per completed file. |

### 3.8 Stack files (FR-FILE)

| ID | Requirement |
| --- | --- |
| FR-FILE-1 | A stack saves as JSON with extension `.bdstack`, with `version` and `lines`. |
| FR-FILE-2 | Saving then loading yields an identical stack. Saving is deterministic: stable key order, two-space indent. |
| FR-FILE-3 | Unknown operation ids and unavailable backends load as lines with alerts and are written back unchanged. |
| FR-FILE-4 | Files with a higher `version` than the app supports are refused with a clear message. Older versions are migrated on load. |
| FR-FILE-5 | Unknown fields on known lines are preserved on round trip. |
| FR-FILE-6 | Loading never executes anything and never reads image files. |

### 3.9 Command line (FR-CLI)

| ID | Requirement |
| --- | --- |
| FR-CLI-1 | `bedabelizer run --stack S --in DIR --out DIR` runs a batch. Flags: `--recursive`, `--jobs N`, `--dry-run`, `--report FILE`, `--on-oob clamp\|fail`, `--format-report text\|json`. |
| FR-CLI-2 | `bedabelizer preview --stack S --image F --line N --out FILE` renders one preview. |
| FR-CLI-3 | `bedabelizer check --stack S` prints alerts and exits non-zero if any exist. |
| FR-CLI-4 | `bedabelizer ops [--json]` lists operations and availability. `bedabelizer doctor` prints the backend capability report. |
| FR-CLI-5 | Exit codes: 0 all processed or skipped, 1 some files failed, 2 stack has alerts, 3 usage error, 4 setup error. |

### 3.10 User interface (FR-UI)

| ID | Requirement |
| --- | --- |
| FR-UI-1 | Window layout: stack on the left, preview on the right, batch bar at the bottom. |
| FR-UI-2 | Each line shows: enable checkbox, position, label, output type chip (down arrow and type) if it produces a value, alert icon if it has alerts, `⚙` options button, trash icon. Operation-specific summary text (for example the format) may follow the label. |
| FR-UI-3 | The `[+]` panel has search, category navigation, variant grouping, a details pane with needs, gives and backend, and an Add button. Double-click adds. |
| FR-UI-4 | The options dialog is generated from the parameter list with the editor for each type (see README). Changes apply live to the preview, and Cancel restores the previous values. |
| FR-UI-5 | `Rect` and `Point` editors work on the preview canvas: drag, resize handles, click, with numeric fields kept in sync. Coordinates respect the line's unit. |
| FR-UI-6 | `Color` editor has swatches, hex field, alpha, and an eyedropper that samples the preview. |
| FR-UI-7 | The alert icon shows the alert text in a tooltip and opens the options dialog on click. |
| FR-UI-8 | Drag reorder shows a drop indicator and cancels with Esc. |
| FR-UI-9 | Keyboard: up and down move selection, Delete removes, Cmd/Ctrl+Z and Cmd/Ctrl+Shift+Z undo and redo, Cmd/Ctrl+N opens the catalog, Space toggles enabled. |
| FR-UI-10 | Every interactive control has a semantic label, focus order, and contrast that meets WCAG AA. |
| FR-UI-11 | Dark and light themes follow the OS. |
| FR-UI-12 | Settings: auto-orient on load, proxy size, cache size, parallel jobs, out-of-bounds policy, backend paths. |
| FR-UI-13 | Dropping an image or folder onto the window sets the preview image or batch input. |

### 3.11 Agent interface (FR-AGT)

| ID | Requirement |
| --- | --- |
| FR-AGT-1 | The app does not accept outside commands until the user switches on "Allow agents to control this app". Switching it off closes the socket. |
| FR-AGT-2 | The control channel is a Unix domain socket in a folder with mode 0700, with the socket at mode 0600. It carries no network traffic. A folder that is open to other users is locked down before use. |
| FR-AGT-3 | An outside client sends one JSON request per line and gets one JSON reply per line, in the same request language the window uses. A request line over 8 MiB is refused. |
| FR-AGT-4 | A change made from outside shows in the window without user action. Every document edit raises a revision number, and the window waits on it. Reads do not change it. |
| FR-AGT-5 | `bedabelizer app` finds the newest live app, removes sockets that nobody listens on, and exits with 4 and instructions when none is running. |
| FR-AGT-6 | The MCP server speaks JSON-RPC 2.0 over standard input and output, negotiates protocol versions 2025-06-18, 2025-03-26 and 2024-11-05, and writes nothing but protocol messages to standard output. |
| FR-AGT-7 | Every path a tool receives is resolved (`..` removed, symlinks followed) and must lie inside an allowed folder. The default is the folder the server starts in. |
| FR-AGT-8 | A tool failure returns `isError: true` with the engine's error code and message. A protocol failure returns a JSON-RPC error. |
| FR-AGT-9 | A client cancel stops a running `run` or `preview`. A `run` with a progress token reports files done and total. |
| FR-AGT-10 | Replacing the stack (new, load) is one undoable edit. |
| FR-AGT-11 | A run may take one image file as its input. It never writes over the image it reads. |

## 4. Non-functional requirements

Targets below are first-release goals. Task T-PERF-1 measures the baseline, and targets that prove unrealistic are changed by editing this table with evidence.

| ID | Requirement |
| --- | --- |
| NFR-1 | Cold start to interactive UI: 1.5 s or less on a 2020-era laptop. |
| NFR-2 | Preview of any single native operation on a 12 MP image: 300 ms or less at full size, 60 ms or less on a proxy. |
| NFR-3 | Stack of 6 native operations in batch: throughput within 20 percent of the sum of single-op timings divided by core count. |
| NFR-4 | Batch memory use stays under (jobs × 4 × decoded image size) plus 200 MB. |
| NFR-5 | Installed size: engine plus CLI under 25 MB per platform; Flutter app bundle size reported and tracked per release. |
| NFR-6 | No network access. The binary makes no outbound connections. |
| NFR-7 | The engine contains no `unsafe` outside reviewed FFI and SIMD sections, each commented with its invariant. |
| NFR-8 | Platforms: macOS 12 and later (arm64, x86_64), Windows 10 and later (x86_64, arm64), Linux (x86_64, arm64; glibc 2.31 and later). |
| NFR-9 | Behavior is identical across platforms. Golden images match within the tolerance in section 8. |
| NFR-10 | Malformed or hostile images (truncated, huge dimensions, decompression bombs) fail that file without crashing or unbounded memory use. Decoded pixel count is capped by a setting (default 500 MP). |
| NFR-11 | Paths with spaces, Unicode, and long Windows paths work. |

## 5. Data model

### 5.1 Operation spec

```
OpSpec {
  id: string                // "crop_pct"
  name: string              // "Crop (percent)"
  family: string?           // "crop" groups variants in the panel
  category: Category        // Geometry | Values | Selection | ColorTone | Filters | Features | Compositing | Metadata | Flow | Output
  backend: native | magick | ffmpeg | opencv
  params: [Param]
  inputs: [Slot]            // { name, type, required }
  outputs: [Slot]           // { name, type }
  changes_geometry: bool    // used by E_MASK_STALE
  summary: fn(params) -> string?   // text shown on the line
}
Param {
  key, label, type,         // Int|Float|Percent|Angle|Bool|String|Enum|Color|Point|Rect|Size|Range|Path|Curve|ColorList|Font
  default, min?, max?, step?, choices?, required, unit?, help
}
```

### 5.2 Stack line

```
Line { id, fn, params: map, inputs: map<slot, line id>, enabled: bool, note: string? }
```

### 5.3 Evaluation context

```
Ctx {
  image: Image                   // current pixels, RGBA, with color profile and metadata
  values: map<line id, map<slot, Value>>
  output_state { name_cfg, format_cfg, counters }
  source { path, size, format }
  settings { oob_policy, ... }
}
```

### 5.4 Binding resolution (normative)

For line L with input slot S of type T:

1. If `L.inputs[S]` is present, let P be that line. Valid iff P exists, `P.enabled`, `pos(P) < pos(L)`, and P outputs type T. Otherwise raise `E_BINDING_BROKEN`.
2. If absent, let P be the nearest enabled line above L that outputs type T. If none: required slot raises `E_NO_PRODUCER`, optional slot is unbound.
3. If T is `Mask`, and any enabled line with `changes_geometry` lies strictly between P and L, raise `E_MASK_STALE`.

### 5.5 Cache key

`key(N) = H(source_identity, canon(line_1) ... canon(line_N), engine_version)` where `canon` is the line's fn, params (stable key order), enabled flag and resolved bindings (producer positions, not ids). Line ids and notes do not enter the key. `source_identity` is path, size and modification time, plus a content hash for sources under 64 MB.

### 5.6 Result codes

Per-file statuses: `written`, `skipped_exists`, `skipped_unreadable`, `skipped_by_rule`, `failed`, `cancelled`.
Errors: `E_DECODE`, `E_ENCODE`, `E_OUT_OF_BOUNDS`, `E_BACKEND_FAILED`, `E_BACKEND_TIMEOUT`, `E_IO`, `E_TOO_LARGE`, `E_CANCELLED`.

## 6. Operation behavior reference

These rules fix behavior that is easy to get wrong. Each has a matching test in TASKS.md.

| Area | Rule |
| --- | --- |
| Resize (pixels, fit within box) | Preserves aspect ratio. Result is at most the box in both dimensions. Never upscales unless "allow upscale" is on. |
| Resize (fill box) | Scales to cover the box, then center-crops overflow. |
| Resize (percent) | Rounds each dimension to the nearest pixel, minimum 1. |
| Scale from anchor | Canvas size is unchanged. The anchor point stays fixed. Uncovered areas are transparent. |
| Crop (aspect ratio) | Largest rectangle of the given ratio, positioned by the anchor. |
| Crop (percent) | Box coordinates are 0 to 100 on each axis, resolved to pixels per image, with rounding that never produces a zero-size crop. |
| Rotate (any angle, expand) | Canvas grows to the bounding box of the rotated image. New area is transparent. |
| Rotate (90) | Lossless, no resampling. |
| Move | Content shifts, canvas fixed. Uncovered area is transparent. Content leaving the canvas is lost. |
| Color from box average | Mean in linear light, converted back to sRGB. Alpha is the mean alpha. Box is clamped to the image. |
| Select color range | Distance in the selected space (RGB, HSV, Lab). `tolerance` 0 selects exact matches only. Mask value is 255 within tolerance, falling to 0 over an optional softness band. "Connected region" requires 4-connected contiguity from pixels within tolerance of the color nearest to the sampling point if there is one, else the whole image. |
| Grow / Shrink | Euclidean distance, in pixels. Grow by 0 and shrink by 0 are identity. Shrink then grow by the same amount does not enlarge the original selection. |
| Soften / Sharpen | Soften is a Gaussian blur of the mask. Sharpen maps values below the threshold to 0 and at or above to 255. Sharpen of a soften at threshold 128 returns a mask whose edge is within 1 px of the original. |
| Delete selected | Alpha becomes `alpha × (1 − mask/255)`. |
| Fill selected | Result = lerp(original, fill, mask/255). |
| Flatten alpha | Composites onto the given color in sRGB. |
| Background to alpha | Colour unmixing against a known background B: alpha is the smallest a with F = (P - (1-a)B)/a inside [0,1] in every channel, softened by the softness setting. Existing alpha is multiplied. Protect subject forces alpha 1 where the subject mask is at least 0.9. |
| Set name number | Padding pads with zeros on the left. Numbers wider than the padding are not truncated. |
| Skip if | Evaluated at its position, ends the run for that file. Lines after it do not run. |
| Reduce colors | Output has at most N distinct colors. Dither off yields no dithering noise. |
| Grayscale (luminance) | Rec. 709 luma in linear light. |
| Video | Opening a video (with ffmpeg installed) shows one frame. A slider and ← / → choose the frame. Save writes that frame after the stack. |
| Layers | The source image is the `background` layer. `Open file` stores an image under a name and leaves the canvas unchanged. `Create layer` adds a transparent layer the size of the canvas, above the background by default or behind it when Position is `behind`. `Set layer` chooses which layer later operations edit; `background` selects the base image. `Place` paints a named opened file onto the current layer, centered on the canvas by default. The preview and `Save` show the layers flattened: layers behind the background in the order they were made, then the background, then the layers above it. A geometry change on the background refits the other layers from the top-left. Compositing layers produces an 8-bit image. |

## 7. Stack file schema

```json
{
  "version": 1,
  "lines": [
    { "id": "a1", "fn": "color_box_avg_rect", "enabled": true,
      "params": { "rect": [10, 10, 50, 50] } },
    { "id": "b2", "fn": "select_color_range",
      "params": { "tolerance": 12, "space": "hsv", "contiguous": false },
      "inputs": { "color": "a1" } }
  ]
}
```

JSON Schema lives at `engine/core/schema/bdstack-v1.schema.json` and is validated in CI against all fixture files.

## 8. Test strategy

### 8.1 Layers

| Layer | Tooling | What it covers |
| --- | --- | --- |
| Unit | `cargo test` | Param validation, binding resolution, alerts, filename assembly, cache keys, path checks |
| Property | `proptest` | Stack edits (undo and redo returns to the same stack), serialization round trip, binding invariants, filename uniqueness, geometry invariants (output size equals formula) |
| Golden image | fixture images and expected outputs, compared by a tolerance metric | Every operation and variant |
| Backend integration | tests that run only when `magick` or `ffmpeg` is present, plus a CI job where both are installed and one where neither is | Optional backends, format bridge, capability report |
| Batch integration | temp directories | Collisions, cancel, dry run, subfolders, counters, atomic writes, hostile files |
| CLI | process-level tests | Flags, exit codes, report formats |
| Bridge | Rust and Dart together | Every bridge call, error mapping, cancellation, memory release |
| Widget | `flutter test` | Stack list, alert icon, catalog, each param editor, options dialog |
| UI integration | `integration_test` on all three desktop OSes | End-to-end flows listed in section 8.4 |
| Performance | `criterion` benchmarks, tracked in CI | NFR-2, NFR-3 |
| Fuzz | `cargo fuzz` | Stack JSON parser, filename assembler, decoder wrappers |

### 8.2 Golden image rules

- Fixtures live in `engine/tests/fixtures/images/`. The set includes: 1×1, 2×2, odd sizes, 16 MP, alpha gradient, hard-alpha, grayscale, 16-bit PNG, CMYK JPEG, EXIF-rotated (all 8 orientations), ICC-tagged, and a color-chart image.
- A golden test applies one operation with fixed parameters and compares to the stored result.
- Comparison: exact match for lossless integer operations (flip, rotate 90, crop, move, invert, channel swap). For resampling, blur and color math, per-channel max difference of 2 and mean difference under 0.5 on 8-bit values. Tolerances are set per operation in the test and justified in a comment.
- Goldens are regenerated only by an explicit `UPDATE_GOLDEN=1` run, and the diff of the images is reviewed in the PR.
- The same goldens must pass on macOS, Windows and Linux.

### 8.3 Operation test template

Every operation must have, at minimum:

1. A spec test: id is unique, parameters have valid defaults, all variants listed, categories correct.
2. A golden test on at least two fixtures with default parameters, and one with non-default parameters.
3. Edge fixtures: 1×1 and alpha images do not panic and produce a defined result.
4. If it has a `Mask` input: a test with no mask and a test with a half-selected mask.
5. If it has units: a test showing two image sizes give size-appropriate results (percent variants) or identical pixel results (pixel variants).
6. A out-of-bounds test where relevant: clamp by default, `E_OUT_OF_BOUNDS` when the setting says so.
7. A determinism test: two runs give identical bytes.

### 8.4 End-to-end flows (UI integration)

| ID | Flow |
| --- | --- |
| E2E-1 | Open the app, drop an image, add Resize (percent), see the preview change, select line 1 and see the original. |
| E2E-2 | Build "Color from box average → Select color range → Delete selected". Preview shows transparency. Drag the line order so Delete selected comes first and see the alert. |
| E2E-3 | Add Crop (pixels), open options, drag a box, see numeric fields update, click Cancel and see the old crop. |
| E2E-4 | Build a stack with Set name, Set format and Save. Choose a folder with 5 images, run the batch, verify 5 output files with the right names. |
| E2E-5 | Run the batch twice with "if the file exists" = skip, see skipped results the second time. |
| E2E-6 | Save the stack, close the app, reopen, load the stack, run the preview. |
| E2E-7 | Undo and redo through a sequence of 10 edits. |
| E2E-8 | With ffmpeg absent, a stack with an ffmpeg line loads with an alert, and the rest of the stack previews. |
| E2E-9 | Start a large batch and cancel. No partial files remain. |
| E2E-10 | Keyboard-only: add, reorder (via menu actions), toggle, remove, undo. |

### 8.5 Definition of done

A task is done when: acceptance criteria hold, listed tests exist and pass in CI on all three platforms, `cargo clippy -D warnings` and `flutter analyze` are clean, public items are documented, and the README or SPEC is updated if behavior changed.

## 9. Risks and open questions

| ID | Item | Plan |
| --- | --- | --- |
| R-1 | Flutter bundle size and startup may miss NFR-1 and NFR-5. | Measure in T-PERF-1. The engine boundary keeps a switch to a lighter UI possible. |
| R-2 | The native WebP lossy and AVIF encoders may need C libraries. | Evaluate pure-Rust versus vendored C. Record binary size and build time. |
| R-3 | Pixel-identical output across platforms for SIMD paths. | Test tolerance in 8.2, and a scalar fallback for comparison. |
| R-4 | ImageMagick and ffmpeg builds differ in the formats they support. | Probe the formats at startup and list only what the installed build supports. |
| R-5 | HEIC through ffmpeg may be unavailable in some builds. | Capability report shows it, and HEIC input is skipped with a clear reason if absent. |
| R-6 | Mask staleness rule may be too strict for operations that keep geometry (for example flipping both mask and image). | Revisit after first user trials. A later version may transform masks along with the image. |
| R-7 | Large-image memory with parallel batches. | NFR-4 test with a 100 MP fixture, and a setting to lower jobs. |
