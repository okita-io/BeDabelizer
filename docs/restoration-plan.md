# Image restoration and upscaling (AI): plan

Status: shared work, Real-CUGAN 2x/4x and Real-ESRGAN x4plus are built (PR `feat/restoration`). SwinIR real-world x4 and Swin2SR real-world x4 are built (PR `feat/swinir`; measurements in the README). APISR is not built. The owner's decisions override this plan where they differ, see "Owner decisions applied" in `TASKS.md` M14.

Original status: proposal for approval. Research only; no code, no model downloads into the app.

Owner request: add restoration / upscaling filters (APISR, Real-CUGAN, SwinIR, DAT, or a better-suited model) that run through the ONNX Runtime backend used by Select subject and Remove background, and that are added the same way BiRefNet and BEN3 were: a Settings download from Hugging Face with licence acceptance, a pinned revision and SHA-256, licence text in `engine/core/licenses/`, a Settings entry, and an alert on the operation until the model is installed.

## 1. How the existing pattern works (what we reuse)

Read from `main` at `543542d`, and PR #14 (`4590fd1`, BEN3).

| Piece | Where | What it does |
| --- | --- | --- |
| Component catalogue | `engine/core/src/components.rs`: `enum Id`, `ALL`, `as_str`, `folder`, `main_file`, `model()`, `download_bytes`, `disk_bytes`, `describe()` | One `Id` per downloadable file. `model()` holds the pinned `url` (a Hugging Face `resolve/<commit>/...` URL), `sha256` and `size`. The folder name carries the short revision (`ben3-65375e5`). `describe()` returns name, group, description, licence label, `license_text` (`include_str!`), `license_url`, `source`. |
| Licence acceptance | `components.rs` (`Choices.accepted`), Settings panel | Install is refused until the licence is accepted. The file is checked against the pinned SHA-256 before it is moved into place. |
| Licence texts | `engine/core/licenses/{onnxruntime,birefnet,ben3,...}.txt` | `ben3.txt` carries two texts (MIT statement and Meta's DINOv3 licence), because the weights contain a third-party encoder. |
| Readiness | `ml::ready()` is true when ONNX Runtime and at least one mask model are installed. `Backends::available()` copies it into `Backends.onnx`. | A single boolean. `Registry::list` hides operations whose backend is not allowed. |
| The alert | `stack.rs` pushes `E_BACKEND_MISSING` with `"<op> needs <backend_name>"`; `backend_name(Backend::Onnx)` is "background removal (download it in Settings, Components)". A chosen model that is not installed fails in `ml::pick_model` with the same code. | The text is specific to background removal. A restoration operation needs its own wording and its own readiness test. |
| Running | `ml.rs`: `environment()` (loads the runtime once), `load()` (one cached `Session`, dropped after 60 s idle, Core ML only if the Settings toggle is on), `WORKING` / `status()` (progress line), `RUNNING` / `interrupt()` (cancel via `RunOptions::terminate`). | All reusable. `subject_mask` itself is mask-specific (fixed 1024 × 1024, one input). |
| Settings panel | `app/lib/settings_panel.dart`: components are listed from the engine's `component_status`, grouped by `group`; "Background removal" group has intro text. Bridge test in `engine/bridge/src/session.rs` asserts the id list and licence text. | A new group "Image restoration" follows the same code path. The id-list test and the Dart widget tests need new entries. |
| Video | PR #15: `home.dart` `_stackIsSlow` treats any line whose spec backend is `'onnx'` (or `protect_subject`) as slow, so the stack runs on the settled frame only. | A new backend id must be added to that check. |

Two things in the existing code are specific to masks and must not be copied blindly: the `Backends.onnx` boolean (one flag for "any mask model"), and the `backend_name` wording.

## 2. Test method for the numbers below

Everything marked "measured" was run on this machine and is not a benchmark.

- Apple M4, 10 cores, 24 GB, macOS.
- ONNX Runtime **1.32.0** from Python (`onnxruntime` wheel), CPU execution provider. The app pins 1.31.1; expect the same order of magnitude, not the same numbers.
- Synthetic test picture (gradient with a dark square and light noise), one process per run, two runs per size; the figure is the second run. "Peak" is the process's peak resident memory, which includes about 150 MB of Python and runtime.
- Core ML runs used the Python `CoreMLExecutionProvider` with default options. The app uses the auto device policy (`MaxEfficiency`), which can behave differently. Not equivalent, so Core ML numbers are a hint only.
- Files were downloaded into `/tmp` and deleted afterwards. Nothing was written to the app's components folder.
- Not measured: quality. No model was compared on real pictures. Quality statements below come from the model authors' pages and are marked as such.
- One sanity check: the mean of each output matched the mean of the input (inputs are 0 to 1 floats, so the stated input range is right), and the mean absolute difference from a bicubic upscale was 0.012 to 0.026 on a 192 × 96 test, so the files do something and are not broken. This is not a quality check.

Sizes and SHA-256 values come from the Hugging Face tree API (`/api/models/<repo>/tree/main`) and were re-computed on the downloaded files where I fetched them.

## 3. Candidates

### 3.1 Real-CUGAN (anime, 2x / 3x / 4x)

- **Purpose.** Anime upscaler that also removes compression artefacts and noise ("Real Cascade U-Nets for Anime Image Super Resolution", bilibili). 2x has five weight files (conservative, no-denoise, denoise1x, denoise2x, denoise3x); 3x and 4x have three (conservative, no-denoise, denoise3x) (upstream README, `weights_v3`). Not for photographs.
- **ONNX that exists.** `Hoshino-Yumetsuki/Real-CUGAN-ONNX`, revision `c582623ea970dffed0c0afaf971ab43bb3356604` (last modified 2026-11-15). It has no README and no licence metadata. It holds `weights_v3/` (up2x: 5 files, up3x: 3, up4x: 3) and `weights_pro/` (6 files). Each file is 5.2 to 5.7 MB.
  - `weights_v3/up2x-latest-conservative.onnx`, 5,167,295 bytes, SHA-256 `9b8a3f012147419f5fc85171d9576529d22cd16481ac7c10543976e0490767fc`.
  - `weights_v3/up4x-latest-conservative.onnx`, 5,657,846 bytes, SHA-256 `0a475c58fe7107c792f51a4ccf7c4a9a662bd7854dbba493d8f8220d7df3b5d7`.
  - Other repos found: `tamnvcc/RealCUGAN` (TensorFlow.js, not ONNX), `deepghs/waifu2x_onnx` (waifu2x CUNet and Swin-UNet, no licence field; a different model family).
- **Layout (measured).** Opset 17, exported with PyTorch 2.5.1. Inputs: `image` float32 `[batch, 3, image_height, image_width]` with values 0 to 1, and `alpha` a float32 scalar. Output: `output` **uint8** `[batch, 3, output_height, output_width]`, 0 to 255. Height and width are dynamic. `alpha` changes the output (blend of enhancement strength; upstream calls it the "enhancement strength config alpha"; default 1.0). Odd sizes (131 × 97) worked.
- **Tiling.** Not required by the file. Upstream's own tiled code pads the input by 18 pixels (reflect) and overlaps tiles by 36 pixels (`upcunet_v3.py`, 2x path). Use at least that overlap.
- **Speed and memory (measured, CPU).**

  | Model | Input | Time | Peak memory |
  | --- | --- | --- | --- |
  | 2x conservative | 128 × 96 | 0.04 s | 0.19 GB |
  | 2x conservative | 256 × 256 | 0.18 s | 0.57 GB |
  | 2x conservative | 512 × 512 | 0.8 s | 2.1 GB |
  | 4x conservative | 256 × 256 | 0.28 s | 1.0 GB |
  | 4x conservative | 512 × 512 | 1.1 to 1.2 s | 3.8 GB |

  Core ML (Python, default options, dynamic shape): 2x at 256 × 256 took 0.22 to 0.36 s and 2.7 GB, no faster than CPU and 5 times the memory.
- **Licence.** Code: MIT, `bilibili/ailab/Real-CUGAN/LICENSE`, "Copyright (c) 2022 bilibili". The `weights_v3` files sit in the same repository and the README states no separate weight terms. GitHub reports no licence for the repository as a whole because the licence file is in the subfolder. Training data is described only as a private "million scale" anime set, so its terms are unknown (same as Real-ESRGAN anime). The `weights_pro` files are not in the bilibili repository (they come from the Windows package release), and their terms are not stated: **exclude `weights_pro`**. The Hoshino ONNX repo itself states nothing, so the chain is MIT upstream plus an unlicensed, unexplained conversion.
- **Risks.** (1) The conversion is by an unknown person with no README; the engine cannot prove it matches the `.pth`. (2) The licence prompt would quote the bilibili MIT text while the file comes from a different repo. (3) Pinning protects against change, not against a bad first upload.
- **Export if we do not trust the conversion.** Realistic: the model is a 205-node CNN, `upcunet_v3.py` is a single file, and the existing file shows it exports cleanly at opset 17 with dynamic axes. Needs Python with PyTorch, the upstream `.pth` (hosted in `bilibili/ailab` `weights_v3` and in `JacksonYan/Real-CUGAN`, MIT), and a place to publish the result. Effort: S to M. Recommended only if the owner wants to host the files (see section 9, decision 1).
- **Recommendation: build first.** Smallest download (5 MB), fastest, cleanest licence of the anime options, dynamic shapes.

### 3.2 Real-ESRGAN x4plus (photos and general images, 4x) and x2plus

Not on the owner's list, and the best fit for photographs.

- **Purpose.** General real-world restoration and 4x upscaling (blind degradation training). Quality statements are from the project, not tested here. `x2plus` gives 2x.
- **ONNX that exists.** `SceneWorks/real-esrgan-onnx`, revision `09f741bac80a246b407da3ee902bf5f3291b602f`, BSD-3-Clause tag, README documents provenance (exported from the official `RealESRGAN_x4plus.pth` / `x2plus.pth`, no weight changes) and parity (ONNX Runtime CPU PSNR about 101 dB against PyTorch, Core ML about 72 to 74 dB, per the README; not re-checked).
  - `real_esrgan_x4.onnx`, 67,051,616 bytes, SHA-256 `5c586662929cbc686c1a5c38d9c060dbdb4ea5863a1f7672b8c0761e6b89c033` (re-computed).
  - `real_esrgan_x2.onnx`, 67,073,434 bytes, SHA-256 `7115ba92e8a1bfa63d68558ef006ef3d91273a068d321b1439f8bb1c9179002c` (from the page, not downloaded).
  - Other: `imgdesignart/realesrgan-x4-onnx` (no licence), `TheGuy444/Real-ESRGAN-ONNX` (BSD-3, external-data layout), `Comfy-Org/Real-ESRGAN` (safetensors, not ONNX).
- **Layout (measured, x4).** Opset 17. Input `input` float32 `[1, 3, h, w]`, 0 to 1. Output `output` float32 `[1, 3, H, W]`, slightly outside 0 to 1 (-0.06 to 1.03), so clamp. Height and width dynamic; batch fixed at 1. Odd sizes worked.
- **Tiling.** Required for large pictures. The README says its own consumer tiles at 512 px with 16 px pad. Upstream Real-ESRGAN defaults to tile padding 10 px.
- **Speed and memory (measured, CPU, x4).** 128 × 96: 0.6 s. 256 × 256: 3.7 to 3.9 s, 1.7 GB peak. Heavy: a 12 MP picture is about 190 tiles of 256 × 256, so tens of minutes on CPU. Not measured: Core ML in the app.
- **Licence.** Code BSD-3-Clause (GitHub licence field, `xinntao/Real-ESRGAN`). The `.pth` weights are released on the project's GitHub releases; I did not find separate weight terms and did not verify them against the training data's terms. Needs the BSD-3 text and copyright line in the prompt.
- **Recommendation: build second.** Photo coverage, clean licence, documented provenance. Slow, so ship with the tiling progress line.

### 3.3 APISR (anime, 2x RRDB, 4x GRL, 4x DAT)

- **Purpose.** "Image and video upscaler that aims at restoring and enhancing low-quality low-resolution anime images and video sources with various degradations from real-world scenarios" (README). Trained on frames taken from compressed video, so it targets video compression artefacts. Paper weight is the 4x GRL; there are also 2x RRDB, 4x RRDB and 4x DAT-Small weights.
- **ONNX that exists.** `Xenova/4x_APISR_GRL_GAN_generator-onnx` (rev `5e55535f4fce1f4b3e4ab1c24835b86f08e7ba8f`), `Xenova/2x_APISR_RRDB_GAN_generator-onnx` (rev `6361f81701564a71fe9aed63b1f1a150e0340e8f`), and a copy `QuorumAI/4x_APISR_GRL_GAN_generator-onnx`. Both Xenova repos carry `license: gpl-3.0`, made for Transformers.js (README says so; the "swin2sr" `model_type` in `config.json` is only a label for the JS pipeline). No official ONNX from the author. The 4x DAT weight (`HikariDawn/APISR/4x_APISR_DAT_GAN_generator.pth`, 87,038,898 bytes) has no ONNX file that I could find.
  - `onnx/model.onnx` (4x GRL): 6,488,522 bytes, SHA-256 `fcd4116ebbfadc958e443d07a87b97494a06b2e0f6db1c3811335ba7b21edcfb`.
  - `onnx/model.onnx` (2x RRDB): 17,963,855 bytes, SHA-256 `c0c1bd343db0da03de28c5eb82c1cadfd5c77f909c9351fffda047dd116a3a24`.
  - Quantised and fp16 variants exist; not recommended for quality reasons (not tested).
- **Layout (measured).** Opset 11, PyTorch 2.1.1. Input `pixel_values` float32 `[batch_size, 3, height, width]`, 0 to 1. Output `reconstruction` float32, same layout, range about -0.1 to 1.08, so clamp. Dynamic height and width.
  - 2x RRDB: 359 nodes, plain CNN. **Fails on odd sizes**: a 131 × 97 input stopped with a `Reshape` error; 130 × 98 worked. Pad every tile to a multiple of 4 and crop.
  - 4x GRL: 12,245 nodes, almost all shape arithmetic (`Shape`, `Gather`, `Unsqueeze`, `Concat`) from a tracing export. Ran on 131 × 97.
- **Tiling.** Required for 4x GRL. APISR's own inference crops the input to a multiple of 4 (`crop_for_4x`) and can downsample large inputs (`downsample_threshold`).
- **Speed and memory (measured, CPU).**

  | Model | Input | Time | Peak memory |
  | --- | --- | --- | --- |
  | 2x RRDB | 128 × 96 | 0.05 s | 0.18 GB |
  | 2x RRDB | 256 × 256 | 0.27 s | 0.48 GB |
  | 2x RRDB | 512 × 512 | 1.2 s | 1.6 GB |
  | 4x GRL | 128 × 96 | 0.24 s | 0.40 GB |
  | 4x GRL | 256 × 256 | 1.3 to 1.6 s | 1.5 GB |
  | 4x GRL | 512 × 512 | 6.4 to 7.6 s | 3.0 GB |

  Core ML (Python, default options): 4x GRL at 256 × 256 took 4.8 to 6.5 s and 4.4 GB, **slower than CPU**. 2x RRDB: same as CPU. The author's own model zoo says GRL is "not very memory efficient and the processing speed is slow", and 4x DAT is about nine times the time of GRL on a 3090 Ti (0.683 s against 0.078 s at 256 × 256, per `docs/model_zoo.md`).
- **Licence.** Code and weights: GPL-3.0 (`LICENSE`; GitHub licence field; HF tags). The README also says: "This project is released for academic use only. We disclaim responsibility for the distribution of the model weight and sample images." The two statements pull in different directions, and "academic use only" is not a GPL term. The app is MIT. A model file the user downloads is data and the app does not link it, so GPL's copyleft probably does not reach the app, but that is a legal reading I cannot settle. Flag for the owner (decision 2). If APISR ships, the prompt must show the GPL-3.0 text and the academic-use disclaimer word for word, Auto must never pick it (as with BEN3), and the app must not bundle or mirror the file.
- **Recommendation.**
  - 2x RRDB: **build later**, after the licence decision. It is the cheapest, and it is the only candidate aimed at video-compression artefacts.
  - 4x GRL: **skip for now.** Slow, memory-hungry, odd export graph, worse on Core ML, same licence issue.
  - 4x DAT: **skip.** No ONNX; see 3.5 for what an export would take.

### 3.4 SwinIR (photos, real-world SR 4x; classical SR; denoise; JPEG)

- **Purpose.** Swin-transformer restoration with separate checkpoints for classical SR (x2/x3/x4/x8), lightweight SR, real-world SR (`003_realSR_BSRGAN_DFO_s64w8_SwinIR-M_x4_GAN`, and an L variant), grayscale/colour denoising and JPEG artefact removal. Only the real-world and the JPEG/denoise checkpoints are blind restoration; classical SR assumes a bicubic downscale and does poorly on real pictures (as I understand the paper; not tested).
- **ONNX that exists (several third-party exports, none from the authors).**
  - `rocca/swin-ir-onnx`, rev `63b544155ac155a196d4867324f851617d799103`, Apache-2.0 tag, 2022. `003_realSR_BSRGAN_DFO_s64w8_SwinIR-M_x4_GAN.onnx`, 61,316,800 bytes, SHA-256 `50a7b6fcaad6c4f342c5e1d059916a3e5d48e89d1d311270a476a7ce6a2ea09f` (re-computed). README shows the export command (`dynamic_axes` on height and width, opset 12).
  - `Heliosoph/swinir-onnx`, Apache-2.0: `swinir_realsr_x4.onnx` (121,756,205 bytes, SwinIR-L, **fixed 64 × 64 input**, batch dynamic) and `swinir_denoising_color_25.onnx` (54,860,607 bytes, fixed 128 × 128, σ = 25).
  - `Tomoali/SwinIR-M-x4-realSR-onnx`, Apache-2.0: fixed 256 × 256, 67,595,970 bytes (fp32).
- **Layout (measured on rocca).** Input `input` float32 `[1, 3, h, w]`, 0 to 1. Output `output` float32, 4 times larger, slightly outside 0 to 1. Dynamic height and width, and **odd sizes work** (131 × 97 ran, the export pads internally).
- **Tiling.** Required for large pictures. The 64 × 64 window setting (`s64w8`) means upstream tiles at 64 or larger; the fixed-shape exports force it.
- **Speed and memory (measured, CPU, rocca export).** 64 × 64: 0.28 s. 96 × 96: 0.7 s. 256 × 256: 6.2 s, 1.6 GB. About 1.6 times slower than Real-ESRGAN x4plus per pixel. Not measured: Core ML (Core ML runs of the transformers I measured were slower than CPU).
- **Licence.** Code Apache-2.0 (GitHub licence field, `JingyunLiang/SwinIR`). Weights from the project's `v0.0` release, no separate terms found. Training data includes DIV2K, Flickr2K and others whose terms I did not check (the DIV2K page states research use; not verified here). Apache-2.0 needs the licence text and notice; no use restrictions.
- **Variant: Swin2SR** (`mv-lab/swin2sr`, Apache-2.0). `Xenova/swin2SR-compressed-sr-x4-48`, rev `7d3f2242026e00cbd998056c2a11e200fce198a7`, `onnx/model.onnx`, 55,046,351 bytes, SHA-256 `2038700d530bb756a29552d7c8ddbd4a8f734df6cc43162ed543360a7aeb02f7`. Trained for compressed input. 28,644 graph nodes. Measured 128 × 96: 1.0 to 1.3 s, 0.68 GB. **Failed at 131 × 97**, ran at 128 × 96, so tiles must be padded to a multiple of 8 (my reading from two sizes; the exact multiple is not established). The Xenova repo carries no licence field; the upstream licence is Apache-2.0.
- **Recommendation: build later**, as a photo alternative or a JPEG-artefact option, using the dynamic `rocca` export or Swin2SR. Reasons: slower than Real-ESRGAN for similar goals, exports are third-party and old, and none is from the authors. Skip the fixed-shape exports.

### 3.5 DAT (Dual Aggregation Transformer)

- **Purpose.** Strong classical SR (x2/x3/x4, bicubic degradation) from the ICCV 2023 paper; DAT-S, DAT, DAT-2, DAT-light. Blind real-world restoration is not what the paper's weights are for.
- **ONNX that exists.** None found in the HF search (queries: DAT, DAT-2, dat_x4, zhengchen1999 as author). `OzzyGT/DAT_X2` is a 153,561,580-byte safetensors file, not ONNX. Official weights are on Google Drive and Baidu (README), which fail the "Hugging Face, pinned revision" rule. The APISR 4x DAT-Small file is a `.pth` (87 MB).
- **Licence.** Code Apache-2.0 (`zhengchen1999/DAT`). Weights: terms not stated beyond the repository.
- **Export.** Realistic but not small. The APISR GRL export (12,245 nodes via `torch.onnx.export`) shows transformer exports can work; DAT uses window and channel attention with dynamic reshapes and would probably export best with a fixed tile size (for example 128 × 128 or 256 × 256), which means mandatory tiling. Needs: PyTorch, `einops`, `timm`-style dependencies, the Google Drive weights hosted by the owner on Hugging Face with the licence, a parity test against PyTorch, and a Core ML check. Effort: M to L, with the speed cost shown by the author (about nine times GRL).
- **Recommendation: skip.** No ONNX, no pinned HF source, heavy, and blind-restoration quality is not its design goal.

### 3.6 Other models noticed

| Model | Why it matters | ONNX found | Licence | Verdict |
| --- | --- | --- | --- | --- |
| Real-ESRGAN `realesr-animevideov3` (compact) | Tiny (about 2.5 MB), anime video | `Tomoali/realesr-animevideov3-onnx` rev `903f497f80951d432ca187d50d4df7ccddf822bb`: **fixed** 256 × 256 (2,494,775 bytes, SHA-256 `139f166bd2b955c7d4cd31ca2616eb97dacc4365c1c315d880735ce72a0663d9`) and 512 × 512 files, BSD-3 tag | BSD-3 | Later. Fixed shape means mandatory tiling; speed not measured. A good fast anime option for video frames. |
| Real-ESRGAN `x4plus_anime_6B` | Anime, 18 MB | `RekluzLabs/realesrgan_anime6b.onnx`, 18,352,469 bytes, BSD-3 tag; layout not inspected | BSD-3 | Later; inspect first. |
| Qualcomm AI Hub `Real-ESRGAN-x4plus` / `General-x4v3` | Official-looking repos | None: the repos hold a licence, README and `release_assets.json`, no model files in the tree | BSD-3 tag | Not usable here. |
| waifu2x CUNet / Swin-UNet (`deepghs/waifu2x_onnx`) | Many ONNX files with noise levels | Yes, 5 to 19 MB | No licence field | Skip; unclear terms. |

## 4. Recommendation and build order

| Order | Model | Verdict | Reason in one line |
| --- | --- | --- | --- |
| 0 | Shared work (section 5 to 7) | build first | Every model needs it. |
| 1 | Real-CUGAN 2x and 4x (conservative) | **build first** | 5 MB, fast, MIT, dynamic shapes. Anime only. |
| 2 | Real-ESRGAN x4plus (and x2plus) | **build second** | Photos, BSD-3, documented export. Slow. |
| 3 | APISR 2x RRDB | later, after the licence decision | Fast, video artefacts, GPL-3.0 plus "academic use" note. |
| 4 | Swin2SR compressed x4 or SwinIR real-SR (`rocca`) | later | JPEG-heavy photos; Apache-2.0; slower, third-party exports. |
| 5 | realesr-animevideov3 | later | Fast anime for video, fixed-shape export. |
| - | APISR 4x GRL, APISR 4x DAT, DAT | skip | See 3.3 and 3.5. |

Why not APISR first, as requested: its only usable small export is 2x, its 4x export is slow and large in memory, and its licence needs a decision that Real-CUGAN and Real-ESRGAN do not.

## 5. Shared design

### 5.1 One operation, not one per model

Add **one** operation `restore_upscale`, "Restore / upscale (AI)", category Filters (next to Sharpen, so that it appears with the other quality tools; Features is the alternative), backend a new `OnnxRestore`.

Why one: the tiling, alpha, progress, cancel, alert and size-limit code are identical; a stack can swap models by changing one setting; the catalogue gains one entry instead of five. The cost is that some parameters apply to one model only. Per-model operations were rejected because each would need its own alert, tests and catalogue text for the same behaviour.

Parameters:

| Key | Label | Type | Default | Notes |
| --- | --- | --- | --- | --- |
| `model` | Model | choices: `auto`, `realcugan`, `realesrgan`, `apisr`, later `swinir`, `animevideo` | `auto` | Same wording style as Select subject. |
| `scale` | Scale | choices `2`, `4` (`3` later for Real-CUGAN) | `2` | Native scale of the chosen model. An unsupported pair is an alert on the line (for example Real-ESRGAN with 2 before `x2plus` ships). |
| `strength` | Strength | number 0 to 1.5 | 1.0 | Real-CUGAN `alpha` only. Documented as "used by Real-CUGAN; other models ignore it". |
| `denoise` | Denoise | choices `conservative`, `none`, `strong` | `conservative` | Real-CUGAN only; selects among variants installed. Added only if the variants ship (task group B). |
| `tile` | Tile size | choices `auto`, `128`, `256`, `384`, `512` | `auto` | Input pixels per tile. Auto from memory (5.2). |

Output size is `scale` times the input in both directions. Users who want 3x or a fixed width add a Resize line afterwards; the plan does not add a free-scale option in version 1.

### 5.2 Tiling with overlap and blend (shared helper)

New module `engine/core/src/tiles.rs`, pure Rust, no ONNX, so it is unit-testable without models.

- Input: an RGB `f32` or 8-bit plane set, a tile size `T`, an overlap `O`, a scale `S`, a "multiple of" `M` (padding), and a closure that maps one input tile to one output tile.
- Split the picture into a grid of tiles of `T` pixels with `O` pixels of context on each side. Edge tiles are reflect-padded to full size, then cropped back; every tile is also padded to a multiple of `M` (4 for APISR RRDB, 8 for Swin2SR, 1 otherwise) and cropped after.
- Output: tiles are written at `S` times their position. Overlap regions are blended with a linear ramp across `2·O·S` output pixels (a feather), so seams do not show; interior pixels are copied. Accumulation is done per overlap strip, not for the whole picture, to keep memory at about one output buffer plus one tile.
- Overlap per model: at least 18 pixels per side for Real-CUGAN (upstream's value), 16 for Real-ESRGAN (its README's tile pad), 16 for the others until measured. This is a starting value; the golden test below measures the seam.
- Tile size (`auto`): default 256 input pixels for Real-ESRGAN, SwinIR and APISR (measured peak 1.5 to 1.7 GB), 512 for Real-CUGAN (2x peak 2.1 GB at 512; 4x 3.8 GB, so 384 at 4x). Reduce one step when `components::memory_bytes()` is under 12 GB. These come from section 3 and are not tuned.
- Between tiles, call `crate::cancel::check_current()` and update the progress line with "tile 7 of 48". `ml::interrupt()` still ends the tile in flight. Cancel latency is therefore one tile, not one picture.
- Output size cap: refuse before running when the result would exceed a limit (proposal: 100 megapixels, a setting) with `E_BACKEND_FAILED`-class message naming the size. A 24 MP photo at 4x is 384 MP, 1.1 GB as RGB8 and 1.5 GB as RGBA8, which is more than the NFR-4 budget allows for a batch of jobs.

### 5.3 Running a model (extension of `ml.rs`)

`ml.rs` stays the owner of the runtime. Changes, kept small:

- Extract the load-and-cache part of `subject_mask` (the `LOADED` slot, `working()` stages, `RUNNING` options, error mapping) into a function that runs a closure with the `Session`. `subject_mask` becomes its first caller; there must be no behaviour change for masks (the BEN3 and BiRefNet tests must still pass without edits).
- One model stays loaded at a time, as today; a restore after a mask run evicts the mask model and the reverse. The 60 s idle drop applies.
- A per-model descriptor in the new `restore.rs`: input tensor name or index, extra scalar inputs (Real-CUGAN `alpha`), output element type (`u8` for Real-CUGAN, `f32` for the rest), scale, pad multiple, overlap, preferred tile, value clamp. The tensor names differ between files (`pixel_values`, `image`, `input`), so the engine binds the first input by position and `alpha` by name.
- Output handling: read `f32` and clamp to 0 to 1, or read `u8` directly; convert to 8-bit with rounding.
- Progress stages: add "Restoring tile n of m" to `Stage` and `status()`; keep the Core ML wording.
- Existing file-level test hooks stay: real-model tests run only with `BEDABELIZER_TEST_MODELS`.

### 5.4 Alpha, bit depth, colour

- **Alpha.** Models take 3 channels. Split RGBA: run the model on RGB, and resize alpha to the output size with Lanczos3 (the model's own artefact removal is not meant for a mask; resizing it avoids halos). Before inference, replace the RGB under fully transparent pixels with the nearest opaque colour (edge bleed), otherwise garbage colour under alpha 0 leaks into the edge. A fully opaque picture skips this. Premultiplied sources are converted to straight alpha first (`AlphaMode` exists on `Image`).
- **Bit depth.** `Image` can hold 8-bit, 16-bit and float buffers. Version 1 converts to 8-bit with `to_rgba8_vec()` (as Select subject does) and returns 8-bit; Real-CUGAN returns `u8` anyway. Documented as a limit, with a comment `shortcut: 8-bit in and out, upgrade when a 16-bit workflow asks`.
- **Grayscale and CMYK.** Whatever the image already decodes to; gray is replicated to RGB (the engine decodes to RGBA already).
- **Metadata.** Copy `metadata` and `orientation` to the result, as `remove_background` does. Pixel dimensions in EXIF, if any, are the metadata layer's business.

### 5.5 Preview proxy and video scrubbing

The preview renders a proxy (long edge `proxy_long_edge`, default 1600) and the full render follows once edits settle; `Ctx.scale` is 1.0 for full renders and below 1.0 for a proxy.

- A 4x model on a 1600-pixel proxy makes a 6400-pixel result that is slower than the full pass of a small picture, and the model sees a downsampled picture, so the preview would not show what the final result looks like.
- Rule: when `ctx.scale < 1.0`, the operation does **not** run the model. It resizes with Lanczos3 by the scale, marks the line "Preview shows a plain resize; the AI result appears when edits settle" and lets the settled full render run the model. The proxy image keeps the right dimensions, so later lines (crop, resize in pixels) behave the same. This is the main open design question (decision 4) because it makes the quick preview less informative than for masks, where the mask is scale-independent.
- Cache: the preview cache keys on source file, scale and line position (existing rule); the restore line needs `model`, `scale`, `strength`, `denoise` and `tile` in its parameter hash only through the existing params hash, so no new key work, but a task checks it.
- Video (PR #15): add the new backend id to `_stackIsSlow` so a stack with the operation waits for the settled frame (`videoSettle`, 250 ms) and runs once. Per-frame cost matters: extrapolating from the 512 × 512 measurement (0.8 s for 2x Real-CUGAN), a 1080p frame is about 6 s; extrapolated, not measured, and 4x Real-ESRGAN is far slower. Scrubbing still shows the raw frame first (`video_peek`), and a new scrub position cancels the run: the tile loop checks cancel between tiles and `interrupt()` stops the tile in flight.
- Export of a whole video through the stack is a batch problem, not a scrubbing one: it needs the output-size cap and, probably, a "skip if too slow" warning. Out of scope for version 1, noted in the risks.

### 5.6 Auto and choice rules

- `auto` picks from installed models that match the chosen `scale`. The engine cannot tell anime from photos reliably, so `auto` is deliberately simple: **Real-ESRGAN if installed, else Real-CUGAN**, and the Settings text tells the user to pick Real-CUGAN for anime. No image-content heuristic in version 1.
- `auto` **never** picks a model with a restricted licence (APISR), as it never picks BEN3. A named model that is not installed is the "not downloaded" alert, with the model's name (as `pick_model` does for BEN3).
- A model that does not offer the chosen scale is an alert on the line, caught at validation time and not at run time.

### 5.7 The "missing component" alert

- Add `Backend::OnnxRestore` to `registry.rs`, `Backends` (a new `onnx_restore` flag, true when ONNX Runtime and at least one restoration model are installed), `describe.rs` (backend string `"onnx_restore"`), `stack.rs` (`backend_name` text: "image restoration (download a model in Settings, Components)"), `conformance.rs` (skip the operation in the template run, as for `Onnx`), and `app/lib/home.dart` `_stackIsSlow` (match both `onnx` and `onnx_restore`).
- Hidden from the catalogue when not ready; alert `E_BACKEND_MISSING` on a stack that uses it, exactly like Select subject. A second alert when the chosen model is missing even though another is installed.
- Why a new backend value and not the existing `Onnx`: `Backends.onnx` is true when only a mask model is installed, so a restoration operation would show up with nothing to run, and its alert would say "background removal".

### 5.8 Settings and components

- New group `"Image restoration"` in the component list (the `group` field already drives the panel), with intro text like the Background removal one: what the operation does, that it runs on this computer, that Auto never uses licence-restricted models, a note that large pictures take long and the memory the user's machine has (reuse the `memory_bytes()` line).
- Component ids: `realcugan_2x` (folder `realcugan-2x-conservative-<rev7>`), `realcugan_4x`, `realesrgan_x4`, later `realesrgan_x2`, `apisr_rrdb_2x`, `swinir_real_x4` ... Each is a single `model.onnx` file, so `main_file()` and `model()` stay as they are. Several files per model (denoise variants) are separate ids rather than a bundle; if variants multiply, a later task can add a bundle type.
- Licence texts: `engine/core/licenses/realcugan.txt` (bilibili MIT text, copied from the pinned upstream commit), `realesrgan.txt` (BSD-3-Clause text and copyright line from the upstream repository at a pinned commit), later `apisr.txt` (GPL-3.0 plus the academic-use sentence verbatim), `swinir.txt` (Apache-2.0). The prompt shows the real terms, not a summary; `describe()["license"]` is the short label.
- ONNX Runtime remains one shared component; the restoration group depends on it the way the mask group does (the intro says so).
- The Core ML toggle: measured results (section 3) show no gain and more memory with dynamic shapes. Proposal: the restoration operation ignores the toggle and uses the CPU provider, with a one-line note in Settings, unless a later measurement with the app's own provider setup shows a gain. That needs a decision (decision 3) because the toggle's current text says it applies to ONNX Runtime in general.
- GPU: the existing "Enable GPU" setting is wgpu for seven native operations and is unrelated. ONNX Runtime GPU providers other than Core ML (CUDA, DirectML) are not in the runtime package the app downloads (NuGet CPU package; the app downloads this platform's library only). Not planned.

### 5.9 Batch and sizes

- Batch jobs share one loaded model through the existing lock, so restoration runs one picture at a time inside the process; extra parallel jobs wait on the lock but still hold their decoded inputs. Document: for restoration lines set Jobs to 1 or 2 (the batch progress line already shows the model stage).
- Output size: PNG of a 4x result is large. The 100 MP cap (5.2) applies per picture. Disk use is not checked by the app today and is not added.
- Memory: peak is roughly the model's working memory (measured above) plus the input, plus the output buffer. A 4000 × 3000 picture at 2x is 48 MP RGB8, about 144 MB for the output plus tile memory.

## 6. Licence handling summary

| Model | Code | Weights | Flag |
| --- | --- | --- | --- |
| Real-CUGAN | MIT | In the MIT repository; no separate terms | Training data undisclosed. Third-party ONNX conversion with no licence or README. `weights_pro` excluded. |
| Real-ESRGAN | BSD-3-Clause | Project releases; no separate terms found | Training data terms not checked. |
| APISR | GPL-3.0 | GPL-3.0 on the HF pages | README: "released for academic use only", disclaimer on weight distribution. Conflicts with using it in an MIT application's licence prompt. Owner decision. |
| SwinIR / Swin2SR | Apache-2.0 | Release files; no separate terms found | Training sets (DIV2K and others) not checked. Third-party exports. |
| DAT | Apache-2.0 | Google Drive / Baidu | Not on Hugging Face. |

This is not legal advice. The prompt text and the README must quote the real terms, as for BEN3.

## 7. Risks and unknowns

- Quality was not evaluated on real pictures; the order in section 4 comes from format, licence, size and speed. Task C1 and B1 include a visual check on three pictures and a recorded result before the operation is enabled.
- Real-CUGAN conversion provenance (3.1). Mitigation: owner hosting (decision 1) or a documented sanity test against the upstream `.pth` through a Python script in the PR.
- Measured speeds are from a fast machine (M4, 10 cores). A 4x Real-ESRGAN on a 12 MP photo is not interactive anywhere.
- ORT 1.31.1 (app) against 1.32.0 (my runs) and the Core ML provider's behaviour under the app's auto policy were not tested.
- Per-tile blending quality: seams are plausible but unmeasured; the seam test in the tasks is the check.
- Whole-video export through a restoration stack is not designed here.
- `Hoshino-Yumetsuki/Real-CUGAN-ONNX` is a single account's repo; if it is deleted the download breaks. Pinned revisions do not prevent deletion.

## 8. Open questions needing the owner

1. **Hosting the ONNX files.** Use third-party repos pinned by revision (fastest; supply-chain and deletion risk), or export and publish our own repo under the owner's Hugging Face account with a README and licence file (more work, clean provenance). Recommendation: third-party pinned for Real-ESRGAN (documented, parity-checked), own export for Real-CUGAN.
2. **APISR licence.** Accept GPL-3.0 weights plus the "academic use only" note for a download-on-demand model that Auto never picks, or skip APISR. Recommendation: skip until the owner has made the call; it is the last of the build-first group.
3. **Core ML for restoration.** Ignore the Settings toggle (CPU only) or honour it. Recommendation: ignore it and say so in Settings.
4. **Preview behaviour.** Plain resize in proxy previews and the AI result only on settle (recommended), or run the model on the proxy (shows something, but not the real result, and is slow at 4x).
5. **Output size cap.** 100 MP as proposed, or another number.
6. **Category.** Filters (proposed) or Features.
