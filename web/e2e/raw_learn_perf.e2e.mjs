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

async function verifyLandingDesktop() {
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

    await page.goto(new URL("/learn", E2E_URL).toString(), { waitUntil: "networkidle" });
    assert(wasmRequests.length === 0, `expected 0 .wasm requests on /learn, got ${wasmRequests.length}`);
    await page.locator("#filters").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);

    // 1. Emission + City + OSC -> Dual-Band Narrowband
    await page.click('[data-adv-group="target"][data-adv-val="emission"]');
    await page.click('[data-adv-group="sky"][data-adv-val="city"]');
    await page.click('[data-adv-group="cam"][data-adv-val="osc"]');
    let rec = await page.textContent("#adv_primary");
    assert(rec && rec.includes("Dual-Band"), `expected Dual-Band for emission+city+osc, got ${rec}`);

    // 2. Galaxy + Dark + OSC -> UV/IR Cut
    await page.click('[data-adv-group="target"][data-adv-val="galaxy"]');
    await page.click('[data-adv-group="sky"][data-adv-val="dark"]');
    rec = await page.textContent("#adv_primary");
    assert(rec && rec.includes("UV/IR Cut"), `expected UV/IR Cut for galaxy+dark+osc, got ${rec}`);

    // 3. Emission + Mono -> Mono Narrowband
    await page.click('[data-adv-group="target"][data-adv-val="emission"]');
    await page.click('[data-adv-group="cam"][data-adv-val="mono"]');
    rec = await page.textContent("#adv_primary");
    assert(
      rec && rec.includes("Narrowband"),
      `expected Mono Narrowband for emission+mono, got ${rec}`,
    );

    // Restore default OSC Emission City showcase state for clean screenshot
    await page.click('[data-adv-group="cam"][data-adv-val="osc"]');
    await page.click('[data-adv-group="sky"][data-adv-val="city"]');
    await page.click("#filter_details summary");
    await page.waitForTimeout(450);

    const svgBox = await page.locator(".spectrum-svg").boundingBox();
    assert(svgBox && svgBox.width > 400 && svgBox.height > 80, "expected visible SVG spectrum chart");
    saveShot(OUT_DIR, "r1_filters_desktop.png", await page.screenshot());

    // 4. Datasets repository filter pills + link sanity
    await page.locator("#datasets").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    const allCount = await page.locator(".dataset-card:not(.is-hidden)").count();
    assert(allCount >= 11, `expected >= 11 dataset cards, got ${allCount}`);

    await page.click('.dataset-filter[data-filter="archives"]');
    const archCount = await page.locator(".dataset-card:not(.is-hidden)").count();
    assert(archCount === 5, `expected 5 observatory archive cards, got ${archCount}`);

    await page.click('.dataset-filter[data-filter="raw"]');
    const rawCount = await page.locator(".dataset-card:not(.is-hidden)").count();
    assert(rawCount === 1, `expected 1 camera RAW card, got ${rawCount}`);

    await page.click('.dataset-filter[data-filter="all"]');
    const linkInfo = await page.evaluate(() =>
      Array.from(document.querySelectorAll(".ds-link")).map((a) => ({
        href: a.getAttribute("href") || "",
        target: a.getAttribute("target") || "",
      })),
    );
    assert(linkInfo.length >= 11, "missing dataset links");
    for (const l of linkInfo) {
      assert(l.href.startsWith("https://"), `dataset href must be https://, got ${l.href}`);
      assert(l.target === "_blank", `dataset link must open in new tab: ${l.href}`);
    }
    saveShot(OUT_DIR, "r2_datasets_desktop.png", await page.screenshot());
    assertNoRuntimeErrors(session, "raw_learn desktop landing");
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
    await page.goto(new URL("/learn", E2E_URL).toString(), { waitUntil: "networkidle" });
    await page.locator("#filters").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    await page.tap('[data-adv-group="target"][data-adv-val="galaxy"]');
    await page.waitForTimeout(150);
    const rec = await page.textContent("#adv_primary");
    assert(rec && rec.includes("UV/IR Cut"), `mobile filter advisor failed: ${rec}`);

    let dims = await page.evaluate(() => ({
      scrollW: document.documentElement.scrollWidth,
      innerW: window.innerWidth,
    }));
    assert(dims.scrollW <= dims.innerW + 2, `mobile #filters overflow: ${JSON.stringify(dims)}`);
    saveShot(OUT_DIR, "r3_filters_mobile.png", await page.screenshot());

    await page.locator("#datasets").scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    await page.tap('.dataset-filter[data-filter="stacks"]');
    const stacksCount = await page.locator(".dataset-card:not(.is-hidden)").count();
    assert(stacksCount === 5, `expected 5 mobile stack cards, got ${stacksCount}`);

    dims = await page.evaluate(() => ({
      scrollW: document.documentElement.scrollWidth,
      innerW: window.innerWidth,
    }));
    assert(dims.scrollW <= dims.innerW + 2, `mobile #datasets overflow: ${JSON.stringify(dims)}`);
    saveShot(OUT_DIR, "r4_datasets_mobile.png", await page.screenshot());
    assertNoRuntimeErrors(mSession, "raw_learn mobile landing");
  } finally {
    await browser.close();
  }
}

