(() => {
  const TARGETS = {
    m51: {
      raw: "/assets/samples/m51_raw.jpg",
      stf: "/assets/samples/m51_stf.jpg",
      starless: "/assets/samples/m51_starless.jpg",
      stars: "/assets/samples/m51_stars.jpg",
      after: "/assets/samples/m51_final.jpg",
      caption: "Whirlpool Galaxy (M51 / NGC 5194) — bright core HDR, spiral arms, and dust lanes",
      credit: "Data: NASA/ESA Hubble Heritage Team (ACS/WFC, Beckwith/Mutchler 2005) · Public Domain",
      creditUrl: "https://archive.stsci.edu/pub/hlsp/m51/version1/",
      ra: "RA 13h 29m 53s",
      dec: "DEC +47° 11′ 43″",
      plate: "PLATE I — WHIRLPOOL GALAXY (M51)",
      href: "/studio?target=m51",
    },
    veil: {
      raw: "/assets/samples/veil_raw.jpg",
      stf: "/assets/samples/veil_stf.jpg",
      starless: "/assets/samples/veil_starless.jpg",
      stars: "/assets/samples/veil_stars.jpg",
      after: "/assets/samples/veil_final.jpg",
      caption: "Veil Nebula (NGC 6960) — shock-excited filaments and dense star field separation",
      credit: "Data: NASA/ESA Hubble Heritage Team (WFC3/UVIS, Levay/Mack 2015) · Public Domain",
      creditUrl: "https://archive.stsci.edu/pub/hlsp/heritage/veil/",
      ra: "RA 20h 45m 38s",
      dec: "DEC +30° 42′ 30″",
      plate: "PLATE II — VEIL NEBULA (NGC 6960)",
      href: "/studio?target=veil",
    },
    m16: {
      raw: "/assets/samples/m16_raw.jpg",
      stf: "/assets/samples/m16_stf.jpg",
      starless: "/assets/samples/m16_starless.jpg",
      stars: "/assets/samples/m16_stars.jpg",
      after: "/assets/samples/m16_final.jpg",
      caption: "Eagle Nebula (M16 — Pillars of Creation) — narrowband SHO mapped from linear FITS",
      credit: "Data: NASA/ESA Hubble Heritage Team (WFC3/UVIS, Levay/Mack 2015) · Public Domain",
      creditUrl: "https://archive.stsci.edu/pub/hlsp/heritage/m16/",
      ra: "RA 18h 18m 48s",
      dec: "DEC −13° 49′ 00″",
      plate: "PLATE III — EAGLE NEBULA (M16)",
      href: "/studio?target=m16",
    },
  };

  const STEPS_0_17 = [
    {
      num: "00",
      img: "/assets/samples/steps/s00.jpg",
      branch: "CHAPTER 1 · OPEN & TRIM",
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
      branch: "CHAPTER 1 · OPEN & TRIM",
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
      branch: "CHAPTER 1 · OPEN & TRIM",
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
      branch: "CHAPTER 1 · OPEN & TRIM",
      title: "04. Linear Border Trim",
      desc: "Crops off dark zero-overlap frame borders created when subs shifted during stacking or dithering.",
      why: "Black stack edges trick automatic sky-modeling tools into bending gradients downward along frame edges.",
      pi: "DynamicCrop (Linear)",
      siril: "Linear Edge Crop",
      ps: "Canvas Trim (Linear)",
      other: "ASTAP Stack Border Trim",
      watch: "Click Auto to scan all four borders and trim only zero-signal stacking rims.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/geometry.html",
      learnLabel: "Cropping stacking borders cleanly (Siril Docs) ↗",
    },
    {
      num: "05",
      img: "/assets/samples/steps/s05.jpg",
      branch: "CHAPTER 2 · CLEAN SKY & COLOR",
      title: "05. Remove Light Pollution & Vignetting",
      desc: "Builds a sigma-clipped Pollution & Signal Mask separating smooth streetlight glow and corner shading from textured Milky Way clouds and stars.",
      why: "Dividing corner vignetting per RGB channel and subtracting directional LP glow while linear prevents rainbow banding later.",
      pi: "DBE / ABE / MultiscaleGradientCorrection",
      siril: "Background Extraction (RBF / Poly)",
      ps: "GradientXTerminator",
      other: "GraXpert Background",
      watch: "Toggle Pollution & Signal Map Overlay to inspect clean (green), polluted (red), and nebula-protected (blue) zones.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/background.html",
      learnLabel: "Removing light pollution gradients (Siril Docs) ↗",
    },
    {
      num: "06",
      img: "/assets/samples/steps/s06.jpg",
      branch: "CHAPTER 2 · CLEAN SKY & COLOR",
      title: "06. Tighten Soft or Slightly Oval Stars",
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
      num: "07",
      img: "/assets/samples/steps/s07.jpg",
      branch: "CHAPTER 2 · CLEAN SKY & COLOR",
      title: "07. Neutralize Sky & Balance Star Colors",
      desc: "Aligns empty sky shadows to neutral charcoal gray and balances white-point gains from natural stars so hydrogen reds and blue dust sit accurately.",
      why: "Fixes green Bayer shifts and warm city casts while pixel math is still linear and undistorted.",
      pi: "BackgroundNeutralization + SPCC",
      siril: "Photometric Color Calibration",
      ps: "Neutral Gray + Color Balance",
      other: "ASTAP Photometric Color",
      watch: "Always balance color before the main Step 11 stretch so color shifts never bake into bright cores.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/colors.html",
      learnLabel: "Calibrating deep-sky color (Siril Docs) ↗",
    },
    {
      num: "08",
      img: "/assets/samples/steps/s08.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "08. Sharpen Dust, Gas & Stars (Deconvolution)",
      desc: "Gently reverses atmospheric shimmer before star separation using the radial Moffat PSF measured in Step 06 and TV regularization so fine detail reads crisply.",
      why: "Running regularized deconvolution before star removal avoids sharpening filled star holes.",
      pi: "Deconvolution (RL) / BlurXTerminator",
      siril: "Richardson-Lucy Deconvolution",
      ps: "Smart Sharpen / High Pass",
      other: "Cosmic Clarity",
      watch: "Leave this step OFF if your shot has heavy background grain from short exposures.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/deconvolution.html",
      learnLabel: "Sharpening nebulae with deconvolution (Siril Docs) ↗",
    },
    {
      num: "09",
      img: "/assets/samples/steps/s09.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "09. Lift Stars Into a Separate Track",
      desc: "Splits the image into two layers: a Starless layer (clouds, dust, galaxies) and a Stars-Only layer, then merges them cleanly again at Step 14.",
      why: "Stretching shy dust independently stops bright stars from blowing up into giant white circles.",
      pi: "StarXTerminator / StarNet2",
      siril: "Star Processing -> StarNet++",
      ps: "StarNet++ Difference Layer",
      other: "StarNet++ v2",
      watch: "All steps from 10 to 13 process strictly on your Starless layer until you blend stars back in Step 14.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stars/starnet.html",
      learnLabel: "Editing starless & stars separately (Siril Docs) ↗",
    },
    {
      num: "10",
      img: "/assets/samples/steps/s10.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "10. Linear Denoise (6-Scale Chroma + Guide Luma)",
      desc: "Uses an edge-aware blurred guide and up to 6 wavelet scales weighted by your Pollution Mask to quiet grain and color blotches before stretching.",
      why: "Calming wide low-frequency color blotches while pixel data is linear keeps static from exploding during Step 11 stretch.",
      pi: "MLT / NoiseXTerminator",
      siril: "Wavelet / GraXpert Denoise",
      ps: "Camera Raw Noise Reduction",
      other: "GraXpert Denoise",
      watch: "Raise Polluted Edge Boost on city shots so smooth bright corners calm down without blurring sharp dust cores.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/denoising.html",
      learnLabel: "Denoising without smearing faint detail (Siril Docs) ↗",
    },
    {
      num: "11",
      img: "/assets/samples/steps/s11.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "11. Permanent Brightness Stretch (GHS + Roll-Off)",
      desc: "Applies Generalized Hyperbolic Stretch at the histogram Symmetry Point (SP) while attenuating polluted low-SNR margins via Pollution Mask roll-off.",
      why: "Brings faint gas and spiral arms into view without turning degraded noisy horizons into colorful banding.",
      pi: "GeneralizedHyperbolicStretch (GHS)",
      siril: "Generalized Hyperbolic Stretch",
      ps: "Iterative Levels & Curves",
      other: "Statistical Stretch",
      watch: "Click Auto for balanced SP/D, and use Polluted Edge Roll-off around 0.4–0.5 under city sky glow.",
      learnUrl: "https://siril.org/tutorials/ghs/",
      learnLabel: "How Generalized Hyperbolic Stretch works (Siril) ↗",
    },
    {
      num: "12",
      img: "/assets/samples/steps/s12.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "12. Post-Stretch CIELAB Chroma Cleanup",
      desc: "Converts the stretched image to CIELAB color space and runs 4–6 scale wavelet smoothing strictly on color channels (a*/b*), leaving luminance crisp.",
      why: "Multi-scale chroma filtering erases 10–30px rainbow mottling left in dark lanes after stretching without losing any sharpness.",
      pi: "MultiscaleLinearTransform (Chrominance)",
      siril: "CIELAB Chrominance Wavelet NR",
      ps: "Color-Only Noise Reduction",
      other: "Darktable Color Smoothing",
      watch: "Keep Protect Bright Cores above 0.5 so vivid nebulae keep rich saturation while dark dust lanes smooth out.",
      learnUrl: "https://en.wikipedia.org/wiki/CIELAB_color_space",
      learnLabel: "How CIELAB separates light & color (Wikipedia) ↗",
    },
    {
      num: "13",
      img: "/assets/samples/steps/s13.jpg",
      branch: "CHAPTER 3 · SHAPE GAS & DUST",
      title: "13. Bring Out 3D Dust Depth (Local Contrast)",
      desc: "Increases local contrast inside nebula filaments using CIELAB L* CLAHE while DoG star protection prevents bright stars from blooming.",
      why: "After stretching, bright cores can look flat—star-protected CLAHE separates bright ridges from dark dust lanes.",
      pi: "LocalHistogramEqualization / HDRMT",
      siril: "CLAHE Local Contrast",
      ps: "Clarity / High-Radius USM",
      other: "Darktable Local Contrast",
      watch: "Keep Blend Amount around 25–45% and leave Star Protection checked if Step 09 Star Removal is off.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/clahe.html",
      learnLabel: "Local histogram equalization / CLAHE (Siril Docs) ↗",
    },
    {
      num: "14",
      img: "/assets/samples/steps/s14.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "14. Blend Natural Stars Back In",
      desc: "Stretches the saved Stars-Only track with color-safe Arcsinh math so warm orange and crisp blue stars retain natural cores, then merges them via Screen blend.",
      why: "Giving stars their own independent stretch keeps star fields crisp and colorful instead of stark blown-out white.",
      pi: "PixelMath: ~(~starless * ~stars)",
      siril: "Star Recomposition",
      ps: "Screen Layer Blend",
      other: "StarNet++ Reblend",
      watch: "Dial down Size Reduction or Opacity slightly in dense Milky Way fields so faint gas filaments stay clear.",
      learnUrl: "https://siril.readthedocs.io/en/stable/processing/stars.html",
      learnLabel: "Combining starless nebulae & stars (Siril Docs) ↗",
    },
    {
      num: "15",
      img: "/assets/samples/steps/s15.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "15. SCNR Green & Magenta Cast Cleanup",
      desc: "Suppresses residual Green camera bias or inverted Magenta light-pollution casts (especially in shadows) BEFORE boosting color vibrance.",
      why: "Cleaning green or magenta sky casts before vibrance stops unwanted casts from getting amplified across empty sky.",
      pi: "SCNR (Green + Inverted Magenta)",
      siril: "Remove Green Noise",
      ps: "HLVG / Cast Removal",
      other: "Inverted SCNR",
      watch: "Click Auto to measure residual green vs magenta cast automatically, and keep Shadows / Sky Only balanced.",
      learnUrl: "https://pixinsight.com/doc/legacy/LE/21_noise_reduction/scnr/scnr.html",
      learnLabel: "How SCNR cast removal works (PixInsight Docs) ↗",
    },
    {
      num: "16",
      img: "/assets/samples/steps/s16.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "16. Gently Lift Colors (Adaptive Vibrance)",
      desc: "Wakes up muted blues and warm dust while Polluted Edge Guard and shadow protection keep noisy skies and horizon glow neutral.",
      why: "Boosting real nebula color selectively after SCNR gives rich sapphire dust and red hydrogen with clean charcoal shadows.",
      pi: "ColorSaturation / CurvesTransformation",
      siril: "Color Saturation",
      ps: "Vibrance + Hue/Saturation",
      other: "Lightroom Color Grading",
      watch: "Raise Polluted Edge Guard to ~0.7 on city-sky shots so horizon glow stays muted gray.",
      learnUrl: "https://en.wikipedia.org/wiki/HSL_and_HSV",
      learnLabel: "HSL saturation vs vibrance (Wikipedia) ↗",
    },
    {
      num: "17",
      img: "/assets/samples/steps/s17.jpg",
      branch: "CHAPTER 4 · RETURN STARS & SAVE",
      title: "17. Final Curves, Crop & Full-Res Export",
      desc: "Shape final contrast with interactive RGB/Luminance curves, fine-crop/rotate, compare Before vs After with Wipe (W), and export 16-bit TIFF, PNG, XISF, or JPEG.",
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

  const THEME_STORAGE_KEY = "astro_studio_theme_v1";
  const THEME_COLORS = {
    neutral: "#080809",
    copper: "#090909",
    night: "#0c0405",
  };

  const LAYER_META = {
    raw: {
      pill: "00 \u00b7 Raw Linear",
      alt: "Unstretched linear FITS data before processing",
      hist: "LINEAR",
      med: "MED 0.012",
      r: "M1 27 L4 27 L8 5 L14 27 L87 27",
      g: "M1 27 L6 27 L10 2 L16 27 L87 27",
      b: "M1 27 L4 27 L7 8 L13 27 L87 27",
    },
    stf: {
      pill: "03 \u00b7 Preview",
      alt: "Non-destructive auto-stretched screen preview",
      hist: "STF UNLINK",
      med: "MED 0.240",
      r: "M1 27 C12 27 18 8 30 14 C44 21 62 24 87 27",
      g: "M1 27 C16 27 24 4 36 12 C50 21 68 24 87 27",
      b: "M1 27 C10 27 16 11 28 17 C42 22 60 25 87 27",
    },
    starless: {
      pill: "09 \u00b7 Starless Gas",
      alt: "Starless layer with stars separated out",
      hist: "STARLESS",
      med: "MED 0.165",
      r: "M1 27 C14 27 22 7 34 11 C46 15 62 23 87 27",
      g: "M1 27 C14 27 20 9 30 14 C42 19 58 24 87 27",
      b: "M1 27 C14 27 19 10 31 15 C45 20 60 25 87 27",
    },
    stars: {
      pill: "14 \u00b7 Stars Only",
      alt: "Isolated stars-only track before Screen blend",
      hist: "STARS",
      med: "MED 0.004",
      r: "M1 27 L2 14 L5 27 L60 27 L76 16 L84 27 L87 27",
      g: "M1 27 L2 12 L5 27 L60 27 L77 15 L85 27 L87 27",
      b: "M1 27 L2 15 L5 27 L58 27 L74 17 L83 27 L87 27",
    },
  };

  function initThemeSwitcher() {
    const buttons = Array.from(document.querySelectorAll("[data-theme-choice]"));
    const metaTheme = document.querySelector('meta[name="theme-color"]');

    const applyTheme = (raw) => {
      const theme = raw === "copper" || raw === "night" ? raw : "neutral";
      document.documentElement.dataset.theme = theme;
      if (metaTheme) metaTheme.setAttribute("content", THEME_COLORS[theme]);
      buttons.forEach((btn) => {
        const active = btn.getAttribute("data-theme-choice") === theme;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-pressed", String(active));
      });
      try {
        localStorage.setItem(THEME_STORAGE_KEY, theme);
      } catch {}
    };

    const current = document.documentElement.dataset.theme || "neutral";
    applyTheme(current);

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        applyTheme(btn.getAttribute("data-theme-choice") || "neutral");
      });
    });
  }

  let closeMobileMenuFn = () => {};

  function initMobileMenu() {
    const btn = document.getElementById("mobile_menu_btn");
    const drawer = document.getElementById("mobile_nav_drawer");
    const iconOpen = document.getElementById("menu_icon_open");
    const iconClose = document.getElementById("menu_icon_close");
    if (!btn || !drawer) return;

    const setOpen = (open) => {
      drawer.hidden = !open;
      btn.setAttribute("aria-expanded", String(open));
      if (iconOpen) iconOpen.toggleAttribute("hidden", open);
      if (iconClose) iconClose.toggleAttribute("hidden", !open);
    };

    closeMobileMenuFn = () => setOpen(false);

    btn.addEventListener("click", () => setOpen(drawer.hidden));
    drawer.querySelectorAll(".mobile-nav-link").forEach((el) => {
      el.addEventListener("click", () => setOpen(false));
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !drawer.hidden) {
        setOpen(false);
        btn.focus();
      }
    });
  }

  async function stageSelectedFile(file) {
    if (!file) return;
    const statusEl = document.getElementById("home_upload_status");
    const box = document.getElementById("home_upload_progress");
    const stageEl = document.getElementById("home_upload_stage");
    const pctEl = document.getElementById("home_upload_pct");
    const fillEl = document.getElementById("home_upload_fill");
    const etaEl = document.getElementById("home_upload_eta");
    const trackEl = box?.querySelector('[role="progressbar"]');

    if (box) box.hidden = false;
    if (statusEl) {
      statusEl.textContent = `Reading ${file.name} locally before opening Studio...`;
    }
    const updateBar = (info) => {
      const pct = Math.max(2, Math.min(100, Number(info.pct || 0)));
      if (pctEl) pctEl.textContent = `${pct}%`;
      if (fillEl) fillEl.style.width = `${pct}%`;
      if (trackEl) trackEl.setAttribute("aria-valuenow", String(Math.round(pct)));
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
        etaEl.textContent = `Elapsed ${elapsed.toFixed(1)}s \u00b7 Expected ~${estTotal.toFixed(1)}s \u00b7 ~${left.toFixed(1)}s left`;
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
  }

  function initWipe() {
    const stage = document.getElementById("wipe_stage");
    const beforeWrap = document.getElementById("wipe_before_wrap");
    const divider = document.getElementById("wipe_divider");
    const beforeImg = document.getElementById("wipe_before_img");
    const afterImg = document.getElementById("wipe_after_img");
    const captionEl = document.getElementById("target_caption");
    const creditEl = document.getElementById("target_credit");
    const openLink = document.getElementById("open_target_link");
    const beforePill = document.getElementById("wipe_before_pill");
    const raEl = document.getElementById("atlas_ra");
    const decEl = document.getElementById("atlas_dec");
    const plateEl = document.getElementById("atlas_plate");
    const readoutEl = document.getElementById("wipe_readout");
    const histLabelEl = document.getElementById("hist_label");
    const histMedEl = document.getElementById("hist_med");
    const histR = document.getElementById("hist_r");
    const histG = document.getElementById("hist_g");
    const histB = document.getElementById("hist_b");
    const dropOverlay = document.getElementById("hero_drop_overlay");
    if (!stage || !beforeWrap || !divider) return;

    let currentTarget = "m51";
    let beforeMode = "raw";
    let pct = 50;

    const modeButtons = Array.from(document.querySelectorAll(".mode-pill"));
    const targetButtons = Array.from(document.querySelectorAll(".target-tab"));
    const quickPosButtons = Array.from(document.querySelectorAll(".quick-pos-btn"));

    const syncModeAvailability = (meta) => {
      modeButtons.forEach((btn) => {
        const mode = btn.getAttribute("data-before-mode") || "raw";
        const available = Boolean(meta[mode]);
        btn.disabled = !available;
        if (!available && mode === beforeMode) {
          beforeMode = "raw";
        }
      });
    };

    const refreshImgs = () => {
      const meta = TARGETS[currentTarget];
      if (!meta) return;
      syncModeAvailability(meta);
      const lMeta = LAYER_META[beforeMode] || LAYER_META.raw;
      const src = meta[beforeMode] || meta.raw;

      if (beforeImg) {
        beforeImg.src = src;
        beforeImg.alt = lMeta.alt;
      }
      if (afterImg) afterImg.src = meta.after;
      if (captionEl) captionEl.textContent = meta.caption;
      if (creditEl) {
        creditEl.textContent = meta.credit || "";
        if (meta.creditUrl) creditEl.href = meta.creditUrl;
      }
      if (openLink) openLink.href = meta.href;
      if (beforePill) beforePill.textContent = lMeta.pill;
      if (raEl) raEl.textContent = meta.ra;
      if (decEl) decEl.textContent = meta.dec;
      if (plateEl) plateEl.textContent = meta.plate;
      if (histLabelEl) histLabelEl.textContent = lMeta.hist;
      if (histMedEl) histMedEl.textContent = lMeta.med;
      if (histR) histR.setAttribute("d", lMeta.r);
      if (histG) histG.setAttribute("d", lMeta.g);
      if (histB) histB.setAttribute("d", lMeta.b);

      modeButtons.forEach((btn) => {
        const active = (btn.getAttribute("data-before-mode") || "") === beforeMode;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-pressed", String(active));
      });
      targetButtons.forEach((btn) => {
        const active = (btn.getAttribute("data-target") || "") === currentTarget;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-selected", String(active));
      });
    };

    const setWipe = (next) => {
      pct = Math.max(5, Math.min(95, next));
      const rounded = Math.round(pct);
      beforeWrap.style.clipPath = `inset(0 ${100 - pct}% 0 0)`;
      divider.style.left = `${pct}%`;
      divider.setAttribute("aria-valuenow", String(rounded));
      if (readoutEl) {
        readoutEl.textContent = `WIPE ${rounded}% \u00b7 DROP FITS / RAW HERE`;
      }
      quickPosButtons.forEach((btn) => {
        const targetPos = Number(btn.getAttribute("data-wipe-pos") || 50);
        const active = Math.abs(targetPos - rounded) <= 5;
        btn.classList.toggle("is-active", active);
      });
    };

    let dragging = false;
    const updateFromClientX = (clientX) => {
      const rect = stage.getBoundingClientRect();
      if (rect.width <= 0) return;
      setWipe(((clientX - rect.left) / rect.width) * 100);
    };

    stage.addEventListener("pointerdown", (e) => {
      if (e.target.closest("#hero_drop_overlay")) return;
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
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        setWipe(pct - 5);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        setWipe(pct + 5);
      } else if (e.key === "Home") {
        e.preventDefault();
        setWipe(8);
      } else if (e.key === "End") {
        e.preventDefault();
        setWipe(92);
      }
    });

    quickPosButtons.forEach((btn) => {
      btn.addEventListener("click", () => {
        setWipe(Number(btn.getAttribute("data-wipe-pos") || 50));
      });
    });

    targetButtons.forEach((btn) => {
      btn.addEventListener("click", () => {
        const key = btn.getAttribute("data-target");
        if (!key || !TARGETS[key]) return;
        currentTarget = key;
        refreshImgs();
      });
    });

    modeButtons.forEach((btn) => {
      btn.addEventListener("click", () => {
        if (btn.disabled) return;
        const mode = btn.getAttribute("data-before-mode");
        if (!mode || !LAYER_META[mode]) return;
        beforeMode = mode;
        refreshImgs();
      });
    });

    // Drag-and-drop directly onto hero wipe stage.
    if (dropOverlay) {
      let dragDepth = 0;
      stage.addEventListener("dragenter", (e) => {
        e.preventDefault();
        dragDepth += 1;
        dropOverlay.hidden = false;
      });
      stage.addEventListener("dragover", (e) => {
        e.preventDefault();
      });
      stage.addEventListener("dragleave", () => {
        dragDepth = Math.max(0, dragDepth - 1);
        if (dragDepth === 0) dropOverlay.hidden = true;
      });
      stage.addEventListener("drop", (e) => {
        e.preventDefault();
        dragDepth = 0;
        dropOverlay.hidden = true;
        const file = e.dataTransfer?.files?.[0];
        if (file) stageSelectedFile(file);
      });
    }

    refreshImgs();
    setWipe(50);
  }

  function initBortleSelector() {
    const cards = Array.from(document.querySelectorAll("[data-sky-choice]"));
    if (!cards.length) return;
    const titleEl = document.getElementById("sky_rec_title");
    const detailEl = document.getElementById("sky_rec_detail");
    const linkEl = document.getElementById("sky_rec_link");

    const PRESETS = {
      dark: {
        title: "Dark-Sky Broadband Preset",
        detail: "\u2014 Gentle RBF + natural star color + deeper shadow floor",
        href: "/studio?target=veil&preset=balanced&mode=beginner",
        cta: "Launch Dark-Sky Preset \u2192",
      },
      suburban: {
        title: "Balanced Deep-Sky Preset",
        detail: "\u2014 RBF sky flatten + Starless fork + SCNR 0.65",
        href: "/studio?target=veil&preset=balanced&mode=beginner",
        cta: "Launch Suburban Preset \u2192",
      },
      city: {
        title: "City / Light Pollution Preset",
        detail: "\u2014 Two-pass Vignette+Glow + Pollution Map + 6-scale chroma NR",
        href: "/studio?target=m16&preset=city_lp&mode=beginner",
        cta: "Launch City LP Preset \u2192",
      },
    };

    cards.forEach((card) => {
      card.addEventListener("click", () => {
        const key = card.getAttribute("data-sky-choice") || "suburban";
        const meta = PRESETS[key] || PRESETS.suburban;
        cards.forEach((c) => {
          const active = c === card;
          c.classList.toggle("is-active", active);
          c.setAttribute("aria-pressed", String(active));
        });
        if (titleEl) titleEl.textContent = meta.title;
        if (detailEl) detailEl.textContent = meta.detail;
        if (linkEl) {
          linkEl.href = meta.href;
          linkEl.textContent = meta.cta;
        }
      });
    });
  }

  function initModePreview() {
    const buttons = Array.from(document.querySelectorAll("[data-mode-choice]"));
    if (!buttons.length) return;
    const headingEl = document.getElementById("mode_heading");
    const tagEl = document.getElementById("mode_tag");
    const bulletsEl = document.getElementById("mode_bullets");
    const ctaEl = document.getElementById("mode_cta");

    const MODES = {
      beginner: {
        heading: "Guided Darkroom \u2014 Zero Jargon",
        tag: "AUTO MATCH",
        bullets: [
          "One-click Auto Match adapts to your actual sky noise and horizon glare",
          "Plain-English sliders: Sky Brightness, Noise, Core Protection, and Color",
          "Visual guides showing what to aim for at each stage",
        ],
        cta: "Launch Beginner Mode \u2192",
        href: "/studio?mode=beginner&target=veil",
      },
      advanced: {
        heading: "Full 17-Step Linear & Starless DAG",
        tag: "STEPS 01\u201317",
        bullets: [
          "Thin-Plate RBF background extraction with live Pollution & Signal Map",
          "Star PSF fitting, Starless DAG fork, RL Deconvolution, and GHS stretch",
          "6-scale CIELAB chroma cleanup, SCNR, spline curves, Undo & History",
        ],
        cta: "Launch Full Pipeline \u2192",
        href: "/studio?mode=advanced&target=veil",
      },
    };

    const render = (key) => {
      const m = MODES[key] || MODES.beginner;
      if (headingEl) headingEl.textContent = m.heading;
      if (tagEl) tagEl.textContent = m.tag;
      if (ctaEl) {
        ctaEl.textContent = m.cta;
        ctaEl.href = m.href;
      }
      if (bulletsEl) {
        bulletsEl.innerHTML = "";
        m.bullets.forEach((text) => {
          const li = document.createElement("li");
          const dash = document.createElement("span");
          dash.className = "mode-bullet-dash";
          dash.setAttribute("aria-hidden", "true");
          dash.textContent = "\u2014";
          const span = document.createElement("span");
          span.textContent = text;
          li.appendChild(dash);
          li.appendChild(span);
          bulletsEl.appendChild(li);
        });
      }
      buttons.forEach((b) => {
        const active = b.getAttribute("data-mode-choice") === key;
        b.classList.toggle("is-active", active);
        b.setAttribute("aria-selected", String(active));
      });
    };

    buttons.forEach((btn) => {
      btn.addEventListener("click", () => {
        render(btn.getAttribute("data-mode-choice") || "beginner");
      });
    });

    render("beginner");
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
    const tryLink = document.getElementById("step_try_link");
    const prevBtn = document.getElementById("step_prev_btn");
    const nextBtn = document.getElementById("step_next_btn");
    const chapterPills = Array.from(document.querySelectorAll(".chapter-pill"));

    const chapterForStep = (idx) => {
      if (idx <= 4) return 0;
      if (idx <= 7) return 1;
      if (idx <= 13) return 2;
      return 3;
    };

    const selectStep = (idx) => {
      activeIdx = Math.max(0, Math.min(STEPS_0_17.length - 1, idx));
      const meta = STEPS_0_17[activeIdx];
      rail.querySelectorAll(".step-num-btn").forEach((btn) => {
        const active = Number(btn.getAttribute("data-step")) === activeIdx;
        btn.classList.toggle("is-active", active);
        btn.setAttribute("aria-selected", String(active));
      });
      const ch = chapterForStep(activeIdx);
      chapterPills.forEach((pill) => {
        pill.classList.toggle("is-active", Number(pill.getAttribute("data-ch")) === ch);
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
      if (tryLink) {
        const stepParam = activeIdx >= 3 ? `&step=${activeIdx}&enable=1` : activeIdx === 1 ? "&step=1" : "";
        tryLink.href = `/studio?target=veil${stepParam}`;
        tryLink.textContent =
          activeIdx >= 3 ? `Try Step ${meta.num} in Studio \u2192` : "Open Step in Studio \u2192";
      }
    };

    rail.querySelectorAll(".step-num-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        selectStep(Number(btn.getAttribute("data-step") || 0));
      });
    });

    if (prevBtn) {
      prevBtn.addEventListener("click", () => {
        selectStep((activeIdx + STEPS_0_17.length - 1) % STEPS_0_17.length);
      });
    }
    if (nextBtn) {
      nextBtn.addEventListener("click", () => {
        selectStep((activeIdx + 1) % STEPS_0_17.length);
      });
    }

    selectStep(0);
  }

  function initHomeUploadHandoff() {
    const btn = document.getElementById("home_upload_btn");
    const input = document.getElementById("home_upload_input");
    if (!btn || !input) return;

    btn.addEventListener("click", () => {
      input.value = "";
      input.click();
    });

    input.addEventListener("change", () => {
      const file = input.files && input.files[0];
      if (file) stageSelectedFile(file);
    });
  }

  function initPwaInstall() {
    if ("serviceWorker" in navigator) {
      window.addEventListener("load", () => {
        navigator.serviceWorker.register("/sw.js").catch(() => {});
      });
    }

    let deferredPrompt = null;
    let lastTrigger = null;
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

    const openModal = (trigger) => {
      if (!modal) return;
      closeMobileMenuFn();
      lastTrigger = trigger;
      modal.hidden = false;
      closeBtn?.focus();
    };

    const closeModal = () => {
      if (!modal || modal.hidden) return;
      modal.hidden = true;
      if (lastTrigger && typeof lastTrigger.focus === "function") {
        lastTrigger.focus();
      }
      lastTrigger = null;
    };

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
        openModal(btn);
      });
    });

    if (closeBtn && modal) {
      closeBtn.addEventListener("click", closeModal);
      modal.addEventListener("click", (e) => {
        if (e.target === modal) closeModal();
      });
      document.addEventListener("keydown", (e) => {
        if (modal.hidden) return;
        if (e.key === "Escape") {
          e.preventDefault();
          closeModal();
          return;
        }
        if (e.key === "Tab") {
          const focusables = Array.from(
            modal.querySelectorAll('a[href], button:not([disabled]), [tabindex]:not([tabindex="-1"])'),
          );
          if (!focusables.length) return;
          const first = focusables[0];
          const last = focusables[focusables.length - 1];
          if (e.shiftKey && document.activeElement === first) {
            e.preventDefault();
            last.focus();
          } else if (!e.shiftKey && document.activeElement === last) {
            e.preventDefault();
            first.focus();
          }
        }
      });
    }
  }

  function initTroubleshootFilters() {
    const buttons = document.querySelectorAll(".issue-filter");
    const cards = document.querySelectorAll(".issue-card");
    if (!buttons.length || !cards.length) return;

    const applyFilter = (cat) => {
      buttons.forEach((b) => {
        const active = (b.getAttribute("data-issue-cat") || "") === cat;
        b.classList.toggle("is-active", active);
        b.setAttribute("aria-pressed", String(active));
      });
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
              ? "3nm Narrowband Set (H\u03b1 + OIII + SII / SHO)"
              : "5nm\u20137nm Mono Narrowband (H\u03b1 + OIII + SII)",
          runner: "HaLRGB (Luminance + R/G/B + H\u03b1 blend)",
          why: "Monochrome sensors capture emission lines using 100% of photosites with zero Bayer efficiency loss, cutting cleanly through city light and Moonlight.",
          avoid: "Broadband CLS/UHC filters \u2014 dedicated LRGB or narrowband isolates far better on mono sensors.",
          steps: "Step 05 RBF Background -> Step 09 Starless Fork -> Step 15 SCNR -> Step 16 Vibrance.",
        };
      }
      if (target === "reflection" || target === "galaxy") {
        return {
          primary: "Mono LRGB Filter Set (Clean Luminance + RGB)",
          runner: target === "galaxy" ? "LRGB + Optional 7nm H\u03b1 for star-forming knots" : "Deep Luminance (L) + RGB",
          why: "Galaxies, spiral dust lanes, and reflection nebulae emit continuous starlight spectra \u2014 a wide Luminance channel captures 3x photon throughput for sharp structure.",
          avoid: "Pure SHO narrowband \u2014 it strips continuum reflection dust and warps natural galaxy core colors.",
          steps: "Step 05 Thin-Plate RBF -> Step 07 Star White-Reference Calibration -> Step 11 GHS Stretch -> Step 13 CIELAB CLAHE.",
        };
      }
      return {
        primary: "Mono LRGB + 5nm\u20137nm H\u03b1 Filter",
        runner: "Add OIII 5nm next for bi-color / SHO emission nebulae",
        why: "LRGB handles galaxies, clusters, and dust under darker nights while H\u03b1 unlocks bright emission nebulae even during half-moon.",
        avoid: "Un-parfocal off-brand filters that force large refocus offsets between channels.",
        steps: "Step 05 RBF Background -> Step 07 Color Calibration -> Step 08 Deconvolution -> Step 14 Star Recomposition.",
      };
    }

    if (target === "emission") {
      return {
        primary:
          sky === "city"
            ? "3nm\u20135nm Dual-Band Narrowband (H\u03b1 656nm + OIII 501nm)"
            : "5nm\u20137nm Dual-Band Narrowband (or Tri-Band with H\u03b2)",
        runner: sky === "dark" ? "Unfiltered / UV-IR Cut + H\u03b1-mod DSLR for natural star colors" : "Tri/Quad-Band Multi-Line",
        why: "Dual-band isolates H\u03b1 (656.3nm on red pixels) and OIII (500.7nm on green/blue pixels) simultaneously, rejecting >90% of LED sky glow.",
        avoid:
          sky === "dark"
            ? "Ultra-narrow 3nm below f/3 optics (use 5\u20137nm or f/2 pre-shifted to prevent bandpass shift)."
            : "Broadband CLS filters under white LED streetlights \u2014 dual-band gives 4\u20138x stronger nebula SNR.",
        steps: "Step 05 RBF Background -> Step 09 Starless Fork -> Step 12 Chroma NR -> Step 14 Star Merge -> Step 15 SCNR.",
      };
    }

    if (target === "galaxy" || target === "reflection") {
      return {
        primary: "UV/IR Cut (Luminance Only \u2014 No Color Cast)",
        runner:
          sky === "city"
            ? "Short broadband subs + Step 05 RBF Extraction (plus UV/IR Cut)"
            : "Stock DSLR built-in filter / dedicated UV/IR Cut on cooled OSC",
        why: "Broadband reflection dust (M45, Iris, Rho Ophiuchi) and galaxies radiate across the whole visible spectrum \u2014 notch filters block real dust signal and skew hues.",
        avoid: "Dual-Band or UHC/CLS filters on galaxies or brown dust \u2014 they attenuate continuum light severely.",
        steps: "Step 05 Auto-Sample RBF Subtraction -> Step 07 Color Calibration -> Step 11 GHS Stretch -> Step 16 Warm Dust / Blue Reflection Boost.",
      };
    }

    return {
      primary:
        sky === "city"
          ? "UV/IR Cut (Galaxies) + 5nm\u20137nm Dual-Band H\u03b1/OIII (Nebulae)"
          : "UV/IR Cut for Broadband + Optional 7nm Dual-Band for Nebulae",
      runner: "Tri-Band Multi-Line for mixed Milky Way emission fields",
      why: "Two dedicated filters cover 95% of astrophotography: UV/IR Cut keeps natural galaxy and dust colors true, while Dual-Band unlocks emission nebulae from bright skies.",
      avoid: "Single 'do-everything' CLS light-pollution glass \u2014 modern white LED streetlights pass right through CLS orange/blue gaps.",
      steps: "Step 03 Unlinked STF Inspect -> Step 05 Background Extraction -> Step 07 Color Balance -> Step 17 Spline Curves.",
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
      const studioEl = document.getElementById("adv_studio_link");
      if (primaryEl) primaryEl.textContent = rec.primary;
      if (runnerEl) runnerEl.textContent = `Runner-up: ${rec.runner}`;
      if (whyEl) whyEl.textContent = rec.why;
      if (avoidEl) avoidEl.textContent = rec.avoid;
      if (stepsEl) stepsEl.textContent = rec.steps;
      if (studioEl) {
        const targetSlug =
          state.target === "galaxy" ? "m51" : state.target === "emission" ? (state.cam === "mono" ? "m16" : "veil") : "veil";
        const presetSlug =
          state.sky === "city"
            ? "city_lp"
            : state.target === "galaxy"
              ? "hdr_core"
              : "balanced";
        studioEl.href = `/studio?target=${targetSlug}&preset=${presetSlug}&mode=beginner`;
      }
    };

    shell.querySelectorAll(".adv-pill").forEach((btn) => {
      btn.addEventListener("click", () => {
        const group = btn.getAttribute("data-adv-group");
        const val = btn.getAttribute("data-adv-val");
        if (!group || !val) return;
        state[group] = val;
        shell.querySelectorAll(`.adv-pill[data-adv-group="${group}"]`).forEach((b) => {
          const active = b === btn;
          b.classList.toggle("is-active", active);
          b.setAttribute("aria-pressed", String(active));
        });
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
        buttons.forEach((b) => {
          const active = b === btn;
          b.classList.toggle("is-active", active);
          b.setAttribute("aria-pressed", String(active));
        });
        cards.forEach((card) => {
          const match = filter === "all" || card.getAttribute("data-cat") === filter;
          card.classList.toggle("is-hidden", !match);
        });
      });
    });
  }

  function initGlossaryFilter() {
    const input = document.getElementById("glossary_filter");
    const clearBtn = document.getElementById("glossary_clear");
    const countEl = document.getElementById("glossary_count");
    const emptyEl = document.getElementById("glossary_empty");
    const cards = Array.from(document.querySelectorAll(".glossary-card"));
    if (!input || !cards.length) return;

    const total = cards.length;
    const apply = () => {
      const q = (input.value || "").trim().toLowerCase();
      let shown = 0;
      cards.forEach((card) => {
        const hay = `${card.getAttribute("data-term") || ""} ${card.textContent || ""}`.toLowerCase();
        const hidden = Boolean(q) && hay.indexOf(q) === -1;
        card.classList.toggle("is-hidden", hidden);
        if (!hidden) shown += 1;
      });
      if (countEl) {
        countEl.textContent = q
          ? `Showing ${shown} of ${total} matching terms`
          : `Showing ${total} of ${total} terms`;
      }
      if (clearBtn) clearBtn.hidden = !q;
      if (emptyEl) emptyEl.hidden = shown > 0;
    };

    input.addEventListener("input", apply);
    if (clearBtn) {
      clearBtn.addEventListener("click", () => {
        input.value = "";
        apply();
        input.focus();
      });
    }
    apply();
  }

  function initJumpBarSpy() {
    const links = Array.from(document.querySelectorAll(".jump-link"));
    if (!links.length) return;
    const targets = links
      .map((a) => ({ link: a, el: document.querySelector(a.getAttribute("href") || "") }))
      .filter((x) => x.el);

    if (!("IntersectionObserver" in window) || !targets.length) return;

    const setActive = (id) => {
      links.forEach((a) => {
        a.classList.toggle("is-active", a.getAttribute("href") === `#${id}`);
      });
    };

    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries
          .filter((e) => e.isIntersecting)
          .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);
        if (visible.length) {
          setActive(visible[0].target.id);
        }
      },
      { rootMargin: "-25% 0px -65% 0px", threshold: 0 },
    );

    targets.forEach((t) => observer.observe(t.el));
  }

  initThemeSwitcher();
  initMobileMenu();
  initWipe();
  initBortleSelector();
  initModePreview();
  initStepExplorer();
  initHomeUploadHandoff();
  initPwaInstall();
  initTroubleshootFilters();
  initFilterAdvisor();
  initDatasetFilters();
  initGlossaryFilter();
  initJumpBarSpy();
})();
