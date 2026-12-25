import { DEFAULT_E2E_URL, assert } from "./helpers.mjs";

const E2E_URL = DEFAULT_E2E_URL;

async function fetchCheck(path, expectedStatus = 200) {
  const url = new URL(path, E2E_URL).toString();
  const res = await fetch(url, { redirect: "manual" });
  assert(
    res.status === expectedStatus,
    `${path}: expected HTTP ${expectedStatus}, got ${res.status}`,
  );
  return res;
}

function extractJsonLdBlocks(html, pagePath) {
  const re = /<script\s+type="application\/ld\+json"[^>]*>([\s\S]*?)<\/script>/gi;
  const blocks = [];
  let m;
  while ((m = re.exec(html)) !== null) {
    try {
      blocks.push(JSON.parse(m[1]));
    } catch (err) {
      throw new Error(`Invalid JSON-LD on ${pagePath}: ${err.message}`);
    }
  }
  assert(blocks.length >= 1, `Expected at least 1 JSON-LD block on ${pagePath}`);
  return blocks;
}

async function main() {
  // 1. Discovery files
  const robots = await fetchCheck("/robots.txt");
  const robotsText = await robots.text();
  assert(robotsText.includes("OAI-SearchBot"), "robots.txt missing OAI-SearchBot");
  assert(robotsText.includes("Sitemap: https://astro.orosant.com/sitemap.xml"), "robots.txt missing sitemap");

  const sitemap = await fetchCheck("/sitemap.xml");
  const sitemapType = sitemap.headers.get("content-type") || "";
  assert(sitemapType.includes("xml"), `sitemap.xml unexpected content-type: ${sitemapType}`);
  const sitemapText = await sitemap.text();
  for (const loc of [
    "https://astro.orosant.com/",
    "https://astro.orosant.com/studio",
    "https://astro.orosant.com/learn",
    "https://astro.orosant.com/tools",
  ]) {
    assert(sitemapText.includes(`<loc>${loc}</loc>`), `sitemap.xml missing ${loc}`);
  }

  const llms = await fetchCheck("/llms.txt");
  const llmsText = await llms.text();
  assert(llmsText.includes("# Astrophoto Studio"), "llms.txt missing title");
  assert(llmsText.includes("Learn astrophotography editing"), "llms.txt missing learning intent");
  assert(llmsText.includes("Not astrology"), "llms.txt missing astrology disambiguation");
  assert(llmsText.includes("Not Astro.build"), "llms.txt missing Astro.build disambiguation");
  assert(llmsText.includes("m51"), "llms.txt missing M51 dataset");

  const llmsFull = await fetchCheck("/llms-full.txt");
  const llmsFullText = await llmsFull.text();
  assert(llmsFullText.includes("Deconvolution") && llmsFullText.includes("Star Removal"), "llms-full.txt missing pipeline details");

  // 2. Redirect /app -> 301
  const appRedir = await fetchCheck("/app", 301);
  console.log("/app 301 Location:", appRedir.headers.get("location"));

  // 3. OG image & CORP header
  const og = await fetchCheck("/assets/og-preview.jpg");
  const ogCorp = og.headers.get("cross-origin-resource-policy") || "";
  assert(ogCorp === "cross-origin", `og-preview.jpg expected CORP cross-origin, got '${ogCorp}'`);
  const ogBuf = new Uint8Array(await og.arrayBuffer());
  assert(ogBuf.length > 10_000 && ogBuf[0] === 0xff && ogBuf[1] === 0xd8, "og-preview.jpg is not a valid JPEG");

  // 4. Studio isolation headers
  const studioRes = await fetchCheck("/studio");
  assert(
    studioRes.headers.get("cross-origin-opener-policy") === "same-origin",
    "missing COOP same-origin on /studio",
  );
  assert(
    studioRes.headers.get("cross-origin-embedder-policy") === "require-corp",
    "missing COEP require-corp on /studio",
  );
  const studioHtml = await studioRes.text();
  extractJsonLdBlocks(studioHtml, "/studio");
  assert(studioHtml.includes("<noscript>"), "/studio missing noscript fallback");
  assert(studioHtml.includes('rel="canonical" href="https://astro.orosant.com/studio"'), "/studio missing canonical");

  // 5. Real FITS.GZ sample assets (gzip magic bytes 0x1f 0x8b and < 4.5 MB)
  for (const slug of ["m51", "veil", "m16"]) {
    const res = await fetchCheck(`/assets/samples/${slug}.fits.gz`);
    const buf = new Uint8Array(await res.arrayBuffer());
    assert(buf[0] === 0x1f && buf[1] === 0x8b, `${slug}.fits.gz missing gzip header`);
    assert(buf.length > 100_000 && buf.length < 4.5 * 1024 * 1024, `${slug}.fits.gz size out of range: ${buf.length}`);
    console.log(`/assets/samples/${slug}.fits.gz OK (${(buf.length / 1048576).toFixed(2)} MB)`);
  }

  // 6. Homepage JSON-LD, canonical, static Step 00 copy, observatory credit
  const homeRes = await fetchCheck("/");
  const homeHtml = await homeRes.text();
  const homeLd = extractJsonLdBlocks(homeHtml, "/");
  const graph = homeLd[0]["@graph"] || [];
  assert(graph.some((n) => n["@type"] === "WebSite"), "homepage JSON-LD missing WebSite");
  assert(graph.some((n) => n["@type"] === "WebApplication"), "homepage JSON-LD missing WebApplication");
  assert(graph.some((n) => n["@type"] === "FAQPage"), "homepage JSON-LD missing FAQPage");
  assert(homeHtml.includes("Learn astrophotography editing"), "homepage missing learning heading");
  assert(homeHtml.includes("Astrophoto Studio"), "homepage missing Astrophoto Studio brand");
  assert(!homeHtml.includes("<title>Astro Studio"), "homepage still uses old Astro Studio title");
  assert(!homeHtml.includes("aggregateRating"), "unexpected fabricated aggregateRating on /");
  assert(homeHtml.includes("target_credit") && homeHtml.includes("Hubble Heritage"), "homepage missing visible HST credit");
  assert(homeHtml.includes("Right out of a camera or telescope"), "homepage missing static Step 00 copy");

  // 7. Learn JSON-LD (WebPage + BreadcrumbList + 12 DefinedTerms) + <search> landmark
  const learnRes = await fetchCheck("/learn");
  const learnHtml = await learnRes.text();
  const learnLd = extractJsonLdBlocks(learnHtml, "/learn");
  const lGraph = learnLd[0]["@graph"] || [];
  assert(lGraph.some((n) => n["@type"] === "WebPage"), "/learn JSON-LD missing WebPage");
  assert(lGraph.some((n) => n["@type"] === "BreadcrumbList"), "/learn JSON-LD missing BreadcrumbList");
  const termSet = lGraph.find((n) => n["@type"] === "DefinedTermSet");
  assert(termSet && Array.isArray(termSet.hasDefinedTerm) && termSet.hasDefinedTerm.length === 12, "/learn JSON-LD expected 12 DefinedTerm entries");
  assert(lGraph.some((n) => n["@type"] === "LearningResource"), "/learn JSON-LD missing LearningResource");
  assert(lGraph.some((n) => n["@type"] === "FAQPage"), "/learn JSON-LD missing FAQPage");
  assert(learnHtml.includes("Learn astrophotography editing"), "/learn missing learning heading");
  assert(learnHtml.includes("<search class=\"glossary-toolbar\""), "/learn missing <search> landmark");

  // 8. Tools page metadata, JSON-LD, and discovery
  const toolsRes = await fetchCheck("/tools");
  const toolsHtml = await toolsRes.text();
  const toolsLd = extractJsonLdBlocks(toolsHtml, "/tools");
  const tGraph = toolsLd[0]["@graph"] || [];
  assert(tGraph.some((n) => n["@type"] === "WebPage"), "/tools JSON-LD missing WebPage");
  assert(tGraph.some((n) => n["@type"] === "BreadcrumbList"), "/tools JSON-LD missing BreadcrumbList");
  const toolsList = tGraph.find((n) => n["@type"] === "ItemList");
  assert(toolsList && Array.isArray(toolsList.itemListElement) && toolsList.itemListElement.length === 3, "/tools JSON-LD expected 3 ItemList entries");
  assert(toolsHtml.includes('rel="canonical" href="https://astro.orosant.com/tools"'), "/tools missing canonical");
  assert(toolsHtml.includes("Planispheres &amp; Star Wheels"), "/tools missing planisphere category heading");
  assert(toolsHtml.includes("/tools.js"), "/tools missing tools renderer script");
  assert(llmsText.includes("https://astro.orosant.com/tools"), "llms.txt missing /tools link");

  console.log("ALL SEO, LLM, AND REAL SAMPLE DISCOVERY CHECKS PASSED");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
