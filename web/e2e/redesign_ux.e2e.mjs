import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  assert,
  assertNoRuntimeErrors,
  cropMeanAbsDiff,
  cropStats,
  launchAstroPage,
  saveShot,
  studioUrl,
  waitForFrames,
  waitForPipelineIdle,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

async function clickRect(page, key) {
  const r = await page.evaluate((k) => window.__astroUi?.rects?.[k], key);
  assert(Array.isArray(r), `Missing desktop UI rect '${key}'`);
  await page.mouse.click(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
  await page.waitForTimeout(280);
}

async function tapRect(page, key) {
  const r = await page.evaluate((k) => window.__astroUi?.rects?.[k], key);
  assert(Array.isArray(r), `Missing mobile UI rect '${key}'`);
  await page.touchscreen.tap(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
  await page.waitForTimeout(280);
}

async function verifyHomepageLearnAndDeepLinks() {
  // 1. Desktop Homepage
  const session = await launchAstroPage(E2E_URL, {
    viewport: { width: 1440, height: 900 },
    waitForWasm: false,
  });
  const { browser, page } = session;

  try {
    const wasmReqs = [];
    page.on("request", (req) => {
      if (req.url().endsWith(".wasm")) wasmReqs.push(req.url());
    });
    await page.reload({ waitUntil: "networkidle" });
    assert(wasmReqs.length === 0, `expected 0 wasm requests on /, got ${wasmReqs.length}`);

    saveShot(OUT_DIR, "redesign_01_home_desktop.png", await page.screenshot());

    // Step rail alignment: step 00 and step 17 sit on the same row at 1440px.
    const railBoxes = await page.evaluate(() => {
      const s0 = document.querySelector('.step-num-btn[data-step="0"]')?.getBoundingClientRect();
      const s17 = document.querySelector('.step-num-btn[data-step="17"]')?.getBoundingClientRect();
      return { y0: s0?.y, y17: s17?.y };
    });
    assert(
      railBoxes.y0 !== undefined && railBoxes.y17 !== undefined && Math.abs(railBoxes.y0 - railBoxes.y17) < 4,
      `expected 18-step rail in a single row at 1440px: ${JSON.stringify(railBoxes)}`,
    );

    // Navigate to /learn and test 0 wasm + live glossary filter.
    await page.goto(new URL("/learn", E2E_URL).toString(), { waitUntil: "networkidle" });
    assert(wasmReqs.length === 0, `expected 0 wasm requests on /learn, got ${wasmReqs.length}`);
    saveShot(OUT_DIR, "redesign_03_learn_desktop.png", await page.screenshot());

    await page.fill("#glossary_filter", "scnr");
    await page.waitForTimeout(120);
    const visibleGlossary = await page.locator(".glossary-card:not(.is-hidden)").count();
    assert(visibleGlossary === 1, `expected 1 matching SCNR glossary card, got ${visibleGlossary}`);

    // Test Troubleshooting deep-link directly into Studio Step 15 from /learn.
    await page.click('.issue-card a[href*="step=15"]');
    await page.waitForURL("**/studio?target=m16&preset=balanced&step=15*", { timeout: 20000 });
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.activeStep === 15,
      undefined,
      { timeout: 60000 },
    );

    assertNoRuntimeErrors(session, "redesign home/learn desktop");
  } finally {
    await browser.close();
  }

  // 2. Mobile Homepage + /learn overflow check (390x844)
  const mSession = await launchAstroPage(E2E_URL, {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    waitForWasm: false,
  });
  const { browser: mb, page: mp } = mSession;

  try {
    await mp.waitForTimeout(250);
    const homeOverflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(homeOverflow <= 2, `mobile home overflow: ${homeOverflow}px`);
    saveShot(OUT_DIR, "redesign_02_home_mobile.png", await mp.screenshot());

    await mp.goto(new URL("/learn", E2E_URL).toString(), { waitUntil: "networkidle" });
    const learnOverflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(learnOverflow <= 2, `mobile /learn overflow: ${learnOverflow}px`);
    assertNoRuntimeErrors(mSession, "redesign home/learn mobile");
  } finally {
    await mb.close();
  }
}

async function verifyDesktopStudioRedesign() {
  const session = await launchAstroPage(
    studioUrl(E2E_URL, "?mode=beginner&target=veil"),
    { viewport: { width: 1440, height: 900 } },
  );
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () =>
        document.body.dataset.astroReady === "1" &&
        window.__astroUi?.editorMode === "beginner" &&
        Array.isArray(window.__astroUi?.rects?.beginner_auto_match_btn),
      undefined,
      { timeout: 45000 },
    );

    await clickRect(page, "beginner_auto_match_btn");
    await waitForPipelineIdle(page, 25000);
    await page.waitForFunction(
      () => (window.__astroUi?.enabledCount ?? 0) >= 8,
      undefined,
      { timeout: 25000 },
    );
    await waitForFrames(page, 2);
    const begAutoState = await page.evaluate(() => ({
      enabledCount: window.__astroUi.enabledCount,
      presetCustomized: window.__astroUi.presetCustomized,
      historyLen: window.__astroUi.historyLen,
      pipelineBusy: window.__astroUi.pipelineBusy,
      pendingCommit: window.__astroUi.pendingCommit,
    }));
    console.log("Beginner Auto Match settled:", JSON.stringify(begAutoState));
    assert(
      begAutoState.presetCustomized === false,
      `Expected presetCustomized===false after Auto Match, got ${JSON.stringify(begAutoState)}`,
    );
    assert(
      begAutoState.historyLen === 1,
      `Expected historyLen===1 after Auto Match, got ${JSON.stringify(begAutoState)}`,
    );
    const begCount = begAutoState.enabledCount;
    saveShot(OUT_DIR, "redesign_04_studio_beginner.png", await page.screenshot());

    // Verify Protect Cores slider polarity in Beginner Mode (dragging right lowers highlightProtection).
    const [bvx, bvy, bvw, bvh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);
    const hpBefore = await page.evaluate(() => window.__astroUi?.ghsHighlightProtection);
    const protectRect = await page.evaluate(() => window.__astroUi?.rects?.beginner_protect_cores);
    assert(Array.isArray(protectRect), "Missing beginner_protect_cores UI rect");
    const pCy = protectRect[1] + protectRect[3] * 0.5;
    await page.mouse.move(protectRect[0] + protectRect[2] * 0.12, pCy);
    await page.mouse.down();
    await page.mouse.move(protectRect[0] + protectRect[2] * 0.75, pCy, { steps: 8 });
    await page.mouse.up();
    await waitForPipelineIdle(page, 20000);
    const hpAfter = await page.evaluate(() => window.__astroUi?.ghsHighlightProtection);
    console.log("Beginner Protect Cores HP:", hpBefore, "->", hpAfter);
    assert(
      typeof hpBefore === "number" && typeof hpAfter === "number" && hpAfter < hpBefore,
      `Expected increasing Protect Cores to lower highlight_protection (${hpBefore} -> ${hpAfter})`,
    );

    // Toggle Beginner Light Pollution Map overlay ON/OFF and verify visible viewport change.
    const shotBeforeMap = await page.screenshot();
    await clickRect(page, "beginner_pollution_map");
    await page.waitForFunction(() => window.__astroUi?.pollutionMapOn === true, undefined, { timeout: 6000 });
    await waitForPipelineIdle(page, 15000);
    const shotAfterMap = await page.screenshot();
    const begMapDiff = cropMeanAbsDiff(shotBeforeMap, shotAfterMap, bvx + 20, bvy + 20, bvx + bvw - 20, bvy + bvh - 20);
    console.log("Beginner Pollution Map diff:", begMapDiff.toFixed(2));
    assert(begMapDiff > 3.0, `Expected Beginner Pollution Map visible overlay, diff=${begMapDiff}`);
    await clickRect(page, "beginner_pollution_map");
    await page.waitForFunction(() => window.__astroUi?.pollutionMapOn === false, undefined, { timeout: 6000 });
    await waitForPipelineIdle(page, 15000);

    // Switch Beginner -> Advanced seamlessly and verify edits preserved.
    await clickRect(page, "mode_advanced_btn");
    await page.waitForFunction(
      (c) =>
        window.__astroUi?.editorMode === "advanced" &&
        window.__astroUi?.enabledCount === c &&
        Array.isArray(window.__astroUi?.rects?.hud_sbs_btn),
      begCount,
      { timeout: 8000 },
    );
    await waitForPipelineIdle(page, 15000);
    saveShot(OUT_DIR, "redesign_05_studio_advanced.png", await page.screenshot());

    // Test Undo / Redo using Ctrl+Z / Ctrl+Shift+Z on Step 16 toggle with pixel checks.
    const [vx, vy, vw, vh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);
    const cropBox = [vx + 20, vy + 20, vx + vw - 20, vy + vh - 60];
    const before16 = await page.evaluate(() => Boolean(window.__astroUi?.enabled?.["16"]));
    const shotBeforeToggle = await page.screenshot();
    await clickRect(page, "sidebar_chk_16");
    await waitForPipelineIdle(page, 15000);
    await page.waitForFunction(
      (prev) =>
        Boolean(window.__astroUi?.enabled?.["16"]) === !prev && window.__astroUi?.canUndo === true,
      before16,
      { timeout: 6000 },
    );
    await waitForFrames(page, 2);
    const shotAfterToggle = await page.screenshot();
    const togglePxDiff = cropMeanAbsDiff(shotBeforeToggle, shotAfterToggle, ...cropBox);
    console.log("Step 16 toggle viewport diff:", togglePxDiff.toFixed(2));
    assert(togglePxDiff > 0.5, `Expected Step 16 toggle to change canvas pixels, diff=${togglePxDiff}`);

    await page.keyboard.press("Control+z");
    await waitForPipelineIdle(page, 15000);
    await page.waitForFunction(
      (prev) =>
        Boolean(window.__astroUi?.enabled?.["16"]) === prev && window.__astroUi?.canRedo === true,
      before16,
      { timeout: 6000 },
    );
    await waitForFrames(page, 2);
    const shotUndone = await page.screenshot();
    const undoPxDiff = cropMeanAbsDiff(shotBeforeToggle, shotUndone, ...cropBox);
    console.log("Undo diff vs pre-toggle:", undoPxDiff.toFixed(2));
    assert(undoPxDiff < 1.0, `Expected Ctrl+Z to restore pre-toggle pixels, diff=${undoPxDiff}`);

    await page.keyboard.press("Control+Shift+z");
    await waitForPipelineIdle(page, 15000);
    await page.waitForFunction(
      (prev) => Boolean(window.__astroUi?.enabled?.["16"]) === !prev,
      before16,
      { timeout: 6000 },
    );
    await waitForFrames(page, 2);
    const shotRedone = await page.screenshot();
    const redoPxDiff = cropMeanAbsDiff(shotAfterToggle, shotRedone, ...cropBox);
    console.log("Redo diff vs toggled:", redoPxDiff.toFixed(2));
    assert(redoPxDiff < 1.0, `Expected Ctrl+Shift+Z to restore toggled pixels, diff=${redoPxDiff}`);

    // Test Side-by-Side synchronized comparison via floating canvas HUD button.
    const shotSingle = await page.screenshot();
    await clickRect(page, "hud_sbs_btn");
    await page.waitForFunction(() => window.__astroUi?.sideBySide === true, undefined, { timeout: 6000 });
    await waitForFrames(page, 2);
    const shotSbs = await page.screenshot();
    saveShot(OUT_DIR, "redesign_06_studio_side_by_side.png", shotSbs);
    const sbsDiff = cropMeanAbsDiff(shotSingle, shotSbs, ...cropBox);
    console.log("Side-by-Side split diff vs single view:", sbsDiff.toFixed(2));
    assert(sbsDiff > 5.0, `Expected visible Side-by-Side dual view, diff=${sbsDiff}`);

    // Toggle Side-by-Side back off cleanly and check schema v2 recipe autosave + full reload restore.
    await page.keyboard.press("KeyS");
    await page.waitForFunction(
      () => window.__astroUi?.sideBySide === false && window.__astroUi?.saved === true,
      undefined,
      { timeout: 6000 },
    );
    await waitForFrames(page, 2);
    const savedEnabledCount = await page.evaluate(() => window.__astroUi.enabledCount);
    const shotPreReload = await page.screenshot();
    const savedRecipes = await page.evaluate(() =>
      Object.keys(localStorage)
        .filter((k) => k.startsWith("astro_studio_recipe_v1:"))
        .map((k) => ({ key: k, raw: localStorage.getItem(k) })),
    );
    assert(savedRecipes.length >= 1, `Expected autosaved recipe in localStorage, got ${JSON.stringify(savedRecipes)}`);
    const parsedRecipe = JSON.parse(savedRecipes[0].raw);
    assert(parsedRecipe.schema_version === 2, `Expected schema_version===2, got ${parsedRecipe.schema_version}`);

    await page.goto(studioUrl(E2E_URL, "?target=veil"), { waitUntil: "domcontentloaded", timeout: 45000 });
    await page.waitForFunction(
      () =>
        document.getElementById("loading_overlay")?.style?.display === "none" &&
        document.body.dataset.astroReady === "1" &&
        Array.isArray(window.__astroUi?.rects?.top_restore_edits_btn),
      undefined,
      { timeout: 60000 },
    );
    await clickRect(page, "top_restore_edits_btn");
    await waitForPipelineIdle(page, 25000);
    await page.waitForFunction(
      (c) => window.__astroUi?.enabledCount === c,
      savedEnabledCount,
      { timeout: 25000 },
    );
    await waitForFrames(page, 2);
    const shotRestored = await page.screenshot();
    const restoreDiff = cropMeanAbsDiff(shotPreReload, shotRestored, ...cropBox);
    console.log("Reload Restore Edits viewport diff:", restoreDiff.toFixed(2));
    assert(restoreDiff < 2.0, `Expected Restore Edits after reload to match pre-reload pixels, diff=${restoreDiff}`);

    assertNoRuntimeErrors(session, "redesign desktop studio");
  } finally {
    await browser.close();
  }
}

