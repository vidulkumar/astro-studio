use crate::image::AstroImage;

const MAX_STAT_SAMPLES: usize = 262_144;
/// Converts sample median absolute deviation to Gaussian-equivalent sigma.
const MAD_SCALE: f32 = 1.4826;

#[derive(Debug, Clone, Copy, Default)]
pub struct ChannelStats {
    pub min: f32,
    pub max: f32,
    pub median: f32,
    pub mad: f32,
}

#[derive(Debug, Clone)]
pub struct ImageStats {
    pub channels: [ChannelStats; 3],
    pub histogram: [[u32; 256]; 3],
    pub sample_count: usize,
}

fn channel_stats(plane: &[f32], stride: usize) -> (ChannelStats, [u32; 256], usize) {
    let mut hist = [0_u32; 256];
    if plane.is_empty() {
        return (ChannelStats::default(), hist, 0);
    }

    let mut samples = Vec::with_capacity((plane.len() / stride).saturating_add(1));
    let mut min_val = f32::INFINITY;
    let mut max_val = f32::NEG_INFINITY;

    for &v in plane.iter().step_by(stride) {
        if !v.is_finite() {
            continue;
        }
        min_val = min_val.min(v);
        max_val = max_val.max(v);
        samples.push(v);

        let bin = (v.clamp(0.0, 1.0) * 255.0).round() as usize;
        hist[bin.min(255)] += 1;
    }

    if samples.is_empty() {
        return (ChannelStats::default(), hist, 0);
    }

    let count = samples.len();
    let mid = count / 2;
    let (_, median_ref, _) = samples.select_nth_unstable_by(mid, f32::total_cmp);
    let median = *median_ref;

    let mut deviations: Vec<f32> = samples.iter().map(|&v| (v - median).abs()).collect();
    let (_, mad_ref, _) = deviations.select_nth_unstable_by(mid, f32::total_cmp);
    let mad = *mad_ref * MAD_SCALE;

    (
        ChannelStats {
            min: min_val,
            max: max_val,
            median,
            mad,
        },
        hist,
        count,
    )
}

/// Computes per-channel strided min, max, median, normalized MAD, and 256-bin histograms.
pub fn compute_stats(img: &AstroImage) -> ImageStats {
    let n = img.pixel_count();
    let stride = (n / MAX_STAT_SAMPLES).max(1);

    let (r_stats, r_hist, count) = channel_stats(&img.r, stride);
    let (g_stats, g_hist, _) = channel_stats(&img.g, stride);
    let (b_stats, b_hist, _) = channel_stats(&img.b, stride);

    ImageStats {
        channels: [r_stats, g_stats, b_stats],
        histogram: [r_hist, g_hist, b_hist],
        sample_count: count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{ColorSpace, ImageMetadata};

    #[test]
    fn median_and_mad_accurate() {
        let r = vec![0.01, 0.02, 0.03, 0.04, 0.90];
        let g = vec![0.02, 0.02, 0.02, 0.02, 0.02];
        let b = vec![0.10, 0.20, 0.30, 0.40, 0.50];
        let img = AstroImage::from_planes(
            5,
            1,
            r,
            g,
            b,
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let stats = compute_stats(&img);
        assert!((stats.channels[0].median - 0.03).abs() < 1e-6);
        assert!((stats.channels[0].mad - 0.01 * MAD_SCALE).abs() < 1e-6);
        assert_eq!(stats.channels[1].mad, 0.0);
        assert!((stats.channels[2].median - 0.30).abs() < 1e-6);
    }
}
