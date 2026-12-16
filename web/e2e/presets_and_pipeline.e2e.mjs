// E2E verification for:
// 1. Clean Start (steps 04-15 OFF by default on upload) & strict cumulative step behavior
// 2. Heavy Side Light Pollution & Noisy/Short Exposure presets (desktop + mobile)
// 3. View Mode (Through Step vs Final Output) & Before-reference toggles
import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  assert,
  cropHighFreqRoughness,
  cropMeanAbsDiff,
  cropStats,
  launchAstroPage,
  saveShot,
  studioUrl,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

function buildHeavySideLpNoisyFits(w = 192, h = 128) {
  const BLOCK = 2880;
  const CARD = 80;
  const cards = [
    "SIMPLE  =                    T",
    "BITPIX  =                   16",
    "NAXIS   =                    3",
    `NAXIS1  = ${String(w).padStart(20, " ")}`,
    `NAXIS2  = ${String(h).padStart(20, " ")}`,
    "NAXIS3  =                    3",
    "BSCALE  =                  1.0",
    "BZERO   =              32768.0",
    "END",
  ];
  const hdrLen = Math.ceil((cards.length * CARD) / BLOCK) * BLOCK;
  const pixLen = Math.ceil((w * h * 3 * 2) / BLOCK) * BLOCK;
  const buf = Buffer.alloc(hdrLen + pixLen);
  buf.fill(0x20, 0, hdrLen);
  cards.forEach((c, i) => buf.write(c, i * CARD, "ascii"));

  let seed = 0x517c_c1b7_2722_0a95n;
  const rand = () => {
    seed ^= (seed << 13n) & 0xffff_ffff_ffff_ffffn;
    seed ^= seed >> 7n;
    seed ^= (seed << 17n) & 0xffff_ffff_ffff_ffffn;
    return Number((seed >> 40n) & 0xffff_ffn) / 16_777_216.0 - 0.5;
  };

  const n = w * h;
  for (let y = 0; y < h; y++) {
    // Write bottom-to-top per FITS convention so screen top is y_scr = 0.
    const yScr = h - 1 - y;
    const yn = yScr / (h - 1);
    for (let x = 0; x < w; x++) {
      const xn = x / (w - 1);
      // Heavy warm orange streetlight dome entering from left and bottom edges + centered teal/red nebula.
      const leftLp = Math.pow(1 - xn, 1.9) * 0.24;
      const botLp = Math.pow(yn, 2.0) * 0.14;
      const dx = xn - 0.5;
      const dy = yn - 0.5;
      const neb = 0.16 * Math.exp(-(dx * dx + dy * dy) / (2 * 0.13 * 0.13));
      const grain = rand() * 0.032;
      const cNoise = rand() * 0.022;
      const rgb = [
        Math.min(1, Math.max(0, 0.02 + leftLp + botLp + neb * 0.95 + grain + cNoise)),
        Math.min(1, Math.max(0, 0.02 + leftLp * 0.65 + botLp * 0.62 + neb * 0.72 + grain - cNoise * 0.7)),
        Math.min(1, Math.max(0, 0.02 + leftLp * 0.30 + botLp * 0.35 + neb * 0.88 + grain + cNoise * 0.9)),
      ];
      const p = y * w + x;
      for (let c = 0; c < 3; c++) {
        const u16 = Math.round(rgb[c] * 65535);
        buf.writeInt16BE(u16 - 32768, hdrLen + (c * n + p) * 2);
      }
    }
  }
  return buf;
}

