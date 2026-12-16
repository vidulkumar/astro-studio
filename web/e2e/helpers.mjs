import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";
import { PNG } from "pngjs";

export const DEFAULT_E2E_URL = process.env.E2E_URL || "https://astro.orosant.com";
export const DEFAULT_OUT_DIR =
  process.env.E2E_OUT_DIR || path.resolve(process.cwd(), "e2e/output");

export function findBrowserExecutable() {
  const candidates = [
    process.env.CHROME_PATH,
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].filter(Boolean);

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  throw new Error(
    "No Chromium/Chrome/Edge binary found; set CHROME_PATH env variable.",
  );
}

export function assert(cond, msg) {
  if (!cond) {
    throw new Error(`E2E assertion failed: ${msg}`);
  }
}

export function cropStats(pngBuf, x0, y0, x1, y1) {
  const png = PNG.sync.read(pngBuf);
  let sumR = 0;
  let sumG = 0;
  let sumB = 0;
  let sumL = 0;
  let sumL2 = 0;
  let count = 0;

  const minX = Math.max(0, x0);
  const minY = Math.max(0, y0);
  const maxX = Math.min(png.width, x1);
  const maxY = Math.min(png.height, y1);

  for (let y = minY; y < maxY; y++) {
    for (let x = minX; x < maxX; x++) {
      const idx = (y * png.width + x) * 4;
      const r = png.data[idx];
      const g = png.data[idx + 1];
      const b = png.data[idx + 2];
      const l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      sumR += r;
      sumG += g;
      sumB += b;
      sumL += l;
      sumL2 += l * l;
      count++;
    }
  }

  const meanR = sumR / count;
  const meanG = sumG / count;
  const meanB = sumB / count;
  const meanL = sumL / count;
  const varianceL = Math.max(0, sumL2 / count - meanL * meanL);
  return {
    meanR,
    meanG,
    meanB,
    meanL,
    stdL: Math.sqrt(varianceL),
  };
}

export function cropMeanAbsDiff(pngBufA, pngBufB, x0, y0, x1, y1) {
  const a = PNG.sync.read(pngBufA);
  const b = PNG.sync.read(pngBufB);
  assert(
    a.width === b.width && a.height === b.height,
    "screenshot dimensions must match",
  );
  let diff = 0;
  let count = 0;
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const idx = (y * a.width + x) * 4;
      diff +=
        Math.abs(a.data[idx] - b.data[idx]) +
        Math.abs(a.data[idx + 1] - b.data[idx + 1]) +
        Math.abs(a.data[idx + 2] - b.data[idx + 2]);
      count += 3;
    }
  }
  return diff / count;
}

export function cropDiffMetrics(pngBufA, pngBufB, x0, y0, x1, y1, pixelThreshold = 6) {
  const a = PNG.sync.read(pngBufA);
  const b = PNG.sync.read(pngBufB);
  assert(
    a.width === b.width && a.height === b.height,
    "screenshot dimensions must match",
  );
  const minX = Math.max(0, Math.floor(x0));
  const minY = Math.max(0, Math.floor(y0));
  const maxX = Math.min(a.width, Math.ceil(x1));
  const maxY = Math.min(a.height, Math.ceil(y1));
  let sumAbs = 0;
  let maxPixelDiff = 0;
  let changedPixels = 0;
  let totalPixels = 0;
  for (let y = minY; y < maxY; y++) {
    for (let x = minX; x < maxX; x++) {
      const idx = (y * a.width + x) * 4;
      const dr = Math.abs(a.data[idx] - b.data[idx]);
      const dg = Math.abs(a.data[idx + 1] - b.data[idx + 1]);
      const db = Math.abs(a.data[idx + 2] - b.data[idx + 2]);
      const pxMax = Math.max(dr, dg, db);
      sumAbs += dr + dg + db;
      if (pxMax > maxPixelDiff) maxPixelDiff = pxMax;
      if (pxMax >= pixelThreshold) changedPixels++;
      totalPixels++;
    }
  }
  const denom = Math.max(1, totalPixels);
  return {
    meanAbsDiff: sumAbs / (denom * 3),
    maxPixelDiff,
    changedPixels,
    changedPct: (changedPixels / denom) * 100,
    totalPixels,
  };
}

