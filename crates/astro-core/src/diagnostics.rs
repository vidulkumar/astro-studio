//! Deterministic, non-AI image diagnostics built purely from planar pixel statistics,
//! border scans, spatial sky quartiles, clipping fractions, and neighborhood residuals.

use crate::color_space::rec709_luma;
use crate::image::{AstroImage, BayerPattern};
use crate::linear_crop::detect_black_borders;
use crate::pipeline::PipelineStep;
use crate::presets::{PresetId, is_likely_pre_stretched};
use crate::stats::{ImageStats, median_in_place};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Action,
    Warning,
    Info,
}

impl DiagnosticSeverity {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Action => "ACTION",
            Self::Warning => "CHECK",
            Self::Info => "INFO",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageDiagnostic {
    pub id: &'static str,
    pub title: String,
    pub severity: DiagnosticSeverity,
    pub measured: String,
    pub cause: &'static str,
    pub fix_step: Option<PipelineStep>,
    pub fix_action: &'static str,
    pub capture_tip: &'static str,
    pub recommended_preset: Option<PresetId>,
}

/// Inspects pixel statistics across the frame to highlight sky glow, color casts, clipping, borders, and noise.
pub fn diagnose_image(image: &AstroImage, stats: &ImageStats) -> Vec<ImageDiagnostic> {
    let mut findings = Vec::new();
    let n = image.pixel_count();
    if n == 0 || image.width < 8 || image.height < 8 {
        return findings;
    }

    let r_med = stats.channels[0].median;
    let g_med = stats.channels[1].median;
    let b_med = stats.channels[2].median;
    let avg_med = (r_med + g_med + b_med) / 3.0;
    let avg_mad = (stats.channels[0].mad + stats.channels[1].mad + stats.channels[2].mad) / 3.0;

    check_un_debayered_mosaic(image, &mut findings);
    check_black_stacking_borders(image, &mut findings);
    check_green_and_magenta_cast(r_med, g_med, b_med, &mut findings);
    check_sky_tint(r_med, b_med, avg_med, &mut findings);
    check_spatial_sky_gradient(image, avg_med, &mut findings);
    check_clipping_and_noise(image, avg_med, avg_mad, &mut findings);
    check_pre_stretched_source(image, stats, avg_med, &mut findings);

    if findings.is_empty() {
        findings.push(ImageDiagnostic {
            id: "clean-baseline",
            title: "Even linear starting frame".to_owned(),
            severity: DiagnosticSeverity::Info,
            measured: format!("Med R/G/B [{r_med:.4}, {g_med:.4}, {b_med:.4}], MAD {avg_mad:.4}"),
            cause: "Background sky is fairly even, highlights are safe, and channels are close.",
            fix_step: Some(PipelineStep::BackgroundExtraction),
            fix_action: "Try turning on Step 5 Background Extraction or apply the Dark Sky preset.",
            capture_tip: "Exposure dynamic range and calibration frames look healthy.",
            recommended_preset: Some(PresetId::BalancedDeepSky),
        });
    }

    findings
}

fn check_un_debayered_mosaic(image: &AstroImage, findings: &mut Vec<ImageDiagnostic>) {
    if !image.metadata.is_mono_source || image.metadata.bayer != BayerPattern::None {
        return;
    }
    let w = image.width as usize;
    let h = image.height as usize;
    let x0 = (w / 4).max(2);
    let x1 = (w * 3 / 4).min(w - 3);
    let y0 = (h / 4).max(2);
    let y1 = (h * 3 / 4).min(h - 3);
    if x1 <= x0 + 4 || y1 <= y0 + 4 {
        return;
    }

    let step_x = ((x1 - x0) / 32).max(1);
    let step_y = ((y1 - y0) / 32).max(1);
    let mut d1_sum = 0.0_f64;
    let mut d2_sum = 0.0_f64;
    let mut samples = 0_usize;

    for y in (y0..y1).step_by(step_y) {
        let row = y * w;
        for x in (x0..x1).step_by(step_x) {
            let p0 = image.g[row + x] as f64;
            let px1 = image.g[row + x + 1] as f64;
            let py1 = image.g[(y + 1) * w + x] as f64;
            let px2 = image.g[row + x + 2] as f64;
            let py2 = image.g[(y + 2) * w + x] as f64;
            d1_sum += (p0 - px1).abs() + (p0 - py1).abs();
            d2_sum += (p0 - px2).abs() + (p0 - py2).abs();
            samples += 1;
        }
    }

    if samples == 0 {
        return;
    }
    let d1 = d1_sum / samples as f64;
    let d2 = d2_sum / samples as f64;
    if d1 > 0.004 && d1 > d2 * 1.7 {
        findings.push(ImageDiagnostic {
            id: "undebayered-cfa",
            title: "Possible un-debayered Bayer mosaic (checkerboard)".to_owned(),
            severity: DiagnosticSeverity::Action,
            measured: format!("1-px checkerboard delta {d1:.4} vs 2-px delta {d2:.4}"),
            cause: "A single-channel FITS/TIFF file was opened without a Bayer pattern tag.",
            fix_step: Some(PipelineStep::SingleExposure),
            fix_action: "Choose RGGB, BGGR, GRBG, or GBRG under Bayer CFA in Step 1.",
            capture_tip: "Turn on BAYERPAT header writing in your capture app if available.",
            recommended_preset: None,
        });
    }
}

fn check_black_stacking_borders(image: &AstroImage, findings: &mut Vec<ImageDiagnostic>) {
    let det = detect_black_borders(image);
    if det.enabled {
        findings.push(ImageDiagnostic {
            id: "black-stacking-borders",
            title: "Dark stacking borders along frame edges".to_owned(),
            severity: DiagnosticSeverity::Action,
            measured: format!(
                "Trim L {:.0}% T {:.0}% R {:.0}% B {:.0}%",
                det.left * 100.0,
                det.top * 100.0,
                (1.0 - det.right) * 100.0,
                (1.0 - det.bottom) * 100.0
            ),
            cause: "Dithered or misaligned sub-frames left non-overlapping black edges after stacking.",
            fix_step: Some(PipelineStep::LinearCrop),
            fix_action: "Open Step 4 Linear Border Trim and click Auto so background modeling stays clean.",
            capture_tip: "Leaving 10% extra framing room around targets makes border trimming painless.",
            recommended_preset: None,
        });
    }
}

fn check_green_and_magenta_cast(
    r_med: f32,
    g_med: f32,
    b_med: f32,
    findings: &mut Vec<ImageDiagnostic>,
) {
    let rb_avg = 0.5 * (r_med + b_med);
    let green_excess = g_med - rb_avg;
    let magenta_excess = rb_avg - g_med;
    if green_excess > 0.004 && g_med > rb_avg * 1.07 {
        findings.push(ImageDiagnostic {
            id: "green-cast",
            title: "Green tint in the sky background".to_owned(),
            severity: DiagnosticSeverity::Warning,
            measured: format!("G med {g_med:.4} vs R/B avg {rb_avg:.4} (+{green_excess:.4})"),
            cause: "Color camera sensors have twice as many green pixels as red or blue.",
            fix_step: Some(PipelineStep::ColourCalibration),
            fix_action: "Enable Step 7 Color Calibration, and use Step 15 SCNR (Green) if green lingers.",
            capture_tip: "Normal on raw color camera frames; keep STF Linked RGB off while inspecting.",
            recommended_preset: Some(PresetId::BalancedDeepSky),
        });
    } else if magenta_excess > 0.008 && rb_avg > g_med * 1.12 {
        findings.push(ImageDiagnostic {
            id: "magenta-cast",
            title: "Purple / magenta color cast".to_owned(),
            severity: DiagnosticSeverity::Warning,
            measured: format!("R/B avg {rb_avg:.4} vs G med {g_med:.4} (+{magenta_excess:.4})"),
            cause: "Optical color shading, white-balance shift, or narrowband filter balance.",
            fix_step: Some(PipelineStep::ColourNeutralization),
            fix_action: "Enable Step 5 Vignette + Glow, Step 7 Color Cal, and Step 15 SCNR (Magenta).",
            capture_tip: "Using Step 5 'Vignette + Glow' removes per-channel corner shading before stretching.",
            recommended_preset: Some(PresetId::HeavyLightPollution),
        });
    }
}

fn check_sky_tint(r_med: f32, b_med: f32, avg_med: f32, findings: &mut Vec<ImageDiagnostic>) {
    let spread = (r_med - b_med).abs();
    let thresh = (avg_med * 0.16).max(0.008);
    if spread > thresh {
        let warmer = r_med > b_med;
        findings.push(ImageDiagnostic {
            id: "sky-tint",
            title: if warmer {
                "Warm streetlight / sky glow tint".to_owned()
            } else {
                "Cool blue sky / moonlight tint".to_owned()
            },
            severity: DiagnosticSeverity::Warning,
            measured: format!("R med {r_med:.4} vs B med {b_med:.4} (delta {spread:.4})"),
            cause: if warmer {
                "Streetlight haze or city sky glow lifted the red background."
            } else {
                "Moonlight, twilight, or a filter shift tinted the sky blue."
            },
            fix_step: Some(PipelineStep::ColourCalibration),
            fix_action: "Turn on Step 5 Background Extraction, then Step 7 Color Calibration.",
            capture_tip: "On emission nebulae under city lights, a dual-band filter cuts sky glow sharply.",
            recommended_preset: Some(if warmer {
                PresetId::HeavyLightPollution
            } else {
                PresetId::BalancedDeepSky
            }),
        });
    }
}

fn check_spatial_sky_gradient(
    image: &AstroImage,
    avg_med: f32,
    findings: &mut Vec<ImageDiagnostic>,
) {
    let grid = 5_usize;
    let w = image.width as usize;
    let h = image.height as usize;
    let cell_w = (w / grid).max(1);
    let cell_h = (h / grid).max(1);
    let mut patch_sky = [[0.0_f32; 5]; 5];

    for (gy, row_cells) in patch_sky.iter_mut().enumerate().take(grid) {
        let y0 = gy * cell_h;
        let y1 = if gy + 1 == grid { h } else { (gy + 1) * cell_h };
        for (gx, cell_val) in row_cells.iter_mut().enumerate().take(grid) {
            let x0 = gx * cell_w;
            let x1 = if gx + 1 == grid { w } else { (gx + 1) * cell_w };
            let stride_y = ((y1 - y0) / 14).max(1);
            let stride_x = ((x1 - x0) / 14).max(1);
            let mut lums = Vec::with_capacity(196);
            for y in (y0..y1).step_by(stride_y) {
                let row = y * w;
                for x in (x0..x1).step_by(stride_x) {
                    let i = row + x;
                    let lum = rec709_luma([image.r[i], image.g[i], image.b[i]]);
                    if lum.is_finite() {
                        lums.push(lum);
                    }
                }
            }
            if !lums.is_empty() {
                let q1_idx = lums.len() / 4;
                let (_, q1, _) = lums.select_nth_unstable_by(q1_idx, f32::total_cmp);
                *cell_val = *q1;
            }
        }
    }

    let corners = [
        patch_sky[0][0],
        patch_sky[0][4],
        patch_sky[4][0],
        patch_sky[4][4],
    ];
    let corner_avg = corners.iter().sum::<f32>() / 4.0;
    let corner_min = corners.iter().copied().fold(f32::INFINITY, f32::min);
    let corner_max = corners.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let corner_spread = corner_max - corner_min;

    let mut left_edge = [patch_sky[0][0], patch_sky[1][0], patch_sky[2][0], patch_sky[3][0], patch_sky[4][0]];
    let mut right_edge = [patch_sky[0][4], patch_sky[1][4], patch_sky[2][4], patch_sky[3][4], patch_sky[4][4]];
    let mut top_edge = [patch_sky[0][0], patch_sky[0][1], patch_sky[0][2], patch_sky[0][3], patch_sky[0][4]];
    let mut bot_edge = [patch_sky[4][0], patch_sky[4][1], patch_sky[4][2], patch_sky[4][3], patch_sky[4][4]];
    let lr_delta = (median_in_place(&mut left_edge) - median_in_place(&mut right_edge)).abs();
    let tb_delta = (median_in_place(&mut top_edge) - median_in_place(&mut bot_edge)).abs();
    let side_delta = lr_delta.max(tb_delta);

    let inner_ring = [
        patch_sky[1][1],
        patch_sky[1][2],
        patch_sky[1][3],
        patch_sky[2][1],
        patch_sky[2][3],
        patch_sky[3][1],
        patch_sky[3][2],
        patch_sky[3][3],
    ];
    let inner_avg = inner_ring.iter().sum::<f32>() / inner_ring.len() as f32;
    let radial_thresh = (avg_med * 0.14).max(0.010);
    let linear_thresh = (avg_med * 0.18).max(0.012);

    if side_delta > (linear_thresh * 1.4).max(0.025) {
        findings.push(ImageDiagnostic {
            id: "side-light-pollution",
            title: "Strong side / edge light pollution glow".to_owned(),
            severity: DiagnosticSeverity::Action,
            measured: format!("Edge sky difference: L/R {lr_delta:.4}, T/B {tb_delta:.4}"),
            cause: "Horizon streetlights, nearby lamps, or the Moon lit one side of the frame.",
            fix_step: Some(PipelineStep::BackgroundExtraction),
            fix_action: "Use the 'Heavy Side Light Pollution' preset or Step 5 Vignette + Glow with Pollution Map ON.",
            capture_tip: "Wait until your target rises higher from the horizon or add a lens dew shield to block stray side light.",
            recommended_preset: Some(PresetId::HeavyLightPollution),
        });
    } else if inner_avg - corner_avg > radial_thresh && corner_spread < (inner_avg - corner_avg) * 1.4 {
        findings.push(ImageDiagnostic {
            id: "vignetting-dark-corners",
            title: "Dark corners (lens vignetting)".to_owned(),
            severity: DiagnosticSeverity::Warning,
            measured: format!("Center ring sky {inner_avg:.4} vs corners avg {corner_avg:.4}"),
            cause: "The lens or scope illuminates the center brighter than the corners when Flats are missing.",
            fix_step: Some(PipelineStep::BackgroundExtraction),
            fix_action: "In Step 5, click Auto or switch Mode to 'Vignette + Glow' with Thin-Plate RBF.",
            capture_tip: "Shoot 20-30 Flat frames at the end of your session without rotating the camera.",
            recommended_preset: Some(PresetId::HeavyLightPollution),
        });
    } else if corner_avg - inner_avg > radial_thresh
        && corner_spread < (corner_avg - inner_avg) * 1.4
    {
        findings.push(ImageDiagnostic {
            id: "overcorrected-flats",
            title: "Bright corners from over-corrected Flats".to_owned(),
            severity: DiagnosticSeverity::Warning,
            measured: format!("Corners avg {corner_avg:.4} vs inner ring sky {inner_avg:.4}"),
            cause: "Flat frames divided without matching Bias/Dark-Flats left the corners too bright.",
            fix_step: Some(PipelineStep::BackgroundExtraction),
            fix_action: "Enable Step 5 Background Extraction (RBF) and remove samples sitting on the nebula.",
            capture_tip: "Calibrate master Flats with Bias or Dark-Flats and check for stray light leaks.",
            recommended_preset: Some(PresetId::HeavyLightPollution),
        });
    } else if corner_spread > linear_thresh {
        findings.push(ImageDiagnostic {
            id: "sky-gradient",
            title: "Uneven sky / light-pollution gradient".to_owned(),
            severity: DiagnosticSeverity::Warning,
            measured: format!("Corner sky span {corner_min:.4}..{corner_max:.4} (delta {corner_spread:.4})"),
            cause: "Moonlight scatter or city glow created a slope across the sky.",
            fix_step: Some(PipelineStep::BackgroundExtraction),
            fix_action: "Turn on Step 5 Background Extraction (Subtract or Vignette + Glow with RBF).",
            capture_tip: "Imaging higher above horizon light domes helps keep backgrounds flatter.",
            recommended_preset: Some(PresetId::HeavyLightPollution),
        });
    }
}

fn check_clipping_and_noise(
    image: &AstroImage,
    avg_med: f32,
    avg_mad: f32,
    findings: &mut Vec<ImageDiagnostic>,
) {
    let n = image.pixel_count();
    let stride = (n / 120_000).max(1);
    let mut clipped_black = 0_usize;
    let mut blown_white = 0_usize;
    let mut sampled = 0_usize;

    for i in (0..n).step_by(stride) {
        let r = image.r[i];
        let g = image.g[i];
        let b = image.b[i];
        if r <= 0.0002 && g <= 0.0002 && b <= 0.0002 {
            clipped_black += 1;
        }
        if r.max(g).max(b) >= 0.985 {
            blown_white += 1;
        }
        sampled += 1;
    }

    if sampled > 0 {
        let black_frac = clipped_black as f32 / sampled as f32;
        if black_frac > 0.03 {
            findings.push(ImageDiagnostic {
                id: "clipped-blacks",
                title: "Pure-black clipped shadows".to_owned(),
                severity: DiagnosticSeverity::Warning,
                measured: format!("{:.1}% of sampled pixels at zero", black_frac * 100.0),
                cause: "Shadows were pushed to zero, erasing subtle outer dust.",
                fix_step: Some(PipelineStep::StretchGhs),
                fix_action: "Lower Black Point (BP) in Step 11 or raise Shadow Floor in Step 5.",
                capture_tip: "Keep camera Offset high enough that the sky peak sits clear of the left wall.",
                recommended_preset: Some(PresetId::NoisyShortExposure),
            });
        }

        let white_frac = blown_white as f32 / sampled as f32;
        if white_frac > 0.004 {
            findings.push(ImageDiagnostic {
                id: "blown-highlights",
                title: "Clipped bright cores / highlights".to_owned(),
                severity: DiagnosticSeverity::Warning,
                measured: format!("{:.2}% of sampled pixels >= 0.985", white_frac * 100.0),
                cause: "Bright cores (like Orion or Andromeda) hit the top of the histogram.",
                fix_step: Some(PipelineStep::StretchGhs),
                fix_action: "Raise Highlight Protection (HP) in Step 11 or try the 'Bright Core HDR' preset.",
                capture_tip: "Mix in a few short 10s exposures for bright nebula cores alongside longer subs.",
                recommended_preset: Some(PresetId::BrightCoreHdr),
            });
        }
    }

    let w = image.width as usize;
    let h = image.height as usize;
    let sky_cap = (avg_med + 2.5 * avg_mad).max(0.02);
    let step_y = (h / 120).max(1);
    let step_x = (w / 160).max(1);
    let mut lum_diffs = Vec::with_capacity(8000);
    let mut chroma_diffs = Vec::with_capacity(8000);

    for y in (0..h).step_by(step_y) {
        let row = y * w;
        for x in (0..w.saturating_sub(1)).step_by(step_x) {
            let i0 = row + x;
            let i1 = i0 + 1;
            let l0 = rec709_luma([image.r[i0], image.g[i0], image.b[i0]]);
            if l0 <= sky_cap {
                let l1 = rec709_luma([image.r[i1], image.g[i1], image.b[i1]]);
                let dg_r = ((image.r[i0] - image.g[i0]) - (image.r[i1] - image.g[i1])).abs();
                let dg_b = ((image.b[i0] - image.g[i0]) - (image.b[i1] - image.g[i1])).abs();
                lum_diffs.push((l0 - l1).abs());
                chroma_diffs.push(0.5 * (dg_r + dg_b));
            }
        }
    }

    if lum_diffs.len() >= 32 {
        let mid = lum_diffs.len() / 2;
        let (_, l_med, _) = lum_diffs.select_nth_unstable_by(mid, f32::total_cmp);
        let (_, c_med, _) = chroma_diffs.select_nth_unstable_by(mid, f32::total_cmp);
        let luma_sigma = *l_med * 1.048;
        let chroma_sigma = *c_med * 1.048;
        if luma_sigma > 0.012 || chroma_sigma > 0.012 {
            findings.push(ImageDiagnostic {
                id: "background-noise",
                title: "Noticeable sky grain / color speckle".to_owned(),
                severity: DiagnosticSeverity::Warning,
                measured: format!("Sky luma sigma {luma_sigma:.4}, chroma sigma {chroma_sigma:.4}"),
                cause: "Short total exposure time, warm sensor night, or high ISO.",
                fix_step: Some(PipelineStep::Denoise),
                fix_action: "Turn on Step 10 Linear Denoise (6-scale) & Step 12 Chroma Cleanup, or use 'Noisy / Short Exposure'.",
                capture_tip: "Stack more total exposure time and dither every few frames if guiding.",
                recommended_preset: Some(PresetId::NoisyShortExposure),
            });
        }
    }
}

fn check_pre_stretched_source(
    image: &AstroImage,
    stats: &ImageStats,
    avg_med: f32,
    findings: &mut Vec<ImageDiagnostic>,
) {
    if is_likely_pre_stretched(image, stats) {
        findings.push(ImageDiagnostic {
            id: "pre-stretched-input",
            title: "Already-stretched photo detected".to_owned(),
            severity: DiagnosticSeverity::Info,
            measured: format!("Source {} | Mean channel median {avg_med:.3}", image.color_space.label()),
            cause: "This file already looks bright (typical of JPEGs, PNGs, or phone Night Mode shots).",
            fix_step: Some(PipelineStep::ChromaCleanup),
            fix_action: "Keep Auto-STF (A) off and try Step 5 Background, Step 12 Chroma NR, Step 16 Vibrance, or 'Stretched Photo'.",
            capture_tip: "When available, shooting RAW (DNG) or 16-bit FITS gives much more room to stretch.",
            recommended_preset: Some(PresetId::PreStretchedPhoto),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};
    use crate::stats::compute_stats;

    fn solid_img(w: u32, h: u32, rgb: [f32; 3], space: ColorSpace) -> AstroImage {
        let n = (w * h) as usize;
        AstroImage::from_planes(
            w,
            h,
            vec![rgb[0]; n],
            vec![rgb[1]; n],
            vec![rgb[2]; n],
            space,
            ImageMetadata::default(),
        )
        .unwrap()
    }

    #[test]
    fn detects_green_cast_magenta_cast_clipped_blacks_and_blown_core() {
        let mut img = solid_img(64, 64, [0.02, 0.06, 0.02], ColorSpace::Linear);
        for i in 0..300 {
            img.r[i] = 0.0;
            img.g[i] = 0.0;
            img.b[i] = 0.0;
        }
        for i in 1000..1100 {
            img.r[i] = 0.995;
            img.g[i] = 0.995;
            img.b[i] = 0.995;
        }
        let stats = compute_stats(&img);
        let diags = diagnose_image(&img, &stats);
        let ids: Vec<&str> = diags.iter().map(|d| d.id).collect();
        assert!(ids.contains(&"green-cast"), "missing green-cast in {ids:?}");
        assert!(ids.contains(&"clipped-blacks"), "missing clipped-blacks in {ids:?}");
        assert!(ids.contains(&"blown-highlights"), "missing blown-highlights in {ids:?}");

        let mag = solid_img(64, 64, [0.06, 0.02, 0.06], ColorSpace::Linear);
        let mag_ids: Vec<&str> = diagnose_image(&mag, &compute_stats(&mag)).iter().map(|d| d.id).collect();
        assert!(mag_ids.contains(&"magenta-cast"), "missing magenta-cast in {mag_ids:?}");
    }

    #[test]
    fn detects_vignetting_and_linear_gradient() {
        let (w, h) = (80, 80);
        let mut vig = solid_img(w, h, [0.08, 0.08, 0.08], ColorSpace::Linear);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let dx = (x as f32 / (w as f32 - 1.0)) - 0.5;
                let dy = (y as f32 / (h as f32 - 1.0)) - 0.5;
                let r2 = dx * dx + dy * dy;
                let val = (0.09 - r2 * 0.14).max(0.01);
                let idx = y * w as usize + x;
                vig.r[idx] = val;
                vig.g[idx] = val;
                vig.b[idx] = val;
            }
        }
        let diags = diagnose_image(&vig, &compute_stats(&vig));
        assert!(diags.iter().any(|d| d.id == "vignetting-dark-corners"));

        let mut grad = solid_img(w, h, [0.03, 0.03, 0.03], ColorSpace::Linear);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let val = 0.02 + 0.06 * (x as f32 / (w as f32 - 1.0));
                let idx = y * w as usize + x;
                grad.r[idx] = val;
                grad.g[idx] = val;
                grad.b[idx] = val;
            }
        }
        let g_diags = diagnose_image(&grad, &compute_stats(&grad));
        assert!(g_diags.iter().any(|d| d.id == "side-light-pollution" || d.id == "sky-gradient"));
    }

    #[test]
    fn detects_un_debayered_checkerboard_and_clean_frame() {
        let (w, h) = (64, 64);
        let mut mono = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = match (x & 1, y & 1) {
                    (0, 0) => 0.18,
                    (1, 1) => 0.02,
                    _ => 0.06,
                };
                mono.push(v);
            }
        }
        let meta = ImageMetadata {
            is_mono_source: true,
            bayer: BayerPattern::None,
            ..Default::default()
        };
        let raw_cfa = AstroImage::from_mono(w, h, mono, ColorSpace::Linear, meta).unwrap();
        let diags = diagnose_image(&raw_cfa, &compute_stats(&raw_cfa));
        assert!(diags.iter().any(|d| d.id == "undebayered-cfa"));

        let clean = solid_img(48, 48, [0.025, 0.025, 0.025], ColorSpace::Linear);
        let clean_diags = diagnose_image(&clean, &compute_stats(&clean));
        assert_eq!(clean_diags.len(), 1);
        assert_eq!(clean_diags[0].id, "clean-baseline");
    }
}
