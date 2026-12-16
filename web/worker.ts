const ISOLATION_HEADERS: Record<string, string> = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
  "Cross-Origin-Resource-Policy": "same-origin",
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
      ...ISOLATION_HEADERS,
    },
  });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);

    if (url.pathname === "/api/health") {
      console.log(
        JSON.stringify({
          message: "health_check",
          method: request.method,
          path: url.pathname,
        }),
      );
      return jsonResponse({
        status: "ok",
        app: "astro-studio",
        phase: 4,
        version: "0.7.0",
        headers: {
          coop: "same-origin",
          coep: "require-corp",
          corp: "same-origin",
        },
      });
    }

    if (url.pathname === "/app" || url.pathname === "/app/") {
      return Response.redirect(new URL(`/studio${url.search}`, url).toString(), 302);
    }

    if (url.pathname === "/studio" || url.pathname === "/studio/") {
      const studioUrl = new URL("/studio.html", url);
      studioUrl.search = url.search;
      return env.ASSETS.fetch(new Request(studioUrl.toString(), request));
    }

    if (url.pathname === "/learn" || url.pathname === "/learn/") {
      const learnUrl = new URL("/learn.html", url);
      learnUrl.search = url.search;
      return env.ASSETS.fetch(new Request(learnUrl.toString(), request));
    }

    if (url.pathname.startsWith("/api/")) {
      return jsonResponse({ error: "Not found", path: url.pathname }, 404);
    }

    return env.ASSETS.fetch(request);
  },
} satisfies ExportedHandler<Env>;
