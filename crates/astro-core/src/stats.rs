use crate::image::AstroImage;

const MAX_STAT_SAMPLES: usize = 262_144;
/// Converts sample median absolute deviation to Gaussian-equivalent sigma.
pub const MAD_SCALE: f32 = 1.4826;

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

/// Computes the sample median in place via O(n) selection, ignoring non-finite values.
pub fn median_in_place(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut finite_len = 0usize;
    for i in 0..vals.len() {
        if vals[i].is_finite() {
            if finite_len != i {
                vals.swap(finite_len, i);
            }
            finite_len += 1;
        }
    }
    if finite_len == 0 {
        return 0.0;
    }
    let finite = &mut vals[..finite_len];
    let mid = finite.len() / 2;
    let (_, med, _) = finite.select_nth_unstable_by(mid, f32::total_cmp);
    *med
}

/// Computes median over finite strided samples capped at `max_samples`.
pub fn strided_median(vals: &[f32], max_samples: usize) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let stride = (vals.len() / max_samples.max(1)).max(1);
    let mut sample: Vec<f32> = vals
        .iter()
        .step_by(stride)
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    median_in_place(&mut sample)
}

/// Computes Gaussian-scaled MAD (`1.4826 * median(|x - median(x)|)`) over strided finite samples.
pub fn strided_mad(vals: &[f32], max_samples: usize) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let stride = (vals.len() / max_samples.max(1)).max(1);
    let mut sample: Vec<f32> = vals
        .iter()
        .step_by(stride)
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if sample.is_empty() {
        return 0.0;
    }
    let med = median_in_place(&mut sample);
    for v in &mut sample {
        let d = (*v - med).abs();
        *v = if d.is_finite() { d } else { 0.0 };
    }
    let mad = median_in_place(&mut sample) * MAD_SCALE;
    if mad.is_finite() { mad } else { 0.0 }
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
    let median = median_in_place(&mut samples);
    for v in &mut samples {
        let d = (*v - median).abs();
        *v = if d.is_finite() { d } else { 0.0 };
    }
    let raw_mad = median_in_place(&mut samples) * MAD_SCALE;
    let mad = if raw_mad.is_finite() { raw_mad } else { 0.0 };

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

    #[test]
    fn hostile_non_finite_stats_never_panic_or_return_nan() {
        let mut all_bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        assert_eq!(median_in_place(&mut all_bad), 0.0);

        let mut mixed = [f32::NAN, 0.1, f32::INFINITY, 0.3, f32::NEG_INFINITY, 0.5];
        assert!((median_in_place(&mut mixed) - 0.3).abs() < 1e-6);

        assert!((strided_median(&[f32::NAN, 0.2, 0.4, f32::INFINITY], 16) - 0.4).abs() < 1e-6);
        assert_eq!(strided_median(&[f32::NAN, f32::INFINITY], 16), 0.0);

        let mad = strided_mad(&[f32::NAN, 0.1, 0.2, 0.3, f32::NEG_INFINITY], 16);
        assert!((mad - 0.1 * MAD_SCALE).abs() < 1e-6);
        assert_eq!(strided_mad(&[f32::NAN, f32::INFINITY], 16), 0.0);

        let overflow_mad = strided_mad(&[-f32::MAX, f32::MAX, f32::MAX], 16);
        assert!(overflow_mad.is_finite());

        let img = AstroImage::from_planes(
            4,
            1,
            vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN],
            vec![f32::NAN, 0.1, 0.2, 0.3],
            vec![-f32::MAX, f32::MAX, f32::MAX, 0.0],
            ColorSpace::Linear,
            ImageMetadata::default(),
        )
        .unwrap();
        let stats = compute_stats(&img);
        for ch in &stats.channels {
            assert!(ch.min.is_finite());
            assert!(ch.max.is_finite());
            assert!(ch.median.is_finite());
            assert!(ch.mad.is_finite());
        }
        assert_eq!(stats.sample_count, 0);
        assert!((stats.channels[1].median - 0.2).abs() < 1e-6);
        assert!((stats.channels[1].mad - 0.1 * MAD_SCALE).abs() < 1e-6);
    }
}
