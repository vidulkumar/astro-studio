// Multi-format upload, chunked DNG progress/ETA, Upload-First empty state,
// beginner homepage links/guides, PWA isolation, and pipeline edit E2E tests.
import zlib from "node:zlib";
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
  waitForPipelineIdle,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const OUT_DIR = DEFAULT_OUT_DIR;

function encodeLjpegSof3(w, h, cps, precision, samples) {
  const out = [0xff, 0xd8]; // SOI
  const sofLen = 8 + cps * 3;
  out.push(0xff, 0xc3, (sofLen >> 8) & 0xff, sofLen & 0xff, precision);
  out.push((h >> 8) & 0xff, h & 0xff, (w >> 8) & 0xff, w & 0xff, cps);
  for (let c = 0; c < cps; c++) out.push(c + 1, 0x11, 0x00);

  // DHT: 15 codes of length 4 (0..14), 2 codes of length 5 (15, 16)
  const dhtLen = 2 + 1 + 16 + 17;
  out.push(0xff, 0xc4, (dhtLen >> 8) & 0xff, dhtLen & 0xff, 0x00);
  const bits = new Array(16).fill(0);
  bits[3] = 15;
  bits[4] = 2;
  for (const b of bits) out.push(b);
  for (let s = 0; s <= 16; s++) out.push(s);

  const sosLen = 6 + cps * 2;
  out.push(0xff, 0xda, (sosLen >> 8) & 0xff, sosLen & 0xff, cps);
  for (let c = 0; c < cps; c++) out.push(c + 1, 0x00);
  out.push(1, 0, 0); // predictor=1, Se=0, Pt=0

  let bitBuf = 0;
  let bitCnt = 0;
  const pushBits = (val, len) => {
    if (len === 0) return;
    bitBuf = (bitBuf << len) | (val & ((1 << len) - 1));
    bitCnt += len;
    while (bitCnt >= 8) {
      bitCnt -= 8;
      const byte = (bitBuf >>> bitCnt) & 0xff;
      out.push(byte);
      if (byte === 0xff) out.push(0x00);
    }
  };

  const initPred = 1 << (precision - 1);
  const stride = w * cps;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      for (let c = 0; c < cps; c++) {
        const pred =
          y === 0 && x === 0
            ? initPred
            : y === 0
              ? samples[(x - 1) * cps + c]
              : x === 0
                ? samples[(y - 1) * stride + c]
                : samples[y * stride + (x - 1) * cps + c];
        const diff = samples[y * stride + x * cps + c] - pred;
        if (diff === 0) {
          pushBits(0, 4);
        } else {
          const abs = Math.abs(diff);
          const cat = 32 - Math.clz32(abs);
          if (cat <= 14) pushBits(cat, 4);
          else pushBits(30, 5);
          const extra = diff > 0 ? diff : (1 << cat) - 1 + diff;
          pushBits(extra, cat);
        }
      }
    }
  }
  if (bitCnt > 0) {
    const pad = (bitBuf << (8 - bitCnt)) & 0xff;
    out.push(pad);
    if (pad === 0xff) out.push(0x00);
  }
  out.push(0xff, 0xd9); // EOI
  return Buffer.from(out);
}

// Field descriptor: { tag, ty, count, bytes }
const fShort = (tag, v) => ({ tag, ty: 3, count: 1, bytes: Buffer.from([v & 0xff, v >> 8]) });
const fShorts = (tag, vals) => {
  const b = Buffer.alloc(vals.length * 2);
  vals.forEach((v, i) => b.writeUInt16LE(v, i * 2));
  return { tag, ty: 3, count: vals.length, bytes: b };
};
const fLong = (tag, v) => {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(v >>> 0, 0);
  return { tag, ty: 4, count: 1, bytes: b };
};
const fLongs = (tag, vals) => {
  const b = Buffer.alloc(vals.length * 4);
  vals.forEach((v, i) => b.writeUInt32LE(v >>> 0, i * 4));
  return { tag, ty: 4, count: vals.length, bytes: b };
};
const fU8s = (tag, vals) => ({ tag, ty: 1, count: vals.length, bytes: Buffer.from(vals) });

