import { createIdbWorkspaceStorage } from '../src/idb-storage.js';

const defaultFonts = [
  'Inter-VariableFont_slnt,wght.ttf',
  'IBMPlexMono-Regular.ttf',
  'IBMPlexMono-Bold.ttf',
  'IBMPlexMono-Italic.ttf',
  'IBMPlexMono-BoldItalic.ttf',
  'NotoSansArabic-Regular.ttf',
  'NotoSansHebrew-Regular.ttf',
].map(name => '/assets/fonts/' + name);

async function fetchFont(url) {
  const response = await fetch(url);
  if (!response.ok)
    throw new Error(`Font ${url} returned HTTP ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

/** @param {IDBDatabase} db */
function readBlobKeys(db) {
  return new Promise((resolve, reject) => {
    const request = db
      .transaction('blobs', 'readonly')
      .objectStore('blobs')
      .getAllKeys();
    request.onsuccess = () => resolve(request.result.map(String));
    request.onerror = () => reject(request.error);
  });
}

/**
 * Opens the IndexedDB document store of each desktop workspace and reads every
 * stored update frame. Returns `null` when the browser gives no IndexedDB, so
 * the desktop runs in memory only.
 *
 * The updates and deletions of each workspace go to IndexedDB in call order.
 * The changes queued in one task go in one transaction per workspace that
 * issues every request at once (`writeDocOpsNow`), so a `flush()` from a
 * `pagehide` handler can commit while the page unloads. A flush also retries
 * writes that paused after a quota failure.
 *
 * @param {string[]} workspaceIds
 * @param {{ indexedDB?: IDBFactory, location?: Location, history?: History }} [env]
 */
export async function openDesktopStore(workspaceIds, env = globalThis) {
  const indexedDB = env.indexedDB;
  if (!indexedDB || typeof indexedDB.open !== 'function') return null;
  /** @type {() => void} */
  let markSeeded = () => {};
  /** @type {Map<string, ReturnType<typeof createIdbWorkspaceStorage>>} */
  const storages = new Map();
  /** @type {Map<string, Map<string, Uint8Array[]>>} */
  const frames = new Map();
  /** @type {Map<string, Map<string, Uint8Array>>} */
  const initialBlobs = new Map();
  try {
    for (const id of workspaceIds) {
      const storage = createIdbWorkspaceStorage({
        flavour: 'local',
        type: 'workspace',
        id,
        indexedDB,
        onDocWriteFailure: () => markSeeded(),
      });
      storages.set(id, storage);
      const db = await storage.open();
      frames.set(id, await storage.getAllDocsRaw());
      const blobs = new Map();
      for (const key of await readBlobKeys(db)) {
        const blob = await storage.getBlob(key);
        if (blob) blobs.set(key, blob.data);
      }
      initialBlobs.set(id, blobs);
    }
  } catch (error) {
    console.error('AFFiNE Desktop keeps this session in memory only', error);
    for (const storage of storages.values()) storage.close();
    return null;
  }

  /** @typedef {{ docId: string, bin: Uint8Array } | { docId: string, delete: true }} DocOp */
  /** Changes of each workspace that no transaction carries yet, in call order. */
  /** @type {Map<string, DocOp[]>} */
  const queued = new Map();
  /** @type {Map<string, Map<string, Uint8Array>>} */
  const pendingBlobs = new Map();
  /** @type {Set<string>} */
  const savingBlobs = new Set();
  /** @type {Set<string>} */
  const pausedBlobWorkspaces = new Set();
  /** Workspaces with new writes since their last save started. */
  /** @type {Set<string>} */
  const ready = new Set();
  /** @type {Set<Promise<void>>} */
  const inFlight = new Set();
  /** @type {Set<Set<Promise<void>>>} */
  const flushes = new Set();
  /** Workspaces that the store held no document of and that no write committed to yet. */
  const unseeded = new Set(workspaceIds.filter(id => !frames.get(id)?.size));
  /** @type {Promise<void>} */
  const seeded = unseeded.size
    ? new Promise(resolve => {
        markSeeded = resolve;
      })
    : Promise.resolve();

  const writeFailed = error => {
    if (error?.name !== 'QuotaExceededError') {
      console.error('AFFiNE Desktop could not save a change', error);
    }
    markSeeded();
  };

  let flushScheduled = false;
  const scheduleFlush = () => {
    if (flushScheduled) return;
    flushScheduled = true;
    queueMicrotask(() => {
      flushScheduled = false;
      writeWorkspaces(ready);
    });
  };

  const wake = id => {
    pausedBlobWorkspaces.delete(id);
    ready.add(id);
    scheduleFlush();
  };

  const enqueue = (workspaceId, op) => {
    const ops = queued.get(workspaceId) ?? [];
    ops.push(op);
    queued.set(workspaceId, ops);
    wake(workspaceId);
  };

  const writeDocs = (storage, id) => {
    const ops = queued.get(id);
    queued.delete(id);
    return ops ? storage.writeDocOpsNow(ops) : storage.retryPausedWrites();
  };

  // Commit the blobs before starting any queued document writes in their workspace.
  // Keep failed entries and newer bytes that arrived during an earlier transaction.
  const writeBlobs = async (storage, id, blobs) => {
    try {
      while (blobs.size) {
        const results = await Promise.allSettled(
          [...blobs].map(async ([key, data]) => {
            await storage.setBlob({
              key,
              data,
              mime: 'application/octet-stream',
            });
            if (blobs.get(key) === data) blobs.delete(key);
          })
        );
        for (const result of results) {
          if (result.status === 'rejected') {
            if (
              result.reason?.name === 'QuotaExceededError' ||
              !ready.has(id)
            ) {
              pausedBlobWorkspaces.add(id);
            }
            throw result.reason;
          }
        }
      }
      pendingBlobs.delete(id);
      ready.delete(id);
      await writeDocs(storage, id);
    } finally {
      savingBlobs.delete(id);
      if (ready.has(id) && !pausedBlobWorkspaces.has(id)) scheduleFlush();
    }
  };

  const writeWorkspaces = ids => {
    for (const id of ids) {
      if (savingBlobs.has(id) || pausedBlobWorkspaces.has(id)) continue;
      ready.delete(id);
      const storage = storages.get(id);
      if (!storage) {
        queued.delete(id);
        pendingBlobs.delete(id);
        writeFailed(new Error(`Unknown desktop workspace ${id}`));
        continue;
      }
      const blobs = pendingBlobs.get(id);
      let write;
      try {
        if (blobs) {
          write = writeBlobs(storage, id, blobs);
          savingBlobs.add(id);
        } else {
          write = writeDocs(storage, id);
        }
      } catch (error) {
        write = Promise.reject(error);
      }
      if (!write) continue;
      const written = write.finally(() => inFlight.delete(written));
      inFlight.add(written);
      for (const writes of flushes) writes.add(written);
      void written.then(() => {
        if (unseeded.delete(id) && !unseeded.size) markSeeded();
      }, writeFailed);
    }
  };

  const flush = () => {
    const writes = new Set(inFlight);
    flushes.add(writes);
    const flushed = (async () => {
      try {
        pausedBlobWorkspaces.clear();
        writeWorkspaces(new Set([...storages.keys(), ...ready]));
        while (writes.size) {
          const batch = [...writes];
          writes.clear();
          await Promise.all(batch);
          writeWorkspaces(ready);
        }
      } finally {
        flushes.delete(writes);
      }
    })();
    void flushed.catch(() => {});
    return flushed;
  };

  return {
    docIds: workspaceId => [...(frames.get(workspaceId)?.keys() ?? [])],
    docFrames: (workspaceId, docId) =>
      frames.get(workspaceId)?.get(docId) ?? [],
    blobIds: workspaceId => [...(initialBlobs.get(workspaceId)?.keys() ?? [])],
    blobBytes: (workspaceId, blobId) =>
      initialBlobs.get(workspaceId)?.get(blobId),
    releaseInitialFrames() {
      frames.clear();
      initialBlobs.clear();
    },
    putBlob(workspaceId, blobId, bytes) {
      const blobs = pendingBlobs.get(workspaceId) ?? new Map();
      blobs.set(blobId, bytes);
      pendingBlobs.set(workspaceId, blobs);
      wake(workspaceId);
    },
    retryBlobWrites() {
      if (pendingBlobs.size) void flush();
    },
    pushUpdate(workspaceId, docId, bin) {
      enqueue(workspaceId, { docId, bin });
    },
    deleteDoc(workspaceId, docId) {
      enqueue(workspaceId, { docId, delete: true });
    },
    setRoute(workspaceId, docId) {
      if (!env.location || !env.history) return;
      const url = new URL(env.location.href);
      url.searchParams.set('workspace', workspaceId);
      if (docId) url.searchParams.set('doc', docId);
      else url.searchParams.delete('doc');
      env.history.replaceState(env.history.state, '', url);
    },
    reportError(message) {
      console.error(
        'AFFiNE Desktop could not open the stored workspaces',
        message
      );
      markSeeded();
    },
    /**
     * Resolves when a write to each workspace that the store held no
     * document of has committed, or after the first failed write.
     */
    seeded,
    /** Starts queued writes now and waits for writes queued during the flush. */
    flush,
  };
}

const DOC_MODE_KEY = 'affine:desktop:default-doc-mode';
const THEME_KEY = 'affine:desktop:theme-preference';

function desktopHost(env, params, media) {
  const read = key => {
    try {
      return env.localStorage?.getItem(key);
    } catch {
      return null;
    }
  };
  const theme = read(THEME_KEY);
  const queryTheme = params.get('theme');
  return {
    defaultDocMode: read(DOC_MODE_KEY) === 'edgeless' ? 'edgeless' : 'page',
    themePreference: ['light', 'dark', 'system'].includes(theme)
      ? theme
      : queryTheme === 'light' || queryTheme === 'dark'
        ? queryTheme
        : 'system',
    savePreferences(mode, preference) {
      try {
        if (mode !== undefined) env.localStorage?.setItem(DOC_MODE_KEY, mode);
        if (preference !== undefined) {
          env.localStorage?.setItem(THEME_KEY, preference);
        }
      } catch {
        // The mounted desktop keeps its settings when browser storage is unavailable.
      }
    },
    onSplitClosed: () => clearDesktopSplit(env),
    watchSystemTheme(callback) {
      media?.addEventListener('change', event => callback(event.matches));
    },
  };
}

export async function startDesktop(
  wasm,
  fontUrls = defaultFonts,
  search,
  prefersDark,
  preview,
  openStore = openDesktopStore,
  locks = globalThis.navigator?.locks,
  env = globalThis
) {
  const [, fonts] = await Promise.all([
    wasm.default(),
    Promise.all(fontUrls.map(fetchFont)),
  ]);
  for (const bytes of fonts) {
    wasm.register_web_desktop_font(bytes);
    preview.registerFont(bytes);
  }
  const params = new URLSearchParams(search);
  const split = params.get('split');
  // Tabs of one origin read the stores and seed the empty workspaces one at a
  // time: a tab holds the lock until its seed writes commit or a write fails.
  // Later tabs can read any seed that committed. Without
  // `navigator.locks`, two seeds merge to the content of one seed.
  const mount = async () => {
    const store = await openStore(wasm.web_desktop_workspace_ids());
    const media = env.matchMedia?.('(prefers-color-scheme: dark)');
    try {
      wasm.wasm_desktop_main(
        media?.matches ?? prefersDark,
        split === 'true' || split === '1',
        params.get('workspace') || undefined,
        params.get('doc') || undefined,
        store ?? undefined,
        Date.now(),
        desktopHost(env, params, media)
      );
    } finally {
      store?.releaseInitialFrames?.();
    }
    await store?.seeded;
    return store;
  };
  return typeof locks?.request === 'function'
    ? locks.request(DESKTOP_START_LOCK, mount)
    : mount();
}

/** Removes a closed split from the current URL without adding a history entry. */
export function clearDesktopSplit(env) {
  const url = new URL(env.location.href);
  if (!url.searchParams.has('split')) return;
  url.searchParams.delete('split');
  env.history.replaceState(env.history.state, '', url);
}

/** Name of the Web Locks API lock that desktop startup holds. */
export const DESKTOP_START_LOCK = 'affine-desktop:start';

/**
 * Writes every queued change of the desktop to IndexedDB before the page is
 * hidden or unloaded.
 *
 * @param {{ flush_web_desktop: () => void }} wasm
 * @param {{ flush: () => Promise<void> } | null} store
 * @param {Window} win
 */
export function flushDesktopOnHide(wasm, store, win) {
  if (!store) return;
  const flush = () => {
    wasm.flush_web_desktop();
    void store.flush();
  };
  win.addEventListener('pagehide', flush);
  win.addEventListener('beforeunload', flush);
  win.document.addEventListener('visibilitychange', () => {
    if (win.document.visibilityState === 'hidden') flush();
  });
}
