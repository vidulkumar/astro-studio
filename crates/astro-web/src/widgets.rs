use astro_core::{GhsConfig, ImageStats, StfParams, ghs_scalar, mtf, sample_ghs_curve};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// Draws an interactive logarithmic-height RGB histogram for Step 3 STF preview.
pub fn draw_histogram(
    ui: &mut egui::Ui,
    stats: &ImageStats,
    stf_params: &StfParams,
    show_stretched: bool,
) {
    let desired_size = Vec2::new(ui.available_width().max(180.0), 108.0);
    let (rect, _response) = ui.allocate_exact_size(desired_size, Sense::hover());
    let painter = ui.painter_at(rect);
    paint_histogram_bg(&painter, rect);

    let mut remapped = [[0_u32; 256]; 3];
    for c in 0..3 {
        let ch = stf_params.channels[c];
        let span = (ch.highlights - ch.shadows).max(1e-6);
        for (bin, &count) in stats.histogram[c].iter().enumerate() {
            if count == 0 {
                continue;
            }
            let out_bin = if show_stretched {
                let x = bin as f32 / 255.0;
                let norm = ((x - ch.shadows) / span).clamp(0.0, 1.0);
                let y = mtf(ch.midtones, norm);
                (y * 255.0).round().clamp(0.0, 255.0) as usize
            } else {
                bin
            };
            remapped[c][out_bin] = remapped[c][out_bin].saturating_add(count);
        }
    }

    paint_rgb_hist_curves(&painter, rect, &remapped);
}

/// Interactive Step 10 GHS histogram showing the stretched distribution, transfer curve,
/// and a draggable vertical Symmetry Point (`SP`) marker.
pub fn draw_ghs_histogram(
    ui: &mut egui::Ui,
    stats: &ImageStats,
    ghs: &mut GhsConfig,
) -> bool {
    let desired_size = Vec2::new(ui.available_width().max(180.0), 124.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    paint_histogram_bg(&painter, rect);

    let mut remapped = [[0_u32; 256]; 3];
    for c in 0..3 {
        for (bin, &count) in stats.histogram[c].iter().enumerate() {
            if count == 0 {
                continue;
            }
            let x = bin as f32 / 255.0;
            let y = if ghs.enabled { ghs_scalar(x, ghs) } else { x };
            let out_bin = (y * 255.0).round().clamp(0.0, 255.0) as usize;
            remapped[c][out_bin] = remapped[c][out_bin].saturating_add(count);
        }
    }
    paint_rgb_hist_curves(&painter, rect, &remapped);

    let inner = inner_rect(rect);
    // Draw GHS transfer curve overlay.
    let curve_pts: Vec<Pos2> = sample_ghs_curve(ghs, 72)
        .into_iter()
        .map(|(x, y)| Pos2::new(inner.left() + x * inner.width(), inner.bottom() - y * inner.height()))
        .collect();
    painter.add(egui::Shape::line(
        curve_pts,
        Stroke::new(1.6, Color32::from_rgb(56, 189, 248)),
    ));

    // Draw vertical Symmetry Point (SP) marker.
    let sp_x = inner.left() + ghs.symmetry_point.clamp(0.0, 1.0) * inner.width();
    painter.line_segment(
        [Pos2::new(sp_x, inner.top()), Pos2::new(sp_x, inner.bottom())],
        Stroke::new(1.5, Color32::from_rgb(250, 204, 21)),
    );

    let mut changed = false;
    if (response.dragged() || response.clicked())
        && let Some(pos) = response.interact_pointer_pos()
    {
        let next_sp = ((pos.x - inner.left()) / inner.width().max(1.0)).clamp(0.001, 0.999);
        if (next_sp - ghs.symmetry_point).abs() > 1e-4 {
            ghs.symmetry_point = next_sp;
            ghs.shadow_protection = ghs.shadow_protection.min(next_sp);
            ghs.highlight_protection = ghs.highlight_protection.max(next_sp);
            changed = true;
        }
    }
    changed
}

fn inner_rect(rect: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(rect.left() + 2.0, rect.top() + 4.0),
        Pos2::new(rect.right() - 2.0, rect.bottom() - 2.0),
    )
}

fn paint_histogram_bg(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, 4.0, Color32::from_rgb(9, 12, 18));
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, Color32::from_rgb(38, 46, 64)),
        egui::StrokeKind::Inside,
    );
    let grid_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 105, 135, 38));
    for q in [0.25_f32, 0.5, 0.75] {
        let x = rect.left() + rect.width() * q;
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], grid_stroke);
    }
}

fn paint_rgb_hist_curves(painter: &egui::Painter, rect: Rect, bins: &[[u32; 256]; 3]) {
    let max_log = bins
        .iter()
        .flatten()
        .map(|&v| (v as f32 + 1.0).ln())
        .fold(1.0_f32, f32::max);
    let colors = [
        Color32::from_rgba_unmultiplied(244, 88, 96, 215),
        Color32::from_rgba_unmultiplied(84, 224, 138, 215),
        Color32::from_rgba_unmultiplied(88, 168, 255, 215),
    ];
    let inner = inner_rect(rect);

    for (c, &color) in colors.iter().enumerate() {
        let mut points = Vec::with_capacity(256);
        for (bin, &bin_count) in bins[c].iter().enumerate() {
            let t = bin as f32 / 255.0;
            let h_norm = ((bin_count as f32 + 1.0).ln() / max_log).clamp(0.0, 1.0);
            let x = inner.left() + t * inner.width();
            let y = inner.bottom() - h_norm * inner.height();
            points.push(Pos2::new(x, y));
        }
        painter.add(egui::Shape::line(points, Stroke::new(1.3, color)));
    }
}
