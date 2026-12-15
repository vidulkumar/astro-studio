(() => {
  const CACHE_DIR = "astro-studio-cache";

  function safeName(key) {
    return String(key).replace(/[^a-zA-Z0-9._-]/g, "_");
  }

  async function getCacheDir() {
    if (!navigator.storage || typeof navigator.storage.getDirectory !== "function") {
      return null;
    }
    const root = await navigator.storage.getDirectory();
    return root.getDirectoryHandle(CACHE_DIR, { create: true });
  }

  async function computeUsage(dir) {
    if (!dir) return 0;
    let total = 0;
    for await (const [, handle] of dir.entries()) {
      if (handle.kind === "file") {
        const f = await handle.getFile();
        total += f.size;
      }
    }
    return total;
  }

  window.__astroOpfs = {
    isAvailable() {
      return Boolean(
        typeof navigator !== "undefined" &&
          navigator.storage &&
          typeof navigator.storage.getDirectory === "function",
      );
    },

    async writeCheckpoint(key, bytes) {
      const dir = await getCacheDir();
      if (!dir) return 0;
      const fh = await dir.getFileHandle(safeName(key), { create: true });
      const writable = await fh.createWritable();
      await writable.write(bytes);
      await writable.close();
      return computeUsage(dir);
    },

    async readCheckpoint(key) {
      const dir = await getCacheDir();
      if (!dir) return null;
      try {
        const fh = await dir.getFileHandle(safeName(key));
        const file = await fh.getFile();
        const buf = await file.arrayBuffer();
        return new Uint8Array(buf);
      } catch {
        return null;
      }
    },

    async clearCheckpoints() {
      if (!navigator.storage || typeof navigator.storage.getDirectory !== "function") {
        return 0;
      }
      const root = await navigator.storage.getDirectory();
      try {
        await root.removeEntry(CACHE_DIR, { recursive: true });
      } catch {
        // Ignore when cache dir does not exist yet.
      }
      return 0;
    },

    async getUsageBytes() {
      const dir = await getCacheDir();
      return computeUsage(dir);
    },
  };
})();
