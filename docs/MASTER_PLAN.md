# Astrophoto Studio — 5-Phase Master Architecture & Implementation Plan

Astrophoto Studio is a high-dynamic-range, non-destructive astrophotography processing studio built in Rust as a unified **Cargo Workspace**. The exact same codebase compiles both to a **zero-install WebAssembly (WASM) + WebGPU/WebGL2 web application** and a **native desktop binary** for 60MP+ cameras.

---

## 1. System Architecture & Workspace Layout

```text
astro-studio/
├── Cargo.toml                  # Shared Cargo workspace (edition 2024, resolver = "2")
├── Trunk.toml                  # WASM build & asset pipeline config
├── docs/
│   └── MASTER_PLAN.md          # Living architecture & phase roadmap
├── crates/
│   ├── astro-core/             # Planar f32 AstroImage buffers, debayer, stats, STF, 17-step DAG (16 active)
│   ├── astro-io/               # Pure-Rust FITS, 8/16/32-bit TIFF, 8/16-bit PNG parsers & exporters
│   ├── astro-gpu/              # wgpu (WebGPU/WebGL2/Native) display & compute shaders
│   ├── astro-ai/               # 512x512 Hann-window tiled inference & ONNX/Burn runtime bridge
│   └── astro-web/              # Shared eframe/egui + wgpu UI, file I/O, Web Workers & OPFS client
└── web/                        # index.html, _headers (COOP/COEP), wrangler.jsonc, worker.ts
```

### Runtime Architecture

```mermaid
flowchart TD
    UI["astro-web (eframe / egui 0.38)"] -->|"Interactive 60fps Proxy (<=2048px)"| GPU["astro-gpu (wgpu 30.0)"]
    UI -->|"Dispatch Full-Res Job"| Worker["CPU Worker Pool / Native Rayon"]
    UI -->|"Parse & Export Bytes"| IO["astro-io (FITS / TIFF / PNG)"]
    IO -->|"Planar f32 [0.0, 1.0]"| Core["astro-core (DAG & Math)"]
    Worker -->|"Steps 2, 5, 6, 8, 10"| Core
    Worker -->|"Tiled 512x512 Inference"| AI["astro-ai (ONNX WebGPU / Wavelets)"]
    Worker <-->|"Spill Checkpoints & Sub-Frames"| OPFS["OPFS Browser Disk / Native Temp"]
    GPU -->|"Rgba32Float + STF / GHS / Curves / Wipe"| Canvas["WebGPU / WebGL2 / Native Surface"]
    Edge["Cloudflare Workers + Static Assets"] -->|"COOP + COEP + CORP Headers"| UI
```

---

## 2. Memory Model & Non-Destructive Branching DAG

- **Planar `f32` Buffers:** `r: Vec<f32>`, `g: Vec<f32>`, `b: Vec<f32>` matching FITS plane storage and enabling auto-vectorized SIMD and single-channel operations.
- **Dual-Resolution Execution:**
  - Interactive proxy capped at `2048 px` on the long edge (`<= 34 MB` planar `f32`, `<= 45 MB` `Rgba32Float` texture) for instant 60fps slider response.
  - Full-resolution processing runs asynchronously in a Web Worker / native background pool with OPFS checkpoint spillover so peak RAM holds at most two full-res images.
- **512x512 Hann-Feathered Tiling:** Spatial AI and heavy convolutions tile into `512x512` chunks with separable 2D Hann overlap-add blending.

```mermaid
flowchart LR
    S1["1. Single Exposure (Linear)"] --> S2["2. Stacking (Planned)"]
    S2 --> S3["3. Auto Stretch STF (View Only)"]
    S3 --> S4["4. Linear Border Trim"]
    S4 --> S5["5. Background Extraction"]
    S5 --> S6["6. Star Correction"]
    S6 --> S7["7. Color Calibration"]
    S7 --> S8["8. Deconvolution (Moffat RL)"]
    S8 --> S9{"9. Star Removal Fork"}
    S9 -->|"Starless Branch"| S10["10. Linear Denoise (À Trous Wavelets)"]
    S10 --> S11["11. Stretch (GHS -> Non-Linear)"]
    S11 --> S12["12. Chroma Cleanup (CIELAB a*/b* + sky L*)"]
    S12 --> S13["13. Local Contrast (CLAHE / LHE)"]
    S9 -->|"Stars Only = Orig - Starless"| ST["Matched-Curve GHS / Arcsinh"]
    S13 --> S14["14. Star Recomposition (Unscreen/Screen)"]
    ST --> S14
    S14 --> S15["15. SCNR Cast Cleanup"]
    S15 --> S16["16. Vibrance (HSL)"]
    S16 --> S17["17. Final Adjustment (Curves, Crop, Wipe & Export)"]
```

---

## 3. All 17 Processing Steps (16 Active)

