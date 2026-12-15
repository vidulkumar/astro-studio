# Astro Studio

**Live Web App:** [https://astro.orosant.com](https://astro.orosant.com)  
**GitHub Repository:** [https://github.com/vidulkumar/astro-studio](https://github.com/vidulkumar/astro-studio)

Non-destructive, GPU-accelerated astrophotography processing studio built as a shared Rust **Cargo Workspace** targeting both **WebAssembly (WebGPU / WebGL2)** and **Native Desktop**.

See [`docs/MASTER_PLAN.md`](./docs/MASTER_PLAN.md) for the complete 5-phase architecture, memory budget, and 15-step DAG specification.

## Workspace Layout

- `crates/astro-core` — Planar `f32` `AstroImage` buffers, 2048px proxy downsampler, bilinear Bayer debayering, strided median/MAD statistics, Midtones Transfer Function (STF), synthetic 16-bit nebula sample generator, and 15-step DAG metadata.
- `crates/astro-io` — Pure-Rust FITS (`BITPIX` 8/16/32/-32/-64, MEF extensions, `BSCALE`/`BZERO`, `ROWORDER`, `BAYERPAT`), 8/16/32-bit TIFF, and 8/16-bit PNG decoders + 16-bit writers.
- `crates/astro-gpu` — `wgpu` `Rgba32Float` pan/zoom display renderer with manual 4-tap bilinear filtering and real-time Step 3 Auto-Stretch (STF) WGSL fragment shader.
- `crates/astro-ai` — `512x512` midpoint-Hann tiled inference foundation (Phase 4 ONNX / Burn integration).
- `crates/astro-web` — Shared `eframe 0.38` + `egui` UI compiling to both WASM and native desktop.
- `web/` — Trunk web shell (`index.html`), COOP/COEP `_headers`, `wrangler.jsonc`, and Cloudflare Worker (`worker.ts`).

## Phase 1 Controls & Shortcuts

- **Open / Drop:** Load `.fits`, `.fit`, `.fts`, `.tif`, `.tiff`, or `.png` via file picker or drag-and-drop; built-in synthetic 16-bit Rho Ophiuchi–style FITS sample loads at startup.
- **Pan & Zoom:** Drag to pan, mouse wheel to zoom toward cursor, double-click or press `F` to fit, press `1` for `1:1`.
- **Auto-Stretch (STF):** `A` toggles non-destructive view stretch; `L` toggles Linked vs. Unlinked RGB; adjust Target Background and Shadows Sigma in the right Inspector alongside the live RGB histogram.

## Verification & Build Commands

```powershell
# Unit & integration tests for core, I/O, and tiling crates
cargo test -p astro-core -p astro-io -p astro-ai

# Zero-warning lint checks (native & WASM)
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --target wasm32-unknown-unknown --workspace --all-targets -- -D warnings

# WASM production bundle (emits web/dist/)
trunk build --release

# Cloudflare Workers typecheck, dry-run, and deploy (inside web/)
cd web
npm install
npx wrangler types
npx tsc --noEmit
npx wrangler deploy --dry-run
npx wrangler deploy
```

> **Windows Native Desktop Linker Note:** Compiling the native Windows desktop binary (`cargo build --release -p astro-web`) compiles `windows-rs` crates (`raw-dylib`), which require either the `x86_64-pc-windows-msvc` toolchain (Visual Studio C++ Build Tools) or a full MinGW/LLVM-MinGW binutils installation providing `as.exe` / `llvm-dlltool` (`rustup`'s minimal `rust-mingw` self-contained bundle omits `as.exe`).
