#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_bridge;
mod app;
mod async_events;
mod beginner_ui;
mod curve_widget;
mod export;
mod file_dialog;
mod filmstrip;
mod gallery;
mod inspector;
mod mobile_ui;
mod opfs;
mod pipeline_job;
mod pipeline_runner;
mod samples;
mod sidebar;
mod state;
mod storage;
mod theme;
mod top_bar;
mod ui_common;
mod ui_probe;
mod upload_job;
mod upload_ui;
mod viewport_panel;
mod widgets;

use state::AstroStudioApp;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Astrophoto Studio")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Astrophoto Studio",
        native_options,
        Box::new(|cc| Ok(Box::new(AstroStudioApp::new(cc)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;

    eframe::WebLogger::init(log::LevelFilter::Info).ok();
    let web_options = eframe::WebOptions::default();

    wasm_bindgen_futures::spawn_local(async {
        let window = web_sys::window().expect("no global window exists");
        let document = window.document().expect("should have a document on window");
        let canvas = document
            .get_element_by_id("astro_canvas")
            .expect("missing #astro_canvas")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("#astro_canvas must be an HtmlCanvasElement");

        set_load_stage(&window, 92.0, "Initializing WebGPU / WebGL2 darkroom...");

        let start_result = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(|cc| Ok(Box::new(AstroStudioApp::new(cc)))),
            )
            .await;

        if let Some(overlay) = document.get_element_by_id("loading_overlay") {
            match start_result {
                Ok(()) => {
                    let _ = overlay.set_attribute("style", "display:none");
                }
                Err(err) => {
                    let msg = err.as_string().unwrap_or_else(|| format!("{err:?}"));
                    overlay.set_inner_html(&format!(
                        "<div class='err'>Failed to initialize WebGPU/WebGL2: {msg}</div>"
                    ));
                }
            }
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn set_load_stage(window: &web_sys::Window, pct: f64, msg: &str) {
    if let Ok(val) = js_sys::Reflect::get(window, &"__astroSetLoadStage".into())
        && let Some(func) = eframe::wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&val)
    {
        let _ = func.call2(window, &pct.into(), &msg.into());
    }
}
