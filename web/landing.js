(() => {
  const TARGETS = {
    rho: {
      raw: "/assets/samples/rho_raw.jpg",
      stf: "/assets/samples/rho_stf.jpg",
      after: "/assets/samples/rho_final.jpg",
      caption: "Rho Ophiuchi Complex — golden Antares dust lanes & purple reflection haze",
      href: "/studio?target=rho",
    },
    m42: {
      raw: "/assets/samples/m42_raw.jpg",
      stf: "/assets/samples/m42_stf.jpg",
      after: "/assets/samples/m42_final.jpg",
      caption: "Orion Nebula (M42) — HDR Trapezium core protection + Hydrogen/Oxygen glow",
      href: "/studio?target=m42",
    },
    m31: {
      raw: "/assets/samples/m31_raw.jpg",
      stf: "/assets/samples/m31_stf.jpg",
      after: "/assets/samples/m31_final.jpg",
      caption: "Andromeda Galaxy (M31) — flattened sky gradient & sharp spiral dust lanes",
      href: "/studio?target=m31",
    },
  };

  const STEPS_0_15 = [
    {
      num: "00",
      img: "/assets/samples/steps/s00.jpg",
      branch: "CHAPTER 1 · PREPARE",
      title: "00. Straight From Your Camera",
      desc: "Right out of a telescope or camera sensor, a space photo looks almost pitch black with only a few bright white dots. Camera sensors record real light linearly without adding fake phone brightness.",
      why: "A dark raw file is normal and healthy! Faint galaxies and glowing gas clouds sit safely near the bottom of the numbers, waiting to be revealed gently.",
      pi: "Blink / SubframeSelector",
      siril: "Histogram View (Linear)",
      ps: "RawTherapee / Camera Raw",
      other: "ASIFitsView / FITS Liberator",
      watch: "Never delete a night-sky photo just because it looks blank before Step 03 preview turns on.",
      learnUrl: "https://en.wikipedia.org/wiki/Raw_image_format",
      learnLabel: "Learn how camera RAW files store light (Wikipedia) ↗",
    },
    {
      num: "01",
      img: "/assets/samples/steps/s01.jpg",
      branch: "CHAPTER 1 · PREPARE",
      title: "01. Turn Sensor Grid Into Color (Debayer)",
      desc: "Color camera chips have tiny red, green, and blue filters laid over pixels in a checkerboard. This step reads your file (DNG, FITS, XISF, TIFF, PNG, JPEG) and weaves those separate squares into smooth full color.",
      why: "Matching the right checkerboard order (like RGGB or BGGR) gives true colors and keeps zoomed stars free of tiny grid artifacts.",
      pi: "Debayer / FormatExplorer",
      siril: "Conversion / Demosaic",
      ps: "Camera Raw Linear Import",
      other: "dnglab / ASTAP",
      watch: "If stars look like tiny checkerboards when zoomed in, switch the Bayer pattern inside Step 01 in Studio.",
      learnUrl: "https://en.wikipedia.org/wiki/Demosaicing",
      learnLabel: "How color checkerboard decoding works (Wikipedia) ↗",
    },
    {
      num: "02",
      img: "/assets/samples/steps/s02.jpg",
      branch: "CHAPTER 1 · PREPARE (STACKING)",
      title: "02. Combine Multiple Shots (Stacking)",
      desc: "Instead of one shaky shot, astrophotographers take dozens of photos, align the stars on top of each other, and average them so real cosmic clouds grow stronger while airplane trails and random grain fade out.",
      why: "Combining many photos multiplies detail without multiplying static. (Multi-frame stacking arrives next; single DNG/FITS/TIFF files open immediately.)",
      pi: "WBPP / ImageIntegration",
      siril: "Registration + Winsorized Stacking",
      ps: "Median Layer Stack (limited)",
      other: "DeepSkyStacker / ASTAP",
      watch: "Also shoot calibration Flats before packing up your gear so dust specks and dark corners divide away cleanly.",
      learnUrl: "https://siril.readthedocs.io/en/stable/preprocessing/stacking.html",
      learnLabel: "How alignment & photo stacking work (Siril Docs) ↗",
    },
    {
      num: "03",
      img: "/assets/samples/steps/s03.jpg",
      branch: "CHAPTER 1 · SAFE PREVIEW",
      title: "03. Bright Preview Screen (Auto-Stretch / STF)",
      desc: "Turns on temporary night-vision brightness on your screen so you can inspect faint gas clouds and hidden sky glow right away — without changing any underlying pixel data.",
      why: "You can inspect what needs fixing (gradients, green tints, focus) while keeping the math clean and linear underneath.",
      pi: "ScreenTransferFunction (STF)",
      siril: "AutoStretch Display Mode",
      ps: "Temporary Inspection Adjustment",
      other: "ASIFitsView Auto Stretch",
      watch: "If you upload a phone JPEG/PNG that already looks bright, press key A to turn STF preview off.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stretching.html",
      learnLabel: "Preview brightness vs permanent stretch (Siril Docs) ↗",
    },
    {
      num: "04",
      img: "/assets/samples/steps/s04.jpg",
      branch: "CHAPTER 2 · CLEAN UP",
      title: "04. Remove Streetlight & Moonlight Glow",
      desc: "City lights, haze, or a bright Moon paint an uneven orange or gray wash across the frame. This tool samples dark sky spots around your subject and gently subtracts that uneven glow.",
      why: "If you leave sky glow in, brightening the photo later turns corners bright orange or gray before faint dust appears.",
      pi: "DBE / ABE / MultiscaleGradientCorrection",
      siril: "Background Extraction (RBF / Poly)",
      ps: "GradientXTerminator / Blurred Subtract",
      other: "GraXpert Background",
      watch: "Make sure sample circles stay off the nebula or galaxy itself — right-click any misplaced circle in Studio to delete it.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/background.html",
      learnLabel: "How sky gradient removal works (Siril Docs) ↗",
    },
    {
      num: "05",
      img: "/assets/samples/steps/s05.jpg",
      branch: "CHAPTER 2 · CLEAN UP",
      title: "05. Tighten Soft or Slightly Oval Stars",
      desc: "Measures dozens of stars across your frame and gently pulls back mild blur or slight mount drift so stars look round and crisp — without altering nebulae or galaxies behind them.",
      why: "Tighter stars leave more breathing room for faint swirling dust and crisp spiral arms.",
      pi: "BlurXTerminator (Correct Only) / Morphological",
      siril: "PSF Measurement & Resynthesis",
      ps: "Masked Minimum Filter",
      other: "Cosmic Clarity",
      watch: "Use gentle strength — pushing star shrinking too hard on noisy shots can carve dark rings around bright stars.",
      learnUrl: "https://en.wikipedia.org/wiki/Point_spread_function",
      learnLabel: "Understanding star focus & PSF shape (Wikipedia) ↗",
    },
    {
      num: "06",
      img: "/assets/samples/steps/s06.jpg",
      branch: "CHAPTER 2 · CLEAN UP",
      title: "06. Fix Unnatural Sky Colors (Color Balance)",
      desc: "Neutralizes empty dark space to balanced dark gray and aligns white-point gains using real stars in the image so red hydrogen, blue dust, and golden stars show up naturally.",
      why: "Color cameras carry twice as many green pixels as red or blue ones, giving almost every raw night-sky file a heavy green tint until balanced.",
      pi: "BackgroundNeutralization + SPCC",
      siril: "Photometric Color Calibration (PCC)",
      ps: "Gray Eyedropper / Color Balance",
      other: "ASTAP Photometric Color",
      watch: "Balance color BEFORE final stretching (Step 10) so color shifts never bake into bright nebula cores.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/colors.html",
      learnLabel: "Color balancing astrophotography (Siril Docs) ↗",
    },
    {
      num: "07",
      img: "/assets/samples/steps/s07.jpg",
      branch: "CHAPTER 3 · DETAILS (FORK)",
      title: "07. Temporarily Lift Stars Out of the Photo",
      desc: "Splits your image into two working layers: one with ONLY glowing clouds and galaxies (Starless), and one with ONLY your stars (Stars Only). Step 12 blends the exact stars right back later.",
      why: "Separating stars lets you brighten shy faint dust boldly without blooming tiny stars into oversized white circles.",
      pi: "StarXTerminator / StarNet2",
      siril: "Star Processing -> StarNet++",
      ps: "StarNet++ Difference Layer",
      other: "StarNet++ v2",
      watch: "Switch preview between Original, Starless, and Stars Only in Studio to make sure faint stars separated cleanly.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stars/starnet.html",
      learnLabel: "Working starless with StarNet (Siril Docs) ↗",
    },
    {
      num: "08",
      img: "/assets/samples/steps/s08.jpg",
      branch: "STARLESS BRANCH · DETAILS",
      title: "08. Sharpen Blurry Gas & Dust (Deconvolution)",
      desc: "Undoes gentle blur caused by shimmering night air exclusively inside the starless cloud layer, helping fine dark dust lanes and pillars stand out clearly.",
      why: "Sharpening only after stars are set aside prevents harsh dark halo rings from forming around pinpoint stars.",
      pi: "Deconvolution (RL) / BlurXTerminator",
      siril: "Richardson-Lucy Deconvolution",
      ps: "Smart Sharpen / High Pass",
      other: "GraXpert / Cosmic Clarity",
      watch: "If background grain starts looking wormy, lower Iterations or increase Dering SNR protection.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/deconvolution.html",
      learnLabel: "Sharpening faint details with Deconvolution (Siril Docs) ↗",
    },
    {
      num: "09",
      img: "/assets/samples/steps/s09.jpg",
      branch: "STARLESS BRANCH · DETAILS",
      title: "09. Smooth Grain & Color Blotches (Denoise)",
      desc: "Tames static grain and purple/green background speckles across four detail scales, smoothing noisy sky color separately from delicate sharp dust edges.",
      why: "Brightening very dim space clouds in Step 10 amplifies background grain too — gentle smoothing beforehand keeps empty space silky clean.",
      pi: "MultiscaleLinearTransform / NoiseXTerminator",
      siril: "Wavelet / GraXpert Noise Reduction",
      ps: "Camera Raw Luminance & Color NR",
      other: "GraXpert Denoise",
      watch: "Keep Color smoothing (Chrominance UV) slightly stronger than detail smoothing (Luminance Y) so fine clouds stay crisp.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/denoising.html",
      learnLabel: "Noise reduction without blurring clouds (Siril Docs) ↗",
    },
    {
      num: "10",
      img: "/assets/samples/steps/s10.jpg",
      branch: "STARLESS BRANCH · BRIGHTNESS",
      title: "10. Permanently Reveal Your Image (GHS Stretch)",
      desc: "Replaces the temporary preview with a gentle real brightness stretch built for astrophotography — lifting shy nebulosity out of darkness while holding back bright galaxy/nebula cores from blowing out.",
      why: "Normal brightness sliders quickly clip bright centers solid white; Generalized Hyperbolic Stretch concentrates contrast right where faint dust lives.",
      pi: "GeneralizedHyperbolicStretch (GHS)",
      siril: "Generalized Hyperbolic Stretch (GHS)",
      ps: "Iterative Levels & Curves",
      other: "Seti Astro Statistical Stretch",
      watch: "Leave dark background slightly dark gray (above 0) so wispy outer dust doesn't get chopped off black.",
      learnUrl: "https://siril.org/tutorials/ghs/",
      learnLabel: "Beginner tutorial to Hyperbolic Stretching (Siril) ↗",
    },
    {
      num: "11",
      img: "/assets/samples/steps/s11.jpg",
      branch: "STARLESS BRANCH · CONTRAST",
      title: "11. Bring Out 3D Ribs & Dust Contrast (CLAHE)",
      desc: "Enhances local brightness differences inside glowing clouds and spiral galaxy cores so overlapping filaments and dark dust veins gain crisp 3D depth without altering hue.",
      why: "After a big stretch, nebulae can look flat or milky — local contrast separates bright ridges from dark lanes.",
      pi: "LocalHistogramEqualization / HDRMT",
      siril: "CLAHE Local Contrast",
      ps: "Clarity / High-Radius USM",
      other: "Darktable Local Contrast",
      watch: "A gentle 25–45% blend looks natural and sculptural; cranking to 100% can make textures look overly crunchy.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/clahe.html",
      learnLabel: "Enhancing local nebula structure (Siril CLAHE Docs) ↗",
    },
    {
      num: "12",
      img: "/assets/samples/steps/s12.jpg",
      branch: "CHAPTER 4 · POLISH (MERGE)",
      title: "12. Gently Blend Natural Stars Back In",
      desc: "Gently stretches your saved Stars-Only layer using color-preserving math so golden and blue stars keep vibrant cores, then blends them smoothly back over the nebula.",
      why: "Treating stars and clouds on separate tracks avoids bloated white discs and keeps rich star colors intact.",
      pi: "PixelMath: ~(~starless * ~stars)",
      siril: "Star Recomposition Tool",
      ps: "Screen Layer Blend Mode",
      other: "StarNet++ Reblend",
      watch: "Pull Star Stretch down a notch in dense Milky Way shots so bright star fields never overpower delicate gas.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stars.html",
      learnLabel: "Combining starless clouds & vivid stars (Siril Docs) ↗",
    },
    {
      num: "13",
      img: "/assets/samples/steps/s13.jpg",
      branch: "CHAPTER 4 · POLISH",
      title: "13. Lift Subtle Blues & Warm Dust (Vibrance)",
      desc: "Gently wakes up quiet colors more than already-bright tones, with a shadow guard so dark empty sky doesn't pick up speckled color static.",
      why: "Space photos combine ruby hydrogen, cool blue reflection dust, and warm starlight — Vibrance enriches faint hues gracefully.",
      pi: "ColorSaturation / CurvesTransformation",
      siril: "Color Saturation",
      ps: "Vibrance + Hue/Saturation",
      other: "Lightroom Calibration",
      watch: "Keep 'Protect Dark Sky Shadows' active so background space stays neutral and free of colorful confetti noise.",
      learnUrl: "https://en.wikipedia.org/wiki/HSL_and_HSV",
      learnLabel: "How Vibrance & Saturation handle colors (Wikipedia) ↗",
    },
    {
      num: "14",
      img: "/assets/samples/steps/s14.jpg",
      branch: "CHAPTER 4 · POLISH",
      title: "14. Remove Any Leftover Green Tint (SCNR)",
      desc: "Real space nebulae and galaxies rarely contain pure green gas. This quick finishing pass trims any lingering green speckles left after stretching while keeping brightness balanced.",
      why: "Cleans out residual green mottling in dark dust and corners so warm brown and crisp blue tones stand true.",
      pi: "SCNR (Green, Average Neutral)",
      siril: "Remove Green Noise",
      ps: "HLVG (Hasta La Vista Green)",
      other: "Seti Astro Green Remove",
      watch: "Leave 'Preserve Lightness' checked on bright blue-green Oxygen clouds so teal gas doesn't dim.",
      learnUrl: "https://pixinsight.com/doc/legacy/LE/21_noise_reduction/scnr/scnr.html",
      learnLabel: "How SCNR green removal works (PixInsight Docs) ↗",
    },
    {
      num: "15",
      img: "/assets/samples/steps/s15.jpg",
      branch: "CHAPTER 4 · POLISH & EXPORT",
      title: "15. Final Curves, Crop Edges & Save Photo",
      desc: "Fine-tune contrast on an interactive S-curve, trim rough border edges, swipe Before/After (key W) to compare against your raw frame, and save full-resolution 16-bit TIFF, PNG, 32-bit XISF, or JPEG.",
      why: "Exporting 16-bit TIFF or PNG preserves fine smooth gradients for printing or further edits without JPEG banding.",
      pi: "CurvesTransformation + DynamicCrop",
      siril: "Curves / Crop / 16-bit Save",
      ps: "Curves + Crop + Save As",
      other: "Lightroom / Darktable Export",
      watch: "Toggle Clipping Warning (key C) before saving to make sure bright cores aren't flattened white.",
      learnUrl: "https://en.wikipedia.org/wiki/Curve_(tonality)",
      learnLabel: "How contrast curves shape final tone (Wikipedia) ↗",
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
          beforeMode === "raw" ? "00 \u00b7 Raw Linear" : "03 \u00b7 Auto-STF Raw";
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
      if (watchEl) watchEl.textContent = `Beginner tip: ${meta.watch}`;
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

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        const cat = btn.getAttribute("data-issue-cat") || "all";
        buttons.forEach((b) => b.classList.remove("is-active"));
        btn.classList.add("is-active");
        cards.forEach((card) => {
          const match = cat === "all" || card.getAttribute("data-issue-cat") === cat;
          card.classList.toggle("is-hidden", !match);
        });
      });
    });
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
