(() => {
  const TARGETS = {
    rho: {
      raw: "/assets/samples/rho_raw.jpg",
      stf: "/assets/samples/rho_stf.jpg",
      after: "/assets/samples/rho_final.jpg",
      caption: "Rho Ophiuchi — golden dust clouds and glowing starlight",
      href: "/studio?target=rho",
    },
    m42: {
      raw: "/assets/samples/m42_raw.jpg",
      stf: "/assets/samples/m42_stf.jpg",
      after: "/assets/samples/m42_final.jpg",
      caption: "Orion Nebula (M42) — bright core detail and surrounding hydrogen clouds",
      href: "/studio?target=m42",
    },
    m31: {
      raw: "/assets/samples/m31_raw.jpg",
      stf: "/assets/samples/m31_stf.jpg",
      after: "/assets/samples/m31_final.jpg",
      caption: "Andromeda Galaxy (M31) — flattened sky glow and spiral dust lanes",
      href: "/studio?target=m31",
    },
  };

  const STEPS_0_15 = [
    {
      num: "00",
      img: "/assets/samples/steps/s00.jpg",
      branch: "CHAPTER 1 · OPEN & PREVIEW",
      title: "00. Straight From the Camera",
      desc: "Right out of a camera or telescope, a night-sky photo looks nearly black with only a few bright stars showing. Cameras record real dim light linearly instead of adding phone auto-brightness.",
      why: "A dark raw file is completely healthy—faint galaxies and dust sit safely down in the low numbers.",
      pi: "Blink / SubframeSelector",
      siril: "Histogram View (Linear)",
      ps: "RawTherapee / Camera Raw",
      other: "ASIFitsView / FITS Liberator",
      watch: "Never throw away a dark night-sky photo before seeing it stretched in Step 03.",
      learnUrl: "https://en.wikipedia.org/wiki/Raw_image_format",
      learnLabel: "How camera RAW files work (Wikipedia) ↗",
    },
    {
      num: "01",
      img: "/assets/samples/steps/s01.jpg",
      branch: "CHAPTER 1 · OPEN & PREVIEW",
      title: "01. Turn the Sensor Grid Into Color (Debayer)",
      desc: "Color sensors capture light through a tiny mosaic of red, green, and blue filters. Opening a file weaves those raw grid squares into a smooth color picture.",
      why: "Matching the right 2x2 grid order (like RGGB or BGGR) prevents checkered patterns when zoomed into stars.",
      pi: "Debayer / FormatExplorer",
      siril: "Conversion / Demosaic",
      ps: "Camera Raw Linear Import",
      other: "dnglab / ASTAP",
      watch: "If stars look like tiny gray tiles when zoomed in, switch the Bayer pattern inside Step 01.",
      learnUrl: "https://en.wikipedia.org/wiki/Demosaicing",
      learnLabel: "How color demosaicing works (Wikipedia) ↗",
    },
    {
      num: "02",
      img: "/assets/samples/steps/s02.jpg",
      branch: "CHAPTER 1 · STACKING (COMING NEXT)",
      title: "02. Combine Many Shots Into One (Stacking)",
      desc: "Astrophotographers take dozens of shorter exposures, align the stars, and average them together so real cosmic signal stands out while camera grain and plane trails drop away.",
      why: "Combining frames lifts faint detail without piling up static noise. Single DNG, FITS, XISF, and TIFF photos open directly right now.",
      pi: "WBPP / ImageIntegration",
      siril: "Registration + Stacking",
      ps: "Median Layer Stack",
      other: "DeepSkyStacker / ASTAP",
      watch: "Taking Flat frames before packing up your gear helps remove dust spots and lens corner darkening cleanly.",
      learnUrl: "https://siril.readthedocs.io/en/stable/preprocessing/stacking.html",
      learnLabel: "How frame stacking works (Siril Docs) ↗",
    },
    {
      num: "03",
      img: "/assets/samples/steps/s03.jpg",
      branch: "CHAPTER 1 · OPEN & PREVIEW",
      title: "03. Temporary Night-Vision Preview (Auto-STF)",
      desc: "Boosts contrast on screen only so you can inspect dim gas clouds and background haze right away without altering the underlying pixel numbers.",
      why: "You can clearly inspect sky gradients and color casts before touching any sliders.",
      pi: "ScreenTransferFunction (STF)",
      siril: "AutoStretch Display Mode",
      ps: "Temporary Inspection Levels",
      other: "ASIFitsView Auto Stretch",
      watch: "If you open a bright JPEG or phone photo, press key A to turn STF preview off.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stretching.html",
      learnLabel: "Screen preview vs permanent stretch (Siril Docs) ↗",
    },
    {
      num: "04",
      img: "/assets/samples/steps/s04.jpg",
      branch: "CHAPTER 2 · CLEAN SKY & COLOR",
      title: "04. Remove Streetlight & Side Glow",
      desc: "City lamps, horizon haze, or moonlight paint an uneven wash across the frame. Sampling empty sky around your subject lets Studio model and subtract that slope cleanly.",
      why: "Brightening an uneven sky later turns corners bright orange before faint dust can appear.",
      pi: "DBE / ABE / MultiscaleGradientCorrection",
      siril: "Background Extraction (RBF / Poly)",
      ps: "GradientXTerminator",
      other: "GraXpert Background",
      watch: "Click empty sky edges to add extra samples, or right-click to remove any sample sitting over a bright nebula.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/background.html",
      learnLabel: "Removing light pollution gradients (Siril Docs) ↗",
    },
    {
      num: "05",
      img: "/assets/samples/steps/s05.jpg",
      branch: "CHAPTER 2 · CLEAN SKY & COLOR",
      title: "05. Tighten Soft or Slightly Oval Stars",
      desc: "Measures unsaturated star shapes across the image and pulls mild optical blur or slight tracking drift back into tighter pinpoints.",
      why: "Cleaner, smaller stars open up space so swirling gas clouds and galaxy arms take center stage.",
      pi: "BlurXTerminator / Morphological",
      siril: "PSF Measurement & Resynthesis",
      ps: "Masked Minimum Filter",
      other: "Cosmic Clarity",
      watch: "Use gentle strength on noisy frames—pushing too hard can carve dark rings around bright stars.",
      learnUrl: "https://en.wikipedia.org/wiki/Point_spread_function",
      learnLabel: "Understanding star point-spread profiles (Wikipedia) ↗",
    },
    {
      num: "06",
      img: "/assets/samples/steps/s06.jpg",
      branch: "CHAPTER 2 · CLEAN SKY & COLOR",
      title: "06. Neutralize Sky & Balance Star Colors",
      desc: "Aligns empty sky shadows to neutral charcoal gray and balances white-point gains from natural stars so hydrogen reds and blue dust sit accurately.",
      why: "Fixes green Bayer shifts and warm city casts while pixel math is still linear and undistorted.",
      pi: "BackgroundNeutralization + SPCC",
      siril: "Photometric Color Calibration",
      ps: "Neutral Gray + Color Balance",
      other: "ASTAP Photometric Color",
      watch: "Always balance color before the main Step 10 stretch so color shifts never bake into bright cores.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/colors.html",
      learnLabel: "Calibrating deep-sky color (Siril Docs) ↗",
    },
    {
      num: "07",
      img: "/assets/samples/steps/s07.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "07. Lift Stars Into a Separate Track",
      desc: "Splits the image into two layers: a Starless layer (clouds, dust, galaxies) and a Stars-Only layer, then merges them cleanly again at Step 12.",
      why: "Stretching shy dust independently stops bright stars from blowing up into giant white circles.",
      pi: "StarXTerminator / StarNet2",
      siril: "Star Processing -> StarNet++",
      ps: "StarNet++ Difference Layer",
      other: "StarNet++ v2",
      watch: "Use the Branch View buttons to preview Starless vs Stars Only before moving into Steps 08–11.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stars/starnet.html",
      learnLabel: "Editing starless & stars separately (Siril Docs) ↗",
    },
    {
      num: "08",
      img: "/assets/samples/steps/s08.jpg",
      branch: "CHAPTER 3 · STARLESS BRANCH",
      title: "08. Sharpen Dust & Gas Filaments (Deconvolution)",
      desc: "Gently reverses atmospheric shimmer strictly inside the Starless layer so fine dust veins and core knots read more crisply.",
      why: "Running sharpening on starless data avoids carving dark ringing halos around pinpoint stars.",
      pi: "Deconvolution (RL) / BlurXTerminator",
      siril: "Richardson-Lucy Deconvolution",
      ps: "Smart Sharpen / High Pass",
      other: "Cosmic Clarity",
      watch: "Skip this step (just leave it OFF) if your shot has heavy background grain.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/deconvolution.html",
      learnLabel: "Sharpening nebulae with deconvolution (Siril Docs) ↗",
    },
    {
      num: "09",
      img: "/assets/samples/steps/s09.jpg",
      branch: "CHAPTER 3 · STARLESS BRANCH",
      title: "09. Smooth Grain & Color Blotches (Denoise)",
      desc: "Splits brightness (Luma) from color speckles (Chroma) across 4 to 5 detail scales, wiping away blotchy sky color while guarding sharper dust ridges.",
      why: "Smoothing grain before stretching prevents static from being amplified along with your nebula.",
      pi: "MLT / NoiseXTerminator",
      siril: "Wavelet / GraXpert Denoise",
      ps: "Camera Raw Noise Reduction",
      other: "GraXpert Denoise",
      watch: "Turn on 5-Scale Color Blotch Pass and push Chrominance UV higher on short-exposure or phone photos.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/denoising.html",
      learnLabel: "Denoising without smearing faint detail (Siril Docs) ↗",
    },
    {
      num: "10",
      img: "/assets/samples/steps/s10.jpg",
      branch: "CHAPTER 3 · STARLESS BRANCH",
      title: "10. Permanent Brightness Stretch (GHS)",
      desc: "Applies a smooth hyperbolic stretch tailored for astrophotography—lifting dim clouds out of darkness while holding back bright galaxy or nebula centers.",
      why: "Concentrates contrast right at the histogram Symmetry Point (SP) where faint nebulosity lives.",
      pi: "GeneralizedHyperbolicStretch (GHS)",
      siril: "Generalized Hyperbolic Stretch",
      ps: "Iterative Levels & Curves",
      other: "Statistical Stretch",
      watch: "Leave the sky background dark charcoal (never 0 pure black) so subtle outer dust stays intact.",
      learnUrl: "https://siril.org/tutorials/ghs/",
      learnLabel: "How Generalized Hyperbolic Stretch works (Siril) ↗",
    },
    {
      num: "11",
      img: "/assets/samples/steps/s11.jpg",
      branch: "CHAPTER 3 · STARLESS BRANCH",
      title: "11. Bring Out 3D Dust Depth (Local Contrast)",
      desc: "Increases local contrast inside nebula filaments and bright galaxy cores so layered dark dust lanes pop out with natural depth.",
      why: "After stretching, bright cores can look a bit flat—local contrast separates bright ribs from dark lanes.",
      pi: "LocalHistogramEqualization / HDRMT",
      siril: "CLAHE Local Contrast",
      ps: "Clarity / High-Radius USM",
      other: "Darktable Local Contrast",
      watch: "Keep Blend Amount around 25–45% for an organic look; 100% can make noisy backgrounds feel gritty.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/clahe.html",
      learnLabel: "Local histogram equalization / CLAHE (Siril Docs) ↗",
    },
    {
      num: "12",
      img: "/assets/samples/steps/s12.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "12. Blend Natural Stars Back In",
      desc: "Stretches the saved Stars-Only track with color-safe Arcsinh math so warm orange and crisp blue stars retain natural cores, then blends them over the nebula.",
      why: "Giving stars their own stretch keeps star fields delicate and colorful rather than stark white.",
      pi: "PixelMath: ~(~starless * ~stars)",
      siril: "Star Recomposition",
      ps: "Screen Layer Blend",
      other: "StarNet++ Reblend",
      watch: "Dial down Size Reduction or Opacity slightly in dense Milky Way fields so tiny gas filaments stay clear.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stars.html",
      learnLabel: "Combining starless nebulae & stars (Siril Docs) ↗",
    },
    {
      num: "13",
      img: "/assets/samples/steps/s13.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "13. Gently Lift Colors (Vibrance)",
      desc: "Wakes up muted blues and warm dust while guarding dark shadows so empty sky doesn't pick up rainbow grain.",
      why: "Nebulae blend ruby hydrogen, sapphire reflection dust, and golden starlight—Vibrance brings subtle tones forward.",
      pi: "ColorSaturation / CurvesTransformation",
      siril: "Color Saturation",
      ps: "Vibrance + Hue/Saturation",
      other: "Lightroom Color Grading",
      watch: "Keep 'Protect Dark Sky Shadows' checked so empty space stays neutral gray.",
      learnUrl: "https://en.wikipedia.org/wiki/HSL_and_HSV",
      learnLabel: "HSL saturation vs vibrance (Wikipedia) ↗",
    },
    {
      num: "14",
      img: "/assets/samples/steps/s14.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "14. Trim Residual Green Cast (SCNR)",
      desc: "Cleans away leftover green tint in dark dust or camera noise without dulling bright blue-green Oxygen nebulae.",
      why: "Pure green gas is almost nonexistent in deep-sky photos—cleaning green makes warm browns and clean blues look natural.",
      pi: "SCNR (Green, Average Neutral)",
      siril: "Remove Green Noise",
      ps: "HLVG (Hasta La Vista Green)",
      other: "Green Remove",
      watch: "Leave 'Preserve Lightness' checked on teal emission clouds like Orion or Veil Nebula.",
      learnUrl: "https://pixinsight.com/doc/legacy/LE/21_noise_reduction/scnr/scnr.html",
      learnLabel: "How SCNR green removal works (PixInsight Docs) ↗",
    },
    {
      num: "15",
      img: "/assets/samples/steps/s15.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "15. Final Curves, Crop & Full-Res Export",
      desc: "Shape final contrast with interactive RGB/Luminance curves, crop stacking borders, compare Before vs After with Wipe (W), and export 16-bit TIFF, PNG, XISF, or JPEG.",
      why: "16-bit TIFF or PNG keeps smooth tonal gradients intact for printing or sharing.",
      pi: "CurvesTransformation + DynamicCrop",
      siril: "Curves / Crop / Save",
      ps: "Curves + Crop + Export",
      other: "Darktable / Lightroom",
      watch: "Tap Clipping Overlay (key C) before exporting to make sure bright cores aren't flattened white.",
      learnUrl: "https://en.wikipedia.org/wiki/Curve_(tonality)",
      learnLabel: "Tonal curves & contrast (Wikipedia) ↗",
    },
  ];

  function initWipe() {
    const stage = document.getElementById("wipe_stage");
    const beforeWrap = document.getElementById("wipe_before_wrap");
    const divider = document.getElementById("wipe_divider");
    const beforeImg = document.getElementById("wipe_before_img");
    const afterImg = document.getElementById("wipe_after_img");
    const captionEl = document.getElementById("target_caption");
    const openLink = document.getElementById("open_target_link");
    const beforePill = document.getElementById("wipe_before_pill");
    if (!stage || !beforeWrap || !divider) return;

    let currentTarget = "rho";
    let beforeMode = "raw";
    let pct = 50;

    const refreshImgs = () => {
      const meta = TARGETS[currentTarget];
      if (!meta) return;
      if (beforeImg) beforeImg.src = beforeMode === "raw" ? meta.raw : meta.stf;
      if (afterImg) afterImg.src = meta.after;
      if (captionEl) captionEl.textContent = meta.caption;
      if (openLink) openLink.href = meta.href;
      if (beforePill) {
        beforePill.textContent =
          beforeMode === "raw" ? "00 \u00b7 Raw Camera" : "03 \u00b7 Preview";
      }
    };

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
        if (!key || !TARGETS[key]) return;
        currentTarget = key;
        document.querySelectorAll(".target-tab").forEach((b) => b.classList.remove("is-active"));
        btn.classList.add("is-active");
        refreshImgs();
      });
    });

    document.querySelectorAll(".mode-pill").forEach((btn) => {
      btn.addEventListener("click", () => {
        const mode = btn.getAttribute("data-before-mode");
        if (mode !== "raw" && mode !== "stf") return;
        beforeMode = mode;
        document.querySelectorAll(".mode-pill").forEach((b) => b.classList.remove("is-active"));
        btn.classList.add("is-active");
        refreshImgs();
      });
    });

    refreshImgs();
    setWipe(50);
  }

  function initStepExplorer() {
    const rail = document.getElementById("step_rail");
    if (!rail) return;
    let activeIdx = 0;

    const imgEl = document.getElementById("step_preview_img");
    const tagEl = document.getElementById("step_branch_tag");
    const titleEl = document.getElementById("step_title");
    const descEl = document.getElementById("step_desc");
    const whyEl = document.getElementById("step_why");
    const piEl = document.getElementById("map_pi");
    const sirilEl = document.getElementById("map_siril");
    const psEl = document.getElementById("map_ps");
    const otherEl = document.getElementById("map_other");
    const watchEl = document.getElementById("step_watchout");
    const learnLink = document.getElementById("step_learn_link");
    const prevBtn = document.getElementById("step_prev_btn");
    const nextBtn = document.getElementById("step_next_btn");

    const selectStep = (idx) => {
      activeIdx = Math.max(0, Math.min(STEPS_0_15.length - 1, idx));
      const meta = STEPS_0_15[activeIdx];
      rail.querySelectorAll(".step-num-btn").forEach((btn) => {
        btn.classList.toggle("is-active", Number(btn.getAttribute("data-step")) === activeIdx);
      });
      if (imgEl) imgEl.src = meta.img;
      if (tagEl) tagEl.textContent = meta.branch;
      if (titleEl) titleEl.textContent = meta.title;
      if (descEl) descEl.textContent = meta.desc;
      if (whyEl) {
        whyEl.innerHTML = "";
        const strong = document.createElement("strong");
        strong.textContent = "Why it matters: ";
        whyEl.appendChild(strong);
        whyEl.appendChild(document.createTextNode(meta.why));
      }
      if (piEl) piEl.textContent = meta.pi;
      if (sirilEl) sirilEl.textContent = meta.siril;
      if (psEl) psEl.textContent = meta.ps;
      if (otherEl) otherEl.textContent = meta.other;
      if (watchEl) watchEl.textContent = `Tip: ${meta.watch}`;
      if (learnLink) {
        learnLink.href = meta.learnUrl;
        learnLink.textContent = meta.learnLabel;
      }
    };

    rail.querySelectorAll(".step-num-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        selectStep(Number(btn.getAttribute("data-step") || 0));
      });
    });

    if (prevBtn) {
      prevBtn.addEventListener("click", () => {
        selectStep((activeIdx + STEPS_0_15.length - 1) % STEPS_0_15.length);
      });
    }
    if (nextBtn) {
      nextBtn.addEventListener("click", () => {
        selectStep((activeIdx + 1) % STEPS_0_15.length);
      });
    }

    selectStep(0);
  }

  function initHomeUploadHandoff() {
    const btn = document.getElementById("home_upload_btn");
    const input = document.getElementById("home_upload_input");
    const statusEl = document.getElementById("home_upload_status");
    const box = document.getElementById("home_upload_progress");
    const stageEl = document.getElementById("home_upload_stage");
    const pctEl = document.getElementById("home_upload_pct");
    const fillEl = document.getElementById("home_upload_fill");
    const etaEl = document.getElementById("home_upload_eta");
    if (!btn || !input) return;

    btn.addEventListener("click", () => {
      input.value = "";
      input.click();
    });

    input.addEventListener("change", async () => {
      const file = input.files && input.files[0];
      if (!file) return;
      if (box) box.hidden = false;
      if (statusEl) {
        statusEl.textContent = `Reading ${file.name} locally before opening Studio...`;
      }
      const updateBar = (info) => {
        const pct = Math.max(2, Math.min(100, Number(info.pct || 0)));
        if (pctEl) pctEl.textContent = `${pct}%`;
        if (fillEl) fillEl.style.width = `${pct}%`;
        if (stageEl) {
          stageEl.textContent =
            info.phase === "staging"
              ? `Opening ${file.name} in Studio...`
              : `Reading ${file.name}...`;
        }
        if (etaEl && info.startedAt) {
          const elapsed = Math.max(0.05, (performance.now() - info.startedAt) / 1000);
          const ratio = Math.max(0.04, pct / 100);
          const estTotal = Math.max(elapsed + 0.2, elapsed / ratio);
          const left = Math.max(0.0, estTotal - elapsed);
          etaEl.textContent = `Elapsed ${elapsed.toFixed(1)}s · Expected ~${estTotal.toFixed(1)}s · ~${left.toFixed(1)}s left`;
        }
      };

      try {
        if (window.__astroFiles && typeof window.__astroFiles.stageUpload === "function") {
          await window.__astroFiles.stageUpload(file, updateBar);
          window.location.href = "/studio?upload=1";
          return;
        }
        throw new Error("Local file staging unavailable in this browser.");
      } catch (err) {
        if (box) box.hidden = true;
        if (statusEl) {
          statusEl.textContent = `Could not stage ${file.name}: ${
            err && err.message ? err.message : String(err)
          }`;
        }
      }
    });
  }

  function initPwaInstall() {
    if ("serviceWorker" in navigator) {
      window.addEventListener("load", () => {
        navigator.serviceWorker.register("/sw.js").catch(() => {});
      });
    }

    let deferredPrompt = null;
    const installButtons = Array.from(document.querySelectorAll("[data-install-app]"));
    const modal = document.getElementById("install_modal");
    const closeBtn = document.getElementById("install_modal_close");

    window.addEventListener("beforeinstallprompt", (e) => {
      e.preventDefault();
      deferredPrompt = e;
      installButtons.forEach((b) => {
        b.textContent = "Install Chrome App";
      });
    });

    installButtons.forEach((btn) => {
      btn.addEventListener("click", async () => {
        if (deferredPrompt) {
          deferredPrompt.prompt();
          try {
            await deferredPrompt.userChoice;
          } catch {}
          deferredPrompt = null;
          return;
        }
        if (modal) modal.hidden = false;
      });
    });

    if (closeBtn && modal) {
      closeBtn.addEventListener("click", () => {
        modal.hidden = true;
      });
      modal.addEventListener("click", (e) => {
        if (e.target === modal) modal.hidden = true;
      });
    }
  }

  function initTroubleshootFilters() {
    const buttons = document.querySelectorAll(".issue-filter");
    const cards = document.querySelectorAll(".issue-card");
    if (!buttons.length || !cards.length) return;

    const applyFilter = (cat) => {
      buttons.forEach((b) =>
        b.classList.toggle("is-active", (b.getAttribute("data-issue-cat") || "") === cat),
      );
      cards.forEach((card) => {
        const match =
          cat === "all" ||
          (cat === "popular"
            ? card.getAttribute("data-popular") === "1"
            : card.getAttribute("data-issue-cat") === cat);
        card.classList.toggle("is-hidden", !match);
      });
    };

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        applyFilter(btn.getAttribute("data-issue-cat") || "popular");
      });
    });

    applyFilter("popular");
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
          why: "Monochrome sensors capture emission lines using 100% of photosites with zero Bayer efficiency loss, cutting cleanly through city light and Moonlight.",
          avoid: "Broadband CLS/UHC filters — dedicated LRGB or narrowband isolates far better on mono sensors.",
          steps: "Step 04 RBF Background -> Step 07 Starless Fork -> Step 13 Vibrance -> Step 14 SCNR Green Cast.",
        };
      }
      if (target === "reflection" || target === "galaxy") {
        return {
          primary: "Mono LRGB Filter Set (Clean Luminance + RGB)",
          runner: target === "galaxy" ? "LRGB + Optional 7nm Hα for star-forming knots" : "Deep Luminance (L) + RGB",
          why: "Galaxies, spiral dust lanes, and reflection nebulae emit continuous starlight spectra — a wide Luminance channel captures 3x photon throughput for sharp structure.",
          avoid: "Pure SHO narrowband — it strips continuum reflection dust and warps natural galaxy core colors.",
          steps: "Step 04 Thin-Plate RBF -> Step 06 Star White-Reference Calibration -> Step 10 GHS Stretch -> Step 11 CIELAB CLAHE.",
        };
      }
      return {
        primary: "Mono LRGB + 5nm–7nm Hα Filter",
        runner: "Add OIII 5nm next for bi-color / SHO emission nebulae",
        why: "LRGB handles galaxies, clusters, and dust under darker nights while Hα unlocks bright emission nebulae even during half-moon.",
        avoid: "Un-parfocal off-brand filters that force large refocus offsets between channels.",
        steps: "Step 04 RBF Background -> Step 06 Color Calibration -> Step 08 Deconvolution -> Step 12 Star Recomposition.",
      };
    }

    if (target === "emission") {
      return {
        primary:
          sky === "city"
            ? "3nm–5nm Dual-Band Narrowband (Hα 656nm + OIII 501nm)"
            : "5nm–7nm Dual-Band Narrowband (or Tri-Band with Hβ)",
        runner: sky === "dark" ? "Unfiltered / UV-IR Cut + Hα-mod DSLR for natural star colors" : "Tri/Quad-Band Multi-Line",
        why: "Dual-band isolates Hα (656.3nm on red pixels) and OIII (500.7nm on green/blue pixels) simultaneously, rejecting >90% of LED sky glow.",
        avoid:
          sky === "dark"
            ? "Ultra-narrow 3nm below f/3 optics (use 5–7nm or f/2 pre-shifted to prevent bandpass shift)."
            : "Broadband CLS filters under white LED streetlights — dual-band gives 4–8x stronger nebula SNR.",
        steps: "Step 04 RBF Background -> Step 07 512x512 Starless Fork -> Step 12 Arcsinh Star Merge -> Step 14 SCNR.",
      };
    }

    if (target === "galaxy" || target === "reflection") {
      return {
        primary: "UV/IR Cut (Luminance Only — No Color Cast)",
        runner:
          sky === "city"
            ? "Short broadband subs + Step 04 RBF Extraction (plus UV/IR Cut)"
            : "Stock DSLR built-in filter / dedicated UV/IR Cut on cooled OSC",
        why: "Broadband reflection dust (M45, Iris, Rho Ophiuchi) and galaxies radiate across the whole visible spectrum — notch filters block real dust signal and skew hues.",
        avoid: "Dual-Band or UHC/CLS filters on galaxies or brown dust — they attenuate continuum light severely.",
        steps: "Step 04 Auto-Sample RBF Subtraction -> Step 06 Star Color Calibration -> Step 10 GHS Stretch -> Step 13 Warm Dust / Blue Reflection Boost.",
      };
    }

    return {
      primary:
        sky === "city"
          ? "UV/IR Cut (Galaxies) + 5nm–7nm Dual-Band Hα/OIII (Nebulae)"
          : "UV/IR Cut for Broadband + Optional 7nm Dual-Band for Nebulae",
      runner: "Tri-Band Multi-Line for mixed Milky Way emission fields",
      why: "Two dedicated filters cover 95% of astrophotography: UV/IR Cut keeps natural galaxy and dust colors true, while Dual-Band unlocks emission nebulae from bright skies.",
      avoid: "Single 'do-everything' CLS light-pollution glass — modern white LED streetlights pass right through CLS orange/blue gaps.",
      steps: "Step 03 Unlinked STF Inspect -> Step 04 Background Extraction -> Step 06 Color Balance -> Step 15 Spline Curves.",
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
  initStepExplorer();
  initHomeUploadHandoff();
  initPwaInstall();
  initTroubleshootFilters();
  initFilterAdvisor();
  initDatasetFilters();
})();
