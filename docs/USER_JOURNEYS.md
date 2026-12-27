# User Journeys — Astrophoto Studio

## 1. Purpose, scope, and acceptance conventions

This document describes the end-to-end user experiences for Astrophoto Studio, a local-first, browser-based deep-sky astrophotography editor. It covers:

- Every user-facing web surface: `/`, `/learn`, `/tools`, and `/studio`
- Upload, decode, analysis, editing, comparison, persistence, and export flows
- The complete 17-step pipeline, including planned Step 02 Stacking and the 16 currently active stages
- Fourteen normal journeys and eighteen adversarial journeys
- Measurable cross-cutting image-quality and interaction criteria for every stage

The product contract is **local processing**: source pixels stay in browser memory or local storage and are never uploaded. The web application uses a Rust/WASM core with WebGPU/WebGL2 display paths and 32-bit planar floating-point image data.

Two reading rules apply throughout this document:

1. **Must** statements are acceptance requirements.
2. Numeric thresholds are regression gates on explicitly described synthetic or golden fixtures. They are not universal physical guarantees for every telescope, sky, or exposure. Equivalent production fixtures may use tighter or looser domain-specific limits, but every stage must still satisfy the universal finite, geometry, identity, cache-consistency, and non-destructive-editing requirements.

### 1.1 Four-page architecture

| Surface | Role | Primary exits |
|---|---|---|
| `/` — Home | Product overview, upload entry point, sample target preview, pipeline overview, mode explanation, FAQ, install prompt | `/studio`, `/learn`, `/tools`, deep-linked sample recipes |
| `/learn` — Learn & Reference | Plain-English tutorials, target playbooks, issue troubleshooting, filter advisor, practice datasets, external sky resources, searchable glossary | Deep links into `/studio` with mode, target, preset, and step; external datasets/tools |
| `/tools` — Astronomy Tools | Curated, locally rendered catalogue of external astronomy resources; currently the planisphere and star-wheel category | External resources in new tabs; `/studio` and `/learn` calls to action |
| `/studio` — Studio | Local upload, guided or advanced editing, comparison, history, persistence, and full-resolution export | `/`, `/learn`, downloads (registers `/sw.js` for offline caching) |

The three informational pages must remain usable without launching the WASM editor. They may open Studio in a new or same-tab navigation using explicit deep links, but must not require an upload or account.

### 1.2 Exact execution architecture

The `/` homepage Step Explorer presents a raw preview image as **Step 00** (`s00.jpg`); `/studio` itself starts at **Step 01** (`Single Exposure`), followed by the remaining 16 numbered pipeline slots (17 slots total):

| Step | Stage | Active? | Branch / color space | Core contract |
|---|---|---|---:|---|
| 01 | Single Exposure | Active | Linear trunk | Immutable source/reference stage |
| 02 | Stacking | Planned | Linear trunk | Safe no-op placeholder until multi-frame stacking exists |
| 03 | Auto-Stretch (STF) | Active | Linear display transform | Temporary view transform for dark linear data; never baked into exports |
| 04 | Linear Border Trim | Active | Linear trunk | Removes black borders and changes output dimensions only when enabled |
| 05 | Background Extraction | Active | Linear trunk | Polynomial or RBF background model, optional manual samples, pollution mask |
| 06 | Star Correction | Active | Linear trunk | PSF/FWHM-aware star shaping and elongation correction |
| 07 | Color Calibration | Active | Linear trunk | Neutralizes sky/background color using non-nebula reference information |
| 08 | Deconvolution | Active | Linear trunk | Richardson–Lucy deconvolution with TV regularization and optional auto-PSF |
| 09 | Star Removal | Active | Linear fork | Produces `starless` and `stars_only` branches |
| 10 | Linear Denoise | Active | Starless branch | Multi-scale linear luminance/chroma denoising |
| 11 | Stretch (GHS) | Active | Linear → non-linear | Generalized Hyperbolic Stretch with protected shadow/highlight tails |
| 12 | Chroma Blotch Cleanup | Active | Starless branch | CIELAB chroma cleanup plus sky-masked luma denoising (default `luma_denoise = 0.35`, enabled by default when Step 12 is active) |
| 13 | Local Contrast | Active | Starless branch | CLAHE/wavelet local contrast with star and smooth-sky protection |
| 14 | Star Recomposition | Active | Merged non-linear | Merges starless result with stretched stars using Screen or Add |
| 15 | SCNR Cast Cleanup | Active | Merged non-linear | Cast suppression across 4 channels (`Green`, `Magenta`, `Red`, `Blue`) and 3 methods (`AverageNeutral`, `MaxNeutral`, `MinNeutral`), optionally shadow-weighted and lightness-preserving |
| 16 | Vibrance | Active | Merged non-linear | Selective saturation, temperature/cool-warm balance, shadow protection |
| 17 | Final Adjustment | Active | Merged non-linear | Black/white clipping, gamma, master/RGB curves, crop and rotation |

Implementation rules:

- Steps 01, 03, and 04–17 form the 16 active stages. Step 02 is explicitly planned and must not be presented as working stacking.
- If Step 09 is enabled, down-branch processing uses the starless branch and Step 14 recombines the saved stars.
- If Step 14 is enabled while Step 09 is disabled, the DAG must create a local split for recomposition rather than reading a missing or stale starless branch.
- If Steps 09 and 11 are both enabled, recomposition uses the same GHS curve as the starless image so stars are not double-stretched.
- All downstream nodes are invalidated whenever their input or their own configuration changes. Enabling, disabling, or editing any upstream step must propagate cleanly to every later enabled stage.
- Clean Start disables every processing step from 04 through 17. Turning on any isolated step must not implicitly enable unrelated steps.
- A proxy image accelerates interactive editing: long edge 2048 px on desktop and 960 px on compact viewports. Exports always rerender from the full-resolution source with configuration scaled to full dimensions.

### 1.3 Presets

| Preset | Slug | Enabled processing steps and intent |
|---|---|---|
| Clean Start (Manual) | `clean` | None of 04–17. Manual step-by-step construction. |
| Balanced Deep-Sky | `balanced` | 05, 06, 07, 08, 09, 10, 11, 12, 13, 14, 15, 16, 17. Full dark-sky workflow. |
| Heavy Side Light Pollution | `city_lp` | 05, 07, 09, 10, 11, 12, 14, 15, 16. Vignette/glow-background handling, stronger chroma cleanup, polluted-edge GHS rolloff. |
| Noisy / Short Exposure | `noisy` | 05, 07, 09, 10, 11, 12, 14, 15, 16, 17. Stronger linear and post-stretch noise cleanup, reduced sharpening emphasis. |
| Bright Core HDR | `hdr_core` | 05, 07, 09, 10, 11, 12, 13, 14, 15, 16, 17. Highlight protection and local contrast for luminous cores. |
| Widefield Milky Way | `milky_way` | 05, 07, 09, 10, 11, 12, 14, 15, 16. Horizon-glow flattening while protecting dust and star fields. |
| Already-Stretched Photo | `stretched` | 05, 12, 15, 16, 17; Auto-STF off. For JPEG, PNG, night-mode, or otherwise bright non-linear inputs. |

Preset application must preserve edit-history semantics, update the active preset label, and retain any explicit user customization state rather than silently reporting that a customized image still exactly matches the preset. Non-`CleanStart` presets automatically enable Step 04 (`LinearCrop`) when `detect_black_borders` detects dead black stacking margins; `recompute_preset_customized` explicitly exempts `LinearCrop` from mismatching the preset's nominal enabled-step mask so auto-trimmed frames remain marked as unmodified preset matches.

### 1.4 Inputs, exports, and persistence

**Input catalogue**

| Input family | Listings and supported cases | Notes |
|---|---|---|
| FITS / FITS.GZ | `.fits`, `.fit`, `.fts`; 8/16/32-bit integer and 32/64-bit float, mono/RGB, MEF, `BSCALE`/`BZERO`, `ROWORDER`, `BAYERPAT` | Gzip payload ceiling is 512 MiB decompressed. Compressed FITS tiling is not silently mistaken for readable data. |
| XISF | `.xisf`; UInt8/16/32 and Float32/64, planar or normal storage, uncompressed, zlib, zlib+shuffle, lz4, lz4+shuffle | Unsupported layouts and attachments produce actionable errors. |
| DNG and Camera RAW | `.dng`, `.cr2`, `.crw`, `.nef`, `.nrw`, `.arw`, `.srf`, `.sr2`, `.orf`, `.rw2`, `.raf`, `.pef`, `.srw`, `.kdc`, `.dcr`, `.mos`, `.mef`, `.erf`, `.3fr`, `.iiq`, `.mrw`, `.x3f` | 2×2 Bayer CFA required. DNG supports uncompressed, lossless JPEG, Deflate, lossy JPEG, and a JPEG-preview fallback for JPEG-XL DNGs when available. X-Trans is rejected with a conversion hint. |
| TIFF | `.tif`, `.tiff`; integer and floating-point gray/RGB/RGBA stacks | TIFF-based raw containers are routed through the camera-RAW/DNG path. |
| PNG | `.png`; 8/16-bit gray, RGB, or RGBA | Pixel limits apply before allocation. |
| JPEG | `.jpg`, `.jpeg`; 8-bit sRGB | Decoded directly into normalized `[0, 1]` `ColorSpace::NonLinear` sRGB (preserving its sRGB tone curve, matching PNG/WebP — **not** linearized on load); lossy and intended for quick testing or already-finished images. |
| WebP | Browser image fallback for eligible non-native-format inputs up to 20 MiB | Not a substitute for native RAW/FITS/XISF decoding. |

Invalid CR3, SER, and AVI files must never be guessed as supported image data. CR3 must point to DNG conversion; SER/AVI must explain that planetary video frames should be extracted to FITS/TIFF first.

**Exporters**

| Export | Output | Contract |
|---|---|---|
| 16-bit TIFF | Full-resolution 16-bit TIFF | Preserves final processed geometry and tones with 16-bit quantization. |
| 16-bit PNG | Full-resolution 16-bit PNG | Same, for lossless web/print interchange. |
| 32-bit float XISF | Full-resolution 32-bit floating-point XISF | Preserves floating-point range and final processed data. |
| 8-bit JPEG 95% | Full-resolution JPEG at quality 95 | Sharing output; lossy and not a substitute for archival output. |

Exports use the final selected pipeline result, not merely the interactive proxy, unless the user explicitly chooses an export-limited workflow in a future feature. Export must not bake in the temporary Auto-STF display transform.

**Persistence**

- Mode and theme preferences are locally persisted.
- Per-image editing recipes are autosaved to local browser storage, keyed by image identity and bounded against filename-key abuse.
- Raw pixel buffers are not placed in `localStorage`; optional OPFS checkpoints are limited to modest images (currently up to 4 megapixels) and remain local.
- The `[data-install-app]` PWA install modal/button is provided on `/`, `/learn`, and `/tools`; `/studio` does not show that modal but registers `/sw.js` so the editor remains usable after reload when assets are cached, subject to browser storage permissions.

