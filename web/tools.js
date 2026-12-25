import { TOOL_CATEGORIES } from "./tools-data.js";

const SVG_NS = "http://www.w3.org/2000/svg";

/**
 * Subtle external-link arrow used on every tool link.
 * @returns {SVGSVGElement}
 */
function createExternalIcon() {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", "icon-arrow tool-ext-icon");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("fill", "none");
  svg.setAttribute("aria-hidden", "true");

  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("d", "M5 11 11 5m0 0H6m5 0v5");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "1.6");
  path.setAttribute("stroke-linecap", "round");
  path.setAttribute("stroke-linejoin", "round");
  svg.append(path);
  return svg;
}

/**
 * Compact source label derived from the URL (not a link itself).
 * @param {string} rawUrl
 * @returns {string}
 */
function formatSourceUrl(rawUrl) {
  try {
    const url = new URL(rawUrl);
    const path = url.pathname === "/" ? "" : url.pathname.replace(/\/$/, "");
    return `${url.hostname.replace(/^www\./, "")}${path}`;
  } catch {
    return rawUrl;
  }
}

/**
 * @param {import("./tools-data.js").ToolResource} tool
 * @returns {HTMLElement}
 */
function createToolCard(tool) {
  const card = document.createElement("article");
  card.className = "playbook-card tool-card";
  card.dataset.toolId = tool.id;

  const top = document.createElement("div");
  top.className = "issue-top";

  const badge = document.createElement("span");
  badge.className = "step-chip tool-badge";
  badge.textContent = tool.badge;
  top.append(badge);

  const heading = document.createElement("h3");
  const link = document.createElement("a");
  link.className = "tool-title-link";
  link.setAttribute("href", tool.url);
  link.setAttribute("target", "_blank");
  link.setAttribute("rel", "noopener noreferrer");
  link.dataset.toolLink = tool.id;

  const linkText = document.createTextNode(tool.title);
  const externalIcon = createExternalIcon();
  const srOnly = document.createElement("span");
  srOnly.className = "sr-only";
  srOnly.textContent = " (opens in a new tab)";
  link.append(linkText, externalIcon, srOnly);
  heading.append(link);

  const summary = document.createElement("p");
  summary.className = "tool-summary";
  summary.textContent = tool.summary;

  const source = document.createElement("span");
  source.className = "tool-url mono-tag";
  source.textContent = formatSourceUrl(tool.url);

  card.append(top, heading, summary, source);
  return card;
}

/**
 * @param {import("./tools-data.js").ToolCategory} category
 * @param {number} index
 * @returns {HTMLElement}
 */
function createCategorySection(category, index) {
  const section = document.createElement("section");
  section.className = `band tools-category${index % 2 === 0 ? " band-alt" : ""}`;
  section.id = category.id;
  section.dataset.category = category.id;
  section.setAttribute("aria-labelledby", `${category.id}_title`);

  const wrap = document.createElement("div");
  wrap.className = "wrap section";

  const head = document.createElement("div");
  head.className = "section-head";

  const kicker = document.createElement("div");
  kicker.className = "section-kicker";
  kicker.textContent = category.kicker;

  const heading = document.createElement("h2");
  heading.id = `${category.id}_title`;
  heading.textContent = category.title;

  const description = document.createElement("p");
  description.textContent = category.description;

  head.append(kicker, heading, description);

  const grid = document.createElement("div");
  grid.className = "playbook-grid tools-grid";
  grid.dataset.toolsGrid = category.id;
  category.tools.forEach((tool) => grid.append(createToolCard(tool)));

  wrap.append(head, grid);
  section.append(wrap);
  return section;
}

function renderTools() {
  const root = document.getElementById("tools_root");
  if (!root) return;

  const fragment = document.createDocumentFragment();
  TOOL_CATEGORIES.forEach((category, index) => {
    fragment.append(createCategorySection(category, index));
  });
  root.replaceChildren(fragment);
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", renderTools);
} else {
  renderTools();
}
