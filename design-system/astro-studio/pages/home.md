# Home Page Overrides — `web/index.html`

> **PROJECT:** Astrophoto Studio
> **Page Type:** Ultra-Lean Cinema Darkroom Showcase (Option B)
> **Overrides:** `design-system/astro-studio/MASTER.md`

---

## Layout & Content Architecture (5-Beat Flow)

1. **Shared Sticky Header (`.site-nav`):** Brand mark, concise links (`Steps`, `Learn`, `Studio`), 3-way theme switcher (`Neutral` / `Copper` / `Night Red`), Install App trigger, and accessible mobile drawer (`< 960px`).
2. **Cinema-Frame Hero (`#wipe_stage`):**
   - Editorial serif H1 + crisp action hierarchy (`Open a Photo`, `Open Studio →`, utility links).
   - 4-stage Layer Inspector (`00 Raw`, `03 STF`, `07 Starless`, `07 Stars` — `starless`/`stars` gracefully disabled when unavailable for `m42`/`m31`).
   - Morphing mini RGB histogram SVG HUD, drag-and-drop overlay (`#hero_drop_overlay`), optical corner reticles, single-pointer `Layer | Split | Final` quick buttons (`[data-wipe-pos]`), keyboard support (`ArrowLeft`/`ArrowRight`/`Home`/`End`), and hairline telemetry bar (`RA`/`DEC`/plate metadata + `#open_target_link`).
3. **Bortle "What's Your Sky?" Selector (`#sky`):** Interactive sky-condition selector mapping user light pollution to recommended pipeline starting points.
4. **Unboxed `00–17` Filmstrip Explorer (`#pipeline`):**
   - Single-row 18-step rail at desktop (`repeat(18, 1fr)` above `1020px`, verified by `web/e2e/redesign_ux.e2e.mjs`).
   - Active chapter pill synchronization (`00–04`, `05–07`, `08–13`, `14–17`), step preview (`/assets/samples/steps/sXX.jpg`), PixInsight mapping (`#map_pi`), plain-English `#step_why`, external `#step_learn_link`, and collapsible cheat sheet `<details>`.
5. **Unified Experience Toggle (`#experience`) + Reference Hub Strip:**
   - Interactive Beginner ↔ Advanced preview toggle.
   - Compact hairline Reference Hub pointer strip linking directly into `/learn#start`, `/learn#recipes`, `/learn#troubleshoot`, `/learn#filters`, `/learn#datasets`, `/learn#resources`, and `/learn#glossary`.
   - Followed by CTA banner, footer, and accessible `#install_modal` (starts `hidden`, focus moved to `#install_modal_close`, Tab trap, `Escape` close, focus restored to trigger).

## Performance & Selector Contracts

- **0 `.wasm` requests** on `/`.
- **Anti-FOUC:** Inline head `<script>` reads `localStorage.getItem("astro_studio_theme_v1")` and sets `document.documentElement.dataset.theme` + `meta[name="theme-color"]` before stylesheet paint.
- **Preserved E2E selectors:** `#wipe_before_img`, `#wipe_before_pill`, `[data-before-mode="stf|raw"]`, `[data-target="m42|m31|rho"]`, `#open_target_link`, `#wipe_stage`, `#wipe_divider` (`aria-valuenow`), `#pipeline`, `.step-num-btn[data-step="0..17"]`, `#step_preview_img`, `#map_pi`, `#step_why`, `#step_learn_link`, `#home_upload_input`, `#install_app_btn`, `#install_modal`, `#install_modal_close`.
