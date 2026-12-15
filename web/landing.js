(() => {
  const TARGETS = {
    rho: {
      before: "/assets/samples/rho_stf.jpg",
      after: "/assets/samples/rho_final.jpg",
      caption: "Rho Ophiuchi Complex — golden Antares dust lanes & purple reflection haze",
      href: "/studio?target=rho",
    },
    m42: {
      before: "/assets/samples/m42_stf.jpg",
      after: "/assets/samples/m42_final.jpg",
      caption: "Orion Nebula (M42) — HDR Trapezium core protection + Hydrogen/Oxygen glow",
      href: "/studio?target=m42",
    },
    m31: {
      before: "/assets/samples/m31_stf.jpg",
      after: "/assets/samples/m31_final.jpg",
      caption: "Andromeda Galaxy (M31) — flattened sky gradient & sharp spiral dust lanes",
      href: "/studio?target=m31",
    },
  };

  function initWipe() {
    const stage = document.getElementById("wipe_stage");
    const beforeWrap = document.getElementById("wipe_before_wrap");
    const divider = document.getElementById("wipe_divider");
    const beforeImg = document.getElementById("wipe_before_img");
    const afterImg = document.getElementById("wipe_after_img");
    const captionEl = document.getElementById("target_caption");
    const openLink = document.getElementById("open_target_link");
    if (!stage || !beforeWrap || !divider) return;

    let pct = 50;
    const setWipe = (next) => {
      pct = Math.max(5, Math.min(95, next));
      beforeWrap.style.clipPath = `inset(0 ${100 - pct}% 0 0)`;
      divider.style.left = `${pct}%`;
      divider.setAttribute("aria-valuenow", String(Math.round(pct)));
    };

    let dragging = false;
    const updateFromClientX = (clientX) => {
      const rect = stage.getBoundingClientRect();
      if (rect.width <= 0) return;
      setWipe(((clientX - rect.left) / rect.width) * 100);
    };

    stage.addEventListener("pointerdown", (e) => {
      dragging = true;
      stage.setPointerCapture?.(e.pointerId);
      updateFromClientX(e.clientX);
    });
    stage.addEventListener("pointermove", (e) => {
      if (dragging) updateFromClientX(e.clientX);
    });
    const endDrag = () => {
      dragging = false;
    };
    stage.addEventListener("pointerup", endDrag);
    stage.addEventListener("pointercancel", endDrag);

    divider.addEventListener("keydown", (e) => {
      if (e.key === "ArrowLeft") setWipe(pct - 5);
      if (e.key === "ArrowRight") setWipe(pct + 5);
    });

    document.querySelectorAll(".target-tab").forEach((btn) => {
      btn.addEventListener("click", () => {
        const key = btn.getAttribute("data-target");
        const meta = key && TARGETS[key];
        if (!meta) return;
        document.querySelectorAll(".target-tab").forEach((b) => b.classList.remove("is-active"));
        btn.classList.add("is-active");
        if (beforeImg) beforeImg.src = meta.before;
        if (afterImg) afterImg.src = meta.after;
        if (captionEl) captionEl.textContent = meta.caption;
        if (openLink) openLink.href = meta.href;
      });
    });

    setWipe(50);
  }

  function initStarfield() {
    const canvas = document.getElementById("starfield_canvas");
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const stars = Array.from({ length: 110 }, (_, idx) => ({
      x: ((idx * 173 + 37) % 1000) / 1000,
      y: ((idx * 317 + 91) % 1000) / 1000,
      r: idx % 7 === 0 ? 1.6 : 0.9,
      phase: idx * 0.7,
      tint: idx % 5 === 0 ? "125,211,252" : idx % 6 === 0 ? "253,186,116" : "226,232,240",
    }));

    const render = (now) => {
      const w = (canvas.width = window.innerWidth);
      const h = (canvas.height = window.innerHeight);
      ctx.clearRect(0, 0, w, h);

      const g1 = ctx.createRadialGradient(w * 0.2, h * 0.15, 0, w * 0.2, h * 0.15, w * 0.55);
      g1.addColorStop(0, "rgba(14, 116, 144, 0.16)");
      g1.addColorStop(1, "rgba(7, 10, 17, 0)");
      ctx.fillStyle = g1;
      ctx.fillRect(0, 0, w, h);

      const g2 = ctx.createRadialGradient(w * 0.85, h * 0.35, 0, w * 0.85, h * 0.35, w * 0.45);
      g2.addColorStop(0, "rgba(139, 92, 246, 0.14)");
      g2.addColorStop(1, "rgba(7, 10, 17, 0)");
      ctx.fillStyle = g2;
      ctx.fillRect(0, 0, w, h);

      const t = now * 0.0012;
      for (const s of stars) {
        const alpha = 0.28 + 0.45 * (0.5 + 0.5 * Math.sin(t + s.phase));
        ctx.fillStyle = `rgba(${s.tint}, ${alpha.toFixed(2)})`;
        ctx.beginPath();
        ctx.arc(s.x * w, s.y * h, s.r, 0, Math.PI * 2);
        ctx.fill();
      }
      requestAnimationFrame(render);
    };
    requestAnimationFrame(render);
  }

  initWipe();
  initStarfield();
})();
