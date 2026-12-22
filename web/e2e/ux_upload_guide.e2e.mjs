import path from "node:path";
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
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

function buildSyntheticBayerFits(w = 128, h = 96, rgbTop = [0.65, 0.04, 0.03], rgbBot = [0.03, 0.08, 0.65]) {
  const BLOCK = 2880;
  const CARD = 80;
  const cards = [
    "SIMPLE  =                    T / Standard FITS",
    "BITPIX  =                   16 / Unsigned 16-bit",
    "NAXIS   =                    2 / 2D Bayer Mosaic",
    `NAXIS1  = ${String(w).padStart(20, " ")}`,
    `NAXIS2  = ${String(h).padStart(20, " ")}`,
    "BSCALE  =                  1.0",
    "BZERO   =              32768.0",
    "BAYERPAT= 'RGGB    '",
    "ROWORDER= 'TOP-DOWN'",
    "END",
  ];
  const headerBytes = Math.ceil((cards.length * CARD) / BLOCK) * BLOCK;
  const pixelBytes = Math.ceil((w * h * 2) / BLOCK) * BLOCK;
  const buf = new Uint8Array(headerBytes + pixelBytes);
  buf.fill(32, 0, headerBytes);
  cards.forEach((c, idx) => {
    for (let i = 0; i < c.length && i < CARD; i++) {
      buf[idx * CARD + i] = c.charCodeAt(i);
    }
  });
  const view = new DataView(buf.buffer);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      let [r, g, b] = [0.008, 0.008, 0.008];
      if (x >= 16 && x < w - 16 && y >= 8 && y < Math.floor(h * 0.45)) {
        [r, g, b] = rgbTop;
      } else if (x >= 16 && x < w - 16 && y >= Math.floor(h * 0.55) && y < h - 8) {
        [r, g, b] = rgbBot;
      }
      const cfa =
        (x & 1) === 0 && (y & 1) === 0 ? r : (x & 1) === 1 && (y & 1) === 1 ? b : g;
      const u16 = Math.round(cfa * 65535);
      view.setInt16(headerBytes + (y * w + x) * 2, u16 - 32768, false);
    }
  }
  return buf;
}

