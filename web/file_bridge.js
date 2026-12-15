(() => {
  const DB_NAME = "astro_studio_handoff";
  const STORE_NAME = "files";
  const STAGED_KEY = "pending";
  const MAX_BROWSER_RASTER_EDGE = 4096;

  let sharedInput = null;
  let activePickResolve = null;

  function ensureFileInput() {
    if (sharedInput && document.body.contains(sharedInput)) {
      return sharedInput;
    }
    const input = document.createElement("input");
    input.id = "astro_file_input";
    input.type = "file";
    // Omit strict accept extensions so mobile iOS/Android file pickers never grey out .fits/.xisf/.dng/.cr2 files.
    input.style.position = "fixed";
    input.style.left = "-9999px";
    input.style.top = "-9999px";
    input.style.width = "1px";
    input.style.height = "1px";
    input.style.opacity = "0";
    document.body.appendChild(input);
    sharedInput = input;
    return input;
  }

  function finishPick(result) {
    if (activePickResolve) {
      const resolve = activePickResolve;
      activePickResolve = null;
      resolve(result);
    }
  }

  function pickImageFile() {
    if (activePickResolve) {
      finishPick(null);
    }
    const input = ensureFileInput();
    input.value = "";

    return new Promise((resolve) => {
      activePickResolve = resolve;
      let settled = false;
      let focusTimer = null;

      const cleanup = () => {
        input.removeEventListener("change", onChange);
        input.removeEventListener("cancel", onCancel);
        window.removeEventListener("focus", onWindowFocus, true);
        if (focusTimer !== null) {
          clearTimeout(focusTimer);
          focusTimer = null;
        }
      };

      const done = (val) => {
        if (settled) return;
        settled = true;
        cleanup();
        finishPick(val);
      };

      const onCancel = () => done(null);

      const onChange = async () => {
        const file = input.files && input.files[0];
        if (!file) {
          done(null);
          return;
        }
        try {
          const buf = await file.arrayBuffer();
          done({
            name: file.name || "image",
            mime: file.type || "",
            bytes: new Uint8Array(buf),
          });
        } catch (err) {
          done({
            name: file.name || "image",
            error: err && err.message ? err.message : String(err),
          });
        }
      };

      const onWindowFocus = () => {
        focusTimer = setTimeout(() => {
          if (!settled && (!input.files || input.files.length === 0)) {
            done(null);
          }
        }, 700);
      };

      input.addEventListener("change", onChange, { once: true });
      input.addEventListener("cancel", onCancel, { once: true });
      window.addEventListener("focus", onWindowFocus, true);

      try {
        input.click();
      } catch (err) {
        done({
          name: "picker",
          error: err && err.message ? err.message : String(err),
        });
      }
    });
  }

  async function decodeViaImgTag(blob) {
    const url = URL.createObjectURL(blob);
    try {
      const img = await new Promise((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error("Unsupported or unreadable image stream"));
        el.src = url;
      });
      return {
        width: img.naturalWidth || img.width,
        height: img.naturalHeight || img.height,
        source: img,
        close: () => {},
      };
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  async function decodeBrowserImage(bytesInput, filename) {
    try {
      const bytes = bytesInput instanceof Uint8Array ? bytesInput : new Uint8Array(bytesInput);
      const blob = new Blob([bytes]);
      let decoded;
      if (typeof createImageBitmap === "function") {
        try {
          const bmp = await createImageBitmap(blob, { imageOrientation: "from-image" });
          decoded = {
            width: bmp.width,
            height: bmp.height,
            source: bmp,
            close: () => bmp.close(),
          };
        } catch {
          decoded = await decodeViaImgTag(blob);
        }
      } else {
        decoded = await decodeViaImgTag(blob);
      }

      try {
        let targetW = decoded.width;
        let targetH = decoded.height;
        if (!targetW || !targetH) {
          return { error: `Zero-sized image in ${filename}` };
        }
        const maxEdge = Math.max(targetW, targetH);
        if (maxEdge > MAX_BROWSER_RASTER_EDGE) {
          const scale = MAX_BROWSER_RASTER_EDGE / maxEdge;
          targetW = Math.max(1, Math.round(targetW * scale));
          targetH = Math.max(1, Math.round(targetH * scale));
        }

        const canvas =
          typeof OffscreenCanvas !== "undefined"
            ? new OffscreenCanvas(targetW, targetH)
            : Object.assign(document.createElement("canvas"), {
                width: targetW,
                height: targetH,
              });
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) {
          return { error: "Canvas 2D context unavailable for raster decode" };
        }
        ctx.drawImage(decoded.source, 0, 0, targetW, targetH);
        const imgData = ctx.getImageData(0, 0, targetW, targetH);
        const ext = (filename.split(".").pop() || "Image").toUpperCase();
        return {
          width: targetW,
          height: targetH,
          rgba: new Uint8Array(
            imgData.data.buffer,
            imgData.data.byteOffset,
            imgData.data.byteLength,
          ),
          formatLabel: `${ext} (8-bit sRGB)`,
        };
      } finally {
        decoded.close();
      }
    } catch (err) {
      return {
        error: err && err.message ? err.message : String(err),
      };
    }
  }

  function openHandoffDb() {
    return new Promise((resolve, reject) => {
      if (typeof indexedDB === "undefined") {
        reject(new Error("IndexedDB unavailable"));
        return;
      }
      const req = indexedDB.open(DB_NAME, 1);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(STORE_NAME)) {
          db.createObjectStore(STORE_NAME);
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error || new Error("IndexedDB open failed"));
    });
  }

  async function stageUpload(file) {
    if (!file) throw new Error("No file selected");
    const buf = await file.arrayBuffer();
    const record = {
      name: file.name || "upload.fits",
      mime: file.type || "",
      bytes: new Uint8Array(buf),
      stagedAt: Date.now(),
    };
    const db = await openHandoffDb();
    try {
      await new Promise((resolve, reject) => {
        const tx = db.transaction(STORE_NAME, "readwrite");
        tx.objectStore(STORE_NAME).put(record, STAGED_KEY);
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error || new Error("Failed to stage upload"));
      });
    } finally {
      db.close();
    }
    return true;
  }

  async function consumeStagedUpload() {
    try {
      const db = await openHandoffDb();
      try {
        return await new Promise((resolve) => {
          const tx = db.transaction(STORE_NAME, "readwrite");
          const store = tx.objectStore(STORE_NAME);
          const getReq = store.get(STAGED_KEY);
          getReq.onsuccess = () => {
            const val = getReq.result || null;
            if (val) store.delete(STAGED_KEY);
            resolve(val);
          };
          getReq.onerror = () => resolve(null);
        });
      } finally {
        db.close();
      }
    } catch {
      return null;
    }
  }

  window.__astroFiles = {
    isAvailable: () => true,
    pickImageFile,
    decodeBrowserImage,
    stageUpload,
    consumeStagedUpload,
  };
})();