function buildSingleIfdTiff(fields, payloads, patchTag) {
  fields.sort((a, b) => a.tag - b.tag);
  const ifdOff = 8;
  const ifdSize = 2 + fields.length * 12 + 4;
  let cursor = ifdOff + ifdSize;
  const ool = [];
  for (const f of fields) {
    if (f.bytes.length > 4) {
      ool.push([cursor, f]);
      cursor += f.bytes.length + (f.bytes.length & 1);
    }
  }
  const offs = payloads.map((p) => {
    const o = cursor;
    cursor += p.length + (p.length & 1);
    return o;
  });
  const target = fields.find((f) => f.tag === patchTag);
  if (target) {
    const b = Buffer.alloc(offs.length * 4);
    offs.forEach((o, i) => b.writeUInt32LE(o >>> 0, i * 4));
    target.bytes = b;
  }
  const buf = Buffer.alloc(cursor);
  buf.write("II", 0, "ascii");
  buf.writeUInt16LE(42, 2);
  buf.writeUInt32LE(ifdOff, 4);
  buf.writeUInt16LE(fields.length, ifdOff);
  fields.forEach((f, idx) => {
    const eo = ifdOff + 2 + idx * 12;
    buf.writeUInt16LE(f.tag, eo);
    buf.writeUInt16LE(f.ty, eo + 2);
    buf.writeUInt32LE(f.count, eo + 4);
    if (f.bytes.length <= 4) f.bytes.copy(buf, eo + 8);
    else {
      const pair = ool.find(([, ff]) => ff === f);
      buf.writeUInt32LE(pair[0], eo + 8);
      f.bytes.copy(buf, pair[0]);
    }
  });
  payloads.forEach((p, i) => p.copy(buf, offs[i]));
  return buf;
}

function quadrantColor(x, y, w, h) {
  // Top half rich red nebula, bottom half cool blue reflection on dark sky
  if (y < h * 0.44 && x > w * 0.1 && x < w * 0.9) return [0.68, 0.06, 0.04];
  if (y > h * 0.56 && x > w * 0.1 && x < w * 0.9) return [0.04, 0.12, 0.72];
  return [0.02, 0.025, 0.03];
}

function buildTiled12BitLjpegDng(w = 1024, h = 768, tw = 128, th = 128) {
  const bayer = [0, 1, 1, 2]; // RGGB
  const tilesX = Math.ceil(w / tw);
  const tilesY = Math.ceil(h / th);
  const tiles = [];
  for (let ty = 0; ty < tilesY; ty++) {
    for (let tx = 0; tx < tilesX; tx++) {
      const tile = new Uint16Array(tw * th);
      tile.fill(128);
      for (let y = 0; y < th; y++) {
        const gy = ty * th + y;
        if (gy >= h) continue;
        for (let x = 0; x < tw; x++) {
          const gx = tx * tw + x;
          if (gx >= w) continue;
          const rgb = quadrantColor(gx, gy, w, h);
          const ch = bayer[((gy & 1) << 1) | (gx & 1)];
          tile[y * tw + x] = 128 + Math.round(rgb[ch] * (4095 - 128));
        }
      }
      tiles.push(encodeLjpegSof3(tw / 2, th, 2, 12, tile));
    }
  }
  const counts = tiles.map((t) => t.length);
  return buildSingleIfdTiff(
    [
      fLong(254, 0),
      fLong(256, w),
      fLong(257, h),
      fShort(258, 12),
      fShort(259, 7),
      fShort(262, 32803),
      fShort(277, 1),
      fLong(322, tw),
      fLong(323, th),
      fLongs(324, new Array(tiles.length).fill(0)),
      fLongs(325, counts),
      fShorts(33421, [2, 2]),
      fU8s(33422, bayer),
      fU8s(50706, [1, 4, 0, 0]),
      fShort(50714, 128),
      fLong(50717, 4095),
    ],
    tiles,
    324,
  );
}

