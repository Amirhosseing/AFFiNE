import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';

import {
  clearDesktopSplit,
  DESKTOP_START_LOCK,
  flushDesktopOnHide,
  openDesktopStore,
  startDesktop,
} from '../desktop/start.js';
import {
  createIdbWorkspaceStorage,
  openWorkspaceIdb,
} from '../src/idb-storage.js';
import { createBroadcastBus, createMemoryIdbFactory } from './memory-idb.mjs';

globalThis.BroadcastChannel = createBroadcastBus();

void test('both desktop URLs load the desktop host and Wasm module from the same paths', async () => {
  const html = await readFile(
    new URL('../desktop/index.html', import.meta.url),
    'utf8'
  );
  const imports = [...html.matchAll(/(?:from |import\()'([^']+)'/g)].map(
    match => match[1]
  );
  for (const path of ['/desktop', '/desktop/']) {
    assert.deepEqual(
      imports.map(url => new URL(url, 'https://example.org' + path).pathname),
      ['/desktop/start.js', '/preview-workers.js', '/pkg/affine_desktop.js']
    );
  }
});

void test('the desktop registers fonts in order, then, under the start lock, opens its store, mounts the selected theme, panes, and document, and waits until the seeded workspaces are written', async t => {
  for (const [query, prefersDark, preference, split, workspace, doc] of [
    ['', false, 'system', false, undefined, undefined],
    ['', true, 'system', false, undefined, undefined],
    ['?theme=light&split=1', true, 'light', true, undefined, undefined],
    ['?theme=dark&split=true', false, 'dark', true, undefined, undefined],
    [
      '?theme=system&split=false&workspace=ws-b&doc=doc-arch',
      true,
      'system',
      false,
      'ws-b',
      'doc-arch',
    ],
  ]) {
    await t.test(query + ' system dark=' + prefersDark, async t => {
      const requests = [];
      const calls = [];
      const store = {
        docIds: () => [],
        get seeded() {
          calls.push('seeded');
          return Promise.resolve();
        },
      };
      const locks = {
        request: async (name, task) => {
          calls.push(['lock', name]);
          const result = await task();
          calls.push('unlock');
          return result;
        },
      };
      t.mock.method(Date, 'now', () => 42);
      t.mock.method(globalThis, 'fetch', async url => {
        requests.push(url);
        return new Response(Uint8Array.of(url.endsWith('latin') ? 1 : 2));
      });
      const wasm = {
        default: async () => calls.push('init'),
        register_web_desktop_font: bytes => calls.push(['font', ...bytes]),
        web_desktop_workspace_ids: () => ['ws-a', 'ws-b'],
        wasm_desktop_main: (...args) => {
          const host = args.pop();
          assert.equal(typeof host.onSplitClosed, 'function');
          assert.equal(host.themePreference, preference);
          calls.push(['mount', ...args]);
        },
      };
      const preview = {
        registerFont: bytes => calls.push(['preview', ...bytes]),
      };
      const opened = await startDesktop(
        wasm,
        ['/latin', '/mono'],
        query,
        prefersDark,
        preview,
        async ids => {
          calls.push(['store', ...ids]);
          return store;
        },
        locks
      );
      assert.equal(opened, store);
      assert.deepEqual(requests, ['/latin', '/mono']);
      assert.deepEqual(calls, [
        'init',
        ['font', 1],
        ['preview', 1],
        ['font', 2],
        ['preview', 2],
        ['lock', DESKTOP_START_LOCK],
        ['store', 'ws-a', 'ws-b'],
        ['mount', prefersDark, split, workspace, doc, store, 42],
        'seeded',
        'unlock',
      ]);
    });
  }
});

