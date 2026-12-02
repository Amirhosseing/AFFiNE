import assert from 'node:assert/strict';
import test from 'node:test';

import { scanWasmDataPrefixes } from './check-snapshot-prefixes.mjs';

test('rejects bare snapshot container IDs in Wasm Data segments', () => {
  const header = [0x00, 0x61, 0x73, 0x6d, 1, 0, 0, 0];
  for (const root of [
    'overlay.context_menu',
    'overlay.block_menu',
    'overlay.image_lightbox',
    'overlay.doc_panel',
    'overlay.database_record_sheet',
  ]) {
    const payload = Buffer.from(root);
    // Section 11 contains one passive segment. All lengths fit in one byte.
    const wasm = Uint8Array.from([
      ...header,
      11,
      payload.length + 3,
      1,
      1,
      payload.length,
      ...payload,
    ]);
    const result = scanWasmDataPrefixes(wasm);
    assert.equal(result.ok, false, root);
    assert.deepEqual(result.hits, [
      { prefix: root, count: 1, firstSegment: 0, firstOffset: 0 },
    ]);
  }
});
