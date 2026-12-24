// E2E verification for:
// 1. Clean Start (steps 04-15 OFF by default on upload) & strict cumulative step behavior
// 2. Heavy Side Light Pollution & Noisy/Short Exposure presets (desktop + mobile)
// 3. View Mode (Through Step vs Final Output) & Before-reference toggles
import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  assert,
  assertNoRuntimeErrors,
  cropDiffMetrics,
  cropHighFreqRoughness,
  cropMeanAbsDiff,
  cropStats,
  launchAstroPage,
  saveShot,
  studioUrl,
  waitForPipelineIdle,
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
  await waitForPipelineIdle(page, 30000);
}

async function tapRect(page, key) {
  const r = await page.evaluate((k) => window.__astroUi?.rects?.[k], key);
  assert(Array.isArray(r), `Missing mobile UI rect '${key}'`);
  await page.touchscreen.tap(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
  await page.waitForTimeout(260);
  await waitForPipelineIdle(page, 30000);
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
  await waitForPipelineIdle(page, 30000);
}

async function verifyDesktopPresetsAndCumulativePipeline() {
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 1440, height: 900 },
  });
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );

    const sideLpFits = buildHeavySideLpNoisyFits();
    await dropFits(page, "heavy_side_lp.fits", sideLpFits);

    // 1. Clean Start: Steps 4..17 all OFF.
    const cleanUi = await page.evaluate(() => window.__astroUi);
    assert(cleanUi.enabledCount === 0, `expected Clean Start enabledCount===0, got ${cleanUi.enabledCount}`);
    for (let k = 4; k <= 17; k++) {
      assert(cleanUi.enabled[String(k)] === false, `expected step ${k} OFF at start`);
    }

    const [vx, vy, vw, vh] = cleanUi.rects.viewport.map(Math.round);
    const shotCleanStep3 = await page.screenshot();
    saveShot(OUT_DIR, "preset_01_clean_side_lp.png", shotCleanStep3);

    // Clicking Step 11 while ALL steps are OFF must NOT secretly alter image vs Step 3!
    await clickRect(page, "sidebar_step_11");
    await page.waitForTimeout(300);
    const shotStep11StillOff = await page.screenshot();
    const untouchedDiff = cropMeanAbsDiff(
      shotCleanStep3,
      shotStep11StillOff,
      vx + 30,
      vy + 30,
      vx + vw - 30,
      vy + vh - 30,
    );
    console.log("Desktop Step 11 while OFF vs Step 3 diff:", untouchedDiff.toFixed(3));
    assert(untouchedDiff < 0.8, `Step 11 while OFF should match Step 3 untouched, diff=${untouchedDiff}`);

    // Enable ONLY Step 11 -> capture A.
    await clickRect(page, "sidebar_chk_11");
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
    console.log("Only Step 11 left orange glare:", leftEdge10, "right dark edge:", rightEdge10);

    // Enable Step 5 before Step 11 -> capture B (should reduce left side glow relative to right!).
    await clickRect(page, "sidebar_chk_5");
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
    console.log("Added Step 5 diff:", diff4Added.toFixed(2), "L/R red imbalance:", imbalanceBefore.toFixed(1), "->", imbalanceAfter.toFixed(1));
    assert(diff4Added > 5.0 && imbalanceAfter < imbalanceBefore * 0.65, `Step 5 failed to flatten side LP: diff=${diff4Added}, imbal ${imbalanceBefore}->${imbalanceAfter}`);

    // Turn Step 5 OFF again -> Step 11 reverts back to match shotOnly10!
    await clickRect(page, "sidebar_chk_5");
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
    console.log("Step 5 turned OFF revert diff vs Only-11:", revertDiff.toFixed(3));
    assert(revertDiff < 0.9, `Expected disabling Step 5 to revert cleanly, diff=${revertDiff}`);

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
    // Switch to Step 16 (no Step 5 green sample overlay) while keeping View: Final Output active.
    await clickRect(page, "sidebar_step_16");
    await clickRect(page, "view_mode_toggle");
    await page.waitForFunction(
      () => window.__astroUi?.viewMode === "final" && window.__astroUi?.activeStep === 16,
      undefined,
      { timeout: 5000 },
    );
    await page.waitForTimeout(550);

    const cityState = await page.evaluate(() => window.__astroUi);
    assert(
      cityState.enabled["5"] &&
        cityState.enabled["7"] &&
        cityState.enabled["9"] &&
        cityState.enabled["10"] &&
        cityState.enabled["11"] &&
        cityState.enabled["12"] &&
        cityState.enabled["14"] &&
        cityState.enabled["15"] &&
        cityState.enabled["16"],
      "missing expected City LP steps",
    );
    assert(!cityState.enabled["6"] && !cityState.enabled["8"], "City LP preset should skip sharpening steps 6 and 8");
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
    await clickRect(page, "sidebar_step_16");
    await page.waitForTimeout(550);
    const shotNoisyPreset = await page.screenshot();
    saveShot(OUT_DIR, "preset_03_noisy_applied.png", shotNoisyPreset);
    const skyRoughClean = cropHighFreqRoughness(shotOnly10, vx + Math.round(vw * 0.72), vy + Math.round(vh * 0.18), vx + Math.round(vw * 0.90), vy + Math.round(vh * 0.38));
    const skyRoughDenoised = cropHighFreqRoughness(shotNoisyPreset, vx + Math.round(vw * 0.72), vy + Math.round(vh * 0.18), vx + Math.round(vw * 0.90), vy + Math.round(vh * 0.38));
    console.log("Desktop Noisy Preset sky roughness:", skyRoughClean.toFixed(3), "->", skyRoughDenoised.toFixed(3));
    assert(skyRoughDenoised < skyRoughClean, `Expected Noisy preset to smooth sky grain: ${skyRoughClean} -> ${skyRoughDenoised}`);

    assertNoRuntimeErrors(session, "desktop presets");
  } finally {
    await browser.close();
  }
}

