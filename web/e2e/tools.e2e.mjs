import {
  DEFAULT_E2E_URL,
  assert,
  assertNoRuntimeErrors,
  launchAstroPage,
} from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;

const EXPECTED_TOOLS = [
  {
    id: "in-the-sky-planisphere",
    title: "In-The-Sky.org Planisphere Generator",
    href: "https://in-the-sky.org/planisphere/",
    badge: "Printable PDF/SVG",
  },
  {
    id: "dominic-ford-planisphere-scripts",
    title: "Dominic Ford's Open-Source Planisphere Scripts",
    href: "https://github.com/dcf21/planisphere",
    badge: "Open Source",
  },
  {
    id: "lyramaker-3d-planisphere",
    title: "LyraMaker 3D-Printable Planisphere",
    href: "https://lyramaker.com/products/planisphere/",
    badge: "3D Print (STL)",
  },
];

async function verifyToolsPage() {
  const session = await launchAstroPage(new URL("/tools", E2E_URL).toString(), {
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
    assert(wasmRequests.length === 0, `expected 0 .wasm requests on /tools, got ${wasmRequests.length}`);

    await page.waitForFunction(
      (count) => document.querySelectorAll("#tools_root .tool-card").length === count,
      EXPECTED_TOOLS.length,
      { timeout: 10000 },
    );

    // 1. Page metadata and heading
    const title = await page.title();
    assert(title.includes("Astronomy") && title.includes("Tools"), `unexpected /tools title: ${title}`);
    const metaDescription = await page.getAttribute('meta[name="description"]', "content");
    assert(
      metaDescription && metaDescription.toLowerCase().includes("planisphere"),
      `/tools meta description missing planisphere info: ${metaDescription}`,
    );
    const canonical = await page.getAttribute('link[rel="canonical"]', "href");
    assert(canonical === "https://astro.orosant.com/tools", `/tools canonical mismatch: ${canonical}`);

    const h1 = (await page.locator("main h1").textContent())?.trim() || "";
    assert(h1.length > 10, `/tools missing h1 heading, got '${h1}'`);

    // 2. Category section and description
    const categoryHeading = (await page.locator("#planispheres #planispheres_title").textContent())?.trim();
    assert(
      categoryHeading === "Planispheres & Star Wheels",
      `expected planisphere category heading, got '${categoryHeading}'`,
    );
    const categoryDescription = (await page.locator("#planispheres .section-head p").textContent())?.trim() || "";
    assert(
      categoryDescription.toLowerCase().includes("latitude") &&
        categoryDescription.toLowerCase().includes("constellations"),
      `category description should explain latitude and constellations: ${categoryDescription}`,
    );

    // 3. All three cards render with expected titles and badges
    const cards = await page.evaluate(() =>
      Array.from(document.querySelectorAll("#tools_root .tool-card")).map((card) => ({
        id: card.getAttribute("data-tool-id") || "",
        title: card.querySelector("h3")?.textContent?.trim() || "",
        badge: card.querySelector(".tool-badge")?.textContent?.trim() || "",
        summary: card.querySelector(".tool-summary")?.textContent?.trim() || "",
      })),
    );
    assert(cards.length === EXPECTED_TOOLS.length, `expected ${EXPECTED_TOOLS.length} tool cards, got ${cards.length}`);
    for (const expected of EXPECTED_TOOLS) {
      const card = cards.find((c) => c.id === expected.id);
      assert(card, `missing tool card ${expected.id}`);
      assert(card.title.includes(expected.title), `card ${expected.id} title mismatch: ${card.title}`);
      assert(card.badge === expected.badge, `card ${expected.id} badge mismatch: ${card.badge}`);
      assert(card.summary.length > 20, `card ${expected.id} summary missing`);
    }

    // 4. Link integrity and security for every external link
    const links = await page.evaluate(() =>
      Array.from(document.querySelectorAll("#tools_root .tool-card a[target]")).map((a) => ({
        cardId: a.closest(".tool-card")?.getAttribute("data-tool-id") || "",
        href: a.getAttribute("href") || "",
        target: a.getAttribute("target") || "",
        rel: a.getAttribute("rel") || "",
        hasIndicator: Boolean(a.querySelector(".tool-ext-icon")),
        indicatorAriaHidden: a.querySelector(".tool-ext-icon")?.getAttribute("aria-hidden") || "",
        srOnly: a.querySelector(".sr-only")?.textContent?.trim() || "",
      })),
    );
    assert(links.length === EXPECTED_TOOLS.length, `expected ${EXPECTED_TOOLS.length} tool links, got ${links.length}`);
    for (const expected of EXPECTED_TOOLS) {
      const link = links.find((l) => l.cardId === expected.id);
      assert(link, `missing link for tool ${expected.id}`);
      assert(link.href === expected.href, `tool ${expected.id} href mismatch: ${link.href}`);
      assert(link.target === "_blank", `tool ${expected.id} must use target=_blank, got '${link.target}'`);
      assert(
        link.rel === "noopener noreferrer",
        `tool ${expected.id} must use rel="noopener noreferrer", got '${link.rel}'`,
      );
      assert(link.hasIndicator, `tool ${expected.id} missing external-link visual indicator`);
      assert(link.indicatorAriaHidden === "true", `tool ${expected.id} indicator should be aria-hidden`);
      assert(
        link.srOnly.includes("opens in a new tab"),
        `tool ${expected.id} missing screen-reader new-tab hint`,
      );
    }

    // Catch any other external anchors on the page that forgot safe attributes.
    const allExternal = await page.evaluate(() =>
      Array.from(document.querySelectorAll('a[href^="http://"], a[href^="https://"]')).map((a) => ({
        href: a.getAttribute("href") || "",
        target: a.getAttribute("target") || "",
        rel: a.getAttribute("rel") || "",
      })),
    );
    for (const link of allExternal) {
      assert(link.href.startsWith("https://"), `external link must use https: ${link.href}`);
      assert(link.target === "_blank", `external link must use target=_blank: ${link.href}`);
      assert(
        link.rel.split(/\s+/).includes("noopener") && link.rel.split(/\s+/).includes("noreferrer"),
        `external link missing noopener noreferrer: ${link.href}`,
      );
    }

    // 5. Navigation from the homepage reaches /tools and marks the active nav item.
    await page.goto(new URL("/", E2E_URL).toString(), { waitUntil: "networkidle" });
    const navLink = page.locator('.nav-links a[href="/tools"]');
    assert((await navLink.count()) === 1, "homepage primary nav missing /tools link");
    assert(await navLink.isVisible(), "homepage /tools nav link is not visible");
    await Promise.all([
      page.waitForURL("**/tools", { timeout: 15000 }),
      navLink.click(),
    ]);
    await page.waitForFunction(
      (count) => document.querySelectorAll("#tools_root .tool-card").length === count,
      EXPECTED_TOOLS.length,
      { timeout: 10000 },
    );
    const activeNav = await page.evaluate(() => {
      const link = document.querySelector('.nav-links a[href="/tools"]');
      return {
        ariaCurrent: link?.getAttribute("aria-current") || "",
        className: link?.className || "",
      };
    });
    assert(activeNav.ariaCurrent === "page", `/tools nav link missing aria-current=page: ${JSON.stringify(activeNav)}`);
    assert(activeNav.className.split(/\s+/).includes("is-current"), "/tools nav link missing is-current class");
    assert(wasmRequests.length === 0, `unexpected .wasm request during /tools navigation: ${wasmRequests.join(", ")}`);

    assertNoRuntimeErrors(session, "tools desktop");
  } finally {
    await browser.close();
  }
}

async function verifyToolsMobile() {
  const session = await launchAstroPage(new URL("/tools", E2E_URL).toString(), {
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    waitForWasm: false,
  });
  const { browser, page } = session;

  try {
    await page.waitForFunction(
      (count) => document.querySelectorAll("#tools_root .tool-card").length === count,
      EXPECTED_TOOLS.length,
      { timeout: 10000 },
    );
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert(overflow <= 2, `mobile /tools overflow: ${overflow}px`);

    const mobileLink = await page.locator('.mobile-nav-drawer a[href="/tools"]').count();
    assert(mobileLink === 1, "mobile drawer missing /tools link");
    const cards = await page.locator("#tools_root .tool-card").count();
    assert(cards === EXPECTED_TOOLS.length, `mobile /tools expected ${EXPECTED_TOOLS.length} cards, got ${cards}`);

    assertNoRuntimeErrors(session, "tools mobile");
  } finally {
    await browser.close();
  }
}

async function main() {
  await verifyToolsPage();
  await verifyToolsMobile();
  console.log("ALL /TOOLS ROUTE, LINK INTEGRITY, AND NAVIGATION CHECKS PASSED");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