### 1.5 Comparison, history, navigation, and shortcuts

- **Pan:** drag the canvas with primary or middle pointer input, or drag on touch.
- **Zoom:** mouse wheel or two-finger pinch, anchored at the pointer when supported. The HUD provides minus, percentage/100% reset, plus, and Fit controls.
- **Fit (`F`):** fit the full image to the viewport.
- **100% (`1`):** reset zoom to 1:1 and center pan.
- **Compare:** Split Wipe (`W`), synchronized Side-by-Side (`S`), blink original (`\`), and clipping overlay (`C`).
- **STF shortcuts:** `A` toggles automatic screen stretch; `L` toggles linked RGB channels.
- **Journey Grid (`G`):** switch between canvas and stage-card grid.
- **Theme (`T`):** cycle themes.
- **Undo/Redo:** `Ctrl/Cmd+Z` undo; `Ctrl/Cmd+Shift+Z` or `Ctrl/Cmd+Y` redo. A continuous drag coalesces into one history entry. A new edit clears the redo stack. Default history capacity is 50 entries.
- History restoration is unavailable while a blocking pipeline operation is in progress; the UI must indicate busy state instead of applying stale output.
- Split-wipe handle interaction takes precedence over panning. During Step 05 in **Advanced** mode only, **left-click** adds a manual sky sample, **right-click** removes the nearest manual sample within normalized radius `0.04` (or records an auto sample position in `removed_auto_points` to suppress it), and the **Clear Manual** button clears manual/suppressed samples. Dragging the pointer pans the canvas (it does not add or move samples).

### 1.6 Desktop and mobile shells

- **Desktop:** persistent top bar, pipeline sidebar, inspector, canvas, and comparison controls.
- **Compact viewport:** breakpoint is below 780 CSS pixels. The mobile shell exposes **5 tabs**: `Canvas`, `Steps`, `Adjust`, `Compare`, and `Journey`, plus a bottom drawer. Compact edits use a 960-pixel proxy and an 8-megapixel decode budget, versus desktop 2048-pixel proxy and 24-megapixel budget.
- Switching Beginner and Advanced modes must preserve every edit. Advanced exposes every step parameter; Beginner exposes scene presets, Auto Match, six main sliders, compare controls, and export.
- Switching viewport or rotating a device must not discard edits, create stale proxy output, or allow horizontal page overflow. Mobile overflow must remain within 2 CSS pixels of the viewport width.

---

## 2. Journey summary matrix

| ID | Journey | Primary entry | Key path / feature | Critical outcome | Primary acceptance signal |
|---|---|---|---|---|---|
| N-01 | First local upload to guided result | `/` or `/studio` | Upload → decode/progress → Auto Match → Beginner sliders → compare → export | A first-time user reaches a visibly improved, exportable result without sending pixels away. | File loads locally; selected stage list matches recommendation; export dimensions equal full source; no console/runtime errors. |
| N-02 | Learn recipe to guided practice | `/learn` | Target recipe/troubleshooting deep link → `/studio?target=…&preset=…&step=…` | Tutorial context survives into Studio and lands on the promised mode, target, preset, and step. | URL parameters initialize the correct sample/preset/mode; the expected step is active; recipe changes are editable. |
| N-03 | Plan and find practice data | `/`, `/learn`, `/tools` | Tools catalogue → external resource → practice datasets → Studio | Users can research equipment/targets and obtain suitable practice inputs without confusing external links with local editing. | Tools open externally in a new tab; Learn filters/search work; practice links resolve; Studio does not upload. |
| N-04 | Manual expert pipeline | `/studio` | Clean Start → Steps 04–17 → starless fork → final export | Every enabled stage contributes visibly and only selected stages execute. | Clean Start is identity through Step 17; enabling/disabling upstream recomputes downstream; output finite and deterministic. |
| N-05 | Star removal and recomposition | Studio step 09/14 | Source inspection → Starless/Stars Only/Original previews → stretch → recombine → blend/opacity tuning | Stars can be separated, stretched independently, and returned without halos, seams, or double-stretch. | Residual/grain/energy/filament gates pass; Step 14 ON with Step 09 OFF still works locally; matched-GHS error <0.02. |
| N-06 | Preset selection and Auto Match | Studio Beginner or preset controls | Review recommendation → choose any of 7 presets → customize → switch modes | Presets are understandable, deterministic starting points and never trap edits. | Recommendation order and preset enable masks match specification; mode switch preserves parameters; Clean Start has no active processing. |
| N-07 | Desktop comparison, history, and navigation | Studio canvas | Pan/zoom → Wipe/Split/Blink/Clip → slider drag → Undo/Redo → cache reuse | Iteration feels reversible, responsive, and pixel-consistent across comparisons and navigation. | Drag creates one undo entry; redo cleared by new edit; Undo restores exact prior pixels; `F`, `1`, `W`, `S`, `G`, `A`, `L` behave as labelled; focus controls yield. |
| N-08 | Mobile, PWA, and return visit | Mobile `/studio` or installed app | Compact upload → `Canvas`/`Steps`/`Adjust`/`Compare`/`Journey` tabs → autosave → reload **"Restore Edits"** prompt → export/download | The same edit survives compact interaction and a return visit without layout or storage breakage. | Overflow ≤2 px; all 5 tabs and proxy render; confirming **"Restore Edits"** restores parameters; full-resolution export succeeds or reports a clear error. |
| N-09 | Homepage staged upload handoff | `/` upload button/drop | Stage file in IndexedDB → navigate `/studio?upload=1` → consume & decode | A file selected on `/` transfers cleanly into `/studio` locally without re-picking or network upload. | Staged blob decoded with full dims; IndexedDB handoff cleared after consumption; no server upload request. |
| N-10 | Step 01 Bayer CFA re-debayering | Studio Step 01 | `undebayered-cfa` diagnostic → select Bayer pattern (`RGGB`/`BGGR`/`GRBG`/`GBRG`) → 5×5 Malvar–He–Cutler live re-debayer | Mono-labeled OSC mosaics can be re-debayered interactively without reloading the file. | Diagnostic flags mono CFA mosaic; changing Bayer pattern updates proxy immediately in linear color space; source raw mosaic stays intact. |
| N-11 | Per-step Auto, Auto-All, Solo, and lazy resync | Studio sidebar / inspector | `Auto` / `Auto-All` / `Solo` / `All` / `Off` → edit upstream → lazy downstream auto-resync → export flush | Users can isolate or auto-tune stages quickly while keeping downstream auto-tuned steps coherent at export. | `Solo` isolates one stage; `Auto-All` tunes enabled stages; export calls `flush_pending_downstream_resync_full_sync` before rendering. |
| N-12 | Step 05 diagnostic overlays & Photo Check fixes | Studio Step 05 / Photo Check | Toggle `Pollution & Signal Map Overlay` & `Show Sky Glow Model Only` → trigger Photo Check quick-fix action | Users can inspect clean/polluted/protected zones and jump directly to corrective stages from diagnostics. | Overlay clearly distinguishes glow vs. protected signal; model-only shows fitted surface; quick-fix selects/applies recommended step or preset. |
| N-13 | Inspection controls, Step Tour & double-click Fit | Studio canvas / toolbar | `RGB/R/G/B/L` channel view → `Through Step`/`Final Output` → `Original`/`Previous Step` → Step Tour playback → double-click Fit | Inspection switches expose individual channels, cumulative vs. final output, and step-by-step progression without mutating edits. | Channel filter changes display only; `Through Step` vs. `Final Output` honors active vs. full chain; double-click resets view to Fit. |
| N-14 | Custom ONNX OPFS slot management | Studio Steps 09 & 10 | Upload local `.onnx` into OPFS slot → verify cached byte size → fallback note for built-in wavelet engine | Local ONNX models persist in OPFS per slot while built-in wavelet processing remains usable offline. | File cached locally in OPFS with reported MB; built-in wavelet engine remains active when no external pass is supplied; unavailable OPFS degrades gracefully. |
| A-01 | Corrupt, truncated, and spoofed files | Upload | Wrong extension, valid magic in wrong container, truncation, mid-file syntax corruption, replacement during progress | Reject invalid data promptly with no panic, no stale success banner, and no partially rendered image. | No runtime errors; failed load does not replace a good image; error contains filename plus truncation/format hint. |
| A-02 | Gzip and pixel-budget denial of service | Upload | Compressed bomb >512 MiB; oversized dimensions; mobile vs desktop caps; DNG superpixel path | Resource limits are enforced before unbounded allocation; failure is actionable and recoverable. | Decompression stops at 512 MiB; non-DNG, non-DNG Camera RAW, non-CFA/JPEG-XL DNG, and browser raster over-cap paths rejected before allocation; DNG superpixel cap path bounded; browser raster downscale explicitly labelled (Iteration 2 fix; see Section 6); app remains interactive and can load a subsequent valid file. |
| A-03 | Unsupported format and capability gaps | Upload | CR3, SER, AVI, X-Trans RAW, JPEG-XL DNG without preview, corrupt TIFF layout, WebP fallback | Unsupported content gets specific conversion guidance, not a generic crash or silent wrong decode. | CR3 names DNG conversion; SER/AVI names frame extraction; X-Trans names Linear DNG/TIFF; JPEG-XL DNG uses preview only if valid, else explains conversion. |
| A-04 | Degenerate geometry and numeric planes | Upload / stage execution | 0×0, 1×1, extreme aspect ratios, NaN/Inf/negative, all-zero, all-saturated, mixed invalid planes | The system isolates invalid data or safely clamps it; it never propagates NaN into display, cache, or export. | No panic/OOM; every reachable output is finite and within [0,1]; tiny inputs preserve dimensions; invalid-only inputs produce a clear error or safe flat output. |
| A-05 | Hostile or partial recipe JSON and corrupted storage | Recipe restore / serialization boundary | `{}`, missing sections, unknown fields, wrong types, extreme numbers, malformed JSON, oversized recipe, storage quota/denial | Compatible partial recipes load; incompatible or malicious content is ignored/rejected safely. | Missing fields default; unknown fields are ignored; malformed/wrong-type input does not crash; load failure falls back cleanly; no code execution or unbounded allocation. |
| A-06 | Extreme and inverted GHS controls | Step 11 inspector | D=0, huge D, b at ±limits, SP/LP/HP crossed or reversed, BP extreme, negative values | Controls remain defined and monotonic; inversions clamp predictably instead of producing NaN or frozen UI. | `D=0` is identity; clamps produce finite monotonic LUTs; extreme endpoints remain finite; reset and Undo recover defaults. |
| A-07 | Recompose ON while Star Removal OFF | Step 14/09 toggles | Enable 14 independently; then disable 9 while 14 is on; preview Starless/Stretched Stars/Merged; rapid toggling | A local split supplies stars without requiring global Step 09; no stale branch or missing input. | Output changes by isolated recompose guard (>200 px on fixture), finite; toggling 9 off recomputes automatically; preview modes never show wrong branch. |
| A-08 | Zero-star and fully saturated star fields | Step 09/14/11 | Empty sky, no detectable stars, 100% saturated star cores or entire field, dense faint-star field | Detection failures degrade gracefully; saturated input cannot create invalid masks or fake structure. | No panic; stars detected may be zero; recomposition stays finite and bounded; dense faint fixture detects >80 stars; residual and grain gates hold where stars exist. |
| A-09 | Faint-linear torture input | Step 05–14 | Sky ~0.004 with ~0.0006 noise and faint nebula/star flux | Auto-GHS lifts faint sky into a usable range without blowing noise, crushing nebula, or producing coarse bands. | Faint Auto-GHS D<8.5, sky 0.06–0.16, ±1σ span ≤0.07; denoise reduces sky noise while retaining core; filament metrics remain above gates. |
| A-10 | Cache-thrashing edits and async races | Studio rapid editing | Toggle upstream steps, drag sliders, Undo/Redo, change presets, select another step while jobs are running | Output always corresponds to the latest parameters; history never captures half-applied async result; caches never serve stale branch data. | After either order of edits, final pixels match clean recomputation; one drag is one undo; busy controls do not trigger stale restores; no orphan job output. |
| A-11 | Double-stretch JPEG / Auto-STF trap | Upload / preset / Step 03, 11 | Bright JPEG or night-mode image → Auto Match → disable Auto-STF/GHS as appropriate → export | Already-bright photos are polished rather than stretched twice; linear data remains inspectable with temporary STF. | Recommendation selects `stretched`; Auto-STF is off for that preset; export does not contain STF; toggling STF changes display only, not cached source. |
| A-12 | Viewport changes, interruptions, and export/storage failure | Studio across device states | Resize/rotate across 780 px; tab suspension; download denied; quota exhausted; edit then export | Work stays coherent, failures are recoverable, and no partial file is presented as successful export. | Edits/history survive resize (proxy stays at load-time 960/2048 px); no overflow >2 px; export uses the loaded `proxy_dag` source edge and completes at full resolution or reports failure; storage denial does not block editing/export; subsequent retry succeeds. |
| A-13 | XISF decompression bomb & double-gzip nesting | Upload | Crafted XISF `zlib`/`lz4` inflated payload vs. declared `uncompressed_size`; `.fits.gz.gz` nested stream | Decompression bounds and nesting limits prevent unbounded memory expansion or opaque parser failures. | Nested gzip rejected cleanly without infinite recursion; XISF declared size and `zlib` inflation bounded by `MAX_DECOMPRESSED_BYTES` (Iteration 2 fix; see Section 6). |
| A-14 | Staged upload handoff failure | `/studio?upload=1` | Empty, expired, cleared, or blocked IndexedDB when opening `/studio?upload=1` | Missing/blocked handoff state shows a clear fallback prompt instead of blank canvas or infinite spinner. | Studio remains interactive with upload UI; no uncaught rejection; normal file picker still works. |
| A-15 | Mid-decode upload cancellation & stale `load_id` | Upload | Trigger `cancel_active_upload` or pick a second file mid-decode | Cancelled or superseded decodes cannot overwrite the canvas, status banner, or active recipe. | Only matching active `load_id` commits results; cancelling restores clean idle state or preserves previous image. |
| A-16 | Cross-image `localStorage` recipe key collision | Recipe save/restore | Two distinct files sharing the same 72-character sanitized prefix | Recipe restoration must not silently apply another image's edits or mismatch dimensions. | Prompted **"Restore Edits"** flow avoids silent overwrite; `is_recipe_compatible` rejects mismatched `schema_version`, exact `image_name`, empty enabled steps, or mismatched dimensions (Iteration 2 fix; see Section 6). |
| A-17 | Mono-source colorized export to 32-bit XISF | Export | Mono source (`is_mono_source = true`) colorized by RGB edits → export `.xisf` | Colorized mono outputs should preserve user-visible RGB data or warn explicitly before dropping channels. | `encode_xisf_f32` promotes to 3-channel RGB whenever R/G/B diverge on a mono-flagged source (Iteration 2 fix; see Section 6). |
| A-18 | Graphics fallback, `<noscript>`, & oversized `.onnx` OPFS | Studio init / Steps 09–10 | WebGPU/WebGL2 unavailable; JavaScript disabled; oversized `.onnx` upload into OPFS | Environment limitations and quota failures fail gracefully with actionable guidance instead of silent breakage. | `<noscript>` explains JS requirement; missing GPU backend fails visibly without panic; oversized `.onnx` surfaces OPFS error without corrupting edits. |

---

## 3. Normal journeys

### N-01. First local upload to a guided result

**Actor and goal.** A beginner with a linear deep-sky master wants to open a local file, understand what the app recommends, make a few safe adjustments, compare before/after, and save a finished image.

**Entry and preconditions.** The user starts on `/` or `/studio` with no image loaded. A supported FITS, FITS.GZ, XISF, DNG/camera RAW, TIFF, PNG, JPEG, or eligible WebP file is available locally.

**Flow.**

1. The user selects the upload button or drops a file onto the canvas/drop target.
2. Studio reads the file with visible progress for reading, decoding, proxy construction, and analysis. It shows a percentage and ETA rather than an indefinite spinner.
3. On success, the user sees the source preview, dimensions, detected format/bit depth, diagnostics, and a local-only confirmation. The raw image remains in the linear source state; Step 03 may provide a temporary STF view for dark linear data.
4. In Beginner mode, Studio shows a recommended preset and reason. The user clicks **Auto Match** or picks a scene tile. The selected preset enables only its intended stages (plus Step 04 `LinearCrop` automatically on non-`CleanStart` presets if `detect_black_borders` finds dead black margins) and populates adaptive parameters.
5. The user adjusts the six main Beginner sliders—sky brightness, core/highlight protection, noise smoothing, dust/cloud depth, star handling, and color vibrance. Edits update the proxy; long drags coalesce into one history entry.
6. The user checks Split Wipe, Side-by-Side, blink original, or clipping overlay, and uses Fit or 100% to inspect halos, noise, borders, and details.
7. The user exports 16-bit TIFF, 16-bit PNG, 32-bit XISF, or JPEG 95%. The export progress names the rendered stage and encodes the full-resolution result.

**Measurable success.**

- Loading produces an image with original dimensions and format label; no request sends the file to a server.
- Clean Start leaves processing steps off; a recommendation never enables an unrelated stage.
- The proxy fits within the desktop 2048-pixel or compact 960-pixel long-edge target while the full image is retained.
- Every displayed and exported output is finite and within [0,1]; export dimensions equal the final stage geometry, not the proxy dimensions.
- A successful export produces the exact extension/MIME and a filename ending in `_astro_studio.<extension>`.

**Failure and recovery.** A decode error replaces the progress UI with a specific message, preserves any previously loaded good image, and lets the user try another format.

---

### N-02. Learn recipe to guided practice

**Actor and goal.** A learner reads a target recipe or troubleshooting fix on `/learn` and wants to apply it immediately to a matching real dataset.

**Entry and preconditions.** `/learn` is reachable directly or from `/`. The user has no active Studio session or is willing to open a new linked context.

**Flow.**

1. The user selects a recipe card such as emission nebula, galaxy/bright core, heavy light pollution, or Milky Way/short exposure.
2. The card opens Studio with explicit query parameters: `mode`, `target`, `preset`, `step=<number|slug>`, optional `enable=1|true` (to turn the linked step on automatically), and `upload=1` (for the homepage staged-file handoff). Supported target aliases map as:
   - `m51`, `whirlpool`, `m31`, `andromeda` → M51 Whirlpool sample
   - `veil`, `ngc6960`, `rho` → Veil NGC 6960 sample
   - `m16`, `eagle`, `pillars`, `m42`, `orion` → M16 Eagle sample
   For example, the “green tint” issue opens Step 15 with the relevant preset/target, while “blown-out core” opens Step 11 with the HDR preset.
3. Studio loads the target sample from the app’s local/sample assets, applies the linked preset, activates the requested step, and keeps the selected mode.
4. The user reads the matching stage description, inspects an isolated effect, then switches between that step and adjacent stages.
5. The user may return to `/learn` for another recipe; opening a different deep link creates or updates the linked context without requiring an account.

**Measurable success.**

- Every recipe/troubleshooting deep link resolves to a valid target, preset slug, mode, and (where supplied) step 01–17.
- Landing on `step=N` without `enable=1` or `enable=true` does not enable step `N`; selection and enabled state remain separate concepts.
- The promised preset matches its enabled-step mask. Clean Start remains empty. `stretched` disables Auto-STF.
- Changing tutorials does not corrupt an existing local recipe or upload image content.

**Failure and recovery.** Unknown query values are ignored or replaced with documented defaults; an unsupported parameter must not produce a blank Studio or a runtime error.

---

### N-03. Plan the sky and find practice data

**Actor and goal.** A user wants a planisphere, star chart, or public dataset before editing, then wants to return to a relevant Studio workflow.

**Entry and preconditions.** The user opens `/tools` directly or from `/`, `/learn`, or `/studio` navigation.

**Flow.**

1. `/tools` renders the curated planisphere category from local configuration. Each card shows a title, summary, badge, and external opening action.
2. The user selects a resource such as a printable planisphere generator, open-source scripts, or a 3D-printable star wheel. It opens in a new tab with safe external-link attributes.
3. The user follows Learn’s dataset/search and filter links, or visits a public archive, to obtain FITS, XISF, TIFF, or camera RAW practice data.
4. The user returns to Studio and loads the downloaded file locally. The Studio can then recommend a preset based on measured image statistics rather than the source page.

**Measurable success.**

- Tools cards render from the local catalogue with correct title, summary, badge, and stable selector.
- External links open in a new tab; the catalogue page itself makes no upload request and remains usable without WASM initialization.
- Learn issue-category filters show the correct counts and empty states, and glossary search reports accurate match counts.
- No external tool is presented as built into the browser editor or as a source of automatic uploads.

**Failure and recovery.** If an external site is unavailable or a dataset is in an unsupported variant, the user sees the external browser error or Studio’s conversion hint, not a false in-app success.

---

### N-04. Expert manual pipeline from Clean Start

**Actor and goal.** An experienced imager wants deterministic, stage-by-stage control and a reproducible export.

**Entry and preconditions.** The user opens Studio, loads a linear stack, and chooses **Clean Start (Manual)** or disables every processing stage.

**Flow.**

1. The user verifies that Steps 04–17 are off and that Step 01/03 show the linear source appropriately. Step 02, if selected, shows only a planned placeholder.
2. Starting at Step 04, the user enables only the stage needed next: trim borders, extract background, correct stars, calibrate color, deconvolve, remove stars, denoise, stretch, clean chroma, add local contrast, recombine, neutralize cast, adjust vibrance, and finalize.
3. At each step, the user compares previous-step and up-to-selected output, checks stage metrics, and reads the stage description. Turning an upstream step off causes downstream pixels to revert to the exact output obtained if that step had never been enabled.
4. The user switches to the starless branch through Steps 09–13 to inspect stars-only/starless previews and seam behavior, then returns through Step 14 to the merged branch.
5. The user chooses Final Adjustment crop/rotation or curves, then exports an archival format and a sharing JPEG.

**Measurable success.**

- Clean Start produces no pixel mutation through Step 17 (bitwise equality on the source fixture); stage metrics report `Off` for disabled same-length processing stages.
- Each individually enabled toggleable stage changes the fixture by a detectable amount: max channel change >0.005 and >20 changed pixels, except crop which must visibly reduce dimensions; isolated recomposition changes >200 pixels; final adjustment changes >10,000 pixels.
- Every isolated stage renders a non-black thumbnail with mean luma >0.08.
- Upstream edit propagation produces finite outputs with dimensions updated immediately after crop.
- Exports reflect the selected final stage and full-resolution geometry, not stale cache state.

**Failure and recovery.** If a stage is not applicable—for example, no stars or degenerate dimensions—the UI keeps the image finite and explains that the stage was skipped or had no measurable target rather than silently enabling another stage.

---

### N-05. Star removal, independent star treatment, and recomposition

**Actor and goal.** A user wants clean nebula processing without halos, and controlled stars that are not over-stretched.

**Entry and preconditions.** A linear image with identifiable stars is loaded and Step 09/14 are available.

**Flow.**

1. The user enables Step 09. Preview controls switch between Starless, Stars Only, and Original without changing which branch is cached as truth.
2. Star detection and tiled fill process within the DAG. The user inspects a large star and its surrounding ring at 100% zoom for leftover cores, dark holes, or seams.
3. Steps 10–13 operate on the starless image. Step 11 stretches the starless branch.
4. The user enables Step 14. With Steps 09 and 11 enabled, stars are stretched with the matched GHS curve and merged by Screen or Add at the chosen opacity, size reduction, and saturation.
5. The user may disable Step 09 while leaving Step 14 enabled. The DAG creates a local split on demand and recomposes stars without requiring the full starless branch to remain globally active.
6. The user checks the merged result with clipping overlay and side-by-side comparison, then exports.

**Measurable success.**

- On the star-removal synthetic audit fixture, residual flux is <15% for faint stars, <10% for medium stars, and <5% for bright stars.
- The giant-star core and ring means remain within 3σ; the inpainted hole-to-sky grain ratio is in [0.70, 1.35]; the nebula center retains >90% of its flux.
- Energy conservation error between `starless + stars_only` and the source is <0.0001.
- A star-free turbulent nebula produces a false-positive star-mask ratio <3%, with 2–4 px and 4–8 px filament correlations >0.90.
- Under matched recomposition, maximum channel error versus applying the same GHS directly to the original linear data is <0.02.
- With Step 09 disabled and Step 14 enabled, the output is finite and recomposition changes at least 200 pixels on the controlled isolated fixture.
- Screen blending follows `1 − (1 − starless)(1 − stars)` and additive blending clamps to [0,1]; preview modes never change the active branch state.

**Failure and recovery.** On no-star or fully saturated inputs, the pipeline returns a finite result, reports zero/limited detections where appropriate, and allows the user to disable the stage without losing edits.

---

### N-06. Preset selection, Auto Match, and customization

**Actor and goal.** A user wants a good starting configuration for dark-sky, city-light-polluted, noisy, HDR-core, widefield, or already-stretched data without losing the ability to customize.

**Entry and preconditions.** An image is loaded and analyzed.

**Flow.**

1. Studio computes image statistics and scene cues: linearity/brightness, background asymmetry, corner/vignette glow, protected starfield/nebula fraction, highlight clipping, and native effective noise.
2. It displays a recommended preset and reason. The recommendation order handles:
   - Non-linear or already-bright images → `stretched`
   - Bright core or blown highlights without extreme pollution → `hdr_core`
   - Dense protected starfield / Milky Way structure → `milky_way`
   - Strong side glow, corner glow, or vignetting → `city_lp`
   - Elevated native luminance/chroma noise or MAD → `noisy`
   - Otherwise → `balanced`
3. The user accepts Auto Match or selects any of the seven presets directly. Preset parameters adapt to measured statistics, dimensions, and native noise where applicable. Non-`CleanStart` presets also auto-enable Step 04 (`LinearCrop`) when `detect_black_borders` detects dead black stacking borders; `recompute_preset_customized` exempts `LinearCrop` from the nominal enabled-step mask check.
4. The user customizes sliders. The UI marks the result as modified rather than pretending it still matches the unmodified preset.
5. Switching to Advanced mode preserves all parameters and reveals the individual stage values.

**Measurable success.**

- Preset slugs and names resolve exactly for all seven presets.
- The enabled-step sets match the table in Section 1.3, with `clean` having no steps and `stretched` explicitly disabling Step 03.
- Preset application never changes the source image; it only sets parameters.
- Recommendation precedence produces the expected preset on calibrated linear, polluted, noisy, widefield, bright-core, and pre-stretched fixtures.
- Switching Beginner ↔ Advanced preserves the complete `PipelineParams`, history, selected stage, and preset-customized indicator.

**Failure and recovery.** An ambiguous or tiny image may have no reliable scene cue. Studio should fall back to a safe default such as Balanced or Already-Stretched rather than enabling unrelated aggressive stages.

---

### N-07. Desktop comparison, history, and viewport navigation

**Actor and goal.** A user iteratively tunes parameters while keeping pan/zoom stable, comparing before/after, and undoing experiments safely.

**Entry and preconditions.** A loaded image and at least one enabled stage.

**Flow.**

1. The user drags to pan, scrolls or pinches to zoom, presses `F` to fit or `1` to return to 1:1/center, or uses HUD minus/percent/plus/Fit controls.
2. The user toggles Split Wipe with `W`, side-by-side with `S`, original blink with `\`, and clipping overlay with `C`. Split handle drag adjusts the divider without panning the image.
3. The user drags a GHS or other slider continuously. A drag-start snapshot is held, previews update, and release commits one history entry.
4. The user presses Undo to restore the pre-drag state and Redo to restore the committed state. Pressing `A` toggles Auto-STF, `L` toggles linked channels, `G` opens Journey Grid, and `T` cycles theme.
5. After a new edit, Redo becomes unavailable. The user may jump to an earlier history entry; all intermediate entries move to redo.

**Measurable success.**

- Keyboard shortcuts do not fire while a text field, search box, or other widget requests keyboard input.
- Undo/redo restored parameters and pixels match the recorded entry exactly, including active step, preset, and auto-sync flags.
- A continuous drag produces one undo entry; a no-op drag or unchanged snapshot produces none.
- New edit clears redo; history retains at most 50 entries by default.
- Cache signature invalidation ensures a repeated view returns identical pixels while any changed upstream configuration produces a recomputed downstream result.
- Wipe and side-by-side are mutually exclusive in the UI state when toggled, and pointer capture does not leak between handle drag, sample editing, and canvas pan.

**Failure and recovery.** If the pipeline is busy, Undo/Redo is disabled or ignored with visible busy indication; a late job result cannot overwrite the latest parameter snapshot.

---

### N-08. Mobile editing, PWA return, and export

**Actor and goal.** A phone or compact-window user wants to load a supported photo or small master, edit with touch, return later to the same recipe, and download a result.

**Entry and preconditions.** The viewport is below 780 CSS pixels, optionally installed as a PWA. A file within the compact decode budget or a DNG supported by its fallback path is available.

**Flow.**

1. The user opens `/studio` or installed app, uploads by file picker or drop/select gesture, and sees mobile-specific progress, decode errors, and actionable hints.
2. The mobile shell displays **5 tabs**: `Canvas`, `Steps`, `Adjust`, `Compare`, and `Journey`. The bottom drawer exposes presets/sliders or compare/history according to the selected tab.
3. Touch drag pans; pinch/wheel zooms; the user can switch among 1:1 reset, Fit, Wipe, Side-by-Side, Blink, and Clip using compact controls.
4. Leaving and returning to the app reloads mode/theme preferences and, when a compatible saved recipe exists in `localStorage` for the image (`available_saved_recipe`, validated by `load_recipe` and `is_recipe_compatible` for `schema_version`, exact `image_name`, non-empty enabled steps, and matching dimensions), surfaces a user-confirmed **"Restore Edits"** prompt rather than automatically overwriting the freshly loaded image state. See Section 6 for status of Iteration 2 hardening items.
5. The user exports a full-resolution file. On desktop-class hardware that is the original image rendered at full size; the interactive compact proxy limit is not used as the export resolution.
6. If download creation fails or storage is unavailable, the editor remains usable and shows an actionable message.

**Measurable success.**

- Page content does not overflow the viewport by more than 2 CSS pixels; tabs and drawer controls remain reachable without horizontal scrolling.
- Compact proxy long edge is at most 960 px; decode budget is 8 megapixels; desktop is 2048 px / 24 megapixels.
- Confirming **"Restore Edits"** restores matching parameters and enabled states; corrupted or incompatible recipes do not crash the app.
- Full-resolution export succeeds when resources permit; export failure produces a clear failure message and no misleading success status.
- PWA/offline shells do not make network uploads or require an account.

**Failure and recovery.** If the image exceeds the compact decode cap or memory is exhausted, the app reports the cap and format-specific conversion/resizing path instead of freezing or silently downscaling the source; browser raster fallbacks over `maxPixels` fail with an actionable cap error, and any `MAX_BROWSER_RASTER_EDGE = 4096` downscale is labelled explicitly as resized (see A-02).

---

### N-09. Homepage staged upload handoff to Studio

**Actor and goal.** A visitor on `/` selects a local image once and wants `/studio` to open directly into decoding that file without picking it a second time.

**Entry and preconditions.** The user is on `/` with IndexedDB available in the browser.

**Flow.**

1. The user clicks the upload entry point or drops a file on `/`.
2. `landing.js` stages the file metadata and bytes locally in IndexedDB and navigates to `/studio?upload=1`.
3. `/studio` detects `upload=1`, reads and consumes the staged entry from IndexedDB, clears it, and feeds it into the normal local decode pipeline with progress reporting.

**Measurable success.**

- The file transfers locally with no server upload request.
- `/studio` displays the correct dimensions, format label, and diagnostics for the staged file.
- Subsequent reloads do not unexpectedly re-import an already-consumed file.

**Failure and recovery.** If IndexedDB is empty, blocked, or throws, see A-14: Studio falls back to the idle upload UI with an actionable prompt rather than blocking.

---

### N-10. Step 01 live Bayer CFA re-debayering

**Actor and goal.** A user loads a mono-labeled OSC mosaic (for example, a FITS file missing or carrying an incorrect `BAYERPAT` header) and wants to recover true color interactively.

**Entry and preconditions.** A loaded mono-source image showing a 2×2 Bayer checkerboard pattern; Step 01 is selected.

**Flow.**

1. `diagnose_image` emits the `undebayered-cfa` diagnostic when the mono mosaic check detects periodic checkerboard differences.
2. In Step 01, the user selects a Bayer pattern (`RGGB`, `BGGR`, `GRBG`, or `GBRG`).
3. Studio performs live 5×5 Malvar–He–Cutler re-debayering from the raw mono source into the working linear RGB image and refreshes downstream caches and diagnostics.

**Measurable success.**

- `undebayered-cfa` fires on un-debayered mono mosaics and clears once a valid Bayer pattern is applied.
- Changing patterns updates the proxy live without requiring a file re-upload, and outputs remain linear and finite in `[0, 1]`.

**Failure and recovery.** Selecting `None (RGB / Mono)` restores the original mono representation without mutating source bytes.

---

### N-11. Per-step Auto, Auto-All, Solo/All/Off, and lazy downstream auto-resync

**Actor and goal.** A user wants quick per-stage tuning, fast isolation of a single stage, and consistent downstream auto-parameters without manually clicking Auto on every stage after each edit.

**Entry and preconditions.** An image is loaded in Studio.

**Flow.**

1. The user clicks **Auto** on an individual stage or **Auto-All** across enabled stages to compute adaptive parameters and mark those stages auto-synced.
2. The user uses **Solo** (enables only that stage), **All**, or **Off** controls to audit contributions rapidly.
3. When an upstream edit invalidates auto-synced downstream stages, Studio defers recomputation using lazy downstream auto-resync (`pending_downstream_resync_after`).
4. Before full-resolution export starts, `export_current_full_res` calls `flush_pending_downstream_resync_full_sync` so exported pixels always reflect fully synchronized downstream parameters.

**Measurable success.**

- `Solo` isolates the chosen step without leaving unrelated stages enabled; `Off` restores identity.
- Auto-synced stages track edits via `auto_synced_steps` and update `preset_customized` accurately.
- Exported pixels match a freshly synchronized DAG even when the user clicks export immediately after an upstream tweak.

**Failure and recovery.** While a blocking pipeline job runs, conflicting Auto/Solo actions wait or ignore clicks cleanly rather than interleaving stale state.

---

### N-12. Step 05 diagnostic overlays and Photo Check quick-fix actions

**Actor and goal.** A user wants to verify that background extraction removes light pollution without subtracting real nebula signal, and wants one-click jumps from Photo Check diagnostics.

**Entry and preconditions.** An image with a measurable gradient, cast, clipping, or border margin is loaded.

**Flow.**

1. In Step 05, the user toggles **Pollution & Signal Map Overlay** to inspect clean (green), polluted (red), and nebula-protected (blue) regions, and toggles **Show Sky Glow Model Only** to inspect the fitted surface directly.
2. In Advanced mode, the user optionally left-clicks to add manual sky samples, right-clicks to remove a nearby manual sample (within radius `0.04`) or suppress an auto sample (`removed_auto_points`), or clicks **Clear Manual**.
3. From Photo Check diagnostics, the user triggers a quick-fix action that navigates to the recommended step or applies the suggested preset.

**Measurable success.**

- Overlays display cleanly at the current pan/zoom without modifying cached source or exported pixels.
- Toggling **Show Sky Glow Model Only** shows the finite polynomial or RBF sky model; disabling it restores the subtracted image.
- Quick-fix actions route to the documented `fix_step` or `recommended_preset` without silent side effects.

**Failure and recovery.** On images smaller than `8×8`, `diagnose_image` returns empty cleanly rather than dividing by zero or producing spurious warnings.

---

### N-13. Inspection controls, Step Tour playback, and double-click Fit

**Actor and goal.** A user wants to inspect individual color channels, switch between cumulative and final output, compare against the immediately previous stage, play through the pipeline automatically, and re-fit the view quickly.

**Entry and preconditions.** An image with one or more enabled stages is loaded.

**Flow.**

1. The user switches the channel selector among **RGB**, **R**, **G**, **B**, and **L** (luminance) to spot color-specific noise, ringing, or gradients.
2. The user switches between **Through Step** (`UpToSelected`) and **Final Output**, and toggles compare source between **Original** and **Previous Step**.
3. The user starts **Step Tour** playback to step sequentially through active stages, then pauses or selects a stage directly.
4. The user double-clicks the canvas to trigger **Fit** immediately.

**Measurable success.**

- Channel inspection and **Original**/**Previous Step** comparison affect display only and never mutate cached stage outputs or exports.
- **Through Step** evaluates strictly through the active step; **Final Output** evaluates all enabled stages through Step 17.
- Double-click resets zoom and pan to fit the image inside the viewport without creating a history entry.

**Failure and recovery.** Changing inspection controls during Step Tour pauses or updates the view cleanly without stalling the tour or leaking pointer capture.

---

### N-14. Custom ONNX OPFS slot management (Steps 09 & 10)

**Actor and goal.** An advanced user wants to cache a local `.onnx` model file in browser OPFS slots for Star Removal (Step 09) or Linear Denoise (Step 10) while keeping offline built-in processing available.

**Entry and preconditions.** Studio is running in a browser context supporting OPFS, with Step 09 or Step 10 selected in Advanced mode.

**Flow.**

1. The user selects **Custom ONNX Slot (Local OPFS Cache)** in Step 09 or Step 10.
2. The user picks a local `.onnx` file; Studio stores it in OPFS and displays the cached filename and byte size (in MB).
3. If no external inference pass is supplied, the UI clearly states that the built-in wavelet engine remains active.

**Measurable success.**

- The `.onnx` file stays strictly local in OPFS with zero network upload.
- Cached size matches the uploaded file and survives page reload when OPFS is available.
- Selecting Custom ONNX without an external buffer never crashes or leaves the image blank; the built-in engine remains active.

**Failure and recovery.** When OPFS is unavailable or quota fails, the inspector displays **"Built-in Wavelet Engine (OPFS Cache Unavailable)"** and keeps editing functional (see A-18 for oversized `.onnx` handling).

---

## 4. Adversarial journeys

### A-01. Corrupt, truncated, and spoofed uploads

**Threat model and entry.** A user uploads a damaged download, a file renamed from `.bin` to `.fits`, a valid PNG magic prefix inside a `.tif`, a truncated FITS/XISF/TIFF/DNG, a TIFF with a false `.dng` extension, or selects a second file while the first decode is still running.

**Expected flow.**

1. Format detection follows the exact precedence: **Gzip magic** → **FITS / XISF magic** → **Camera RAW extension** → **PNG / JPEG / TIFF magic** (with the `DNGVersion` TIFF tag routing TIFF containers to the DNG decoder).
2. Truncation is detected from declared dimensions, header blocks, strip/tile byte counts, or decoder EOF. It must not allocate buffers solely from untrusted dimensions.
3. The failed load leaves the previous good image and recipe intact. The loading progress and banner transition to a single error state naming the file.
4. The error hint state distinguishes truncated/EOF files and suggests checking the download or saving a standard alternative.
5. The user can immediately load a valid file without reloading the app.

**Acceptance criteria.**

- No panic, frozen WASM, infinite loop, or uncaught runtime error on any fuzz/corrupt case.
- No stale success banner, no partial canvas replacement, and no invalid `NaN`/`Inf` pixels observed.
- Error text names the uploaded file and includes an actionable next step when the class is known.
- If the first upload is superseded by a second file, only the active load ID may update the canvas/status.

---

### A-02. Gzip bombs and pixel-budget exhaustion

**Threat model and entry.** A tiny `.fits.gz` or `.xisf.gz` expands without bound; a small file declares gigapixel dimensions; a user opens an oversized image on a compact viewport and then rotates or resizes to desktop; a DNG is much larger than the interactive pixel cap.

**Expected flow.**

1. Gzip streams decompress in bounded chunks and stop as soon as the decompressed payload exceeds 512 MiB. The error says the payload exceeds the limit.
2. For non-DNG native raster/astro formats, declared pixel count is checked against the active browser cap before pixel buffers are allocated. The cap is 8,000,000 pixels below 780 CSS pixels and 24,000,000 pixels otherwise. Non-DNG Camera RAW (`rawloader`) enforces the same cap on the cropped sensor area before plane extraction or debayering, and non-CFA DNGs (`PlanarRgb`/`Mono`) enforce it before plane allocation (**FIXED**; see Section 6).
3. For DNG CFA sources, when active source pixels exceed the cap, the decoder switches to 2×2 superpixel debayering, with a hard active-dimension ceiling of 160,000,000 pixels. The 2×2 superpixel output dimensions are also validated against `max_pixels` before allocation, and JPEG-XL DNG previews decode under the same cap (a cap error is surfaced directly rather than replaced by a missing-preview message) (**FIXED**; see Section 6).
4. On the browser Canvas raster fallback (`web/file_bridge.js`), decoded dimensions are checked against the active `maxPixels` cap before canvas allocation and drawing; over-cap images return an actionable `pixelCapExceeded` error that Studio surfaces instead of the generic decode error. Images within the cap whose longest edge exceeds **`MAX_BROWSER_RASTER_EDGE = 4096`** are downscaled to fit 4096 px and explicitly labelled `resized from WxH` rather than silently downscaled (**FIXED**; see Section 6).
5. The app remains responsive and accepts a subsequent valid file.

**Acceptance criteria.**

- Decompression attempts stop at or before the 512 MiB limit; no multi-gigabyte allocation occurs.
- Over-cap TIFF/PNG/JPEG/XISF/FITS, non-DNG Camera RAW, non-CFA DNG, JPEG-XL DNG preview, and browser raster fallback paths fail with a clear cap message before large allocation; any browser raster downscale is explicitly labelled.
- DNG superpixel mode is selected deterministically for over-cap CFA fixtures, its output dimensions are capped, and output is finite.
- The UI does not equate “decode still running” with a frozen page; progress/cancel/error remains responsive.
- Viewport changes do not retroactively invalidate a loaded image or silently change its pixel dimensions.

---

### A-03. Unsupported formats and feature gaps

**Threat model and entry.** The user uploads Canon CR3, SER/AVI planetary captures, Fujifilm X-Trans RAW, a DNG 1.7 JPEG-XL-compressed file without an embedded preview, an unsupported TIFF/PNG pixel layout, a malformed XISF, or a WebP that only the browser decoder can handle.

**Expected flow.**

1. CR3 is rejected with guidance to convert to DNG using Adobe DNG Converter or `dnglab`.
2. SER and AVI report that they are planetary video containers and suggest extracting frames as FITS/TIFF.
3. X-Trans rejection identifies the unsupported CFA and points to Linear DNG or 16-bit TIFF export from a supported demosaicer.
4. A JPEG-XL DNG with a valid embedded JPEG preview may load as an explicitly labelled preview fallback. Without a usable preview, the error asks for Lossless/Uncompressed DNG re-export.
5. Eligible browser-fallback formats under 20 MiB, such as WebP, use Canvas decoding; native RAW/XISF/FITS/DNG extensions do not silently downgrade to Canvas.
6. If the native decoder fails for a recoverable raster case, the fallback is attempted only once and the original error is preserved if it also fails.

**Acceptance criteria.**

- No unsupported file is decoded as a different known format solely because of its extension.
- Hints contain the conversion/action keywords: DNG for CR3, frame extraction for SER/AVI, Linear DNG/TIFF for X-Trans, and Lossless/Uncompressed DNG for JPEG-XL DNG.
- JPEG-XL DNG preview loads are labelled as previews rather than raw data.
- No repeated fallback loop, no raw upload, and no app crash on malformed XISF/TIFF layouts.

---

### A-04. Degenerate geometry and invalid numeric planes

**Threat model and entry.** Inputs include `0×0`, `1×1`, `1×N`, extreme aspect ratios, huge headers, NaN/Inf/negative pixel values, all-zero images, all-saturated images, one valid channel with two invalid channels, and images containing only a flat color.

**Expected flow.**

1. `AstroImage::from_planes` validates non-zero dimensions, checked width×height arithmetic, and channel lengths only; **finite/range sanitization** (`NaN`/`Inf`/clamp) is performed at the decode and pipeline stage boundaries, not inside `from_planes` itself. Degenerate dimensions that cannot be represented are rejected with a geometric error; 1×1 inputs proceed through stages without divide-by-zero, and `diagnose_image` returns an empty list for any image smaller than `8×8` while emitting `clipped-blacks` / `blown-highlights` diagnostics for images `≥ 8×8`.
2. Float inputs with NaN/Inf are rejected or sanitized at the decode boundary. Any counter or normalization that could divide by zero has a bounded fallback.
3. All-zero and all-saturated fields render as flat but valid images; metrics either report no usable signal or return bounded zeros rather than NaN.
4. Stage processing clamps values before exponentiation, normalization, and color conversion. Every output channel is finite and clamped to [0,1] after each stage.
5. The UI displays a diagnostic state for “no usable signal / saturated input” and allows export of the valid deterministic result or loading another file.

**Acceptance criteria.**

- No arithmetic overflow, zero-division panic, index-out-of-bounds, or stage loop hang.
- For reachable outputs: `v.is_finite()` and `0.0 <= v <= 1.0` for every sample.
- 1×1 images preserve consistent geometry through stages that do not change dimensions; crop never produces 0×0 output.
- All-zero/all-saturated images produce deterministic, finite outputs and non-crashing exports.
- NaN/Inf/negative inputs never survive into cache, display textures, or exports.

---

### A-05. Hostile, partial, and unknown recipe JSON

**Threat model and entry.** A stored recipe is truncated, contains invalid JSON, wrong field types, deeply nested/oversized values, unknown future fields, omitted sections, `null`, out-of-range numbers, an out-of-range enum/step index, or an enormous list of auto-synced step indices. The browser also denies storage access or reports quota exhaustion.

**Expected flow.**

1. The serialization contract treats recipe JSON as untrusted data, never as code.
2. Partial objects such as `{}` or a step containing only one changed parameter fill missing config fields from defaults. Unknown future fields are ignored so forward-compatible recipes do not destroy unrelated settings.
3. Malformed syntax or wrong-typed known fields fails recipe restoration; Studio starts with a clean/default edit state and does not partially apply a half-parsed recipe.
4. Stored step-index lists are validated element-by-element; values outside 0–17 are ignored, and duplicate/augmented booleans are bounded before use.
5. **Actual restoration UX (hardened in Iteration 2):** when a stored recipe exists in `localStorage` for the sanitized key, `load_recipe` rejects any entry whose `schema_version != RECIPE_SCHEMA_VERSION`, and `is_recipe_compatible` additionally verifies exact `image_name`, non-empty `enabled_processing_steps()`, and matching `image_dims` (or legacy `[0, 0]`). Compatible recipes populate `available_saved_recipe` and display a user-confirmed **"Restore Edits"** prompt rather than automatically overwriting the freshly loaded image state (see Section 6).
6. Numeric parameters are clamped or validated at the stage boundary, especially values that bypass UI sliders. If `localStorage` is unavailable or full, editing continues in memory and the user sees a non-fatal persistence notice.

**Acceptance criteria.**

- `{}` and all 15 config-level `{}` forms deserialize to defaults; a partial GHS object preserves defaults for unspecified fields.
- Unknown fields are ignored without error; malformed JSON and wrong types are rejected without panic.
- No file, network, or code execution is triggered by recipe content.
- Bounded recipe key length, bounded auto-sync list handling, and no main-thread freeze on large/corrupt values.
- A rejected or mismatched recipe never changes the image; storage failure never blocks local editing or export.

---

### A-06. Extreme and inverted GHS sliders

**Threat model and entry.** The user or a loaded parameter object supplies `D = 0`, very large `D`, `b = -5` or `15`, `SP` below/above its valid range, `LP > SP`, `HP < SP`, `HP > 1`, `BP < 0` or very high, negative values, or a combination intended to break monotonicity.

**Expected flow.**

1. The core applies documented clamps: `D` in `[0, 20]` via `sanitize_unit_or` (non-finite inputs fall back to `0.0`; `D = 0` is exact identity when `BP = 0`, otherwise black-point-normalized identity), `b` in [-5, 15], `SP` in [1e-5, 0.999], `LP` in [0, SP], `HP` in [SP, 1], and `BP` in [0, 0.5]. Internal `ghs_shape` / `ghs_slope` evaluations also guard bases and outputs against non-finite values (**FIXED** in Iteration 2; see Section 6).
2. `D` is exponentiated for the transfer function; extreme values clamp cleanly to finite endpoints even when loaded from untrusted recipe JSON.
3. The LUT is evaluated with finite normalization; a zero or near-zero output span falls back to an identity or bounded constant rather than dividing by zero.
4. UI slider bounds prevent accidental invalid combinations, while the core still clamps values loaded from recipes or future tools.
5. Reset restores the stage defaults without changing the stage’s enabled flag; Undo restores the prior valid state.

**Acceptance criteria.**

- `stretch_factor = 0` returns exact identity when `black_point = 0`, or the black-point-normalized input unchanged within floating-point tolerance when `black_point > 0`.
- For the faint and bright fixtures, Auto-GHS remains within the regression gates in A-09.
- LUT values are finite and non-decreasing on a sampled ramp; maximum adjacent step is <0.05 on the faint ramp fixture.
- Extreme and crossed inputs never produce NaN/Inf, never hang, and never leave the canvas black without a recoverable status.
- Reset succeeds even after extreme values and preserves enabled state.

---

### A-07. Recompose enabled while Star Removal is disabled

**Threat model and entry.** A user has Step 14 enabled but Step 09 off—perhaps inherited from a loaded recipe, after toggling Step 09 off, or by selecting Step 14 from a clean state. They cycle the step previews and then toggle Step 09 back off.

**Expected flow.**

1. Selecting Step 14 enables only its own stage; it does not silently assert global Step 09.
2. The DAG detects that the global starless branch is absent and constructs a local split for recomposition from the upstream image and the extracted star residual.
3. Preview modes expose Merged, Starless Only, and Stretched Stars without persisting a fake Step 09 state.
4. If Step 09 is later disabled after having been on, the cache invalidates all downstream generations and Step 14 recomputes from the local split, never from the disabled branch’s stale output.
5. If Step 09 and Step 11 are both on, Step 14 switches to matched-GHS recomposition; if not, it uses the standalone star stretch path.

**Acceptance criteria.**

- Step 14 ON / Step 09 OFF is a supported path, not an error or no-op: controlled fixture changes >200 pixels and remains finite.
- Re-enabling/disabling Step 09 changes the cache signature and produces output matching clean recomputation under the final parameter set.
- Recompose result has no `NaN`, no stale starless image, and no dimension mismatch.
- Matched-GHS path agrees with direct GHS within max channel error <0.02.

---

### A-08. Zero-star and 100%-saturated star fields

**Threat model and entry.** Inputs include a star-free sky, a star-free nebula, a synthetic nebula with no stars, a field with only undetectable faint stars, a star core saturated at 1.0, an entire field saturated at 1.0, and a dense 100-star faint field.

**Expected flow.**

1. Star detection uses bounded thresholds and candidate limits; zero detections is a valid result.
2. Star removal with no candidates returns the starless branch unchanged and an empty stars-only branch, rather than dividing by a zero mask count or inventing stars.
3. Fully saturated cores do not create invalid negative residuals; the star residual is bounded and recomposition cannot exceed 1.0.
4. The user sees stage metadata such as zero stars or a saturated-input diagnostic and can skip star removal/recomposition.
5. Dense faint-star processing remains bounded by tile and candidate budgets.

**Acceptance criteria.**

- Zero-star fixtures complete without panic; false-positive mask ratio stays <3% on the star-free turbulent nebula.
- On the faint dense fixture, >80 stars are detected; residual thresholds for stars still hold on fixtures that contain stars.
- Fully saturated field output remains finite and clamped; no `NaN` from `1 - starless` denominators.
- Starless/stars-only energy conservation remains <1e-4 where mathematically defined; degenerate cases may return identity but remain bounded.
- No memory blow-up from candidate lists or tiles.

---

### A-09. Faint-linear torture input

**Threat model and entry.** A very dark linear stack has sky near 0.004, noise sigma near 0.0006, a faint nebula near 0.005–0.06, and low-flux stars. A user runs background extraction, star handling, denoise, Auto-GHS, chroma cleanup, local contrast, and the starless merge.

**Expected flow.**

1. Auto-STF shows the image clearly for inspection without mutating cached data.
2. Background extraction removes gradients without clipping the linear sky to zero and keeps channels near a shared pedestal.
3. Deconvolution/denoise must not amplify sky noise; denoise reduces the sky floor while protecting the nebula core.
4. Auto-GHS chooses a stretch that brings the sky into a visible mid-dark range without using the maximum D.
5. Chroma/local contrast act on the starless branch with sky masking, then recomposition restores stars without over-stretching them.

**Acceptance criteria.**

- Auto-GHS on the faint fixture: `stretch_factor < 8.5`, stretched sky in [0.06, 0.16], ±1σ sky span ≤0.07, monotonic LUT with max coarse step <0.05.
- Bright-fixture Auto-GHS lands sky in [0.09, 0.16].
- Linear denoise reduces sky standard deviation to ≤0.55× before and preserves nebula core >92%.
- Post-stretch sky luma denoise reduces sky noise below 0.85× before while changing the core by <0.01.
- Background extraction yields zero clipped sky pixels on the clean pedestal fixture and channel median spread <0.0005.
- After the full star-free pipeline, 2–4 px filament correlation is >0.65 and local-texture patch CV is <0.30.
- On the non-star-free removal fixture, residual, grain, energy, and nebula-retention gates from N-05 also pass.

---

### A-10. Cache thrashing, rapid edits, and async races

**Threat model and entry.** The user rapidly toggles Steps 04–17, alternates GHS presets, drags a slider through dozens of values, switches Step 09 off while Step 14 is on, presses Undo/Redo while a job is running, and switches between desktop and mobile tabs. Multiple pipeline jobs may finish out of order.

**Expected flow.**

1. Every edit updates `PipelineParams` and invalidates nodes whose input generation or configuration no longer matches.
2. Continuous slider drags update previews but commit one history entry at release.
3. The pipeline runner processes only the latest requested target state; a result for an older parameter snapshot is discarded or tagged stale and cannot update the canvas, DAG cache, thumbnail strip, or export state.
4. While busy, Undo/Redo is disabled or deferred; when the job finishes, the displayed result corresponds to the current parameters, not the oldest running job.
5. Branch-specific caches (starless, stars-only, chroma, local contrast, recompose) use input generation plus their own config in the key. A reused node must match both.
6. Forcing a fresh DAG and applying the same final parameter sequence produces the same pixels as the incremental/rapid sequence.

**Acceptance criteria.**

- After either order of toggling upstream steps, final output equals a clean recomputation within floating-point tolerance (ideally bitwise).
- One drag equals one undo entry; no-op drag adds none; new edit clears redo.
- Undo restores exact prior parameters/pixels; Redo restores the undone state; intermediate jump moves later states to redo.
- No stale output appears after a newer edit, including at branch merge Step 14 and final Step 17.
- The proxy remains within its documented dimension budget and no cache growth causes runtime errors or cross-image contamination.
- Rapid toggles do not create duplicate tiles, leaked progress banners, or stale export results.

---

### A-11. Double-stretch JPEG and Auto-STF trap

**Threat model and entry.** A user uploads a bright JPEG, phone night-mode photo, or already-stretched PNG; JPEG, PNG, and WebP are decoded directly into normalized `[0, 1]` `ColorSpace::NonLinear` sRGB (preserving their sRGB tone curve — **not** linearized on load). A second scenario is a dark linear stack where a user toggles Auto-STF and expects STF to be baked into an export.

**Expected flow.**

1. `is_likely_pre_stretched` recognizes non-linear input or high median/MAD and recommends `PreStretchedPhoto`.
2. Applying that preset disables Auto-STF and enables only background extraction, chroma cleanup, SCNR, vibrance, and final adjustment.
3. Manual GHS remains available in Advanced mode for repair, but the default path does not apply a second strong stretch. If the user enables it, the UI shows the active GHS step and the user can Undo.
4. For dark linear data, Auto-STF is a display-only transform controlled by Step 03. Enabling/disabling it changes the preview, and the STF flag is not serialized as a pixel operation in export.
5. The exported file reflects the processed linear/non-linear state without a hidden display stretch; if a non-linear processed image is exported, that output is already in the expected display space from Step 11–17.

**Acceptance criteria.**

- Bright JPEG/PNG/night fixture recommendation is `PreStretchedPhoto`; its enabled mask excludes Step 11, 06, 08, 09, 10, 13, and Auto-STF.
- Toggling Auto-STF on the linear fixture changes the displayed image (mean difference >0.15, max >0.25, >10,000 changed pixels in the isolated Step 1 comparison) while leaving cached stage pixels and exported stage data unchanged.
- Exporting a dark linear image with only STF enabled preserves the linear pipeline output, not the on-screen STF preview.
- The user can still reach GHS in Advanced mode and reset/undo without corrupting the preset-customized state.

---

### A-12. Viewport changes, tab interruption, and export/storage failure

**Threat model and entry.** A user starts on a compact viewport, rotates to landscape or resizes past the 780 px breakpoint, switches tabs during decode/export, loses storage permission/quota, blocks downloads, or edits while an export is pending. The device may suspend timers/animations mid-job.

**Expected flow.**

1. The upload prepares the full-resolution image and `proxy_dag` according to the viewport at load time (960 px compact or 2048 px desktop). Note: **`proxy_dag` is not rebuilt on subsequent resize/rotation** — it remains at its load-time resolution while CSS/shell layout adapts without losing parameters or history.
2. The responsive shell switches between desktop panels and mobile tabs; controls remain reachable and the document width stays within viewport width.
3. If the tab is suspended, asynchronous work resumes from the latest state; no stale completion overwrites newer edits. Completed export downloads remain user-initiated and do not run without a click.
4. If storage is denied or `setItem` throws quota/unavailable, the app records a persistence warning and continues in-memory; editing and export still work.
5. If blob/anchor download creation fails, the export job clears its busy state and reports an error. The original image and edits are untouched, and a retry works.
6. Changing viewport during export does not cause full-res export to rerender at proxy resolution; `export_current_full_res` derives its `proxy_edge` reference from `self.proxy_dag.as_ref().map(|d| d.source().width.max(d.source().height))` (falling back to the viewport constant only when `proxy_dag` is `None`), preventing scaling mismatches across a 780 px resize (**FIXED** in Iteration 2; see Section 6).

**Acceptance criteria.**

- No horizontal overflow beyond 2 CSS pixels at compact widths after switching tabs, tabs/drawers, or comparing.
- Parameters, history, and recipe identity survive viewport mode changes and background-tab resume.
- Export output dimensions equal final full-resolution stage dimensions, independent of the proxy limit; scaling uses full-dimension parameter adaptation.
- Failed or interrupted export never reports success and never deletes the active recipe; failed storage never blocks editing or export.
- A later valid file/export/storage retry succeeds without page reload.

---

### A-13. XISF decompression bomb and double-gzip nesting

**Threat model and entry.** A crafted `.xisf` declares an enormous `uncompressed_size` on a `zlib`- or `lz4`-compressed data block, or a user uploads a doubly compressed `.fits.gz.gz` stream.

**Expected flow.**

1. Nested gzip streams are not unwrapped recursively without bound; a second gzip payload inside `.fits.gz.gz` should fail cleanly with a format error rather than looping or exhausting memory.
2. XISF decompression rejects declared `uncompressed_size > MAX_DECOMPRESSED_BYTES`, caps initial `zlib` buffer preallocation at 16 MiB, and bounds `zlib` inflation via `.take(MAX_DECOMPRESSED_BYTES as u64 + 1)` (**FIXED** in Iteration 2; see Section 6).

**Acceptance criteria.**

- Double-gzip files fail deterministically without hanging or unbounded recursion.
- App remains responsive and able to load a valid file after rejection.

---

### A-14. Staged upload handoff failure (`/studio?upload=1`)

**Threat model and entry.** A user navigates directly to `/studio?upload=1`, reloads after the staged entry was already consumed, clears site data, or opens in a context where IndexedDB is blocked or throws.

**Expected flow.**

1. Studio checks IndexedDB for the staged upload record.
2. If no record exists or IndexedDB access fails, Studio clears any waiting state and renders the standard idle upload screen with a non-fatal notice.

**Acceptance criteria.**

- No infinite loading spinner, blank canvas, or uncaught promise rejection.
- Subsequent manual upload via file picker or drag-and-drop works normally.

---

### A-15. Mid-decode upload cancellation and stale `load_id` rejection

**Threat model and entry.** The user triggers `cancel_active_upload` while a large FITS/DNG/XISF file is decoding, or initiates a second file upload before the first decode finishes.

**Expected flow.**

1. Cancelling or starting a new load advances the active `load_id` token.
2. Late completions or errors from superseded `load_id` values are discarded silently and cannot mutate `full_image`, `proxy_dag`, status banners, or `available_saved_recipe`.

**Acceptance criteria.**

- Only the current active `load_id` may commit decoded pixels, diagnostics, or error banners.
- Cancelling leaves any previously loaded image and edits untouched (or returns cleanly to the empty upload screen).

---

### A-16. Cross-image `localStorage` recipe key collision

**Threat model and entry.** Two distinct files share the same first 72 sanitized ASCII characters (for example, long observatory archive filenames differing only in a trailing timestamp or filter suffix).

**Expected flow.**

1. Because `recipe_key(image_name)` truncates to 72 sanitized characters, a second file sharing that prefix can read the first file's stored JSON from `localStorage`.
2. `load_recipe` rejects mismatched `schema_version != RECIPE_SCHEMA_VERSION`, and `is_recipe_compatible` requires exact `recipe.image_name == image_name`, non-empty `enabled_processing_steps()`, and matching `image_dims` (or legacy `[0, 0]`) before populating `available_saved_recipe` (**FIXED** in Iteration 2; see Section 6).
3. Compatible recipes still surface the user-confirmed **"Restore Edits"** prompt instead of auto-applying edits silently.

**Acceptance criteria.**

- Opening a colliding filename neither silently overwrites the freshly loaded image state nor offers the other file's recipe in **"Restore Edits"**.

---

### A-17. Mono-source colorized export to 32-bit XISF

**Threat model and entry.** A user loads a mono-flagged image (`is_mono_source = true`), applies RGB-divergent edits (for example, color calibration, SCNR, or RGB curves), and exports to 32-bit floating-point XISF.

**Expected flow.**

1. When all channels remain equal, mono XISF export preserves exact values.
2. When user edits diverge R/G/B on a mono-flagged source (`!(image.r == image.g && image.g == image.b)`), `encode_xisf_f32` promotes the export to 3-channel RGB instead of silently dropping G and B (**FIXED** in Iteration 2; see Section 6).

**Acceptance criteria.**

- Export never crashes or produces NaN; colorized mono edits preserve all three channels in exported 32-bit XISF.

---

### A-18. WebGPU/WebGL2 unavailable, `<noscript>` fallback, and oversized `.onnx` OPFS upload

**Threat model and entry.** Studio opens in a browser with WebGPU/WebGL2 disabled or unsupported, with JavaScript disabled, or a user tries to store an oversized `.onnx` file in OPFS on Steps 09/10.

**Expected flow.**

1. With JavaScript disabled, `/studio` displays a `<noscript>` message explaining that local browser editing requires JavaScript; informational pages (`/`, `/learn`, `/tools`) remain readable.
2. If no GPU backend (WebGPU or WebGL2) can initialize, Studio reports the environment limitation instead of panicking silently.
3. If an `.onnx` upload exceeds browser OPFS quota or fails to write, the error is surfaced cleanly while keeping the image, edits, and built-in wavelet engine intact.

**Acceptance criteria.**

- No silent white screen with JS disabled; graceful fallback messaging on missing GPU backends; failed `.onnx` writes never corrupt existing cached models or active edits.

---

## 5. Cross-cutting image-quality acceptance criteria by stage

### 5.1 Universal gates for every stage and export

These gates apply in addition to stage-specific checks:

1. **Finite/unit output:** every visible, cached, or exported R/G/B sample is finite and within [0,1], except internal pre-clamp linear intermediates where the stage contract explicitly permits otherwise; no NaN/Inf may cross a cache or display boundary.
2. **Geometry:** width and height match the input unless the enabled stage is a crop/resize operation; crop must never yield zero dimensions and metadata must follow the resized result.
3. **Non-destructive source:** the source image and raw mosaic remain unchanged; disabling a stage returns the exact output of the pipeline without that stage enabled.
4. **Clean Start identity:** with Steps 04–17 disabled, no processing stage mutates source pixels; in particular Step 05–17 must not be executed merely because a tab is viewed.
5. **Cache consistency:** identical input generation plus identical stage config yields identical output; any upstream config/enable change invalidates all downstream nodes. A fresh DAG recomputation must agree with an incrementally cached result.
6. **Visibility and isolation:** each toggleable stage produces a measurable effect on the controlled fixture when individually enabled. A stage must not mutate the image while its enable flag is false.
7. **UI safety:** no stage can leave the app permanently busy, black without explanation, horizontally overflowing beyond 2 CSS pixels on compact layouts, or silently export a stale/proxy image.
8. **Export fidelity:** 16-bit formats match final-stage geometry and quantize within one 16-bit LSB per channel; 32-bit XISF preserves floating-point values within its encoding precision; JPEG 95 is lossy but must preserve geometry, be finite, and report encoding failure rather than emit a broken success.

### 5.2 Per-stage gates

| Step / stage | Measurable quality and behavior criteria |
|---|---|
| **01 Single Exposure** | Source planes are preserved exactly (zero difference for shape/values). Output remains linear. On the dark golden source, raw median is <0.05 while Step 03 preview is visibly different. Clicking/selecting Step 01 never enables processing. |
| **02 Stacking (planned)** | Placeholder evaluates safely with source dimensions unchanged and output finite/unit. No single-exposure user should believe frames were stacked. Once implemented, it must accept multi-frame inputs without changing single-exposure behavior. |
| **03 Auto-Stretch (STF)** | Display-only transform: toggling does not alter cached stage pixels or exported pixels. On the dark linear fixture, STF preview differs from raw display with mean difference >0.15, max >0.25, and >10,000 changed pixels; `A` toggles it; `L` toggles linkage. On already-stretched preset, STF is off by default. |
| **04 Linear Border Trim** | When enabled on the controlled bordered fixture, output width and height are strictly smaller than the source and the selected border region is gone; when disabled, source dimensions/values are unchanged. Crop bounds are normalized, finite, ordered, and cannot produce 0×0. |
| **05 Background Extraction** | On the gradient fixture, gradient after extraction is <0.4× before for the supported model in the isolated check (and <0.25× on the phase-2 Poly/RBF test fixtures). Default model is degree-2 polynomial; clean sky has zero clipped pixels and channel median spread <0.0005. In **Advanced** mode only, **left-click** adds a manual sample, **right-click** removes the nearest manual sample within normalized radius `0.04` (or suppresses an auto sample via `removed_auto_points`), and **Clear Manual** resets them; dragging pans the canvas. Pollution mask remains finite and correctly bounded. |
| **06 Star Correction** | On the controlled sample, >5 stars are detected and FWHM after ≤ FWHM before. On the dense faint fixture, >80 stars are detected; the sky ring around a star is not lifted above sky +0.5σ. Faint and many-star fields must not trigger a false floor lift or unstable PSF amplification. |
| **07 Color Calibration** | Isolated result neutralizes background channel spread to <0.002. On the Hα-nebula test, the applied red gain remains within 0.85–1.15, demonstrating that nebula emission is not mistaken for an illumination cast. Output finite and linear. |
| **08 Deconvolution** | Isolated sharpness after > before. On the Moffat PSF fixture, TV-regularized sky noise ratio after/before is <1.05; the symmetric PSF's horizontal and diagonal samples differ by <0.025. Auto-PSF result differs from a manual-PSF control by >0.001, proving measured FWHM is applied. No ringing/negativity beyond allowed clamp. |
| **09 Star Removal** | Faint/medium/bright residual flux limits <15%/<10%/<5%; giant core and ring means within 3σ; hole/sky grain ratio in [0.70,1.35]; nebula retention >90%; `starless + stars = original` max error <1e-4. Star-free nebula false-positive mask <3%, filament correlations >0.90. Zero-star inputs return bounded branches without panic. |
| **10 Linear Denoise** | Linear sky standard deviation drops to ≤0.55× before while nebula core retains >92% of pre-denoise value on the fixture. Noise reduction must not introduce non-finite values or visible tiling seams; disabled output equals input. |
| **11 Stretch (GHS)** | Faint Auto-GHS: D<8.5, sky in [0.06,0.16], ±1σ span ≤0.07. Bright Auto-GHS: sky in [0.09,0.16]. Output LUT monotonic with max adjacent step <0.05 on the faint ramp fixture. `D=0` is exact identity when `BP=0` (black-point-normalized identity otherwise). Lower HP compresses the 99.5th percentile more than HP=0.95; higher D lifts the median. BP-subtracted warm-color saturation tracks the expected ratio within 0.15 and exceeds raw saturation by >5%. Clamps cover SP/LP/HP/BP/b and `D` in `[0, 20]` with non-finite sanitization (Iteration 2 fix; see Section 6). |
| **12 Chroma Blotch Cleanup** | Isolated chroma noise after ≤ before. On the post-stretch sky fixture, sky luma standard deviation drops to <0.85× before with core change <0.01 when luma denoise is enabled. Output remains finite/unit and preserves fine luminance structure; disabled output equals input. |
| **13 Local Contrast** | Isolated local contrast after >1.08× before on the fixture. CLAHE sky noise amplification ≤1.05×; ramp banding jump <0.02. With star protection enabled, stars are not sharpened into halos. In the full starless pipeline, 2–4 px filament correlation remains >0.65 and texture patchiness CV <0.30. |
| **14 Star Recomposition** | Matched-GHS recomposition agrees with direct GHS of original linear data to max channel error <0.02. Screen/Add blending is bounded, with Screen using `1−(1−a)(1−b)` and Add clamping. Step 14 ON while Step 09 OFF creates a local split and changes >200 pixels on the isolated fixture. Star previews never alter the true branch cache. |
| **15 SCNR Cast Cleanup** | Supports 4 channels (`Green`, `Magenta`, `Red`, `Blue`) and 3 methods (`AverageNeutral`, `MaxNeutral`, `MinNeutral`). On a green cast `(0.30, 0.75, 0.30)` with `preserve_lightness: false` and `amount: 1.0`, Green SCNR reduces G below `0.35` and leaves R unchanged within `1e-6`. On a magenta cast, Magenta SCNR reduces excess `0.5(R+B)−G` to <10% of before; with preserve-lightness it pulls down R/B highlights; high-amount SCNR leaves pixels affected >0 and changes >20 on the fixture. |
| **16 Vibrance** | On a mildly colored pixel, vibrance increase raises R−B chroma by >0.02 while neutral gray (0.5, 0.5, 0.5) changes by <1e-4 on each channel. Isolated stage changes >500 pixels on the fixture. All outputs finite/unit; shadow and pollution guards clamp without creating hue inversions. |
| **17 Final Adjustment** | Isolated adjustment changes >10,000 pixels on the fixture, with finite outputs and identity-preserving crop/rotate when defaults are used. Curves (Fritsch–Carlson PCHIP) are bounded to `[0, 1]` and preserve monotonicity (no cubic overshoot) whenever control points are monotonic; black/white clipping and gamma preserve `[0, 1]`. Rotation/crop never returns `0×0`, and final geometry propagates to export. |

### 5.3 Cross-stage end-to-end gates

The following checks combine stages and catch regressions that isolated stage gates miss:

- **Full-pipeline faint filament test:** after deconvolution, star removal, linear denoise, GHS, chroma cleanup, and local contrast, 2–4 px filament correlation to truth is >0.65 and patchiness CV is <0.30.
- **Full-pipeline star preservation:** starless/recomposed outputs satisfy the residual, grain, energy, and nebula-retention gates from Step 09/14; no stage may amplify noise to pass sharpness checks.
- **Order independence and disable invariance:** toggling upstream stages in any order and reprocessing from a clean DAG yields the same final output within tolerance as the single-pass chain; disabling an isolated stage exactly reproduces the pipeline without it.
- **Mode and history invariance:** Beginner and Advanced views are two presentations of the same parameter state. Switching modes, Undo/Redo, history jumps, preset customization, and reload all restore pixel-equivalent or parameter-equivalent state.
- **Resource invariance:** desktop/mobile proxy selection changes interactive resolution and decode budget, never source truth or full-resolution export geometry when the export is expected to succeed.
- **No silent recovery through corruption:** on any invalid file, invalid numeric plane, unsupported format, or failed resource limit, the app must prioritize an explicit error/skip state over a finite-looking but wrong image.

Together, these criteria make the journeys testable at three levels: local file safety and resource bounds, stage-level image quality and cache coherence, and end-to-end user-visible editing, comparison, persistence, and export behavior.

---

## 6. Tracked Code Gaps Discovered During Review

The following implementation gaps were identified while reconciling this specification against the codebase. All six code gaps were resolved in Iteration 2; no tracked code gaps remain open.

### Fixed in Iteration 2

1. **FIXED — GHS `stretch_factor` upper clamp & non-finite sanitization (`crates/astro-core/src/ghs.rs`):** `sanitize_unit_or` now rejects non-finite inputs and clamps `stretch_factor` to `[0.0, 20.0]`, and `ghs_shape`/`ghs_slope` guard bases and outputs against non-finite values so extreme or malformed recipe values cannot produce `inf`/`NaN`.
2. **FIXED — `SavedRecipe` schema & exact identity checks (`crates/astro-web/src/storage.rs`, `crates/astro-web/src/async_events.rs`):** `load_recipe` rejects any stored recipe whose `schema_version != RECIPE_SCHEMA_VERSION`, and `is_recipe_compatible` verifies `schema_version`, exact `image_name` (preventing 72-char sanitized prefix collisions), non-empty `enabled_processing_steps()`, and matching `image_dims` (or legacy `[0, 0]`).
3. **FIXED — Full-resolution export proxy reference edge (`crates/astro-web/src/async_events.rs`):** `export_current_full_res` derives `proxy_edge` from `self.proxy_dag.as_ref().map(|d| d.source().width.max(d.source().height))`, falling back to the viewport constant only when `self.proxy_dag` is `None`.
4. **FIXED — XISF decompression bounds (`crates/astro-io/src/xisf.rs`):** `read_payload` rejects declared `uncompressed_size > crate::MAX_DECOMPRESSED_BYTES`, caps initial `zlib` buffer preallocation at 16 MiB, and bounds `ZlibDecoder` inflation with `.take(MAX_DECOMPRESSED_BYTES as u64 + 1)`.
5. **FIXED — Mono-source colorized XISF export (`crates/astro-io/src/xisf.rs`):** `encode_xisf_f32` emits 1 channel only when `image.metadata.is_mono_source && image.r == image.g && image.g == image.b`; otherwise it promotes the export to 3-channel RGB so colorized edits are never silently dropped.
6. **FIXED — Browser/RAW pixel-cap coverage (`crates/astro-io`, `crates/astro-web`, `web/file_bridge.js`):** non-DNG Camera RAW (`rawloader`) enforces `max_pixels` on the cropped active area via `decode_camera_raw_via_rawloader_with_limit` / `check_pixel_limit` before plane extraction or debayering; non-CFA DNG (`PlanarRgb`/`Mono`) and 2×2-superpixel DNG output paths enforce `max_pixels` before allocation; JPEG-XL DNG preview fallback decodes through `decode_jpeg_with_limit` and propagates cap errors instead of reporting a missing preview; browser raster fallback checks `maxPixels` before canvas allocation, returns an actionable `pixelCapExceeded` error, and explicitly labels `MAX_BROWSER_RASTER_EDGE = 4096` downscales as `resized from WxH`. XISF header/attachment/sample size arithmetic is checked and compressed sizes are bounded against the expected payload.

### Still Open (Architectural Gaps)

None.
