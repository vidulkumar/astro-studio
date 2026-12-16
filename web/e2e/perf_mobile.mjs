// Mobile load-time probe: emulates a mid-range phone (4x CPU throttle + 4G network)
// and measures both cold first visit and warm repeat visit on /studio.
import { chromium } from "playwright-core";
import {
  DEFAULT_E2E_URL,
  assert,
  assertNoRuntimeErrors,
  attachRuntimeTrackers,
  findBrowserExecutable,
  studioUrl,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;
const CPU_THROTTLE = Number(process.env.PERF_CPU_THROTTLE || 4);
const VISIBLE_BUDGET_MS = Number(process.env.PERF_VISIBLE_BUDGET_MS || 25000);
const READY_BUDGET_MS = Number(process.env.PERF_READY_BUDGET_MS || 35000);
const WARM_READY_BUDGET_MS = Number(process.env.PERF_WARM_READY_BUDGET_MS || 15000);

const FOUR_G = {
  offline: false,
  latency: 60,
  downloadThroughput: (9 * 1024 * 1024) / 8,
  uploadThroughput: (3 * 1024 * 1024) / 8,
};

async function measureVisit(page, label, url) {
  const t0 = Date.now();
  await page.goto(url, { waitUntil: "domcontentloaded", timeout: 120000 });
  const tDom = Date.now() - t0;

  await page.waitForFunction(
    () => document.getElementById("loading_overlay")?.style.display === "none",
    undefined,
    { timeout: 180000, polling: 50 },
  );
  const tVisible = Date.now() - t0;

  await page.waitForFunction(() => document.body.dataset.astroReady === "1", undefined, {
    timeout: 180000,
    polling: 100,
  });
  const tReady = Date.now() - t0;

  const wasm = await page.evaluate(() =>
    performance
      .getEntriesByType("resource")
      .filter((e) => e.name.endsWith(".wasm"))
      .map((e) => ({ transfer: e.transferSize, decoded: e.decodedBodySize })),
  );
  return { label, tDom, tVisible, tReady, wasm };
}

async function main() {
  const browser = await chromium.launch({
    executablePath: findBrowserExecutable(),
    headless: true,
    args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
  });
  try {
    const context = await browser.newContext({
      viewport: { width: 390, height: 844 },
      deviceScaleFactor: 1,
      isMobile: true,
      hasTouch: true,
    });
    const page = await context.newPage();
    const tracker = attachRuntimeTrackers(page);

    const cdp = await context.newCDPSession(page);
    await cdp.send("Network.enable");
    await cdp.send("Network.emulateNetworkConditions", FOUR_G);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: CPU_THROTTLE });

    await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
    const cold = await measureVisit(page, "studio-mobile-4g-cold", studioUrl(E2E_URL));

    await cdp.send("Network.setCacheDisabled", { cacheDisabled: false });
    const warm = await measureVisit(page, "studio-mobile-4g-warm", studioUrl(E2E_URL));

    console.log(JSON.stringify({ cold, warm, ...tracker }));
    assertNoRuntimeErrors(tracker, "perf_mobile");
    assert(cold.wasm.length >= 1, "expected WASM resource timing entry on cold mobile /studio load");
    assert(
      cold.tVisible <= VISIBLE_BUDGET_MS,
      `cold studio visible after ${cold.tVisible}ms, budget ${VISIBLE_BUDGET_MS}ms`,
    );
    assert(
      cold.tReady <= READY_BUDGET_MS,
      `cold studio ready after ${cold.tReady}ms, budget ${READY_BUDGET_MS}ms`,
    );
    assert(
      warm.tReady <= WARM_READY_BUDGET_MS,
      `warm studio ready after ${warm.tReady}ms, budget ${WARM_READY_BUDGET_MS}ms`,
    );
    await context.close();
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