function build10BitPackedDng(w = 128, h = 96) {
  const bayer = [0, 1, 1, 2];
  const rps = 32;
  const strips = [];
  for (let sy = 0; sy < h; sy += rps) {
    const bytes = [];
    let bb = 0;
    let bc = 0;
    for (let y = sy; y < Math.min(h, sy + rps); y++) {
      for (let x = 0; x < w; x++) {
        const rgb = quadrantColor(x, y, w, h);
        const ch = bayer[((y & 1) << 1) | (x & 1)];
        const val = 32 + Math.round(rgb[ch] * (1023 - 32));
        bb = (bb << 10) | (val & 1023);
        bc += 10;
        while (bc >= 8) {
          bc -= 8;
          bytes.push((bb >>> bc) & 0xff);
        }
      }
      if (bc > 0) {
        bytes.push((bb << (8 - bc)) & 0xff);
        bb = 0;
        bc = 0;
      }
    }
    strips.push(Buffer.from(bytes));
  }
  return buildSingleIfdTiff(
    [
      fLong(256, w),
      fLong(257, h),
      fShort(258, 10),
      fShort(259, 1),
      fShort(262, 32803),
      fLongs(273, new Array(strips.length).fill(0)),
      fShort(277, 1),
      fLong(278, rps),
      fLongs(279, strips.map((s) => s.length)),
      fShorts(33421, [2, 2]),
      fU8s(33422, bayer),
      fU8s(50706, [1, 4, 0, 0]),
      fShort(50714, 32),
      fLong(50717, 1023),
    ],
    strips,
    273,
  );
}

function build3ChLinearDng(w = 96, h = 64) {
  const strip = Buffer.alloc(w * h * 3 * 2);
  let pos = 0;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const rgb = quadrantColor(x, y, w, h);
      for (let c = 0; c < 3; c++) {
        strip.writeUInt16LE(Math.round(rgb[c] * 65535), pos);
        pos += 2;
      }
    }
  }
  return buildSingleIfdTiff(
    [
      fLong(256, w),
      fLong(257, h),
      fShorts(258, [16, 16, 16]),
      fShort(259, 1),
      fShort(262, 34892),
      fLong(273, 0),
      fShort(277, 3),
      fLong(278, h),
      fLong(279, strip.length),
      fU8s(50706, [1, 4, 0, 0]),
      fLong(50717, 65535),
    ],
    [strip],
    273,
  );
}

function buildDeflatePred3FloatDng(w = 96, h = 64) {
  const rowBytes = w * 3 * 4;
  const spp = w * 3;
  const raw = Buffer.alloc(rowBytes * h);
  const f32be = Buffer.alloc(4);
  for (let y = 0; y < h; y++) {
    const rowOff = y * rowBytes;
    for (let x = 0; x < w; x++) {
      const rgb = quadrantColor(x, y, w, h);
      for (let c = 0; c < 3; c++) {
        const s = x * 3 + c;
        f32be.writeFloatBE(rgb[c], 0);
        raw[rowOff + s] = f32be[0];
        raw[rowOff + spp + s] = f32be[1];
        raw[rowOff + 2 * spp + s] = f32be[2];
        raw[rowOff + 3 * spp + s] = f32be[3];
      }
    }
    for (let i = rowBytes - 1; i >= 3; i--) {
      raw[rowOff + i] = (raw[rowOff + i] - raw[rowOff + i - 3]) & 0xff;
    }
  }
  const deflated = zlib.deflateSync(raw);
  return buildSingleIfdTiff(
    [
      fLong(256, w),
      fLong(257, h),
      fShorts(258, [32, 32, 32]),
      fShort(259, 8),
      fShort(262, 34892),
      fLong(273, 0),
      fShort(277, 3),
      fLong(278, h),
      fLong(279, deflated.length),
      fShort(317, 3),
      fShorts(339, [3, 3, 3]),
      fU8s(50706, [1, 6, 0, 0]),
      fLong(50717, 1),
    ],
    [deflated],
    273,
  );
}

