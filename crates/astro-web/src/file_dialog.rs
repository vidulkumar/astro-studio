use std::sync::mpsc::Sender;

use egui::DroppedFileHandle;

pub enum PendingFileLoad {
    RawBytes {
        filename: String,
        bytes: Vec<u8>,
    },
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    DecodedRgba {
        filename: String,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        format_label: String,
    },
    Error {
        filename: String,
        message: String,
    },
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    ClearLoading,
}

pub fn trigger_open_file_dialog(tx: Sender<PendingFileLoad>, ctx: egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast as _;

        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroFiles".into()) else {
            let _ = tx.send(PendingFileLoad::Error {
                filename: "file_picker".to_owned(),
                message: "Browser upload bridge not initialized yet; please wait a moment and try again.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };
        let Ok(pick_val) = js_sys::Reflect::get(&bridge, &"pickImageFile".into()) else {
            return;
        };
        let Some(pick_fn) = pick_val.dyn_ref::<js_sys::Function>() else {
            return;
        };
        // Call pickImageFile synchronously during the click frame so browsers preserve user activation.
        let Ok(promise_val) = pick_fn.call0(&bridge) else {
            return;
        };
        let Ok(promise) = promise_val.dyn_into::<js_sys::Promise>() else {
            return;
        };

        wasm_bindgen_futures::spawn_local(async move {
            match wasm_bindgen_futures::JsFuture::from(promise).await {
                Ok(val) if !val.is_null() && !val.is_undefined() => {
                    if let Some(msg) = parse_js_file_payload(&val, "selected_image") {
                        let _ = tx.send(msg);
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = tx.send(PendingFileLoad::Error {
                        filename: "selected_image".to_owned(),
                        message: format!("Failed to read selected file: {err:?}"),
                    });
                }
            }
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(move || {
            let exts = astro_io::supported_extensions();
            let picked = rfd::FileDialog::new()
                .add_filter("Astrophotography & Camera RAW", &exts)
                .pick_file();

            if let Some(path) = picked {
                let filename = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "image.fits".to_owned());
                let msg = match std::fs::read(&path) {
                    Ok(bytes) => PendingFileLoad::RawBytes { filename, bytes },
                    Err(err) => PendingFileLoad::Error {
                        filename,
                        message: err.to_string(),
                    },
                };
                let _ = tx.send(msg);
                ctx.request_repaint();
            }
        });
    }
}

pub fn trigger_browser_image_fallback(
    filename: String,
    bytes: Vec<u8>,
    orig_err: String,
    tx: Sender<PendingFileLoad>,
    ctx: egui::Context,
) {
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast as _;

        wasm_bindgen_futures::spawn_local(async move {
            let Some(window) = web_sys::window() else {
                let _ = tx.send(PendingFileLoad::Error { filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroFiles".into()) else {
                let _ = tx.send(PendingFileLoad::Error { filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Ok(fn_val) = js_sys::Reflect::get(&bridge, &"decodeBrowserImage".into()) else {
                let _ = tx.send(PendingFileLoad::Error { filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Some(decode_fn) = fn_val.dyn_ref::<js_sys::Function>() else {
                let _ = tx.send(PendingFileLoad::Error { filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let js_arr = js_sys::Uint8Array::from(bytes.as_slice());
            let Ok(p_val) = decode_fn.call2(&bridge, &js_arr.into(), &filename.clone().into()) else {
                let _ = tx.send(PendingFileLoad::Error { filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Ok(promise) = p_val.dyn_into::<js_sys::Promise>() else {
                let _ = tx.send(PendingFileLoad::Error { filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let msg = match wasm_bindgen_futures::JsFuture::from(promise).await {
                Ok(res) if !res.is_null() && !res.is_undefined() => {
                    if let Some(err_str) = js_sys::Reflect::get(&res, &"error".into())
                        .ok()
                        .and_then(|v| v.as_string())
                    {
                        let _ = err_str;
                        PendingFileLoad::Error {
                            filename,
                            message: orig_err,
                        }
                    } else {
                        let w = js_sys::Reflect::get(&res, &"width".into())
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0) as u32;
                        let h = js_sys::Reflect::get(&res, &"height".into())
                            .ok()
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0) as u32;
                        let fmt = js_sys::Reflect::get(&res, &"formatLabel".into())
                            .ok()
                            .and_then(|v| v.as_string())
                            .unwrap_or_else(|| "Browser Raster (8-bit sRGB)".to_owned());
                        let rgba_val = js_sys::Reflect::get(&res, &"rgba".into()).ok();
                        if let Some(arr) = rgba_val.map(|v| js_sys::Uint8Array::new(&v))
                            && w > 0
                            && h > 0
                            && arr.length() as usize == w as usize * h as usize * 4
                        {
                            PendingFileLoad::DecodedRgba {
                                filename,
                                width: w,
                                height: h,
                                rgba8: arr.to_vec(),
                                format_label: fmt,
                            }
                        } else {
                            PendingFileLoad::Error {
                                filename,
                                message: orig_err,
                            }
                        }
                    }
                }
                _ => PendingFileLoad::Error {
                    filename,
                    message: orig_err,
                },
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (bytes, ctx);
        let _ = tx.send(PendingFileLoad::Error {
            filename,
            message: orig_err,
        });
    }
}

pub fn consume_staged_upload_if_present(tx: Sender<PendingFileLoad>, ctx: egui::Context) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast as _;

        let Some(window) = web_sys::window() else {
            return false;
        };
        let wants_upload = window
            .location()
            .search()
            .ok()
            .is_some_and(|s| s.to_ascii_lowercase().contains("upload=1"));
        if !wants_upload {
            return false;
        }
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroFiles".into()) else {
            return false;
        };
        let Ok(fn_val) = js_sys::Reflect::get(&bridge, &"consumeStagedUpload".into()) else {
            return false;
        };
        let Some(consume_fn) = fn_val.dyn_ref::<js_sys::Function>() else {
            return false;
        };
        let Ok(p_val) = consume_fn.call0(&bridge) else {
            return false;
        };
        let Ok(promise) = p_val.dyn_into::<js_sys::Promise>() else {
            return false;
        };
        wasm_bindgen_futures::spawn_local(async move {
            let sent = match wasm_bindgen_futures::JsFuture::from(promise).await {
                Ok(val) if !val.is_null() && !val.is_undefined() => {
                    if let Some(msg) = parse_js_file_payload(&val, "uploaded_image") {
                        let _ = tx.send(msg);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if !sent {
                let _ = tx.send(PendingFileLoad::ClearLoading);
            }
            ctx.request_repaint();
        });
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (tx, ctx);
        false
    }
}

#[cfg(target_arch = "wasm32")]
fn parse_js_file_payload(val: &eframe::wasm_bindgen::JsValue, fallback_name: &str) -> Option<PendingFileLoad> {
    let name = js_sys::Reflect::get(val, &"name".into())
        .ok()
        .and_then(|v| v.as_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());
    if let Ok(err_val) = js_sys::Reflect::get(val, &"error".into())
        && let Some(err_str) = err_val.as_string()
    {
        return Some(PendingFileLoad::Error {
            filename: name,
            message: err_str,
        });
    }
    let bytes_val = js_sys::Reflect::get(val, &"bytes".into()).ok()?;
    if bytes_val.is_null() || bytes_val.is_undefined() {
        return None;
    }
    let arr = js_sys::Uint8Array::new(&bytes_val);
    Some(PendingFileLoad::RawBytes {
        filename: name,
        bytes: arr.to_vec(),
    })
}

pub fn process_dropped_file(
    handle: DroppedFileHandle,
    tx: Sender<PendingFileLoad>,
    ctx: egui::Context,
) {
    let filename = handle
        .path()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "dropped_file".to_owned());

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let msg = match handle.bytes_async().await {
                Ok(bytes) => PendingFileLoad::RawBytes { filename, bytes },
                Err(message) => PendingFileLoad::Error { filename, message },
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let msg = match handle.bytes() {
            Ok(bytes) => PendingFileLoad::RawBytes { filename, bytes },
            Err(message) => PendingFileLoad::Error { filename, message },
        };
        let _ = tx.send(msg);
        ctx.request_repaint();
    }
}
