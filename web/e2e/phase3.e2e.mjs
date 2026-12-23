import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  assert,
  assertNoRuntimeErrors,
  cropMeanAbsDiff,
  cropStats,
  launchAstroPage,
  saveShot,
  selectDesktopStep,
  studioUrl,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

async function main() {
  const healthUrl = new URL("/api/health", E2E_URL).toString();
  const healthRes = await fetch(healthUrl);
  assert(healthRes.status === 200, `expected /api/health 200, got ${healthRes.status}`);
  const healthJson = await healthRes.json();
  console.log("/api/health:", healthJson);
  assert(healthJson.phase >= 3, `expected phase >= 3, got ${healthJson.phase}`);

  const session = await launchAstroPage(studioUrl(E2E_URL, "?target=veil&preset=balanced"));
  const { browser, page } = session;

  try {
    await page.mouse.click(684, 395);
    await page.waitForTimeout(250);

    // 1. Studio with 11-card bottom filmstrip + darkroom tokens
    const shotStudio = await page.screenshot();
    saveShot(OUT_DIR, "p3_01_studio_11step_filmstrip.png", shotStudio);
    const filmRight = cropStats(shotStudio, 960, 780, 1360, 865);
    console.log("Right-side filmstrip thumbnails (Steps 11-15):", filmRight);
    assert(
      filmRight.meanL > 15 && filmRight.stdL > 10,
      `expected 11-step filmstrip cards 11-15 visible, got meanL=${filmRight.meanL.toFixed(1)} stdL=${filmRight.stdL.toFixed(1)}`,
    );

    // 2. Step 6 Star Correction
    await selectDesktopStep(page, 6);
    await page.waitForTimeout(150);
    const shotStep5 = await page.screenshot();
    saveShot(OUT_DIR, "p3_02_step5_star_psf.png", shotStep5);
    const s5 = cropStats(shotStep5, 280, 115, 1100, 675);
    console.log("Step 6 Star PSF:", s5);
    assert(s5.meanL > 38 && s5.stdL > 15, `expected bright Step 6 frame, meanL=${s5.meanL.toFixed(1)}`);

    // 3. Step 8 Deconvolution
    await selectDesktopStep(page, 8);
    await page.waitForTimeout(200);
    const shotStep8 = await page.screenshot();
    saveShot(OUT_DIR, "p3_03_step8_deconv.png", shotStep8);
    const s8 = cropStats(shotStep8, 280, 115, 1100, 675);
    console.log("Step 8 RL Deconvolution:", s8);
    assert(s8.meanL > 38 && s8.stdL > 16, `expected sharpened Step 8 frame, meanL=${s8.meanL.toFixed(1)}`);

    // 4. Step 13 Local Contrast (CLAHE)
    await selectDesktopStep(page, 13);
    await page.waitForTimeout(200);
    const shotStep11 = await page.screenshot();
    saveShot(OUT_DIR, "p3_04_step11_clahe.png", shotStep11);
    const s11 = cropStats(shotStep11, 280, 115, 1100, 675);
    console.log("Step 13 CLAHE Local Contrast:", s11);
    assert(s11.meanL > 40 && s11.stdL > 20, `expected lifted CLAHE frame, stdL=${s11.stdL.toFixed(1)}`);

    // 5. Step 15 SCNR & Step 16 Vibrance live GPU stages
    await selectDesktopStep(page, 15);
    await page.waitForTimeout(150);
    const shotStep14 = await page.screenshot();
    const s14 = cropStats(shotStep14, 280, 115, 1100, 675);
    console.log("Step 15 GPU SCNR:", s14);
    assert(s14.meanL > 38, `expected bright GPU SCNR stage, meanL=${s14.meanL.toFixed(1)}`);

    await selectDesktopStep(page, 16);
    await page.waitForTimeout(150);
    const shotStep13 = await page.screenshot();
    const s13 = cropStats(shotStep13, 280, 115, 1100, 675);
    console.log("Step 16 GPU Vibrance:", s13);
    assert(s13.meanL > 38, `expected bright GPU Vibrance stage, meanL=${s13.meanL.toFixed(1)}`);

    // 6. Step 17 Final Adjustment + interactive curve drag + Split Wipe
    await selectDesktopStep(page, 17);
    await page.waitForTimeout(200);
    const shotStep15 = await page.screenshot();
    saveShot(OUT_DIR, "p3_05_step15_final_curves.png", shotStep15);
    const s15 = cropStats(shotStep15, 280, 115, 1100, 675);
    console.log("Step 17 Final Adjustment:", s15);
    assert(s15.meanL > 38 && s15.stdL > 20, `expected contrasted Final stage, stdL=${s15.stdL.toFixed(1)}`);

    // Drag midpoint of curve editor upward in Right Inspector to boost midtones live on GPU.
    const curveRect = await page.evaluate(() => window.__astroUi?.rects?.final_curve_canvas);
    assert(Array.isArray(curveRect), "Missing final_curve_canvas UI rect");
    const curveCx = curveRect[0] + curveRect[2] * 0.5;
    await page.mouse.move(curveCx, curveRect[1] + curveRect[3] * 0.5);
    await page.mouse.down();
    await page.mouse.move(curveCx, curveRect[1] + curveRect[3] * 0.2, { steps: 10 });
    await page.mouse.up();
    await page.waitForTimeout(300);
    const shotCurved = await page.screenshot();
    const curveDiff = cropMeanAbsDiff(shotStep15, shotCurved, 280, 115, 1100, 675);
    const sCurved = cropStats(shotCurved, 280, 115, 1100, 675);
    console.log("Curve drag viewport diff:", curveDiff.toFixed(2), "luma:", s15.meanL.toFixed(1), "->", sCurved.meanL.toFixed(1));
    assert(curveDiff > 2.0, `expected interactive curve drag to alter GPU viewport, diff=${curveDiff.toFixed(2)}`);
    assert(sCurved.meanL > s15.meanL + 3.0, `expected upward curve midpoint drag to brighten image: ${s15.meanL.toFixed(1)} -> ${sCurved.meanL.toFixed(1)}`);

    // Split-Screen Wipe on Step 15 (Before Step 1 + STF vs After Step 15 Final)
    await page.keyboard.press("KeyW");
    await page.waitForTimeout(300);
    const shotWipe = await page.screenshot();
    saveShot(OUT_DIR, "p3_06_step15_wipe.png", shotWipe);
    const leftDiff = cropMeanAbsDiff(shotCurved, shotWipe, 280, 130, 640, 650);
    const rightDiff = cropMeanAbsDiff(shotCurved, shotWipe, 730, 130, 1080, 650);
    console.log("Step 15 Split Wipe diff — left (Before):", leftDiff.toFixed(2), "right (After):", rightDiff.toFixed(2));
    assert(leftDiff > rightDiff + 2.0, "expected Wipe left side Before vs right side After Step 15");
    await page.keyboard.press("KeyW");
    await page.waitForTimeout(150);

    // 7. Skinnable UI Theme switch ('T' -> Night Vision Red)
    const darkInspector = cropStats(shotCurved, 1340, 50, 1430, 95);
    await page.keyboard.press("KeyT");
    await page.waitForTimeout(300);
    const shotRedTheme = await page.screenshot();
    saveShot(OUT_DIR, "p3_07_theme_night_vision.png", shotRedTheme);
    const redInspector = cropStats(shotRedTheme, 1340, 50, 1430, 95);
    console.log("Theme switch Night Vision Red:", redInspector, "vs Dark:", darkInspector);
    assert(
      redInspector.meanR > redInspector.meanG + 6 && redInspector.meanR > redInspector.meanB + 6,
      `expected Night Vision Red skin to tint UI panels red, got R=${redInspector.meanR.toFixed(1)} G=${redInspector.meanG.toFixed(1)}`,
    );
    await page.keyboard.press("KeyT");
    await page.keyboard.press("KeyT");
    await page.waitForTimeout(200);

    // 8. 11-Step Journey Grid ('G')
    await page.keyboard.press("KeyG");
    await page.waitForTimeout(450);
    const shotGrid = await page.screenshot();
    saveShot(OUT_DIR, "p3_08_journey_grid_11steps.png", shotGrid);
    const gridCol2 = cropStats(shotGrid, 500, 120, 930, 440);
    const gridCol3 = cropStats(shotGrid, 960, 120, 1390, 440);
    console.log("11-Step Journey Grid Col 2:", gridCol2, "Col 3:", gridCol3);
    assert(gridCol2.meanL > 18 && gridCol2.stdL > 10, "expected Col 2 card visible in 11-step grid");
    assert(gridCol3.meanL > 18 && gridCol3.stdL > 10, "expected Col 3 card visible in 11-step grid");

    assertNoRuntimeErrors(session, "phase3 desktop");
    console.log(`ALL PHASE 3 LIVE E2E CHECKS PASSED! Screenshots saved to ${OUT_DIR}`);
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
