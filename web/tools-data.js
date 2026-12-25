/**
 * Curated astronomy & astrophotography tools rendered on `/tools`.
 *
 * Add a resource to an existing category, or add a whole new category here.
 * The renderer in `tools.js` builds the sections, cards, badges, and external
 * links from this config, so no UI code needs to change when the catalogue grows.
 *
 * @typedef {Object} ToolResource
 * @property {string} id          Stable slug used for DOM ids and test selectors.
 * @property {string} title       Display name of the resource.
 * @property {string} url         Valid `https://` URL opened in a new tab.
 * @property {string} summary     Plain-language description of what it does.
 * @property {string} badge       Short format/type label shown on the card.
 *
 * @typedef {Object} ToolCategory
 * @property {string} id          Stable slug used for the section id.
 * @property {string} kicker      Small monospace label above the heading.
 * @property {string} title       Category heading.
 * @property {string} description Introductory copy for the category.
 * @property {ToolResource[]} tools
 */

/** @type {ToolCategory[]} */
export const TOOL_CATEGORIES = [
  {
    id: "planispheres",
    kicker: "Category 01 · Printable & 3D-printed star charts",
    title: "Planispheres & Star Wheels",
    description:
      "Planispheres are printable rotating star charts tailored to a user's latitude for identifying constellations by date and time. Print a wheel and holder for your own backyard, edit the open-source generator, or output a 3D-printable model — all three options below are free to generate and work for any latitude.",
    tools: [
      {
        id: "in-the-sky-planisphere",
        title: "In-The-Sky.org Planisphere Generator",
        url: "https://in-the-sky.org/planisphere/",
        summary:
          "Ready-to-print paper/cardboard planisphere kits (PDF, SVG, PNG) for latitudes from 80°S to 80°N in 5° steps, complete with star wheel, folded holder, and optional altitude/azimuth grid.",
        badge: "Printable PDF/SVG",
      },
      {
        id: "dominic-ford-planisphere-scripts",
        title: "Dominic Ford's Open-Source Planisphere Scripts",
        url: "https://github.com/dcf21/planisphere",
        summary:
          "The open-source Python and PyCairo scripts behind In-The-Sky.org for generating custom-latitude or restyled planispheres locally or via Docker.",
        badge: "Open Source",
      },
      {
        id: "lyramaker-3d-planisphere",
        title: "LyraMaker 3D-Printable Planisphere",
        url: "https://lyramaker.com/products/planisphere/",
        summary:
          "Browser-based generator that takes your exact latitude, longitude, and timezone to output ready-to-print 3D STL files.",
        badge: "3D Print (STL)",
      },
    ],
  },
];