async function clickRect(page, key) {
  const r = await page.evaluate((k) => window.__astroUi?.rects?.[k], key);
  assert(Array.isArray(r), `Missing desktop UI rect '${key}'`);
  await page.mouse.click(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
  await page.waitForTimeout(260);
}

async function tapRect(page, key) {
  const r = await page.evaluate((k) => window.__astroUi?.rects?.[k], key);
  assert(Array.isArray(r), `Missing mobile UI rect '${key}'`);
  await page.touchscreen.tap(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
  await page.waitForTimeout(260);
}

async function dropFits(page, filename, bytes) {
  await page.evaluate(
    ({ name, arr }) => {
      const f = new File([new Uint8Array(arr)], name, { type: "application/fits" });
      const dt = new DataTransfer();
      dt.items.add(f);
      const canvas = document.getElementById("astro_canvas");
      for (const ev of ["dragenter", "dragover", "drop"]) {
        canvas.dispatchEvent(new DragEvent(ev, { bubbles: true, cancelable: true, dataTransfer: dt }));
      }
    },
    { name: filename, arr: Array.from(bytes) },
  );
  await page.waitForFunction(
    (expected) =>
      window.__astroUi?.hasImage === true &&
      window.__astroUi?.uploadState === "ready" &&
      window.__astroUi?.loadedName === expected,
    filename,
    { timeout: 30000 },
  );
  await page.waitForTimeout(450);
}

async function verifyDesktopPresetsAndCumulativePipeline() {
  const { browser, page, pageErrors } = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 1440, height: 900 },
  });

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );

    const sideLpFits = buildHeavySideLpNoisyFits();
    await dropFits(page, "heavy_side_lp.fits", sideLpFits);

    // 1. Clean Start: Steps 4..15 all OFF.
    const cleanUi = await page.evaluate(() => window.__astroUi);
    assert(cleanUi.enabledCount === 0, `expected Clean Start enabledCount===0, got ${cleanUi.enabledCount}`);
    for (let k = 4; k <= 15; k++) {
      assert(cleanUi.enabled[String(k)] === false, `expected step ${k} OFF at start`);
    }

    const [vx, vy, vw, vh] = cleanUi.rects.viewport.map(Math.round);
    const shotCleanStep3 = await page.screenshot();
    saveShot(OUT_DIR, "preset_01_clean_side_lp.png", shotCleanStep3);

    // Clicking Step 10 while ALL steps are OFF must NOT secretly alter image vs Step 3!
    await clickRect(page, "sidebar_step_10");
    await page.waitForTimeout(300);
    const shotStep10StillOff = await page.screenshot();
    const untouchedDiff = cropMeanAbsDiff(
      shotCleanStep3,
      shotStep10StillOff,
      vx + 30,
      vy + 30,
      vx + vw - 30,
      vy + vh - 30,
    );
    console.log("Desktop Step 10 while OFF vs Step 3 diff:", untouchedDiff.toFixed(3));
    assert(untouchedDiff < 0.8, `Step 10 while OFF should match Step 3 untouched, diff=${untouchedDiff}`);

    // Enable ONLY Step 10 -> capture A.
    await clickRect(page, "sidebar_chk_10");
    await page.waitForTimeout(400);
    const shotOnly10 = await page.screenshot();
    const leftEdge10 = cropStats(
      shotOnly10,
      vx + Math.round(vw * 0.06),
      vy + Math.round(vh * 0.25),
      vx + Math.round(vw * 0.18),
      vy + Math.round(vh * 0.75),
    );
    const rightEdge10 = cropStats(
      shotOnly10,
      vx + Math.round(vw * 0.82),
      vy + Math.round(vh * 0.25),
      vx + Math.round(vw * 0.94),
      vy + Math.round(vh * 0.75),
    );
    console.log("Only Step 10 left orange glare:", leftEdge10, "right dark edge:", rightEdge10);

    // Enable Step 4 before Step 10 -> capture B (should reduce left side glow relative to right!).
    await clickRect(page, "sidebar_chk_4");
    await page.waitForTimeout(450);
    const shot4And10 = await page.screenshot();
    const diff4Added = cropMeanAbsDiff(
      shotOnly10,
      shot4And10,
      vx + 30,
      vy + 30,
      vx + vw - 30,
      vy + vh - 30,
    );
    const leftEdge4_10 = cropStats(
      shot4And10,
      vx + Math.round(vw * 0.06),
      vy + Math.round(vh * 0.25),
      vx + Math.round(vw * 0.18),
      vy + Math.round(vh * 0.75),
    );
    const rightEdge4_10 = cropStats(
      shot4And10,
      vx + Math.round(vw * 0.82),
      vy + Math.round(vh * 0.25),
      vx + Math.round(vw * 0.94),
      vy + Math.round(vh * 0.75),
    );
    const imbalanceBefore = Math.abs(leftEdge10.meanR - rightEdge10.meanR);
    const imbalanceAfter = Math.abs(leftEdge4_10.meanR - rightEdge4_10.meanR);
    console.log("Added Step 4 diff:", diff4Added.toFixed(2), "L/R red imbalance:", imbalanceBefore.toFixed(1), "->", imbalanceAfter.toFixed(1));
    assert(diff4Added > 5.0 && imbalanceAfter < imbalanceBefore * 0.65, `Step 4 failed to flatten side LP: diff=${diff4Added}, imbal ${imbalanceBefore}->${imbalanceAfter}`);

    // Turn Step 4 OFF again -> Step 10 reverts back to match shotOnly10!
    await clickRect(page, "sidebar_chk_4");
    await page.waitForTimeout(400);
    const shotReverted10 = await page.screenshot();
    const revertDiff = cropMeanAbsDiff(
      shotOnly10,
      shotReverted10,
      vx + 30,
      vy + 30,
      vx + vw - 30,
      vy + vh - 30,
    );
    console.log("Step 4 turned OFF revert diff vs Only-10:", revertDiff.toFixed(3));
    assert(revertDiff < 0.9, `Expected disabling Step 4 to revert cleanly, diff=${revertDiff}`);

    // 2. Apply "Heavy Side Light Pollution" Preset via active-chain bar dropdown
    await clickRect(page, "preset_picker");
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.preset_opt_city_lp),
      undefined,
      { timeout: 5000 },
    );
    await clickRect(page, "preset_opt_city_lp");
    await page.waitForFunction(
      () => window.__astroUi?.activePreset === "city_lp",
      undefined,
      { timeout: 8000 },
    );
    // Select Step 14 or toggle View: Final Output so we see full preset result even from earlier step!
    await clickRect(page, "sidebar_step_4");
    await clickRect(page, "view_mode_toggle");
    await page.waitForFunction(
      () => window.__astroUi?.viewMode === "final",
      undefined,
      { timeout: 5000 },
    );
    await page.waitForTimeout(550);

    const cityState = await page.evaluate(() => window.__astroUi);
    assert(cityState.enabled["4"] && cityState.enabled["6"] && cityState.enabled["9"] && cityState.enabled["10"] && cityState.enabled["14"], "missing expected City LP steps");
    assert(!cityState.enabled["5"] && !cityState.enabled["8"], "City LP preset should skip sharpening steps 5 and 8");
    const shotCityLp = await page.screenshot();
    saveShot(OUT_DIR, "preset_02_city_lp_applied.png", shotCityLp);

    // 3. Apply "Noisy / Short Exposure" Preset and verify roughness drops cleanly vs untouched
    await clickRect(page, "preset_picker");
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.preset_opt_noisy),
      undefined,
      { timeout: 5000 },
    );
    await clickRect(page, "preset_opt_noisy");
    await page.waitForFunction(
      () => window.__astroUi?.activePreset === "noisy",
      undefined,
      { timeout: 8000 },
    );
    await page.waitForTimeout(550);
    const shotNoisyPreset = await page.screenshot();
    saveShot(OUT_DIR, "preset_03_noisy_applied.png", shotNoisyPreset);
    const skyRoughClean = cropHighFreqRoughness(shotOnly10, vx + Math.round(vw * 0.72), vy + Math.round(vh * 0.18), vx + Math.round(vw * 0.90), vy + Math.round(vh * 0.38));
    const skyRoughDenoised = cropHighFreqRoughness(shotNoisyPreset, vx + Math.round(vw * 0.72), vy + Math.round(vh * 0.18), vx + Math.round(vw * 0.90), vy + Math.round(vh * 0.38));
    console.log("Desktop Noisy Preset sky roughness:", skyRoughClean.toFixed(3), "->", skyRoughDenoised.toFixed(3));
    assert(skyRoughDenoised < skyRoughClean, `Expected Noisy preset to smooth sky grain: ${skyRoughClean} -> ${skyRoughDenoised}`);

    assert(pageErrors.length === 0, `desktop presets pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function verifyMobilePresetsAndStepToggle() {
  const { browser, page, pageErrors } = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );

    await dropFits(page, "mobile_side_lp.fits", buildHeavySideLpNoisyFits());
    const initMob = await page.evaluate(() => window.__astroUi);
    assert(initMob.enabledCount === 0, `expected mobile Clean Start enabledCount===0, got ${initMob.enabledCount}`);
    const shotMobClean = await page.screenshot();

    // Step forward via mobile_next to Step 4 and toggle ON right from the step bar pill!
    while ((await page.evaluate(() => window.__astroUi?.activeStep)) !== 4) {
      await tapRect(page, "mobile_next");
    }
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.mobile_step_toggle),
      undefined,
      { timeout: 5000 },
    );
    await tapRect(page, "mobile_step_toggle");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["4"] === true,
      undefined,
      { timeout: 6000 },
    );
    await page.waitForTimeout(400);
    const shotMobBgOn = await page.screenshot();
    const [vx, vy, vw, vh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);
    const mobBgDiff = cropMeanAbsDiff(shotMobClean, shotMobBgOn, vx + 10, vy + 10, vx + vw - 10, vy + vh - 10);
    console.log("Mobile step bar ON toggle Step 4 diff:", mobBgDiff.toFixed(2));
    assert(mobBgDiff > 5.0, `Expected mobile step toggle to apply Step 4 visibly, diff=${mobBgDiff}`);

    // Open Mobile Steps drawer & tap City / Side LP preset pill
    await tapRect(page, "mobile_tab_steps");
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.mobile_preset_city_lp),
      undefined,
      { timeout: 6000 },
    );
    await tapRect(page, "mobile_preset_city_lp");
    await page.waitForFunction(
      () => window.__astroUi?.activePreset === "city_lp",
      undefined,
      { timeout: 8000 },
    );
    await tapRect(page, "mobile_tab_view");
    await page.waitForTimeout(450);
    saveShot(OUT_DIR, "preset_04_mobile_city_lp.png", await page.screenshot());

    assert(pageErrors.length === 0, `mobile presets pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function main() {
  console.log("--- 1/2 Verifying Desktop Clean Start, Cumulative Steps & Side-LP/Noisy Presets ---");
  await verifyDesktopPresetsAndCumulativePipeline();

  console.log("--- 2/2 Verifying Mobile Clean Start, Step Bar ON/OFF Toggle & Presets ---");
  await verifyMobilePresetsAndStepToggle();

  console.log(`ALL PRESETS & CUMULATIVE PIPELINE E2E CHECKS PASSED! Screenshots in ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
