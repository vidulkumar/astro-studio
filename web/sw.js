const CACHE_NAME = "astrophoto-studio-v7";
const PRECACHE_URLS = [
  "/",
  "/learn",
  "/tools",
  "/studio",
  "/landing.css",
  "/landing.js",
  "/tools-data.js",
  "/tools.js",
  "/file_bridge.js",
  "/opfs.js",
  "/ai_onnx.js",
  "/manifest.webmanifest",
  "/assets/icons/icon-192.png",
  "/assets/icons/icon-512.png",
];

function isCacheableResponse(res) {
  return Boolean(res && res.ok && res.status === 200 && !res.redirected);
}

function ensureIsolationHeaders(response) {
  if (!response || response.type === "opaque") return response;
  const headers = new Headers(response.headers);
  headers.set("Cross-Origin-Opener-Policy", "same-origin");
  headers.set("Cross-Origin-Embedder-Policy", "require-corp");
  headers.set("Cross-Origin-Resource-Policy", "same-origin");
  return new Response(response.body, {
    status: response.status,
    statusText: response.statusText,
    headers,
  });
}

self.addEventListener("install", (event) => {
  self.skipWaiting();
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) =>
      Promise.allSettled(
        PRECACHE_URLS.map((url) =>
          fetch(url).then((res) => {
            if (isCacheableResponse(res)) return cache.put(url, res);
          }),
        ),
      ),
    ),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys.filter((k) => k !== CACHE_NAME).map((k) => caches.delete(k)),
        ),
      )
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (
    url.pathname.startsWith("/api/") ||
    url.pathname === "/sw.js" ||
    url.pathname === "/robots.txt" ||
    url.pathname === "/sitemap.xml" ||
    url.pathname === "/llms.txt" ||
    url.pathname === "/llms-full.txt"
  ) {
    return;
  }

  // Cache-first for immutable content-hashed WASM and glue assets.
  if (/^\/astro-web-.*\.(wasm|js)$/.test(url.pathname)) {
    event.respondWith(
      caches.open(CACHE_NAME).then(async (cache) => {
        const hit = await cache.match(req);
        if (hit) return ensureIsolationHeaders(hit);
        const net = await fetch(req);
        if (isCacheableResponse(net)) {
          const extMatch = url.pathname.match(/\.(\w+)$/);
          const ext = extMatch ? extMatch[1] : "";
          const keys = await cache.keys();
          await Promise.all(
            keys
              .filter((k) => {
                const kp = new URL(k.url).pathname;
                return kp !== url.pathname && /^\/astro-web-.*\.(wasm|js)$/.test(kp) && kp.endsWith("." + ext);
              })
              .map((k) => cache.delete(k)),
          );
          await cache.put(req, net.clone());
        }
        return ensureIsolationHeaders(net);
      }),
    );
    return;
  }

  // Network-first with cache fallback for HTML navigations & app shell scripts.
  if (
    req.mode === "navigate" ||
    url.pathname === "/" ||
    url.pathname === "/learn" ||
    url.pathname === "/learn.html" ||
    url.pathname === "/tools" ||
    url.pathname === "/tools.html" ||
    url.pathname === "/studio" ||
    url.pathname === "/studio.html" ||
    /\.(html|js|css|webmanifest)$/.test(url.pathname)
  ) {
    event.respondWith(
      caches.open(CACHE_NAME).then(async (cache) => {
        try {
          const net = await fetch(req);
          if (isCacheableResponse(net)) {
            cache.put(req, net.clone());
          }
          return ensureIsolationHeaders(net);
        } catch {
          const fallback =
            (await cache.match(req)) ||
            (url.pathname.startsWith("/studio")
              ? await cache.match("/studio")
              : await cache.match("/"));
          return fallback
            ? ensureIsolationHeaders(fallback)
            : new Response("Offline", { status: 503 });
        }
      }),
    );
    return;
  }

  // Stale-while-revalidate for sample images and icons.
  if (url.pathname.startsWith("/assets/")) {
    event.respondWith(
      caches.open(CACHE_NAME).then(async (cache) => {
        const hit = await cache.match(req);
        const networkPromise = fetch(req)
          .then((net) => {
            if (isCacheableResponse(net)) cache.put(req, net.clone());
            return net;
          })
          .catch(() => null);
        if (hit) return ensureIsolationHeaders(hit);
        const net = await networkPromise;
        return net
          ? ensureIsolationHeaders(net)
          : new Response("Asset unavailable offline", { status: 503 });
      }),
    );
  }
});