void test('desktop restores saved preferences after a cold mount and forwards live system changes', async () => {
  const media = new EventTarget();
  media.matches = false;
  const stored = new Map();
  const changes = [];
  const env = {
    localStorage: {
      getItem: key => stored.get(key) ?? null,
      setItem: (key, value) => stored.set(key, value),
    },
    matchMedia(query) {
      assert.equal(query, '(prefers-color-scheme: dark)');
      return media;
    },
  };
  const mount = async search => {
    let mounted;
    const wasm = {
      default() {},
      web_desktop_workspace_ids: () => [],
      wasm_desktop_main(
        systemDark,
        _split,
        _workspace,
        _doc,
        _store,
        _now,
        host
      ) {
        mounted = { host, systemDark };
      },
    };
    await startDesktop(
      wasm,
      [],
      search,
      false,
      {},
      async () => null,
      null,
      env
    );
    return mounted;
  };

  const first = await mount('');
  assert.equal(first.host.defaultDocMode, 'page');
  assert.equal(first.host.themePreference, 'system');
  assert.equal(first.systemDark, false);
  first.host.savePreferences(undefined, 'light');
  first.host.savePreferences('edgeless', undefined);

  media.matches = true;
  const second = await mount('?theme=dark');
  assert.equal(second.host.defaultDocMode, 'edgeless');
  assert.equal(second.host.themePreference, 'light');
  assert.equal(second.systemDark, true);
  second.host.watchSystemTheme(dark => changes.push(dark));
  for (const matches of [false, true]) {
    const event = new Event('change');
    event.matches = matches;
    media.dispatchEvent(event);
  }
  assert.deepEqual(changes, [false, true]);
});

void test('closing the final split removes only split from the desktop URL', () => {
  const state = { scroll: 24 };
  const env = {
    location: {
      href: 'https://example.com/desktop/?workspace=ws&doc=page&theme=dark&split=1&split=true#block',
    },
    history: {
      state,
      replaceState(received, title, url) {
        assert.equal(received, state);
        assert.equal(title, '');
        env.location.href = url.href;
        this.calls++;
      },
      calls: 0,
    },
  };
  clearDesktopSplit(env);
  clearDesktopSplit(env);
  assert.equal(env.history.calls, 1);
  assert.equal(
    env.location.href,
    'https://example.com/desktop/?workspace=ws&doc=page&theme=dark#block'
  );
});

void test('an unavailable font stops desktop startup', async t => {
  t.mock.method(
    globalThis,
    'fetch',
    async () => new Response(null, { status: 404 })
  );
  await assert.rejects(
    startDesktop({ default() {} }, ['/missing'], '', false, {}),
    /Font \/missing returned HTTP 404/
  );
});

void test('the desktop writes queued changes when its page is hidden or unloaded', () => {
  const calls = [];
  const win = new EventTarget();
  win.document = new EventTarget();
  win.document.visibilityState = 'visible';
  flushDesktopOnHide(
    { flush_web_desktop: () => calls.push('wasm') },
    { flush: async () => calls.push('store') },
    win
  );
  win.document.dispatchEvent(new Event('visibilitychange'));
  assert.deepEqual(calls, []);
  win.document.visibilityState = 'hidden';
  win.document.dispatchEvent(new Event('visibilitychange'));
  win.dispatchEvent(new Event('pagehide'));
  win.dispatchEvent(new Event('beforeunload'));
  assert.deepEqual(calls, ['wasm', 'store', 'wasm', 'store', 'wasm', 'store']);
});

async function openTestStore(indexedDB) {
  return { store: await openDesktopStore(['ws'], { indexedDB }) };
}

async function storedFrames(indexedDB, docId) {
  const { store } = await openTestStore(indexedDB);
  return store.docFrames('ws', docId).map(bin => [...bin]);
}

