import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  assert,
  assertNoRuntimeErrors,
  cropDiffMetrics,
  cropHighFreqRoughness,
  cropMeanAbsDiff,
  cropSaturationMean,
  cropStats,
  launchAstroPage,
  saveShot,
  studioUrl,
  waitForPipelineIdle,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

const ACTIVE_STEPS = [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];
const TOGGLEABLE_STEPS = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];

async function getUiState(page) {
  return page.evaluate(() => window.__astroUi || null);
}

async function waitForUiReady(page, expectCompact) {
  await page.waitForFunction(
    (compact) =>
      document.body.dataset.astroReady === "1" &&
      window.__astroUi &&
      window.__astroUi.ready === true &&
      window.__astroUi.isCompact === compact &&
      Array.isArray(window.__astroUi.rects?.viewport),
    expectCompact,
    { timeout: 45000 },
  );
  await page.waitForTimeout(350);
}

async function waitForPaintSettle(page, ms = 450) {
  await page.waitForTimeout(ms);
  await waitForPipelineIdle(page, 30000);
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
}

async function clickRect(page, rect, { touch = false, vw, vh, label }) {
  assert(
    Array.isArray(rect) && rect.length === 4,
    `missing UI rect for ${label}`,
  );
  const [x, y, w, h] = rect;
  assert(
    w > 6 && h > 6,
    `UI rect too small for ${label}: [${rect.join(", ")}]`,
  );
  const cx = x + w * 0.5;
  const cy = y + h * 0.5;
  assert(
    cx >= 0 && cx < vw && cy >= 0 && cy < vh,
    `UI rect offscreen for ${label}: center=(${cx.toFixed(1)}, ${cy.toFixed(1)}) viewport=${vw}x${vh}`,
  );
  if (touch) {
    await page.touchscreen.tap(cx, cy);
  } else {
    await page.mouse.click(cx, cy);
  }
  return [cx, cy];
}

function viewportCrop(rect, maxYCap = Infinity) {
  const [x, y, w, h] = rect;
  return [
    Math.max(0, Math.floor(x + 2)),
    Math.max(0, Math.floor(y + 2)),
    Math.floor(x + w - 2),
    Math.min(Math.floor(y + h - 2), maxYCap),
  ];
}

