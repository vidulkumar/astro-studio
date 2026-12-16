use astro_core::{CurveChannel, FinalAdjustConfig, ImageStats, SplineCurve};
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::theme::ThemeTokens;

/// Interactive Fritsch-Carlson Monotone Cubic-Spline curve editor for Step 17.
pub fn draw_curve_editor(
    ui: &mut egui::Ui,
    stats: Option<&ImageStats>,
    cfg: &mut FinalAdjustConfig,
    active_channel: &mut CurveChannel,
    theme: &ThemeTokens,
) -> (bool, Rect) {
    let mut changed = false;

    ui.horizontal(|ui| {
        for chan in CurveChannel::ALL {
            ui.selectable_value(active_channel, chan, chan.label());
        }
    });

    ui.horizontal(|ui| {
        ui.label(RichText::new("Presets:").small().color(theme.text_secondary));
        let apply_preset = |target: &mut SplineCurve, preset: SplineCurve| -> bool {
            *target = preset;
            true
        };
        let curve = select_curve_mut(cfg, *active_channel);
        if ui.small_button("Linear").clicked() {
            changed |= apply_preset(curve, SplineCurve::identity());
        }
        if ui.small_button("Gentle S").clicked() {
            changed |= apply_preset(curve, SplineCurve::gentle_s_curve());
        }
        if ui.small_button("Contrast S").clicked() {
            changed |= apply_preset(curve, SplineCurve::high_contrast_s());
        }
        if ui.small_button("Shadow Lift").clicked() {
            changed |= apply_preset(curve, SplineCurve::shadow_lift());
        }
    });

    let desired = Vec2::new(ui.available_width().max(190.0), 172.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    paint_curve_backdrop(&painter, rect, theme);

    let inner = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 6.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 6.0),
    );

    if let Some(st) = stats {
        paint_luma_histogram(&painter, inner, st, theme);
    }

    // Diagonal identity guide.
    painter.line_segment(
        [
            Pos2::new(inner.left(), inner.bottom()),
            Pos2::new(inner.right(), inner.top()),
        ],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(148, 163, 184, 70)),
    );

    // Subtle secondary channel previews when editing RGB/L.
    if *active_channel == CurveChannel::Master {
        paint_spline_polyline(&painter, inner, &cfg.red_curve, theme.curve_r.linear_multiply(0.45), 1.0);
        paint_spline_polyline(&painter, inner, &cfg.green_curve, theme.curve_g.linear_multiply(0.45), 1.0);
        paint_spline_polyline(&painter, inner, &cfg.blue_curve, theme.curve_b.linear_multiply(0.45), 1.0);
    }

    let curve_color = match active_channel {
        CurveChannel::Master => theme.curve_master,
        CurveChannel::Red => theme.curve_r,
        CurveChannel::Green => theme.curve_g,
        CurveChannel::Blue => theme.curve_b,
    };

    let curve = select_curve_mut(cfg, *active_channel);
    paint_spline_polyline(&painter, inner, curve, curve_color, 2.0);

    for &[kx, ky] in &curve.points {
        let p = Pos2::new(
            inner.left() + kx * inner.width(),
            inner.bottom() - ky * inner.height(),
        );
        painter.circle_filled(p, 4.5, curve_color);
        painter.circle_stroke(p, 5.5, Stroke::new(1.2, theme.bg_app));
    }

    if response.secondary_clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        let nx = ((pos.x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0);
        if let Some((idx, _)) = curve.points.iter().enumerate().min_by(|(_, a), (_, b)| {
            (a[0] - nx).abs().total_cmp(&(b[0] - nx).abs())
        }) && (curve.points[idx][0] - nx).abs() < 0.08
        {
            curve.remove_interior_point(idx);
            changed = true;
        }
    } else if (response.dragged() || response.clicked())
        && let Some(pos) = response.interact_pointer_pos()
    {
        let nx = ((pos.x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0);
        let ny = ((inner.bottom() - pos.y) / inner.height().max(1.0)).clamp(0.0, 1.0);
        let merge = if response.dragged() { 0.09 } else { 0.045 };
        curve.upsert_point(nx, ny, merge);
        changed = true;
    }

    ui.label(
        RichText::new("Click/drag curve handles; right-click removes interior point.")
            .small()
            .color(theme.text_muted),
    );

    (changed, rect)
}

fn select_curve_mut(cfg: &mut FinalAdjustConfig, chan: CurveChannel) -> &mut SplineCurve {
    match chan {
        CurveChannel::Master => &mut cfg.master_curve,
        CurveChannel::Red => &mut cfg.red_curve,
        CurveChannel::Green => &mut cfg.green_curve,
        CurveChannel::Blue => &mut cfg.blue_curve,
    }
}

fn paint_curve_backdrop(painter: &egui::Painter, rect: Rect, theme: &ThemeTokens) {
    painter.rect_filled(rect, 4.0, theme.bg_canvas);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, theme.border_subtle),
        egui::StrokeKind::Inside,
    );
    let grid = Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 128, 155, 40));
    for q in [0.25_f32, 0.5, 0.75] {
        let x = rect.left() + rect.width() * q;
        let y = rect.top() + rect.height() * q;
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], grid);
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], grid);
    }
}

fn paint_luma_histogram(
    painter: &egui::Painter,
    inner: Rect,
    stats: &ImageStats,
    theme: &ThemeTokens,
) {
    let mut bins = [0.0_f32; 256];
    for (i, dst) in bins.iter_mut().enumerate() {
        let v = (stats.histogram[0][i] + stats.histogram[1][i] + stats.histogram[2][i]) as f32;
        *dst = (v + 1.0).ln();
    }
    let max_log = bins.iter().copied().fold(1.0_f32, f32::max);
    let fill = theme.accent.linear_multiply(0.22);
    let bar_w = (inner.width() / 64.0).max(1.5);
    for chunk in 0..64 {
        let base = chunk * 4;
        let h = 0.25 * (bins[base] + bins[base + 1] + bins[base + 2] + bins[base + 3]) / max_log;
        let x0 = inner.left() + (chunk as f32 / 64.0) * inner.width();
        let top = inner.bottom() - h.clamp(0.0, 1.0) * inner.height();
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + bar_w, inner.bottom())),
            0.0,
            fill,
        );
    }
}

fn paint_spline_polyline(
    painter: &egui::Painter,
    inner: Rect,
    curve: &SplineCurve,
    color: Color32,
    width: f32,
) {
    let steps = 72;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|s| {
            let x = s as f32 / steps as f32;
            let y = curve.eval(x);
            Pos2::new(
                inner.left() + x * inner.width(),
                inner.bottom() - y * inner.height(),
            )
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(width, color)));
}