export function cropHighFreqRoughness(pngBuf, x0, y0, x1, y1) {
  const png = PNG.sync.read(pngBuf);
  const minX = Math.max(0, Math.floor(x0));
  const minY = Math.max(0, Math.floor(y0));
  const maxX = Math.min(png.width - 1, Math.ceil(x1));
  const maxY = Math.min(png.height - 1, Math.ceil(y1));
  const luma = (x, y) => {
    const idx = (y * png.width + x) * 4;
    return (
      0.2126 * png.data[idx] +
      0.7152 * png.data[idx + 1] +
      0.0722 * png.data[idx + 2]
    );
  };
  let sum = 0;
  let count = 0;
  for (let y = minY; y < maxY; y++) {
    for (let x = minX; x < maxX; x++) {
      const c = luma(x, y);
      sum += Math.abs(c - luma(x + 1, y)) + Math.abs(c - luma(x, y + 1));
      count++;
    }
  }
  return sum / Math.max(1, count);
}

export function saveShot(outDir, name, buf) {
  fs.mkdirSync(outDir, { recursive: true });
  const filePath = path.join(outDir, name);
  fs.writeFileSync(filePath, buf);
  return filePath;
}

export function studioUrl(baseUrl = DEFAULT_E2E_URL, query = "") {
  return new URL(`/studio${query}`, baseUrl).toString();
}

export async function selectDesktopStep(page, stepNum) {
  const rect = await page.evaluate((s) => {
    const rects = window.__astroUi?.rects;
    if (!rects) return null;
    const f = rects[`filmstrip_step_${s}`];
    if (
      Array.isArray(f) &&
      f.length === 4 &&
      f[0] + f[2] * 0.5 > 4 &&
      f[0] + f[2] * 0.5 < 1430
    ) {
      return f;
    }
    return rects[`sidebar_step_${s}`] || null;
  }, stepNum);
  assert(Array.isArray(rect), `Missing desktop rect for step ${stepNum}`);
  await page.mouse.click(rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
  await page.waitForFunction(
    (s) => window.__astroUi?.activeStep === s,
    stepNum,
    { timeout: 8000 },
  );
  await page.waitForTimeout(350);
}

// Bottom 14-card progression filmstrip centers in 1440x900 Studio layout (88x82 cards, 2px gap + '›').
export const FILMSTRIP_14 = {
  step1: [52, 822],
  step3: [150, 822],
  step4: [248, 822],
  step5: [346, 822],
  step6: [444, 822],
  step7: [542, 822],
  step8: [640, 822],
  step9: [738, 822],
  step10: [836, 822],
  step11: [934, 822],
  step12: [1032, 822],
  step13: [1130, 822],
  step14: [1228, 822],
  step15: [1326, 822],
};

export async function launchAstroPage(url = DEFAULT_E2E_URL, options = {}) {
  const {
    viewport = { width: 1440, height: 900 },
    isMobile = false,
    hasTouch = false,
    waitForWasm = true,
  } = options;
  const executablePath = findBrowserExecutable();
  console.log(`Launching headless browser: ${executablePath}`);
  console.log(`Target URL: ${url} (${viewport.width}x${viewport.height}, mobile=${isMobile})`);

  const browser = await chromium.launch({
    executablePath,
    headless: true,
    args: [
      "--use-gl=angle",
      "--use-angle=swiftshader",
      "--enable-unsafe-swiftshader",
      "--ignore-gpu-blocklist",
    ],
  });

  const pageErrors = [];
  const context = await browser.newContext({
    viewport,
    deviceScaleFactor: 1,
    isMobile,
    hasTouch,
  });
  const page = await context.newPage();
  page.on("pageerror", (err) => pageErrors.push(err.message));

  await page.goto(url, { waitUntil: "domcontentloaded", timeout: 45000 });
  const isolated = await page.evaluate(() => window.crossOriginIsolated);
  assert(isolated === true, `expected crossOriginIsolated=true, got ${isolated}`);

  if (waitForWasm) {
    await page.waitForFunction(
      () => {
        const el = document.getElementById("loading_overlay");
        return el && el.style.display === "none";
      },
      undefined,
      { timeout: 60000 },
    );
    // Let eframe + wgpu render the initial sample frames and thumbnails.
    await page.waitForTimeout(1000);
  } else {
    await page.waitForTimeout(500);
  }

  return { browser, page, pageErrors };
}