function assertVisibleStepDelta(step, diff, isMobile, shotOn, shotOff, crop) {
  const minChanged = isMobile ? 20 : 40;
  const minAreaChanged = isMobile ? 100 : 250;
  if (step === 3) {
    const stOn = cropStats(shotOn, ...crop);
    const stOff = cropStats(shotOff, ...crop);
    assert(
      diff.maxPixelDiff >= 15 && stOn.meanL > stOff.meanL + 15,
      `Step 3 STF ON must brighten image: off=${stOff.meanL.toFixed(1)} on=${stOn.meanL.toFixed(1)}`,
    );
  } else if (step === 9) {
    const roughOn = cropHighFreqRoughness(shotOn, ...crop);
    const roughOff = cropHighFreqRoughness(shotOff, ...crop);
    assert(
      diff.maxPixelDiff >= 10 && roughOn < roughOff,
      `Step 9 Star Removal must reduce high-frequency star roughness: off=${roughOff.toFixed(3)} on=${roughOn.toFixed(3)}`,
    );
  } else if (step === 10) {
    const fineDiff = cropDiffMetrics(shotOn, shotOff, ...crop, 1);
    const roughOn = cropHighFreqRoughness(shotOn, ...crop);
    const roughOff = cropHighFreqRoughness(shotOff, ...crop);
    console.log(
      `  Step 10 scientific noise check: changedPct(>=1)=${fineDiff.changedPct.toFixed(1)}% roughness ${roughOff.toFixed(3)} -> ${roughOn.toFixed(3)}`,
    );
    assert(
      diff.meanAbsDiff >= 0.2 &&
        fineDiff.changedPct >= 25 &&
        roughOn < roughOff,
      `Step 10 Denoise failed visible smoothing check: diff=${JSON.stringify(diff)}, fine=${fineDiff.changedPct.toFixed(1)}%, roughOn=${roughOn.toFixed(4)} roughOff=${roughOff.toFixed(4)}`,
    );
  } else if (step === 11) {
    assert(
      diff.maxPixelDiff >= 25 && diff.meanAbsDiff >= 3.0 && diff.changedPct >= 40,
      `Step 11 GHS ON vs Auto-STF OFF expected strong global tonal change: ${JSON.stringify(diff)}`,
    );
  } else if (step === 12) {
    const fineDiff = cropDiffMetrics(shotOn, shotOff, ...crop, 1);
    console.log(
      `  Step 12 chroma NR check: changedPct(>=1)=${fineDiff.changedPct.toFixed(1)}% max=${diff.maxPixelDiff} mean=${diff.meanAbsDiff.toFixed(3)}`,
    );
    assert(
      diff.maxPixelDiff >= 2 && fineDiff.changedPct >= 15 && diff.meanAbsDiff >= 0.08,
      `Step 12 Chroma Cleanup failed visible delta check: diff=${JSON.stringify(diff)}, fine=${fineDiff.changedPct.toFixed(1)}%`,
    );
  } else if (step === 13) {
    const stOn = cropStats(shotOn, ...crop);
    const stOff = cropStats(shotOff, ...crop);
    assert(
      diff.maxPixelDiff >= 10 && stOn.stdL > stOff.stdL,
      `Step 13 Local Contrast must increase stdL contrast: off=${stOff.stdL.toFixed(2)} on=${stOn.stdL.toFixed(2)}`,
    );
  } else if (step === 14) {
    const roughOn = cropHighFreqRoughness(shotOn, ...crop);
    const roughOff = cropHighFreqRoughness(shotOff, ...crop);
    assert(
      diff.maxPixelDiff >= 10 && roughOn > roughOff,
      `Step 14 Star Recomposition must add star structure back: off=${roughOff.toFixed(3)} on=${roughOn.toFixed(3)}`,
    );
  } else if (step === 15) {
    const fineDiff = cropDiffMetrics(shotOn, shotOff, ...crop, 1);
    const stOn = cropStats(shotOn, ...crop);
    const stOff = cropStats(shotOff, ...crop);
    const greenOn = stOn.meanG - 0.5 * (stOn.meanR + stOn.meanB);
    const greenOff = stOff.meanG - 0.5 * (stOff.meanR + stOff.meanB);
    console.log(
      `  Step 15 SCNR cast check: changedPct(>=1)=${fineDiff.changedPct.toFixed(1)}% greenExcess ${greenOff.toFixed(3)} -> ${greenOn.toFixed(3)}`,
    );
    assert(
      diff.meanAbsDiff >= 0.08 &&
        fineDiff.changedPct >= 25 &&
        diff.maxPixelDiff >= 2 &&
        greenOn < greenOff,
      `Step 15 SCNR failed chromatic green reduction check: diff=${JSON.stringify(diff)}, greenOn=${greenOn.toFixed(3)} greenOff=${greenOff.toFixed(3)}`,
    );
  } else if (step === 16) {
    const satOn = cropSaturationMean(shotOn, ...crop);
    const satOff = cropSaturationMean(shotOff, ...crop);
    assert(
      diff.maxPixelDiff >= 8 && satOn > satOff,
      `Step 16 Vibrance ON must increase mean chroma saturation: off=${satOff.toFixed(4)} on=${satOn.toFixed(4)}`,
    );
  } else if (step === 7) {
    const fineDiff = cropDiffMetrics(shotOn, shotOff, ...crop, 1);
    const cropW = crop[2] - crop[0];
    const cropH = crop[3] - crop[1];
    // Sample inside the fitted top-left image sky corner (avoids dark letterbox margins).
    const skyBox = [
      Math.floor(crop[0] + cropW * 0.06),
      Math.floor(crop[1] + cropH * 0.22),
      Math.floor(crop[0] + cropW * 0.22),
      Math.floor(crop[1] + cropH * 0.36),
    ];
    const stOn = cropStats(shotOn, ...skyBox);
    const stOff = cropStats(shotOff, ...skyBox);
    const spreadOn =
      Math.max(stOn.meanR, stOn.meanG, stOn.meanB) -
      Math.min(stOn.meanR, stOn.meanG, stOn.meanB);
    const spreadOff =
      Math.max(stOff.meanR, stOff.meanG, stOff.meanB) -
      Math.min(stOff.meanR, stOff.meanG, stOff.meanB);
    console.log(
      `  Step 7 color balance check: changedPct(>=1)=${fineDiff.changedPct.toFixed(1)}% sky RGB spread ${spreadOff.toFixed(3)} -> ${spreadOn.toFixed(3)}`,
    );
    assert(
      diff.meanAbsDiff >= 1.2 &&
        diff.maxPixelDiff >= 5 &&
        fineDiff.changedPct >= 50 &&
        (spreadOn < spreadOff || spreadOn < 4.0),
      `Step 7 Colour Calibration failed visible color-balance check: diff=${JSON.stringify(diff)}, fine=${fineDiff.changedPct.toFixed(1)}%, skySpreadOn=${spreadOn.toFixed(3)} skySpreadOff=${spreadOff.toFixed(3)}`,
    );
  } else if (step === 6 || step === 9) {
    assert(
      diff.maxPixelDiff >= 8 && diff.changedPixels >= minChanged,
      `Step ${step} expected localized star/sharpening change: ${JSON.stringify(diff)}`,
    );
  } else {
    assert(
      diff.maxPixelDiff >= 10 &&
        (diff.meanAbsDiff >= 0.25 || diff.changedPixels >= minAreaChanged),
      `Step ${step} expected visible canvas change ON vs OFF: ${JSON.stringify(diff)}`,
    );
  }
}