async function verifyMobilePresetsAndStepToggle() {
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const { browser, page } = session;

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

    // Step forward via mobile_next to Step 5 and toggle ON right from the step bar pill!
    while ((await page.evaluate(() => window.__astroUi?.activeStep)) !== 5) {
      await tapRect(page, "mobile_next");
    }
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.mobile_step_toggle),
      undefined,
      { timeout: 5000 },
    );
    await tapRect(page, "mobile_step_toggle");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["5"] === true,
      undefined,
      { timeout: 6000 },
    );
    await page.waitForTimeout(400);
    const shotMobBgOn = await page.screenshot();
    const [vx, vy, vw, vh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);
    const mobBgDiff = cropMeanAbsDiff(shotMobClean, shotMobBgOn, vx + 10, vy + 10, vx + vw - 10, vy + vh - 10);
    console.log("Mobile step bar ON toggle Step 5 diff:", mobBgDiff.toFixed(2));
    assert(mobBgDiff > 5.0, `Expected mobile step toggle to apply Step 5 visibly, diff=${mobBgDiff}`);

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

    assertNoRuntimeErrors(session, "mobile presets");
  } finally {
    await browser.close();
  }
}

function buildBorderedMagentaFits(w = 192, h = 128) {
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

  const n = w * h;
  const border = 14;
  for (let y = 0; y < h; y++) {
    const yScr = h - 1 - y;
    for (let x = 0; x < w; x++) {
      let rgb = [0, 0, 0];
      if (x >= border && x < w - border && yScr >= border && yScr < h - border) {
        const xn = x / (w - 1) - 0.5;
        const yn = yScr / (h - 1) - 0.5;
        const core = 0.24 * Math.exp(-(xn * xn + yn * yn) / (2 * 0.14 * 0.14));
        rgb = [
          Math.min(1, 0.14 + core * 0.9),
          Math.min(1, 0.05 + core * 0.8),
          Math.min(1, 0.14 + core * 0.85),
        ];
      }
      const p = y * w + x;
      for (let c = 0; c < 3; c++) {
        buf.writeInt16BE(Math.round(rgb[c] * 65535) - 32768, hdrLen + (c * n + p) * 2);
      }
    }
  }
  return buf;
}