void test('desktop startup releases all initial frames after mount or mount failure and keeps writing', async t => {
  for (const fails of [false, true]) {
    await t.test(fails ? 'mount fails' : 'mount succeeds', async () => {
      const indexedDB = createMemoryIdbFactory();
      const { store: seed } = await openTestStore(indexedDB);
      seed.pushUpdate('ws', 'page', Uint8Array.of(1));
      seed.pushUpdate('ws', 'other', Uint8Array.of(2));
      await seed.flush();

      const failure = new Error('mount failed');
      let store;
      const wasm = {
        default() {},
        web_desktop_workspace_ids: () => ['ws'],
        wasm_desktop_main(_dark, _split, _workspace, _doc, mountedStore) {
          store = mountedStore;
          assert.deepEqual(store.docIds('ws').sort(), ['other', 'page']);
          assert.deepEqual(store.docFrames('ws', 'page'), [Uint8Array.of(1)]);
          if (fails) throw failure;
        },
      };
      const startup = startDesktop(wasm, [], '', false, {}, ids =>
        openDesktopStore(ids, { indexedDB })
      );
      if (fails) await assert.rejects(startup, failure);
      else assert.equal(await startup, store);
      assert.deepEqual(store.docIds('ws'), []);
      assert.deepEqual(store.docFrames('ws', 'page'), []);
      assert.deepEqual(store.docFrames('ws', 'other'), []);

      store.pushUpdate('ws', 'page', Uint8Array.of(3));
      store.deleteDoc('ws', 'other');
      await store.flush();
      const { store: reopened } = await openTestStore(indexedDB);
      assert.deepEqual(reopened.docIds('ws'), ['page']);
      assert.deepEqual(reopened.docFrames('ws', 'page'), [
        Uint8Array.of(1),
        Uint8Array.of(3),
      ]);
    });
  }
});

void test('the desktop store applies the updates and deletions of a document in call order', async () => {
  for (const [name, steps, frames] of [
    [
      'update, flush, delete, update',
      ['put 10', 'flush', 'delete', 'put 20'],
      [[20]],
    ],
    ['update, update, delete', ['put 10', 'put 20', 'delete'], []],
    ['update, flush, delete', ['put 10', 'flush', 'delete'], []],
    [
      'delete, update',
      ['put 10', 'flush', 'delete', 'flush', 'put 30'],
      [[30]],
    ],
  ]) {
    const idb = createMemoryIdbFactory();
    const { store } = await openTestStore(idb);
    for (const step of steps) {
      const [op, byte] = step.split(' ');
      if (op === 'put') store.pushUpdate('ws', 'page', Uint8Array.of(+byte));
      else if (op === 'delete') store.deleteDoc('ws', 'page');
      else await store.flush();
    }
    await store.flush();
    assert.deepEqual(await storedFrames(idb, 'page'), frames, name);
  }
});

void test('a second flush resolves after the writes that an earlier flush started', async () => {
  const idb = createMemoryIdbFactory();
  const { store } = await openTestStore(idb);
  store.pushUpdate('ws', 'page', Uint8Array.of(1));
  let firstDone = false;
  const first = store.flush().then(() => {
    firstDone = true;
  });
  await store.flush();
  assert.equal(firstDone, true);
  assert.deepEqual(await storedFrames(idb, 'page'), [[1]]);
  await first;
});

void test('desktop flush waits for a document batch queued during a media save', async t => {
  const indexedDB = createMemoryIdbFactory();
  const db = await openWorkspaceIdb(
    { flavour: 'local', type: 'workspace', id: 'ws' },
    { indexedDB }
  );
  t.after(() => db.close());
  const transaction = db.transaction.bind(db);
  const commits = [Promise.withResolvers(), Promise.withResolvers()];
  let docBatches = 0;
  t.mock.method(db, 'transaction', (stores, mode) => {
    const tx = transaction(stores, mode);
    if (mode === 'readwrite' && !stores.includes('blobData')) {
      const gate = commits[docBatches++];
      const commit = tx.commit.bind(tx);
      tx.commit = () => gate.resolve(commit);
    }
    return tx;
  });
  const store = await openDesktopStore(['ws'], {
    indexedDB: {
      open() {
        const req = { result: db };
        queueMicrotask(() => req.onsuccess());
        return req;
      },
    },
  });
  store.putBlob('ws', 'media', Uint8Array.of(9));
  store.pushUpdate('ws', 'a', Uint8Array.of(1));
  const commitA = await commits[0].promise;
  store.pushUpdate('ws', 'b', Uint8Array.of(2));
  let done = false;
  const flushed = store.flush().then(() => {
    done = true;
  });
  commitA();
  const commitB = await commits[1].promise;
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(done, false);
  commitB();
  await flushed;

  const { store: cold } = await openTestStore(indexedDB);
  assert.deepEqual(cold.docFrames('ws', 'a'), [Uint8Array.of(1)]);
  assert.deepEqual(cold.docFrames('ws', 'b'), [Uint8Array.of(2)]);
  assert.deepEqual(cold.blobBytes('ws', 'media'), Uint8Array.of(9));
});

