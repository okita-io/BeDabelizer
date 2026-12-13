# BeDabelizer

BeDabelizer is a small, fast, open-source, cross-platform batch image editor. You build a stack of operations, watch each step land on a preview, then point the app at a folder and run that same stack on every image in it.

It is a new app in the spirit of [DeBabelizer](https://en.wikipedia.org/wiki/DeBabelizer), the classic batch image processor. BeDabelizer is an independent project. It is not affiliated with or endorsed by Equilibrium, and it contains no DeBabelizer code.

Licensed under the [MIT License](LICENSE).

![The BeDabelizer window. On the left, a stack of nine operations finds a kobold archer's background color from a point, selects that color, smooths and grows the selection, deletes it, fits the picture in 1024 pixels, sets a 1024 by 1024 canvas and saves. On the right, the preview shows the cut-out archer for image 1 of 108 in the folder. The input and output folders sit along the bottom.](docs/images/bedabelizer-window.png)

## A look at it

![Compare slider on a fire boar. The left half is the original on white, the right half has a soft black vignette. The stack on the left builds the vignette in eight steps.](docs/social/screenshots/02-compare-vignette-fireboar.png)

The Compare slider shows any two points in the stack side by side. Here the original is on the left and the result of the last step on the right.

![A goblin mage cut out from its background and shown on a checkerboard. The stack has three steps: Select subject (AI), Soften selection, Mask to alpha.](docs/social/screenshots/04-ai-cutout-lite-goblin-mage.png)

Select subject (AI) finds the figure and the next two steps turn the rest transparent.

![Compare slider on a small goblin picture. The left half is the original, blurry and blocky. The right half is the same picture upscaled four times by Real-ESRGAN, with clean edges.](docs/social/screenshots/05-restoration-before-after.png)

Restore / upscale (AI) enlarges a small picture. Left is the original, right is the result.

![A video frame in the preview with a vignette applied, and a slider below reading Frame 21 of 39.](docs/social/screenshots/07-video-frame-scrub.png)

Open a video and drag the slider to pick a frame. The same stack works on it.

## What you do with it

1. Open an image, or drag one onto the window. Drag a folder, or choose **Input folder**, to browse its images with the ← and → keys.
2. Build a stack, one operation per line. A typical stack is resize, crop, set name, set format, save. The one in the picture above cuts out a background: it takes a color from a point, selects that color, cleans up the selection, deletes it, then sizes and saves the result.
3. Click a line. The preview shows the image after every enabled line down to and including that one. Points, boxes and selections the line uses are drawn on the picture, and you can drag them.
4. Choose an output folder and press **Run**. BeDabelizer runs the stack on every image in the input folder. To run only some images, drop them on the window instead.

The stack is the document. Grow it, shorten it, reorder it, save it as a `.bdstack` file and reuse it on the next folder.

## Example: a soft vignette

`examples/vignette.bdstack` darkens the edges of a picture of any size. Open it with **Open stack**, or run it from the command line:

```
bedabelizer run --stack examples/vignette.bdstack --in frames/ --out vignettes/
```

![Before and after: a fire picture on the left, the same picture with soft black edges on the right.](docs/images/vignette-before-after.png)

What each line does:

| Line | Operation | Why |
| --- | --- | --- |
| 1-2 | Create layer `vignette`, Set layer `vignette` | A new layer on top of the picture, which the next lines edit. |
| 3 | Select ellipse (pixels), center 256,256, radius 192 | The part to keep clear. |
| 4 | Invert selection | Now everything outside the ellipse is selected. |
| 5-6 | Color preset `#000000ff`, Fill selected (color) | The layer is black outside the ellipse and transparent inside. |
| 7 | Blur (Gaussian, percent) 6.25 | The blur softens the edge of the black, so the vignette fades out. |
| 8 | Save | Writes the picture with the layer flattened on top. |

Every size in the stack is a percent: the ellipse is centered at 50%, 50% with radii of 37.5% of the width and height, and the blur radius is 6.25% of the shorter side. So the same stack fits a picture of any size, and on a wide picture the clear area becomes an oval. For a wider or narrower fade, change the blur percent. For a smaller or larger clear area, change the two radii.

## Example: cutting out a subject with BEN3

`examples/ben3-cutout.bdstack` cuts the subject out of a picture. It needs only ONNX Runtime and the BEN3 model (Settings, Components). `examples/lite-cutout.bdstack` is the same stack with BiRefNet Lite, to compare.

```sh
bedabelizer check --stack examples/ben3-cutout.bdstack
bedabelizer run --stack examples/ben3-cutout.bdstack --in frames/ --out cutouts/
```

| Line | What it does |
| --- | --- |
| 1 Select subject (AI), Model `ben3` | BEN3 gives three candidate masks and a ranking for each; the best-ranked one becomes the selection. |
| 2 Soften selection, 1.5 px | Smooths the mask edge a little. |
| 3 Mask to alpha | Writes the mask into the picture's transparency. |
| 4 Save | Saves a PNG in the output folder. |

Before and after, on a monster, a goblin and a frame taken from a video (left: input, right: BEN3 cutout on a checkerboard):

![Goblin archer, before and after](docs/images/ben3-goblin-before-after.webp)
![Lantern stag, before and after](docs/images/ben3-lanternstag-before-after.webp)
![Fox, before and after](docs/images/ben3-cinderfox-before-after.webp)
![Video frame, before and after](docs/images/ben3-video-frame-before-after.webp)

Compared with BiRefNet Lite on the same five 1024 × 1024 pictures (CPU, one image at a time, Apple silicon; measured, not a benchmark): BEN3 took about 4.1 s per picture and BiRefNet Lite about 8.3 s. Loading and one picture peaked at 4.1 GB for BEN3 and 4.2 GB for Lite; a five-picture run peaked at 6.0 GB and 5.5 GB. The masks agree closely (inside-the-mask overlap 93 to 98 %). BEN3's edges are cleaner: Lite leaves a faint light fringe on dark fur and fills the gap between antlers, while BEN3 cuts it out (left Lite, right BEN3):

![Antlers, BiRefNet Lite on the left, BEN3 on the right](docs/images/ben3-vs-lite-antlers.webp)

Where BEN3 is worse or merely different: it covers 2 to 7 % less of the picture, because it turns glows (the lantern's halo) into semi-transparent pixels where Lite keeps them opaque, which may not be what you want for light effects. It also leaves a faint dotted fringe on the pale wing edges. It is a 432 MB download with extra licence terms, it needs slightly more memory in a batch, and it resizes the picture to 1024 × 1024 without keeping its shape, as its reference code does. Prama's published benchmark numbers belong to the commercial network, which is not included here, so none are claimed. This comparison covers five pictures and shows no more than that.

<!-- Real-CUGAN is hidden while `SHOW_REALCUGAN` in engine/core/src/components.rs is false. Its docs are kept here and go back where they were when it is switched on.
## Example: upscaling anime art with Real-CUGAN

`examples/realcugan-2x.bdstack` doubles a picture with Real-CUGAN 2x and saves it as PNG. It needs only ONNX Runtime and the Real-CUGAN 2x model (exported with `tools/export_realcugan.py` until the file is hosted, see the components table). Without them, `check` reports "Restore / upscale (AI) needs image restoration (download a model in Settings, Components)".

```
bedabelizer check --stack examples/realcugan-2x.bdstack
bedabelizer run --stack examples/realcugan-2x.bdstack --in art/ --out art-2x/
```

Measured on an Apple M4 (24 GB), CPU, ONNX Runtime 1.31.1, release build (the Real-CUGAN rows with the earlier third-party file, whose outputs are identical to the export), one picture per run, about 5.7 GB of memory free at the time. Not a benchmark. "Peak" is the process's peak resident memory.

| Picture | Model | Result | Time | Peak |
| --- | --- | --- | --- | --- |
| 208 × 304 anime figure | Real-CUGAN 2x | 416 × 608 | 0.4 s | 0.57 GB |
| 832 × 1216 anime figure | Real-CUGAN 2x | 1664 × 2432 | 3.8 s | 1.79 GB |
| 208 × 304 | Real-CUGAN 4x | 832 × 1216 | 0.5 s | 0.41 GB |
| 832 × 1216 | Real-CUGAN 4x | 3328 × 4864 | 7.1 s | 0.88 GB |
| 208 × 304 | Real-ESRGAN x4plus | 832 × 1216 | 5.4 s | 0.69 GB |
| 832 × 1216 | Real-ESRGAN x4plus | 3328 × 4864 | 81 s | 1.17 GB |

Looking at the 4x results for a JPEG-compressed (quality 25) 208 × 304 copy of the figure, cropped to the face: Real-CUGAN removes the blocking and gives clean, smooth edges and flat colours; Real-ESRGAN gives sharper, more painted detail but also smudges around the eyes. A bicubic resize is blurry and blocky. This is one picture judged by eye; no photograph was tested because the repository has none, so Real-ESRGAN's main use is not checked here.

| Real-CUGAN 2x | MIT | 5 MB (not downloadable yet) | Anime and line-art upscaler (conservative variant). Exported by [`tools/export_realcugan.py`](tools/export_realcugan.py) from bilibili's own MIT-licensed `upcunet_v3.py` (commit `680c4a2`) and the weights in bilibili's GitHub release `Real-CUGAN` (`updated_weights.zip`). The only ONNX conversion on Hugging Face (`Hoshino-Yumetsuki/Real-CUGAN-ONNX`) states no licence, so the app does not use it; the export gives identical outputs. The file is pinned by SHA-256 in `engine/core/models.json` but not hosted yet, so Settings shows it as not downloadable. To use it now, run the script and put the file at `<components>/realcugan-2x-conservative-b680c4a/model.onnx`. |
| Real-CUGAN 4x | MIT | 6 MB (not downloadable yet) | The same at four times the size (`realcugan-4x-conservative-b680c4a`). |
-->

## The stack

The stack is an ordered list on the left of the window. One line is selected at a time and the preview follows it.

Each line is a small framed row:

- a checkbox that turns the line on or off. A line that is off fades, stays in place, and is skipped by the preview and by a run.
- an icon for the operation's group, in that group's color (see the table below).
- the operation's name, and under it a one-line summary of its settings. When an input comes from another line, the summary says so first, for example `mask from Select color range · radius 1.0`. A line that cannot run turns red and the summary shows the reason.
- ↑ and ↓ to move the line, and a sliders button that opens its options.

**Add.** `[+]` above the stack opens the catalog (see [Choosing an operation](#choosing-an-operation)). The chosen operation goes directly under the selected line and becomes the selection. Select a line in the middle first when the new step belongs there.

**Remove.** `[-]` removes the selected line and selects the new last line, so pressing it again peels the stack from the bottom.

**Undo and redo.** The arrows at the top right undo and redo every stack edit: adding, removing, moving, changing a setting, switching a line on or off, and opening or starting a stack.

**Note.** A Note line holds a comment and does nothing. Use it to label sections of a long stack.

| Group | Icon | For example |
| --- | --- | --- |
| Geometry | crop and rotate | resize, crop, rotate, resize canvas |
| Values | braces | point, color from coordinate, image size |
| Selection | dashed marquee | select color range, grow selection, delete selected |
| Color and tone | palette | levels, hue, invert |
| Filters | blur | blur, sharpen, denoise |
| Features | focus frame | find corners, lines, regions or an image; mark them; Canny edges, thresholds |
| Compositing | layers | add text, watermark, border |
| Metadata | tag | strip metadata, set DPI |
| Flow | split route | skip rules, note |
| Output | save | set name, set format, save |

Planned and not built yet: dragging a line to reorder it, and a trash icon on each line.

## Choosing an operation

`[+]` opens the catalog. The search box has the cursor, so you can type straight away. A row of group icons filters the list to one group, and tapping the same icon again shows every group. Each entry shows its group icon, its name, and its group and id. Click an entry to add it.

Operations whose behavior depends on units or on where their input comes from are separate entries, so the choice is made when you add the line, not buried in a form. Each entry is its own operation with its own id and settings (`resize_px`, `resize_pct`, `resize_fit`), sharing code underneath. That keeps each line's label honest: a line reads "Resize (percent)", not "Resize".

Operations that need ImageMagick, ffmpeg or OpenCV are listed only when that backend is available. See [Backends](#backends).

## Options dialogs

An operation's options open in a dialog built from its parameter list, so a new operation never needs a new screen. **Apply** (or Enter) saves the settings as one undoable edit, and **Cancel** leaves the line as it was.

The dialog today has number and text fields, switches, drop-down choices, separate fields for each coordinate of a point or box, and a color field with a swatch and an eyedropper (see [Working on the preview](#working-on-the-preview)). Points and boxes can also be dragged on the preview. The richer editors in the table below are planned.

| Param type | Holds | Planned editor |
| --- | --- | --- |
| `Int` | whole number, with min and max | stepper |
| `Float` | decimal number, with min and max | slider and field |
| `Percent` | percentage, with min and max | slider and field |
| `Angle` | degrees | dial or slider, live on the preview |
| `Bool` | on or off | checkbox |
| `String` | text | text field |
| `Enum` | one choice from a list | dropdown or segmented control |
| `Color` | RGBA color | color popup with swatches, hex field and an eyedropper on the preview |
| `Point` | x, y | click on the preview, or type values |
| `Rect` | x, y, width, height | drag a box on the preview, or type values |
| `Size` | width, height | two fields, with an aspect-ratio lock |
| `Range` | low and high | two-handle slider |
| `Path` | file or folder | file dialog (watermark image, LUT, font) |
| `Curve` | tone curve control points | curve editor |
| `ColorList` | list of colors | editable swatch row |
| `Font` | family, size, weight | font picker |

Units follow the operation. A `Rect` in "Crop (percent)" is 0 to 100 on each axis. In "Crop (pixels)" it is in image pixels.


## Working on the preview

The preview on the right shows the open image through the stack, down to the selected line. Above it is the image's path, which wraps when it is long, and a title such as `archer_attack_s111_00001_.png (1/108) · 1024×1024 from 832×1248`: the file name, its place in the folder being browsed, the size shown, and the size of the original. Zoom with the trackpad or mouse wheel and drag to pan. Zoom in up to 16 times, or out to see the picture from a distance, until its longest side is 64 points; a picture already smaller than that does not zoom out. **Fit** appears while the view is zoomed or moved and puts it back. In the lower right corner of the preview, **+** and **−** step the zoom, and the percent between them shows it: 100% is one image pixel per screen point, counted on the image at the selected line. Click the percent to type a zoom, such as `50` or `250%`, and press Enter, or **Reset** to go back to 100%. **Fit** fits the picture to the pane. Esc or a click elsewhere closes it. A typed zoom stops at the zoom limits. Transparent areas show a checkerboard, or the **Fill alpha** color, that stops exactly at the picture's edges.

- **Open by dragging.** Drop an image on the window to preview it. Drop a folder to browse it from its first image. Drop a file on the **Input path** field to use that file's folder as the input.
- **Paste.** ⌘V (Ctrl+V on Windows and Linux), or the clipboard button at the top, opens what the clipboard holds: image files copied in the file manager, as if they were dropped, or a picture such as a screenshot, which is kept as a temporary PNG named `pasted-<date>-<time>.png`. A text field with the cursor keeps ⌘V for itself.
- **Save image.** **Save image**, beside **Run**, saves the open image through the whole stack to a file you pick, at full size. The format follows the extension (PNG, JPEG, WebP, TIFF and the other formats listed below). Save lines in the stack do not run, and a line with an alert is skipped and named. This is how a pasted picture is kept once it is edited. With a video open, the button is **Save frame** and writes the frame on screen, after the stack.
- **Video.** Open an mp4, mov, mkv, webm or similar file and a slider sits under the preview, with a frame counter. ← and → move one frame at a time. ffmpeg has to be installed. If it is missing, a warning says so. **Settings** downloads ffmpeg after you accept its license. ImageMagick and OpenCV are not installed from Settings.
- **Scrubbing a video.** Dragging the slider or pressing ← or → shows the real frame at once, as the raw picture, without running the stack. The frame counter follows. When you let go, the stack runs on that frame. A stack with an AI line (Select subject, Remove background, or Background to alpha with Protect subject on) first waits 250 ms for you to stay on the frame, then runs; the raw frame stays up with the model stage and elapsed time under the progress bar until the result replaces it. Any other stack runs right after the raw frame. Moving again during a run stops it: a run that has not started never starts, a model run is asked to terminate (ONNX Runtime stops between graph nodes, so it can take a moment), and a late result is never drawn. Coming back to a frame with the same stack reuses the earlier result. Extracted frames are kept in the system temp folder (`bedabelizer-frames-*`) up to 512 MB, oldest first.
- **Browse a folder.** ← and → step to the previous and next image, in the order a run uses them, when the open file is not a video. Before the first image comes the last, and after the last comes the first.
- **Run a few images.** Drop several images at once to browse just those. A chip in the batch bar shows how many there are, and **Run** processes only those images (see [Batch](#batch)).
- **Points.** When the selected line has a point, such as Point or Color from coordinate, a crosshair marks it. Drag the crosshair to move the point. A point outside the picture is pinned to the edge and labelled as outside.
- **Boxes.** A box setting, such as Rect, Crop or Color from box average, is drawn as an outline with a handle on each corner. Drag the inside to move it and a corner to resize it. It stays inside the picture.
- **Before and after.** A line that moves pixels around, such as a crop, works on the picture before it. While such a line is selected, the preview shows that picture with the box over it, and **Show result** switches to the line's result.
- **Found features.** When the selected line finds something (corners, lines, regions, a template), what it found is drawn over the picture in the Features color: a ring per point, a line per line, an outline per box. Nothing is changed until a Mark line draws it into the image.
- **Fill alpha.** **Fill alpha** shows a solid color behind transparent pixels in the preview, instead of the checkerboard. The color is always opaque. It is stored in the stack file, and **Undo** takes it back. It is also the default color that a format with no alpha channel, such as JPEG, flattens onto in **Save image** and in a batch **Run**. A color typed on a Set format line, a color set above it, or its Override set color switch comes first. With no backdrop the default is white.
- **Compare.** **Compare** lays one picture over another, split by a vertical line: before on the left, after on the right. Drag the line, or click the picture, to move it. **Before** is the original image by default, or the result of any numbered line. **After** is the last line by default, or the result of any numbered line. It is off when the two pictures, or the selected line's picture, differ in size, as after a crop or resize, and says so instead.
- **Selections.** When the selected line makes or uses a selection, the selected pixels are tinted red, more strongly where they are more selected. **Show selection** turns the tint off and on.
- **Eyedropper.** Every color setting in an options dialog has an eyedropper button. It hides the dialog, turns the pointer into an eyedropper with a swatch of the color under it, and a click puts that color into the setting. It picks from the picture as it reaches that line, never from the selection tint. Esc cancels.
- **Speed.** While you work, the preview is drawn first on a reduced copy and then at full size. Settings measured in pixels are scaled for the reduced copy, so it looks the same. Results are cached per line, so going back to an earlier line is instant.

## Data flow between operations

Order in the stack matters. Besides the image itself, a line can produce a typed value that later lines consume. The summary of the consuming line names where its value comes from. In the picture at the top, `Color from coordinate` reads `point from Point`, `Select color range` reads `color from Color from coordinate (point)`, and each selection step reads the mask from the one above it.

Value types: `Color`, `Point`, `Rect`, `Number`, `String`, `Mask`, `ColorList`, and the lists that find operations give: `PointList`, `LineList`, `RectList`.

Rules:

1. **Binding.** An input binds to the nearest line above it that produces a value of the right type. The options dialog of the consuming line lets you pick a different producing line instead.
2. **Per image.** In a batch, every producing line is evaluated on each image. "Color from box average" gives each image its own color.
3. **Alert.** A line shows `⚠` when it cannot run: a required input has no producer above it, the bound producer was removed, disabled or moved below, the types no longer match, or a parameter is invalid. Hover the alert for the reason.
4. **Stale masks.** A `Mask` belongs to the image size it was made on. If a line that changes the image size or position (resize, crop, rotate, move, flip, extend canvas) sits between the mask and its consumer, the consumer shows `⚠` ("mask is stale"). Put the selection after the geometry, or rebuild it.
5. **Optional inputs.** Some inputs are optional, such as a `Mask` that limits a color adjustment to a selection, or a `Color` that replaces Extend canvas's fill. Without a producer, the operation uses its own settings and no alert is shown. A mask that a line in between has already used, such as one a delete consumed, does not carry on to an optional input further down. Bind it explicitly to use it again. A color is different: it stays set for every line below it (see [Set color](#set-color)).
6. **Alerts and running.** In preview, a line with an alert is skipped and a banner names it. A batch will not start while any enabled line has an alert.
7. **Stable ids.** Bindings are stored by line id, not by position, so reordering keeps them when the types still line up.

A stack can contain several producers of the same type. The nearest one wins unless you pick another.

### Set color

A color line above (Color preset, or a sampled color such as Color from coordinate) is the **set color** for the lines below it. Every operation with a color setting of its own, such as Colorize, Drop shadow, Glow, Extend canvas, Flatten alpha, the Mark operations, Fill selected and Select color range, takes the nearest color above in place of that setting. With no color above, the setting is used, so these operations work on their own.

- **Override set color.** Each of those operations has this switch next to its color. With it on, the operation uses its own color and ignores any color above. Changing the color field or picking a color with the eyedropper in the options dialog turns it on for you, so a color you choose is the one used. The dialog says "Using the color from Color preset (line 2)" while a color above is in use, and the stack line shows "color from Color preset".
- **Persists.** The set color stays set for every line below it, however many operations use it, until another color line replaces it. Select color range and Fill selected do not use it up. A line with Override set color on uses its own color and leaves the set color for the lines below it.
- **Operations with several colors.** A gradient's from and to colors, a duotone's shadow and highlight, and a text outline and shadow have no single color to replace, so the set color does not apply to them. A text's main color does.
- **Sampling operations.** Color from coordinate, Color from box average and the palette colors read the picture and are unchanged. They are what you put above to set a color from the image.

## Name, format, and save

Output uses three operations, usually at the end of the stack.

1. **Set name** builds the output filename.
2. **Set format** picks the file format and its options.
3. **Save** writes the image.

`Set name` and `Set format` set state that applies to later `Save` lines. They are allowed anywhere, including after the last `Save`. A `Set name` or `Set format` with no later `Save` has no effect, and the line shows a small info icon saying so. It is not an alert and does not block a run.

A stack may contain several `Save` lines. For example: Set format webp, Save, Resize (pixels) 256, Set name with suffix `-thumb`, Save. Each `Save` uses the most recent `Set name` and `Set format` above it. With no `Set name` above, Save keeps the original filename. With no `Set format` above, Save keeps the original format.

**Set name** assembles the filename as `prefix + base + suffix + separator + number`:

| Part | Effect |
| --- | --- |
| Rename | Replaces the base name. Empty keeps the original. Accepts an optional `String` input (original filename, EXIF date, and so on). |
| Prefix | Text added in front of the base name. |
| Suffix | Text added after the base name. |
| Number | Optional counter added after the suffix. |
| Number separator | Text between suffix and number. Default `-`. |
| Number start, step, padding | Start value (default 1), step (default 1), zero padding width (default 0). |

The counter increments once per file in a batch and is kept per `Set name` line. `photo.png` with prefix `web-`, suffix `-final`, a number and format webp becomes `web-photo-final-1.webp`, then `web-photo-final-2.webp`.

**Set format** options depend on the format:

| Option | Applies to |
| --- | --- |
| Quality (1 to 100) | JPEG, WebP, AVIF |
| Lossless | WebP, AVIF |
| Compression level | PNG, TIFF, WebP |
| Progressive or interlaced | JPEG, PNG, GIF |
| Chroma subsampling | JPEG, AVIF |
| Bit depth | PNG, TIFF, AVIF |
| Background for formats without alpha | JPEG, BMP: transparent areas flatten onto this color (default white) |

**Save** options:

| Option | Values |
| --- | --- |
| If the file exists | skip (default), overwrite, or add a number |
| Metadata | keep (default) or strip. Kept EXIF and ICC are written to PNG, JPEG and WebP. Other formats cannot hold them, so they are dropped. EXIF orientation is applied on load for every format and reset in the kept EXIF. |
| Create folders | mirror the source subfolders (batch with subfolders on) |

Two source files can map to one output name, for example `a.png` and `a.jpg` both becoming `a.webp`. The "if the file exists" option decides what happens. With skip, the second file is reported as skipped, never silently lost.

## Backends

Operations run on one of six backends. The function picks its backend, not the user.

| Backend | Availability | Used for |
| --- | --- | --- |
| Native | always, built into the app | everyday edits, color, filters, text, compositing, common formats |
| ImageMagick | optional, when `magick` is on `PATH` | operations the native engine does not cover (see the catalog) |
| ffmpeg | optional, when `ffmpeg` is on `PATH` | extra input and output formats, video stills, LUTs, some filters |
| OpenCV | optional, when the engine is built with `--features opencv` | ORB keypoints, feature matching, cascade face detection, inpainting, CLAHE, GrabCut |
| ONNX Runtime | optional, downloaded from Settings with a BiRefNet or BEN3 model | Select subject (AI), Remove background (AI) |
| ONNX Runtime (restoration) | optional, downloaded from Settings with a Real-ESRGAN model | Restore / upscale (AI). A mask model alone does not make it available. |

OpenCV is linked into the engine rather than called as a program, so it is chosen when the engine is built (see [Building with OpenCV](#building-with-opencv)). A build without it stays small and needs nothing extra; the Features group's native operations cover edges, thresholds, corners, lines, regions and template matching. The engine checks for the binaries once at startup. Operations whose backend is missing stay out of the `[+]` panel. A stack file that uses one shows that line with `⚠` ("needs ffmpeg") instead of failing to load. Nothing optional is ever required to open the app.

## Settings and downloads

The gear at the top right opens Settings.

**Enable GPU** runs the heavy step of seven operations on the graphics card: Blur (Gaussian), Blur (Gaussian, percent), Blur (box), Sharpen, Sharpen (unsharp mask), Drop shadow and Glow. Settings names the GPU it found (Metal on macOS, Vulkan on Linux, Direct3D 12 on Windows) and lists those operations, and the catalog tags them **GPU**. It is off by default. Images under 512 × 512, and any image the GPU cannot take, stay on the CPU. A GPU result can differ from the CPU by one level in places, because the GPU rounds each pixel on its own. Measured on an Apple M4 with 24 images and a blur, unsharp and glow stack: 2.5 s → 0.7 s at 1600 × 1103, and 28 s → 3.8 s at 4000 × 2758.

The same panel lists the optional components the app can download, each with its license, its size and a Download button. Nothing is downloaded until you read and accept the license. Every file is checked against a fixed SHA-256 before it is put in place, and **Remove** deletes it again.

| Component | License | Download | Notes |
| --- | --- | --- | --- |
| ONNX Runtime 1.31.1 (1.32 offered as an update) | MIT | 13 MB (45 MB installed) | Microsoft's engine for running AI models. Only this platform's library is taken from Microsoft's NuGet package. No Intel Mac build in this release. |
| BiRefNet Lite | MIT | 224 MB | Faster, lighter background-removal model. |
| BiRefNet | MIT | 973 MB | The model the [Hugging Face demo](https://huggingface.co/spaces/hf-applications/background-removal) uses. |
| BEN3 | MIT + Meta DINOv3 License | 432 MB | Prama's BEN3 mask generator (`ben3.onnx`, pinned revision `65375e5`), chosen with the Model setting; Auto never picks it. Only the open mask generator, not Prama's commercial refinement network. The weights contain Meta's DINOv3 encoder, so [Meta's DINOv3 License](https://github.com/facebookresearch/dinov3/blob/main/LICENSE.md) applies and is shown before the download: no military, weapons, nuclear or espionage use, no reverse engineering, the licence ends if you sue Meta over it, and anyone you pass the model to gets the same licence. The BEN3 repositories ship no LICENSE file, only the model card's statement "MIT, subject to applicable third-party licensing terms". |
| Real-ESRGAN x4plus | BSD-3-Clause | 67 MB | Photographs and general pictures at 4x. `SceneWorks/real-esrgan-onnx` at revision `09f741b`, an export of the official weights. Separate terms for the weights were not found and the training data was not checked. |
| SwinIR real-world x4 | Apache-2.0 | 61 MB | Transformer restoration and 4x upscaling for photographs (SwinIR-M, BSRGAN-style real-world training, GAN, so it sharpens). `rocca/swin-ir-onnx` at revision `63b5441`, a third party's export of the authors' weights. Chosen with the Model setting; Auto never picks it. Slow on the CPU. The code licence (Apache-2.0, SwinIR authors) and the weights statement are both shown before the download. Training data (DIV2K, Flickr2K, OST) terms were not checked. |
| Swin2SR real-world x4 | Apache-2.0 | 53 MB | Transformer restoration and 4x upscaling (Swin2SR, BSRGAN-style training, PSNR-oriented, so smoother than SwinIR). `Xenova/swin2SR-realworld-sr-x4-64-bsrgan-psnr` at revision `d0e9926`, a Transformers.js conversion of `caidas/swin2SR-realworld-sr-x4-64-bsrgan-psnr` (Apache-2.0 on the model card and in `mv-lab/swin2sr`). The Xenova repository itself declares no licence. Chosen with the Model setting; Auto never picks it. Slow on the CPU. |

Components are kept in `~/Library/Application Support/BeDabelizer/components` on macOS, `%LOCALAPPDATA%\BeDabelizer\components` on Windows and `~/.local/share/bedabelizer/components` on Linux, or in `BEDABELIZER_COMPONENTS` when it is set. Downloads use the system `curl`. They keep running when Settings is closed.

**Check for models** (a button near the top of the components list) looks up the latest pinned version of each installed model and of ONNX Runtime. It reads one small file, [`engine/core/models.json`](engine/core/models.json) on the `main` branch, and downloads no model. When a newer version exists, that component's button reads "Update -> v<revision>" (or "Update -> 1.32" for the runtime). Nothing is downloaded until you press it, and the new version is installed beside the old one, checked against its pinned SHA-256, and only then switched to. The list accepts only Hugging Face file URLs with a checksum. The runtime is offered only for a release the engine has a checksum table for and was tested with: 1.32.0 was run against BiRefNet Lite, BEN3, Real-CUGAN 2x and 4x and Real-ESRGAN x4plus on this build (BiRefNet, the 973 MB model, was not run). A runtime update takes effect after you restart the app.

**Use the Neural Engine (Core ML)** lets ONNX Runtime use Core ML on macOS, for background removal and for image restoration. It is off by default. Core ML is part of the ONNX Runtime library, so there is nothing more to download: the switch is the install. Core ML compiles the model while it loads and the compile is not cached, so the stage line shows it ("Compiling the model for Core ML") and, after three minutes, says how to switch it off. Measured here on an M4: Real-CUGAN 2x (5 MB) compiled and ran a 300 × 200 picture in under a second with the switch on; Real-ESRGAN x4plus (67 MB) had not finished compiling after 20 minutes, so leave the switch off for it.

While an AI line loads or runs, a line under the progress bar names the stage and the time since it began (the same line is added to the batch count during a run): "Loading ONNX Runtime", "Reading the model (224 MB)", "Compiling the model for Core ML (224 MB)" or "Running the model". The engine reports it through the `model_status` call, which does not wait for the session. The Core ML compile is **not cached**: the engine picks the device automatically, which leaves ONNX Runtime's Core ML cache folder unset, so the model compiles again each time it is loaded (a minute after the last use, or on the next run of the program). After three minutes in the compile the line suggests turning Core ML off. On the machine this was tested on, the Core ML compile of BiRefNet Lite had not finished after almost 8 minutes (it was stopped then), so treat Core ML as experimental.

ffmpeg, ImageMagick and OpenCV are listed with their licenses but cannot be downloaded yet. The ffmpeg and ImageMagick operations are not built, and OpenCV is compiled into the engine rather than loaded at run time.

From the command line: `bedabelizer components` lists them, `bedabelizer components install birefnet_lite` prints the license, and adding `--accept-license` downloads it.

**ffmpeg as a format bridge.** When ffmpeg is present, the app uses it to read formats the native engine cannot (for example HEIC, JPEG XL, and frames from video) by converting them to an intermediate image, and to write formats the native engine cannot. Bridged formats then appear in file scans and in Set format. This happens inside the engine and is invisible in the stack.

Native formats:

| Format | Read | Write |
| --- | --- | --- |
| PNG, JPEG, WebP, GIF (first frame), BMP, TIFF, TGA, ICO, QOI, PNM | yes | yes |
| AVIF, OpenEXR, Radiance HDR | yes | yes |
| HEIC and HEIF, JPEG XL, video stills, other ffmpeg formats | with ffmpeg | with ffmpeg where ffmpeg can encode them |
| Formats ImageMagick supports | with ImageMagick | with ImageMagick |

SVG is not supported in the first version, as input or output.

## Operation catalog

The catalog below is the target for the first releases. "Variants" are separate entries in the `[+]` panel. "Needs" are required inputs, "Gives" are produced values. Image-only operations have neither.

### Geometry

| Operation | Variants | Notes |
| --- | --- | --- |
| Auto-orient | none | Applies the EXIF orientation. Images are oriented on load, so this line is only needed when auto-orient is turned off in settings. |
| Resize | pixels, percent, fit within box, fill box (crops overflow), width only, height only, long edge, short edge | Resampling filter option: nearest, bilinear, bicubic, Lanczos. |
| Scale from anchor | center, top left, top right, bottom left, bottom right, top, bottom, left, right | Scales the content by a percent around the anchor. The canvas stays the same size, so scaling up crops and scaling down leaves transparent margin. |
| Crop | pixels, percent, aspect ratio (anchored), box from `Rect` input, to content bounds | Out-of-bounds boxes are clamped, or fail the file, per the batch setting. |
| Extend canvas | pixels, percent, to size, to aspect ratio | Fills new area with a `Color` input or a color parameter. |
| Resize canvas | pixels, percent | Sets the canvas to an exact width and height with one of nine anchors. A bigger canvas adds fill around the picture, a smaller one cuts it. The picture is never scaled. In pixels, 0 keeps a side. In percent, 100 keeps a side. |
| Move | pixels, percent, to `Point` input | Shifts the content within the canvas. |
| Flip | horizontal, vertical | |
| Rotate | 90 clockwise, 90 counterclockwise, 180, any angle (expand canvas), any angle (keep canvas) | |
| Shear | horizontal, vertical | |
| Perspective | four `Point` params | Corrects or applies perspective. |
| Trim borders | uniform color with tolerance, transparent | |
| Mirror | left to right, top to bottom | Symmetry from one half. |
| Tile | grid | Repeats the image into a grid. |
| Round corners | radius pixels, radius percent, circle, ellipse | Makes the cut-off area transparent. |
| Deskew (ImageMagick) | auto | Straightens scanned images. |
| Liquid rescale (ImageMagick) | pixels, percent | Content-aware resize. |

### Values (produce a typed value)

| Operation | Variants | Needs | Gives |
| --- | --- | --- | --- |
| Color from coordinate | by `Point` param, by `Point` input | | `Color` |
| Color preset | named swatches, hex | | `Color` |
| Color from box average | by `Rect` param, by `Rect` input | | `Color` |
| Color from palette | dominant, nth most common, darkest, lightest | | `Color` |
| Colors from palette | extract N colors | | `ColorList` |
| Point | pick on the preview | | `Point` |
| Rect | draw a box on the preview | | `Rect` |
| Rect from content bounds | non-transparent, non-uniform | | `Rect` |
| Rect from mask bounds | | `Mask` | `Rect` |
| Number | constant | | `Number` |
| Image size | width, height, aspect ratio, megapixels | | `Number` |
| Average brightness | | | `Number` |
| Text | constant | | `String` |
| Original filename | with extension, without extension | | `String` |
| Read metadata | any EXIF, XMP or IPTC field | | `String` |
| Date taken | with a format pattern | | `String` |

### Selection (masks)

| Operation | Variants | Needs | Gives |
| --- | --- | --- | --- |
| Select color range | RGB, HSV, Lab distance; whole image or connected region | `Color` | `Mask` |
| Select box | rectangle; ellipse with units, x radius, y radius, and clockwise rotation | `Rect` | `Mask` |
| Select ellipse | pixels or percent; from a point; x radius, y radius, clockwise rotation | `Point` for the from-point variants | `Mask` |
| Select none | | | `Mask` |
| Select transparent | alpha below a threshold | | `Mask` |
| Select by brightness | `Range` | | `Mask` |
| Select by channel | red, green, blue, alpha, hue, saturation; `Range` | | `Mask` |
| Invert selection | | `Mask` | `Mask` |
| Grow selection | pixels, percent of image size | `Mask` | `Mask` |
| Shrink selection | pixels, percent of image size | `Mask` | `Mask` |
| Scale selection | percent, anchor | `Mask` | `Mask` |
| Soften selection | radius | `Mask` | `Mask` |
| Sharpen selection | threshold | `Mask` | `Mask` |
| Smooth selection | radius | `Mask` | `Mask` |
| Border selection | width in pixels | `Mask` | `Mask` |
| Fill holes | max hole size | `Mask` | `Mask` |
| Remove specks | max speck size | `Mask` | `Mask` |
| Keep largest region | | `Mask` | `Mask` |
| Selection opacity | | `Mask` | `Mask` |
| Combine selections | union, intersect, subtract | two `Mask` | `Mask` |
| Delete selected | | `Mask` | Selected pixels become transparent. |
| Fill selected | solid color, gradient | `Mask`, `Color` | Selected pixels take the color. |
| Mask to alpha | | `Mask` | Uses the selection as the alpha channel. |
| Show selection | overlay, black and white | `Mask` | Debug view of a mask. |
| Select subject (AI) | model: auto, lite, full | | `Mask` |
| Remove background (AI) | model: auto, lite, full | | Makes everything but the subject transparent. |
| Background to alpha | background preset (white, magenta, custom), background color, softness, glow keep, protect subject (AI) | optional `Color` | Turns a solid background color into smooth transparency (Features). |

**Background to alpha** turns a solid white or magenta (or any one color) background into smooth transparency that keeps glows and thin films. A subject mask alone cannot do that, because a glow is not the subject. The operation unmixes color instead: a pixel is `P = a*F + (1-a)*B` over the known background `B`, and alpha is the smallest `a` for which a valid foreground color `F` in 0 to 1 exists in every channel. `F = (P - (1-a)*B) / a` is stored un-premultiplied. Alpha the image already had is multiplied, not replaced. 8-bit and 16-bit stay as they are. Softness makes colors near the background fully transparent (default 4%, which also lowers every other alpha by up to 4%; use 0 for the exact ramp). Glow keep 0 snaps alpha to 0 or 1. Protect subject (AI), off by default, runs the subject model and keeps alpha at 1 where the model is at least 90% sure, so white or magenta parts of the subject (eyes, highlights, pink clothes) stay; it shows the same missing-component alert as Select subject, and the operation needs no model with it off.

Take the background color from the picture: add Point (a corner), then Color from coordinate (point), then Background to alpha, and leave Override set color off. The dialog says "Using the color from line N (Color from coordinate (point))". This works for an off-white or tinted background such as `#f4f0f8`.

Limits. It needs one solid, known background color; it does not remove a textured or mixed background (the AI mask only protects the subject). Alpha is exact only where the foreground has a channel at the extreme farthest from the background, such as a 0 channel over white. A foreground with no such channel, such as grey, silver, pastel or very light colors over white, comes out partly transparent with a more saturated color. Over the original background it still looks the same, but over a dark background it does not. In a test with monster art flattened onto white and onto magenta, the grey armor and axe turned translucent and, over magenta, green. Use Protect subject for such subjects. Glow colors near the background, JPEG noise (raise Softness) and subject colors equal to the background fail the same way.

The AI operations run BiRefNet on this computer through ONNX Runtime, downloaded from [Settings](#settings-and-downloads). The model sees the picture at 1024 × 1024 and its soft mask is scaled back to the picture's size, so the reduced preview and the full-size result look the same. Select subject gives the mask to refine with the edits below (Soften, Grow, Sharpen) before Delete selected or Mask to alpha. Auto picks BiRefNet on a computer with 16 GB of memory or more and BiRefNet Lite otherwise; the Model setting can also pick BEN3, which Auto never does. Measured on an Apple silicon Mac with 24 GB, on the CPU, for one image including loading the model: BiRefNet Lite about 9 seconds and 4.3 GB of memory at peak, BiRefNet about 13 seconds and 5.2 GB. The model stays loaded while it is in use and is let go after a minute without use.

Mask edit notes:

- **Soften** blurs the mask edge so later operations blend. **Sharpen** pushes partial values to fully selected or fully unselected at the threshold, undoing a soften.
- **Grow** and **Shrink** move the edge outward or inward. **Smooth** rounds jagged edges without moving them far. **Border** keeps a ring of the given width along the edge.
- **Scale** resamples the mask around an anchor and keeps the canvas size. 100 percent is unchanged. Above 100 enlarges the selection and below 100 shrinks it. The default anchor is the center of the selected bounds. Canvas anchors match Scale. Sampling is nearest, so a hard edge stays hard.
- **Fill holes** and **Remove specks** clean up selections from noisy color ranges. **Keep largest region** drops everything but the biggest connected area.
- **Selection opacity** scales how strongly the selection applies, for partial effects.

### Color and tone

All operations here take an optional `Mask` that limits them to the selection.

| Operation | Variants | Notes |
| --- | --- | --- |
| Brightness and contrast | | |
| Exposure | | Stops. |
| Gamma | | |
| Levels | per channel | Input and output black and white points, midtones. |
| Curves | per channel | Uses the `Curve` editor. |
| Hue shift | | |
| Saturation | | |
| Vibrance | | |
| Temperature and tint | | |
| Grayscale | luminance, average, per-channel weights | |
| Sepia | | |
| Invert | all channels, color only | |
| Threshold | | Black and white at a level. |
| Posterize | levels per channel | |
| Solarize | | |
| Equalize | | Histogram equalization. |
| Auto contrast | | Stretches the histogram. |
| Auto white balance | gray world, white point from `Color` input | |
| Colorize | tint with `Color` | |
| Duotone | two `Color` params | |
| Channel mixer | | |
| Swap channels | | For example RGB to BGR. |
| Extract channel | red, green, blue, alpha | Result is a grayscale image. |
| Replace color | `Color` to `Color`, with tolerance | |
| Reduce colors | N colors, with optional dither | Indexed palette output. |
| Dither | Floyd-Steinberg, ordered, Bayer | |
| Color mode | RGB, grayscale, CMYK | CMYK uses ImageMagick. |
| Convert color profile | to sRGB, to Display P3, from ICC file | |
| Apply LUT (ffmpeg) | `.cube` file | |
| Opacity | | Scales the alpha channel. |
| Flatten alpha | onto `Color` | Removes transparency. |

### Filters and effects

All operations here take an optional `Mask`.

| Operation | Variants | Notes |
| --- | --- | --- |
| Blur | Gaussian (pixels or percent), box, motion, radial | |
| Sharpen | simple, unsharp mask | |
| Denoise | median, bilateral | ImageMagick wavelet and ffmpeg `hqdn3d` variants when installed. |
| Despeckle | | |
| Edge detect | Sobel, Laplacian | |
| Emboss | | |
| Pixelate | block size | |
| Add noise | uniform, Gaussian, salt and pepper | |
| Vignette | | |
| Dilate and erode | | Morphology (ImageMagick for the full set of kernels). |
| Drop shadow | | Needs transparent margin. Extends the canvas if asked. |
| Glow | | |
| Oil paint (ImageMagick) | | |
| Charcoal (ImageMagick) | | |
| Wave and swirl (ImageMagick) | | |
| Deband (ffmpeg) | | |
| Restore / upscale (AI) | model (Auto, Real-ESRGAN, SwinIR, Swin2SR), scale (2, 4), strength, tile size | Needs ONNX Runtime and a restoration model (Settings, Components). Hidden until one is installed. |

**Restore / upscale (AI)** makes the picture 2 or 4 times larger and cleans noise and compression, with Real-ESRGAN x4plus (photographs, 4x). Real-CUGAN is switched off for now. SwinIR real-world x4 and Swin2SR real-world x4 (both 4x, transformers, Apache-2.0) are chosen by name; Auto never uses them or any model with restricted licence terms. They are slow: see the timings below. Strength is Real-CUGAN's enhancement setting (1 is its default); The other models ignore it. The Real-CUGAN denoise variants are not offered: only the conservative files are pinned.

- *Tiles.* The picture is cut into tiles with 16 to 18 pixels of context on each side; only the centre of each tile's result is kept. With 128-pixel tiles, Real-CUGAN 2x differed from a single pass by a mean of 0.53 levels out of 255 on a 300 × 200 test picture (0.46 on the columns at the first tile boundary, so no visible seam), and Real-ESRGAN 4x by 0.22. The tiler does not feather-blend the overlap; if a model shows a seam the blend can be added.
- *SwinIR and Swin2SR timings* (Apple M4, 10 cores, 24 GB, ONNX Runtime 1.31.1 CPU, release build, one 4x pass over a 384 × 384 picture, tile sizes include 16 pixels of context on each side):

  | Model | Tile | Tiles | Time | Per tile | Peak memory |
  | --- | --- | --- | --- | --- | --- |
  | SwinIR | 128 | 16 | 21.5 s | 1.3 s | 0.61 GB |
  | SwinIR | 192 (default) | 9 | 19.2 s | 2.1 s | 1.18 GB |
  | SwinIR | 256 | 4 | 17.6 s | 4.4 s | 1.79 GB |
  | Swin2SR | 128 | 16 | 22.7 s | 1.4 s | 0.79 GB |
  | Swin2SR | 192 (default) | 9 | 21.1 s | 2.3 s | 1.80 GB |
  | Swin2SR | 256 | 4 | 18.8 s | 4.7 s | 2.33 GB |

  That is about 130 to 145 µs per input pixel, so a 1-megapixel picture takes roughly 2.5 minutes and a 12-megapixel one half an hour: use them on small pictures or crops. 192 is the default because 256 is only 8 % faster and needs 50 % more memory; Auto goes lower when free memory is short, and a job whose output does not fit is refused before it starts, as for Real-ESRGAN. Tiles are padded to a multiple of 8 (the window size). Tiled output (128 against 256) differed from one pass by a mean of 0.27 levels (SwinIR) and 0.05 (Swin2SR) out of 255 on a 120 × 80 picture. On a 640 × 480 crop of a JPEG promo image shrunk 4x, Swin2SR scored 26.7 dB against the original and Lanczos 24.2 dB; SwinIR scored 24.5 dB, but it is a GAN model, so look at the picture, not the number. Core ML is not used unless the Settings switch is on, and was not tested with these two.
- *Size limit.* There is no fixed megapixel cap. Before any tile runs, the job is checked against the memory that is free at that moment: a result needs about 16 bytes per output pixel plus the model's working memory for one tile (about 2 KB per output pixel of the tile, from the measured peaks), and may use 70 % of the free memory. Auto picks the largest tile that fits a third of that. A job that does not fit is refused with a message that names the result size, the room there is and what to change. Settings shows the limit for 2x and 4x as it stands. The `BEDABELIZER_AVAILABLE_MEMORY` variable (bytes) overrides the reading.
- *Alpha and bit depth.* The model sees colour only. Colour under fully transparent pixels is replaced by the nearest visible colour first, and the alpha channel is resized with Lanczos. Input and output are 8-bit; 16-bit pictures are reduced.
- *Preview.* While you edit, the reduced preview does not run the model: it shows a plain resize, with a "Plain resize until settled" chip in the preview header, and the AI result comes with the full render once edits settle. While you scrub a video, only the raw frame shows; the model starts once, after you let go and the frame has settled, and a new scrub cancels the run (it stops at the next tile). The operation has its own icon in the stack and the catalog.
- *Batch.* Runs share one loaded model; use one or two jobs for stacks that restore.

### Features (find, mark, extract)

Find operations leave the image unchanged and give a list of what they found, in the image's pixels. Mark operations draw a list into the image. The native operations use [imageproc](https://crates.io/crates/imageproc); the `cv_` operations need [OpenCV](#building-with-opencv).

| Operation | Variants | Needs | Gives | Notes |
| --- | --- | --- | --- | --- |
| Edge detect (Canny) | | optional `Mask` | | White edges on black. Low and high thresholds. |
| Threshold | Otsu, adaptive | optional `Mask` | | Black and white. Adaptive compares each pixel with its neighbourhood mean. |
| Morphology | open, close, gradient, top hat, black hat | optional `Mask` | | Per channel, disc of the given radius. |
| Find corners | | | `PointList` | FAST corners, strongest first, with a minimum spacing. |
| Find straight lines | | | `LineList` | Canny then Hough. Lines run across the image, ranked by edge pixels on them. |
| Find regions | dark, light, visible | optional `Mask` | `RectList`, `Rect` (largest) | 8-connected regions after an Otsu split, or of a selection. Smallest area and count limits. |
| Find image (template) | | | `Rect`, `RectList` | Zero-mean normalized cross-correlation, coarse to fine. Gives nothing and warns below the smallest score. |
| Mark points | cross, circle, dot | `PointList` | | Size, thickness and color. |
| Mark lines | | `LineList` | | Thickness and color. |
| Mark boxes | | `RectList` | | Drawn inside each box. |
| Select boxes | | `RectList` | `Mask` | Grow or shrink each box. Feed it to Blur or Delete selected to hide what was found. |
| Find keypoints (ORB) | OpenCV | | `PointList` | |
| Find image (feature match) | OpenCV | | `Rect`, `PointList` | ORB features matched by Hamming distance. Finds the image at any size or rotation. |
| Find faces (cascade) | OpenCV | | `RectList`, `Rect` (largest) | Needs a Haar or LBP cascade XML file. |
| Remove selected (inpaint) | OpenCV | `Mask` | | Telea or Navier-Stokes. |
| Local contrast (CLAHE) | OpenCV | optional `Mask` | | On the lightness channel. |
| Select object (GrabCut) | OpenCV | `Rect` | `Mask` | The box from Find regions, Find faces or Rect. |

Examples: Find regions → Crop (box) crops to the largest object. Find faces → Select boxes → Blur (Gaussian) blurs faces. Find image → Mark boxes outlines a logo wherever it appears.

### Compositing and annotation

| Operation | Variants | Notes |
| --- | --- | --- |
| Open file | | Keeps an image under a name. Does not replace the canvas. |
| Create layer | above or behind the background | A transparent layer the size of the canvas. Following operations edit it. **Position** is `above` by default. `behind` puts the layer under the background, where it shows through the background's transparent areas, so you can fill or edit what is behind a cut-out. Layers in the same position stack in the order they were made. |
| Set layer | | Following operations edit this layer. `background` is the base image. |
| Place | | Paints an opened file onto the current layer. The default position is the center of the canvas. |
| Add text | `String` param or `String` input | Font, size, color, anchor, offset, outline, shadow. |
| Watermark | image file, tiled | Anchor, scale, opacity, margin. |
| Border | pixels, percent | Solid color. |
| Background | solid, gradient | Fills behind transparency. |
| Gradient overlay | linear, radial | Blend mode and opacity. |
| Blend with image | file | Blend modes: normal, multiply, screen, overlay, and others. |
| Frame | | Border plus padding to an exact size. |

Open file, then Create layer, then Place puts another image on its own layer. The picture is the layers behind the background, then the background, then the layers above it. Setting Position to `behind` on Create layer makes a layer you can run operations on behind the background. Create layer selects that layer, so later lines edit it until Set layer names `background`.

### Metadata

| Operation | Variants | Notes |
| --- | --- | --- |
| Strip metadata | all, GPS only, EXIF only | |
| Set DPI | | Does not resample. |
| Embed color profile | | |
| Set metadata field | EXIF, XMP, IPTC | Accepts a `String` input. |

### Flow control

| Operation | Variants | Notes |
| --- | --- | --- |
| Skip if | wider than, narrower than, taller than, shorter than, landscape, portrait, square, format is, file size over, has alpha, name matches | Ends the stack for that file with a "skipped" result. Takes thresholds as parameters or as `Number` inputs. |
| Note | | A comment line. |

### Output

| Operation | Notes |
| --- | --- |
| Set name | See [Name, format, and save](#name-format-and-save). |
| Set format | |
| Save | |
| Extract frame (ffmpeg) | Reads one still from a video or animated image, at a time or frame number. Place it first in the stack. |
| Palette-optimized GIF (ffmpeg) | Encoding option under Set format when ffmpeg is present. |

## Shape of the app

The first version is a desktop app for macOS, Windows, and Linux. The goals are small download, fast start, and fast batches.

| Layer | Choice |
| --- | --- |
| Core engine | Rust library: stack model, registry, preview cache, batch runner, native operations, backend adapters |
| UI | Flutter desktop |
| Bridge | The engine built as a C library that the window calls in-process through `dart:ffi`, one JSON request and reply per call, on a background isolate. No server, no ports, no network. |
| Command line | A thin Rust binary on the same engine: `bedabelizer run --stack web.bdstack --in ~/Pictures/in --out ~/Pictures/out` |
| Agents | `bedabelizer-mcp`, an MCP server on the same engine, and a local socket in the window when the user allows it |

Why this shape:

- **A Rust core** gives native speed, no interpreter to ship, one static binary per platform, and safe parallelism with no GIL.
- **Flutter** gives one UI codebase across all three desktops, with custom canvases for the box, point and curve editors.
- **No localhost service.** An in-process bridge removes the packaging and security problems of a local HTTP server, and previews move memory instead of copying bytes over a socket.
- **The UI is replaceable.** The engine has no UI dependency. If a smaller UI toolkit proves better for download size or startup, the core and command-line tool carry over unchanged. Flutter adds its own runtime to the download, so a pure-Rust UI would be smaller. The Flutter choice trades some size for faster UI development and consistent editors.

The engine uses the `image` crate for decoding, encoding and resampling, and `rayon` for parallel batches. SIMD resizing (`fast_image_resize`) is a candidate once there are benchmarks.

The Flutter side owns the window, the stack list, the `[+]` panel, the options dialogs, file dialogs, and progress. It does not implement image operations.

### Preview

The preview for a line is the original image with every enabled line above it, and the line itself, applied. Lines after the selection are not part of the preview.

The engine keeps a cache of the intermediate image after each line, keyed by a hash of the stack up to that line and the source file. Changing a parameter on line 5 recomputes lines 5 onward. Selecting line 3 after viewing line 8 costs nothing. Each change is first drawn on a downscaled proxy (1600 pixels on the long side by default) and then at full size. A newer request or any edit cancels a render that is still going.

### Operation registration

An operation is a small Rust type: a spec and a `run` function. The spec declares the id, name, group, backend, settings, inputs and outputs. The stack, preview, batch runner and window never special-case an operation. The catalog and the options dialog are built from the registry.

```rust
// engine/core/src/geometry.rs (shortened)
struct ResizeCanvas;

impl Operation for ResizeCanvas {
    fn spec(&self) -> OpSpec {
        geometry("canvas_size", "Resize canvas (pixels)", "canvas")
            .param(Param::int("width").default_int(0).limit(0.0, 100_000.0).pixels().label("Width"))
            .param(Param::int("height").default_int(0).limit(0.0, 100_000.0).pixels().label("Height"))
            .param(ops::anchor_param())
            .param(Param::color("background", [0, 0, 0, 0]).label("Fill"))
            .input(Slot::optional("color", ValueKind::Color))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let width = ctx.i64("width")?;
        // ... work out the canvas and where the picture sits on it ...
        *ctx.image = ctx.image.place(canvas_w, canvas_h, x, y, fill)?;
        Ok(())
    }
}
```

Each group's file adds its operations to the registry in a `register` function, so adding one means adding a type and rebuilding. A runtime plugin system is not part of the first version. A setting measured in pixels is marked `.pixels()` so a proxy preview scales it, and every registered operation must pass the checks in `conformance.rs`: no panic on a one-pixel image or partial alpha, and the same result twice.

Lines pass values on through `ctx`: an operation reads its inputs from `ctx.inputs` and hands values to later lines with `ctx.produce`.

## Batch

The batch bar runs along the bottom of the window: **Input folder** and **Output folder** with their paths, and **Subfolders**. **Dry run** and **Run** sit under the stack. A line under the paths says what is missing before a run can start, or how far a run has got. **Cancel** appears while a run is going.

A run takes one of:

- **a folder**, which needs an output folder. The output folder must not be the input folder or inside it. The check compares resolved paths.
- **dropped images**, run in the order they were dropped. With no output folder, each result is saved in its original's folder. A result that would replace its original is refused before anything is written, so add a Set name or change the format.
- **one image file**, which runs as a batch of one.

Behavior:

- The engine decodes every file whose format it can read, and records files it cannot read as skipped.
- Subfolders are off by default. When on, images in subfolders are included and the source tree is mirrored in the output folder.
- Files are processed in parallel, one per CPU core by default.
- Each producing line is evaluated per image, so Color from box average gives each image its own color.
- A geometry setting that falls outside a particular image (a crop box larger than the image) is clamped by default. A setting makes it fail that file instead.
- A failed file is recorded with its reason and the run continues. A 16-bit image that an 8-bit operation converts is reported for that file.
- A dry run lists every output name and flags collisions without writing anything. When several files would get the same name with overwrite on, the last one in order keeps it and the others are reported.
- A run will not start while any enabled line has an alert.
- Cancel stops cleanly: files already written stay, and no partial file is left behind. Output is written to a temporary name and renamed when complete.

When the run ends, a report lists what was written, skipped and failed. Input files are never modified.

## Stack files

A stack is saved as JSON with the extension `.bdstack`. Lines have stable ids. Inputs that were bound explicitly store the id of the producing line. An absent `inputs` entry means "nearest above".

```json
{
  "version": 1,
  "lines": [
    { "id": "a1", "fn": "color_box_avg_rect",  "params": { "rect": [10, 10, 50, 50] } },
    { "id": "b2", "fn": "select_color_range",  "params": { "tolerance": 12, "space": "hsv" },
      "inputs": { "color": "a1" } },
    { "id": "c3", "fn": "delete_selected" },
    { "id": "d4", "fn": "set_format",          "params": { "format": "webp", "quality": 82 } },
    { "id": "e5", "fn": "save",                "params": { "if_exists": "skip" } }
  ]
}
```

Rules:

- `version` is bumped when the format changes. Older files are migrated on load.
- A line can carry `"enabled": false`.
- A line whose `fn` is unknown or needs a missing backend loads with `⚠` and is kept in the file, so a stack made on one machine is not damaged by opening it on another.
- Sharing a stack means sharing the file. Files referenced by parameters (watermarks, LUTs) are stored as paths. A missing file shows `⚠` on that line.

## Project layout

```
BeDabelizer/
├── LICENSE
├── README.md
├── docs/                    SPEC.md, TASKS.md, AGENTS.md, images/
├── engine/                  Rust workspace
│   ├── core/src/            the engine library
│   │   ├── registry.rs, describe.rs   operation specs and their JSON form
│   │   ├── params.rs, value.rs        settings and the values lines pass on
│   │   ├── stack.rs                   lines, bindings, alerts, .bdstack files
│   │   ├── pipeline.rs, preview.rs    running lines, the per-line cache, proxies
│   │   ├── batch.rs                   folder and file runs, reports
│   │   ├── io.rs, exif.rs, image.rs   decoding, encoding, metadata, pixels
│   │   ├── ops.rs, geometry.rs, warp.rs, values.rs, selection.rs,
│   │   │   color.rs, filters.rs, features.rs, composite.rs, metadata.rs, flow.rs
│   │   ├── opencv_ops.rs              operations that need OpenCV (`--features opencv`)
│   │   ├── components.rs, ml.rs, subject.rs   downloads, ONNX Runtime, background removal
│   │   ├── gpu.rs, gpu.wgsl           GPU blur through wgpu (Settings, Enable GPU)
│   │   │                              the operations, by group
│   │   ├── control.rs                 the socket that lets other programs drive the app
│   │   └── conformance.rs, verify.rs  checks every operation must pass
│   ├── cli/                 `bedabelizer` command-line tool
│   ├── bridge/              the engine as a library for the window
│   └── mcp/                 `bedabelizer-mcp`, the server for AI agents
└── app/                     Flutter desktop window
    ├── lib/
    │   ├── home.dart            stack, catalog, options, preview, batch bar
    │   ├── eyedropper.dart      eyedropper, point markers, box outlines
    │   ├── marks.dart           drawing what a find line found
    │   ├── compare.dart         the before and after reveal
    │   ├── settings_panel.dart  Settings: component downloads and licenses
    │   ├── category_style.dart  group icons and colors
    │   └── engine.dart          calls into the engine library
    └── test/                widget and end-to-end tests against the real engine
```

## Building and running

Development uses two toolchains. Rust builds the engine. Flutter builds the desktop window and loads the engine as a library.

You need Rust 1.92 or newer (`rust-toolchain.toml` selects stable, plus clippy and rustfmt) and Flutter with Dart 3.14 or newer. On macOS you also need Xcode. ImageMagick (`magick`) and ffmpeg are optional. When they are on `PATH`, their operations appear in the catalog.

### Desktop app

Build the bridge first. A debug run looks for it in `engine/target/debug`: `libbedabelizer_bridge.dylib` on macOS, `libbedabelizer_bridge.so` on Linux, and `bedabelizer_bridge.dll` on Windows. Set `BEDABELIZER_BRIDGE` to point at a library built somewhere else. Release packaging is still ahead (T-12.1), so use a debug run while developing.

From the repository root:

```
cargo build -p bedabelizer-bridge --manifest-path engine/Cargo.toml
cd app
flutter pub get
flutter run -d macos
```

Use `-d windows` or `-d linux` on those platforms. `flutter build macos --debug` writes `app/build/macos/Build/Products/Debug/bedabelizer.app` without launching it.

### Building with OpenCV

The OpenCV operations are off by default. To build them, install OpenCV 4 and libclang, then pass the feature to whichever part you build:

```
brew install opencv llvm          # macOS; on Linux, libopencv-dev and libclang-dev
cargo build -p bedabelizer-bridge --features opencv --manifest-path engine/Cargo.toml
```

The `opencv` crate finds OpenCV through `pkg-config` or `OPENCV_LINK_LIBS`, `OPENCV_LINK_PATHS` and `OPENCV_INCLUDE_PATHS`; see its [install notes](https://github.com/twistedfall/opencv-rust/blob/master/INSTALL.md). The CLI and MCP server take the same flag. A build with OpenCV links its libraries (tens of megabytes), so ship them with the app.

### Command line

```
cargo run --manifest-path engine/Cargo.toml -p bedabelizer-cli -- run --stack stack.bdstack --in in/ --out out/
```

`bedabelizer check --stack stack.bdstack` prints alerts. `bedabelizer ops` lists operations. `bedabelizer components` lists and downloads optional components. `bedabelizer app ...` drives an open window once "Allow agents to control this app" is on (see [docs/AGENTS.md](docs/AGENTS.md)).

### Checks

```
cargo test --manifest-path engine/Cargo.toml --workspace
cargo clippy --manifest-path engine/Cargo.toml --workspace --all-targets -- -D warnings
```

From `app/`, after building the bridge (the tests drive the real engine):

```
flutter analyze
flutter test
```

## Status

Built and tested:

- **Engine.** The stack model, typed data flow, alerts, undo, the per-line preview cache with reduced proxies and cancellation, folder, file and dropped-set runs, and `.bdstack` files. 215 native operations across all ten groups, and 6 OpenCV operations behind a build flag. PNG, JPEG, WebP (lossless), GIF, BMP, TIFF, TGA, ICO, QOI, PNM, OpenEXR and Radiance HDR, with EXIF orientation, EXIF and ICC kept on PNG, JPEG and WebP, and 16-bit kept through operations that only move pixels.
- **Window** (macOS tested; Windows and Linux build from the same code). The stack with group icons, the catalog, options dialogs, the preview with drag and drop, folder browsing, dragged points and boxes, the selection tint and the eyedropper, and the batch bar with progress and cancel.
- **Command line.** `bedabelizer run`, `check`, `ops`, and `bedabelizer app` to drive an open window.
- **Settings and downloads.** ONNX Runtime and the BiRefNet models download from Settings after their licenses are accepted, and enable Select subject and Remove background. Core ML was not tested (it does not finish compiling in the sandbox this was built in); the CPU path was.
- **Agents.** `bedabelizer-mcp`, an MCP server with 16 tools, and a control socket in the window (see [Agents](#agents)).

Not built yet:

- The OpenCV operations are written but have not been built or tested against a real OpenCV install.
- ImageMagick and ffmpeg backends, so their operations and extra formats (HEIC, JPEG XL, video stills, lossy WebP, AVIF) do not appear yet.
- Release packaging: a debug run loads the engine library from `engine/target/debug`.
- Dragging lines to reorder, a trash icon per line, and the angle, curve, range and font editors.
- The control socket on Windows.

Not in the first version: SVG, animated image editing (animated inputs use the first frame), a runtime plugin system, and any cloud feature.

## Principles

- One line, one operation. Nothing hides inside another step.
- Order is meaning. A line can read what an earlier line produced, and a broken link is shown, not guessed at.
- The preview is the stack applied through the selected line.
- Unit and source choices are made by picking an operation, and details are set in its options dialog.
- Optional tools add catalog entries. They are never required to open the app.
- Extend the catalog by registering an operation, not by editing the stack UI.
- Small and fast. Input files are never modified.
- Files stay on the machine. The app reads and writes only the local paths you choose.

## Agents

An AI agent can use BeDabelizer through an MCP server, `bedabelizer-mcp`, and a script can
use `bedabelizer app`. Both can drive the app that is open, so a person watches the agent's
edits appear in the window, or work on a headless session. The user has to switch on
"Allow agents to control this app" first. See [docs/AGENTS.md](docs/AGENTS.md).

## Specification and tasks

- [docs/SPEC.md](docs/SPEC.md): numbered requirements, data model, behavior rules and test strategy.
- [docs/TASKS.md](docs/TASKS.md): the build plan, with acceptance criteria and tests per task.

## License

BeDabelizer is released under the MIT License. See [LICENSE](LICENSE).

BeDabelizer is not affiliated with or endorsed by Equilibrium. DeBabelizer is a trademark of its respective owner and is mentioned only to describe the kind of tool this is.