| Step | Name | Domain & Execution | Summary |
| :--- | :--- | :--- | :--- |
| `01` | **Single Exposure** | Linear, CPU | FITS/FITS.GZ/XISF/RAW/TIFF/PNG/JPEG -> normalized `[0.0, 1.0]` planar `f32` + 5×5 Malvar-He-Cutler Bayer debayer (with 2×2 superpixel mode; `RGGB`, `BGGR`, `GRBG`, `GBRG`). |
| `02` | **Stacking** | Linear, Planned (CPU Worker + OPFS) | `5-sigma` star detection -> Triangle asterism matching -> Homography warp -> Streaming row-by-row OPFS Winsorized Sigma Clipping. |
| `03` | **Auto Stretch (STF)** | Linear View-Only, GPU | Real-time MTF computed from strided median & normalized MAD; Linked/Unlinked RGB, target background `0.15–0.30`. |
| `04` | **Linear Border Trim** | Linear, CPU | Crop dead black stacking rims or frame edges in linear space before fitting background models. |
| `05` | **Background Extraction** | Linear, CPU | Variance-filtered sample grid + Pollution & Signal Mask + interactive samples -> per-channel vignetting division and Thin-Plate Spline RBF / 2D polynomial glow subtraction. |
| `06` | **Star Correction** | Linear, CPU | 2D second-moment PSF estimation on unsaturated stars + masked star-core tightening and elongation correction. |
| `07` | **Color Calibration** | Linear, CPU | Background neutralization + unsaturated star white-reference gain scaling + manual RGB fine-tune. |
| `08` | **Deconvolution** | Linear, CPU | TV-regularized Richardson-Lucy deconvolution with 2D radial Moffat PSF and measured star FWHM, run before star separation. |
| `09` | **Star Removal (Fork)** | Linear, CPU | Tiled `512x512` Hann-feathered multi-scale DoG star removal fork splitting `starless` and `stars_only` branches. |
| `10` | **Linear Denoise** | Linear Starless, CPU Wavelets | 4–6 scale B3-spline À Trous wavelet denoising weighted by blurred inverse luminance and the Pollution Mask. |
| `11` | **Stretch (GHS)** | Linear -> Non-Linear, GPU/CPU | Generalized Hyperbolic Stretch (GHS) with interactive histogram, Symmetry Point, Highlight Protection, and polluted-edge roll-off. |
| `12` | **Chroma Cleanup** | Non-Linear Starless, CPU | Mask-guided CIELAB `a*/b*` multi-scale wavelet chroma cleanup plus optional sky-masked `L*` denoising (default `luma_denoise = 0.35`). |
| `13` | **Local Contrast** | Non-Linear Starless, CPU | Multi-scale CLAHE / LHE on CIELAB `L*` with optional DoG star protection. |
| `14` | **Star Recomposition** | Non-Linear Merge, CPU | Matched-curve GHS unscreen/screen recomposition (`recompose_stars_matched`) with Arcsinh star stretch fallback and Screen/Add blend. |
| `15` | **SCNR Cast Cleanup** | Non-Linear, GPU/CPU | Subtractive Chromatic Noise Reduction clamping green, magenta, red, or blue cast (`Average Neutral` / `Maximum Neutral` / `Minimum Neutral`). |
| `16` | **Vibrance** | Non-Linear, GPU/CPU | HSL adaptive saturation inversely weighted by existing chroma and pollution mask, plus selective hue boost. |
| `17` | **Final Adjustment** | Non-Linear, GPU/CPU | Cubic-spline RGB/Luminance curves, crop/rotate, Before/After split-screen wipe, 16-bit TIFF / 16-bit PNG / 32-bit float XISF / JPEG export. |

---

## 4. Phased Roadmap

- **Phase 1:** Workspace scaffold, FITS/TIFF/PNG parsers & encoders, planar `AstroImage`, debayering, proxy downsampler, `wgpu` pan/zoom canvas + Step 3 STF shader, native + WASM builds, Cloudflare Workers deploy.
- **Phase 2:** Non-destructive DAG manager + OPFS spillover + Web Worker full-res execution, Step 4 Linear Border Trim, Step 5 Background Extraction, Step 7 Color Calibration, Step 11 GHS Stretch + live interactive histogram.
- **Phase 3:** Step 6 Star Correction, Step 8 Deconvolution, Step 13 Local Contrast (LHE/CLAHE), Step 15 SCNR Cast Cleanup, Step 16 Vibrance, Step 17 Final Adjustment (Spline Curves + Before/After Wipe + 16-bit TIFF/PNG, 32-bit XISF & JPEG Export).
- **Phase 4:** Client-side tiled AI foundation (`astro-ai`), Step 9 Star Removal + DAG fork, Step 10 Linear Denoise (À Trous Wavelets + ONNX slot), Step 12 Chroma Cleanup, Step 14 Star Recomposition.
- **Phase 5:** Multi-frame ingestion + Step 2 OPFS streaming Winsorized Sigma Clipping stacking.
