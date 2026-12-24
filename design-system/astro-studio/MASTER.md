# Design System Master File — Astrophoto Studio

> **LOGIC:** When building or restyling a specific page, first check `design-system/astro-studio/pages/[page-name].md`.
> If that file exists, its rules **override** this Master file.
> Otherwise, follow the rules below.

---

**Project:** Astrophoto Studio
**Updated:** 2026-12-22
**Category:** Photo Editor & Filters / Digital Astrophotography Darkroom
**Architecture:** Vanilla CSS (`web/landing.css`) + Rust/WASM `egui` (`crates/astro-web/src/theme.rs`) — zero external CDN dependencies, offline/COEP-safe PWA.
**Direction:** Recommended **Hybrid Optical-Instrument & Cinema Darkroom** with **Option B IA Split** (`/` ultra-lean showcase, `/learn` full Reference Hub, `/studio` WASM darkroom).

---

## Global Rules

### 1. Visual Direction & Principles

- **Color-Accurate Neutral Default (`neutral` / `ThemePreset::HighContrastSlate`):** Deep neutral slate darkroom chrome keeps nebula color casts and white balance visually unbiased. Warm amber (`#ffb36b`) is reserved strictly for optical reticles, active indicators, and subtle technical callouts.
- **Site-Wide 3-Way Synced Theme Switcher (`localStorage` key `astro_studio_theme_v1`):**
  1. `neutral` → `ThemePreset::HighContrastSlate` (`"Neutral Color-Accurate"`) — default
  2. `copper` → `ThemePreset::ObservatoryDark` (`"Observatory Copper"`)
  3. `night` → `ThemePreset::NightVisionRed` (`"Night Vision Red"`, includes monochrome-red image filtering on previews)
- **Hierarchy Through Hairlines & Luminance (Not Heavy Boxes):** Prefer crisp `1px` hairlines, subtle tonal bands, and generous spacing over deeply nested card-inside-card stacks. Corner radii are intentionally crisp (`2–4px` on web, `CornerRadius::same(3)` in `egui`).
- **Zero External CDNs:** Offline/COEP/CORP-safe system editorial serif, sans, and tabular monospace stacks only.

---

### 2. Color Palette & Verified WCAG Contrast Ratios

#### Default Preset — `neutral` / `ThemePreset::HighContrastSlate`

| Role | Token (`landing.css`) | Token (`theme.rs`) | Value | Notes / Contrast |
|------|----------------------|-------------------|-------|------------------|
| App / Canvas Background | `--bg` | `bg_app` / `bg_canvas` | `#080809` | OLED-friendly neutral darkroom |
| Alternating Band | `--bg-band` | — | `#0d0e10` | Subtle section pacing |
| Surface / Panel | `--surface` | `bg_panel` | `#131417` | Header, cards, loading shell |
| Raised Surface | `--surface-raised` | `bg_card` | `#1c1e22` | Interactive controls & elevated panels |
| Hover / Selected | `--surface-hover` | `bg_card_selected` | `#26282e` (`#282a30` egui) | Hover & pressed surfaces |
| Hairline Border | `--border` | `border_subtle` | `#26282e` | Structural dividers |
| Framing Border | `--border-copper` | `border_copper` | `#3a3d46` | Cards & interactive frames |
| Strong Control Border | `--border-strong` | — | `#4b4f5a` | Focus/input contrast boundary |
| Primary Text | `--text` | `text_primary` | `#f4f4f5` | High contrast neutral ink |
| Secondary Text | `--muted` | `text_secondary` | `#a1a1aa` (`#b0b3bc` egui) | Body prose & descriptions |
| Dim / Metadata Text | `--dim` | `text_muted` | `#9ca3af` | **6.57:1 [AA]** on `#1d1e21` |
| Primary CTA Fill | `--primary` | `primary_cta` | `#f4f4f5` | Crisp white primary action |
| Primary CTA Hover | `--primary-hover` | — | `#e4e4e7` | Subtle luminance step |
| Primary CTA Text | `--primary-text` | `primary_cta_text` | `#09090a` | **~18.5:1 [AAA]** on `#f4f4f5` |
| Optical Accent / Focus | `--accent` | `accent` / `border_active` / `info_amber` | `#ffb36b` | Reticles, active step/chapter cues, `:focus-visible` |
| Success / Sage | `--sage` | `success` | `#4cd080` | Valid / complete feedback |
| Danger | `--danger` | `danger` | `#f26368` | Error / clipping / destructive feedback |

#### Companion Presets (`web/landing.css` + `crates/astro-web/src/theme.rs`)

- **`copper` / `ThemePreset::ObservatoryDark` (`"Observatory Copper"`):**
  - `#090909` bg, `#0e0b0a` band, `#14100e` panel, `#1f1714` card, `#2d201b` selected, `#f2e9e2` primary text, `#a99d96` secondary, **`#9a8d86`** dim/muted (**5.88:1 [AA]** on `#14100e`, **5.48:1 [AA]** on `#1f1714`), `#f15a24` primary CTA with **`#090909`** ink (**5.91:1 [AA]**), `#ffb36b` optical accent.