async function verifyMobileStudioRedesign() {
  const mSession = await launchAstroPage(
    studioUrl(E2E_URL, "?mode=beginner&target=m51"),
    { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true },
  );
  const { browser, page } = mSession;

  try {
    await page.waitForFunction(
      () =>
        document.body.dataset.astroReady === "1" &&
        window.__astroUi?.editorMode === "beginner" &&
        Array.isArray(window.__astroUi?.rects?.mobile_tab_steps),
      undefined,
      { timeout: 45000 },
    );

    await tapRect(page, "mobile_tab_steps");
    await page.waitForFunction(
      () =>
        window.__astroUi?.mobileTab === "steps" &&
        Array.isArray(window.__astroUi?.rects?.beginner_auto_match_btn),
      undefined,
      { timeout: 6000 },
    );
    await tapRect(page, "beginner_auto_match_btn");
    await waitForPipelineIdle(page, 25000);
    await page.waitForFunction(() => (window.__astroUi?.enabledCount ?? 0) >= 6, undefined, { timeout: 25000 });
    await page.waitForTimeout(350);
    saveShot(OUT_DIR, "redesign_07_mobile_beginner.png", await page.screenshot());

    await tapRect(page, "mobile_tab_adjust");
    await page.waitForFunction(() => window.__astroUi?.mobileTab === "adjust", undefined, { timeout: 6000 });
    await page.waitForTimeout(300);
    saveShot(OUT_DIR, "redesign_08_mobile_adjust.png", await page.screenshot());

    await tapRect(page, "mobile_mode_advanced");
    await page.waitForFunction(() => window.__astroUi?.editorMode === "advanced", undefined, { timeout: 6000 });

    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(overflow <= 2, `mobile studio overflow: ${overflow}px`);
    assertNoRuntimeErrors(mSession, "redesign mobile studio");
  } finally {
    await browser.close();
  }
}

async function main() {
  console.log("--- 1/3 Verifying Homepage, /learn Hub, Step Rail & Troubleshooting Deep-Links ---");
  await verifyHomepageLearnAndDeepLinks();

  console.log("--- 2/3 Verifying Desktop Darkroom Beginner/Advanced, Undo/Redo, Side-by-Side & Autosave ---");
  await verifyDesktopStudioRedesign();

  console.log("--- 3/3 Verifying Mobile Touch-First Beginner & Advanced Drawer Flow ---");
  await verifyMobileStudioRedesign();

  console.log(`ALL REDESIGN UX E2E CHECKS PASSED! Screenshots in ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
