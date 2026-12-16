import {
  DEFAULT_E2E_URL,
  DEFAULT_OUT_DIR,
  FILMSTRIP_14,
  assert,
  cropMeanAbsDiff,
  cropStats,
  findBrowserExecutable,
  launchAstroPage,
  saveShot,
  studioUrl,
} from "./helpers.mjs";
import { chromium } from "playwright-core";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

async function verifyLandingDesktop() {
  const { browser, page, pageErrors } = await launchAstroPage(E2E_URL, {
    viewport: { width: 1440, height: 900 },
    waitForWasm: false,
  });

  try {
    const wasmRequests = [];
    page.on("request", (req) => {
      if (req.url().endsWith(".wasm")) {
        wasmRequests.push(req.url());
      }
    });
    await page.reload({ waitUntil: "networkidle" });
    assert(
      wasmRequests.length === 0,
      `expected 0 .wasm requests on landing page /, found: ${wasmRequests.join(", ")}`,
    );

    const imgCheck = await page.evaluate(() => {
      const imgs = Array.from(document.querySelectorAll("img"));
      return imgs.map((img) => ({
        src: img.getAttribute("src"),
        ok: img.complete && img.naturalWidth > 0,
      }));
    });
    assert(imgCheck.length >= 3, `expected showcase images on /, got ${imgCheck.length}`);
    for (const im of imgCheck) {
      assert(im.ok, `landing image failed to load: ${im.src}`);
    }

    // Test target switcher tabs on Before/After comparison widget.
    await page.click('[data-target="m42"]');
    await page.waitForTimeout(250);
    const m42Href = await page.getAttribute("#open_target_link", "href");
    assert(m42Href === "/studio?target=m42", `expected m42 href, got ${m42Href}`);

    await page.click('[data-target="m31"]');
    await page.waitForTimeout(250);
    const m31Href = await page.getAttribute("#open_target_link", "href");
    assert(m31Href === "/studio?target=m31", `expected m31 href, got ${m31Href}`);

    await page.click('[data-target="rho"]');
    await page.waitForTimeout(250);

    // Drag the wipe divider to test live interactive comparison on Home page.
    const box = await page.locator("#wipe_stage").boundingBox();
    assert(box && box.width > 200, "missing #wipe_stage bounding box");
    await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.5);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.34, box.y + box.height * 0.5, { steps: 10 });
    await page.mouse.up();
    await page.waitForTimeout(150);
    const wipeVal = Number(await page.getAttribute("#wipe_divider", "aria-valuenow"));
    assert(wipeVal >= 20 && wipeVal <= 45, `expected landing wipe ~34%, got ${wipeVal}`);

    await page.evaluate(() => window.scrollTo(0, 0));
    await page.waitForTimeout(150);
    const shotLandingDesktop = await page.screenshot();
    saveShot(OUT_DIR, "p4_01_landing_desktop.png", shotLandingDesktop);

    assert(pageErrors.length === 0, `landing desktop pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function verifyLandingMobileAndNavigation() {
  const { browser, page, pageErrors } = await launchAstroPage(E2E_URL, {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    waitForWasm: false,
  });

  try {
    const dims = await page.evaluate(() => ({
      scrollW: document.documentElement.scrollWidth,
      innerW: window.innerWidth,
    }));
    console.log("Mobile landing dimensions:", dims);
    assert(
      dims.scrollW <= dims.innerW + 2,
      `mobile landing horizontal overflow: scrollW=${dims.scrollW} > innerW=${dims.innerW}`,
    );

    const shotLandingMobile = await page.screenshot();
    saveShot(OUT_DIR, "p4_02_landing_mobile.png", shotLandingMobile);

    // Navigate from Landing Page CTA directly into interactive Studio (/studio).
    await Promise.all([
      page.waitForURL("**/studio*", { timeout: 20000 }),
      page.click(".hero-actions [data-launch-studio]"),
    ]);
    await page.waitForFunction(
      () => {
        const el = document.getElementById("loading_overlay");
        return el && el.style.display === "none";
      },
      undefined,
      { timeout: 60000 },
    );
    await page.waitForTimeout(600);
    assert(pageErrors.length === 0, `mobile nav pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function verifyDesktopPhase4Studio() {
  const { browser, page, pageErrors } = await launchAstroPage(studioUrl(E2E_URL, "?target=rho&preset=balanced"));

  try {
    const bridges = await page.evaluate(() => ({
      opfs: Boolean(window.__astroOpfs?.isAvailable()),
      ai: Boolean(window.__astroAi?.isAvailable()),
    }));
    console.log("Browser storage bridges:", bridges);
    assert(bridges.opfs && bridges.ai, "expected OPFS and AI model cache bridges available");

    await page.mouse.click(684, 395);
    await page.waitForTimeout(350);
    const shotStudio14 = await page.screenshot();
    saveShot(OUT_DIR, "p4_03_studio_desktop_14steps.png", shotStudio14);

    const rightStrip = cropStats(shotStudio14, 1020, 780, 1368, 864);
    console.log("14-card filmstrip right tail (Steps 12..15):", rightStrip);
    assert(
      rightStrip.meanL > 14 && rightStrip.stdL > 8,
      `expected Steps 12..15 cards visible on 14-step filmstrip, got meanL=${rightStrip.meanL.toFixed(1)}`,
    );

    // Step 7: Star Removal (Starless Branch)
    await page.mouse.click(...FILMSTRIP_14.step7);
    await page.waitForTimeout(550);
    const shotStep7 = await page.screenshot();
    saveShot(OUT_DIR, "p4_04_step7_starless.png", shotStep7);
    const s7 = cropStats(shotStep7, 280, 115, 1100, 675);
    const diff7vs3 = cropMeanAbsDiff(shotStudio14, shotStep7, 280, 115, 1100, 675);
    console.log("Step 7 Starless:", s7, "diff vs Step 3:", diff7vs3.toFixed(2));
    assert(s7.meanL > 28 && diff7vs3 > 1.5, "expected visible Step 7 starless separation");

    // Step 9: 4-Scale À Trous Wavelet Denoise (Starless)
    await page.mouse.click(...FILMSTRIP_14.step9);
    await page.waitForTimeout(550);
    const shotStep9 = await page.screenshot();
    saveShot(OUT_DIR, "p4_05_step9_denoise.png", shotStep9);
    const s9 = cropStats(shotStep9, 280, 115, 1100, 675);
    console.log("Step 9 Denoise:", s9);
    assert(s9.meanL > 28 && s9.stdL > 10, "expected denoised starless view");

    // Step 12: Star Recomposition (Arcsinh + Screen Blend Merge)
    await page.mouse.click(...FILMSTRIP_14.step12);
    await page.waitForTimeout(550);
    const shotStep12 = await page.screenshot();
    saveShot(OUT_DIR, "p4_06_step12_recompose.png", shotStep12);
    const s12 = cropStats(shotStep12, 280, 115, 1100, 675);
    const diff12vs7 = cropMeanAbsDiff(shotStep7, shotStep12, 280, 115, 1100, 675);
    console.log("Step 12 Recompose:", s12, "diff vs Step 7:", diff12vs7.toFixed(2));
    assert(s12.meanL > 36 && s12.stdL > 18 && diff12vs7 > 4.0, "expected stars recomposed cleanly");

    assert(pageErrors.length === 0, `desktop studio pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function verifyMobilePhoneStudio() {
  const { browser, page, pageErrors } = await launchAstroPage(
    studioUrl(E2E_URL, "?target=m42&preset=balanced"),
    {
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
    },
  );

  try {
    const shotView = await page.screenshot();
    saveShot(OUT_DIR, "p4_07_mobile_studio_view.png", shotView);

    const mobileCanvas = cropStats(shotView, 30, 110, 360, 740);
    const mobileNav = cropStats(shotView, 10, 795, 380, 840);
    console.log("Mobile 390x844 Canvas:", mobileCanvas, "Bottom Nav:", mobileNav);
    assert(mobileCanvas.meanL > 22 && mobileCanvas.stdL > 10, "expected mobile canvas M42 rendered");
    assert(mobileNav.stdL > 4, "expected bottom mobile nav rendered");

    // Tap 'Steps' bottom tab (index 1: x=117, y=817)
    await page.touchscreen.tap(117, 817);
    await page.waitForTimeout(400);
    const shotSteps = await page.screenshot();
    saveShot(OUT_DIR, "p4_08_mobile_steps_drawer.png", shotSteps);
    const stepsDrawerDiff = cropMeanAbsDiff(shotView, shotSteps, 20, 480, 370, 770);
    console.log("Mobile Steps drawer diff:", stepsDrawerDiff.toFixed(2));
    assert(stepsDrawerDiff > 5.0, "expected mobile Steps drawer to open");

    // Tap 'Adjust' bottom tab (index 2: x=191, y=817)
    await page.touchscreen.tap(191, 817);
    await page.waitForTimeout(400);
    const shotAdjust = await page.screenshot();
    saveShot(OUT_DIR, "p4_09_mobile_adjust_drawer.png", shotAdjust);
    const adjustDiff = cropMeanAbsDiff(shotSteps, shotAdjust, 20, 480, 370, 770);
    console.log("Mobile Adjust drawer diff:", adjustDiff.toFixed(2));
    assert(adjustDiff > 3.5, "expected mobile Adjust drawer controls rendered");

    // Tap 'Compare' (x=265, y=817), then 'Journey' (x=339, y=817)
    await page.touchscreen.tap(265, 817);
    await page.waitForTimeout(300);
    await page.touchscreen.tap(339, 817);
    await page.waitForTimeout(500);
    const shotJourney = await page.screenshot();
    saveShot(OUT_DIR, "p4_10_mobile_journey.png", shotJourney);
    const journeyDiff = cropMeanAbsDiff(shotView, shotJourney, 20, 110, 370, 740);
    console.log("Mobile Journey Grid diff:", journeyDiff.toFixed(2));
    assert(journeyDiff > 10.0, "expected mobile Journey 1-column cards rendered");

    assert(pageErrors.length === 0, `mobile studio pageErrors: ${pageErrors.join("; ")}`);
  } finally {
    await browser.close();
  }
}

async function main() {
  // 0. Check Worker health, Landing HTML, and /app -> /studio 302 redirect.
  const healthRes = await fetch(new URL("/api/health", E2E_URL).toString());
  assert(healthRes.status === 200, `/api/health status ${healthRes.status}`);
  const health = await healthRes.json();
  console.log("/api/health:", health);
  assert(health.phase === 4, `expected phase === 4, got ${health.phase}`);
  assert(
    healthRes.headers.get("cross-origin-opener-policy") === "same-origin" &&
      healthRes.headers.get("cross-origin-embedder-policy") === "require-corp",
    "missing COOP/COEP headers on /api/health",
  );

  const appRedirectRes = await fetch(new URL("/app", E2E_URL).toString(), {
    redirect: "manual",
  });
  console.log("/app redirect:", appRedirectRes.status, appRedirectRes.headers.get("location"));
  assert(
    appRedirectRes.status === 302 &&
      (appRedirectRes.headers.get("location") || "").includes("/studio"),
    `expected /app 302 -> /studio, got ${appRedirectRes.status}`,
  );

  console.log("--- 1/4 Verifying Desktop Landing Page (/) ---");
  await verifyLandingDesktop();

  console.log("--- 2/4 Verifying Mobile Landing Page & Navigation (/ -> /studio) ---");
  await verifyLandingMobileAndNavigation();

  console.log("--- 3/4 Verifying Desktop Studio Phase 4 (Steps 7, 9, 12, 14-card filmstrip) ---");
  await verifyDesktopPhase4Studio();

  console.log("--- 4/4 Verifying Mobile Phone Studio UI (390x844) ---");
  await verifyMobilePhoneStudio();

  console.log(`ALL PHASE 4 LIVE E2E CHECKS PASSED! Screenshots saved to ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