function build16BitRgbTiff(w = 96, h = 64) {
  const strip = Buffer.alloc(w * h * 3 * 2);
  let pos = 0;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const rgb = quadrantColor(x, y, w, h);
      for (let c = 0; c < 3; c++) {
        strip.writeUInt16LE(Math.round(rgb[c] * 65535), pos);
        pos += 2;
      }
    }
  }
  return buildSingleIfdTiff(
    [
      fLong(256, w),
      fLong(257, h),
      fShorts(258, [16, 16, 16]),
      fShort(259, 1),
      fShort(262, 2),
      fLong(273, 0),
      fShort(277, 3),
      fLong(278, h),
      fLong(279, strip.length),
      fShort(284, 1),
    ],
    [strip],
    273,
  );
}

function buildFits3Rgb(w = 96, h = 64) {
  const BLOCK = 2880;
  const CARD = 80;
  const cards = [
    "SIMPLE  =                    T",
    "BITPIX  =                   16",
    "NAXIS   =                    3",
    `NAXIS1  = ${String(w).padStart(20, " ")}`,
    `NAXIS2  = ${String(h).padStart(20, " ")}`,
    "NAXIS3  =                    3",
    "BSCALE  =                  1.0",
    "BZERO   =              32768.0",
    "END",
  ];
  const hdrLen = Math.ceil((cards.length * CARD) / BLOCK) * BLOCK;
  const pixLen = Math.ceil((w * h * 3 * 2) / BLOCK) * BLOCK;
  const buf = Buffer.alloc(hdrLen + pixLen);
  buf.fill(0x20, 0, hdrLen);
  cards.forEach((c, idx) => buf.write(c, idx * CARD, "ascii"));
  const planePixels = w * h;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      // FITS stores raster rows bottom-to-top, so row 0 in file maps to bottom on screen.
      const rgb = quadrantColor(x, h - 1 - y, w, h);
      const p = y * w + x;
      for (let c = 0; c < 3; c++) {
        const u16 = Math.round(rgb[c] * 65535);
        buf.writeInt16BE(u16 - 32768, hdrLen + (c * planePixels + p) * 2);
      }
    }
  }
  return buf;
}

function buildFloat32Xisf(w = 96, h = 64) {
  const n = w * h;
  const dataBytes = n * 3 * 4;
  const xml =
    `<?xml version="1.0" encoding="UTF-8"?>` +
    `<xisf version="1.0"><Image geometry="${w}:${h}:3" sampleFormat="Float32" bounds="0:1" colorSpace="RGB" location="attachment:512:${dataBytes}"></Image></xisf>`;
  const buf = Buffer.alloc(512 + dataBytes);
  buf.write("XISF0100", 0, "ascii");
  buf.writeUInt32LE(xml.length, 8);
  buf.write(xml, 16, "ascii");
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const rgb = quadrantColor(x, y, w, h);
      const p = y * w + x;
      for (let c = 0; c < 3; c++) buf.writeFloatLE(rgb[c], 512 + (c * n + p) * 4);
    }
  }
  return buf;
}

async function encodeCanvasRaster(page, mime) {
  const bytes = await page.evaluate(async (m) => {
    const c = document.createElement("canvas");
    c.width = 160;
    c.height = 120;
    const ctx = c.getContext("2d");
    ctx.fillStyle = "#b91c1c";
    ctx.fillRect(0, 0, 160, 56);
    ctx.fillStyle = "#1d4ed8";
    ctx.fillRect(0, 64, 160, 56);
    const blob = await new Promise((res) => c.toBlob(res, m, 0.92));
    return Array.from(new Uint8Array(await blob.arrayBuffer()));
  }, mime);
  return Buffer.from(bytes);
}