async function verifyStarlessDownstreamPersistence() {
  const session = await launchAstroPage(
    studioUrl(E2E_URL, "?target=veil&preset=clean"),
    { viewport: { width: 1440, height: 900 } },
  );
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === true,
      undefined,
      { timeout: 30000 },
    );
    const [vx, vy, vw, vh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);

    await clickRect(page, "sidebar_step_16");
    await clickRect(page, "sidebar_chk_11");
    await clickRect(page, "sidebar_chk_16");
    await page.waitForTimeout(550);
    const shotStarred = await page.screenshot();

    await clickRect(page, "sidebar_step_9");
    await clickRect(page, "sidebar_chk_9");
    await page.waitForTimeout(550);

    await clickRect(page, "sidebar_step_11");
    await page.waitForTimeout(450);
    const shotStarless11 = await page.screenshot();

    await clickRect(page, "sidebar_step_16");
    await page.waitForTimeout(500);
    const shotStarless16 = await page.screenshot();
    saveShot(OUT_DIR, "preset_05_starless_downstream.png", shotStarless16);

    const diff16 = cropDiffMetrics(shotStarred, shotStarless16, vx + 30, vy + 30, vx + vw - 30, vy + vh - 30);
    const roughStarred = cropHighFreqRoughness(shotStarred, vx + 30, vy + 30, vx + vw - 30, vy + vh - 30);
    const roughStarless = cropHighFreqRoughness(shotStarless16, vx + 30, vy + 30, vx + vw - 30, vy + vh - 30);
    console.log(
      `Starless downstream check: max=${diff16.maxPixelDiff} px=${diff16.changedPixels} mean=${diff16.meanAbsDiff.toFixed(2)} roughness ${roughStarred.toFixed(3)} -> ${roughStarless.toFixed(3)}`,
    );
    assert(
      diff16.maxPixelDiff >= 100 &&
        diff16.changedPixels >= 2000 &&
        roughStarless < roughStarred * 0.95,
      `Expected Step 9 Starless to stay removed at Step 16 (diff=${JSON.stringify(diff16)}, rough ${roughStarred}->${roughStarless})`,
    );
    assert(shotStarless11.length > 0, "expected Step 11 render");

    await clickRect(page, "sidebar_chk_9");
    await clickRect(page, "sidebar_step_16");
    await page.waitForTimeout(500);
    const shotReverted = await page.screenshot();
    const revertDiff = cropMeanAbsDiff(shotStarred, shotReverted, vx + 30, vy + 30, vx + vw - 30, vy + vh - 30);
    console.log("Starless OFF revert diff at Step 16:", revertDiff.toFixed(3));
    assert(revertDiff < 1.2, `Expected turning Step 9 OFF to restore stars at Step 16, diff=${revertDiff}`);
    assertNoRuntimeErrors(session, "starless persistence");
  } finally {
    await browser.close();
  }
}

async function verifyAutoTuneSteps() {
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 1440, height: 900 },
  });
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );

    await dropFits(page, "bordered_magenta.fits", buildBorderedMagentaFits());

    await clickRect(page, "sidebar_step_4");
    await clickRect(page, "step_auto_btn");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["4"] === true && (window.__astroUi?.linearCropLeft ?? 0) > 0.02,
      undefined,
      { timeout: 8000 },
    );

    await clickRect(page, "sidebar_step_5");
    await clickRect(page, "step_auto_btn");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["5"] === true,
      undefined,
      { timeout: 8000 },
    );

    await clickRect(page, "sidebar_step_12");
    await clickRect(page, "step_auto_btn");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["12"] === true,
      undefined,
      { timeout: 8000 },
    );

    // Disable Step 5 background subtraction so Step 15 Auto measures the raw magenta cast directly.
    await clickRect(page, "sidebar_chk_5");
    await clickRect(page, "sidebar_step_15");
    await clickRect(page, "step_auto_btn");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["15"] === true && window.__astroUi?.scnrChannel === "Magenta",
      undefined,
      { timeout: 8000 },
    );
    const ui = await page.evaluate(() => window.__astroUi);
    console.log("Auto-tune verification:", {
      cropLeft: ui.linearCropLeft,
      scnrChannel: ui.scnrChannel,
      enabled5: ui.enabled["5"],
      enabled12: ui.enabled["12"],
    });
    assertNoRuntimeErrors(session, "auto-tune steps");
  } finally {
    await browser.close();
  }
}