async function verifyStudioDroppedFormats() {
  const session = await launchAstroPage(studioUrl(E2E_URL));
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      () =>
        document.body.dataset.astroReady === "1" &&
        window.__astroUi &&
        window.__astroUi.hasImage === false &&
        window.__astroUi.uploadState === "idle",
      undefined,
      { timeout: 30000 },
    );

    const dropFile = async (filename, bytes) => {
      await page.evaluate(
        async ({ name, data }) => {
          const file = new File([new Uint8Array(data)], name, {
            type: "application/octet-stream",
          });
          const dt = new DataTransfer();
          dt.items.add(file);
          const canvas = document.getElementById("astro_canvas");
          for (const ev of ["dragenter", "dragover", "drop"]) {
            canvas.dispatchEvent(
              new DragEvent(ev, { bubbles: true, cancelable: true, dataTransfer: dt }),
            );
          }
        },
        { name: filename, data: Array.from(bytes) },
      );
    };

    // 1. Drop synthetic 16-bit Bayer RGGB DNG (top red / bottom blue)
    const dngBytes = await page.evaluate(() => {
      const w = 128;
      const h = 96;
      const black = 512;
      const white = 16383;
      const neutral = [0.6, 1.0, 0.7];
      const pattern = [0, 1, 1, 2]; // RGGB
      const range = white - black;
      const pixelBytes = w * h * 2;
      const tags = [
        [254, 4, 1, 0, true],
        [256, 4, 1, w, true],
        [257, 4, 1, h, true],
        [258, 3, 1, 16, true],
        [259, 3, 1, 1, true],
        [262, 3, 1, 32803, true],
        [271, 2, 13, "Astro Studio\0", false],
        [272, 2, 14, "Synthetic OSC\0", false],
        [273, 4, 1, 0, true], // patched strip offset
        [274, 3, 1, 1, true],
        [277, 3, 1, 1, true],
        [278, 4, 1, h, true],
        [279, 4, 1, pixelBytes, true],
        [284, 3, 1, 1, true],
        [33421, 3, 2, [2, 2], true],
        [33422, 1, 4, pattern, true],
        [50706, 1, 4, [1, 4, 0, 0], true],
        [50714, 3, 1, black, true],
        [50717, 4, 1, white, true],
        [50728, 5, 3, neutral, false],
      ];
      const ifdOff = 8;
      const ifdLen = 2 + tags.length * 12 + 4;
      const encodeVal = (ty, val) => {
        if (ty === 2) return Array.from(val, (ch) => ch.charCodeAt(0));
        if (ty === 5) {
          const out = [];
          for (const n of val) {
            const num = Math.round(n * 1_000_000);
            out.push(
              num & 255,
              (num >> 8) & 255,
              (num >> 16) & 255,
              (num >> 24) & 255,
              0x40,
              0x42,
              0x0f,
              0x00,
            );
          }
          return out;
        }
        return [];
      };
      let extraOff = ifdOff + ifdLen;
      const extraChunks = [];
      for (const t of tags) {
        if (!t[4]) {
          const bytes = encodeVal(t[1], t[3]);
          t[5] = extraOff;
          t[6] = bytes;
          const padded = bytes.length + (bytes.length % 2);
          extraChunks.push(bytes);
          if (bytes.length % 2) extraChunks.push([0]);
          extraOff += padded;
        }
      }
      const stripOff = extraOff;
      tags.find((t) => t[0] === 273)[3] = stripOff;
      const buf = new Uint8Array(stripOff + pixelBytes);
      const dv = new DataView(buf.buffer);
      buf.set([0x49, 0x49, 0x2a, 0x00], 0);
      dv.setUint32(4, ifdOff, true);
      dv.setUint16(ifdOff, tags.length, true);
      tags.forEach((t, idx) => {
        const off = ifdOff + 2 + idx * 12;
        dv.setUint16(off, t[0], true);
        dv.setUint16(off + 2, t[1], true);
        dv.setUint32(off + 4, t[2], true);
        if (!t[4]) {
          dv.setUint32(off + 8, t[5], true);
        } else if (t[0] === 33421) {
          dv.setUint16(off + 8, 2, true);
          dv.setUint16(off + 10, 2, true);
        } else if (Array.isArray(t[3])) {
          t[3].forEach((b, bi) => (buf[off + 8 + bi] = b));
        } else if (t[1] === 3) {
          dv.setUint16(off + 8, t[3], true);
        } else {
          dv.setUint32(off + 8, t[3], true);
        }
      });
      dv.setUint32(ifdOff + 2 + tags.length * 12, 0, true);
      let cur = ifdOff + ifdLen;
      for (const ch of extraChunks) {
        buf.set(ch, cur);
        cur += ch.length;
      }
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          let r = 0.015;
          let g = 0.015;
          let b = 0.015;
          if (x >= 16 && x < 112 && y >= 8 && y < 40) {
            r = 0.55;
            g = 0.04;
            b = 0.02;
          } else if (x >= 16 && x < 112 && y >= 56 && y < 88) {
            r = 0.02;
            g = 0.08;
            b = 0.60;
          }
          const c = pattern[(y & 1) * 2 + (x & 1)];
          const v = [r, g, b][c] * neutral[c];
          const adu = black + Math.round(Math.min(1, Math.max(0, v)) * range);
          dv.setUint16(stripOff + (y * w + x) * 2, adu, true);
        }
      }
      return Array.from(buf);
    });
    await dropFile("e2e_capture.dng", dngBytes);
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === true &&
        window.__astroUi.uploadState === "ready" &&
        window.__astroUi.loadedName === "e2e_capture.dng",
      undefined,
      { timeout: 30000 },
    );
    await page.waitForTimeout(500);
    const shotDng = await page.screenshot();
    saveShot(OUT_DIR, "r5_dropped_dng.png", shotDng);
    const topDng = cropStats(shotDng, 480, 150, 880, 310);
    const botDng = cropStats(shotDng, 480, 440, 880, 600);
    console.log("Dropped DNG top:", topDng, "bot:", botDng);
    assert(
      topDng.meanR > topDng.meanB + 15,
      `expected DNG top red > blue: ${JSON.stringify(topDng)}`,
    );
    assert(
      botDng.meanB > botDng.meanR + 15,
      `expected DNG bottom blue > red: ${JSON.stringify(botDng)}`,
    );

    // 2. Drop synthetic Float32 planar XISF (left teal/blue, right warm amber)
    const xisfBytes = await page.evaluate(() => {
      const w = 96;
      const h = 64;
      const n = w * h;
      const dataBytes = n * 3 * 4;
      const xml =
        `<?xml version="1.0" encoding="UTF-8"?>` +
        `<xisf version="1.0"><Image geometry="${w}:${h}:3" sampleFormat="Float32" bounds="0:1" colorSpace="RGB" location="attachment:512:${dataBytes}"></Image></xisf>`;
      const buf = new Uint8Array(512 + dataBytes);
      const dv = new DataView(buf.buffer);
      for (let i = 0; i < 8; i++) buf[i] = "XISF0100".charCodeAt(i);
      dv.setUint32(8, xml.length, true);
      for (let i = 0; i < xml.length; i++) buf[16 + i] = xml.charCodeAt(i);
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const i = y * w + x;
          const isLeft = x < w / 2;
          const r = isLeft ? 0.03 : 0.52;
          const g = isLeft ? 0.36 : 0.22;
          const b = isLeft ? 0.48 : 0.04;
          dv.setFloat32(512 + i * 4, r, true);
          dv.setFloat32(512 + (n + i) * 4, g, true);
          dv.setFloat32(512 + (2 * n + i) * 4, b, true);
        }
      }
      return Array.from(buf);
    });
    await dropFile("e2e_nebula.xisf", xisfBytes);
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === true &&
        window.__astroUi.uploadState === "ready" &&
        window.__astroUi.loadedName === "e2e_nebula.xisf",
      undefined,
      { timeout: 30000 },
    );
    await page.waitForTimeout(500);
    const shotXisf = await page.screenshot();
    saveShot(OUT_DIR, "r6_dropped_xisf.png", shotXisf);
    const leftXisf = cropStats(shotXisf, 360, 220, 560, 560);
    const rightXisf = cropStats(shotXisf, 800, 220, 1000, 560);
    console.log("Dropped XISF left:", leftXisf, "right:", rightXisf);
    assert(leftXisf.meanB > leftXisf.meanR + 10, "expected XISF left half cool blue");
    assert(rightXisf.meanR > rightXisf.meanB + 10, "expected XISF right half warm amber");

    // 3. Drop gzipped FITS (.fits.gz) compressed via browser CompressionStream
    const fitsGzBytes = await page.evaluate(async () => {
      const w = 96;
      const h = 64;
      const BLOCK = 2880;
      const CARD = 80;
      const cards = [
        "SIMPLE  =                    T",
        "BITPIX  =                   16",
        "NAXIS   =                    2",
        `NAXIS1  = ${String(w).padStart(20, " ")}`,
        `NAXIS2  = ${String(h).padStart(20, " ")}`,
        "BSCALE  =                  1.0",
        "BZERO   =              32768.0",
        "END",
      ];
      const headerBytes = Math.ceil((cards.length * CARD) / BLOCK) * BLOCK;
      const pixelBytes = Math.ceil((w * h * 2) / BLOCK) * BLOCK;
      const buf = new Uint8Array(headerBytes + pixelBytes);
      buf.fill(32, 0, headerBytes);
      cards.forEach((c, idx) => {
        for (let i = 0; i < c.length; i++) buf[idx * CARD + i] = c.charCodeAt(i);
      });
      const dv = new DataView(buf.buffer);
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const val = x > 24 && x < 72 && y > 16 && y < 48 ? 0.5 : 0.04;
          dv.setInt16(headerBytes + (y * w + x) * 2, Math.round(val * 65535) - 32768, false);
        }
      }
      const stream = new Blob([buf]).stream().pipeThrough(new CompressionStream("gzip"));
      return Array.from(new Uint8Array(await new Response(stream).arrayBuffer()));
    });
    await dropFile("e2e_compressed.fits.gz", fitsGzBytes);
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === true &&
        window.__astroUi.uploadState === "ready" &&
        window.__astroUi.loadedName === "e2e_compressed.fits.gz",
      undefined,
      { timeout: 30000 },
    );
    await page.waitForTimeout(500);
    const shotFitsGz = await page.screenshot();
    const diffGz = cropMeanAbsDiff(shotXisf, shotFitsGz, 340, 140, 1020, 640);
    console.log("Dropped .fits.gz diff vs XISF:", diffGz.toFixed(2));
    assert(diffGz > 5.0, `expected .fits.gz to replace viewport, diff=${diffGz}`);

    // 4. Drop encoded JPEG
    const jpgBytes = await page.evaluate(async () => {
      const c = document.createElement("canvas");
      c.width = 160;
      c.height = 110;
      const ctx = c.getContext("2d");
      const grad = ctx.createLinearGradient(0, 0, 160, 110);
      grad.addColorStop(0, "#1d4ed8");
      grad.addColorStop(1, "#f97316");
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, 160, 110);
      const blob = await new Promise((resolve) => c.toBlob(resolve, "image/jpeg", 0.92));
      return Array.from(new Uint8Array(await blob.arrayBuffer()));
    });
    await dropFile("e2e_nightsky.jpg", jpgBytes);
    await page.waitForFunction(
      () =>
        window.__astroUi &&
        window.__astroUi.hasImage === true &&
        window.__astroUi.uploadState === "ready" &&
        window.__astroUi.loadedName === "e2e_nightsky.jpg",
      undefined,
      { timeout: 30000 },
    );
    await page.waitForTimeout(500);
    const shotJpg = await page.screenshot();
    const diffJpg = cropMeanAbsDiff(shotFitsGz, shotJpg, 340, 140, 1020, 640);
    console.log("Dropped .jpg diff vs fits.gz:", diffJpg.toFixed(2));
    assert(diffJpg > 5.0, `expected .jpg to replace viewport, diff=${diffJpg}`);

    // 5. Unsupported .cr3 should report friendly message without crashing WASM
    await dropFile("unsupported_canon.cr3", new Uint8Array([0, 0, 0, 24, 102, 116, 121, 112, 99, 114, 120, 32]));
    await page.waitForFunction(
      () => window.__astroUi && typeof window.__astroUi.uploadError === "string" && window.__astroUi.uploadError.length > 0,
      undefined,
      { timeout: 10000 },
    );
    assertNoRuntimeErrors(session, "raw_learn dropped formats");
  } finally {
    await browser.close();
  }
}

async function main() {
  console.log("--- 1/3 Verifying Landing Filter Advisor & Free Raw Datasets (Desktop 1440x900) ---");
  await verifyLandingDesktop();

  console.log("--- 2/3 Verifying Landing Filter Advisor & Datasets (Mobile 390x844) ---");
  await verifyLandingMobile();

  console.log("--- 3/3 Verifying Browser Drag-and-Drop of DNG, XISF, FITS.GZ, JPEG & CR3 ---");
  await verifyStudioDroppedFormats();

  console.log(`ALL RAW FORMAT & LEARNING GUIDE E2E CHECKS PASSED! Screenshots in ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
