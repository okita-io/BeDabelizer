# BeDabelizer

BeDabelizer is a small, fast, open-source, cross-platform batch image editor. You build a stack of operations, watch each step land on a preview, then point the app at a folder and run that same stack on every image in it.

It is a new app in the spirit of [DeBabelizer](https://en.wikipedia.org/wiki/DeBabelizer), the classic batch image processor. BeDabelizer is an independent project. It is not affiliated with or endorsed by Equilibrium, and it contains no DeBabelizer code.

Licensed under the [MIT License](LICENSE).

## What you do with it

1. Drop an image into the preview.
2. Build a stack, one operation per line. A typical stack is auto-orient, resize, crop, set name, set format, save.
3. Click a line. The preview shows the image after every enabled operation up to and including that line.
4. Point the app at a directory. BeDabelizer runs the stack on each image in it. Save writes the result.

The stack is the document. Grow it, shorten it, drag lines into a new order, and reuse it on the next folder.

```
┌─ Stack ──────────────────────────────────────────┬─ Preview ────────────────────────┐
│ [x] 1  Auto-orient                         ⚙ ✕   │                                  │
│ [x] 2  Resize (percent)                    ⚙ ✕   │                                  │
│>[x] 3  Crop (aspect ratio)                 ⚙ ✕   │     image after line 3           │
│ [x] 4  Set name                            ⚙ ✕   │                                  │
│ [x] 5  Set format            webp          ⚙ ✕   │                                  │
│ [x] 6  Save                                ⚙ ✕   │                                  │
│                                                  │                                  │
│                                   [+] [-]        │   step 3 of 6                    │
└──────────────────────────────────────────────────┴──────────────────────────────────┘
  Batch:  ~/Pictures/in  →  ~/Pictures/out      [Run]
```

Legend: `[x]` line enabled, `[ ]` line disabled (skipped), `⚙` options, `✕` remove (a trash icon in the app).

## The stack

The stack is a single ordered list. One line is selected at a time and the preview follows it.

**Add.** `[+]` at the bottom opens the operation panel (see [Choosing an operation](#choosing-an-operation)). The chosen operation is inserted directly under the selected line and becomes the selection. The last line is usually selected, so `[+]` usually appends. Select a line in the middle first when the new step belongs there.

**Remove.** Each line has a trash icon at its right end. `[-]` at the bottom removes the selected line. After `[-]`, the last remaining line becomes selected, so repeated `[-]` peels the stack from the bottom. After the trash icon, the line that was below the removed one (or the new last line) is selected, so you stay near where you were working.

**Reorder.** Drag a line up or down and drop it. The dragged line stays selected and the preview recomputes. Reordering can break an input binding. See [Data flow](#data-flow-between-operations).

**Enable and disable.** Each line has a checkbox. A disabled line stays in the stack but is skipped in preview and batch. It is the quickest way to compare before and after.

**Undo and redo.** Every stack edit (add, remove, reorder, parameter change, toggle) is undoable.

**Options.** Each line has an `⚙` button that opens that operation's options dialog (see [Options dialogs](#options-dialogs)). Most operations also ship with sensible defaults, so many lines work without opening the dialog at all.

**Note.** A Note line holds a comment and does nothing. Use it to label sections of a long stack.

## Choosing an operation

The `[+]` panel lists every available operation, grouped by category, with a search box. Operations whose behavior depends on units or on where their input comes from are separate entries, so the choice is made when you add the line, not buried in a form:

```
┌─ Add operation ──────────────────────────────────┬─ Details ────────────────────────┐
│  Search: [ resize_______ ]                       │  Resize (percent)                │
│                                                  │                                  │
│  Geometry                                        │  Scales the image by a           │
│    Resize        ▸ pixels                        │  percentage of its size.         │
│                    percent                       │                                  │
│                    fit within box                │  Needs:  nothing                 │
│                    fill box                      │  Gives:  image                   │
│                    width only / height only      │  Backend: native                 │
│                    long edge / short edge        │                                  │
│    Scale from anchor  ▸ center ...               │        [Add under line 3]        │
│    Crop          ▸ pixels / percent / ...        │                                  │
│  Values    Selection    Color and tone           │                                  │
│  Filters   Compositing  Metadata   Output        │                                  │
└──────────────────────────────────────────────────┴──────────────────────────────────┘
```

Each entry is its own operation with its own id and parameter list (`resize_px`, `resize_pct`, `resize_fit`), sharing code underneath. That keeps each line's label honest: a line reads "Resize (percent)", not "Resize".

Operations that need ImageMagick or ffmpeg are listed only when that tool is installed. See [Backends](#backends).

## Options dialogs

An operation's options open in a dialog built from its parameter list. Each parameter type has its own editor, so the dialog is the right tool for the job:

```
┌─ Options ────────────────────────────────────────┬─ Preview ──────────────────────────────┐
│  Crop (pixels)                                   │                                        │
│                                                  │     ┌ ─ ─ ─ ─ ─ ┐                      │
│  Box     x [ 120 ]  y [  80 ]                    │     ╎           ╎    draggable box     │
│          w [ 640 ]  h [ 480 ]                    │     ╎   crop    ╎    on the image      │
│          [ Draw box on preview ]                 │     └ ─ ─ ─ ─ ─ ┘                      │
│                                                  │                                        │
│  If outside the image:                           │  Other editors:                        │
│    (•) clamp   ( ) fail the file                 │  Color  swatches, hex, eyedropper      │
│                                                  │  Angle  dial + live preview            │
│  Tip: to take the box from a Rect line above,    │  Curve  drag control points            │
│  add "Crop (box from Rect)" instead.             │                                        │
│                [Cancel]  [OK]                    │                                        │
└──────────────────────────────────────────────────┴────────────────────────────────────────┘
```

| Param type | Holds | Editor |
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

New operations never need a new screen. The dialog is generated from the parameter list.

## Data flow between operations

Order in the stack matters. Besides the image itself, a line can produce a typed value that later lines consume. A producing line shows a down arrow and the type of its output. A consuming line takes that value as an input.

Value types: `Color`, `Point`, `Rect`, `Number`, `String`, `Mask`, `ColorList`.

```
┌─ Stack ──────────────────────────────────────────┬─ Details ──────────────────────────────┐
│ [x] 1  Color from box average  ↓ color     ⚙ ✕   │                                        │
│ [x] 2  Select color range    ↓ mask        ⚙ ✕   │  line 2 takes color from line 1        │
│ [x] 3  Delete selected                     ⚙ ✕   │  line 3 takes mask from line 2         │
│ [x] 4  Resize (percent)                    ⚙ ✕   │                                        │
│>[x] 5  Fill selected                     ⚠ ⚙ ✕   │  line 5 needs a Mask and a Color       │
│ [x] 6  Set format            webp          ⚙ ✕   │  Mask: stale after line 4              │
│ [x] 7  Save                                ⚙ ✕   │  Color: from line 1                    │
│                                                  │                                        │
│  ⚠ 5: mask from line 2 is stale (line 4 resizes) │  Preview skips line 5                  │
└──────────────────────────────────────────────────┴────────────────────────────────────────┘
```

Rules:

1. **Binding.** An input binds to the nearest line above it that produces a value of the right type. The options dialog of the consuming line lets you pick a different producing line instead.
2. **Per image.** In a batch, every producing line is evaluated on each image. "Color from box average" gives each image its own color.
3. **Alert.** A line shows `⚠` when it cannot run: a required input has no producer above it, the bound producer was removed, disabled or moved below, the types no longer match, or a parameter is invalid. Hover the alert for the reason.
4. **Stale masks.** A `Mask` belongs to the image size it was made on. If a line that changes the image size or position (resize, crop, rotate, move, flip, extend canvas) sits between the mask and its consumer, the consumer shows `⚠` ("mask is stale"). Put the selection after the geometry, or rebuild it.
5. **Optional inputs.** Some inputs are optional, such as a `Mask` that limits a color adjustment to a selection. Without a producer, the operation applies to the whole image and no alert is shown.
6. **Alerts and running.** In preview, a line with an alert is skipped and a banner names it. A batch will not start while any enabled line has an alert.
7. **Stable ids.** Bindings are stored by line id, not by position, so reordering keeps them when the types still line up.

A stack can contain several producers of the same type. The nearest one wins unless you pick another.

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

Operations run on one of three backends. The function picks its backend, not the user.

| Backend | Availability | Used for |
| --- | --- | --- |
| Native | always, built into the app | everyday edits, color, filters, text, compositing, common formats |
| ImageMagick | optional, when `magick` is on `PATH` | operations the native engine does not cover (see the catalog) |
| ffmpeg | optional, when `ffmpeg` is on `PATH` | extra input and output formats, video stills, LUTs, some filters |

The engine checks for the binaries once at startup. Operations whose backend is missing stay out of the `[+]` panel. A stack file that uses one shows that line with `⚠` ("needs ffmpeg") instead of failing to load. Nothing optional is ever required to open the app.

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
| Select box | rectangle, ellipse | `Rect` | `Mask` |
| Select transparent | alpha below a threshold | | `Mask` |
| Select by brightness | `Range` | | `Mask` |
| Select by channel | red, green, blue, alpha, hue, saturation; `Range` | | `Mask` |
| Invert selection | | `Mask` | `Mask` |
| Grow selection | pixels, percent of image size | `Mask` | `Mask` |
| Shrink selection | pixels, percent of image size | `Mask` | `Mask` |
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

Mask edit notes:

- **Soften** blurs the mask edge so later operations blend. **Sharpen** pushes partial values to fully selected or fully unselected at the threshold, undoing a soften.
- **Grow** and **Shrink** move the edge outward or inward. **Smooth** rounds jagged edges without moving them far. **Border** keeps a ring of the given width along the edge.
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
| Blur | Gaussian, box, motion, radial | |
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

### Compositing and annotation

| Operation | Variants | Notes |
| --- | --- | --- |
| Add text | `String` param or `String` input | Font, size, color, anchor, offset, outline, shadow. |
| Watermark | image file, tiled | Anchor, scale, opacity, margin. |
| Border | pixels, percent | Solid color. |
| Background | solid, gradient | Fills behind transparency. |
| Gradient overlay | linear, radial | Blend mode and opacity. |
| Blend with image | file | Blend modes: normal, multiply, screen, overlay, and others. |
| Frame | | Border plus padding to an exact size. |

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
| Bridge | In-process FFI to the engine (`flutter_rust_bridge`). No server, no ports, no network. |
| Command line | A thin Rust binary on the same engine: `bedabelizer run --stack web.bdstack --in ~/Pictures/in --out ~/Pictures/out` |

Why this shape:

- **A Rust core** gives native speed, no interpreter to ship, one static binary per platform, and safe parallelism with no GIL.
- **Flutter** gives one UI codebase across all three desktops, with custom canvases for the box, point and curve editors.
- **No localhost service.** An in-process bridge removes the packaging and security problems of a local HTTP server, and previews move memory instead of copying bytes over a socket.
- **The UI is replaceable.** The engine has no UI dependency. If a smaller UI toolkit proves better for download size or startup, the core and command-line tool carry over unchanged. Flutter adds its own runtime to the download, so a pure-Rust UI would be smaller. The Flutter choice trades some size for faster UI development and consistent editors.

Planned native building blocks, subject to benchmarking: the `image` crate family for decoding and encoding, `fast_image_resize` for SIMD resizing, and `rayon` for parallel batches.

The Flutter side owns the window, the stack list, the `[+]` panel, the options dialogs, file dialogs, and progress. It does not implement image operations.

### Preview

The preview for a line is the original image with every enabled line above it, and the line itself, applied. Lines after the selection are not part of the preview.

The engine keeps a cache of the intermediate image after each line, keyed by a hash of the stack up to that line and the source file. Changing a parameter on line 5 recomputes lines 5 onward. Selecting line 3 after viewing line 8 costs nothing. Large images are previewed on a downscaled proxy while you drag a slider and recomputed at full size when you let go.

### Operation registration

An operation is a small Rust module: a spec and a function. The spec declares the id, name, category, backend, parameters, inputs and outputs. The stack, preview, batch runner and UI never special-case an operation. The `[+]` panel and the options dialog are built from the registry.

```rust
// engine/src/ops/geometry/scale_center.rs
use crate::prelude::*;

pub struct ScaleCenter;

impl Operation for ScaleCenter {
    fn spec(&self) -> OpSpec {
        OpSpec::new("scale_center", "Scale from center", Category::Geometry, Backend::Native)
            .param(Param::percent("percent").default(100.0).range(1.0, 1000.0))
    }

    fn run(&self, ctx: &mut Ctx) -> Result<()> {
        let pct = ctx.params.percent("percent")?;
        ctx.image = scale_about(&ctx.image, pct / 100.0, Anchor::Center);
        Ok(())
    }
}

register_operation!(ScaleCenter);
```

This is the intended shape, not a finished API. Operations register at compile time, so adding one means adding a module and rebuilding. A runtime plugin system is not part of the first version.

An operation with inputs or outputs declares them in the spec, and reads and writes them through `ctx`:

```rust
.input(Slot::color("color"))
.output(Slot::mask("mask"))
```

## Batch

Batch mode takes:

- an input directory
- an output directory
- the current stack

Behavior:

- The output directory must not be the input directory, or a folder inside it. The check compares resolved paths.
- The engine walks the input directory, decodes every file whose format it can read, and records files it cannot read as skipped.
- Subfolders are off by default. One toggle includes them and mirrors the source tree into the output directory.
- Files are processed in parallel, one per CPU core by default. The count is a setting.
- Each producing line is evaluated per image.
- A geometry parameter that falls outside a particular image (a crop box larger than the image) is clamped by default. A setting makes it fail that file instead.
- A failed file is recorded with its reason and the run continues.
- The UI shows a count, the current filenames, a cancel button, and, when finished, a report of written, skipped and failed files. The report can be exported as text.
- A dry run lists every output filename and flags collisions without writing anything.
- Batch will not start while any enabled line has an alert.
- Cancel stops cleanly: files already written stay, and no partial file is left behind. Output is written to a temporary name and renamed when complete.

Input files are never modified.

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
├── engine/                  Rust workspace
│   ├── core/                library
│   │   └── src/
│   │       ├── registry.rs      operation specs, discovery
│   │       ├── stack.rs         lines, bindings, alerts, (de)serialization
│   │       ├── preview.rs       apply through the selected line, cache
│   │       ├── batch.rs         directory runner, report
│   │       ├── backends/        native, magick, ffmpeg adapters
│   │       └── ops/             one module per operation, grouped by category
│   ├── cli/                 `bedabelizer` command-line binary
│   └── bridge/              FFI surface used by Flutter
└── app/                     Flutter desktop UI
    └── lib/
        ├── stack/           list, drag reorder, toggles, alerts, [+] and [-]
        ├── catalog/         the [+] panel
        ├── options/         generated dialog and per-type editors
        ├── preview/         preview canvas and on-image editors (box, point)
        └── batch/           directories, progress, report
```

## Building and running

Development uses two toolchains. Rust builds the engine. Flutter builds the desktop window and loads the engine as a library.

You need Rust 1.85 or newer (`rust-toolchain.toml` selects stable, plus clippy and rustfmt) and Flutter with Dart 3.14 or newer. On macOS you also need Xcode. ImageMagick (`magick`) and ffmpeg are optional. When they are on `PATH`, their operations appear in the catalog.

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

### Command line

```
cargo run --manifest-path engine/Cargo.toml -p bedabelizer-cli -- run --stack stack.bdstack --in in/ --out out/
```

`bedabelizer check --stack stack.bdstack` prints alerts. `bedabelizer ops` lists operations.

### Checks

```
cargo test --manifest-path engine/Cargo.toml -p bedabelizer-core --lib
cargo clippy --manifest-path engine/Cargo.toml --workspace --all-targets -- -D warnings
```

From `app/`:

```
flutter analyze
flutter test
```

## Status

The workspace is in place: a Rust workspace at `engine/` (`core`, `cli`, `bridge`) and a Flutter desktop app at `app/`. The engine runs a first batch from the command line. `bedabelizer run --stack <file.bdstack> --in <dir> --out <dir>` reads a folder and applies Resize, Crop, Flip, Set name, Set format, and Save.

The macOS app launches into that same engine in-process. The window has the stack, the operation catalog, a preview, and a batch bar.

The README is the spec for the first version:

- a Rust engine with the stack model, registry, typed data flow, alerts, preview cache and batch runner
- a Flutter shell with the stack, `[+]` panel, options dialogs, preview and batch
- the native operations in the catalog above, including Set name, Set format and Save
- ImageMagick and ffmpeg operations appearing only when those tools are installed
- ffmpeg as a format bridge when present
- a command-line runner for stacks
- an agent interface: a control socket in the app, `bedabelizer app` on the command line, and an MCP server
- `.bdstack` save and load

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