async function applyStep4LeftTrim(page) {
  await page.waitForFunction(
    () => Array.isArray(window.__astroUi?.rects?.linear_crop_left),
    undefined,
    { timeout: 6000 },
  );
  const r = await page.evaluate(() => window.__astroUi.rects.linear_crop_left);
  const cy = r[1] + r[3] * 0.5;
  await page.mouse.move(r[0] + r[2] * 0.15, cy);
  await page.mouse.down();
  await page.mouse.move(r[0] + r[2] * 0.72, cy, { steps: 8 });
  await page.mouse.up();
  await page.waitForFunction(
    () => (window.__astroUi?.linearCropLeft ?? 0) > 0.05,
    undefined,
    { timeout: 6000 },
  );
  await waitForPaintSettle(page, 400);
}

async function verifyDesktopAllStepsIndividually() {
  const VW = 1440;
  const VH = 900;
  const session = await launchAstroPage(
    studioUrl(E2E_URL, "?target=veil&preset=balanced"),
    { viewport: { width: VW, height: VH } },
  );
  const { browser, page } = session;

  try {
    await waitForUiReady(page, false);
    const shotInitial = await page.screenshot();

    // 1. Step 1 (Single Exposure): unstretched linear frame must be dark vs Step 3 STF
    let ui = await getUiState(page);
    await clickRect(page, ui.rects.sidebar_step_1, {
      vw: VW,
      vh: VH,
      label: "desktop sidebar_step_1",
    });
    await page.waitForFunction(
      () => window.__astroUi?.activeStep === 1,
      undefined,
      { timeout: 5000 },
    );
    await waitForPaintSettle(page, 400);
    const shotStep1 = await page.screenshot();
    ui = await getUiState(page);
    const vp1 = cropStats(shotStep1, ...viewportCrop(ui.rects.viewport));
    const vpInit = cropStats(shotInitial, ...viewportCrop(ui.rects.viewport));
    console.log("Desktop Step 1 Raw Linear luma:", vp1.meanL.toFixed(2), "vs Step 3:", vpInit.meanL.toFixed(2));
    assert(
      vp1.meanL < 22 && vpInit.meanL - vp1.meanL > 25,
      `expected Step 1 dark linear frame vs Step 3: step1=${vp1.meanL.toFixed(1)} step3=${vpInit.meanL.toFixed(1)}`,
    );

    // 2. Step 2 (Stacking planned placeholder): selectable cleanly with 0 errors and inspector feedback
    await clickRect(page, ui.rects.sidebar_step_2, {
      vw: VW,
      vh: VH,
      label: "desktop sidebar_step_2",
    });
    await page.waitForFunction(
      () => window.__astroUi?.activeStep === 2,
      undefined,
      { timeout: 5000 },
    );
    await waitForPaintSettle(page, 300);
    const shotStep2 = await page.screenshot();
    const inspDiff2 = cropMeanAbsDiff(shotStep1, shotStep2, 1126, 44, 1436, 750);
    console.log("Desktop Step 2 Inspector diff vs Step 1:", inspDiff2.toFixed(2));
    assert(inspDiff2 > 1.5, `expected Step 2 inspector card visible, diff=${inspDiff2.toFixed(2)}`);

    // 3. Test every active toggleable step (3..17) in isolation AND toggle ON/OFF on Desktop
    const saveSteps = new Map([
      [5, "steps_desktop_s04_bg_solo.png"],
      [7, "steps_desktop_s06_colorcal_solo.png"],
      [8, "steps_desktop_s07_starless_solo.png"],
      [11, "steps_desktop_s10_ghs_solo.png"],
      [12, "steps_desktop_s12_chroma_solo.png"],
      [13, "steps_desktop_s11_clahe_solo.png"],
      [14, "steps_desktop_s12_recompose_solo.png"],
      [15, "steps_desktop_s14_scnr_solo.png"],
      [17, "steps_desktop_s15_final_solo.png"],
    ]);

    for (const step of TOGGLEABLE_STEPS) {
      ui = await getUiState(page);
      await clickRect(page, ui.rects[`sidebar_step_${step}`], {
        vw: VW,
        vh: VH,
        label: `desktop sidebar_step_${step}`,
      });
      await page.waitForFunction(
        (s) =>
          window.__astroUi?.activeStep === s &&
          Array.isArray(window.__astroUi?.rects?.step_enable_chk),
        step,
        { timeout: 10000 },
      );

      ui = await getUiState(page);
      const chkRect = ui.rects.step_enable_chk;
      const chkCx = chkRect[0] + chkRect[2] * 0.5;
      const chkCy = chkRect[1] + chkRect[3] * 0.5;
      assert(
        chkCx >= 1120 && chkCx < VW && chkCy >= 42 && chkCy < 765,
        `Desktop Step ${step} enable checkbox outside right inspector: [${chkRect.join(", ")}]`,
      );

      // Isolate ONLY this step via Sidebar 'Solo' button
      await clickRect(page, ui.rects.solo, {
        vw: VW,
        vh: VH,
        label: `desktop solo step ${step}`,
      });
      await page.waitForFunction(
        (s) => {
          const en = window.__astroUi?.enabled;
          if (!en || en[String(s)] !== true) return false;
          for (let k = 4; k <= 17; k++) {
            if (k !== s && en[String(k)] !== false) return false;
          }
          return true;
        },
        step,
        { timeout: 10000 },
      );
      if (step === 4) {
        await applyStep4LeftTrim(page);
      } else {
        await waitForPaintSettle(page, 450);
      }

      ui = await getUiState(page);
      const activeChkRect = ui.rects.step_enable_chk;
      const shotOn = await page.screenshot();
      if (saveSteps.has(step)) {
        saveShot(OUT_DIR, saveSteps.get(step), shotOn);
      }

      // Toggle OFF via Right Inspector checkbox
      await clickRect(page, activeChkRect, {
        vw: VW,
        vh: VH,
        label: `desktop inspector toggle OFF step ${step}`,
      });
      await page.waitForFunction(
        (s) => window.__astroUi?.enabled?.[String(s)] === false,
        step,
        { timeout: 10000 },
      );
      await waitForPaintSettle(page, 450);
      const shotOff = await page.screenshot();

      const crop = viewportCrop(ui.rects.viewport);
      const canvasDiff = cropDiffMetrics(shotOn, shotOff, ...crop);
      const chkBox = [
        activeChkRect[0] - 2,
        activeChkRect[1] - 2,
        activeChkRect[0] + Math.min(activeChkRect[2], 26),
        activeChkRect[1] + activeChkRect[3] + 2,
      ];
      const chkDiff = cropDiffMetrics(shotOn, shotOff, ...chkBox);
      console.log(
        `Desktop Step ${String(step).padStart(2, "0")} Solo ON->OFF | max=${canvasDiff.maxPixelDiff} px=${canvasDiff.changedPixels} mean=${canvasDiff.meanAbsDiff.toFixed(3)} chkMax=${chkDiff.maxPixelDiff} chkPx=${chkDiff.changedPixels}`,
      );
      assert(
        chkDiff.maxPixelDiff >= 25 && chkDiff.changedPixels >= 6,
        `Desktop Step ${step} inspector checkbox did not visually update: ${JSON.stringify(chkDiff)}`,
      );
      assertVisibleStepDelta(step, canvasDiff, false, shotOn, shotOff, crop);

      // Re-enable via Left Sidebar checkbox and confirm canvas restores cleanly
      ui = await getUiState(page);
      await clickRect(page, ui.rects[`sidebar_chk_${step}`], {
        vw: VW,
        vh: VH,
        label: `desktop sidebar toggle ON step ${step}`,
      });
      await page.waitForFunction(
        (s) => window.__astroUi?.enabled?.[String(s)] === true,
        step,
        { timeout: 10000 },
      );
      await waitForPaintSettle(page, 450);
      const shotBackOn = await page.screenshot();
      const revertDiff = cropDiffMetrics(shotOn, shotBackOn, ...crop);
      assert(
        revertDiff.meanAbsDiff < 1.0,
        `Desktop Step ${step} re-enable did not match original solo render: mean=${revertDiff.meanAbsDiff.toFixed(3)}`,
      );

      if (step === 11) {
        const ghsGpuStf = await page.evaluate(() => window.__astroUi?.gpuStfActive);
        assert(ghsGpuStf === false, `expected Step 11 NonLinear output to bypass GPU STF, got ${ghsGpuStf}`);
        await page.keyboard.press("KeyA");
        await page.waitForFunction(() => window.__astroUi?.stfEnabled === false, undefined, { timeout: 6000 });
        await waitForPaintSettle(page, 350);
        const shotGhsNoStf = await page.screenshot();
        const ghsNoStf = cropStats(shotGhsNoStf, ...crop);

        ui = await getUiState(page);
        await clickRect(page, ui.rects.step_enable_chk, {
          vw: VW,
          vh: VH,
          label: "desktop step 11 OFF without STF",
        });
        await page.waitForFunction(() => window.__astroUi?.enabled?.["11"] === false, undefined, { timeout: 6000 });
        await waitForPaintSettle(page, 350);
        const shotRawNoStf = await page.screenshot();
        const rawNoStf = cropStats(shotRawNoStf, ...crop);
        console.log(`  Step 11 GHS directional lift (STF OFF): raw=${rawNoStf.meanL.toFixed(1)} -> ghs=${ghsNoStf.meanL.toFixed(1)}`);
        assert(
          rawNoStf.meanL < 22 && ghsNoStf.meanL > 28 && ghsNoStf.meanL > rawNoStf.meanL + 22,
          `Step 11 GHS must lift linear raw frame without STF: raw=${rawNoStf.meanL.toFixed(1)} ghs=${ghsNoStf.meanL.toFixed(1)}`,
        );

        await clickRect(page, ui.rects.step_enable_chk, {
          vw: VW,
          vh: VH,
          label: "desktop restore step 11 ON",
        });
        await page.waitForFunction(() => window.__astroUi?.enabled?.["11"] === true, undefined, { timeout: 6000 });
        await page.keyboard.press("KeyA");
        await page.waitForFunction(() => window.__astroUi?.stfEnabled === true, undefined, { timeout: 6000 });
        await waitForPaintSettle(page, 250);
      }
    }

    // 4. Verify 'All' and 'Off' bulk pipeline controls in Sidebar
    ui = await getUiState(page);
    await clickRect(page, ui.rects.all_off, {
      vw: VW,
      vh: VH,
      label: "desktop all_off",
    });
    await page.waitForFunction(
      () => {
        const en = window.__astroUi?.enabled;
        if (!en) return false;
        for (let k = 4; k <= 17; k++) {
          if (en[String(k)] !== false) return false;
        }
        return en["3"] === true;
      },
      undefined,
      { timeout: 15000 },
    );
    await waitForPipelineIdle(page, 15000);

    ui = await getUiState(page);
    await clickRect(page, ui.rects.all_on, {
      vw: VW,
      vh: VH,
      label: "desktop all_on",
    });
    await page.waitForFunction(
      () => {
        const en = window.__astroUi?.enabled;
        if (!en) return false;
        for (let k = 3; k <= 17; k++) {
          if (en[String(k)] !== true) return false;
        }
        return true;
      },
      undefined,
      { timeout: 45000 },
    );
    await waitForPipelineIdle(page, 45000);

    assertNoRuntimeErrors(session, "individual steps desktop");
  } finally {
    await browser.close();
  }
}