async function verifyPollutionMapAndControlTipsDesktopAndMobile() {
  // Desktop
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 1440, height: 900 },
  });
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );
    await dropFits(page, "lp_map_desktop.fits", buildHeavySideLpNoisyFits());
    await clickRect(page, "sidebar_step_5");
    await page.waitForTimeout(350);
    const [vx, vy, vw, vh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);
    const shotBase = await page.screenshot();

    await clickRect(page, "bg_pollution_map_chk");
    await page.waitForFunction(() => window.__astroUi?.pollutionMapOn === true, undefined, { timeout: 6000 });
    await page.waitForTimeout(450);
    const shotMap = await page.screenshot();
    saveShot(OUT_DIR, "preset_06_pollution_map.png", shotMap);
    const mapDiff = cropMeanAbsDiff(shotBase, shotMap, vx + 30, vy + 30, vx + vw - 30, vy + vh - 30);
    console.log("Desktop Pollution Map viewport diff:", mapDiff.toFixed(2));
    assert(mapDiff > 3.0, `Expected visible Pollution Map overlay, diff=${mapDiff}`);
    await clickRect(page, "bg_pollution_map_chk");
    await page.waitForFunction(() => window.__astroUi?.pollutionMapOn === false, undefined, { timeout: 6000 });

    await clickRect(page, "control_tips_toggle");
    await page.waitForFunction(() => window.__astroUi?.showControlTips === true, undefined, { timeout: 6000 });
    await page.waitForTimeout(300);
    const shotTips = await page.screenshot();
    saveShot(OUT_DIR, "preset_07_control_tips_on.png", shotTips);
    const inspDiff = cropMeanAbsDiff(shotBase, shotTips, 1130, 100, 1435, 700);
    console.log("Desktop Tips ON inspector diff:", inspDiff.toFixed(2));
    assert(inspDiff > 1.0, `Expected Tips toggle to show under-control notes, diff=${inspDiff}`);
    await clickRect(page, "control_tips_toggle");
    assertNoRuntimeErrors(session, "desktop map+tips");
  } finally {
    await browser.close();
  }

  // Mobile
  const mSession = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const { browser: mb, page: mp } = mSession;

  try {
    await mp.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );
    await dropFits(mp, "lp_map_mobile.fits", buildHeavySideLpNoisyFits());
    while ((await mp.evaluate(() => window.__astroUi?.activeStep)) !== 5) {
      await tapRect(mp, "mobile_next");
    }
    await tapRect(mp, "mobile_tab_adjust");
    await mp.waitForFunction(
      () =>
        window.__astroUi?.mobileTab === "adjust" &&
        Array.isArray(window.__astroUi?.rects?.control_tips_toggle) &&
        Array.isArray(window.__astroUi?.rects?.bg_pollution_map_chk),
      undefined,
      { timeout: 6000 },
    );

    await tapRect(mp, "control_tips_toggle");
    await mp.waitForFunction(() => window.__astroUi?.showControlTips === true, undefined, { timeout: 6000 });
    const overflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(overflow <= 2, `Mobile horizontal overflow with Tips ON: ${overflow}`);

    await tapRect(mp, "bg_pollution_map_chk");
    await mp.waitForFunction(() => window.__astroUi?.pollutionMapOn === true, undefined, { timeout: 6000 });
    await mp.waitForTimeout(450);
    saveShot(OUT_DIR, "preset_08_mobile_tips_and_map.png", await mp.screenshot());
    assertNoRuntimeErrors(mSession, "mobile map+tips");
  } finally {
    await mb.close();
  }
}

