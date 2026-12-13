# BeDabelizer Task List

Companion to [SPEC.md](SPEC.md). Requirement IDs (FR-, NFR-) refer to the spec. Test layers and the Definition of Done are in SPEC section 8.

How to read a task:

- **Needs**: tasks that must be finished first.
- **Do**: the work.
- **Accept**: observable conditions that must hold. Each is checked by a listed test.
- **Tests**: what to write. "Unit", "Prop", "Golden", "Int" (integration), "Widget", "E2E" and "Bench" match SPEC 8.1.

Status values: `todo`, `doing`, `done`. Update the Status column in the [index](#index) as work lands.

Parallel work: after M1, M2, M4 and M5 can proceed in parallel, as can the UI tracks after M9 defines the bridge. Each task names its file area so agents do not collide.

## Index

| Milestone | Tasks | Status |
| --- | --- | --- |
| M0 Foundation | T-0.1 done; T-0.2 to T-0.3 todo | doing |
| M1 Core types | T-1.1 to T-1.5 | todo |
| M2 Stack model | T-2.1 to T-2.5 | todo |
| M3 Pipeline | T-3.1 to T-3.5 | todo |
| M4 Image I/O and output | T-4.1 to T-4.7 | todo |
| M5 Native operations | T-5.10 done; T-5.1 doing; T-5.2 doing (text still open); T-5.3 doing; T-5.4 doing; T-5.5 doing; T-5.6 doing; T-5.7 doing; T-5.8 doing; T-5.9 todo; T-5.11 done | doing |
| M6 Optional backends | T-6.1 to T-6.5 todo; T-6.6 written, untested; T-6.7 done | todo |
| M7 Batch | T-7.1 to T-7.6 | todo |
| M8 Command line | T-8.1 to T-8.2 | todo |
| M9 Bridge | T-9.1 to T-9.2 | todo |
| M10 Flutter app | T-10.1 to T-10.18 | todo |
| M11 Performance and hardening | T-11.1 to T-11.4 | todo |
| M12 Packaging and release | T-12.1 to T-12.4 | todo |
| M14 Image restoration (AI) | T-14.S1 to T-14.S9, T-14.C1 to C3, T-14.R1 to R3, T-14.A1 to A2, T-14.W1 to W2 | todo (plan only) |

---

## M0 Foundation

### T-0.1 Workspace and CI
- **Status**: done
- **Area**: repo root, `engine/`, `app/`, `.github/`
- **Do**: Create the Cargo workspace (`engine/core`, `engine/cli`, `engine/bridge`) and the Flutter app skeleton. CI matrix for macOS, Windows, Linux running `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `flutter analyze`, `flutter test`.
- **Accept**:
  - A fresh clone builds and tests green on all three platforms in CI.
  - CI has jobs "backends: none" and "backends: magick+ffmpeg installed".
  - `cargo deny` or equivalent checks licenses of dependencies are MIT, Apache-2.0, BSD or similar compatible.
- **Tests**: CI run itself. A placeholder unit test in each crate.

### T-0.2 Fixtures and golden harness
- **Needs**: T-0.1
- **Area**: `engine/tests/`
- **Do**: Create the fixture image set (SPEC 8.2). Write the golden comparison helper with exact and tolerance modes and `UPDATE_GOLDEN=1`. On mismatch, write the actual and diff images to a test output folder.
- **Accept**:
  - Helper reports max and mean channel difference.
  - Without `UPDATE_GOLDEN`, a missing golden file fails the test.
  - All 8 EXIF orientations, 16-bit, CMYK, ICC and alpha fixtures exist and are documented in a fixtures README with their licenses (generated or CC0).
- **Tests**: Unit tests for the helper using synthetic images (identical, off by 1, off by 5, different size).

### T-0.3 Contribution docs
- **Needs**: T-0.1
- **Do**: `CONTRIBUTING.md` (build, test, golden update, adding an operation), issue and PR templates, `AGENTS.md` describing area ownership for parallel work.
- **Accept**: A new contributor can add a trivial operation by following only the docs.
- **Tests**: Dry run by following the doc with a throwaway "Invert" PR.

---

## M1 Core types

### T-1.1 Image type
- **Needs**: T-0.1
- **Area**: `engine/core/src/image/`
- **Do**: `Image` with RGBA 8-bit storage, optional 16-bit and f32 storage, color profile, metadata block, and conversion helpers. Copy-on-write sharing so unchanged images are not copied between lines.
- **Accept**:
  - Conversions 8-bit to 16-bit to 8-bit are lossless.
  - Cloning an `Image` does not copy pixels until mutated (verified by pointer equality test).
  - Premultiplied and straight alpha conversions are inverses within 1 level.
- **Tests**: Unit and Prop for conversions. Unit for COW.

### T-1.2 Parameter types and validation
- **Needs**: T-0.1
- **Area**: `engine/core/src/params/`
- **Do**: Implement the 16 param types (SPEC 5.1) with defaults, ranges, validation, JSON (de)serialization, and display strings.
- **Accept**:
  - Every type rejects out-of-range values with `E_PARAM_INVALID` details naming the key.
  - `Rect` rejects negative width or height. `Range` rejects low greater than high. `Enum` rejects unknown choices.
  - Round trip through JSON is identical.
- **Tests**: Unit per type, Prop for round trip.

### T-1.3 Value types
- **Needs**: T-1.1
- **Do**: `Color`, `Point`, `Rect`, `Number`, `String`, `Mask` (8-bit, with the size it was built at), `ColorList`.
- **Accept**: `Mask` records width and height. Operations can check staleness by comparing. Colors carry RGBA and convert to and from hex.
- **Tests**: Unit.

### T-1.4 Operation spec and registry
- **Needs**: T-1.2, T-1.3
- **Do**: `OpSpec`, `Operation` trait, `register_operation!` macro, registry listing by category and family, backend availability filter.
- **Accept**:
  - Duplicate ids fail at test time.
  - Registry lists variants grouped by family.
  - A spec with a parameter default that fails its own validation fails the spec test.
  - Listing excludes operations whose backend is unavailable (FR-OP-5).
- **Tests**: Unit. A "spec lint" test iterating every registered op (the template item 1 in SPEC 8.3).

### T-1.5 Errors and settings
- **Needs**: T-0.1
- **Do**: Error and alert code enums (SPEC 5.6, FR-FLOW), `Settings` struct with defaults from SPEC.
- **Accept**: Every code has a stable string and a human message. Settings serialize to JSON and ignore unknown keys.
- **Tests**: Unit.

---

## M2 Stack model

### T-2.1 Stack editing
- **Needs**: T-1.4
- **Area**: `engine/core/src/stack/`
- **Do**: `Stack` with insert-below-selection, remove-selected, remove-by-id, move, set-enabled, set-params, set-binding, and selection rules.
- **Accept**: FR-STK-1 to FR-STK-5 and FR-STK-8 hold. Selection after each edit follows the spec.
- **Tests**: Unit with a table of (stack, action, expected stack and selection). Prop: random edit sequences never produce duplicate ids.

### T-2.2 Undo and redo
- **Needs**: T-2.1
- **Do**: Command history over stack edits.
- **Accept**:
  - FR-STK-6 holds. Undo then redo is the identity.
  - A new edit after undo discards the redo branch.
  - Selection changes are not recorded.
- **Tests**: Prop: apply random edits, undo all, equals the initial stack; redo all, equals the final stack.

### T-2.3 Binding resolution and alerts
- **Needs**: T-2.1
- **Do**: Implement SPEC 5.4 and all FR-FLOW alerts. Output is a list of `Alert { line_id, code, message, details }`, deterministic order (FR-FLOW-13).
- **Accept**:
  - Each alert code has at least three tests: raised, not raised on the near-miss, cleared after fix.
  - Moving the producer below the consumer raises `E_BINDING_BROKEN` for explicit bindings and rebinds or raises `E_NO_PRODUCER` for implicit ones.
  - Disabling a producer rebinds consumers to the next producer above, or raises `E_NO_PRODUCER`.
  - `E_MASK_STALE` is raised for every `changes_geometry` operation placed between and is not raised for operations that keep geometry.
  - The example stacks in README (data-flow mockup) produce exactly the shown alert.
- **Tests**: Unit tables. Prop: alerts are a pure function of the stack (same stack, same alerts).

### T-2.4 Stack file read and write
- **Needs**: T-2.3
- **Do**: `.bdstack` (SPEC 7). JSON Schema file. Version migration framework with an empty v1 migration. Preserve unknown fields.
- **Accept**: FR-FILE-1 to FR-FILE-6.
- **Tests**: Unit with fixtures: valid, minimal, unknown fn, unknown field, future version, malformed JSON, huge file. Prop: serialize then parse is the identity. Fuzz: the parser never panics. CI validates fixtures against the schema.

### T-2.5 Stack canonical form
- **Needs**: T-2.3
- **Do**: Canonical hashing used by the cache (SPEC 5.5).
- **Accept**: Changing a line id or note leaves the hash unchanged. Changing a parameter, enabled flag or resolved binding changes it. Inserting a disabled line leaves hashes of earlier prefixes unchanged.
- **Tests**: Unit, Prop.

---

## M3 Pipeline

### T-3.1 Executor
- **Needs**: T-2.3, T-1.1
- **Area**: `engine/core/src/pipeline/`
- **Do**: Run lines in order up to a target line. Skip disabled lines and lines with alerts, passing values between lines per the bindings, per-line timing.
- **Accept**:
  - FR-PRV-1 holds.
  - Values from producers reach consumers, and `Skip if` ends the run.
  - A panic in one operation is caught and turned into an error for that file or preview, not a crash.
- **Tests**: Unit with test-only operations. Int with real operations once available.

### T-3.2 Output state
- **Needs**: T-3.1
- **Do**: Carry Set name and Set format state to Save (FR-OUT-1, 2, 5), including counters.
- **Accept**: A Save before a Set name is unaffected by it. Two Saves with different Set format lines each use their own.
- **Tests**: Unit.

### T-3.3 Preview cache
- **Needs**: T-2.5, T-3.1
- **Do**: LRU cache with a memory cap (FR-PRV-2, 3, 6).
- **Accept**:
  - Editing line K recomputes only K and later lines (instrumented counter in test).
  - Selecting an earlier line is served from cache with no operation calls.
  - Total cached bytes stay under the cap.
- **Tests**: Unit with counters, Prop: result equals uncached run.

### T-3.4 Cancellation
- **Needs**: T-3.1
- **Do**: Cooperative cancel token checked between lines and inside long operations (loops over rows or tiles), and propagated to subprocess backends.
- **Accept**: Cancel returns `E_CANCELLED` within 100 ms for a 50 MP blur on a test machine (Bench-guarded, relaxed in CI). A newer preview request cancels an older one (FR-PRV-5).
- **Tests**: Unit with a slow test operation. Int with real operation.

### T-3.5 Proxy rendering
- **Needs**: T-3.3
- **Do**: Render at a proxy size for interactive edits, then at full size (FR-PRV-4). Operations with pixel-based parameters scale the parameters for the proxy.
- **Accept**: Proxy result is within a documented tolerance of a downscaled full result for each geometric and filter operation. Percent-based parameters need no scaling.
- **Tests**: Golden-style comparisons proxy vs full per operation family.

---

## M4 Image I/O and output

### T-4.1 Native decode and encode
- **Needs**: T-1.1
- **Area**: `engine/core/src/io/`
- **Do**: Read and write the FR-FMT-1 formats with format sniffing (FR-FMT-7).
- **Accept**:
  - Every format round trips a fixture within the format's loss (lossless formats are exact).
  - Wrong extension with right content decodes.
  - Truncated files return `E_DECODE`, not a panic.
- **Tests**: Golden and Unit per format. Fuzz decoder wrappers.

### T-4.2 Orientation, profiles and metadata
- **Needs**: T-4.1
- **Do**: Apply EXIF orientation on load, keep and write ICC and EXIF, strip options, convert to sRGB on request.
- **Accept**:
  - All 8 orientation fixtures decode to the same upright image.
  - Kept EXIF has orientation reset to 1 (FR-OUT-9).
  - ICC survives a PNG and JPEG round trip.
- **Tests**: Golden, Unit.

### T-4.3 Set name
- **Needs**: T-1.4
- **Do**: Operation and filename assembly (FR-OUT-3, 4).
- **Accept**:
  - README example gives `web-photo-final-1.webp` and `web-photo-final-2.webp`.
  - Padding 3 gives `001`. Start 10, step 5 gives 10, 15, 20. Numbers wider than the padding are not truncated.
  - Illegal filename characters (`/ \ : * ? " < > |`, control characters, leading dots only, trailing spaces and dots on Windows) are replaced with `_`, and reserved Windows names (`CON`, `NUL`, and so on) get a trailing `_`.
  - Names over 255 bytes are shortened by trimming the base name, keeping the extension.
  - A `String` input replaces the base when Rename is empty.
- **Tests**: Unit table of 30 or more cases. Prop: output never contains illegal characters and never exceeds limits. Fuzz.

### T-4.4 Set format
- **Needs**: T-4.1
- **Do**: Operation with per-format options (README table) and validation of options against the chosen format.
- **Accept**: Options that do not apply to the chosen format are ignored in the encoder and hidden in the dialog. Quality 1 and 100 both encode. Lossless WebP of a fixture decodes to the identical pixels.
- **Tests**: Unit, Golden (sizes monotonic with quality for JPEG), Int.

### T-4.5 Save
- **Needs**: T-3.2, T-4.3, T-4.4
- **Do**: Atomic write, if-exists policy, metadata policy, flatten for formats without alpha, folder creation.
- **Accept**: FR-OUT-6 to FR-OUT-10. A simulated failure mid-write leaves no file with the final name and no leftover temp file. Writing into a read-only folder gives `E_IO` for that file.
- **Tests**: Int on temp directories, including simulated failures with a failing writer.

### T-4.6 Safety limits
- **Needs**: T-4.1
- **Do**: Pixel count cap (default 500 MP), dimension sanity, memory-bounded decoding, timeouts.
- **Accept**: A 60000×60000 PNG header (decompression bomb fixture) fails with `E_TOO_LARGE` in under 1 s and under 100 MB of extra memory.
- **Tests**: Int with generated bomb fixtures, Bench memory check.

### T-4.7 Path and filename safety
- **Needs**: T-4.5
- **Do**: Resolve real paths, reject output inside input (FR-BAT-1), reject writes outside the output directory (for example `..` in a Set name), Windows long path support.
- **Accept**: A Rename of `../evil` stays within the output directory. A symlink loop in the input does not hang discovery. Unicode and space paths work on all platforms (NFR-11).
- **Tests**: Int on temp dirs. Windows-only and Unix-only cases gated by `cfg`.

---

## M5 Native operations

Every operation task follows the template in SPEC 8.3 and the rules in SPEC section 6. In the tables, "Accept" lists additions to the template. Ids use `_px`, `_pct` and similar suffixes for variants.

### T-5.1 Geometry (Needs: T-1.4, T-3.1)
- **Status**: doing. Every geometry id is registered. Cargo tests cover the four resampling filters on a flat field, Lanczos on a checkerboard, aspect-preserving resize modes, the out-of-bounds clamp and fail matrix, all eight orientation tags, expand-size at 45 degrees, mirror symmetry, and a clamped corner radius.

| Operation (ids) | Accept |
| --- | --- |
| Auto-orient (`auto_orient`) | Same result as load-time orientation for all 8 fixtures. Idempotent. |
| Resize (`resize_px`, `resize_pct`, `resize_fit`, `resize_fill`, `resize_width`, `resize_height`, `resize_long`, `resize_short`) | Output size formulas per SPEC 6, minimum 1 px, aspect ratio within 1 px of source for fit, fill, width, height, long, short. Four resampling filters each have a golden. Downscaling a checkerboard with Lanczos shows no aliasing beyond tolerance. |
| Scale from anchor (`scale_tl`, `scale_t`, `scale_tr`, `scale_l`, `scale_c`, `scale_r`, `scale_bl`, `scale_b`, `scale_br`) | Canvas size unchanged. The anchor pixel position is invariant within 1 px. 100 percent is identity. Every pixel scales by the same amount, including the edge and corner pixels, and an even canvas scales evenly around its middle. Marked `changes_geometry`. |
| Crop (`crop_px`, `crop_pct`, `crop_aspect`, `crop_rect`, `crop_content`) | Output size equals the box after clamping. `crop_pct` never yields zero size. `crop_rect` takes a `Rect` input and alerts without one. `crop_content` removes transparent or uniform margins and returns the content bounds as a `Rect` output. Out-of-bounds follows FR-OP-8. |
| Extend canvas (`extend_px`, `extend_pct`, `extend_size`, `extend_aspect`) | New area filled with the color. Original pixels at the expected offset. Result size per variant. |
| Move (`move_px`, `move_pct`, `move_point`) | Content shifted exactly. Uncovered area transparent. Move by 0 is identity. |
| Flip (`flip_h`, `flip_v`) | Lossless. Applying twice is identity (Prop). |
| Rotate (`rot_90cw`, `rot_90ccw`, `rot_180`, `rot_any_expand`, `rot_any_keep`) | 90 and 180 are exact and four 90s are identity. Expand size matches the bounding-box formula within 1 px. 0 degrees is identity. Angle sign convention documented and golden-tested. |
| Shear (`shear_h`, `shear_v`) | Zero shear is identity. Size per formula. |
| Perspective (`perspective`) | Four identity points give identity. Degenerate point sets raise `E_PARAM_INVALID`. |
| Trim borders (`trim_uniform`, `trim_alpha`) | Tolerance 0 trims exact matches only. A fully uniform image trims to 1×1 and warns, not crashes. |
| Mirror (`mirror_lr`, `mirror_tb`) | Result is symmetric (test checks pixel equality). |
| Tile (`tile`) | Size equals grid times source. |
| Round corners (`round_px`, `round_pct`, `round_circle`, `round_ellipse`) | Corner pixels transparent, center unchanged, anti-aliased edge. Radius larger than half the side is clamped. |

### T-5.2 Values (Needs: T-1.3, T-5.1 for rect helpers)

- **Status**: doing. Every value id, including `text`, is registered. Box averages use linear light, a missing metadata field returns an empty string and a warning, and date patterns use a strftime subset. `crop_content` reports its rect.

| Operation (ids) | Accept |
| --- | --- |
| Color from coordinate (`color_at_point`, `color_at_input`) | Returns the pixel at the point, clamped. Alerts if the input variant has no `Point`. |
| Color preset (`color_preset`) | Hex and named swatches. Invalid hex raises `E_PARAM_INVALID`. |
| Layer position (`create_layer.position`, T-6.9) | `position` is `above` (default) or `behind`. A missing setting means `above`, so older stacks are unchanged. A layer behind the background shows through its transparent pixels and never covers its opaque ones. Several layers behind stack in creation order and stay under the background. Operations edit the active layer wherever it is. |
| Alpha backdrop (`alpha_backdrop`, T-6.10) | A stack-level opaque color, with any alpha ignored. Setting it is one undoable edit, and setting the same color is not an edit. Undoing New or Open stack brings it back. Save image and a batch Save flatten a format with no alpha onto it: a color typed on Set format, a color set above, or Override set color wins, then the backdrop, then white. |
| Set color (`override_color`, T-6.8) | Every operation with a `color` or `background` setting takes an optional `color` input and an `override_color` switch (default off). With a color above and the switch off, the input replaces the setting. With the switch on, or no color above, the setting is used and no alert is raised. `select_color_range`, `fill_selected_color` and `awb_point` have a color setting and work with no color above. A color is never used up: every line below a color line gets it until a later color line replaces it, whether or not a line between used it. |
| Color from box average (`color_box_avg_rect`, `color_box_avg_input`) | Linear-light mean per SPEC 6. A uniform box returns its color exactly. A black and white half box returns sRGB 188 (linear 0.5). |
| Color from palette (`color_palette_dominant`, `color_palette_nth`, `color_palette_darkest`, `color_palette_lightest`) | Deterministic on the same image. Dominant of a two-color image with 70/30 split is the 70 color. |
| Colors from palette (`palette_extract`) | Returns exactly N colors or fewer if the image has fewer. |
| Point, Rect (`point`, `rect`) | Values equal parameters, clamped lazily to the image at use. |
| Rect from content bounds (`rect_content`), from mask (`rect_mask`) | Bounds are tight (no row or column of content outside). Empty mask raises a defined result (empty rect plus warning). |
| Number (`number`), Image size (`image_width`, `image_height`, `image_aspect`, `image_mp`), Average brightness (`avg_brightness`) | Values exact for fixtures. |
| Text (`text`), Original filename (`name_with_ext`, `name_no_ext`), Read metadata (`meta_field`), Date taken (`date_taken`) | Missing metadata returns an empty string and sets a warning (not an alert). Date patterns follow strftime. |

### T-5.3 Selection (Needs: T-1.3, T-5.2)

- **Status**: doing. The selection ids are registered. HSV hue wraps, an ellipse stays within 1 percent of its area, brightness edges are inclusive, invert twice restores the mask, smooth fills a one-pixel hole, specks at the size limit are removed, and a tie for the largest region keeps the first in scan order.

| Operation (ids) | Accept |
| --- | --- |
| Select color range (`select_color_range`) | Rules in SPEC 6. Tolerance 0 selects exact only. Max tolerance selects all. RGB, HSV and Lab each have a golden. Contiguous mode does not select disconnected regions. Hue wraparound (red) handled in HSV. |
| Select box (`select_rect`, `select_ellipse`) | Mask area matches the geometric area within 1 percent. Requires a `Rect`. |
| Select transparent (`select_transparent`), by brightness (`select_brightness`), by channel (`select_channel`) | Threshold edges inclusive and documented. |
| Invert (`sel_invert`) | Applying twice is identity. |
| Grow, Shrink (`sel_grow_px`, `sel_grow_pct`, `sel_shrink_px`, `sel_shrink_pct`) | Euclidean distance. Grow of a single pixel by r is a disc of radius r. Rules in SPEC 6. |
| Soften, Sharpen (`sel_soften`, `sel_sharpen`) | SPEC 6 round trip rule. |
| Smooth (`sel_smooth`), Border (`sel_border`) | Border of a filled square has the ring width asked, and zero interior. |
| Fill holes (`sel_fill_holes`), Remove specks (`sel_remove_specks`), Keep largest (`sel_keep_largest`) | Threshold semantics exact. Connectivity 4 is documented. A tie for largest keeps the first in scan order. |
| Selection opacity (`sel_opacity`) | Mask values scaled, 100 percent is identity, 0 empties. |
| Scale selection (`sel_scale`) | Canvas size stays the same. 100 percent is identity. Above 100 enlarges around the anchor and below 100 shrinks toward it. Default anchor is the selected bounds. Nearest sampling, matching Scale. An even-width selection stays centered at 200, 300 and 50 percent. |
| Combine (`sel_union`, `sel_intersect`, `sel_subtract`) | Set algebra laws hold (Prop): union commutative, intersect commutative, `A - A` is empty. Different mask sizes raise `E_MASK_STALE`. |
| Delete selected (`delete_selected`), Fill selected (`fill_selected_color`, `fill_selected_gradient`) | SPEC 6 formulas. A half mask gives half alpha or half blend. Missing mask alerts. |
| Mask to alpha (`mask_to_alpha`), Show selection (`show_selection`) | Alpha equals the mask. Overlay is visibly distinct and documented. |

### T-5.4 Color and tone (Needs: T-1.1)

- **Status**: doing. Native color and tone ids are registered, including a CMYK mode that reports ImageMagick as required. Every one of them blends a half mask halfway between the original and the full result. Equalize and auto contrast stretch the used range. Posterize at 256 levels is unchanged. LUT files stay with ffmpeg.

| Operation (ids) | Accept |
| --- | --- |
| Brightness and contrast, Exposure, Gamma, Levels, Curves | Identity parameters give identity. Exposure of +1 stop doubles linear light (golden). Levels and Curves clamp. Curves interpolation is monotone for monotone points. |
| Hue shift, Saturation, Vibrance, Temperature and tint | Zero is identity. Hue shift of 360 is identity. Saturation 0 equals grayscale. |
| Grayscale (`gray_luma`, `gray_avg`, `gray_weights`) | Luma uses Rec. 709 in linear light. Gray input is unchanged. |
| Sepia, Invert (`invert_all`, `invert_color`), Threshold, Posterize, Solarize | Invert twice is identity. Invert color leaves alpha. Posterize with 256 levels is identity. Threshold output has two values only. |
| Equalize, Auto contrast, Auto white balance (`awb_gray_world`, `awb_point`) | Output histogram stretches per definition. Gray-world on a neutral gray image is identity. |
| Colorize, Duotone, Channel mixer, Swap channels, Extract channel | Mixer identity matrix is identity. Swap twice is identity. Extract alpha of opaque is white. |
| Replace color | Tolerance 0 replaces exact matches. Alpha preserved. |
| Reduce colors, Dither (`dither_fs`, `dither_ordered`, `dither_bayer`) | At most N colors in output. Same input, same output (deterministic). |
| Color mode, Convert color profile | Round trip RGB to gray to RGB gives gray image. sRGB to Display P3 to sRGB within tolerance. CMYK needs ImageMagick and alerts otherwise. |
| Opacity, Flatten alpha | Opacity 100 is identity. Flatten leaves alpha 255 everywhere. |

All of these accept the optional `Mask` input and pass the "no mask" and "half mask" tests.

### T-5.5 Filters and effects (Needs: T-1.1)

- **Status**: doing. Native filter ids are registered. ImageMagick and ffmpeg variants (oil paint, charcoal, wave, swirl, deband, wavelet, `hqdn3d`) stay out. A fixed-radius Gaussian or box blur stays under 12 times the cost when the image has four times the pixels.

| Operation (ids) | Accept |
| --- | --- |
| Blur (`blur_gauss`, `blur_gauss_pct`, `blur_box`, `blur_motion`, `blur_radial`) | Radius 0 is identity. `blur_gauss_pct` takes its radius as a percent of the shorter side, so it equals `blur_gauss` at that many pixels. A single white pixel spreads to a symmetric kernel summing to the original value within 1 level. Border handling is edge-clamped and documented. Time is linear in image size. |
| Sharpen (`sharpen_simple`, `sharpen_unsharp`) | Amount 0 is identity. A flat image is unchanged. |
| Denoise (`denoise_median`, `denoise_bilateral`) | Median removes isolated single-pixel noise on a fixture. |
| Despeckle, Edge detect (`edge_sobel`, `edge_laplacian`), Emboss, Pixelate | Flat image gives zero edges. Pixelate output has constant blocks of the requested size. |
| Add noise (`noise_uniform`, `noise_gauss`, `noise_sp`) | Seeded and deterministic. Mean of Gaussian noise is within 1 level of the original over a large flat fixture. |
| Vignette, Dilate and erode, Drop shadow, Glow | Dilate then erode of a large solid shape preserves its center. Shadow offset and blur match parameters. |

### T-5.11 Features: find, mark, extract (Needs: T-1.3, T-5.3)

- **Status**: done. Native ops use `imageproc` (no default features). Value kinds `PointList`, `LineList`, `RectList`. The preview reply carries `marks` for the shown line and the window draws them.

| Operation (ids) | Accept |
| --- | --- |
| Canny (`edge_canny`) | A vertical step gives edges only next to the step. Alpha is kept. |
| Threshold (`threshold_otsu`, `threshold_adaptive`) | Two tones split into black and white. Invert swaps them. |
| Morphology (`morph_open`, `morph_close`, `morph_gradient`, `morph_tophat`, `morph_blackhat`) | Radius 0 is identity. Opening removes a speck smaller than the radius and keeps a larger square. Top hat keeps the speck only. |
| Find corners (`find_corners`) | The four corners of a square are found within 2 px, no two closer than the spacing. |
| Find straight lines (`find_lines`) | A horizontal bar gives one horizontal line across the image. |
| Find regions (`find_regions`) | Boxes are exact, largest first, smaller than the area limit dropped. A blank image gives an empty list, no `largest`, and a warning. |
| Find image (`find_template`) | A crop of a textured image is found at its exact position, and at half the position on a half-size proxy. A flat image gives nothing and a warning. |
| Mark (`mark_points`, `mark_lines`, `mark_boxes`), Select boxes (`select_boxes`) | Box borders are painted inside the box. A half-transparent color blends. Grow widens the mask by the given pixels. |

### T-5.6 Compositing and annotation (Needs: T-1.1, T-5.1)

- **Status**: doing. Native compositing ids are registered. Text uses the bundled bitmap font, or an installed Arial or DejaVu file, with no network fetch. A missing glyph is skipped and warned.

| Operation (ids) | Accept |
| --- | --- |
| Add text (`add_text`) | Renders bundled default font and system fonts. Position by anchor and offset. Unicode (including right-to-left and emoji fallback) renders without missing-glyph boxes for the bundled font's coverage and records a warning otherwise. Text color, outline and shadow have goldens. Font files are located without a network call. |
| Watermark (`watermark_image`, `watermark_tiled`) | Opacity 0 is identity, 100 is plain overlay. Anchor and margin per parameters. Missing file raises `E_FILE_MISSING`. |
| Border (`border_px`, `border_pct`), Background (`bg_solid`, `bg_gradient`), Frame | Output sizes per formula. Background affects only transparent pixels. |
| Gradient overlay (`grad_linear`, `grad_radial`), Blend with image (`blend_*`) | Blend mode formulas match reference values for a 4-pixel test table (normal, multiply, screen, overlay, darken, lighten, add, difference). |

### T-5.7 Metadata (Needs: T-4.2)

- **Status**: doing. Strip, DPI, profile, and field operations are registered. GPS is removed by clearing its pointer so the other EXIF tags stay. DPI and fields are written into EXIF and read back from the encoded file.

| Operation | Accept |
| --- | --- |
| Strip metadata (`strip_all`, `strip_gps`, `strip_exif`) | Written file has no matching tags (checked by reading back). Other tags survive for the partial variants. |
| Set DPI | Pixels unchanged, density tag written and read back. |
| Embed color profile | ICC present in the output. |
| Set metadata field | Field present on read back. Accepts a `String` input. |

### T-5.8 Flow control (Needs: T-3.1)

- **Status**: doing. Skip rules end the run for that file, later lines do not run, and the batch report uses `skipped_by_rule`. A note does not change pixels or later preview hashes.

| Operation | Accept |
| --- | --- |
| Skip if (`skip_wider`, `skip_narrower`, `skip_taller`, `skip_shorter`, `skip_landscape`, `skip_portrait`, `skip_square`, `skip_format`, `skip_size_over`, `skip_has_alpha`, `skip_name_matches`) | Boundary values: wider than 100 on a 100 px image does not skip, on 101 px it does. Lines after it do not run (counter test). The report shows `skipped_by_rule` with the rule. Name matching uses glob patterns and is case-insensitive on macOS and Windows. |
| Note (`note`) | Has no effect on pixels, hash of later prefixes unchanged. |

### T-5.9 Operation documentation
- **Needs**: all of M5 progress
- **Do**: Generate `docs/operations/*.md` from the registry (name, id, parameters with ranges, inputs, outputs, backend, behavior notes).
- **Accept**: CI fails if an operation lacks a description or if generated docs are out of date.
- **Tests**: CI check.

### T-5.10 Operation conformance suite
- **Status**: done
- **Needs**: T-1.4
- **Do**: A test that iterates the whole registry and runs the SPEC 8.3 template items 1, 3 and 7 automatically, so a new operation is tested by default.
- **Accept**: Adding an operation with a panic on a 1×1 image fails CI without the author writing that test.
- **Tests**: The suite itself, plus a deliberately broken test-only operation that must be caught.

---

## M6 Optional backends

### T-6.1 Detection and capability report
- **Needs**: T-1.5
- **Do**: Find `magick` and `ffmpeg` on `PATH` or by settings, run version probes, probe supported formats and filters (FR-FMT-4, R-4).
- **Accept**: With neither installed the report says so, and nothing errors. Version parsing handles ImageMagick 6 (`convert`) and 7 (`magick`) strings if 6 is supported, otherwise rejects with a clear reason.
- **Tests**: Unit with fake executables on a temporary `PATH`. Int in the "both installed" CI job.

### T-6.2 Subprocess runner
- **Needs**: T-6.1
- **Do**: Safe invocation (FR-FMT-5, 6): argument vectors, temp directory per run, timeout, kill on cancel, stderr capture, cleanup of temp files on every exit path.
- **Accept**: A path containing spaces, quotes, `;`, `$()` and Unicode passes through unharmed. Timeout returns `E_BACKEND_TIMEOUT` and leaves no process running. Cancel kills the child.
- **Tests**: Int with a sleeping fake executable and hostile filename fixtures.

### T-6.3 ffmpeg format bridge
- **Needs**: T-6.2, T-4.1
- **Do**: Decode unsupported inputs to an intermediate image, and encode unsupported outputs from one (FR-FMT-2). Register bridged formats into discovery and Set format only when probes pass (R-4, R-5).
- **Accept**: With ffmpeg present, a HEIC or JPEG XL fixture (if the installed build supports it) decodes. Without ffmpeg, those files are reported `skipped_unreadable` with a reason that names ffmpeg. A video fixture yields its first frame.
- **Tests**: Int in the "both" CI job, Int in the "none" job. Tests skip with a visible message when a codec is not in the installed build.

### T-6.4 ImageMagick operations
- **Needs**: T-6.2
- **Do**: Deskew, Liquid rescale (px and pct), Oil paint, Charcoal, Wave and swirl, extra morphology kernels, CMYK color mode, wavelet denoise, and magick-only formats.
- **Accept**: Each is hidden when `magick` is missing, present with correct needs and gives when it exists, and passes the SPEC 8.3 template using tolerant goldens (versions differ). Output is deterministic on the same installed version.
- **Tests**: Int in the "both" job. Spec tests in both jobs.

### T-6.5 ffmpeg operations
- **Needs**: T-6.2
- **Do**: Extract frame (time and frame-number variants), Apply LUT (`.cube`), Deband, `hqdn3d` denoise, palette-optimized GIF encoding option.
- **Accept**: Same availability rule as T-6.4. Extract frame at time 0 equals the first frame. A LUT that is identity leaves pixels within tolerance. Invalid LUT file raises `E_FILE_MISSING` or `E_BACKEND_FAILED` with ffmpeg's message.
- **Tests**: Int in the "both" job.

### T-6.6 OpenCV operations
- **Needs**: T-5.11
- **Status**: written, not built here (no OpenCV on the development machine). Behind the `opencv` cargo feature in core, bridge, cli and mcp.
- **Do**: `cv_orb_keypoints`, `cv_match_features`, `cv_detect_faces`, `cv_inpaint`, `cv_clahe`, `cv_grabcut`, all with backend `opencv`.
- **Accept**: Without the feature, the ops are hidden from the catalog and a stack that uses one alerts `E_BACKEND_MISSING` with a message naming `--features opencv` (tested). With it, each finds or changes what its name says on a fixture, and passes the conformance template.
- **Tests**: Unit without the feature. Int in a CI job with OpenCV installed (not set up yet).

### T-6.7 Downloadable components and background removal
- **Needs**: T-5.3
- **Status**: done (CPU path). Core ML untested.
- **Do**: A Settings panel lists optional components with license, size and Download or Remove. ONNX Runtime 1.31.1 (this platform's library, taken from Microsoft's NuGet package with HTTP ranges) and the BiRefNet Lite and BiRefNet ONNX models (pinned Hugging Face revisions). `select_subject` and `remove_background` (backend `onnx`) run BiRefNet at 1024 × 1024 and scale the mask back. `bedabelizer components` does the same from the command line.
- **Accept**: Nothing downloads without license acceptance (tested in core, bridge and app). Every file matches its pinned SHA-256 or is not installed. A remote zip entry is found and inflated from ranges (tested on a built zip). Without the components the AI operations are hidden and alert. With them, a dark square on white is the subject (opt-in test, `BEDABELIZER_TEST_MODELS`), and a batch writes a cut-out PNG.
- **Tests**: Unit and widget tests without downloads. Opt-in model test.
- **Added**: BEN3 (`ben3.onnx`, Hugging Face revision 65375e5, SHA-256 a8aee342…, 431,727,379 bytes) as a third model choice `ben3` for Select subject and Remove background. Auto never picks it. The licence prompt shows BEN3's statement and Meta's DINOv3 License. The graph normalises inside; the engine feeds [0, 1] pixels, takes the best-ranked of three masks. Examples `ben3-cutout.bdstack` and `lite-cutout.bdstack`.

---

## M7 Batch

### T-7.1 Discovery
- **Needs**: T-4.1, T-4.7
- **Do**: Walk the input directory (optionally recursive), sniff formats, natural-sort paths (FR-BAT-2, 3, 11), ignore hidden and system files by default.
- **Accept**: Order is deterministic across platforms. `img2.png` sorts before `img10.png`. Symlink loops do not hang. Unreadable files are listed with a reason.
- **Tests**: Int on generated trees, Prop on sorting.

### T-7.2 Runner
- **Needs**: T-7.1, T-3.2, T-4.5
- **Do**: Parallel worker pool (FR-BAT-4), per-file isolation, per-file error capture (FR-BAT-5, 6), progress events (FR-BAT-12).
- **Accept**:
  - Results are identical for `--jobs 1` and `--jobs 8` (bytes of every output file equal).
  - A panic or error in one file does not stop the others.
  - Counter numbers are assigned by discovery order (FR-BAT-11).
  - Memory bound NFR-4 holds on the 100 MP fixture test.
- **Tests**: Int, Prop (any permutation of scheduling gives the same output), Bench.

### T-7.3 Collisions and dry run
- **Needs**: T-7.2
- **Do**: Pre-compute output names, detect collisions among sources and existing files, apply the if-exists policy, implement dry run (FR-BAT-8).
- **Accept**: `a.png` and `a.jpg` to webp with "skip" writes `a.webp` once and reports the second as skipped. "Add a number" gives `a-2.webp`. A dry run writes nothing, and its reported names equal those of the real run.
- **Tests**: Int. Property: the dry run output names equal real run names for random trees.

### T-7.4 Report
- **Needs**: T-7.2
- **Do**: Report data model, text and JSON exporters (FR-BAT-9).
- **Accept**: Counts add up (written + skipped + failed equals total). JSON validates against a schema. Text report is readable and lists failures first.
- **Tests**: Unit, snapshot tests.

### T-7.5 Cancel and atomicity
- **Needs**: T-7.2, T-3.4
- **Do**: Cancel handling (FR-BAT-7), crash-safe cleanup of temp files, start-up sweep of stale temp files in the output directory.
- **Accept**: Cancelling mid-run leaves only complete output files. Killing the process mid-run leaves no file with a final name that is incomplete.
- **Tests**: Int with a kill test (spawn CLI, terminate, inspect folder).

### T-7.6 Run preconditions
- **Needs**: T-2.3, T-7.1
- **Do**: Refuse to start with alerts, nested or equal directories, no `Save` in the stack (warning), nonexistent input.
- **Accept**: Each refusal returns a distinct, tested error and message. A stack with no Save is allowed only after an explicit confirm flag (CLI `--allow-no-save`), because it writes nothing.
- **Tests**: Unit, Int.

---

## M8 Command line

### T-8.1 CLI commands
- **Needs**: T-7.2, T-3.3, T-6.1
- **Do**: Implement FR-CLI-1 to FR-CLI-5.
- **Accept**: Exit codes per FR-CLI-5. `--help` documents every flag. JSON output is stable and schema-validated. `check` on the README alert example exits 2 and prints the alert.
- **Tests**: Process-level tests (`assert_cmd`), snapshot of `--help`.

### T-8.2 CLI performance and parity
- **Needs**: T-8.1
- **Do**: Verify the CLI and app produce identical output for the same stack.
- **Accept**: A suite of 10 sample stacks produces byte-identical outputs through the CLI and through the bridge.
- **Tests**: Int.

---

## M9 Bridge

### T-9.1 Bridge API
- **Needs**: T-3.3, T-7.2, T-2.4
- **Area**: `engine/bridge/`
- **Do**: Expose to Dart (via `flutter_rust_bridge`):
  - registry listing with specs and availability
  - stack session handle with all edit commands, undo and redo, alerts, selection
  - preview request (line, quality), returns image and values and timings
  - cancellable requests
  - sampling (color at point on the preview image) for the eyedropper
  - batch start, progress stream, cancel, report
  - stack file load and save
  - settings, capability report
- **Accept**:
  - Every call maps engine errors to typed Dart exceptions.
  - Preview images transfer without an extra full copy (documented, measured).
  - Dropping a session handle frees engine memory (test with a counter).
  - No call blocks the Dart UI isolate.
- **Tests**: Rust-side unit tests for each call, Dart integration tests against the real library.

### T-9.2 Bridge contract test
- **Needs**: T-9.1
- **Do**: Generate bindings in CI and fail on drift.
- **Accept**: Changing a Rust API without regenerating bindings fails CI.
- **Tests**: CI check.

---

## M10 Flutter app

Widget tests accompany every UI task. E2E flows from SPEC 8.4 are listed at the end of each track.

### T-10.1 App shell
- **Needs**: T-9.1
- **Do**: Window with stack pane, preview pane, batch bar (FR-UI-1), theme following OS (FR-UI-11), error banner, app state management.
- **Accept**: Layout adapts down to 900×600. Panes are resizable by drag.
- **Tests**: Widget, golden screenshots for light and dark.

### T-10.2 Stack list
- **Needs**: T-10.1
- **Do**: Line rows with the elements of FR-UI-2, selection, enable checkbox, summary text, empty-state hint.
- **Accept**: The README main mockup renders as designed. Up and down keys move selection.
- **Tests**: Widget.

### T-10.3 Add, remove, trash
- **Needs**: T-10.2
- **Do**: `[+]`, `[-]`, trash icon with FR-STK-1 to FR-STK-3 selection rules.
- **Accept**: A table-driven widget test matches the engine's selection results for the same actions.
- **Tests**: Widget, E2E-1.

### T-10.4 Drag reorder
- **Needs**: T-10.2
- **Do**: Drag handle, drop indicator, Esc cancel, keeps selection (FR-UI-8).
- **Accept**: Drag within 10 lines works with the mouse and with accessible "move up" and "move down" actions. The preview updates after the drop, not during the drag.
- **Tests**: Widget, E2E-2 (alert after reorder), E2E-10.

### T-10.5 Undo, redo, keyboard
- **Needs**: T-10.3
- **Do**: Menu items and shortcuts (FR-UI-9).
- **Accept**: 10 edits then 10 undos return to the start.
- **Tests**: Widget, E2E-7.

### T-10.6 Catalog panel
- **Needs**: T-10.3
- **Do**: `[+]` panel with search, categories, variant grouping, details pane, Add button, double-click, hidden unavailable operations (FR-UI-3).
- **Accept**: Searching "crop" shows all Crop variants grouped. Selecting a variant shows its needs, gives and backend. Add inserts under the selected line. Search matches ids and words in names.
- **Tests**: Widget, E2E-1.

### T-10.7 Options dialog generator
- **Needs**: T-10.2
- **Do**: Build the dialog from a spec (FR-UI-4): layout, live apply, Cancel restores, validation messages, input binding picker for each input slot ("nearest above" or a named line).
- **Accept**: Every registered operation opens a dialog without error (conformance widget test over the whole registry). Cancel restores the previous parameters exactly.
- **Tests**: Widget over the registry, E2E-3.

### T-10.8 Param editors, scalar
- **Needs**: T-10.7
- **Do**: `Int`, `Float`, `Percent`, `Bool`, `String`, `Enum`, `Range`, `Size` (with aspect lock), `Path` (file dialog), `Font`.
- **Accept**: Values clamp to range, invalid text shows a message and does not apply, arrow keys adjust steppers, Size lock keeps the ratio.
- **Tests**: Widget per editor.

### T-10.9 Param editors, canvas-based
- **Needs**: T-10.7, T-10.14
- **Do**: `Rect` (drag, resize handles, numeric sync), `Point` (click, drag), `Angle` (dial with live preview).
- **Accept**: Drag updates numeric fields within one frame. Typing in a field moves the box. Values respect the line's unit (pixels vs percent). Handles are usable at any zoom and with a trackpad.
- **Tests**: Widget with simulated gestures, E2E-3.

### T-10.10 Param editors, color and curve
- **Needs**: T-10.7
- **Do**: `Color` popup (swatches, hex, alpha, eyedropper sampling the preview), `ColorList`, `Curve` editor (add, drag, delete points, per channel).
- **Accept**: Hex parsing accepts `#rgb`, `#rrggbb`, `#rrggbbaa`. Eyedropper picks the pixel under the cursor from the displayed preview within one level. Curve points stay monotone in x and are clamped.
- **Tests**: Widget.

### T-10.11 Alert and value indicators
- **Needs**: T-10.2
- **Do**: Alert icon with tooltip text, click opens options dialog, output chip with down arrow and type, info marker for no-effect Set name and Set format (FR-UI-2, 7).
- **Accept**: Every alert code has a distinct, human message tested in a widget test. The data-flow mockup renders as designed.
- **Tests**: Widget, E2E-2, E2E-8.

### T-10.12 Preview canvas
- **Needs**: T-10.1, T-9.1
- **Do**: Display, zoom, pan, fit, 100 percent, checkerboard for transparency, before and after toggle, step label, spinner while computing, proxy then full-resolution swap, alert banner when lines are skipped.
- **Accept**: Selecting a line shows its preview. Rapid selection changes never show an out-of-date image (latest wins). Zoom to 1600 percent shows crisp pixels.
- **Tests**: Widget, E2E-1.

### T-10.13 Image and folder selection
- **Needs**: T-10.1
- **Do**: Open image, drop image or folder on the window (FR-UI-13), recent files.
- **Accept**: Unsupported files give a message, not a crash. Dropping a folder sets the batch input.
- **Tests**: Widget, E2E-1.

### T-10.14 Canvas coordinate system
- **Needs**: T-10.12
- **Do**: Shared mapping between screen, preview image and source-image coordinates, used by every canvas editor. Accounts for proxy scale, zoom, pan and unit.
- **Accept**: A point clicked on a 25 percent zoomed preview of a 4000 px image maps to the right source pixel within 1 px. Proxy and full views give the same source coordinate.
- **Tests**: Unit (Dart) table tests.

### T-10.15 Batch UI
- **Needs**: T-10.1, T-9.1
- **Do**: Choose input and output folders, subfolder toggle, run, dry run, progress with counts and current files, cancel, report view and export (FR-BAT-9).
- **Accept**: Run is disabled while any enabled line has an alert, with the reason shown. Output equal to input is refused with a message. Report lists failures first.
- **Tests**: Widget, E2E-4, E2E-5, E2E-9.

### T-10.16 Stack file UI and settings
- **Needs**: T-10.3, T-9.1
- **Do**: New, open, save, save as, unsaved-changes prompt, recent stacks. Settings dialog (FR-UI-12).
- **Accept**: Opening a stack with unknown functions shows alerts and still previews the rest. Settings persist across restarts. Backend path override validates the binary.
- **Tests**: Widget, E2E-6, E2E-8.

### T-10.17 Accessibility
- **Needs**: T-10.2 through T-10.15
- **Do**: Semantics labels, focus order, keyboard operation of every action, contrast check, text scaling to 200 percent, reduced-motion support.
- **Accept**: The full flow E2E-10 works with keyboard only. Automated contrast check passes AA for both themes. Screen reader labels exist for every icon button.
- **Tests**: Widget semantics tests, E2E-10, manual checklist with VoiceOver and Narrator recorded in `docs/a11y.md`.

### T-10.18 UI end-to-end suite
- **Needs**: all of M10
- **Do**: Implement E2E-1 to E2E-10 with `integration_test`, running on macOS, Windows and Linux in CI.
- **Accept**: All pass on all three platforms. Flaky tests are fixed or deleted, never retried silently.
- **Tests**: The suite.

---

## M11 Performance and hardening

### T-11.1 Benchmarks and baseline
- **Needs**: M5 progress
- **Do**: `criterion` benchmarks for each operation family on 12 MP, preview latency, batch throughput, cold start measurement of the app, bundle size report (R-1).
- **Accept**: A results table is committed in `docs/perf.md`. CI fails on a regression of more than 20 percent against the committed baseline. NFR targets that are missed are listed with a plan or an edit to SPEC.
- **Tests**: Bench in CI (nightly if slow).

### T-11.2 Optimization pass
- **Needs**: T-11.1
- **Do**: SIMD resize, multithreaded filters, tile-based blur, avoiding copies between lines, decoder reuse.
- **Accept**: NFR-2 and NFR-3 hold. Output stays within golden tolerances on all platforms (R-3).
- **Tests**: Bench, Golden.

### T-11.3 Fuzzing and hostile files
- **Needs**: T-2.4, T-4.3, T-4.1
- **Do**: Fuzz targets for the stack parser, filename assembler, decoders, backend output parsing. Corpus of truncated, oversized and malformed images.
- **Accept**: 1 hour of fuzzing per target with no crash in CI nightly. Hostile corpus passes (NFR-10).
- **Tests**: Fuzz, Int.

### T-11.4 Soak and memory
- **Needs**: T-7.2
- **Do**: Batch of 5,000 mixed images and a 100 MP image. Run a 2-hour preview editing session script.
- **Accept**: Memory stays flat (no growth beyond 10 percent after warm-up) and under NFR-4. No handle or temp file leaks.
- **Tests**: Scripted soak run recorded in `docs/perf.md`.

---

## M12 Packaging and release

### T-12.1 Builds
- **Needs**: T-10.18
- **Do**: Release builds for macOS (arm64 and x86_64, universal app), Windows (x86_64, arm64), Linux (x86_64, arm64 as AppImage plus a plain archive). CLI binaries for the same targets.
- **Accept**: Each artifact starts on a clean VM of its platform with no dev tools installed and runs E2E-1. Sizes recorded (NFR-5).
- **Tests**: CI smoke job on clean runners.

### T-12.2 Signing and distribution
- **Needs**: T-12.1
- **Do**: macOS signing and notarization, Windows code signing, checksums, release notes, GitHub Releases workflow.
- **Accept**: The macOS app opens without a Gatekeeper warning. Windows installer passes SmartScreen reputation steps as far as signing allows. Checksums published. Signing credentials are CI secrets, never in the repo.
- **Tests**: Manual release checklist recorded in `docs/release.md`.

### T-12.3 Offline guarantee
- **Needs**: T-12.1
- **Do**: Verify the app makes no network calls (NFR-6).
- **Accept**: A run of E2E-1 to E2E-10 under a network sandbox or packet capture shows zero outbound connections.
- **Tests**: CI job with network disabled and an assertion on denied connection counters where the OS supports it, otherwise manual capture recorded.

### T-12.4 Documentation
- **Needs**: T-5.9, T-8.1
- **Do**: User guide with the screenshots from the real app, CLI reference, operation reference, stack file reference, troubleshooting for ImageMagick and ffmpeg.
- **Accept**: Every README claim has a matching working feature or is removed. Doc build has no broken links.
- **Tests**: Link checker in CI. A README claims audit checklist signed off in the release PR.

---

## M13 Agent interface

Built after the first vertical slice. Requirements are FR-AGT-1 to FR-AGT-11 in the spec.

| Task | What | Status |
| --- | --- | --- |
| T-13.1 | Control socket in core: private folder, 0600 socket, discovery, stale cleanup, line limit | done |
| T-13.2 | Bridge: control on/off, revision counter, `wait_change`, edits by line id, inline stack load, `inspect_image`, `info` | done |
| T-13.3 | `bedabelizer app` subcommands | done |
| T-13.4 | `bedabelizer-mcp` server: 16 tools, path fences, progress, cancel, app and headless modes | done |
| T-13.5 | Window: control switch, follows outside edits | done, not run (no Flutter here) |
| T-13.6 | Windows transport for the control socket (named pipe) | todo |
| T-13.7 | MCP resources for stack files and operation docs; prompts for common jobs | todo |

## Background to alpha

Added `background_to_alpha` (Features): colour-to-alpha unmixing with white, magenta and custom backgrounds, softness, glow keep and an optional AI subject guard. Tests are in `engine/core/tests/background_to_alpha*.rs`. Known limit: foregrounds with no saturated channel against the background come out partly transparent (see README).

## M14 Image restoration and upscaling (AI)

Plan and evidence: [restoration-plan.md](restoration-plan.md). One operation, `restore_upscale` ("Restore / upscale (AI)"), several downloadable models, built the way BEN3 was (T-6.7). Nothing here ships a model. Decisions 1 to 6 in the plan (section 8) must be answered before the tasks that name them.

**Order.** Group S (shared) first. S1 to S3 can start together; the rest of S waits on them as listed. Group C (Real-CUGAN) and group R (Real-ESRGAN) follow and can run in parallel once S6 is done. Group A (APISR) and group W (SwinIR family) are later.

**Files that collide.** Tasks that edit the same file must not run in parallel: `engine/core/src/components.rs` (S2, C1, R1, A1, W1), `engine/core/src/ml.rs` (S3, S4), `engine/core/src/registry.rs` and `stack.rs` (S5), `app/lib/settings_panel.dart` (S7, and one line in each model group), `engine/bridge/src/session.rs` (the id-list test: S2 and every model group), `README.md` (S9 and each model group). Do model groups one after another in the shared files, or rebase on each other.

### Status (built on `feat/restoration`)

Done: T-14.S1 to S9, C1, C2, C3 (quality check), R1, R2, R3 (partly, see below). Not built: group A (APISR, waits on the owner's licence decision) and group W.

**Owner decisions applied** (these override the plan's recommendations):

1. ONNX files come from third-party Hugging Face repositories pinned by revision and SHA-256, listed in `engine/core/models.json`. Exception, by the conductor's later rule (no pin from a repository without a licence): `Hoshino-Yumetsuki/Real-CUGAN-ONNX` has no licence, so Real-CUGAN is exported by `tools/export_realcugan.py` from bilibili's MIT code and release weights. `tools/check_realcugan_export.py` shows the export matches the Hoshino file exactly (max difference 0 levels, 2x and 4x, alpha 0, 1, 1.5, even and odd sizes) and upstream PyTorch within 1 level (rounding). The export is pinned by SHA-256 with an empty URL until it is hosted; Settings shows it as not downloadable.
2. Category Filters, with the `auto_fix_high` icon for this operation (`app/lib/category_style.dart`).
3. No fixed 100 MP cap. `tiles.rs` derives the limit from the memory available at run time, the scale and the tile size, and refuses an over-limit job with `E_TOO_LARGE` and a message naming the sizes. Settings explains it and shows the current limits.
4. Proxy previews are a plain Lanczos resize (the line says so with a chip); video scrubbing shows only the raw frame and the model starts after the settle delay, using the PR #15 machinery (`onnx_restore` is a slow backend).
5. Settings has "Check for models". It reads `models.json` from `main` and downloads nothing. A newer pinned version turns that component's button into "Update -> vX". Updates install beside the old version, check the pinned SHA-256, then switch.
6. Settings shows the installed ONNX Runtime version and offers "Update -> 1.32" when it is newer. 1.32.0 was run against BiRefNet Lite, BEN3, Real-CUGAN 2x and 4x and Real-ESRGAN x4plus (all pass). Full BiRefNet (973 MB) was not run on 1.32.
7. Core ML is part of the ONNX Runtime library, so the Settings switch is the install. It is off by default and restoration honours it. Real-CUGAN 2x works with it on; Real-ESRGAN x4plus did not finish compiling in 20 minutes.

**Differences from the tasks as written**

- T-14.S1: tiles are cropped cores with context, not feather-blended. The "counting allocator" check is not possible because the workspace forbids `unsafe`; the test checks tile sizes and output size, and the PR records a peak from `/usr/bin/time -l`.
- T-14.S5: `Backends` gained a field, so one struct literal in `tests/background_to_alpha.rs` got `onnx_restore: false`. No assertion changed.
- Existing assertions that encoded the old behaviour and were updated: the bridge id-list test and its "every licence is MIT" check (new ids; BSD-3-Clause for Real-ESRGAN), and the component licence-text check in `components.rs` (accepts "BSD 3-Clause License"). One struct literal in the `components.rs` tests got `..Choices::default()`.
- The `denoise` setting was not added: only the conservative Real-CUGAN files are pinned.
- T-14.R3: no photograph is in the repository, so Real-ESRGAN was measured and looked at on an anime picture only.

### Shared work

### T-14.S1 Tiling helper
- **Needs**: none
- **Parallel**: yes (new file `engine/core/src/tiles.rs`, no overlap with S2, S3)
- **Do**: Pure-Rust tiler: split by tile size and overlap, reflect-pad edge tiles and pad to a multiple of M, call a closure per tile, write at scale S, feather-blend overlaps, check cancel and report progress between tiles. Refuse a result above the output cap (setting, default 100 MP).
- **Accept**:
  - With an identity closure at scale 1 the output equals the input exactly, for odd sizes, sizes smaller than one tile, and a 1 × N strip.
  - With a closure that doubles pixels (nearest) at scale 2, the output equals a plain 2x nearest resize, with no seam at tile borders.
  - Memory stays under one output buffer plus two tiles (checked with a counting allocator in the test, not by guess).
  - A cancel between tiles returns the cancel code within one tile.
  - A request over the cap fails before any tile runs and names the size.
- **Tests**: Unit and Prop (random sizes, tile sizes, overlaps), new file only.

### T-14.S2 Component ids for restoration, group and licence plumbing
- **Needs**: none
- **Parallel**: yes, but touches `components.rs` and the bridge id-list test; serialise with every model group
- **Do**: Teach `describe()` and the Settings payload the group `"Image restoration"`. No model yet; add the first id in C1.
- **Accept**: The component status call lists the group name; existing ids, folders and licence tests are unchanged.
- **Tests**: Unit; update the bridge id-list test only by adding ids (do not edit existing assertions).

### T-14.S3 Reusable model runner in `ml.rs`
- **Needs**: none
- **Parallel**: no with S4 (same file)
- **Do**: Extract the load, cache, `working()` and `RUNNING` parts of `subject_mask` into a function that runs a closure on the session. `subject_mask` calls it. Add the stage "Restoring tile n of m" to `Stage` and `status()`.
- **Accept**: `ml_status_tests`, the BEN3 and BiRefNet opt-in tests and the CI suite pass with no edits to existing tests; `interrupt()` still ends a run in flight; a mask run after a restore run loads the mask model (one model resident).
- **Tests**: Unit for the stage text. Opt-in model tests unchanged.

### T-14.S4 Restoration runner (`restore.rs`)
- **Needs**: T-14.S1, T-14.S3
- **Do**: Per-model descriptor (input binding, extra scalar inputs, output type `u8` or `f32`, scale, pad multiple, overlap, preferred tile, clamp). Alpha split with edge bleed under transparent pixels and Lanczos3 for alpha. 8-bit in and out (comment the limit). Copy metadata and orientation. `Ctx.scale < 1.0` path: Lanczos resize, no model.
- **Accept**:
  - A fake descriptor with a tiny hand-built ONNX-free closure upscales an RGBA fixture: opaque pixels follow the closure, alpha equals a Lanczos resize of the source alpha, no colour from fully transparent pixels reaches an opaque edge pixel.
  - At proxy scale the output has the right dimensions and the model is not called.
  - An output above the cap is refused before inference.
- **Tests**: Unit with a closure in place of the session; Int against a real model is in the model groups.

### T-14.S5 `OnnxRestore` backend and the alert
- **Needs**: T-14.S2
- **Parallel**: no with other edits to `registry.rs`, `stack.rs`, `describe.rs`, `conformance.rs`
- **Do**: Add `Backend::OnnxRestore`, a `Backends.onnx_restore` flag (ONNX Runtime plus at least one restoration model), the `describe.rs` string, `backend_name` text "image restoration (download a model in Settings, Components)", the conformance skip, and a second alert when the chosen model is not installed or lacks the chosen scale.
- **Accept**: With no model the operation is hidden and a stack that uses it shows `E_BACKEND_MISSING` with the new wording; with only a mask model installed it is still hidden (regression test); a chosen-but-missing model names the model; the catalogue count test is updated for the new operation only.
- **Tests**: Unit for each case, new test file; the catalogue count in the existing test changes by the one operation and nothing else.

### T-14.S6 The operation `restore_upscale`
- **Needs**: T-14.S4, T-14.S5
- **Do**: Register the operation (Filters), parameters `model`, `scale`, `strength`, `denoise`, `tile` as in the plan section 5.1, Auto rule (5.6: Real-ESRGAN if installed else Real-CUGAN; never a licence-restricted model), validation of unsupported model and scale pairs.
- **Accept**: Spec passes the SPEC 8.3 template apart from the model run (skipped like other AI operations); unsupported pairs alert at validation time; `auto` never returns a model whose component is flagged restricted (tested with a fake registry of components).
- **Tests**: Unit and spec tests; no real model needed.

### T-14.S7 Settings text and panel
- **Needs**: T-14.S2
- **Parallel**: after C1 or R1 adds a first component; serialise with other edits of `settings_panel.dart`
- **Do**: Intro text for the group (what it does, runs here, Auto never uses restricted-licence models, large pictures are slow, CPU-only note if decision 3 says so), memory line reused.
- **Accept**: Widget test: the group appears with its components, Download is disabled until the licence is accepted, the licence dialog shows the real text; layout does not overflow at the smallest window width the other groups support.
- **Tests**: Widget test, new file only.

### T-14.S8 App: slow-stack check and progress
- **Needs**: T-14.S5
- **Do**: `home.dart` `_stackIsSlow` also matches `onnx_restore`. Show "Restoring tile n of m" in the existing model progress line. Show the "plain resize in preview" note on the line (decision 4).
- **Accept**: Widget test: scrubbing a video with a restoration line shows the raw frame at once and runs the stack once, after the settle delay (same shape as the PR #15 tests). The note appears on proxy previews and disappears on the settled render.
- **Tests**: Widget test, new file only.

### T-14.S9 Docs
- **Needs**: T-14.S6
- **Do**: README section for the operation (measured numbers from your machine, the 100 MP cap, the CPU-only note, licence list), SPEC operation table row, `restoration-plan.md` status line updated, `docs/modules` entry if the repository keeps one for operations.
- **Accept**: Every claim in the README matches a test or a measurement recorded in the PR; no numbers copied from the plan without being re-measured with the app's engine (ONNX Runtime 1.31.1).
- **Tests**: Link check.

### Real-CUGAN (anime) — build first

### T-14.C1 Components: Real-CUGAN 2x and 4x
- **Needs**: T-14.S2, decision 1
- **Parallel**: no with other `components.rs` edits
- **Do**: Add ids `realcugan_2x` and `realcugan_4x` (conservative), pinned to the chosen repository revision, size and SHA-256 (plan 3.1: `up2x-latest-conservative.onnx` 5,167,295 bytes `9b8a3f01…767fc`; `up4x-latest-conservative.onnx` 5,657,846 bytes `0a475c58…b5d7`, if the Hoshino repo is kept). Licence file `engine/core/licenses/realcugan.txt` with the bilibili MIT text from a pinned upstream commit. `describe()` text says anime only.
- **Accept**: Install is refused without licence acceptance; a file with a wrong SHA-256 is not installed; folder names carry the revision; the Settings list shows both entries; the licence dialog shows the MIT text with "Copyright (c) 2022 bilibili".
- **Tests**: Unit (hash mismatch uses a local fixture, no download), bridge id-list, widget.

### T-14.C2 Real-CUGAN run path
- **Needs**: T-14.S4, T-14.S6, T-14.C1
- **Do**: Descriptor: input 0 float 0 to 1, scalar `alpha` bound by name, output `u8`, scales 2 and 4, overlap 18 px or more per side, tile 512 (2x) and 384 (4x), no pad multiple. Wire `strength` to `alpha`.
- **Accept**:
  - With `BEDABELIZER_TEST_MODELS` and the component installed: a 64 × 64 test pattern at 2x gives 128 × 128, and a 300 × 200 picture tiled with 128-pixel tiles differs from the single-pass result by a mean absolute difference under a threshold fixed in the test (measured in the PR, with the seam row compared separately).
  - `strength` 0 and 1.5 both run and give different outputs.
  - Cancel during a tiled run returns within one tile.
- **Tests**: Opt-in model test in a new file; unit tests for descriptor binding.

### T-14.C3 Real-CUGAN quality check and demo
- **Needs**: T-14.C2
- **Do**: Run three anime pictures (small, compressed, line art) with 2x and 4x; record time and peak memory with the app's runtime; add one example stack `examples/realcugan-2x.bdstack` that needs only ONNX Runtime and this model and writes outside source folders.
- **Accept**: The PR shows the before and after pictures only if they look right (otherwise the failure is written down); the example stack checks without alerts when the components are installed and with the "needs image restoration" alert when not.
- **Tests**: Stack-check test in a new file.

### Real-ESRGAN (photos and general) — build second

### T-14.R1 Components: Real-ESRGAN x4plus (x2plus optional)
- **Needs**: T-14.S2, decision 1; serialise after C1 (`components.rs`)
- **Do**: Add `realesrgan_x4` (SceneWorks rev `09f741ba…`, 67,051,616 bytes, SHA-256 `5c586662…c033`), optionally `realesrgan_x2` (67,073,434 bytes, SHA-256 `7115ba92…002c`). Licence file `realesrgan.txt` with BSD-3-Clause text and copyright from a pinned upstream commit.
- **Accept**: Same install and licence checks as C1; the 4x entry states the size (67 MB) and that it is slow on large pictures.
- **Tests**: As C1.

### T-14.R2 Real-ESRGAN run path
- **Needs**: T-14.S4, T-14.S6, T-14.R1
- **Do**: Descriptor: input `input` float 0 to 1, output float clamped to 0 to 1, batch fixed at 1, scale 4 (2 with x2plus), overlap 16 px, tile 256 (reduce under 12 GB of memory).
- **Accept**: Tiled output of a 300 × 200 picture matches the single-pass output within a threshold fixed in the test; peak memory on a 1600 × 1200 input at tile 256 stays under the number written in the PR; the progress line shows tile counts.
- **Tests**: Opt-in model test in a new file.

### T-14.R3 Real-ESRGAN quality check
- **Needs**: T-14.R2
- **Do**: Three photographs (noisy, JPEG-compressed, clean) at 4x; record time and memory; decide the default tile size from the measurements.
- **Accept**: Results and timings in the PR; `auto` order (5.6) confirmed or changed with evidence.
- **Tests**: None beyond the recorded run.

### APISR — later, after decision 2

### T-14.A1 Components: APISR 2x RRDB
- **Needs**: decision 2, T-14.S2; serialise after R1
- **Do**: Add `apisr_rrdb_2x` (Xenova rev `6361f817…`, `onnx/model.onnx` 17,963,855 bytes, SHA-256 `c0c1bd34…3a24`). `engine/core/licenses/apisr.txt` with GPL-3.0 text and the README's "academic use only" paragraph verbatim. The `describe()` text states the GPL terms and that Auto never uses it.
- **Accept**: The prompt shows both texts; `auto` never picks it (test); install and hash checks as C1.
- **Tests**: As C1.

### T-14.A2 APISR run path
- **Needs**: T-14.S4, T-14.S6, T-14.A1
- **Do**: Descriptor: input `pixel_values` float, output float clamped, pad every tile to a multiple of 4 (the export fails on odd sizes), scale 2, overlap 16 px, tile 384.
- **Accept**: An odd-sized input (131 × 97) works through the tiler; tiled output matches single pass within a fixed threshold; the 4x GRL file is not offered.
- **Tests**: Opt-in model test in a new file; unit test that the padding multiple is applied.

### SwinIR / Swin2SR — later

### T-14.W1 Components and run path for SwinIR and Swin2SR (done, PR `feat/swinir`)
- **Done**: `swinir_real_x4` (`rocca/swin-ir-onnx` rev `63b54415…`, 61,316,800 bytes, SHA-256 `50a7b6fc…ea09f`) and `swin2sr_real_x4` (`Xenova/swin2SR-realworld-sr-x4-64-bsrgan-psnr` rev `d0e99269…`, `onnx/model.onnx`, 52,772,645 bytes, SHA-256 `f496dc73…c835`) as models of Restore / upscale (AI); `swinir` and `swin2sr` model choices, 4x only, pad multiple 8, overlap 16, default tile 192, never chosen by Auto. Licence texts `swinir.txt` and `swin2sr.txt` (Apache-2.0 plus code and weights notes). Timings and memory in the README.
- **Changed from the plan**: Swin2SR real-world x4 instead of compressed x4, to match SwinIR's real-world task. The Xenova repo has no licence field; its base model `caidas/swin2SR-realworld-sr-x4-64-bsrgan-psnr` and the code say Apache-2.0. Say so to the owner.
- **Not done**: the comparison against Real-ESRGAN on a JPEG-heavy picture (only a crop of one promo image was checked); SwinIR classical, JPEG and denoise checkpoints; Core ML with these models.
- **Existing assertions changed**: bridge `restoration_tests.rs` restoration id list; bridge `session.rs` component id list and its licence loop (Apache-2.0 branch); `components.rs` licence-text check (accepts "Apache License").
- **Tests**: new `engine/core/tests/swin_models.rs` (CI: pins, licences, alerts, Auto; local: real models, tiling, bench) and `swin_photo.rs` (local).

### T-14.W2 Optional: realesr-animevideov3
- **Needs**: T-14.S4, T-14.S6
- **Do**: Inspect and measure the 256 × 256 fixed-shape export (2,494,775 bytes), which needs fixed-size tiles. Ship only if it is clearly faster than Real-CUGAN on video frames.
- **Accept**: Measurements in the PR; decision recorded.
- **Tests**: As R2.

### Not planned
APISR 4x GRL and DAT (plan 3.3, 3.5). Revisit only with an owner-hosted export and a measured reason.

## Release gates

Version 1.0 ships when all of these hold:

1. Every FR in SPEC section 3 has at least one passing automated test, listed in `docs/traceability.md` (a generated table from requirement IDs in test names or attributes).
2. T-10.18 passes on macOS, Windows and Linux.
3. NFR-1 to NFR-5 meet their targets, or SPEC records the agreed revised value with evidence.
4. T-11.3 and T-11.4 are clean.
5. T-12.1 to T-12.4 are done.
6. No open `E_`-class bugs in the tracker labeled `release-blocker`.

## Suggested build order

1. M0, then M1 in parallel with fixtures.
2. M2 (stack, flow) and M4 (I/O) in parallel, then M3 (pipeline).
3. First vertical slice: Resize, Crop, Flip, Set name, Set format, Save, run through the CLI on a folder (end of M3, M4, T-7.2, T-8.1). Landed: `bedabelizer run --stack <file.bdstack> --in <dir> --out <dir>` processes a folder. Milestone rows above stay open where property tests, goldens, every format, the preview cache, and the rest of the catalog are still outstanding.
4. M5 categories in parallel by area, with the conformance suite (T-5.10) in place first. Landed: the suite, quarter turns, move, scale from anchor, and aspect-ratio crop.
5. M9 bridge, then the UI tracks in parallel: stack list and catalog (T-10.2 to T-10.6), options and editors (T-10.7 to T-10.10), preview (T-10.12, T-10.14), batch (T-10.15).
6. M6 optional backends, M11, M12.
