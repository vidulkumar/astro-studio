import test from "node:test";
import assert from "node:assert/strict";
import { TOOL_CATEGORIES } from "../tools-data.js";

test("/tools config contains the Planispheres & Star Wheels category with the three initial resources", () => {
  assert.ok(Array.isArray(TOOL_CATEGORIES) && TOOL_CATEGORIES.length >= 1, "expected at least one category");

  const category = TOOL_CATEGORIES.find((c) => c.id === "planispheres");
  assert.ok(category, "missing planispheres category");
  assert.equal(category.title, "Planispheres & Star Wheels");
  assert.ok(category.description.toLowerCase().includes("latitude"), "category description should mention latitude");
  assert.ok(category.description.toLowerCase().includes("constellations"), "category description should mention constellations");
  assert.equal(category.tools.length, 3, "expected three initial planisphere tools");

  const expected = [
    {
      title: "In-The-Sky.org Planisphere Generator",
      url: "https://in-the-sky.org/planisphere/",
      badge: "Printable PDF/SVG",
    },
    {
      title: "Dominic Ford's Open-Source Planisphere Scripts",
      url: "https://github.com/dcf21/planisphere",
      badge: "Open Source",
    },
    {
      title: "LyraMaker 3D-Printable Planisphere",
      url: "https://lyramaker.com/products/planisphere/",
      badge: "3D Print (STL)",
    },
  ];

  expected.forEach((entry, index) => {
    const tool = category.tools[index];
    assert.equal(tool.title, entry.title, `tool ${index} title`);
    assert.equal(tool.url, entry.url, `tool ${index} url`);
    assert.equal(tool.badge, entry.badge, `tool ${index} badge`);
  });
});

test("/tools config entries have non-empty titles, descriptions, badges, and valid https URLs", () => {
  const categoryIds = new Set();
  const toolIds = new Set();
  const urls = new Set();

  assert.ok(Array.isArray(TOOL_CATEGORIES) && TOOL_CATEGORIES.length > 0, "expected categories");

  for (const category of TOOL_CATEGORIES) {
    assert.equal(typeof category.id, "string");
    assert.match(category.id, /^[a-z0-9]+(?:-[a-z0-9]+)*$/, `invalid category id: ${category.id}`);
    assert.ok(!categoryIds.has(category.id), `duplicate category id: ${category.id}`);
    categoryIds.add(category.id);

    assert.ok(category.title.trim().length > 0, `category ${category.id} missing title`);
    assert.ok(category.kicker.trim().length > 0, `category ${category.id} missing kicker`);
    assert.ok(category.description.trim().length > 20, `category ${category.id} description too short`);
    assert.ok(Array.isArray(category.tools) && category.tools.length > 0, `category ${category.id} has no tools`);

    for (const tool of category.tools) {
      assert.equal(typeof tool.id, "string");
      assert.match(tool.id, /^[a-z0-9]+(?:-[a-z0-9]+)*$/, `invalid tool id: ${tool.id}`);
      assert.ok(!toolIds.has(tool.id), `duplicate tool id: ${tool.id}`);
      toolIds.add(tool.id);

      assert.equal(typeof tool.title, "string");
      assert.ok(tool.title.trim().length > 0, `tool ${tool.id} missing title`);
      assert.equal(typeof tool.summary, "string");
      assert.ok(tool.summary.trim().length > 20, `tool ${tool.id} summary too short`);
      assert.equal(typeof tool.badge, "string");
      assert.ok(tool.badge.trim().length > 0, `tool ${tool.id} missing badge`);

      assert.ok(tool.url.startsWith("https://"), `tool ${tool.id} must use https://, got ${tool.url}`);
      let parsed;
      assert.doesNotThrow(() => {
        parsed = new URL(tool.url);
      }, `tool ${tool.id} has invalid URL: ${tool.url}`);
      assert.equal(parsed.protocol, "https:", `tool ${tool.id} protocol`);
      assert.ok(parsed.hostname.includes("."), `tool ${tool.id} hostname invalid: ${parsed.hostname}`);
      assert.ok(!urls.has(tool.url), `duplicate tool url: ${tool.url}`);
      urls.add(tool.url);
    }
  }
});
