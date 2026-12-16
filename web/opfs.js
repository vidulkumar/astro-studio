(() => {
  const CACHE_DIR = "astro-studio-cache";
  const MAX_CACHE_BYTES = 128 * 1024 * 1024;
  let opQueue = Promise.resolve();

  function enqueueOp(fn) {
    const next = opQueue.then(fn, fn);
    opQueue = next.catch(() => {});
    return next;
  }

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

  async function listEntries(dir) {
    if (!dir) return [];
    const items = [];
    for await (const [name, handle] of dir.entries()) {
      if (handle.kind === "file") {
        const f = await handle.getFile();
        items.push({ name, size: f.size, mtime: f.lastModified || 0 });
      }
    }
    return items;
  }

  async function computeUsage(dir) {
    const items = await listEntries(dir);
    return items.reduce((sum, item) => sum + item.size, 0);
  }

  async function enforceBudget(dir, reserveBytes, protectedKey) {
    const items = await listEntries(dir);
    let total = items.reduce((sum, it) => sum + it.size, 0);
    if (total + reserveBytes <= MAX_CACHE_BYTES) return;
    items.sort((a, b) => a.mtime - b.mtime);
    for (const item of items) {
      if (total + reserveBytes <= MAX_CACHE_BYTES) break;
      if (item.name === protectedKey) continue;
      try {
        await dir.removeEntry(item.name);
        total = Math.max(0, total - item.size);
      } catch {
        // Ignore removal failure under quota pressure.
      }
    }
  }

  window.__astroOpfs = {
    isAvailable() {
      return Boolean(
        typeof navigator !== "undefined" &&
          navigator.storage &&
          typeof navigator.storage.getDirectory === "function",
      );
    },

    writeCheckpoint(key, bytes) {
      return enqueueOp(async () => {
        const dir = await getCacheDir();
        if (!dir) return 0;
        const name = safeName(key);
        const len = bytes ? bytes.byteLength || bytes.length || 0 : 0;
        await enforceBudget(dir, len, name);
        const fh = await dir.getFileHandle(name, { create: true });
        const writable = await fh.createWritable();
        try {
          await writable.write(bytes);
          await writable.close();
        } catch (err) {
          try {
            await writable.abort();
          } catch {
            // ignore
          }
          throw err;
        }
        return computeUsage(dir);
      });
    },

    readCheckpoint(key) {
      return enqueueOp(async () => {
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
      });
    },

    clearCheckpoints() {
      return enqueueOp(async () => {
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
      });
    },

    async getUsageBytes() {
      const dir = await getCacheDir();
      return computeUsage(dir);
    },
  };
})();
