import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  assert,
  cropMeanAbsDiff,
  launchAstroPage,
  saveShot,
  studioUrl,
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
  const { browser, page, pageErrors } = await launchAstroPage(E2E_URL, {
    viewport: { width: 1440, height: 900 },
    waitForWasm: false,
  });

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

    // Test Troubleshooting deep-link directly into Studio Step 15.
    await page.goto(E2E_URL, { waitUntil: "networkidle" });
    await page.click('.issue-card a[href*="step=15"]');
    await page.waitForURL("**/studio?target=rho&preset=balanced&step=15*", { timeout: 20000 });
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1" && window.__astroUi?.activeStep === 15,
      undefined,
      { timeout: 60000 },
    );

    assert(pageErrors.length === 0, `home/learn desktop pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }

  // 2. Mobile Homepage + /learn overflow check (390x844)
  const { browser: mb, page: mp, pageErrors: mErr } = await launchAstroPage(E2E_URL, {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    waitForWasm: false,
  });

  try {
    await mp.waitForTimeout(250);
    const homeOverflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(homeOverflow <= 2, `mobile home overflow: ${homeOverflow}px`);
    saveShot(OUT_DIR, "redesign_02_home_mobile.png", await mp.screenshot());

    await mp.goto(new URL("/learn", E2E_URL).toString(), { waitUntil: "networkidle" });
    const learnOverflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(learnOverflow <= 2, `mobile /learn overflow: ${learnOverflow}px`);
    assert(mErr.length === 0, `mobile home/learn pageErrors: ${mErr.join("; ")}`);
  } finally {
    await mb.close();
  }
}

async function verifyDesktopStudioRedesign() {
  const { browser, page, pageErrors } = await launchAstroPage(
    studioUrl(E2E_URL, "?mode=beginner&target=rho"),
    { viewport: { width: 1440, height: 900 } },
  );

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
    await page.waitForFunction(
      () => (window.__astroUi?.enabledCount ?? 0) >= 8,
      undefined,
      { timeout: 10000 },
    );
    await page.waitForTimeout(400);
    const begCount = await page.evaluate(() => window.__astroUi.enabledCount);
    saveShot(OUT_DIR, "redesign_04_studio_beginner.png", await page.screenshot());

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
    await page.waitForTimeout(350);
    saveShot(OUT_DIR, "redesign_05_studio_advanced.png", await page.screenshot());

    // Test Undo / Redo using Ctrl+Z / Ctrl+Shift+Z on Step 16 toggle.
    const before16 = await page.evaluate(() => Boolean(window.__astroUi?.enabled?.["16"]));
    await clickRect(page, "sidebar_chk_16");
    await page.waitForFunction(
      (prev) =>
        Boolean(window.__astroUi?.enabled?.["16"]) === !prev && window.__astroUi?.canUndo === true,
      before16,
      { timeout: 6000 },
    );

    await page.keyboard.press("Control+z");
    await page.waitForFunction(
      (prev) =>
        Boolean(window.__astroUi?.enabled?.["16"]) === prev && window.__astroUi?.canRedo === true,
      before16,
      { timeout: 6000 },
    );

    await page.keyboard.press("Control+Shift+z");
    await page.waitForFunction(
      (prev) => Boolean(window.__astroUi?.enabled?.["16"]) === !prev,
      before16,
      { timeout: 6000 },
    );

    // Test Side-by-Side synchronized comparison via floating canvas HUD button.
    const [vx, vy, vw, vh] = (await page.evaluate(() => window.__astroUi.rects.viewport)).map(Math.round);
    const shotSingle = await page.screenshot();
    await clickRect(page, "hud_sbs_btn");
    await page.waitForFunction(() => window.__astroUi?.sideBySide === true, undefined, { timeout: 6000 });
    await page.waitForTimeout(400);
    const shotSbs = await page.screenshot();
    saveShot(OUT_DIR, "redesign_06_studio_side_by_side.png", shotSbs);
    const sbsDiff = cropMeanAbsDiff(shotSingle, shotSbs, vx + 20, vy + 20, vx + vw - 20, vy + vh - 60);
    console.log("Side-by-Side split diff vs single view:", sbsDiff.toFixed(2));
    assert(sbsDiff > 5.0, `Expected visible Side-by-Side dual view, diff=${sbsDiff}`);

    // Toggle Side-by-Side back off cleanly and check recipe autosave persisted to localStorage.
    await page.keyboard.press("KeyS");
    await page.waitForFunction(
      () => window.__astroUi?.sideBySide === false && window.__astroUi?.saved === true,
      undefined,
      { timeout: 6000 },
    );
    const savedKeys = await page.evaluate(() =>
      Object.keys(localStorage).filter((k) => k.startsWith("astro_studio_recipe_v1:")),
    );
    assert(savedKeys.length >= 1, `Expected autosaved recipe in localStorage, got ${JSON.stringify(savedKeys)}`);

    assert(pageErrors.length === 0, `desktop studio redesign pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function verifyMobileStudioRedesign() {
  const { browser, page, pageErrors } = await launchAstroPage(
    studioUrl(E2E_URL, "?mode=beginner&target=m42"),
    { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true },
  );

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
    await page.waitForFunction(() => (window.__astroUi?.enabledCount ?? 0) >= 6, undefined, { timeout: 10000 });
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
    assert(pageErrors.length === 0, `mobile studio redesign pageErrors: ${pageErrors.join("; ")}`);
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
