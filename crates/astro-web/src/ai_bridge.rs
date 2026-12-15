use std::sync::mpsc::Sender;

#[derive(Debug, Clone)]
pub struct AiEvent {
    pub starless_bytes: u64,
    pub denoise_bytes: u64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AiStatus {
    pub available: bool,
    pub webgpu_available: bool,
    pub starless_onnx_bytes: u64,
    pub denoise_onnx_bytes: u64,
    pub last_message: Option<String>,
}

pub fn is_ai_available() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return false;
        };
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroAi".into()) else {
            return false;
        };
        let Ok(func_val) = js_sys::Reflect::get(&bridge, &"isAvailable".into()) else {
            return false;
        };
        if let Some(func) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&func_val)
            && let Ok(res) = func.call0(&bridge)
        {
            return res.as_bool().unwrap_or(false);
        }
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        true
    }
}

pub fn has_webgpu() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return false;
        };
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroAi".into()) else {
            return false;
        };
        let Ok(func_val) = js_sys::Reflect::get(&bridge, &"hasWebGpu".into()) else {
            return false;
        };
        if let Some(func) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&func_val)
            && let Ok(res) = func.call0(&bridge)
        {
            return res.as_bool().unwrap_or(false);
        }
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        true
    }
}

pub fn refresh_cached_models_async(tx: Sender<AiEvent>, ctx: egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let (starless_bytes, denoise_bytes) = query_wasm_model_sizes().await;
            let _ = tx.send(AiEvent {
                starless_bytes,
                denoise_bytes,
                message: None,
            });
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(move || {
            let (starless_bytes, denoise_bytes) = query_native_model_sizes();
            let _ = tx.send(AiEvent {
                starless_bytes,
                denoise_bytes,
                message: None,
            });
            ctx.request_repaint();
        });
    }
}

pub fn pick_and_cache_onnx_model(slot: &'static str, tx: Sender<AiEvent>, ctx: egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let Some(window) = web_sys::window() else {
                return;
            };
            let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroAi".into()) else {
                return;
            };
            let Ok(pick_val) = js_sys::Reflect::get(&bridge, &"pickOnnxFile".into()) else {
                return;
            };
            let Some(pick_fn) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&pick_val)
            else {
                return;
            };
            let Ok(promise_val) = pick_fn.call0(&bridge) else {
                return;
            };
            let Ok(promise) = wasm_bindgen::JsCast::dyn_into::<js_sys::Promise>(promise_val) else {
                return;
            };
            let Ok(picked) = wasm_bindgen_futures::JsFuture::from(promise).await else {
                return;
            };
            if picked.is_null() || picked.is_undefined() {
                return;
            }
            let name = js_sys::Reflect::get(&picked, &"name".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_else(|| format!("{slot}.onnx"));
            let Ok(bytes) = js_sys::Reflect::get(&picked, &"bytes".into()) else {
                return;
            };
            let Ok(save_val) = js_sys::Reflect::get(&bridge, &"saveModelBytes".into()) else {
                return;
            };
            if let Some(save_fn) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&save_val)
                && let Ok(p_val) = save_fn.call2(&bridge, &slot.into(), &bytes)
                && let Ok(p) = wasm_bindgen::JsCast::dyn_into::<js_sys::Promise>(p_val)
                && let Ok(saved_val) = wasm_bindgen_futures::JsFuture::from(p).await
            {
                let saved = saved_val.as_f64().unwrap_or(0.0).max(0.0);
                let (starless_bytes, denoise_bytes) = query_wasm_model_sizes().await;
                let _ = tx.send(AiEvent {
                    starless_bytes,
                    denoise_bytes,
                    message: Some(format!(
                        "Cached ONNX model '{name}' ({:.1} MB) for {slot} in OPFS",
                        saved / (1024.0 * 1024.0)
                    )),
                });
                ctx.request_repaint();
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(move || {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("ONNX Neural Weights", &["onnx"])
                .pick_file()
            else {
                return;
            };
            if let Ok(bytes) = std::fs::read(&path) {
                let dir = native_model_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join(format!("{slot}.onnx")), &bytes);
                let (starless_bytes, denoise_bytes) = query_native_model_sizes();
                let fname = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("{slot}.onnx"));
                let _ = tx.send(AiEvent {
                    starless_bytes,
                    denoise_bytes,
                    message: Some(format!(
                        "Cached ONNX model '{fname}' ({:.1} MB) for {slot}",
                        bytes.len() as f64 / (1024.0 * 1024.0)
                    )),
                });
                ctx.request_repaint();
            }
        });
    }
}

pub fn clear_cached_model(slot: &'static str, tx: Sender<AiEvent>, ctx: egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let Some(window) = web_sys::window() else {
                return;
            };
            let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroAi".into()) else {
                return;
            };
            if let Ok(clear_val) = js_sys::Reflect::get(&bridge, &"clearModel".into())
                && let Some(clear_fn) =
                    wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&clear_val)
                && let Ok(p_val) = clear_fn.call1(&bridge, &slot.into())
                && let Ok(p) = wasm_bindgen::JsCast::dyn_into::<js_sys::Promise>(p_val)
            {
                let _ = wasm_bindgen_futures::JsFuture::from(p).await;
            }
            let (starless_bytes, denoise_bytes) = query_wasm_model_sizes().await;
            let _ = tx.send(AiEvent {
                starless_bytes,
                denoise_bytes,
                message: Some(format!("Cleared cached ONNX weights for {slot}")),
            });
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(move || {
            let _ = std::fs::remove_file(native_model_dir().join(format!("{slot}.onnx")));
            let (starless_bytes, denoise_bytes) = query_native_model_sizes();
            let _ = tx.send(AiEvent {
                starless_bytes,
                denoise_bytes,
                message: Some(format!("Cleared cached ONNX weights for {slot}")),
            });
            ctx.request_repaint();
        });
    }
}

#[cfg(target_arch = "wasm32")]
async fn query_wasm_model_sizes() -> (u64, u64) {
    let Some(window) = web_sys::window() else {
        return (0, 0);
    };
    let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroAi".into()) else {
        return (0, 0);
    };
    let Ok(info_val) = js_sys::Reflect::get(&bridge, &"getCachedModelsInfo".into()) else {
        return (0, 0);
    };
    let Some(info_fn) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&info_val) else {
        return (0, 0);
    };
    let Ok(p_val) = info_fn.call0(&bridge) else {
        return (0, 0);
    };
    let Ok(p) = wasm_bindgen::JsCast::dyn_into::<js_sys::Promise>(p_val) else {
        return (0, 0);
    };
    let Ok(obj) = wasm_bindgen_futures::JsFuture::from(p).await else {
        return (0, 0);
    };
    let starless = js_sys::Reflect::get(&obj, &"starless.onnx".into())
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .max(0.0) as u64;
    let denoise = js_sys::Reflect::get(&obj, &"denoise.onnx".into())
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .max(0.0) as u64;
    (starless, denoise)
}

#[cfg(not(target_arch = "wasm32"))]
fn native_model_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("astro-studio-onnx")
}

#[cfg(not(target_arch = "wasm32"))]
fn query_native_model_sizes() -> (u64, u64) {
    let dir = native_model_dir();
    let starless = std::fs::metadata(dir.join("starless.onnx"))
        .map(|m| m.len())
        .unwrap_or(0);
    let denoise = std::fs::metadata(dir.join("denoise.onnx"))
        .map(|m| m.len())
        .unwrap_or(0);
    (starless, denoise)
}