async function verifyLandingAndGuidesDesktop() {
  const session = await launchAstroPage(E2E_URL, {
    viewport: { width: 1440, height: 900 },
    waitForWasm: false,
  });
  const { browser, page } = session;

  try {
    const wasmRequests = [];
    page.on("request", (req) => {
      if (req.url().endsWith(".wasm")) wasmRequests.push(req.url());
    });
    await page.reload({ waitUntil: "networkidle" });
    assert(wasmRequests.length === 0, `expected 0 .wasm requests on /, got ${wasmRequests.length}`);

    // Hero wipe defaults to 00 Raw Linear vs 15 Final Master, and toggles cleanly to 03 Auto-STF.
    const rawBeforeSrc = await page.getAttribute("#wipe_before_img", "src");
    const rawPillText = await page.textContent("#wipe_before_pill");
    assert(rawBeforeSrc && rawBeforeSrc.includes("_raw.jpg"), `expected _raw.jpg default, got ${rawBeforeSrc}`);
    assert(rawPillText && rawPillText.includes("00"), `expected '00' pill, got ${rawPillText}`);

    saveShot(OUT_DIR, "ux_01_home_desktop.png", await page.screenshot());

    await page.click('[data-before-mode="stf"]');
    await page.waitForTimeout(150);
    const stfBeforeSrc = await page.getAttribute("#wipe_before_img", "src");
    assert(stfBeforeSrc && stfBeforeSrc.includes("_stf.jpg"), `expected _stf.jpg after toggle, got ${stfBeforeSrc}`);
    await page.click('[data-before-mode="raw"]');

    // Step 00-17 interactive progression explorer.
    await page.locator("#pipeline").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    for (let stepNum = 0; stepNum <= 17; stepNum++) {
      const pad = String(stepNum).padStart(2, "0");
      const expectedSrc = `/assets/samples/steps/s${pad}.jpg`;
      await page.click(`.step-num-btn[data-step="${stepNum}"]`);
      await page.waitForFunction(
        (targetSrc) => {
          const el = document.getElementById("step_preview_img");
          return Boolean(
            el &&
              el.getAttribute("src") === targetSrc &&
              el.complete &&
              el.naturalWidth > 0,
          );
        },
        expectedSrc,
        { timeout: 10000 },
      );
      const src = await page.getAttribute("#step_preview_img", "src");
      assert(src === expectedSrc, `expected exact ${expectedSrc}, got ${src}`);
      const pi = await page.textContent("#map_pi");
      assert(pi && pi.trim().length > 2, `missing PixInsight equivalent at step ${pad}`);
      const why = await page.textContent("#step_why");
      assert(why && why.trim().length > 10, `missing plain-English #step_why at step ${pad}`);
      const learnHref = await page.getAttribute("#step_learn_link", "href");
      const learnTarget = await page.getAttribute("#step_learn_link", "target");
      assert(
        learnHref && learnHref.startsWith("https://") && learnTarget === "_blank",
        `expected external https _blank #step_learn_link at step ${pad}, got ${learnHref} (${learnTarget})`,
      );
    }
    await page.click(`.step-num-btn[data-step="8"]`);
    await page.waitForTimeout(200);
    saveShot(OUT_DIR, "ux_02_home_steps_0_15.png", await page.screenshot());

    // Community Troubleshooter filters + Toolkit resources live on /learn.
    await page.goto(new URL("/learn", E2E_URL).toString(), { waitUntil: "networkidle" });
    assert(wasmRequests.length === 0, `expected 0 .wasm requests on /learn, got ${wasmRequests.length}`);
    await page.locator("#troubleshoot").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    const popularIssues = await page.locator(".issue-card:not(.is-hidden)").count();
    assert(popularIssues === 4, `expected 4 default popular issues, got ${popularIssues}`);
    await page.click('.issue-filter[data-issue-cat="all"]');
    const totalIssues = await page.locator(".issue-card:not(.is-hidden)").count();
    assert(totalIssues === 11, `expected 11 total issues, got ${totalIssues}`);

    saveShot(OUT_DIR, "ux_03a_home_troubleshoot.png", await page.screenshot());
    await page.click('.issue-filter[data-issue-cat="gradient"]');
    const gradIssues = await page.locator(".issue-card:not(.is-hidden)").count();
    assert(gradIssues === 2, `expected 2 gradient issues, got ${gradIssues}`);
    await page.click('.issue-filter[data-issue-cat="popular"]');

    await page.locator("#resources").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    const toolLinks = await page.evaluate(() =>
      Array.from(document.querySelectorAll("#resources .tool-item")).map((a) => ({
        href: a.getAttribute("href") || "",
        target: a.getAttribute("target") || "",
      })),
    );
    assert(toolLinks.length >= 13, `expected >= 13 toolkit links, got ${toolLinks.length}`);
    for (const link of toolLinks) {
      assert(link.href.startsWith("https://"), `tool link must be https://, got ${link.href}`);
      assert(link.target === "_blank", `tool link must open in new tab: ${link.href}`);
    }
    assert(
      toolLinks.some((l) => l.href.includes("astrometry.net")) &&
        toolLinks.some((l) => l.href.includes("astap")),
      "expected plate solvers (Astrometry.net & ASTAP) in #resources",
    );
    saveShot(OUT_DIR, "ux_03_home_resources.png", await page.screenshot());

    assertNoRuntimeErrors(session, "ux desktop home");
  } finally {
    await browser.close();
  }
}

async function verifyLandingMobile() {
  const mSession = await launchAstroPage(E2E_URL, {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    waitForWasm: false,
  });
  const { browser, page } = mSession;

  try {
    await page.waitForTimeout(300);
    const dims = await page.evaluate(() => ({
      scrollW: document.documentElement.scrollWidth,
      innerW: window.innerWidth,
    }));
    assert(dims.scrollW <= dims.innerW + 2, `mobile landing overflow: ${JSON.stringify(dims)}`);
    saveShot(OUT_DIR, "ux_04_home_mobile.png", await page.screenshot());

    await page.locator("#pipeline").scrollIntoViewIfNeeded();
    await page.tap('.step-num-btn[data-step="12"]');
    await page.waitForTimeout(150);
    const title = await page.textContent("#step_title");
    assert(title && title.includes("12."), `mobile step 12 click failed: ${title}`);

    assertNoRuntimeErrors(mSession, "ux mobile home");
  } finally {
    await browser.close();
  }
}

