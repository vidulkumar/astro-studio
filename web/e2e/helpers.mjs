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

export function saveShot(outDir, name, buf) {
  fs.mkdirSync(outDir, { recursive: true });
  const filePath = path.join(outDir, name);
  fs.writeFileSync(filePath, buf);
  return filePath;
}

export async function launchAstroPage(url = DEFAULT_E2E_URL) {
  const executablePath = findBrowserExecutable();
  console.log(`Launching headless browser: ${executablePath}`);
  console.log(`Target URL: ${url}`);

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
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
  });
  const page = await context.newPage();
  page.on("pageerror", (err) => pageErrors.push(err.message));

  await page.goto(url, { waitUntil: "domcontentloaded", timeout: 45000 });
  const isolated = await page.evaluate(() => window.crossOriginIsolated);
  assert(isolated === true, `expected crossOriginIsolated=true, got ${isolated}`);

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
  return { browser, page, pageErrors };
}