async function verifySyncedPresetsAndAutoMode() {
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 1440, height: 900 },
  });
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );

    // 1. Auto Match recommends and applies Heavy Side Light Pollution preset with Auto-synced steps
    await dropFits(page, "sync_side_lp.fits", buildHeavySideLpNoisyFits());
    const initRec = await page.evaluate(() => window.__astroUi?.recommendedPreset);
    assert(initRec === "city_lp", `expected recommendedPreset==='city_lp', got ${initRec}`);
    await clickRect(page, "auto_match_preset_btn");
    await page.waitForFunction(
      () =>
        window.__astroUi?.activePreset === "city_lp" &&
        window.__astroUi?.presetCustomized === false &&
        (window.__astroUi?.autoSyncedCount ?? 0) >= 9,
      undefined,
      { timeout: 10000 },
    );

    // 2. Bordered magenta cast: city_lp auto-trims borders; turning Steps 5 & 7 OFF resyncs Step 15 to Magenta
    await dropFits(page, "sync_bordered_magenta.fits", buildBorderedMagentaFits());
    await clickRect(page, "preset_picker");
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.preset_opt_city_lp),
      undefined,
      { timeout: 5000 },
    );
    await clickRect(page, "preset_opt_city_lp");
    await page.waitForFunction(
      () =>
        window.__astroUi?.activePreset === "city_lp" &&
        window.__astroUi?.enabled?.["4"] === true &&
        (window.__astroUi?.linearCropLeft ?? 0) > 0.02,
      undefined,
      { timeout: 10000 },
    );

    await clickRect(page, "sidebar_chk_5");
    await page.waitForFunction(() => window.__astroUi?.enabled?.["5"] === false, undefined, { timeout: 6000 });
    await clickRect(page, "sidebar_chk_7");
    await page.waitForFunction(
      () =>
        window.__astroUi?.enabled?.["7"] === false &&
        window.__astroUi?.activePreset === "city_lp" &&
        window.__astroUi?.autoSynced?.["15"] === true &&
        window.__astroUi?.scnrChannel === "Magenta",
      undefined,
      { timeout: 10000 },
    );

    // 3. Re-load heavy_side_lp, apply Auto Match, click Step 11 Auto -> keeps activePreset & high edge rolloff
    await dropFits(page, "sync_side_lp_2.fits", buildHeavySideLpNoisyFits());
    await clickRect(page, "auto_match_preset_btn");
    await page.waitForFunction(
      () => window.__astroUi?.activePreset === "city_lp" && window.__astroUi?.presetCustomized === false,
      undefined,
      { timeout: 10000 },
    );
    await clickRect(page, "sidebar_step_11");
    await clickRect(page, "step_auto_btn");
    await page.waitForFunction(
      () =>
        window.__astroUi?.activePreset === "city_lp" &&
        window.__astroUi?.autoSynced?.["11"] === true &&
        (window.__astroUi?.ghsPollutionRolloff ?? 0) >= 0.30,
      undefined,
      { timeout: 8000 },
    );

    // 4. Manual canvas edit on Step 5 marks Step 5 manual (presetCustomized=true), preserves activePreset & Step 11 Auto
    await clickRect(page, "sidebar_step_5");
    const vp = await page.evaluate(() => window.__astroUi.rects.viewport);
    await page.mouse.click(vp[0] + vp[2] * 0.28, vp[1] + vp[3] * 0.28);
    await waitForPipelineIdle(page, 15000);
    await page.waitForFunction(
      () =>
        window.__astroUi?.presetCustomized === true &&
        window.__astroUi?.autoSynced?.["5"] === false &&
        window.__astroUi?.activePreset === "city_lp" &&
        window.__astroUi?.autoSynced?.["11"] === true,
      undefined,
      { timeout: 8000 },
    );
    await clickRect(page, "step_auto_btn");
    await page.waitForFunction(
      () =>
        window.__astroUi?.autoSynced?.["5"] === true &&
        window.__astroUi?.activePreset === "city_lp",
      undefined,
      { timeout: 8000 },
    );

    assertNoRuntimeErrors(session, "desktop preset sync");
  } finally {
    await browser.close();
  }

  // 5. Mobile Auto Match
  const mSession = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const { browser: mb, page: mp } = mSession;
  try {
    await mp.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.hasImage === false,
      undefined,
      { timeout: 30000 },
    );
    await dropFits(mp, "sync_mobile_lp.fits", buildHeavySideLpNoisyFits());
    await tapRect(mp, "mobile_tab_steps");
    await mp.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.mobile_preset_auto_match),
      undefined,
      { timeout: 6000 },
    );
    await tapRect(mp, "mobile_preset_auto_match");
    await mp.waitForFunction(
      () =>
        window.__astroUi?.activePreset === "city_lp" &&
        (window.__astroUi?.autoSyncedCount ?? 0) >= 9,
      undefined,
      { timeout: 10000 },
    );
    const overflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(overflow <= 2, `Mobile horizontal overflow with Auto Match: ${overflow}`);
    await tapRect(mp, "mobile_tab_view");
    await mp.waitForTimeout(450);
    saveShot(OUT_DIR, "preset_09_mobile_auto_match.png", await mp.screenshot());
    assertNoRuntimeErrors(mSession, "mobile preset sync");
  } finally {
    await mb.close();
  }
}

async function main() {
  console.log("--- 1/6 Verifying Desktop Clean Start, Cumulative Steps & Side-LP/Noisy Presets ---");
  await verifyDesktopPresetsAndCumulativePipeline();

  console.log("--- 2/6 Verifying Mobile Clean Start, Step Bar ON/OFF Toggle & Presets ---");
  await verifyMobilePresetsAndStepToggle();

  console.log("--- 3/6 Verifying Starless Downstream Propagation Regression ---");
  await verifyStarlessDownstreamPersistence();

  console.log("--- 4/6 Verifying Per-Step Auto Button (Trim, BG, Chroma NR, Magenta SCNR) ---");
  await verifyAutoTuneSteps();

  console.log("--- 5/6 Verifying Pollution Map Overlay & Control Tips Toggle (Desktop + Mobile) ---");
  await verifyPollutionMapAndControlTipsDesktopAndMobile();

  console.log("--- 6/6 Verifying Synced Presets, Auto Match & Downstream Auto-Resync (Desktop + Mobile) ---");
  await verifySyncedPresetsAndAutoMode();

  console.log(`ALL PRESETS, STARLESS, AUTO-TUNE & SYNC E2E CHECKS PASSED! Screenshots in ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