void test('the desktop store flush resolves after a failed transaction is written again in call order', async t => {
  const errors = [];
  t.mock.method(console, 'error', (...args) => errors.push(args[0]));
  t.mock.method(Date, 'now', () => 1_000);
  const diskFull = async (idb, store) => {
    store.pushUpdate('ws', 'page', Uint8Array.of(2));
    idb.failNextWriteTransaction(new Error('disk full'));
  };
  for (const [name, fail, later, page] of [
    ['the transaction failed', diskFull, [], [[2]]],
    ['the transaction failed before a deletion', diskFull, ['delete'], []],
    [
      'the transaction failed before a deletion and an update',
      diskFull,
      ['delete', 'put 3'],
      [[3]],
    ],
  ]) {
    errors.length = 0;
    const idb = createMemoryIdbFactory();
    const { store } = await openTestStore(idb);
    await fail(idb, store);
    const failed = store.flush();
    store.pushUpdate('ws', 'other', Uint8Array.of(7));
    for (const step of later) {
      if (step === 'delete') store.deleteDoc('ws', 'page');
      else store.pushUpdate('ws', 'page', Uint8Array.of(+step.split(' ')[1]));
    }
    await store.flush();
    await failed;
    assert.deepEqual((await storedFrames(idb, 'page')).sort(), page, name);
    assert.deepEqual(await storedFrames(idb, 'other'), [[7]], name);
    assert.equal(errors.length, 1, name);
  }
});

for (const recovery of ['transient', 'flush', 'pagehide', 'new write']) {
  void test(`the first desktop write failure releases the start lock before recovery by ${recovery}`, async t => {
    const idb = globalThis.indexedDB ?? createMemoryIdbFactory();
    const workspace = `ws-start-${recovery}`;
    const quota = new DOMException('Storage is full', 'QuotaExceededError');
    const transient = recovery === 'transient';
    const releaseRead = Promise.withResolvers();
    const retryRead = Promise.withResolvers();
    const warnings = t.mock.method(console, 'warn', () => {});
    const errors = t.mock.method(console, 'error', () => {});
    let writes = 0;
    let locked = false;
    let firstFlush;
    const locks = {
      async request(name, mount) {
        assert.equal(name, DESKTOP_START_LOCK);
        locked = true;
        try {
          return await mount();
        } finally {
          locked = false;
        }
      },
    };
    const wasm = {
      default() {},
      web_desktop_workspace_ids: () => [workspace],
      wasm_desktop_main(_dark, _split, _workspace, _doc, store) {
        store.pushUpdate(workspace, 'root', Uint8Array.of(1));
        firstFlush = store.flush();
      },
    };
    const db = await openWorkspaceIdb(
      { flavour: 'local', type: 'workspace', id: workspace },
      { indexedDB: idb }
    );
    t.after(() => db.close());
    const transaction = db.transaction.bind(db);
    t.mock.method(db, 'transaction', (stores, mode) => {
      if (mode === 'readwrite' && ++writes === 1 && transient) {
        throw new DOMException('Write failed', 'AbortError');
      }
      const tx = transaction(stores, mode);
      if (mode === 'readwrite' && writes === 1) {
        tx.commit = () => {
          Object.defineProperty(tx, 'error', { value: quota, writable: true });
          tx.abort(quota);
        };
      }
      if (mode === 'readonly' && writes === 1 && transient) {
        Object.defineProperty(tx, 'oncomplete', {
          set(complete) {
            Object.defineProperty(tx, 'oncomplete', {
              value: async event => {
                retryRead.resolve();
                await releaseRead.promise;
                complete(event);
              },
            });
          },
        });
      }
      return tx;
    });
    const openStore = ids =>
      openDesktopStore(ids, {
        indexedDB: {
          open() {
            const req = { result: db };
            queueMicrotask(() => req.onsuccess());
            return req;
          },
        },
      });
    const store = await startDesktop(wasm, [], '', false, {}, openStore, locks);
    assert.equal(locked, false);
    assert.equal(writes, 1);
    if (transient) {
      await retryRead.promise;
      releaseRead.resolve();
      await firstFlush;
      assert.equal(errors.mock.callCount(), 1);
    } else {
      await assert.rejects(firstFlush, quota);
      assert.equal(warnings.mock.callCount(), 1);
      assert.equal(errors.mock.callCount(), 0);
      if (recovery === 'pagehide') {
        const win = new EventTarget();
        win.document = new EventTarget();
        flushDesktopOnHide({ flush_web_desktop() {} }, store, win);
        win.dispatchEvent(new Event('pagehide'));
        assert.equal(
          writes,
          2,
          'pagehide starts the transaction synchronously'
        );
      } else if (recovery === 'new write') {
        store.pushUpdate(workspace, 'root', Uint8Array.of(2));
      }
      await store.flush();
    }
    assert.equal(writes, 2);
    const cold = await openDesktopStore([workspace], { indexedDB: idb });
    assert.deepEqual(
      cold.docFrames(workspace, 'root').map(bin => [...bin]),
      recovery === 'new write' ? [[1], [2]] : [[1]]
    );
  });
}

