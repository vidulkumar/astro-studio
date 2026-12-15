use serde::{Deserialize, Serialize};

use crate::background::{BackgroundConfig, BackgroundResult, extract_background};
use crate::color_cal::{ColorCalConfig, ColorCalResult, calibrate_colors};
use crate::ghs::{GhsConfig, apply_ghs};
use crate::image::AstroImage;
use crate::pipeline::PipelineStep;
use crate::stats::{ImageStats, compute_stats};
use crate::stf::{StfConfig, StfParams, apply_stf_cpu, compute_auto_stf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PipelineParams {
    pub stf: StfConfig,
    pub background: BackgroundConfig,
    pub color_cal: ColorCalConfig,
    pub ghs: GhsConfig,
}

#[derive(Debug, Clone)]
pub struct StageMetric {
    pub step: PipelineStep,
    pub badge: String,
}

/// Non-destructive DAG cache storing the source image and lazily computed Phase 1–2 stages.
pub struct DagPipelineCache {
    source_gen: u64,
    source: AstroImage,

    cached_bg_gen: u64,
    cached_bg_cfg: Option<BackgroundConfig>,
    bg_result: Option<BackgroundResult>,

    cached_cc_gen: u64,
    cached_cc_cfg: Option<ColorCalConfig>,
    cc_result: Option<ColorCalResult>,

    cached_ghs_gen: u64,
    cached_ghs_cfg: Option<GhsConfig>,
    ghs_image: Option<AstroImage>,

    cached_stats_step: Option<PipelineStep>,
    cached_stats_gen: u64,
    cached_stats: Option<ImageStats>,
}

impl DagPipelineCache {
    pub fn new(source: AstroImage, source_gen: u64) -> Self {
        Self {
            source_gen,
            source,
            cached_bg_gen: 0,
            cached_bg_cfg: None,
            bg_result: None,
            cached_cc_gen: 0,
            cached_cc_cfg: None,
            cc_result: None,
            cached_ghs_gen: 0,
            cached_ghs_cfg: None,
            ghs_image: None,
            cached_stats_step: None,
            cached_stats_gen: 0,
            cached_stats: None,
        }
    }

    pub fn set_source(&mut self, source: AstroImage, source_gen: u64) {
        self.source = source;
        self.source_gen = source_gen;
        self.cached_bg_cfg = None;
        self.cached_cc_cfg = None;
        self.cached_ghs_cfg = None;
        self.cached_stats_step = None;
    }

    pub fn source(&self) -> &AstroImage {
        &self.source
    }

    /// Recomputes any dirty upstream DAG nodes needed to view `target_step`.
    pub fn ensure_up_to(&mut self, params: &PipelineParams, target_step: PipelineStep) {
        let need_bg = target_step.number() >= 4;
        let need_cc = target_step.number() >= 6;
        let need_ghs = target_step.number() >= 10;

        let mut bg_dirty = false;
        if need_bg
            && (self.bg_result.is_none()
                || self.cached_bg_gen != self.source_gen
                || self.cached_bg_cfg.as_ref() != Some(&params.background))
        {
            self.bg_result = Some(extract_background(&self.source, &params.background));
            self.cached_bg_gen = self.source_gen;
            self.cached_bg_cfg = Some(params.background.clone());
            bg_dirty = true;
            self.cached_stats_step = None;
        }

        let mut cc_dirty = false;
        if need_cc
            && (bg_dirty
                || self.cc_result.is_none()
                || self.cached_cc_gen != self.source_gen
                || self.cached_cc_cfg.as_ref() != Some(&params.color_cal))
        {
            let input = &self
                .bg_result
                .as_ref()
                .expect("bg evaluated before cc")
                .image;
            self.cc_result = Some(calibrate_colors(input, &params.color_cal));
            self.cached_cc_gen = self.source_gen;
            self.cached_cc_cfg = Some(params.color_cal.clone());
            cc_dirty = true;
            self.cached_stats_step = None;
        }

        if need_ghs
            && (bg_dirty
                || cc_dirty
                || self.ghs_image.is_none()
                || self.cached_ghs_gen != self.source_gen
                || self.cached_ghs_cfg.as_ref() != Some(&params.ghs))
        {
            let input = &self
                .cc_result
                .as_ref()
                .expect("cc evaluated before ghs")
                .image;
            self.ghs_image = Some(apply_ghs(input, &params.ghs));
            self.cached_ghs_gen = self.source_gen;
            self.cached_ghs_cfg = Some(params.ghs);
            self.cached_stats_step = None;
        }
    }

    pub fn image_for_step(&self, step: PipelineStep, show_bg_model: bool) -> &AstroImage {
        match step.number() {
            1..=3 => &self.source,
            4..=5 => self
                .bg_result
                .as_ref()
                .map(|r| if show_bg_model { &r.model_image } else { &r.image })
                .unwrap_or(&self.source),
            6..=9 => self
                .cc_result
                .as_ref()
                .map(|r| &r.image)
                .unwrap_or(&self.source),
            _ => self.ghs_image.as_ref().unwrap_or(&self.source),
        }
    }

    pub fn background_result(&self) -> Option<&BackgroundResult> {
        self.bg_result.as_ref()
    }

    pub fn color_cal_result(&self) -> Option<&ColorCalResult> {
        self.cc_result.as_ref()
    }

    /// Computes stats & display STF params for `step` (caching active step stats).
    pub fn stats_and_stf_for_step(
        &mut self,
        params: &PipelineParams,
        step: PipelineStep,
    ) -> (&ImageStats, StfParams) {
        self.ensure_up_to(params, step);
        if self.cached_stats_step != Some(step) || self.cached_stats_gen != self.source_gen {
            let img = self.image_for_step(step, params.background.show_model_only);
            self.cached_stats = Some(compute_stats(img));
            self.cached_stats_step = Some(step);
            self.cached_stats_gen = self.source_gen;
        }
        let stats = self.cached_stats.as_ref().expect("stats computed");
        let stf = compute_auto_stf(stats, &params.stf);
        (stats, stf)
    }

    pub fn should_apply_stf_view(step: PipelineStep, params: &PipelineParams) -> bool {
        if step == PipelineStep::SingleExposure {
            return false;
        }
        if step == PipelineStep::BackgroundExtraction && params.background.show_model_only {
            return true;
        }
        if step.number() >= 10 && params.ghs.enabled {
            return false;
        }
        params.stf.enabled
    }

    /// Renders a compact RGB8 thumbnail for the Home Journey Grid & Step Progression Filmstrip.
    pub fn render_thumbnail_rgb8(
        &mut self,
        params: &PipelineParams,
        step: PipelineStep,
        max_long_edge: u32,
    ) -> (u32, u32, Vec<u8>) {
        self.ensure_up_to(params, step);
        let apply_stf =
            step != PipelineStep::SingleExposure && !(step.number() >= 10 && params.ghs.enabled);

        let full = self
            .image_for_step(step, false)
            .downscale_proxy(max_long_edge.max(16));
        let stf = if apply_stf {
            let stats = compute_stats(&full);
            Some(compute_auto_stf(&stats, &params.stf))
        } else {
            None
        };

        let mut rgb = Vec::with_capacity(full.pixel_count() * 3);
        for i in 0..full.pixel_count() {
            let p = match &stf {
                Some(p) => apply_stf_cpu([full.r[i], full.g[i], full.b[i]], p),
                None => [full.r[i], full.g[i], full.b[i]],
            };
            rgb.push((p[0].clamp(0.0, 1.0) * 255.0).round() as u8);
            rgb.push((p[1].clamp(0.0, 1.0) * 255.0).round() as u8);
            rgb.push((p[2].clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        (full.width, full.height, rgb)
    }

    pub fn stage_metrics(&mut self, params: &PipelineParams) -> Vec<StageMetric> {
        self.ensure_up_to(params, PipelineStep::StretchGhs);
        let raw_stats = compute_stats(&self.source);
        let bg_badge = self
            .bg_result
            .as_ref()
            .map(|r| {
                let pct = if r.gradient_before > 1e-6 {
                    ((r.gradient_before - r.gradient_after) / r.gradient_before * 100.0)
                        .clamp(-99.0, 99.9)
                } else {
                    0.0
                };
                format!("-{pct:.0}% grad")
            })
            .unwrap_or_default();
        let cc_badge = self
            .cc_result
            .as_ref()
            .map(|r| format!("{} stars", r.star_pixel_count))
            .unwrap_or_default();

        vec![
            StageMetric {
                step: PipelineStep::SingleExposure,
                badge: format!("med {:.3}", raw_stats.channels[0].median),
            },
            StageMetric {
                step: PipelineStep::AutoStretch,
                badge: if params.stf.linked { "Linked" } else { "Unlinked" }.to_owned(),
            },
            StageMetric {
                step: PipelineStep::BackgroundExtraction,
                badge: bg_badge,
            },
            StageMetric {
                step: PipelineStep::ColourCalibration,
                badge: cc_badge,
            },
            StageMetric {
                step: PipelineStep::StretchGhs,
                badge: format!("D={:.1} b={:.1}", params.ghs.stretch_factor, params.ghs.local_intensity),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{SampleTarget, generate_sample_target};

    #[test]
    fn dag_cache_evaluates_all_phase2_stages_and_thumbnails() {
        let img = generate_sample_target(SampleTarget::AndromedaM31, 160, 108);
        let params = PipelineParams::default();
        let mut dag = DagPipelineCache::new(img, 1);
        dag.ensure_up_to(&params, PipelineStep::StretchGhs);

        assert!(dag.background_result().is_some());
        assert!(dag.color_cal_result().is_some());
        assert_eq!(
            dag.image_for_step(PipelineStep::StretchGhs, false).color_space,
            crate::image::ColorSpace::NonLinear
        );

        let (tw, th, bytes) = dag.render_thumbnail_rgb8(&params, PipelineStep::StretchGhs, 96);
        assert_eq!(tw, 96);
        assert_eq!(bytes.len(), (tw * th * 3) as usize);
    }
}