async function dropAndWaitReady(page, name, buf) {
  await page.evaluate(
    ({ filename, arr }) => {
      const file = new File([new Uint8Array(arr)], filename, { type: "application/octet-stream" });
      const dt = new DataTransfer();
      dt.items.add(file);
      const canvas = document.getElementById("astro_canvas");
      for (const ev of ["dragenter", "dragover", "drop"]) {
        canvas.dispatchEvent(new DragEvent(ev, { bubbles: true, cancelable: true, dataTransfer: dt }));
      }
    },
    { filename: name, arr: Array.from(buf) },
  );

  // Poll to observe non-blocking loading progress (especially on multi-tile DNG)
  const observed = [];
  const deadline = Date.now() + 45000;
  while (Date.now() < deadline) {
    const st = await page.evaluate(() => ({
      state: window.__astroUi?.uploadState,
      pct: window.__astroUi?.uploadPct,
      rem: window.__astroUi?.uploadRemainingSec,
      hasImage: window.__astroUi?.hasImage,
      loadedName: window.__astroUi?.loadedName,
      err: window.__astroUi?.uploadError,
    }));
    observed.push(st);
    if (st.state === "ready" && st.hasImage && st.loadedName === name) break;
    if (st.state === "error") throw new Error(`Upload error for ${name}: ${st.err}`);
    await page.waitForTimeout(25);
  }
  const last = observed[observed.length - 1];
  assert(last && last.state === "ready" && last.loadedName === name, `Timed out loading ${name}: ${JSON.stringify(last)}`);
  await page.waitForTimeout(350);
  await waitForPipelineIdle(page, 30000);
  return observed;
}

