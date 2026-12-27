use std::sync::mpsc::Sender;

use egui::DroppedFileHandle;

pub enum PendingFileLoad {
    ReadProgress {
        load_id: u64,
        filename: String,
        loaded: u64,
        total: u64,
    },
    RawBytes {
        load_id: u64,
        filename: String,
        bytes: Vec<u8>,
    },
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    DecodedRgba {
        load_id: u64,
        filename: String,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
        format_label: String,
    },
    Error {
        load_id: u64,
        filename: String,
        message: String,
    },
    ClearLoading {
        load_id: u64,
    },
}

impl PendingFileLoad {
    pub fn load_id(&self) -> u64 {
        match self {
            Self::ReadProgress { load_id, .. }
            | Self::RawBytes { load_id, .. }
            | Self::DecodedRgba { load_id, .. }
            | Self::Error { load_id, .. }
            | Self::ClearLoading { load_id } => *load_id,
        }
    }
}

pub fn trigger_open_file_dialog(load_id: u64, tx: Sender<PendingFileLoad>, ctx: egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast as _;
        use eframe::wasm_bindgen::closure::Closure;

        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroFiles".into()) else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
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

        let tx_prog = tx.clone();
        let ctx_prog = ctx.clone();
        let on_progress = Closure::<dyn FnMut(eframe::wasm_bindgen::JsValue)>::new(
            move |info: eframe::wasm_bindgen::JsValue| {
                let filename = js_sys::Reflect::get(&info, &"filename".into())
                    .ok()
                    .and_then(|v| v.as_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "selected_image".to_owned());
                let loaded = js_sys::Reflect::get(&info, &"loaded".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u64;
                let total = js_sys::Reflect::get(&info, &"total".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u64;
                let _ = tx_prog.send(PendingFileLoad::ReadProgress {
                    load_id,
                    filename,
                    loaded,
                    total,
                });
                ctx_prog.request_repaint();
            },
        );

        // Call pickImageFile synchronously during the click frame so browsers preserve user activation.
        let Ok(promise_val) = pick_fn.call1(&bridge, on_progress.as_ref()) else {
            return;
        };
        let Ok(promise) = promise_val.dyn_into::<js_sys::Promise>() else {
            return;
        };

        wasm_bindgen_futures::spawn_local(async move {
            let _keep_alive = on_progress;
            match wasm_bindgen_futures::JsFuture::from(promise).await {
                Ok(val) if !val.is_null() && !val.is_undefined() => {
                    if let Some(msg) = parse_js_file_payload(load_id, &val, "selected_image") {
                        let _ = tx.send(msg);
                    } else {
                        let _ = tx.send(PendingFileLoad::ClearLoading { load_id });
                    }
                }
                Ok(_) => {
                    let _ = tx.send(PendingFileLoad::ClearLoading { load_id });
                }
                Err(err) => {
                    let _ = tx.send(PendingFileLoad::Error {
                        load_id,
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
                let total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let _ = tx.send(PendingFileLoad::ReadProgress {
                    load_id,
                    filename: filename.clone(),
                    loaded: 0,
                    total,
                });
                ctx.request_repaint();
                let msg = match std::fs::read(&path) {
                    Ok(bytes) => PendingFileLoad::RawBytes {
                        load_id,
                        filename,
                        bytes,
                    },
                    Err(err) => PendingFileLoad::Error {
                        load_id,
                        filename,
                        message: err.to_string(),
                    },
                };
                let _ = tx.send(msg);
                ctx.request_repaint();
            } else {
                let _ = tx.send(PendingFileLoad::ClearLoading { load_id });
                ctx.request_repaint();
            }
        });
    }
}

pub fn trigger_sample_fetch(
    load_id: u64,
    url: String,
    filename: String,
    tx: Sender<PendingFileLoad>,
    ctx: egui::Context,
) {
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast as _;
        use eframe::wasm_bindgen::closure::Closure;

        let Some(window) = web_sys::window() else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
                filename,
                message: "Browser window unavailable.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };
        let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroFiles".into()) else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
                filename,
                message: "Browser file bridge not initialized yet; please try again.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };
        let Ok(fetch_val) = js_sys::Reflect::get(&bridge, &"fetchSampleFile".into()) else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
                filename,
                message: "Sample loader missing from browser file bridge.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };
        let Some(fetch_fn) = fetch_val.dyn_ref::<js_sys::Function>() else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
                filename,
                message: "Invalid sample loader function.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };

        let tx_prog = tx.clone();
        let ctx_prog = ctx.clone();
        let fallback_name = filename.clone();
        let on_progress = Closure::<dyn FnMut(eframe::wasm_bindgen::JsValue)>::new(
            move |info: eframe::wasm_bindgen::JsValue| {
                let name = js_sys::Reflect::get(&info, &"filename".into())
                    .ok()
                    .and_then(|v| v.as_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| fallback_name.clone());
                let loaded = js_sys::Reflect::get(&info, &"loaded".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u64;
                let total = js_sys::Reflect::get(&info, &"total".into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u64;
                let _ = tx_prog.send(PendingFileLoad::ReadProgress {
                    load_id,
                    filename: name,
                    loaded,
                    total,
                });
                ctx_prog.request_repaint();
            },
        );

        let Ok(promise_val) = fetch_fn.call3(
            &bridge,
            &url.into(),
            &filename.clone().into(),
            on_progress.as_ref(),
        ) else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
                filename,
                message: "Could not start sample download.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };
        let Ok(promise) = promise_val.dyn_into::<js_sys::Promise>() else {
            let _ = tx.send(PendingFileLoad::Error {
                load_id,
                filename,
                message: "Sample download did not return a Promise.".to_owned(),
            });
            ctx.request_repaint();
            return;
        };

        wasm_bindgen_futures::spawn_local(async move {
            let _keep_alive = on_progress;
            match wasm_bindgen_futures::JsFuture::from(promise).await {
                Ok(val) if !val.is_null() && !val.is_undefined() => {
                    if let Some(msg) = parse_js_file_payload(load_id, &val, &filename) {
                        let _ = tx.send(msg);
                    } else {
                        let _ = tx.send(PendingFileLoad::Error {
                            load_id,
                            filename,
                            message: "Sample response was empty.".to_owned(),
                        });
                    }
                }
                Ok(_) => {
                    let _ = tx.send(PendingFileLoad::Error {
                        load_id,
                        filename,
                        message: "Sample response was empty.".to_owned(),
                    });
                }
                Err(err) => {
                    let _ = tx.send(PendingFileLoad::Error {
                        load_id,
                        filename,
                        message: format!("Failed to fetch sample: {err:?}"),
                    });
                }
            }
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let rel = url.trim_start_matches('/');
        let path_a = std::path::PathBuf::from("web").join(rel);
        let path_b = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../web")
            .join(rel);
        std::thread::spawn(move || {
            let chosen = if path_a.exists() { path_a } else { path_b };
            let msg = match std::fs::read(&chosen) {
                Ok(bytes) => PendingFileLoad::RawBytes {
                    load_id,
                    filename,
                    bytes,
                },
                Err(err) => PendingFileLoad::Error {
                    load_id,
                    filename,
                    message: format!("Failed to read {}: {err}", chosen.display()),
                },
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }
}

pub fn trigger_browser_image_fallback(
    load_id: u64,
    filename: String,
    bytes: Vec<u8>,
    orig_err: String,
    max_pixels: Option<usize>,
    tx: Sender<PendingFileLoad>,
    ctx: egui::Context,
) {
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast as _;

        wasm_bindgen_futures::spawn_local(async move {
            let Some(window) = web_sys::window() else {
                let _ = tx.send(PendingFileLoad::Error { load_id, filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Ok(bridge) = js_sys::Reflect::get(&window, &"__astroFiles".into()) else {
                let _ = tx.send(PendingFileLoad::Error { load_id, filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Ok(fn_val) = js_sys::Reflect::get(&bridge, &"decodeBrowserImage".into()) else {
                let _ = tx.send(PendingFileLoad::Error { load_id, filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Some(decode_fn) = fn_val.dyn_ref::<js_sys::Function>() else {
                let _ = tx.send(PendingFileLoad::Error { load_id, filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let js_arr = js_sys::Uint8Array::from(bytes.as_slice());
            let max_pixels_js = match max_pixels {
                Some(cap) => eframe::wasm_bindgen::JsValue::from_f64(cap as f64),
                None => eframe::wasm_bindgen::JsValue::UNDEFINED,
            };
            let Ok(p_val) = decode_fn.call3(
                &bridge,
                &js_arr.into(),
                &filename.clone().into(),
                &max_pixels_js,
            ) else {
                let _ = tx.send(PendingFileLoad::Error { load_id, filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let Ok(promise) = p_val.dyn_into::<js_sys::Promise>() else {
                let _ = tx.send(PendingFileLoad::Error { load_id, filename, message: orig_err });
                ctx.request_repaint();
                return;
            };
            let msg = match wasm_bindgen_futures::JsFuture::from(promise).await {
                Ok(res) if !res.is_null() && !res.is_undefined() => {
                    if let Some(err_str) = js_sys::Reflect::get(&res, &"error".into())
                        .ok()
                        .and_then(|v| v.as_string())
                    {
                        let cap_exceeded = js_sys::Reflect::get(&res, &"pixelCapExceeded".into())
                            .ok()
                            .is_some_and(|v| v.is_truthy());
                        let message =
                            if cap_exceeded || err_str.contains("exceeds browser cap") {
                                err_str
                            } else {
                                orig_err
                            };
                        PendingFileLoad::Error {
                            load_id,
                            filename,
                            message,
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
                                load_id,
                                filename,
                                width: w,
                                height: h,
                                rgba8: arr.to_vec(),
                                format_label: fmt,
                            }
                        } else {
                            PendingFileLoad::Error {
                                load_id,
                                filename,
                                message: orig_err,
                            }
                        }
                    }
                }
                _ => PendingFileLoad::Error {
                    load_id,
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
        let _ = (bytes, ctx, max_pixels);
        let _ = tx.send(PendingFileLoad::Error {
            load_id,
            filename,
            message: orig_err,
        });
    }
}

pub fn consume_staged_upload_if_present(
    load_id: u64,
    tx: Sender<PendingFileLoad>,
    ctx: egui::Context,
) -> bool {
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
                    if let Some(msg) = parse_js_file_payload(load_id, &val, "uploaded_image") {
                        let _ = tx.send(msg);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if !sent {
                let _ = tx.send(PendingFileLoad::ClearLoading { load_id });
            }
            ctx.request_repaint();
        });
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (load_id, tx, ctx);
        false
    }
}

#[cfg(target_arch = "wasm32")]
fn parse_js_file_payload(
    load_id: u64,
    val: &eframe::wasm_bindgen::JsValue,
    fallback_name: &str,
) -> Option<PendingFileLoad> {
    let name = js_sys::Reflect::get(val, &"name".into())
        .ok()
        .and_then(|v| v.as_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());
    if let Ok(err_val) = js_sys::Reflect::get(val, &"error".into())
        && let Some(err_str) = err_val.as_string()
    {
        return Some(PendingFileLoad::Error {
            load_id,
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
        load_id,
        filename: name,
        bytes: arr.to_vec(),
    })
}

pub fn process_dropped_file(
    load_id: u64,
    handle: DroppedFileHandle,
    tx: Sender<PendingFileLoad>,
    ctx: egui::Context,
) {
    let filename = handle
        .path()
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "dropped_file".to_owned());

    let _ = tx.send(PendingFileLoad::ReadProgress {
        load_id,
        filename: filename.clone(),
        loaded: 0,
        total: 0,
    });

    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let msg = match handle.bytes_async().await {
                Ok(bytes) => PendingFileLoad::RawBytes {
                    load_id,
                    filename,
                    bytes,
                },
                Err(message) => PendingFileLoad::Error {
                    load_id,
                    filename,
                    message,
                },
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let msg = match handle.bytes() {
            Ok(bytes) => PendingFileLoad::RawBytes {
                load_id,
                filename,
                bytes,
            },
            Err(message) => PendingFileLoad::Error {
                load_id,
                filename,
                message,
            },
        };
        let _ = tx.send(msg);
        ctx.request_repaint();
    }
}
