import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';

import { startDesktop } from '../desktop/start.js';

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

void test('the desktop registers fonts in order before mounting the selected theme and panes', async t => {
  for (const [query, prefersDark, dark, split] of [
    ['', false, false, false],
    ['', true, true, false],
    ['?theme=light&split=1', true, false, true],
    ['?theme=dark&split=true', false, true, true],
    ['?theme=system&split=false', true, true, false],
  ]) {
    await t.test(query + ' system dark=' + prefersDark, async t => {
      const requests = [];
      const calls = [];
      t.mock.method(globalThis, 'fetch', async url => {
        requests.push(url);
        return new Response(Uint8Array.of(url.endsWith('latin') ? 1 : 2));
      });
      const wasm = {
        default: async () => calls.push('init'),
        register_web_desktop_font: bytes => calls.push(['font', ...bytes]),
        wasm_desktop_main: (...args) => calls.push(['mount', ...args]),
      };
      const preview = {
        registerFont: bytes => calls.push(['preview', ...bytes]),
      };
      await startDesktop(
        wasm,
        ['/latin', '/mono'],
        query,
        prefersDark,
        preview
      );
      assert.deepEqual(requests, ['/latin', '/mono']);
      assert.deepEqual(calls, [
        'init',
        ['font', 1],
        ['preview', 1],
        ['font', 2],
        ['preview', 2],
        ['mount', dark, split],
      ]);
    });
  }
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