async function verifyDesktopStudioUploads() {
  const session = await launchAstroPage(studioUrl(E2E_URL));
  const { browser, page } = session;

  try {
    await page.waitForFunction(() => document.body.dataset.astroReady === "1", undefined, {
      timeout: 30000,
    });
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === false &&
        window.__astroUi.uploadState === "idle" &&
        Array.isArray(window.__astroUi.rects?.empty_upload_btn),
      undefined,
      { timeout: 15000 },
    );

    const shotDefault = await page.screenshot();
    saveShot(OUT_DIR, "ux_05_studio_modern_desktop.png", shotDefault);

    const fitsBuf = buildSyntheticBayerFits(160, 120);
    const emptyBtnRect = await page.evaluate(() => window.__astroUi.rects.empty_upload_btn);
    const [fitsChooser] = await Promise.all([
      page.waitForEvent("filechooser", { timeout: 10000 }),
      page.mouse.click(
        emptyBtnRect[0] + emptyBtnRect[2] * 0.5,
        emptyBtnRect[1] + emptyBtnRect[3] * 0.5,
      ),
    ]);
    await fitsChooser.setFiles({
      name: "uploaded_from_button.fits",
      mimeType: "application/fits",
      buffer: Buffer.from(fitsBuf),
    });
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === true &&
        window.__astroUi.uploadState === "ready",
      undefined,
      { timeout: 30000 },
    );

    await page.waitForTimeout(500);
    const shotUploadedFits = await page.screenshot();
    saveShot(OUT_DIR, "ux_06_studio_uploaded_fits.png", shotUploadedFits);
    const fitsTop = cropStats(shotUploadedFits, 480, 150, 880, 310);
    const fitsBot = cropStats(shotUploadedFits, 480, 440, 880, 600);
    const diffVsEmpty = cropMeanAbsDiff(shotDefault, shotUploadedFits, 300, 120, 1080, 680);
    console.log("Desktop button-uploaded FITS:", { fitsTop, fitsBot, diffVsEmpty });
    assert(
      fitsTop.meanR > fitsTop.meanB + 15 && fitsBot.meanB > fitsBot.meanR + 15,
      `expected visible top-red/bottom-blue uploaded FITS instead of blank screen: ${JSON.stringify({ fitsTop, fitsBot })}`,
    );
    assert(diffVsEmpty > 10, `expected uploaded image to replace empty card on canvas, diff=${diffVsEmpty}`);

    // Upload a WebP image (exercises browser createImageBitmap fallback!) via top-bar button
    const webpBytes = await page.evaluate(async () => {
      const c = document.createElement("canvas");
      c.width = 180;
      c.height = 120;
      const ctx = c.getContext("2d");
      ctx.fillStyle = "#10b981";
      ctx.fillRect(0, 0, 90, 120);
      ctx.fillStyle = "#e11d48";
      ctx.fillRect(90, 0, 90, 120);
      const blob = await new Promise((resolve) => c.toBlob(resolve, "image/webp", 0.92));
      return Array.from(new Uint8Array(await blob.arrayBuffer()));
    });

    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.top_upload_btn),
      undefined,
      { timeout: 10000 },
    );
    const topBtnRect = await page.evaluate(() => window.__astroUi.rects.top_upload_btn);
    const [webpChooser] = await Promise.all([
      page.waitForEvent("filechooser", { timeout: 10000 }),
      page.mouse.click(
        topBtnRect[0] + topBtnRect[2] * 0.5,
        topBtnRect[1] + topBtnRect[3] * 0.5,
      ),
    ]);
    await webpChooser.setFiles({
      name: "phone_nightscape.webp",
      mimeType: "image/webp",
      buffer: Buffer.from(webpBytes),
    });

    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.loadedName === "phone_nightscape.webp" &&
        window.__astroUi.uploadState === "ready",
      undefined,
      { timeout: 30000 },
    );
    await page.waitForTimeout(500);
    const shotWebp = await page.screenshot();
    const leftWebp = cropStats(shotWebp, 350, 220, 560, 520);
    const rightWebp = cropStats(shotWebp, 800, 220, 1010, 520);
    console.log("Desktop WebP fallback upload:", { leftWebp, rightWebp });
    assert(
      leftWebp.meanG > leftWebp.meanR + 20 && rightWebp.meanR > rightWebp.meanG + 20,
      `expected green-left / red-right WebP image rendered via browser fallback: ${JSON.stringify({ leftWebp, rightWebp })}`,
    );

    // Upload unsupported .cr3 -> should render error banner near top of viewport without crashing
    await page.evaluate(() => {
      const file = new File([new Uint8Array([0, 0, 0, 24, 102, 116, 121, 112, 99, 114, 120, 32])], "canon.cr3");
      const dt = new DataTransfer();
      dt.items.add(file);
      const canvas = document.getElementById("astro_canvas");
      for (const ev of ["dragenter", "dragover", "drop"]) {
        canvas.dispatchEvent(new DragEvent(ev, { bubbles: true, cancelable: true, dataTransfer: dt }));
      }
    });
    await page.waitForFunction(
      () => window.__astroUi && typeof window.__astroUi.uploadError === "string" && window.__astroUi.uploadError.length > 0,
      undefined,
      { timeout: 10000 },
    );
    await page.waitForTimeout(300);
    const shotErrBanner = await page.screenshot();
    saveShot(OUT_DIR, "ux_07_studio_error_banner.png", shotErrBanner);
    const errState = await page.evaluate(() => ({
      uploadState: window.__astroUi.uploadState,
      uploadError: window.__astroUi.uploadError,
    }));
    const bannerDiff = cropMeanAbsDiff(shotWebp, shotErrBanner, 250, 48, 860, 100);
    console.log("Unsupported .cr3 error banner diff:", bannerDiff.toFixed(2), errState);
    assert(errState.uploadState === "ready", `expected WebP to remain active, got ${errState.uploadState}`);
    assert(bannerDiff > 3.0, `expected visible error banner when unsupported file fails, diff=${bannerDiff}`);

    assertNoRuntimeErrors(session, "ux desktop studio uploads");
  } finally {
    await browser.close();
  }
}