async function clickRect(page, rectKey) {
  const rect = await page.evaluate((k) => window.__astroUi?.rects?.[k], rectKey);
  assert(Array.isArray(rect), `Missing UI rect '${rectKey}'`);
  await page.mouse.click(rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
  await page.waitForTimeout(280);
  await waitForPipelineIdle(page, 30000);
}

async function tapRect(page, rectKey) {
  const rect = await page.evaluate((k) => window.__astroUi?.rects?.[k], rectKey);
  assert(Array.isArray(rect), `Missing mobile UI rect '${rectKey}'`);
  await page.touchscreen.tap(rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
  await page.waitForTimeout(280);
  await waitForPipelineIdle(page, 30000);
}

async function verifyPwaAndBeginnerHome() {
  const manifestRes = await fetch(new URL("/manifest.webmanifest", E2E_URL));
  assert(manifestRes.status === 200, `manifest HTTP ${manifestRes.status}`);
  const manifest = await manifestRes.json();
  assert(manifest.display === "standalone" && manifest.start_url === "/studio?source=pwa", `bad manifest: ${JSON.stringify(manifest)}`);

  for (const iconPath of [
    "/assets/icons/icon-192.png",
    "/assets/icons/icon-512.png",
    "/assets/icons/icon-maskable-512.png",
    "/assets/icons/apple-touch-icon.png",
    "/assets/icons/favicon.svg",
  ]) {
    const r = await fetch(new URL(iconPath, E2E_URL));
    assert(r.status === 200, `icon ${iconPath} HTTP ${r.status}`);
  }

  const session = await launchAstroPage(E2E_URL, {
    viewport: { width: 1440, height: 900 },
    waitForWasm: false,
  });
  const { browser, page } = session;
  try {
    await page.evaluate(() => navigator.serviceWorker.ready);
    await page.reload({ waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => Boolean(navigator.serviceWorker.controller), undefined, { timeout: 15000 });
    const homeStats = await page.evaluate(() => ({
      isolated: window.crossOriginIsolated,
      wasmCount: performance.getEntriesByType("resource").filter((e) => e.name.endsWith(".wasm")).length,
      swActive: Boolean(navigator.serviceWorker.controller),
    }));
    console.log("PWA Home stats after SW reload:", homeStats);
    assert(homeStats.isolated === true, "SW broke crossOriginIsolated!");
    assert(homeStats.wasmCount === 0, `Landing must load 0 wasm modules, got ${homeStats.wasmCount}`);

    // Open and close Install modal
    await page.click("#install_app_btn");
    await page.waitForTimeout(150);
    assert((await page.getAttribute("#install_modal", "hidden")) === null, "Install modal failed to open");
    await page.click("#install_modal_close");
    await page.waitForTimeout(120);
    assert((await page.getAttribute("#install_modal", "hidden")) !== null, "Install modal failed to close");

    saveShot(OUT_DIR, "upload_01_home_beginner_desktop.png", await page.screenshot());

    // Check every step 00..17 has plain-English why + external https _blank deep-dive guide
    await page.locator("#pipeline").scrollIntoViewIfNeeded();
    for (let s = 0; s <= 17; s++) {
      await page.click(`.step-num-btn[data-step="${s}"]`);
      const why = await page.textContent("#step_why");
      const href = await page.getAttribute("#step_learn_link", "href");
      const target = await page.getAttribute("#step_learn_link", "target");
      assert(why && why.trim().length > 10, `Step ${s} missing #step_why`);
      assert(href && href.startsWith("https://") && target === "_blank", `Step ${s} bad learn link: ${href}`);
    }
    assertNoRuntimeErrors(session, "pwa desktop home");
  } finally {
    await browser.close();
  }

  // Mobile homepage check
  const mSession = await launchAstroPage(E2E_URL, {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    waitForWasm: false,
  });
  const { browser: mb, page: mp } = mSession;
  try {
    const overflow = await mp.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(overflow <= 1, `Mobile home horizontal overflow: ${overflow}px`);
    saveShot(OUT_DIR, "upload_02_home_beginner_mobile.png", await mp.screenshot());
    assertNoRuntimeErrors(mSession, "pwa mobile home");
  } finally {
    await mb.close();
  }
}

async function verifyDesktopMultiFormatUploadsAndEdits() {
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 1440, height: 900 },
  });
  const { browser, page } = session;
  try {
    await page.waitForFunction(
      () =>
        document.body.dataset.astroReady === "1" &&
        window.__astroUi?.hasImage === false &&
        window.__astroUi?.uploadState === "idle",
      undefined,
      { timeout: 30000 },
    );
    saveShot(OUT_DIR, "upload_03_empty_studio_desktop.png", await page.screenshot());

    // Corrupt DNG -> centered error recovery card
    await page.evaluate(() => {
      const bad = new File([new Uint8Array([0x49, 0x49, 0x2a, 0x00, 0x08, 0, 0, 0])], "broken.dng");
      const dt = new DataTransfer();
      dt.items.add(bad);
      const canvas = document.getElementById("astro_canvas");
      for (const ev of ["dragenter", "dragover", "drop"]) {
        canvas.dispatchEvent(new DragEvent(ev, { bubbles: true, cancelable: true, dataTransfer: dt }));
      }
    });
    await page.waitForFunction(
      () => window.__astroUi?.uploadState === "error" && window.__astroUi?.uploadError?.length > 0,
      undefined,
      { timeout: 15000 },
    );
    await page.waitForTimeout(250);
    saveShot(OUT_DIR, "upload_04_error_card_desktop.png", await page.screenshot());

    // 1. Large multi-tile 12-bit LJPEG SubIFD DNG
    const largeDng = buildTiled12BitLjpegDng(1024, 768, 128, 128);
    const ljpegObs = await dropAndWaitReady(page, "tiled_12bit_ljpeg.dng", largeDng);
    const loadingTicks = ljpegObs.filter((o) => o.state === "loading");
    const cleanInit = await page.evaluate(() => ({
      enabledCount: window.__astroUi?.enabledCount,
      s5: window.__astroUi?.enabled?.["5"],
      s11: window.__astroUi?.enabled?.["11"],
    }));
    console.log(`tiled_12bit_ljpeg.dng (${(largeDng.length / 1024).toFixed(0)} KB): loadingTicks=${loadingTicks.length}, cleanInit=${JSON.stringify(cleanInit)}`);
    assert(cleanInit.enabledCount === 0 && !cleanInit.s5 && !cleanInit.s11, `Expected Clean Start on upload: ${JSON.stringify(cleanInit)}`);

    const shotDngLoaded = await page.screenshot();
    saveShot(OUT_DIR, "upload_05_dng_ljpeg_loaded.png", shotDngLoaded);
    const vp = await page.evaluate(() => window.__astroUi.rects.viewport);
    const [vx, vy, vw, vh] = vp.map(Math.round);

    await clickRect(page, "sidebar_step_17");
    await clickRect(page, "sidebar_chk_16");
    await clickRect(page, "sidebar_chk_5");
    await page.waitForTimeout(350);
    const shotDngEdited = await page.screenshot();
    saveShot(OUT_DIR, "upload_06_dng_ljpeg_edited.png", shotDngEdited);
    const dngDiff = cropMeanAbsDiff(shotDngLoaded, shotDngEdited, vx + 40, vy + 40, vx + vw - 40, vy + vh - 40);
    console.log("tiled_12bit_ljpeg.dng edit diff:", dngDiff.toFixed(2));
    assert(dngDiff > 2.5, `Expected visible edit diff on tiled_12bit_ljpeg.dng, got ${dngDiff}`);

    // 2. Remaining formats + verify render + toggle GHS step 11 on Step 17
    const pngBuf = await encodeCanvasRaster(page, "image/png");
    const jpgBuf = await encodeCanvasRaster(page, "image/jpeg");
    const webpBuf = await encodeCanvasRaster(page, "image/webp");
    const cases = [
      ["packed_10bit_multistrip.dng", build10BitPackedDng()],
      ["proraw_3ch_linear.dng", build3ChLinearDng()],
      ["synth_rgb.fits", buildFits3Rgb()],
      ["synth_rgb.fits.gz", zlib.gzipSync(buildFits3Rgb())],
      ["synth_float32.xisf", buildFloat32Xisf()],
      ["synth_16bit.tiff", build16BitRgbTiff()],
      ["nightsky.png", pngBuf],
      ["nightsky.jpg", jpgBuf],
      ["nightsky.webp", webpBuf],
    ];

    for (const [name, payload] of cases) {
      await dropAndWaitReady(page, name, payload);
      const shotLoaded = await page.screenshot();
      const top = cropStats(shotLoaded, vx + Math.round(vw * 0.25), vy + Math.round(vh * 0.18), vx + Math.round(vw * 0.75), vy + Math.round(vh * 0.42));
      const bot = cropStats(shotLoaded, vx + Math.round(vw * 0.25), vy + Math.round(vh * 0.58), vx + Math.round(vw * 0.75), vy + Math.round(vh * 0.82));
      assert(
        top.meanR > top.meanB + 12 && bot.meanB > bot.meanR + 12,
        `${name}: expected top-red/bottom-blue quadrant tint, got top=${JSON.stringify(top)} bot=${JSON.stringify(bot)}`,
      );
      await clickRect(page, "sidebar_step_17");
      await page.waitForTimeout(300);
      const shotOff = await page.screenshot();
      await clickRect(page, "sidebar_chk_11");
      await page.waitForTimeout(350);
      const ghsEnabled = await page.evaluate(() => window.__astroUi?.enabled?.["11"]);
      const shotOn = await page.screenshot();
      const editDiff = cropMeanAbsDiff(shotOff, shotOn, vx + 30, vy + 30, vx + vw - 30, vy + vh - 30);
      console.log(`Format ${name}: topR-B=${(top.meanR - top.meanB).toFixed(1)}, botB-R=${(bot.meanB - bot.meanR).toFixed(1)}, ghs=${ghsEnabled}, ghsToggleDiff=${editDiff.toFixed(2)}`);
      assert(ghsEnabled === true && editDiff > 2.5, `${name}: enabling Step 11 GHS did not visibly update canvas (diff=${editDiff})`);
    }
    assertNoRuntimeErrors(session, "desktop multi-format uploads");
  } finally {
    await browser.close();
  }
}

