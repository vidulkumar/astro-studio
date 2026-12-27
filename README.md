# Astrophoto Studio — Learn Astrophotography Editing & Edit Deep-Sky Photos Free in Your Browser

> **Learn astrophotography editing and astrophotography concepts, then practise free in your browser.** Plain-English tutorials, a searchable concepts glossary, troubleshooting guides and free Hubble practice files at [astro.orosant.com/learn](https://astro.orosant.com/learn) — every lesson links into the editor. Formerly called Astro Studio.

**Live Web App:** [https://astro.orosant.com](https://astro.orosant.com)  
**GitHub Repository:** [https://github.com/vidulkumar/astro-studio](https://github.com/vidulkumar/astro-studio)

Non-destructive, GPU-accelerated astrophotography processing studio built as a shared Rust **Cargo Workspace** targeting both **WebAssembly (WebGPU / WebGL2)** and **Native Desktop**.

See [`docs/MASTER_PLAN.md`](./docs/MASTER_PLAN.md) for the complete 5-phase architecture, memory budget, and 17-step (16 active) DAG specification.

## Workspace Layout

- `crates/astro-core` — Planar `f32` `AstroImage` buffers, 2048px proxy downsampler, 5×5 Malvar-He-Cutler Bayer debayering (with 2×2 superpixel mode), strided median/MAD statistics, Midtones Transfer Function (STF), internal test fixtures (`sample.rs`), and 16-active-stage DAG pipeline metadata (`01`, `03`–`17`; `02` Stacking planned).
- `crates/astro-io` — Pure-Rust FITS/FITS.GZ (`BITPIX` 8/16/32/-32/-64, MEF extensions, `BSCALE`/`BZERO`, `ROWORDER`, `BAYERPAT`, provenance headers), XISF (zlib/lz4), Camera RAW (DNG, CR2, NEF, ARW, ORF, RW2, RAF, PEF; convert Canon CR3 to DNG first), 8/16/32-bit int & float TIFF, PNG, and JPEG decoders + 16-bit TIFF/PNG, 32-bit XISF, and JPEG writers.
- `crates/astro-gpu` — `wgpu` `Rgba32Float` pan/zoom display renderer with manual 4-tap bilinear filtering and real-time Step 3 Auto-Stretch (STF) WGSL fragment shader.
- `crates/astro-ai` — `512x512` midpoint-Hann tiled inference foundation (Phase 4 ONNX / Burn integration).
- `crates/astro-web` — Shared `eframe 0.38` + `egui` UI compiling to both WASM and native desktop.
- `web/` — Static homepage (`index.html`), Learn & Reference Hub (`learn.html`), Trunk workspace shell (`studio.html`), `robots.txt`, `sitemap.xml`, `llms.txt`, `llms-full.txt`, COOP/COEP `_headers`, `wrangler.jsonc`, and Cloudflare Worker (`worker.ts`).

## Controls & Built-In Real Observatory Samples

- **Open / Drop:** Load `.fits`, `.fits.gz`, `.fit`, `.fts`, `.xisf`, `.dng`, `.cr2`, `.nef`, `.arw`, `.tif`, `.tiff`, `.png`, `.jpg`, or WebP locally via file picker or drag-and-drop (no uploads).
- **Real Public Domain Sample FITS.GZ Datasets** (from NASA/STScI MAST Hubble Heritage HLSP, served under `web/assets/samples/`):
  - `m51.fits.gz` — Whirlpool Galaxy (M51 / NGC 5194), HST ACS/WFC (Beckwith/Mutchler 2005)
  - `veil.fits.gz` — Veil Nebula (NGC 6960), HST WFC3/UVIS (Levay/Mack 2015)
  - `m16.fits.gz` — Eagle Nebula (M16 / Pillars of Creation), HST WFC3/UVIS SHO (Levay/Mack 2015)
- **Pan & Zoom:** Drag to pan, mouse wheel to zoom toward cursor, double-click or press `F` to fit, press `1` for `1:1`.
- **Auto-Stretch (STF):** `A` toggles non-destructive view stretch; `L` toggles Linked vs. Unlinked RGB; adjust Target Background and Shadows Sigma in the right Inspector alongside the live RGB histogram.

## Quick Start (One-Step `npm` Commands)

From the repository root (requires Node.js, Rust with `wasm32-unknown-unknown`, and `trunk`):

```bash
npm install     # installs web/ dependencies and checks Rust/Trunk toolchain
npm run build   # builds WASM bundle (web/dist/), generates wrangler types, typechecks
npm run dev     # builds dev WASM bundle and starts local Wrangler dev server (alias: npm start)
npm test        # runs Rust unit/integration tests and web data tests
npm run lint    # runs native + WASM clippy (-D warnings) and TypeScript typecheck
```

## Verification & Build Commands (Direct Tools)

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
