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

  async function readFileWithProgress(file, onProgress) {
    const filename = file.name || "image";
    const total = Number.isFinite(file.size) ? file.size : 0;
    const emit = typeof onProgress === "function" ? onProgress : null;
    const startedAt = performance.now();
    let lastEmit = 0;

    if (emit) {
      emit({
        phase: "reading",
        filename,
        loaded: 0,
        total,
        pct: 0,
        startedAt,
      });
    }

    if (typeof file.stream === "function") {
      const reader = file.stream().getReader();
      let buf = new Uint8Array(Math.max(total, 1));
      let offset = 0;
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        const need = offset + value.byteLength;
        if (need > buf.byteLength) {
          const grown = new Uint8Array(Math.max(need, buf.byteLength * 2));
          grown.set(buf.subarray(0, offset));
          buf = grown;
        }
        buf.set(value, offset);
        offset = need;
        const now = performance.now();
        if (emit && now - lastEmit >= 45) {
          lastEmit = now;
          const denom = Math.max(total, offset, 1);
          emit({
            phase: "reading",
            filename,
            loaded: offset,
            total: Math.max(total, offset),
            pct: Math.min(99, Math.round((offset / denom) * 100)),
            startedAt,
          });
        }
      }
      const bytes = offset === buf.byteLength ? buf : buf.subarray(0, offset);
      if (emit) {
        emit({
          phase: "reading",
          filename,
          loaded: bytes.byteLength,
          total: bytes.byteLength,
          pct: 100,
          startedAt,
        });
      }
      return bytes;
    }

    const buf = await file.arrayBuffer();
    const bytes = new Uint8Array(buf);
    if (emit) {
      emit({
        phase: "reading",
        filename,
        loaded: bytes.byteLength,
        total: bytes.byteLength,
        pct: 100,
        startedAt,
      });
    }
    return bytes;
  }

  function pickImageFile(onProgress) {
    if (activePickResolve) {
      finishPick(null);
    }
    const input = ensureFileInput();
    input.value = "";

    return new Promise((resolve) => {
      activePickResolve = resolve;
      let settled = false;
      let focusTimer = null;
      let readingStarted = false;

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
        readingStarted = true;
        if (focusTimer !== null) {
          clearTimeout(focusTimer);
          focusTimer = null;
        }
        try {
          const bytes = await readFileWithProgress(file, onProgress);
          done({
            name: file.name || "image",
            mime: file.type || "",
            bytes,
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
          if (!settled && !readingStarted && (!input.files || input.files.length === 0)) {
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

  async function decodeBrowserImage(bytesInput, filename, maxPixels) {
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
        if (
          typeof maxPixels === "number" &&
          maxPixels > 0 &&
          decoded.width * decoded.height > maxPixels
        ) {
          return {
            error:
              filename +
              " " +
              decoded.width +
              "x" +
              decoded.height +
              " (" +
              ((decoded.width * decoded.height) / 1_000_000).toFixed(1) +
              " MP) exceeds browser cap (" +
              (maxPixels / 1_000_000).toFixed(1) +
              " MP) — use desktop/CLI or resize first",
            pixelCapExceeded: true,
          };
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
          formatLabel:
            maxEdge > MAX_BROWSER_RASTER_EDGE
              ? `${ext} (8-bit sRGB, resized from ${decoded.width}x${decoded.height})`
              : `${ext} (8-bit sRGB)`,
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

  async function stageUpload(file, onProgress) {
    if (!file) throw new Error("No file selected");
    const startedAt = performance.now();
    const bytes = await readFileWithProgress(file, onProgress);
    if (typeof onProgress === "function") {
      onProgress({
        phase: "staging",
        filename: file.name || "upload.fits",
        loaded: bytes.byteLength,
        total: bytes.byteLength,
        pct: 95,
        startedAt,
      });
    }
    const record = {
      name: file.name || "upload.fits",
      mime: file.type || "",
      bytes,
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
    if (typeof onProgress === "function") {
      onProgress({
        phase: "staging",
        filename: record.name,
        loaded: bytes.byteLength,
        total: bytes.byteLength,
        pct: 100,
        startedAt,
      });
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

  async function fetchSampleFile(url, filename, onProgress) {
    const emit = typeof onProgress === "function" ? onProgress : null;
    const startedAt = performance.now();
    let lastEmit = 0;
    const safeName = filename || url.split("/").pop() || "sample.fits.gz";

    if (emit) {
      emit({
        phase: "reading",
        filename: safeName,
        loaded: 0,
        total: 0,
        pct: 0,
        startedAt,
      });
    }

    try {
      const res = await fetch(url);
      if (!res.ok) {
        return {
          name: safeName,
          error: `HTTP ${res.status} loading sample ${safeName}`,
        };
      }
      const total = Number(res.headers.get("content-length") || "0") || 0;
      if (res.body && typeof res.body.getReader === "function") {
        const reader = res.body.getReader();
        const chunks = [];
        let loaded = 0;
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          chunks.push(value);
          loaded += value.byteLength;
          const now = performance.now();
          if (emit && now - lastEmit >= 45) {
            lastEmit = now;
            const denom = Math.max(total, loaded, 1);
            emit({
              phase: "reading",
              filename: safeName,
              loaded,
              total: Math.max(total, loaded),
              pct: Math.min(99, Math.round((loaded / denom) * 100)),
              startedAt,
            });
          }
        }
        const bytes = new Uint8Array(loaded);
        let offset = 0;
        for (const chunk of chunks) {
          bytes.set(chunk, offset);
          offset += chunk.byteLength;
        }
        if (emit) {
          emit({
            phase: "reading",
            filename: safeName,
            loaded,
            total: loaded,
            pct: 100,
            startedAt,
          });
        }
        return { name: safeName, mime: res.headers.get("content-type") || "", bytes };
      }

      const buf = await res.arrayBuffer();
      const bytes = new Uint8Array(buf);
      if (emit) {
        emit({
          phase: "reading",
          filename: safeName,
          loaded: bytes.byteLength,
          total: bytes.byteLength,
          pct: 100,
          startedAt,
        });
      }
      return { name: safeName, mime: res.headers.get("content-type") || "", bytes };
    } catch (err) {
      return {
        name: safeName,
        error: err && err.message ? err.message : String(err),
      };
    }
  }

  window.__astroFiles = {
    isAvailable: () => true,
    pickImageFile,
    decodeBrowserImage,
    stageUpload,
    consumeStagedUpload,
    fetchSampleFile,
  };
})();
