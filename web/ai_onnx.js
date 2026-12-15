(() => {
  const MODEL_DIR = "astro-onnx-models";

  function safeKey(slot) {
    return String(slot).replace(/[^a-zA-Z0-9._-]/g, "_") + ".onnx";
  }

  async function getModelDir() {
    if (!navigator.storage || typeof navigator.storage.getDirectory !== "function") {
      return null;
    }
    const root = await navigator.storage.getDirectory();
    return root.getDirectoryHandle(MODEL_DIR, { create: true });
  }

  async function inspectModels() {
    const dir = await getModelDir();
    if (!dir) return {};
    const info = {};
    for await (const [name, handle] of dir.entries()) {
      if (handle.kind === "file") {
        const f = await handle.getFile();
        info[name] = f.size;
      }
    }
    return info;
  }

  window.__astroAi = {
    isAvailable() {
      return Boolean(
        typeof navigator !== "undefined" &&
          navigator.storage &&
          typeof navigator.storage.getDirectory === "function",
      );
    },

    hasWebGpu() {
      return typeof navigator !== "undefined" && Boolean(navigator.gpu);
    },

    async saveModelBytes(slot, bytes) {
      const dir = await getModelDir();
      if (!dir) return 0;
      const fileName = safeKey(slot);
      const fh = await dir.getFileHandle(fileName, { create: true });
      const writable = await fh.createWritable();
      await writable.write(bytes);
      await writable.close();
      return bytes.byteLength || bytes.length || 0;
    },

    async hasCachedModel(slot) {
      const dir = await getModelDir();
      if (!dir) return false;
      try {
        const fh = await dir.getFileHandle(safeKey(slot));
        const file = await fh.getFile();
        return file.size > 0;
      } catch {
        return false;
      }
    },

    async clearModel(slot) {
      const dir = await getModelDir();
      if (!dir) return;
      try {
        await dir.removeEntry(safeKey(slot));
      } catch {
        // Ignore when absent.
      }
    },

    async getCachedModelsInfo() {
      return inspectModels();
    },

    pickOnnxFile() {
      return new Promise((resolve) => {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = ".onnx";
        input.onchange = async () => {
          const file = input.files?.[0];
          if (!file) {
            resolve(null);
            return;
          }
          const buf = new Uint8Array(await file.arrayBuffer());
          resolve({ name: file.name, bytes: buf });
        };
        input.click();
      });
    },
  };
})();
