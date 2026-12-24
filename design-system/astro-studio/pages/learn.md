# Learn Page Overrides — `web/learn.html`

> **PROJECT:** Astrophoto Studio
> **Page Type:** Learning & Reference Hub (Option B, 0 WASM)
> **Overrides:** `design-system/astro-studio/MASTER.md`

---

## Layout & Sections

Shared sticky header (with `aria-current="page"` on `Learn`, 3-way theme switcher, and mobile drawer `< 960px`) + sticky in-page `.jump-bar` with active scroll-spy (`initJumpBarSpy`):

1. **Core Rules (`#start`):** Foundational darkroom principles capped to comfortable reading measure (`62–65ch`).
2. **Target Playbooks (`#recipes`):** Target workflows with tabular monospace `.step-chip` badges and `.btn-secondary` launch CTAs.
3. **Visual Diagnostics (`#troubleshoot`):** All 11 `.issue-card` items (`4` popular, `2` gradient) paired with CSS `.issue-swatch` artifact previews, `aria-pressed` filter buttons, and direct Studio deep-links (including `step=15`).
4. **Filter Advisor (`#filters`):** Flattened `#filter_advisor` matrix (`[data-adv-group][data-adv-val]`, `#adv_primary`), `#filter_details` collapsible with `.spectrum-svg` bandpass chart, 6 `.filter-card` summaries, and 4-point checklist.
5. **Practice Archives (`#datasets`):** Editorial asymmetric hairline index listing all 11 `.dataset-card` items (`5` archives, `1` raw, `5` stacks), `.dataset-filter` controls, `#format_details`, and external `.ds-link` links.
6. **Companion Tools (`#resources`):** Editorial hairline index of 14 external `.tool-item` links (`https://`, `_blank`), including Astrometry.net and ASTAP.
7. **Searchable Glossary (`#glossary`):** Enhanced `.glossary-toolbar` featuring `#glossary_filter`, `#glossary_clear`, live `aria-live="polite"` `#glossary_count`, `#glossary_empty` fallback state, and all 12 `.glossary-card` definitions (retaining `.is-hidden` semantics).

## Performance & Selector Contracts

- **0 `.wasm` requests** on `/learn`.
- **Anti-FOUC:** Identical inline `astro_studio_theme_v1` bootstrap script and `meta[name="theme-color"]` sync as `index.html`.
- **Accessible Modal:** Same `#install_modal` focus-trapped dialog as `index.html`.