void test('the desktop store is seeded once a write to each workspace that it held no document of commits', async () => {
  const idb = createMemoryIdbFactory();
  const state = async store => {
    let done = false;
    void store.seeded.then(() => {
      done = true;
    });
    await new Promise(resolve => setImmediate(resolve));
    return done;
  };
  const empty = await openDesktopStore(['ws', 'other'], { indexedDB: idb });
  assert.equal(await state(empty), false, 'nothing written');
  empty.pushUpdate('ws', 'page', Uint8Array.of(1));
  await empty.flush();
  assert.equal(await state(empty), false, 'one of two workspaces written');
  empty.pushUpdate('other', 'page', Uint8Array.of(2));
  await empty.flush();
  assert.equal(await state(empty), true, 'both workspaces written');

  const stored = await openDesktopStore(['ws', 'other'], { indexedDB: idb });
  assert.equal(await state(stored), true, 'the store holds both workspaces');

  const failed = await openDesktopStore(['new'], { indexedDB: idb });
  failed.reportError('the stored documents do not decode');
  assert.equal(await state(failed), true, 'the desktop runs in memory only');
});

const mediaPng = Uint8Array.from(
  Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAcnRFWHRDb21tZW50AHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHibF5f4AAAADUlEQVR4nGOQnHbnPwAE4gKL26X5MQAAAABJRU5ErkJggg==',
    'base64'
  )
);

