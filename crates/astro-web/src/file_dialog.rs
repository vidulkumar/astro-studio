use std::sync::mpsc::Sender;

use egui::DroppedFileHandle;

pub struct PendingFileLoad {
    pub filename: String,
    pub bytes: Result<Vec<u8>, String>,
}

pub fn trigger_open_file_dialog(tx: Sender<PendingFileLoad>, ctx: egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        wasm_bindgen_futures::spawn_local(async move {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter(
                    "Astrophotography Images",
                    &["fits", "fit", "fts", "tif", "tiff", "png"],
                )
                .pick_file()
                .await;

            if let Some(handle) = picked {
                let filename = handle.file_name();
                let bytes = handle.read().await;
                let _ = tx.send(PendingFileLoad {
                    filename,
                    bytes: Ok(bytes),
                });
                ctx.request_repaint();
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .add_filter(
                    "Astrophotography Images",
                    &["fits", "fit", "fts", "tif", "tiff", "png"],
                )
                .pick_file();

            if let Some(path) = picked {
                let filename = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "image.fits".to_owned());
                let bytes = std::fs::read(&path).map_err(|err| err.to_string());
                let _ = tx.send(PendingFileLoad { filename, bytes });
                ctx.request_repaint();
            }
        });
    }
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
            let bytes = handle.bytes_async().await;
            let _ = tx.send(PendingFileLoad { filename, bytes });
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let bytes = handle.bytes();
        let _ = tx.send(PendingFileLoad { filename, bytes });
        ctx.request_repaint();
    }
}
