use astro_core::AstroImage;
use astro_io::{encode_jpeg_u8, encode_png_u16, encode_tiff_u16, encode_xisf_f32};

use egui::{RichText, Stroke};

use crate::state::AstroStudioApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Tiff16,
    Png16,
    Xisf32,
    Jpeg8,
}

impl ExportFormat {
    pub const ALL: [Self; 4] = [Self::Tiff16, Self::Png16, Self::Xisf32, Self::Jpeg8];

    pub const fn menu_label(self) -> &'static str {
        match self {
            Self::Tiff16 => "16-bit TIFF (Full Res)",
            Self::Png16 => "16-bit PNG (Full Res)",
            Self::Xisf32 => "32-bit Float XISF",
            Self::Jpeg8 => "8-bit JPEG (95%)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Tiff16 => "16-bit TIFF",
            Self::Png16 => "16-bit PNG",
            Self::Xisf32 => "32-bit XISF",
            Self::Jpeg8 => "JPEG 95%",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Tiff16 => "tiff",
            Self::Png16 => "png",
            Self::Xisf32 => "xisf",
            Self::Jpeg8 => "jpg",
        }
    }

    pub const fn mime(self) -> &'static str {
        match self {
            Self::Tiff16 => "image/tiff",
            Self::Png16 => "image/png",
            Self::Xisf32 => "application/octet-stream",
            Self::Jpeg8 => "image/jpeg",
        }
    }
}

pub fn render_export_menu(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let theme = app.theme();
    let mut chosen: Option<ExportFormat> = None;
    let menu_resp = ui.scope(|ui| {
        let vis = &mut ui.style_mut().visuals;
        vis.widgets.inactive.weak_bg_fill = theme.primary_cta;
        vis.widgets.inactive.bg_fill = theme.primary_cta;
        vis.widgets.inactive.fg_stroke.color = theme.primary_cta_text;
        vis.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.primary_cta);
        vis.widgets.hovered.weak_bg_fill = theme.primary_cta;
        vis.widgets.hovered.bg_fill = theme.primary_cta;
        vis.widgets.hovered.fg_stroke.color = theme.primary_cta_text;
        vis.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.info_amber);
        vis.widgets.active.weak_bg_fill = theme.accent_fill;
        vis.widgets.active.bg_fill = theme.accent_fill;
        ui.menu_button(
            RichText::new("Export ▾")
                .small()
                .strong()
                .color(theme.primary_cta_text),
            |ui| {
                ui.set_min_width(185.0);
                for fmt in ExportFormat::ALL {
                    if ui.button(fmt.menu_label()).clicked() {
                        chosen = Some(fmt);
                        ui.close();
                    }
                }
            },
        )
    });
    app.ui_probe
        .record_rect("top_export_btn", menu_resp.inner.response.rect);
    if let Some(fmt) = chosen {
        app.export_current_full_res(fmt, ctx);
    }
}

pub fn render_export_buttons(app: &mut AstroStudioApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    ui.horizontal_wrapped(|ui| {
        for fmt in ExportFormat::ALL {
            if ui.button(fmt.short_label()).clicked() {
                app.export_current_full_res(fmt, ctx);
            }
        }
    });
}

pub fn export_image(image: &AstroImage, base_name: &str, format: ExportFormat) -> Result<String, String> {
    let clean_stem = base_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(base_name);
    let filename = format!("{clean_stem}_astro_studio.{}", format.extension());

    let bytes = match format {
        ExportFormat::Tiff16 => encode_tiff_u16(image).map_err(|e| e.to_string())?,
        ExportFormat::Png16 => encode_png_u16(image).map_err(|e| e.to_string())?,
        ExportFormat::Xisf32 => encode_xisf_f32(image),
        ExportFormat::Jpeg8 => encode_jpeg_u8(image, 95).map_err(|e| e.to_string())?,
    };

    #[cfg(target_arch = "wasm32")]
    {
        trigger_browser_download(&filename, format.mime(), &bytes)?;
        Ok(format!(
            "Downloaded {filename} ({:.1} MB)",
            bytes.len() as f64 / (1024.0 * 1024.0)
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = format.mime();
        let saved = rfd::FileDialog::new()
            .set_file_name(&filename)
            .add_filter(format.extension().to_uppercase(), &[format.extension()])
            .save_file();
        if let Some(path) = saved {
            std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
            Ok(format!("Exported {}", path.display()))
        } else {
            Ok("Export cancelled".to_owned())
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn trigger_browser_download(filename: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    use wasm_bindgen::JsCast as _;

    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::of1(&array.into());
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type(mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &bag)
        .map_err(|e| format!("{e:?}"))?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))?;
    let anchor = document
        .create_element("a")
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .map_err(|e| format!("{e:?}"))?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor.click();
    let url_to_revoke = url.clone();
    let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url_to_revoke);
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        cb.unchecked_ref(),
        10_000,
    );
    Ok(())
}
