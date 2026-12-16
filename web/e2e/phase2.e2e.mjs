import { PNG } from "pngjs";
import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  FILMSTRIP_14,
  assert,
  cropMeanAbsDiff,
  cropStats,
  launchAstroPage,
  saveShot,
  studioUrl,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

const FILMSTRIP_CARDS = {
  step1: FILMSTRIP_14.step1,
  step3: FILMSTRIP_14.step3,
  step4: FILMSTRIP_14.step4,
  step6: FILMSTRIP_14.step6,
  step10: FILMSTRIP_14.step10,
};

function countOverlaySampleGreens(pngBuf) {
  const png = PNG.sync.read(pngBuf);
  let count = 0;
  for (let y = 115; y < 675; y++) {
    for (let x = 280; x < 1100; x++) {
      const idx = (y * png.width + x) * 4;
      const r = png.data[idx];
      const g = png.data[idx + 1];
      const b = png.data[idx + 2];
      if (g > 175 && g > r + 55 && g > b + 35) {
        count++;
      }
    }
  }
  return count;
}

async function main() {
  // 0. Check Worker /api/health & COOP/COEP headers directly over HTTP
  const healthUrl = new URL("/api/health", E2E_URL).toString();
  const healthRes = await fetch(healthUrl);
  assert(healthRes.status === 200, `expected /api/health 200, got ${healthRes.status}`);
  const healthJson = await healthRes.json();
  console.log("/api/health:", healthJson);
  assert(healthJson.phase >= 2, `expected phase >= 2, got ${healthJson.phase}`);
  assert(
    healthRes.headers.get("cross-origin-opener-policy") === "same-origin",
    "missing COOP header on /api/health",
  );
  assert(
    healthRes.headers.get("cross-origin-embedder-policy") === "require-corp",
    "missing COEP header on /api/health",
  );

  const { browser, page, pageErrors } = await launchAstroPage(studioUrl(E2E_URL, "?target=rho&preset=balanced"));

  try {
    // 1. Verify OPFS checkpoint cache persisted raw Step 1 FITS automatically
    await page.waitForFunction(
      async () =>
        Boolean(window.__astroOpfs?.isAvailable()) &&
        (await window.__astroOpfs.getUsageBytes()) > 100_000,
      { timeout: 10000 },
    );
    const opfsBytes = await page.evaluate(() => window.__astroOpfs.getUsageBytes());
    console.log("OPFS checkpoint usage (bytes):", opfsBytes);
    assert(opfsBytes > 100_000, `expected OPFS checkpoint bytes > 100KB, got ${opfsBytes}`);

    // 2. Darkroom Theme + Initial Step 3 Studio + Bottom Progression Filmstrip
    await page.mouse.click(684, 395);
    await page.waitForTimeout(300);
    const shotStudioStep3 = await page.screenshot();
    saveShot(OUT_DIR, "p2_01_studio_stf_filmstrip.png", shotStudioStep3);

    const leftSidebar = cropStats(shotStudioStep3, 10, 100, 120, 680);
    const rightInspector = cropStats(shotStudioStep3, 1300, 100, 1430, 680);
    const filmstripArea = cropStats(shotStudioStep3, 10, 775, 810, 866);
    console.log("Darkroom Sidebar meanL:", leftSidebar.meanL, "Inspector meanL:", rightInspector.meanL);
    console.log("Filmstrip thumbnails:", filmstripArea);
    assert(
      leftSidebar.meanL < 38 && rightInspector.meanL < 38,
      `expected darkroom UI panels (<38 luma), got left=${leftSidebar.meanL.toFixed(1)} right=${rightInspector.meanL.toFixed(1)}`,
    );
    assert(
      filmstripArea.stdL > 8,
      `expected rendered filmstrip thumbnails, got stdL=${filmstripArea.stdL.toFixed(1)}`,
    );

    const step3View = cropStats(shotStudioStep3, 280, 115, 1100, 675);
    const step3GreenSamples = countOverlaySampleGreens(shotStudioStep3);
    console.log("Step 3 view:", step3View, "green marker px:", step3GreenSamples);

    // 3. Click Filmstrip Step 1 -> Raw Linear near-black exposure
    await page.mouse.click(...FILMSTRIP_CARDS.step1);
    await page.waitForTimeout(350);
    const shotStep1 = await page.screenshot();
    saveShot(OUT_DIR, "p2_02_step1_raw_linear.png", shotStep1);
    const step1View = cropStats(shotStep1, 280, 115, 1100, 675);
    console.log("Step 1 Raw Linear view:", step1View);
    assert(
      step1View.meanL < 22,
      `expected near-black Step 1 linear frame, got meanL=${step1View.meanL.toFixed(1)}`,
    );

    // 4. Click Filmstrip Step 4 -> Background Extraction (sample overlay + pedestal contrast lift)
    await page.mouse.click(...FILMSTRIP_CARDS.step4);
    await page.waitForTimeout(450);
    const shotStep4 = await page.screenshot();
    saveShot(OUT_DIR, "p2_03_step4_bg_extraction.png", shotStep4);
    const step4View = cropStats(shotStep4, 280, 115, 1100, 675);
    const step4VsStep3 = cropMeanAbsDiff(shotStudioStep3, shotStep4, 280, 115, 1100, 675);
    const step4GreenSamples = countOverlaySampleGreens(shotStep4);
    console.log(
      "Step 4 BG Extraction view:",
      step4View,
      "diff vs Step 3:",
      step4VsStep3.toFixed(2),
      "green marker px:",
      step4GreenSamples,
    );
    assert(step4View.meanL > 38, `expected auto-stretched Step 4 preview, got meanL=${step4View.meanL.toFixed(1)}`);
    assert(
      step4View.stdL > step3View.stdL + 1.0,
      `expected Step 4 background removal to increase nebula-vs-sky contrast (${step4View.stdL.toFixed(1)} vs ${step3View.stdL.toFixed(1)})`,
    );
    assert(step4VsStep3 > 2.0, `expected visible Step 4 change vs Step 3, diff=${step4VsStep3.toFixed(2)}`);
    assert(
      step4GreenSamples > step3GreenSamples + 150,
      `expected Step 4 active sample circles overlay (${step4GreenSamples} vs ${step3GreenSamples})`,
    );

    // 5. Click Filmstrip Step 6 -> Colour Calibration (neutral sky RGB balance)
    await page.mouse.click(...FILMSTRIP_CARDS.step6);
    await page.waitForTimeout(450);
    const shotStep6 = await page.screenshot();
    saveShot(OUT_DIR, "p2_04_step6_color_cal.png", shotStep6);
    const step6Sky = cropStats(shotStep6, 275, 130, 390, 230);
    const skySpread = Math.max(
      Math.abs(step6Sky.meanR - step6Sky.meanG),
      Math.abs(step6Sky.meanG - step6Sky.meanB),
      Math.abs(step6Sky.meanR - step6Sky.meanB),
    );
    console.log("Step 6 Color Calibrated corner sky:", step6Sky, "RGB spread:", skySpread.toFixed(2));
    assert(
      skySpread < 18,
      `expected neutralized sky RGB balance in Step 6, spread=${skySpread.toFixed(1)}`,
    );

    // 6. Click Filmstrip Step 10 -> Generalized Hyperbolic Stretch (permanent non-linear)
    await page.mouse.click(...FILMSTRIP_CARDS.step10);
    await page.waitForTimeout(500);
    const shotStep10 = await page.screenshot();
    saveShot(OUT_DIR, "p2_05_step10_ghs_stretch.png", shotStep10);
    const step10View = cropStats(shotStep10, 280, 115, 1100, 675);
    console.log("Step 10 GHS Non-Linear view:", step10View);
    assert(
      step10View.meanL > 40 && step10View.stdL > 12,
      `expected rich GHS non-linear stretch, got meanL=${step10View.meanL.toFixed(1)} stdL=${step10View.stdL.toFixed(1)}`,
    );

    // 7. Split-Screen Wipe ('W') + interactive drag divider
    await page.keyboard.press("KeyW");
    await page.waitForTimeout(300);
    const shotWipe = await page.screenshot();
    saveShot(OUT_DIR, "p2_06_split_wipe.png", shotWipe);
    const leftDiff = cropMeanAbsDiff(shotStep10, shotWipe, 280, 130, 640, 650);
    const rightDiff = cropMeanAbsDiff(shotStep10, shotWipe, 730, 130, 1080, 650);
    console.log("Split Wipe diff vs Step10 — left (Before):", leftDiff.toFixed(2), "right (After):", rightDiff.toFixed(2));
    assert(
      leftDiff > rightDiff + 2.0,
      `expected Split Wipe left side to differ from After while right side matches (${leftDiff.toFixed(2)} vs ${rightDiff.toFixed(2)})`,
    );

    // Drag the wipe divider from center (x=684) rightwards to x=840
    await page.mouse.move(684, 395);
    await page.mouse.down();
    await page.mouse.move(840, 395, { steps: 16 });
    await page.mouse.up();
    await page.waitForTimeout(250);
    const shotWipeMoved = await page.screenshot();
    const stripDiff = cropMeanAbsDiff(shotWipe, shotWipeMoved, 700, 130, 820, 650);
    console.log("Moved Wipe divider band (700..820) diff:", stripDiff.toFixed(2));
    assert(stripDiff > 3.0, `expected dragging wipe handle to shift Before/After region, diff=${stripDiff.toFixed(2)}`);

    // Toggle Wipe OFF, then verify Blink Compare ('\') toggles to Before image
    await page.keyboard.press("KeyW");
    await page.waitForTimeout(200);
    await page.keyboard.press("Backslash");
    await page.waitForTimeout(250);
    const shotBlink = await page.screenshot();
    const blinkDiff = cropMeanAbsDiff(shotStep10, shotBlink, 280, 130, 1080, 650);
    console.log("Blink Compare diff vs After:", blinkDiff.toFixed(2));
    assert(blinkDiff > 3.0, `expected Blink ('\\\\') to show Before image, diff=${blinkDiff.toFixed(2)}`);
    await page.keyboard.press("Backslash");
    await page.waitForTimeout(150);

    // Toggle Clipping Warning ('C') briefly to confirm no shader/page errors
    await page.keyboard.press("KeyC");
    await page.waitForTimeout(200);
    await page.keyboard.press("KeyC");
    await page.waitForTimeout(150);

    // 8. Journey Grid ('G') comparison view
    await page.keyboard.press("KeyG");
    await page.waitForTimeout(450);
    const shotGrid = await page.screenshot();
    saveShot(OUT_DIR, "p2_07_journey_grid.png", shotGrid);
    const gridDiff = cropMeanAbsDiff(shotStep10, shotGrid, 40, 80, 1400, 860);
    const gridStats = cropStats(shotGrid, 40, 80, 1400, 860);
    const col2Card = cropStats(shotGrid, 500, 120, 930, 440);
    const col3Card = cropStats(shotGrid, 960, 120, 1390, 440);
    console.log("Journey Grid diff vs Studio:", gridDiff.toFixed(2), "stats:", gridStats);
    console.log("Journey Grid Col 2 (Step 3):", col2Card, "Col 3 (Step 4):", col3Card);
    assert(gridDiff > 20, `expected Journey Grid to replace Studio canvas, diff=${gridDiff.toFixed(2)}`);
    assert(gridStats.stdL > 15, `expected rich card grid layout contrast, stdL=${gridStats.stdL.toFixed(1)}`);
    assert(
      col2Card.meanL > 18 && col2Card.stdL > 10,
      `expected Journey Grid Column 2 card rendered, meanL=${col2Card.meanL.toFixed(1)} stdL=${col2Card.stdL.toFixed(1)}`,
    );
    assert(
      col3Card.meanL > 18 && col3Card.stdL > 10,
      `expected Journey Grid Column 3 card rendered, meanL=${col3Card.meanL.toFixed(1)} stdL=${col3Card.stdL.toFixed(1)}`,
    );

    assert(
      pageErrors.length === 0,
      `unexpected page errors: ${pageErrors.join("; ")}`,
    );
    console.log(`ALL PHASE 2 LIVE E2E CHECKS PASSED! Screenshots saved to ${OUT_DIR}`);
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
