use std::sync::mpsc::Sender;

#[derive(Debug, Clone)]
pub struct OpfsEvent {
    pub label: String,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct OpfsStatus {
    pub available: bool,
    pub total_bytes: u64,
    pub last_checkpoint: Option<String>,
}

pub fn is_opfs_available() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return false;
        };
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroOpfs".into()) else {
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

pub fn save_checkpoint_async(
    key: String,
    bytes: Vec<u8>,
    tx: Sender<OpfsEvent>,
    ctx: egui::Context,
) {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let Some(window) = web_sys::window() else {
                return;
            };
            let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroOpfs".into()) else {
                return;
            };
            let Ok(func_val) = js_sys::Reflect::get(&bridge, &"writeCheckpoint".into()) else {
                return;
            };
            let Some(func) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&func_val) else {
                return;
            };
            let arr = js_sys::Uint8Array::from(bytes.as_slice());
            if let Ok(promise_val) = func.call2(&bridge, &key.clone().into(), &arr)
                && let Ok(promise) = wasm_bindgen::JsCast::dyn_into::<js_sys::Promise>(promise_val)
                && let Ok(total_val) = wasm_bindgen_futures::JsFuture::from(promise).await
            {
                let total_bytes = total_val.as_f64().unwrap_or(0.0).max(0.0) as u64;
                let _ = tx.send(OpfsEvent {
                    label: key,
                    total_bytes,
                });
                ctx.request_repaint();
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(move || {
            let dir = std::env::temp_dir().join("astro-studio-cache");
            if std::fs::create_dir_all(&dir).is_ok() {
                let safe: String = key
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let _ = std::fs::write(dir.join(safe), &bytes);
                let total_bytes = std::fs::read_dir(&dir)
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum();
                let _ = tx.send(OpfsEvent {
                    label: key,
                    total_bytes,
                });
                ctx.request_repaint();
            }
        });
    }
}
