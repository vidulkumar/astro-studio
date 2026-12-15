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

  function recommendFilter(target, sky, cam) {
    if (cam === "mono") {
      if (target === "emission" || (target === "mixed" && sky === "city")) {
        return {
          primary:
            sky === "city"
              ? "3nm Narrowband Set (Hα + OIII + SII / SHO)"
              : "5nm–7nm Mono Narrowband (Hα + OIII + SII)",
          runner: "HaLRGB (Luminance + R/G/B + Hα blend)",
          why: "Monochrome cameras capture narrow emission lines using 100% of pixels with zero Bayer efficiency loss, punching cleanly through city dome and Moonlight.",
          avoid: "Broadband CLS/UHC filters — dedicated LRGB or true narrowband isolates far better on mono sensors.",
          steps: "Step 4 RBF Background -> Step 7 Starless Fork -> Step 13 Adaptive Vibrance -> Step 14 SCNR Green Cast Control.",
        };
      }
      if (target === "reflection" || target === "galaxy") {
        return {
          primary: "Mono LRGB Filter Set (Clean Luminance + RGB)",
          runner: target === "galaxy" ? "LRGB + Optional 7nm Hα for star-forming knots" : "Deep Luminance (L) + RGB",
          why: "Galaxies, spiral dust lanes, and reflection nebulae emit continuous starlight spectra — a wide Luminance channel captures 3x photon throughput for razor-sharp structure.",
          avoid: "Pure SHO narrowband — it strips continuum reflection dust and warps natural galaxy core colors.",
          steps: "Step 4 Thin-Plate RBF -> Step 6 Star White-Reference Calibration -> Step 10 GHS Stretch -> Step 11 CIELAB CLAHE.",
        };
      }
      return {
        primary: "Mono LRGB + 5nm–7nm Hα Filter",
        runner: "Add OIII 5nm next for bi-color / SHO emission nebulae",
        why: "LRGB handles galaxies, clusters, and dust under darker nights while Hα unlocks bright emission nebulae even during half-moon.",
        avoid: "Buying off-brand un-parfocal filters that force big refocus offsets between channels.",
        steps: "Step 4 RBF Background -> Step 6 Color Calibration -> Step 8 Deconvolution -> Step 12 Star Recomposition.",
      };
    }

    // OSC / DSLR / Mirrorless recommendations
    if (target === "emission") {
      return {
        primary:
          sky === "city"
            ? "3nm–5nm Dual-Band Narrowband (Hα 656nm + OIII 501nm)"
            : "5nm–7nm Dual-Band Narrowband (or Tri-Band with Hβ)",
        runner: sky === "dark" ? "Unfiltered / UV-IR Cut + Hα-mod DSLR for natural star colors" : "Tri/Quad-Band Multi-Line",
        why: "Dual-band isolates Hα (656.3nm on red pixels) and OIII (500.7nm on green/blue pixels) simultaneously, rejecting >90% of LED sky glow and Moon scatter.",
        avoid:
          sky === "dark"
            ? "Ultra-narrow 3nm below f/3 optics (use 5–7nm or f/2 pre-shifted to prevent bandpass shift)."
            : "Broadband CLS filters under white LED streetlights — dual-band gives 4–8x stronger nebula SNR.",
        steps: "Step 4 RBF Background -> Step 7 512x512 Starless Fork -> Step 12 Arcsinh Star Merge -> Step 14 SCNR.",
      };
    }

    if (target === "galaxy" || target === "reflection") {
      return {
        primary: "UV/IR Cut (Luminance Only — No Color Cast)",
        runner:
          sky === "city"
            ? "Short broadband subs + Step 4 RBF Extraction (plus UV/IR Cut)"
            : "Stock DSLR built-in filter / dedicated UV/IR Cut on cooled OSC",
        why: "Broadband reflection dust (M45, Iris, Rho Ophiuchi) and galaxies radiate across the whole visible spectrum — any notch filter blocks real target signal and skews hues.",
        avoid: "Dual-Band or UHC/CLS filters on galaxies or brown dust — they attenuate continuum light severely.",
        steps: "Step 4 Auto-Sample RBF Subtraction -> Step 6 Star Color Calibration -> Step 10 GHS Color Preserve -> Step 13 Warm Dust / Blue Reflection Boost.",
      };
    }

    // Mixed / All-rounder OSC
    return {
      primary:
        sky === "city"
          ? "UV/IR Cut (Galaxies) + 5nm–7nm Dual-Band Hα/OIII (Nebulae)"
          : "UV/IR Cut for Broadband + Optional 7nm Dual-Band for Nebulae",
      runner: "Tri-Band Multi-Line for mixed Milky Way emission fields",
      why: "Two simple filters cover 95% of astrophotography: UV/IR Cut keeps natural galaxy/dust/star colors true, while Dual-Band unlocks glowing emission nebulae from light-polluted yards.",
      avoid: "Single 'do-everything' CLS light-pollution glass — modern white LED streetlights pass right through CLS orange/blue gaps.",
      steps: "Step 3 Unlinked STF Inspect -> Step 4 Background Extraction -> Step 6 Color Balance -> Step 15 Spline Curves.",
    };
  }

  function initFilterAdvisor() {
    const shell = document.getElementById("filter_advisor");
    if (!shell) return;
    const state = { target: "emission", sky: "suburban", cam: "osc" };

    const render = () => {
      const rec = recommendFilter(state.target, state.sky, state.cam);
      const primaryEl = document.getElementById("adv_primary");
      const runnerEl = document.getElementById("adv_runner");
      const whyEl = document.getElementById("adv_why");
      const avoidEl = document.getElementById("adv_avoid");
      const stepsEl = document.getElementById("adv_steps");
      if (primaryEl) primaryEl.textContent = rec.primary;
      if (runnerEl) runnerEl.textContent = `Runner-up: ${rec.runner}`;
      if (whyEl) whyEl.textContent = rec.why;
      if (avoidEl) avoidEl.textContent = rec.avoid;
      if (stepsEl) stepsEl.textContent = rec.steps;
    };

    shell.querySelectorAll(".adv-pill").forEach((btn) => {
      btn.addEventListener("click", () => {
        const group = btn.getAttribute("data-adv-group");
        const val = btn.getAttribute("data-adv-val");
        if (!group || !val) return;
        state[group] = val;
        shell
          .querySelectorAll(`.adv-pill[data-adv-group="${group}"]`)
          .forEach((b) => b.classList.remove("is-active"));
        btn.classList.add("is-active");
        render();
      });
    });

    render();
  }

  function initDatasetFilters() {
    const buttons = document.querySelectorAll(".dataset-filter");
    const cards = document.querySelectorAll(".dataset-card");
    if (!buttons.length || !cards.length) return;

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        const filter = btn.getAttribute("data-filter") || "all";
        buttons.forEach((b) => b.classList.remove("is-active"));
        btn.classList.add("is-active");
        cards.forEach((card) => {
          const match = filter === "all" || card.getAttribute("data-cat") === filter;
          card.classList.toggle("is-hidden", !match);
        });
      });
    });
  }

  initWipe();
  initFilterAdvisor();
  initDatasetFilters();
  initStarfield();
})();