async function advanceMobileToStep(page, targetStep, vw, vh) {
  for (let i = 0; i < ACTIVE_STEPS.length + 1; i++) {
    await waitForPipelineIdle(page, 30000);
    const ui = await getUiState(page);
    if (ui?.activeStep === targetStep) {
      return ui;
    }
    await clickRect(page, ui.rects.mobile_next, {
      touch: true,
      vw,
      vh,
      label: `mobile_next seeking step ${targetStep}`,
    });
    await page.waitForFunction(
      (prevStep) => window.__astroUi?.activeStep !== prevStep,
      ui.activeStep,
      { timeout: 15000 },
    );
    await waitForPipelineIdle(page, 30000);
  }
  throw new Error(`Could not navigate mobile studio to step ${targetStep}`);
}

async function verifyMobileAllStepsIndividually() {
  const VW = 390;
  const VH = 844;
  const session = await launchAstroPage(
    studioUrl(E2E_URL, "?target=veil&preset=balanced"),
    {
      viewport: { width: VW, height: VH },
      isMobile: true,
      hasTouch: true,
    },
  );
  const { browser, page } = session;

  try {
    await waitForUiReady(page, true);
    const overflow = await page.evaluate(() => ({
      scrollW: document.documentElement.scrollWidth,
      innerW: window.innerWidth,
    }));
    assert(
      overflow.scrollW <= overflow.innerW + 2,
      `mobile horizontal overflow: ${JSON.stringify(overflow)}`,
    );

    // 1. Verify Mobile Steps drawer: select Step 2 (Stacking), then toggle Step 5 checkbox from Steps list
    let ui = await getUiState(page);
    await clickRect(page, ui.rects.mobile_tab_steps, {
      touch: true,
      vw: VW,
      vh: VH,
      label: "mobile_tab_steps",
    });
    await page.waitForFunction(
      () =>
        window.__astroUi?.mobileTab === "steps" &&
        Array.isArray(window.__astroUi?.rects?.mobile_step_5) &&
        Array.isArray(window.__astroUi?.rects?.mobile_chk_5),
      undefined,
      { timeout: 8000 },
    );
    await waitForPaintSettle(page, 350);

    ui = await getUiState(page);
    await clickRect(page, ui.rects.mobile_step_2, {
      touch: true,
      vw: VW,
      vh: VH,
      label: "mobile_step_2",
    });
    await page.waitForFunction(
      () => window.__astroUi?.activeStep === 2,
      undefined,
      { timeout: 8000 },
    );

    ui = await getUiState(page);
    await clickRect(page, ui.rects.mobile_step_5, {
      touch: true,
      vw: VW,
      vh: VH,
      label: "mobile_step_5",
    });
    await page.waitForFunction(
      () => window.__astroUi?.activeStep === 5,
      undefined,
      { timeout: 8000 },
    );
    await waitForPaintSettle(page, 400);

    ui = await getUiState(page);
    const shotMobStepsOn = await page.screenshot();
    await clickRect(page, ui.rects.mobile_chk_5, {
      touch: true,
      vw: VW,
      vh: VH,
      label: "mobile_chk_5 toggle OFF",
    });
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["5"] === false,
      undefined,
      { timeout: 8000 },
    );
    await waitForPaintSettle(page, 450);
    const shotMobStepsOff = await page.screenshot();
    const stepsListDiff = cropDiffMetrics(
      shotMobStepsOn,
      shotMobStepsOff,
      ...viewportCrop(ui.rects.viewport, 435),
    );
    console.log(
      `Mobile Steps Drawer chk_5 ON->OFF | max=${stepsListDiff.maxPixelDiff} px=${stepsListDiff.changedPixels} mean=${stepsListDiff.meanAbsDiff.toFixed(3)}`,
    );
    assertVisibleStepDelta(5, stepsListDiff, true, shotMobStepsOn, shotMobStepsOff, viewportCrop(ui.rects.viewport, 435));

    // Re-enable Step 5 checkbox
    ui = await getUiState(page);
    await clickRect(page, ui.rects.mobile_chk_5, {
      touch: true,
      vw: VW,
      vh: VH,
      label: "mobile_chk_5 toggle ON",
    });
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["5"] === true,
      undefined,
      { timeout: 8000 },
    );

    // 2. Open Mobile Adjust drawer and verify ALL 16 active steps (1, 3..17) individually
    ui = await getUiState(page);
    await clickRect(page, ui.rects.mobile_tab_adjust, {
      touch: true,
      vw: VW,
      vh: VH,
      label: "mobile_tab_adjust",
    });
    await page.waitForFunction(
      () =>
        window.__astroUi?.mobileTab === "adjust" &&
        Array.isArray(window.__astroUi?.rects?.mobile_solo),
      undefined,
      { timeout: 8000 },
    );
    await waitForPaintSettle(page, 350);

    const saveMobSteps = new Map([
      [5, "steps_mobile_s04_bg_solo.png"],
      [7, "steps_mobile_s06_colorcal_solo.png"],
      [8, "steps_mobile_s07_starless_solo.png"],
      [11, "steps_mobile_s10_ghs_solo.png"],
      [12, "steps_mobile_s12_chroma_solo.png"],
      [13, "steps_mobile_s11_clahe_solo.png"],
      [14, "steps_mobile_s12_recompose_solo.png"],
      [17, "steps_mobile_s15_final_solo.png"],
    ]);

    for (const step of TOGGLEABLE_STEPS) {
      ui = await advanceMobileToStep(page, step, VW, VH);
      await page.waitForFunction(
        (s) =>
          window.__astroUi?.activeStep === s &&
          Array.isArray(window.__astroUi?.rects?.step_enable_chk),
        step,
        { timeout: 8000 },
      );

      ui = await getUiState(page);
      const chk = ui.rects.step_enable_chk;
      const cx = chk[0] + chk[2] * 0.5;
      const cy = chk[1] + chk[3] * 0.5;
      assert(
        cx >= 0 && cx < VW && cy >= 440 && cy < 790,
        `Mobile Step ${step} enable checkbox outside Adjust drawer: [${chk.join(", ")}]`,
      );

      // Tap 'Solo' in Adjust drawer header
      await clickRect(page, ui.rects.mobile_solo, {
        touch: true,
        vw: VW,
        vh: VH,
        label: `mobile solo step ${step}`,
      });
      await page.waitForFunction(
        (s) => {
          const en = window.__astroUi?.enabled;
          if (!en || en[String(s)] !== true) return false;
          for (let k = 4; k <= 17; k++) {
            if (k !== s && en[String(k)] !== false) return false;
          }
          return true;
        },
        step,
        { timeout: 8000 },
      );
      if (step === 4) {
        await applyStep4LeftTrim(page);
      } else {
        await waitForPaintSettle(page, 450);
      }

      ui = await getUiState(page);
      const activeChk = ui.rects.step_enable_chk;
      const shotOn = await page.screenshot();
      if (saveMobSteps.has(step)) {
        saveShot(OUT_DIR, saveMobSteps.get(step), shotOn);
      }

      // Tap checkbox in Adjust drawer to toggle OFF
      await clickRect(page, activeChk, {
        touch: true,
        vw: VW,
        vh: VH,
        label: `mobile adjust toggle OFF step ${step}`,
      });
      await page.waitForFunction(
        (s) => window.__astroUi?.enabled?.[String(s)] === false,
        step,
        { timeout: 8000 },
      );
      await waitForPaintSettle(page, 450);
      const shotOff = await page.screenshot();

      const crop = viewportCrop(ui.rects.viewport, 435);
      const canvasDiff = cropDiffMetrics(shotOn, shotOff, ...crop);
      const chkBox = [
        activeChk[0] - 2,
        activeChk[1] - 2,
        activeChk[0] + Math.min(activeChk[2], 26),
        activeChk[1] + activeChk[3] + 2,
      ];
      const chkDiff = cropDiffMetrics(shotOn, shotOff, ...chkBox);
      console.log(
        `Mobile  Step ${String(step).padStart(2, "0")} Solo ON->OFF | max=${canvasDiff.maxPixelDiff} px=${canvasDiff.changedPixels} mean=${canvasDiff.meanAbsDiff.toFixed(3)} chkMax=${chkDiff.maxPixelDiff} chkPx=${chkDiff.changedPixels}`,
      );
      assert(
        chkDiff.maxPixelDiff >= 25 && chkDiff.changedPixels >= 6,
        `Mobile Step ${step} drawer checkbox did not visually update: ${JSON.stringify(chkDiff)}`,
      );
      assertVisibleStepDelta(step, canvasDiff, true, shotOn, shotOff, crop);

      // Tap checkbox back ON and verify canvas restores cleanly
      ui = await getUiState(page);
      await clickRect(page, ui.rects.step_enable_chk, {
        touch: true,
        vw: VW,
        vh: VH,
        label: `mobile adjust toggle ON step ${step}`,
      });
      await page.waitForFunction(
        (s) => window.__astroUi?.enabled?.[String(s)] === true,
        step,
        { timeout: 8000 },
      );
      await waitForPaintSettle(page, 450);
      const shotBackOn = await page.screenshot();
      const revertDiff = cropDiffMetrics(shotOn, shotBackOn, ...crop);
      assert(
        revertDiff.meanAbsDiff < 1.2,
        `Mobile Step ${step} re-enable did not restore solo render: mean=${revertDiff.meanAbsDiff.toFixed(3)}`,
      );

      if (step === 3) {
        // Check Step 1 (Raw Linear) via mobile_prev from Step 3 while drawer is open
        ui = await advanceMobileToStep(page, 1, VW, VH);
        await waitForPaintSettle(page, 400);
        const shotMob1 = await page.screenshot();
        const mob1Stats = cropStats(shotMob1, ...viewportCrop(ui.rects.viewport, 435));
        console.log("Mobile Step 1 Raw Linear luma:", mob1Stats.meanL.toFixed(2));
        assert(
          mob1Stats.meanL < 22,
          `expected mobile Step 1 dark linear frame, got meanL=${mob1Stats.meanL.toFixed(1)}`,
        );
      }
    }

    assertNoRuntimeErrors(session, "individual steps mobile");
  } finally {
    await browser.close();
  }
}

async function main() {
  console.log("--- 1/2 Verifying Every Step Individually Applicable on Desktop (1440x900) ---");
  await verifyDesktopAllStepsIndividually();

  console.log("--- 2/2 Verifying Every Step Individually Applicable on Mobile Phone (390x844) ---");
  await verifyMobileAllStepsIndividually();

  console.log(`ALL DESKTOP + MOBILE INDIVIDUAL-STEP E2E CHECKS PASSED! Screenshots saved to ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