for (const recovery of ['pagehide', 'new write']) {
  void test(`desktop pauses a quota-blocked workspace and saves concurrent writes after recovery by ${recovery}`, async t => {
    const indexedDB = createMemoryIdbFactory();
    const ids = ['ws-a', 'ws-b'];
    const db = await openWorkspaceIdb(
      { flavour: 'local', type: 'workspace', id: 'ws-a' },
      { indexedDB }
    );
    t.after(() => db.close());
    const transaction = db.transaction.bind(db);
    const quota = new DOMException('Storage is full', 'QuotaExceededError');
    let full = true;
    let finishDocs;
    let holdDocs = true;
    const writes = [];
    t.mock.method(db, 'transaction', (stores, mode) => {
      const tx = transaction(stores, mode);
      if (mode !== 'readwrite') return tx;
      const blob = stores.includes('blobData');
      writes.push(blob ? 'blob' : 'doc');
      if (blob && full) tx.commit = () => tx.abort(quota);
      if (!blob && holdDocs) {
        holdDocs = false;
        finishDocs = tx.commit.bind(tx);
        tx.commit = () => {};
      }
      return tx;
    });
    const store = await openDesktopStore(ids, {
      indexedDB: {
        open(name, version) {
          if (!name.endsWith(':ws-a')) return indexedDB.open(name, version);
          const req = { result: db };
          queueMicrotask(() => req.onsuccess());
          return req;
        },
      },
    });
    const turn = () => new Promise(resolve => setImmediate(resolve));
    const source = 'media';
    const first = Uint8Array.of(4, 5);
    const second = Uint8Array.of(6, 7, 8);

    store.putBlob('ws-a', source, first);
    store.pushUpdate('ws-a', 'page', Uint8Array.of(1));
    await assert.rejects(store.flush(), quota);
    for (let tick = 0; tick < 4; tick++) {
      await turn();
    }
    assert.deepEqual(writes, ['blob']);

    store.pushUpdate('ws-b', 'page', Uint8Array.of(9));
    await turn();
    const paused = await openDesktopStore(ids, { indexedDB });
    assert.deepEqual(paused.docFrames('ws-b', 'page'), [Uint8Array.of(9)]);
    assert.deepEqual(paused.docIds('ws-a'), []);
    assert.deepEqual(paused.blobIds('ws-a'), []);
    assert.deepEqual(writes, ['blob']);

    full = false;
    if (recovery === 'pagehide') {
      const win = new EventTarget();
      win.document = new EventTarget();
      flushDesktopOnHide({ flush_web_desktop() {} }, store, win);
      win.dispatchEvent(new Event('pagehide'));
    } else {
      store.pushUpdate('ws-a', 'page', Uint8Array.of(2));
    }
    await turn();
    assert.deepEqual(writes, ['blob', 'blob', 'doc']);

    store.putBlob('ws-a', source, second);
    store.pushUpdate('ws-a', 'page', Uint8Array.of(3));
    await turn();
    assert.deepEqual(writes, ['blob', 'blob', 'doc']);
    finishDocs();
    await turn();

    assert.deepEqual(writes, ['blob', 'blob', 'doc', 'blob', 'doc']);
    const cold = await openDesktopStore(ids, { indexedDB });
    assert.deepEqual(cold.blobBytes('ws-a', source), second);
    assert.deepEqual(
      cold.docFrames('ws-a', 'page'),
      (recovery === 'new write' ? [1, 2, 3] : [1, 3]).map(n => Uint8Array.of(n))
    );
  });
}