- **`night` / `ThemePreset::NightVisionRed` (`"Night Vision Red"`):**
  - `#0c0405` bg, `#110507` band, `#180709` panel, `#20090b` card, `#380f13` selected, `#fecaca` text, `#dc8282` secondary, **`#c97b7e`** dim/muted (**5.99:1 [AA]** on `#20090b`), **`#b91c1c`** primary CTA with `#fee2e2` ink (**5.30:1 [AA]**), `#f87171` accent. Preview images render through a monochrome-red dark-adaptation filter.

---

### 3. Typography (Offline & COEP-Safe System Stacks)

Zero external Google Fonts requests; instant rendering offline and inside strict COEP/CORP isolation:

```css
:root {
  --font-editorial: "Iowan Old Style", "Palatino Linotype", "Book Antiqua", Palatino, Georgia, "Times New Roman", serif;
  --font-sans: ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  --font-mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
}
```

- **Editorial Serif (`--font-editorial`):** H1 and H2 display headings for an authoritative, human observatory-atlas voice.
- **System Sans (`--font-sans`):** UI controls, body prose, descriptions, and navigation.
- **Tabular Monospace (`--font-mono`):** `RA`/`DEC`, wavelengths, file formats (`FITS`, `XISF`, `DNG`), step indices (`00–17`), telemetry bars, and recipe step chips (`font-variant-numeric: tabular-nums`).

---

### 4. Spacing, Radius & Motion

- **Radius:** `--radius-xs: 2px`, `--radius-sm: 3px`, `--radius-md: 4px` (matched by `egui` `CornerRadius::same(3)`).
- **Sticky Navigation Offset:** `scroll-padding-top: 84px` so anchors and keyboard focus never sit under `.site-nav` (WCAG 2.2 AA Focus Not Obscured).
- **Skip Link & Hidden Guard:** `.skip-link` jumps to `#main_content`; `[hidden] { display: none !important; }` prevents layout utilities from keeping closed modals visible.
- **Global Focus Ring:** Crisp `2px solid var(--accent)` `:focus-visible` outline with `2px` offset.
- **Reduced Motion:** `@media (prefers-reduced-motion: reduce)` disables smooth scroll, spinner rotation, and transition durations.
- **Touch Targets:** `44px` minimum height on mobile (`< 680px`) for navigation links, drawer toggle, controls, and modal close buttons.

---

### 5. Information Architecture (Option B)

- **`/` (`web/index.html`):** Ultra-lean 5-beat Cinema Darkroom homepage (0 WASM)
  1. Cinema-Frame Hero w/ 4-stage Layer Inspector (`raw` / `stf` / `starless` / `stars`), morphing mini RGB histogram SVG, drag-and-drop overlay, `Layer | Split | Final` quick buttons, hairline telemetry bar.
  2. Bortle "What's Your Sky?" selector (`#sky`).
  3. Unboxed `00–17` single-row filmstrip explorer (`#pipeline`, `repeat(18, 1fr)` above `1020px`) + cheat sheet `<details>`.
  4. Unified Beginner ↔ Advanced preview toggle (`#experience`).
  5. Compact Reference Hub pointer bar linking to `/learn#start`, `/learn#recipes`, `/learn#troubleshoot`, `/learn#filters`, `/learn#datasets`, `/learn#resources`, `/learn#glossary`, followed by CTA banner and footer.
- **`/learn` (`web/learn.html`):** Full Learning & Reference Hub (0 WASM) with sticky jump bar and scroll-spy across `#start`, `#recipes`, `#troubleshoot`, `#filters`, `#datasets`, `#resources`, and enhanced searchable `#glossary`.
- **`/studio` (`web/studio.html` + `crates/astro-web/`):** WASM Darkroom workspace sharing `astro_studio_theme_v1` anti-FOUC bootstrap, accessible progress bar / live status, and synchronized `ThemePreset` persistence.

---

### 6. Pre-Delivery Checklist

- [x] `neutral` (`HighContrastSlate`) default with `copper` (`ObservatoryDark`) & `night` (`NightVisionRed`) synced across `/`, `/learn`, and `/studio` via `astro_studio_theme_v1`.
- [x] Every muted/CTA text pair meets **≥ 4.5:1** WCAG contrast across all 3 presets.
- [x] Zero external CDN requests; 0 `.wasm` requests on `/` and `/learn`.
- [x] `[hidden] { display: none !important; }`, `.skip-link`, `scroll-padding-top: 84px`, global `:focus-visible`, and `@media (prefers-reduced-motion: reduce)`.
- [x] Accessible mobile drawer below `960px`.
- [x] Single-pointer quick buttons (`Layer | Split | Final`) and keyboard controls on `#wipe_divider`.
- [x] `#install_modal` focus move, Tab trap, `Escape` close, and focus restore.
- [x] Existing E2E DOM IDs/selectors preserved (with Option B `/learn` navigation updated in E2E tests).
