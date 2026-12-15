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
      branch: "RAW SENSOR • LINEAR",
      title: "00. Raw Camera / Sensor Exposure",
      desc: "Uncalibrated linear exposure straight off the sensor. Because deep-sky nebulosity sits near the bottom 1–4% of a 16-bit integer range, the frame looks almost pitch-black except bright star cores.",
      pi: "Blink / SubframeSelector",
      siril: "Histogram Inspect (Linear)",
      ps: "RawTherapee / Camera Raw",
      other: "ASIFitsView / FITS Liberator",
      watch: "Never judge an exposure as 'blank' before checking its STF view — photons are packed cleanly into the first few hundred ADU.",
    },
    {
      num: "01",
      img: "/assets/samples/steps/s01.jpg",
      branch: "LINEAR TRUNK • SINGLE EXPOSURE",
      title: "01. Single Exposure & Bayer Debayer",
      desc: "Decode FITS, FITS.GZ, XISF, Camera RAW (DNG/CR2/NEF/ARW), or TIFF into normalized [0, 1] planar f32 and reconstruct color from 2×2 RGGB/BGGR Bayer mosaics.",
      pi: "Debayer / FormatExplorer",
      siril: "Conversion / Demosaic",
      ps: "Camera Raw Linear Import",
      other: "dnglab / ASTAP",
      watch: "Wrong Bayer pattern produces a visible checkerboard pattern on zoomed stars — switch RGGB/BGGR live in Step 1.",
    },
    {
      num: "02",
      img: "/assets/samples/steps/s02.jpg",
      branch: "LINEAR TRUNK • INTEGRATION",
      title: "02. Calibration & Stacking Master",
      desc: "Align multiple calibrated lights (with Darks, Flats, and Bias/Dark-Flats) via triangle asterisms and integrate with Winsorized Sigma Clipping to lift SNR by sqrt(N) while rejecting airplane/satellite trails.",
      pi: "WBPP / ImageIntegration",
      siril: "Registration + Winsorized Stacking",
      ps: "Median Stack (limited)",
      other: "DeepSkyStacker / ASTAP",
      watch: "Missing Flat calibration causes dark corners or overcorrected dust rings; no dithering creates diagonal walking noise.",
    },
    {
      num: "03",
      img: "/assets/samples/steps/s03.jpg",
      branch: "VIEW ONLY • LINEAR PREVIEW",
      title: "03. Auto Stretch (STF View)",
      desc: "Apply a non-destructive Midtones Transfer Function (MTF) driven by channel medians and MAD on the GPU so you can see faint signal and gradients without altering pixel values.",
      pi: "ScreenTransferFunction (STF)",
      siril: "AutoStretch Display Mode",
      ps: "Temporary Levels Inspection Layer",
      other: "ASIFitsView Auto Stretch",
      watch: "Disable STF (key A) when opening pre-stretched JPEGs or PNGs; keep 'Linked RGB' off to ignore uneven sky color.",
    },
    {
      num: "04",
      img: "/assets/samples/steps/s04.jpg",
      branch: "LINEAR TRUNK • CALIBRATION",
      title: "04. Background Extraction (RBF / Poly)",
      desc: "Automatically place sky samples ignoring high-variance stars and fit a Thin-Plate RBF or Polynomial model to subtract light-pollution gradients or divide vignetting.",
      pi: "DBE / ABE / MultiscaleGradientCorrection",
      siril: "Background Extraction (RBF / Poly)",
      ps: "GradientXTerminator / Blurred Subtract",
      other: "GraXpert Background",
      watch: "Always remove sample points resting directly on bright nebula or galaxy halos (right-click on canvas in Studio).",
    },
    {
      num: "05",
      img: "/assets/samples/steps/s05.jpg",
      branch: "LINEAR TRUNK • OPTICS",
      title: "05. Star Correction (2D Moffat PSF)",
      desc: "Fit a 2D Moffat point-spread function to unsaturated field stars to tighten slightly soft focus and gently correct mild tracking elongation.",
      pi: "BlurXTerminator (Correct Only) / Morphological",
      siril: "PSF / Deconvolution / Resynthesis",
      ps: "Masked Minimum Star Shrink",
      other: "Cosmic Clarity",
      watch: "Pushing strength too high on noisy stacks creates dark rings around bright stars — use conservative radii.",
    },
    {
      num: "06",
      img: "/assets/samples/steps/s06.jpg",
      branch: "LINEAR TRUNK • COLOR",
      title: "06. Colour Calibration",
      desc: "Neutralize sky medians equally across R, G, and B to dark neutral gray, then scale channel gains so aggregate starlight averages white.",
      pi: "BackgroundNeutralization + SPCC",
      siril: "Photometric Color Calibration (PCC)",
      ps: "Gray Eyedropper + Channel Curves",
      other: "ASTAP Photometric Color",
      watch: "Always neutralize background BEFORE stretching — once non-linear curves warp the black floor, casts bake into highlights.",
    },
    {
      num: "07",
      img: "/assets/samples/steps/s07.jpg",
      branch: "DAG FORK • STARLESS + STARS",
      title: "07. Star Removal (512×512 Hann Fork)",
      desc: "Split the linear canvas cleanly into two independent streams: Starless (for deep stretching/denoise) and Stars Only (Original - Starless) with zero tile seams.",
      pi: "StarXTerminator / StarNet2",
      siril: "Star Processing -> StarNet++",
      ps: "StarNet++ CLI -> Difference Blend",
      other: "StarNet++ v2",
      watch: "You can load your own StarNet/custom .onnx weights into Studio's OPFS model slot or use the built-in wavelet engine immediately.",
    },
    {
      num: "08",
      img: "/assets/samples/steps/s08.jpg",
      branch: "STARLESS BRANCH • LINEAR",
      title: "08. Deconvolution (Starless)",
      desc: "Run regularized Richardson-Lucy deconvolution strictly on the starless nebula/galaxy branch using synthetic Moffat PSFs and SNR deringing.",
      pi: "Deconvolution (RL) / BlurXTerminator",
      siril: "Richardson-Lucy Deconvolution",
      ps: "Smart Sharpen (High Pass)",
      other: "GraXpert / Cosmic Clarity",
      watch: "Operating starless avoids dark raccoon rings around bright stars, and SNR deringing shields empty background sky.",
    },
    {
      num: "09",
      img: "/assets/samples/steps/s09.jpg",
      branch: "STARLESS BRANCH • LINEAR",
      title: "09. Denoise (4-Scale Wavelets / ONNX)",
      desc: "Suppress shot noise and magenta/green background mottling across four wavelet scales with separate Luminance (Y) and Chrominance (UV) controls.",
      pi: "MultiscaleLinearTransform / NoiseXTerminator",
      siril: "Wavelet / GraXpert Noise Reduction",
      ps: "Camera Raw Luminance & Color NR",
      other: "GraXpert Denoise",
      watch: "Keep Chrominance UV stronger than Luminance Y to clean blotchy sky grain without losing sharp dark dust edges.",
    },
    {
      num: "10",
      img: "/assets/samples/steps/s10.jpg",
      branch: "STARLESS BRANCH • LINEAR -> NON-LINEAR",
      title: "10. Generalized Hyperbolic Stretch (GHS)",
      desc: "Permanently transition linear starless data into display space anchored around an interactive Symmetry Point (SP) on the histogram with Highlight Protection (HP).",
      pi: "GeneralizedHyperbolicStretch (GHS)",
      siril: "Generalized Hyperbolic Stretch (GHS)",
      ps: "Iterative Levels & Curves",
      other: "Seti Astro Statistical Stretch",
      watch: "Monitor Black Point (BP) carefully so you lift dark dust contrast without crushing sky background to 0.",
    },
    {
      num: "11",
      img: "/assets/samples/steps/s11.jpg",
      branch: "STARLESS BRANCH • NON-LINEAR",
      title: "11. Local Contrast (CIELAB L* CLAHE)",
      desc: "Enhance three-dimensional nebula structure and galaxy core dust lanes via multi-scale local histogram equalization strictly on CIELAB lightness L*.",
      pi: "LocalHistogramEqualization / HDRMT",
      siril: "CLAHE Local Contrast",
      ps: "Clarity / High-Radius USM",
      other: "Darktable Local Contrast",
      watch: "Operating only on CIELAB L* protects hues from clipping; keep blend conservative so background grain stays flat.",
    },
    {
      num: "12",
      img: "/assets/samples/steps/s12.jpg",
      branch: "MERGE • NON-LINEAR SCREEN",
      title: "12. Star Recomposition (Arcsinh + Screen)",
      desc: "Stretch isolated linear stars independently with color-preserving Arcsinh so star colors stay vivid gold and blue, then Screen-blend back onto the starless canvas.",
      pi: "PixelMath: ~(~starless * ~stars)",
      siril: "Star Recomposition Tool",
      ps: "Screen Layer Blend Mode",
      other: "StarNet++ Reblend",
      watch: "Avoid high stretch + low saturation on stars or colorful K/B giants bleach pure white.",
    },
    {
      num: "13",
      img: "/assets/samples/steps/s13.jpg",
      branch: "FINISHING • NON-LINEAR",
      title: "13. Adaptive Vibrance & Hue Balance",
      desc: "Boost muted reflection blues and warm dust tones inversely proportional to existing saturation while masking dark background shadows.",
      pi: "ColorSaturation / CurvesTransformation",
      siril: "Color Saturation",
      ps: "Vibrance + Hue/Saturation",
      other: "Lightroom Calibration",
      watch: "Always guard dark sky shadows so low-SNR empty space does not pick up artificial rainbow specks.",
    },
    {
      num: "14",
      img: "/assets/samples/steps/s14.jpg",
      branch: "FINISHING • NON-LINEAR",
      title: "14. SCNR Green Neutralization",
      desc: "Subtractive Chromatic Noise Reduction clamps excess residual green cast using G' = min(G, (R + B)/2) while optionally restoring perceived lightness.",
      pi: "SCNR (Green, Average Neutral)",
      siril: "Remove Green Noise",
      ps: "HLVG (Hasta La Vista Green)",
      other: "Seti Astro Green Remove",
      watch: "Keep Preserve Lightness active on bright OIII teal targets so teal gas does not drop in brightness.",
    },
    {
      num: "15",
      img: "/assets/samples/steps/s15.jpg",
      branch: "FINISHING • EXPORT MASTER",
      title: "15. Final Curves, Crop & Export",
      desc: "Shape final tonal depth with interactive monotone cubic-spline RGB/L curves, trim edge stacking artifacts, inspect Before/After Wipe (W), and export 16/32-bit files.",
      pi: "CurvesTransformation + DynamicCrop",
      siril: "Curves / Crop / 16-bit Save",
      ps: "Curves + Crop + Save As",
      other: "Lightroom / Darktable Export",
      watch: "Toggle Clipping Warning (key C) before export to verify bright cores are not hard-clipped red.",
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
    const piEl = document.getElementById("map_pi");
    const sirilEl = document.getElementById("map_siril");
    const psEl = document.getElementById("map_ps");
    const otherEl = document.getElementById("map_other");
    const watchEl = document.getElementById("step_watchout");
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
      if (piEl) piEl.textContent = meta.pi;
      if (sirilEl) sirilEl.textContent = meta.siril;
      if (psEl) psEl.textContent = meta.ps;
      if (otherEl) otherEl.textContent = meta.other;
      if (watchEl) watchEl.textContent = `Watch out: ${meta.watch}`;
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
    if (!btn || !input) return;

    btn.addEventListener("click", () => {
      input.value = "";
      input.click();
    });

    input.addEventListener("change", async () => {
      const file = input.files && input.files[0];
      if (!file) return;
      if (statusEl) {
        statusEl.textContent = `Staging ${file.name} locally and opening Studio...`;
      }
      try {
        if (window.__astroFiles && typeof window.__astroFiles.stageUpload === "function") {
          await window.__astroFiles.stageUpload(file);
          window.location.href = "/studio?upload=1";
          return;
        }
        throw new Error("Local file staging unavailable in this browser.");
      } catch (err) {
        if (statusEl) {
          statusEl.textContent = `Could not stage ${file.name}: ${
            err && err.message ? err.message : String(err)
          }`;
        }
      }
    });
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
  initTroubleshootFilters();
  initFilterAdvisor();
  initDatasetFilters();
})();
