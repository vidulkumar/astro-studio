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
│   ├── astro-core/             # Planar f32 AstroImage buffers, debayer, stats, STF, 15-step DAG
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
    Worker -->|"Steps 2, 4, 6, 9"| Core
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
    S1["1. Single Exposure (Linear)"] --> S2["2. Stacking (Linear)"]
    S2 --> S3["3. Auto Stretch STF (View Only)"]
    S3 --> S4["4. Background Extraction"]
    S4 --> S5["5. Star Correction"]
    S5 --> S6["6. Colour Calibration"]
    S6 --> S7{"7. Star Removal Fork"}
    S7 -->|"Starless Branch"| S8["8. Deconvolution"]
    S8 --> S9["9. Denoise (AI / Wavelets)"]
    S9 --> S10["10. Stretch (GHS -> Non-Linear)"]
    S10 --> S11["11. Local Contrast (CLAHE / LHE)"]
    S7 -->|"Stars Only = Orig - Starless"| ST["Optional Star Stretch (Arcsinh/GHS)"]
    S11 --> S12["12. Star Recomposition (Screen Blend)"]
    ST --> S12
    S12 --> S13["13. Vibrance & Selective Hue"]
    S13 --> S14["14. Colour Neutralization (SCNR)"]
    S14 --> S15["15. Spline Curves, Crop, Wipe & Export"]
```

---

## 3. All 15 Processing Steps

1. **Single Exposure (Linear, CPU):** FITS/TIFF/PNG -> normalized `[0.0, 1.0]` planar `f32` + Bayer debayer (`RGGB`, `BGGR`, `GRBG`, `GBRG`).
2. **Stacking (Linear, CPU Worker + OPFS):** `5-sigma` star detection -> Triangle asterism matching -> Homography warp -> Streaming row-by-row OPFS Winsorized Sigma Clipping.
3. **Auto Stretch STF (Linear View-Only, GPU):** Real-time MTF computed from strided median & normalized MAD; Linked/Unlinked RGB, target background `0.15–0.30`.
4. **Background Extraction (Linear, CPU):** Variance-filtered sample grid + interactive samples -> Thin-Plate Spline RBF / 2D polynomial fit -> Subtract / Divide.
5. **Star Correction (Linear, GPU/CPU):** 2D Moffat PSF fitting on 50–100 stars + masked star-core RL deconvolution / morphological erosion.
6. **Colour Calibration (Linear, CPU):** Background neutralization + unsaturated star white-reference gain scaling + manual RGB fine-tune.
7. **Star Removal (Linear, AI):** Tiled `512x512` Hann-feathered U-Net inference -> DAG fork into `starless` and `stars_only`.
8. **Deconvolution (Linear Starless, GPU):** Regularized Richardson-Lucy with synthetic Moffat PSF and wavelet damping.
9. **Denoise (Linear Starless, AI / CPU Wavelets):** Tiled GraXpert ONNX primary + 4-scale À Trous Wavelet Transform fallback.
10. **Stretch (Linear -> Non-Linear, GPU):** Generalized Hyperbolic Stretch (GHS) with interactive histogram & Symmetry Point.
11. **Local Contrast (Non-Linear Starless, GPU/CPU):** Multi-scale CLAHE / LHE on CIELAB `L*`.
12. **Star Recomposition (Non-Linear Merge, GPU):** Independent star stretch + Screen blend `1 - (1 - I_neb)(1 - alpha * I_stars)`.
13. **Vibrance (Non-Linear, GPU):** CIELAB/HSL chroma boost `dS = v * (1 - S)` + selective hue boost.
14. **Colour Neutralization (Non-Linear, GPU):** SCNR green clamping (`Average Neutral` / `Max Neutral`).
15. **Final Adjustment (Non-Linear, GPU):** Cubic-spline RGB/Luminance curves, crop/rotate, Before/After split-screen wipe, 16-bit TIFF / PNG / JPEG export.

---

## 4. Phased Roadmap

- **Phase 1:** Workspace scaffold, FITS/TIFF/PNG parsers & encoders, planar `AstroImage`, debayering, proxy downsampler, `wgpu` pan/zoom canvas + Step 3 STF shader, synthetic Rho Ophiuchi FITS loader, native + WASM builds, Cloudflare Workers deploy.
- **Phase 2:** Non-destructive DAG manager + OPFS spillover + Web Worker full-res execution, Step 4 Background Extraction, Step 6 Color Calibration, Step 10 GHS Stretch + live interactive histogram.
- **Phase 3:** Step 5 Star Correction, Step 8 Deconvolution, Step 11 LHE/CLAHE, Step 13 Vibrance, Step 14 SCNR, Step 15 Spline Curves + Before/After Wipe + 16-bit TIFF/PNG/JPEG Export.
- **Phase 4:** Client-side tiled AI (`astro-ai` + `onnxruntime-web` WebGPU/WASM + IndexedDB model cache), Step 7 Star Removal + DAG fork, Step 9 AI Denoise + Wavelets, Step 12 Star Recomposition.
- **Phase 5:** Multi-frame ingestion + Step 2 OPFS streaming Winsorized Sigma Clipping stacking.