async function verifyMobileDngAndEdits() {
  const session = await launchAstroPage(studioUrl(E2E_URL), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const { browser, page } = session;
  try {
    await page.waitForFunction(
      () =>
        document.body.dataset.astroReady === "1" &&
        window.__astroUi?.hasImage === false &&
        window.__astroUi?.uploadState === "idle",
      undefined,
      { timeout: 30000 },
    );
    saveShot(OUT_DIR, "upload_07_empty_studio_mobile.png", await page.screenshot());

    const deflateDng = buildDeflatePred3FloatDng();
    const emptyRect = await page.evaluate(() => window.__astroUi?.rects?.empty_upload_btn);
    assert(Array.isArray(emptyRect), "Missing mobile empty_upload_btn rect");
    const [chooser] = await Promise.all([
      page.waitForEvent("filechooser", { timeout: 10000 }),
      page.touchscreen.tap(
        emptyRect[0] + emptyRect[2] * 0.5,
        emptyRect[1] + emptyRect[3] * 0.5,
      ),
    ]);
    await chooser.setFiles({
      name: "lightroom_float_pred3.dng",
      mimeType: "image/x-adobe-dng",
      buffer: deflateDng,
    });
    await page.waitForFunction(
      () =>
        window.__astroUi?.hasImage === true &&
        window.__astroUi?.uploadState === "ready" &&
        window.__astroUi?.loadedName === "lightroom_float_pred3.dng",
      undefined,
      { timeout: 30000 },
    );
    await page.waitForTimeout(450);
    const shotBefore = await page.screenshot();

    await tapRect(page, "mobile_tab_steps");
    await page.waitForFunction(
      () =>
        window.__astroUi?.mobileTab === "steps" &&
        Array.isArray(window.__astroUi?.rects?.mobile_step_5) &&
        Array.isArray(window.__astroUi?.rects?.mobile_chk_5),
      undefined,
      { timeout: 8000 },
    );
    await tapRect(page, "mobile_step_5");
    await tapRect(page, "mobile_chk_5");
    for (let guard = 0; guard < 16; guard++) {
      const curStep = await page.evaluate(() => window.__astroUi?.activeStep);
      if (curStep === 11) break;
      await tapRect(page, "mobile_next");
    }
    await page.waitForFunction(
      () => Array.isArray(window.__astroUi?.rects?.mobile_step_toggle),
      undefined,
      { timeout: 5000 },
    );
    await tapRect(page, "mobile_step_toggle");
    await page.waitForFunction(
      () => window.__astroUi?.enabled?.["11"] === true,
      undefined,
      { timeout: 6000 },
    );
    for (let guard = 0; guard < 16; guard++) {
      const curStep = await page.evaluate(() => window.__astroUi?.activeStep);
      if (curStep === 17) break;
      await tapRect(page, "mobile_next");
    }
    assert((await page.evaluate(() => window.__astroUi?.activeStep)) === 17, "Expected mobile_next to reach Step 17");
    await tapRect(page, "mobile_tab_view");
    await page.waitForTimeout(450);
    const shotAfter = await page.screenshot();
    saveShot(OUT_DIR, "upload_08_mobile_dng_edited.png", shotAfter);
    const mobDiff = cropMeanAbsDiff(shotBefore, shotAfter, 20, 120, 370, 720);
    console.log("Mobile Deflate Float32 Predictor=3 DNG edit diff:", mobDiff.toFixed(2));
    assert(mobDiff > 2.5, `Expected visible mobile DNG edit diff, got ${mobDiff}`);
    assertNoRuntimeErrors(session, "mobile dng uploads");
  } finally {
    await browser.close();
  }
}

async function main() {
  console.log("--- 1/3 Verifying PWA Manifest, Service Worker Isolation & Beginner Homepage ---");
  await verifyPwaAndBeginnerHome();

  console.log("--- 2/3 Verifying Desktop Upload-First, Error Recovery, 10 Formats & Edits ---");
  await verifyDesktopMultiFormatUploadsAndEdits();

  console.log("--- 3/3 Verifying Mobile Upload-First, Deflate Float32 DNG & Touch Edits ---");
  await verifyMobileDngAndEdits();

  console.log(`ALL MULTI-FORMAT UPLOAD, PWA & EDIT E2E CHECKS PASSED! Screenshots in ${OUT_DIR}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
