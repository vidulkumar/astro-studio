import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";
import { PNG } from "pngjs";

const E2E_URL = process.env.E2E_URL || "https://astro.orosant.com";
const OUT_DIR =
  process.env.E2E_OUT_DIR || path.resolve(process.cwd(), "e2e/output");

function findBrowserExecutable() {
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

function assert(cond, msg) {
  if (!cond) {
    throw new Error(`E2E assertion failed: ${msg}`);
  }
}

function cropStats(pngBuf, x0, y0, x1, y1) {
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

function cropMeanAbsDiff(pngBufA, pngBufB, x0, y0, x1, y1) {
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

function saveShot(name, buf) {
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const filePath = path.join(OUT_DIR, name);
  fs.writeFileSync(filePath, buf);
  return filePath;
}

async function main() {
  const executablePath = findBrowserExecutable();
  console.log(`Launching headless browser: ${executablePath}`);
  console.log(`Target URL: ${E2E_URL}`);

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
  try {
    const context = await browser.newContext({
      viewport: { width: 1440, height: 900 },
      deviceScaleFactor: 1,
    });
    const page = await context.newPage();
    page.on("pageerror", (err) => pageErrors.push(err.message));

    await page.goto(E2E_URL, { waitUntil: "domcontentloaded", timeout: 45000 });

    const isolated = await page.evaluate(() => window.crossOriginIsolated);
    assert(isolated === true, `expected crossOriginIsolated=true, got ${isolated}`);

    await page.waitForFunction(
      () => {
        const el = document.getElementById("loading_overlay");
        return el && el.style.display === "none";
      },
      { timeout: 30000 },
    );

    // Let eframe + wgpu render the initial sample nebula frames.
    await page.waitForTimeout(900);

    // Focus the central GPU viewport canvas.
    await page.mouse.click(690, 450);
    await page.waitForTimeout(250);

    // 1. Initial state: STF ON + Unlinked RGB
    const shotUnlinked = await page.screenshot();
    saveShot("live_01_stf_unlinked.png", shotUnlinked);
    const s1 = cropStats(shotUnlinked, 280, 80, 1100, 820);
    console.log("Shot 1 (STF Unlinked):", s1);
    assert(s1.meanL > 40, `expected bright STF stretch, got meanL=${s1.meanL}`);
    assert(s1.stdL > 10, `expected nebula contrast, got stdL=${s1.stdL}`);

    // 2. Press 'A' -> STF OFF (Raw Linear near-black)
    await page.keyboard.press("KeyA");
    await page.waitForTimeout(350);
    const shotRaw = await page.screenshot();
    saveShot("live_02_raw_linear_stf_off.png", shotRaw);
    const s2 = cropStats(shotRaw, 280, 80, 1100, 820);
    console.log("Shot 2 (Raw Linear STF OFF):", s2);
    assert(s2.meanL < 25, `expected near-black raw linear, got meanL=${s2.meanL}`);
    assert(
      s1.meanL - s2.meanL > 30,
      `expected large luminance drop when toggling STF OFF`,
    );

    // 3. Press 'A' (STF ON) then 'L' (Linked RGB) -> green sky cast appears
    await page.keyboard.press("KeyA");
    await page.waitForTimeout(200);
    await page.keyboard.press("KeyL");
    await page.waitForTimeout(350);
    const shotLinked = await page.screenshot();
    saveShot("live_03_stf_linked.png", shotLinked);
    const s3 = cropStats(shotLinked, 280, 180, 1100, 740);
    const skyUnlinked = cropStats(shotUnlinked, 270, 180, 390, 260);
    const skyLinked = cropStats(shotLinked, 270, 180, 390, 260);
    console.log("Shot 3 (STF Linked):", s3, "skyUnlinked:", skyUnlinked, "skyLinked:", skyLinked);
    assert(s3.meanL > 40, `expected bright linked stretch, got meanL=${s3.meanL}`);
    const unlinkedGreenExcess =
      skyUnlinked.meanG - 0.5 * (skyUnlinked.meanR + skyUnlinked.meanB);
    const linkedGreenExcess =
      skyLinked.meanG - 0.5 * (skyLinked.meanR + skyLinked.meanB);
    assert(
      linkedGreenExcess > unlinkedGreenExcess + 4,
      `expected linked mode sky green excess > unlinked (${linkedGreenExcess.toFixed(1)} vs ${unlinkedGreenExcess.toFixed(1)})`,
    );

    // 4. Restore Unlinked ('L'), test 1:1 Zoom ('1') + Drag Pan, then Fit ('F')
    await page.keyboard.press("KeyL");
    await page.waitForTimeout(200);
    await page.keyboard.press("Digit1");
    await page.waitForTimeout(150);
    await page.mouse.move(690, 450);
    await page.mouse.down();
    await page.mouse.move(830, 560, { steps: 8 });
    await page.mouse.up();
    await page.waitForTimeout(300);
    const shotZoomPan = await page.screenshot();
    saveShot("live_04_zoom_pan.png", shotZoomPan);
    const zoomDiff = cropMeanAbsDiff(shotUnlinked, shotZoomPan, 280, 80, 1100, 820);
    console.log("Zoom+Pan mean abs diff vs Fit:", zoomDiff);
    assert(zoomDiff > 6, `expected zoom+pan to shift pixels, diff=${zoomDiff}`);

    await page.keyboard.press("KeyF");
    await page.waitForTimeout(350);
    const shotRefit = await page.screenshot();
    const refitDiff = cropMeanAbsDiff(shotUnlinked, shotRefit, 280, 80, 1100, 820);
    console.log("Refit mean abs diff vs initial:", refitDiff);
    assert(refitDiff < 5, `expected Fit ('F') to restore framing, diff=${refitDiff}`);

    // 5. Drag-and-drop a 16-bit Bayer RGGB FITS onto #astro_canvas
    await page.evaluate(() => {
      const w = 128;
      const h = 128;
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
          let r = 0.008;
          let g = 0.009;
          let b = 0.008;
          if (x >= 24 && x < 104 && y >= 12 && y < 56) {
            r = 0.45;
            g = 0.05;
            b = 0.03;
          } else if (x >= 24 && x < 104 && y >= 72 && y < 116) {
            r = 0.03;
            g = 0.1;
            b = 0.48;
          }
          const cfa =
            (x & 1) === 0 && (y & 1) === 0
              ? r
              : (x & 1) === 1 && (y & 1) === 1
                ? b
                : g;
          const u16 = Math.round(cfa * 65535);
          const i16 = u16 - 32768;
          const off = headerBytes + (y * w + x) * 2;
          view.setInt16(off, i16, false);
        }
      }

      const file = new File([buf], "e2e_bayer_rggb.fits", {
        type: "application/octet-stream",
      });
      const dt = new DataTransfer();
      dt.items.add(file);

      const canvas = document.getElementById("astro_canvas");
      for (const type of ["dragenter", "dragover", "drop"]) {
        canvas.dispatchEvent(
          new DragEvent(type, {
            bubbles: true,
            cancelable: true,
            dataTransfer: dt,
          }),
        );
      }
    });

    await page.waitForTimeout(1400);
    const shotDropped = await page.screenshot();
    saveShot("live_05_dropped_bayer_fits.png", shotDropped);

    const topNeb = cropStats(shotDropped, 500, 180, 880, 360);
    const botNeb = cropStats(shotDropped, 500, 550, 880, 730);
    console.log("Dropped RGGB Top Nebula:", topNeb);
    console.log("Dropped RGGB Bottom Nebula:", botNeb);
    assert(
      topNeb.meanR > topNeb.meanB + 15,
      `expected top nebula red-dominant after RGGB debayer, got R=${topNeb.meanR.toFixed(1)} B=${topNeb.meanB.toFixed(1)}`,
    );
    assert(
      botNeb.meanB > botNeb.meanR + 15,
      `expected bottom nebula blue-dominant after RGGB debayer, got B=${botNeb.meanB.toFixed(1)} R=${botNeb.meanR.toFixed(1)}`,
    );

    assert(
      pageErrors.length === 0,
      `unexpected page errors: ${pageErrors.join("; ")}`,
    );
    console.log(`ALL LIVE E2E CHECKS PASSED! Screenshots saved to ${OUT_DIR}`);
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
