# Studio Page Overrides — `web/studio.html` & `crates/astro-web/src/theme.rs`

> **PROJECT:** Astrophoto Studio
> **Page Type:** Full-Viewport Darkroom Workspace & WASM Loading Shell
> **Overrides:** `design-system/astro-studio/MASTER.md`

---

## Layout & Continuity Overrides

- **Synced 3-Way Theme Bootstrap:** Inline `<head>` script reads `astro_studio_theme_v1` from `localStorage` and sets `document.documentElement.dataset.theme` (`neutral` default, `copper`, `night`) and `meta[name="theme-color"]` (`#080809` / `#090909` / `#0c0405`) before first paint so `#loading_overlay` matches `egui` seamlessly.
- **Neutral Default Parity:** Default CSS tokens match `ThemePreset::HighContrastSlate` (`#080809` bg, `#131417` panel, `#26282e` border, `#f4f4f5` primary bar, `#ffb36b` optical spinner/focus accent). Night Vision Red applies a monochrome-red filter to `#load_preview_img`.
- **Top Shell Chrome:** `44px` `.shell-top` with `← Home` (`/`) and `Guides` (`/learn`) links on the left and mono `ASTROPHOTO STUDIO` label on the right; `min-height: 44px` tap targets on mobile (`<= 680px`).
- **Accessible Loading Feedback:**
  - `.load-track` carries `role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="8"`, updated dynamically in `window.__astroSetLoadStage`.
  - `#load_status` carries `role="status" aria-live="polite"`.
- **Reduced Motion & Viewport Fit:** `@media (prefers-reduced-motion: reduce)` stops `.spinner` rotation and `#load_bar` transition. `html, body` sets `height: 100%; height: 100dvh;` alongside `viewport-fit=cover`.

## `egui` Theme Parity (`crates/astro-web/src/theme.rs`, `storage.rs`, `state.rs`)

- **Default:** `ThemePreset::HighContrastSlate` (`#[default]`, `"Neutral Color-Accurate"`), first in `ThemePreset::ALL`, persisted via `load_theme_pref` / `save_theme_pref` under `astro_studio_theme_v1`.
- **Corner Radius:** Crisp `CornerRadius::same(3)` matching `web/landing.css` (`--radius-sm: 3px`).
- **Verified WCAG Contrast Fixes:**
  - `HighContrastSlate`: `text_muted` = `#9ca3af` (**6.57:1 [AA]**), `primary_cta` = `#f4f4f5` with `#09090a` ink (**~18.5:1 [AAA]**).
  - `ObservatoryDark`: `text_muted` = `#9a8d86` (**5.88/5.48:1 [AA]**), `primary_cta_text` = `#090909` (**5.91:1 [AA]**).
  - `NightVisionRed`: `text_muted` = `#c97b7e` (**5.99:1 [AA]**), `primary_cta` = `#b91c1c` with `#fee2e2` ink (**5.30:1 [AA]**).
- **Option B Inspector Links (`crates/astro-web/src/inspector/mod.rs`):** Reference links point to `/learn#troubleshoot`, `/learn#filters`, `/learn#datasets`, and `/learn#resources`.
