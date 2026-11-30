import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export function writeWasmFixture(tmpWasm) {
  const encodeUleb = n => {
    const out = [];
    let v = n >>> 0;
    do {
      let b = v & 0x7f;
      v >>>= 7;
      if (v !== 0) b |= 0x80;
      out.push(b);
    } while (v !== 0);
    return out;
  };
  const section = (id, body) => [id, ...encodeUleb(body.length), ...body];
  const makeValidTestWasm = exportNames => {
    const typeSec = section(1, [1, 0x60, 0, 0]);
    const funcSec = section(3, [
      ...encodeUleb(exportNames.length),
      ...exportNames.map(() => 0),
    ]);
    const expEntries = [];
    for (const [idx, name] of exportNames.entries()) {
      const nb = Buffer.from(name, 'utf8');
      expEntries.push(
        ...encodeUleb(nb.length),
        ...nb,
        0x00,
        ...encodeUleb(idx)
      );
    }
    const exportSec = section(7, [
      ...encodeUleb(exportNames.length),
      ...expEntries,
    ]);
    const codeBodies = [];
    for (const _ of exportNames) {
      codeBodies.push(2, 0, 0x0b);
    }
    const codeSec = section(10, [
      ...encodeUleb(exportNames.length),
      ...codeBodies,
    ]);
    const padName = Buffer.from('pad', 'utf8');
    const customSec = section(0, [
      ...encodeUleb(padName.length),
      ...padName,
      ...new Uint8Array(11 * 1024),
    ]);
    return Buffer.from([
      0x00,
      0x61,
      0x73,
      0x6d,
      0x01,
      0x00,
      0x00,
      0x00,
      ...typeSec,
      ...funcSec,
      ...exportSec,
      ...codeSec,
      ...customSec,
    ]);
  };
  const workerExports = [
    'affine_worker_reset_input',
    'affine_worker_push_input_u32',
    'affine_worker_invoke',
    'affine_worker_output_u32',
  ];
  for (const kind of ['mermaid', 'math', 'typst', 'pdf']) {
    writeFileSync(
      join(tmpWasm, `${kind}.wasm`),
      makeValidTestWasm(workerExports)
    );
  }
  mkdirSync(join(tmpWasm, 'pkg'), { recursive: true });
  writeFileSync(
    join(tmpWasm, 'pkg/playground.js'),
    'export default async function init() {}\nexport function merge_updates_v1(u) { return u[0]; }\nexport function extract_subdoc_ids() { return []; }\n'
  );
  writeFileSync(
    join(tmpWasm, 'pkg/playground_bg.wasm'),
    makeValidTestWasm(['merge_updates_v1', 'extract_subdoc_ids'])
  );
}
