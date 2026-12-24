import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";
import { PNG } from "pngjs";

export const DEFAULT_E2E_URL = process.env.E2E_URL || "http://127.0.0.1:8787";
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

  const minX = Math.max(0, Math.floor(x0));
  const minY = Math.max(0, Math.floor(y0));
  const maxX = Math.min(png.width, Math.ceil(x1));
  const maxY = Math.min(png.height, Math.ceil(y1));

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
  assert(
    count > 0,
    `cropStats empty box [${x0}, ${y0}..${x1}, ${y1}] on ${png.width}x${png.height}`,
  );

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
  const minX = Math.max(0, Math.floor(x0));
  const minY = Math.max(0, Math.floor(y0));
  const maxX = Math.min(a.width, Math.ceil(x1));
  const maxY = Math.min(a.height, Math.ceil(y1));
  let diff = 0;
  let count = 0;
  for (let y = minY; y < maxY; y++) {
    for (let x = minX; x < maxX; x++) {
      const idx = (y * a.width + x) * 4;
      diff +=
        Math.abs(a.data[idx] - b.data[idx]) +
        Math.abs(a.data[idx + 1] - b.data[idx + 1]) +
        Math.abs(a.data[idx + 2] - b.data[idx + 2]);
      count += 3;
    }
  }
  assert(
    count > 0,
    `cropMeanAbsDiff empty box [${x0}, ${y0}..${x1}, ${y1}] on ${a.width}x${a.height}`,
  );
  return diff / count;
}

export function cropSaturationMean(pngBuf, x0, y0, x1, y1) {
  const png = PNG.sync.read(pngBuf);
  const minX = Math.max(0, Math.floor(x0));
  const minY = Math.max(0, Math.floor(y0));
  const maxX = Math.min(png.width, Math.ceil(x1));
  const maxY = Math.min(png.height, Math.ceil(y1));
  let sumChroma = 0;
  let count = 0;
  for (let y = minY; y < maxY; y++) {
    for (let x = minX; x < maxX; x++) {
      const idx = (y * png.width + x) * 4;
      const r = png.data[idx];
      const g = png.data[idx + 1];
      const b = png.data[idx + 2];
      sumChroma += (Math.max(r, g, b) - Math.min(r, g, b)) / 255;
      count++;
    }
  }
  assert(
    count > 0,
    `cropSaturationMean empty box [${x0}, ${y0}..${x1}, ${y1}] on ${png.width}x${png.height}`,
  );
  return sumChroma / count;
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

export async function waitForFrames(page, n = 2) {
  const start = await page.evaluate(() => window.__astroUi?.renderFrame ?? null);
  if (typeof start === "number") {
    await page.evaluate(
      (ticks) =>
        new Promise((resolve) => {
          let rem = ticks;
          const step = () => (--rem <= 0 ? resolve() : requestAnimationFrame(step));
          requestAnimationFrame(step);
        }),
      n,
    );
    const deadline = Date.now() + 10000;
    let nudge = 0;
    while (Date.now() < deadline) {
      const cur = await page.evaluate(() => window.__astroUi?.renderFrame ?? 0);
      if (cur >= start + n) return;
      nudge ^= 1;
      await page.mouse.move(1 + nudge, 1);
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)));
    }
    throw new Error(`waitForFrames(${n}) timed out waiting for renderFrame >= ${start + n}`);
  } else {
    await page.evaluate(
      (ticks) =>
        new Promise((resolve) => {
          let rem = ticks;
          const step = () => (--rem <= 0 ? resolve() : requestAnimationFrame(step));
          requestAnimationFrame(step);
        }),
      n,
    );
  }
}

export async function waitForPipelineIdle(page, timeout = 30000) {
  const hasProbe = await page.evaluate(() => Boolean(window.__astroUi));
  if (!hasProbe) return;
  const waitIdle = () =>
    page.waitForFunction(
      () =>
        window.__astroUi?.pipelineBusy === false &&
        window.__astroUi?.pendingCommit === false,
      undefined,
      { timeout },
    );
  await waitIdle();
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  await waitIdle();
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
  await waitForPipelineIdle(page, 25000);
}

export function attachRuntimeTrackers(page) {
  const pageErrors = [];
  const consoleErrors = [];
  const networkErrors = [];
  page.on("pageerror", (err) => pageErrors.push(err.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") consoleErrors.push(msg.text());
  });
  page.on("response", (res) => {
    if (res.status() >= 400 && !res.url().includes("favicon.ico")) {
      networkErrors.push(`${res.status()} ${res.url()}`);
    }
  });
  page.on("requestfailed", (req) => {
    const reason = req.failure()?.errorText || "unknown";
    if (!reason.includes("ERR_ABORTED")) {
      networkErrors.push(`FAILED ${req.url()} (${reason})`);
    }
  });
  return { pageErrors, consoleErrors, networkErrors };
}

export function assertNoRuntimeErrors(tracker, context = "") {
  const prefix = context ? `${context}: ` : "";
  const pageErrors = tracker?.pageErrors || [];
  const consoleErrors = tracker?.consoleErrors || [];
  const networkErrors = tracker?.networkErrors || [];
  assert(
    pageErrors.length === 0,
    `${prefix}unexpected pageErrors: ${pageErrors.join("; ")}`,
  );
  assert(
    consoleErrors.length === 0,
    `${prefix}unexpected console.error logs: ${consoleErrors.join("; ")}`,
  );
  assert(
    networkErrors.length === 0,
    `${prefix}unexpected HTTP>=400/failed requests: ${networkErrors.join("; ")}`,
  );
}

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

  const context = await browser.newContext({
    viewport,
    deviceScaleFactor: 1,
    isMobile,
    hasTouch,
  });
  const page = await context.newPage();
  const trackers = attachRuntimeTrackers(page);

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
    await page.waitForFunction(
      () => document.body.dataset.astroReady === "1",
      undefined,
      { timeout: 60000 },
    );
    // Let eframe + wgpu present the initial sample frame.
    await page.waitForTimeout(300);
  } else {
    await page.waitForTimeout(500);
  }

  return { browser, page, ...trackers };
}