async function verifyMobileStudioUploadAndHomeHandoff() {
  // 1. Mobile /studio top bar Upload button
  const mSession = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const { browser, page } = mSession;

  try {
    await page.waitForFunction(() => document.body.dataset.astroReady === "1", undefined, {
      timeout: 30000,
    });
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === false &&
        window.__astroUi.uploadState === "idle" &&
        Boolean(window.__astroUi.rects?.empty_upload_btn || window.__astroUi.rects?.mobile_upload_btn),
      undefined,
      { timeout: 15000 },
    );
    const beforeMobile = await page.screenshot();

    const fitsBuf = buildSyntheticBayerFits(120, 90, [0.05, 0.55, 0.05], [0.65, 0.05, 0.05]);
    const mobileBtnRect = await page.evaluate(
      () => window.__astroUi.rects.empty_upload_btn || window.__astroUi.rects.mobile_upload_btn,
    );
    const [mobileChooser] = await Promise.all([
      page.waitForEvent("filechooser", { timeout: 10000 }),
      page.touchscreen.tap(
        mobileBtnRect[0] + mobileBtnRect[2] * 0.5,
        mobileBtnRect[1] + mobileBtnRect[3] * 0.5,
      ),
    ]);
    await mobileChooser.setFiles({
      name: "mobile_sub.fits",
      mimeType: "application/fits",
      buffer: Buffer.from(fitsBuf),
    });
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === true &&
        window.__astroUi.uploadState === "ready",
      undefined,
      { timeout: 30000 },
    );

    await page.waitForTimeout(450);
    const afterMobile = await page.screenshot();
    saveShot(OUT_DIR, "ux_08_studio_mobile_upload.png", afterMobile);
    const mobDiff = cropMeanAbsDiff(beforeMobile, afterMobile, 20, 120, 370, 720);
    console.log("Mobile button upload canvas diff:", mobDiff.toFixed(2));
    assert(mobDiff > 8.0, `expected mobile uploaded image on canvas, diff=${mobDiff}`);
    assertNoRuntimeErrors(mSession, "ux mobile studio upload");
  } finally {
    await browser.close();
  }

  // 2. Homepage "/" Open Your Image -> IndexedDB handoff -> /studio?upload=1
  const hSession = await launchAstroPage(E2E_URL, {
    viewport: { width: 1440, height: 900 },
    waitForWasm: false,
  });
  const { browser: b2, page: p2 } = hSession;

  try {
    const sampleImg = path.resolve("assets/samples/m42_final.jpg");
    await Promise.all([
      p2.waitForURL("**/studio?upload=1*", { timeout: 20000 }),
      p2.setInputFiles("#home_upload_input", sampleImg),
    ]);
    await p2.waitForFunction(
      () =>
        document.getElementById("loading_overlay")?.style?.display === "none" &&
        window.__astroUi?.hasImage === true &&
        window.__astroUi?.uploadState === "ready" &&
        document.body.dataset.astroReady === "1",
      undefined,
      { timeout: 60000 },
    );
    await p2.waitForTimeout(800);
    const shotHandoff = await p2.screenshot();
    const center = cropStats(shotHandoff, 580, 300, 780, 480);
    console.log("Homepage -> Studio handoff canvas center (M42):", center);
    assert(center.meanL > 60, `expected uploaded M42 handoff bright center on canvas, got ${JSON.stringify(center)}`);
    assertNoRuntimeErrors(hSession, "ux home handoff");
  } finally {
    await b2.close();
  }
}

async function main() {
  console.log("--- 1/4 Verifying Modern Landing 00-15 Explorer, Troubleshooter & Toolkit (Desktop) ---");
  await verifyLandingAndGuidesDesktop();

  console.log("--- 2/4 Verifying Modern Landing Responsiveness & Step Explorer (Mobile 390x844) ---");
  await verifyLandingMobile();

  console.log("--- 3/4 Verifying Desktop Studio Button Uploads, WebP Fallback & Error Banner ---");
  await verifyDesktopStudioUploads();

  console.log("--- 4/4 Verifying Mobile Upload Button & Homepage->Studio Handoff ---");
  await verifyMobileStudioUploadAndHomeHandoff();

  console.log(`ALL UX, UPLOAD, GUIDE & NON-AI DIAGNOSTIC E2E CHECKS PASSED! Screenshots in ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