void test('desktop commits each workspace blob before its document and restores the latest bytes at cold mount', async t => {
  const indexedDB = createMemoryIdbFactory();
  const ids = ['ws-a', 'ws-b', 'ws-empty'];
  const openStore = workspaceIds =>
    openDesktopStore(workspaceIds, { indexedDB });
  const db = await openWorkspaceIdb(
    { flavour: 'local', type: 'workspace', id: 'ws-a' },
    { indexedDB }
  );
  const errors = t.mock.method(console, 'error', () => {});
  const transaction = db.transaction.bind(db);
  const failure = new Error('blob transaction aborted');
  const env = {
    indexedDB: {
      open(name, version) {
        if (!name.endsWith(':ws-a')) return indexedDB.open(name, version);
        const req = { result: db };
        queueMicrotask(() => req.onsuccess());
        return req;
      },
    },
  };
  let fail = true;
  t.mock.method(db, 'transaction', (stores, mode) => {
    const tx = transaction(stores, mode);
    if (fail && mode === 'readwrite' && stores.includes('blobData')) {
      fail = false;
      tx.commit = () => tx.abort(failure);
    }
    return tx;
  });
  const store = await openDesktopStore(ids, env);
  const source = 'same-source';
  const otherBytes = Uint8Array.of(7, 8);
  assert.equal(mediaPng.length, 196);

  store.putBlob('ws-a', source, mediaPng);
  store.pushUpdate('ws-a', 'page', Uint8Array.of(1));
  store.putBlob('ws-b', source, otherBytes);
  store.pushUpdate('ws-b', 'page', Uint8Array.of(2));
  await assert.rejects(store.flush(), failure);
  const beforeRetry = await openStore(ids);
  assert.deepEqual(beforeRetry.blobIds('ws-a'), []);
  assert.deepEqual(beforeRetry.docIds('ws-a'), []);

  const win = new EventTarget();
  win.document = new EventTarget();
  flushDesktopOnHide({ flush_web_desktop() {} }, store, win);
  win.dispatchEvent(new Event('pagehide'));
  await store.flush();
  assert.equal(errors.mock.callCount(), 1);

  for (const [id, bytes] of [
    ['ws-a', mediaPng],
    ['ws-b', otherBytes],
  ]) {
    const storage = createIdbWorkspaceStorage({
      flavour: 'local',
      type: 'workspace',
      id,
      indexedDB,
    });
    try {
      assert.deepEqual((await storage.getBlob(source))?.data, bytes);
    } finally {
      storage.close();
    }
  }

  const changed = mediaPng.slice(0, 12);
  store.putBlob('ws-a', source, changed);
  const writing = store.flush();
  store.putBlob('ws-a', source, mediaPng);
  await writing;

  let mountedStore;
  const wasm = {
    default() {},
    web_desktop_workspace_ids: () => ids,
    wasm_desktop_main(_dark, _split, workspace, doc, cold) {
      mountedStore = cold;
      assert.equal(workspace, 'ws-a');
      assert.equal(doc, 'page');
      assert.deepEqual(cold.docFrames('ws-a', 'page'), [Uint8Array.of(1)]);
      assert.deepEqual(cold.blobIds('ws-a'), [source]);
      assert.deepEqual(cold.blobBytes('ws-a', source), mediaPng);
      assert.deepEqual(cold.blobBytes('ws-b', source), otherBytes);
      assert.deepEqual(cold.blobIds('ws-empty'), []);
      cold.pushUpdate('ws-empty', 'root', Uint8Array.of(3));
    },
  };
  assert.equal(
    await startDesktop(
      wasm,
      [],
      '?workspace=ws-a&doc=page',
      false,
      {},
      openStore
    ),
    mountedStore
  );
  assert.deepEqual(mountedStore.blobIds('ws-a'), []);
});

void test('a failed IDB blob request leaves no committed data and can be retried', async () => {
  const indexedDB = createMemoryIdbFactory();
  const storage = createIdbWorkspaceStorage({
    flavour: 'local',
    type: 'workspace',
    id: 'ws',
    indexedDB,
  });
  const failure = new Error('blob request failed');
  const blob = { key: 'image', mime: 'image/png', data: mediaPng };
  try {
    await storage.open();
    indexedDB.failNextWriteTransaction(failure);
    await assert.rejects(storage.setBlob(blob), failure);
    assert.equal(await storage.getBlob(blob.key), null);
    await storage.setBlob(blob);
    assert.deepEqual((await storage.getBlob(blob.key))?.data, mediaPng);
  } finally {
    storage.close();
  }
});

void test('desktop replaces the stale cold URL with the route selected by Wasm', async () => {
  const indexedDB = createMemoryIdbFactory();
  const initial = await openDesktopStore(['ws'], { indexedDB });
  initial.pushUpdate('ws', 'trashed-page', Uint8Array.of(1));
  await initial.flush();

  for (const doc of ['visible-page', undefined]) {
    const location = {
      href: 'https://example.com/desktop/?theme=dark&workspace=ws&doc=trashed-page',
    };
    const history = {
      state: { keep: true },
      replaceState(state, _title, url) {
        assert.equal(state, this.state);
        location.href = url.href;
      },
    };
    const wasm = {
      default() {},
      web_desktop_workspace_ids: () => ['ws'],
      wasm_desktop_main(_dark, _split, workspace, requested, cold) {
        assert.equal(requested, 'trashed-page');
        assert.deepEqual(cold.docFrames(workspace, requested), [
          Uint8Array.of(1),
        ]);
        cold.setRoute(workspace, doc);
      },
    };
    await startDesktop(
      wasm,
      [],
      new URL(location.href).search,
      false,
      {},
      ids => openDesktopStore(ids, { indexedDB, location, history })
    );
    assert.equal(new URL(location.href).searchParams.get('theme'), 'dark');
    assert.equal(new URL(location.href).searchParams.get('doc'), doc ?? null);
  }
});
