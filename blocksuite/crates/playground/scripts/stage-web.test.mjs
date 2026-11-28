import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import {
  buildWorkerAssetsMap,
  stagePlaygroundWeb,
  WORKER_KINDS,
} from './stage-web.mjs';

test('stagePlaygroundWeb stages all four worker scripts, wasm binaries, CSP frame-src, and full __AFFINE_WORKER_ASSETS__', () => {
  const workDir = mkdtempSync(join(tmpdir(), 'stage-web-test-'));
  const sourceDir = join(workDir, 'src');
  const outDir = join(workDir, 'out');
  try {
    for (const kind of WORKER_KINDS) {
      writeFileSync(join(workDir, `${kind}.wasm`), new Uint8Array([0, 97, 115, 109]));
    }
    const res = stagePlaygroundWeb({ sourceDir: workDir, outDir });
    assert.equal(res.stagedWasmCount, 4);
    assert.ok(res.fontCount >= 5);

    const stagedHtml = readFileSync(join(outDir, 'index.html'), 'utf8');
    assert.match(stagedHtml, /frame-src blob: about:;/);
    assert.ok(!stagedHtml.includes('allow-same-origin'));

    const match = stagedHtml.match(
      /window\.__AFFINE_WORKER_ASSETS__ = Object\.assign\((\{[^)]+\}), window\.__AFFINE_WORKER_ASSETS__ \|\| \{\}\);/
    );
    assert.ok(match, 'staged index.html must inject window.__AFFINE_WORKER_ASSETS__');
    const injected = JSON.parse(match[1]);
    assert.deepEqual(injected, buildWorkerAssetsMap());

    for (const kind of WORKER_KINDS) {
      const scriptKey = `${kind}Script`;
      const wasmKey = `${kind}Wasm`;
      assert.equal(injected[scriptKey], `./workers/${kind}-worker.js`);
      assert.equal(injected[wasmKey], `./workers/${kind}-worker.wasm`);
      assert.ok(existsSync(join(outDir, 'workers', `${kind}-worker.js`)));
      assert.ok(existsSync(join(outDir, 'workers', `${kind}-worker.wasm`)));
    }
  } finally {
    rmSync(workDir, { recursive: true, force: true });
    rmSync(sourceDir, { recursive: true, force: true });
  }
});
