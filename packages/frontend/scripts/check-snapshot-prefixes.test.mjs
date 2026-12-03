// @ts-check

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  scanWasmDataPrefixes,
  verifySourcePrefixes,
  ZERO_IN_PRODUCTION,
} from './check-snapshot-prefixes.mjs';

const SCRIPT_PATH = fileURLToPath(
  new URL('./check-snapshot-prefixes.mjs', import.meta.url)
);

const DESKTOP_PREFIXES = [
  'desktop.list.doc.',
  'desktop.trash.row.',
  'desktop.outline.rail.heading.',
  'desktop.inspector.heading.',
  'desktop.qs.doc.',
  'desktop.qs.cmd.',
];

const NEW_DESKTOP_PREFIXES = [
  'desktop.qs.collection.',
  'desktop.qs.tag.',
  'desktop.sidebar.workspace.',
  'desktop.explorer.doc_menu.',
  'desktop.outline.rail.tick.',
  'desktop.outline.rail.open.',
  'desktop.inspector.backlink.',
  'desktop.trash.restore.',
  'desktop.trash.delete.',
  'desktop.inspector.journal.day.',
  'desktop.app_tabs.tab.',
  'desktop.split.resize.',
  'desktop.explorer.group.',
];

const SIDEBAR_AND_PANEL_PREFIXES = [
  'desktop.outline.rail.',
  'desktop.sidebar.sec.',
  'desktop.sidebar.fav.',
  'desktop.sidebar.fdoc.',
  'desktop.sidebar.col_doc.',
  'desktop.sidebar.tag_doc.',
  'desktop.sidebar.folder.',
  'desktop.sidebar.col.',
  'desktop.sidebar.tag.',
  'desktop.trash.open.',
  'desktop.sidebar.resize',
  'desktop.split.resize',
  'desktop.inspector.journal.previous',
  'desktop.inspector.journal.today',
  'desktop.inspector.journal.next',
];

/**
 * Encodes an unsigned integer as LEB128.
 *
 * @param {number} value
 * @returns {number[]}
 */
function encodeU32Leb(value) {
  const out = [];
  let v = value >>> 0;
  do {
    let byte = v & 0x7f;
    v >>>= 7;
    if (v !== 0) byte |= 0x80;
    out.push(byte);
  } while (v !== 0);
  return out;
}

/**
 * Builds a Wasm section byte array.
 *
 * @param {number} id
 * @param {number[]} payload
 * @returns {number[]}
 */
function buildSection(id, payload) {
  return [id, ...encodeU32Leb(payload.length), ...payload];
}

/**
 * Builds a Wasm custom section (ID 0).
 *
 * @param {string} name
 * @param {string} body
 * @returns {number[]}
 */
function buildCustomSection(name, body) {
  const nameBytes = Array.from(Buffer.from(name, 'utf8'));
  const bodyBytes = Array.from(Buffer.from(body, 'utf8'));
  return buildSection(0, [
    ...encodeU32Leb(nameBytes.length),
    ...nameBytes,
    ...bodyBytes,
  ]);
}

/**
 * Builds a Wasm Section 11 (Data) containing passive segments.
 *
 * @param {string[]} payloads
 * @returns {number[]}
 */
function buildPassiveDataSection(payloads) {
  const body = [...encodeU32Leb(payloads.length)];
  for (const text of payloads) {
    const raw = Array.from(Buffer.from(text, 'utf8'));
    body.push(1, ...encodeU32Leb(raw.length), ...raw);
  }
  return buildSection(11, body);
}

/**
 * Builds a complete Wasm module binary.
 *
 * @param {number[][]} sections
 * @returns {Uint8Array}
 */
function buildWasm(sections) {
  return Uint8Array.from([
    0x00,
    0x61,
    0x73,
    0x6d,
    1,
    0,
    0,
    0,
    ...sections.flat(),
  ]);
}

test('rejects bare snapshot container IDs in Wasm Data segments', () => {
  for (const root of [
    'overlay.context_menu',
    'overlay.block_menu',
    'overlay.image_lightbox',
    'overlay.doc_panel',
    'overlay.database_record_sheet',
  ]) {
    const wasm = buildWasm([buildPassiveDataSection([root])]);
    const result = scanWasmDataPrefixes(wasm);
    assert.equal(result.ok, false, root);
    assert.deepEqual(result.hits, [
      { prefix: root, count: 1, firstSegment: 0, firstOffset: 0 },
    ]);
  }
});

test('verifies all 83 live prefixes including desktop production sources', () => {
  assert.equal(ZERO_IN_PRODUCTION.length, 83);
  assert.equal(
    new Set(ZERO_IN_PRODUCTION).size,
    ZERO_IN_PRODUCTION.length,
    'ZERO_IN_PRODUCTION must not contain duplicate prefixes'
  );
  for (let i = 0; i < SIDEBAR_AND_PANEL_PREFIXES.length; i += 1) {
    for (let j = 0; j < SIDEBAR_AND_PANEL_PREFIXES.length; j += 1) {
      if (i === j) continue;
      assert.equal(
        SIDEBAR_AND_PANEL_PREFIXES[i].startsWith(SIDEBAR_AND_PANEL_PREFIXES[j]),
        false,
        `Redundant prefix pair in desktop additions: ${SIDEBAR_AND_PANEL_PREFIXES[j]} covers ${SIDEBAR_AND_PANEL_PREFIXES[i]}`
      );
    }
  }
  const result = verifySourcePrefixes();
  assert.equal(
    result.ok,
    true,
    `Missing prefixes in repo: ${result.missing.join(', ')}`
  );
  assert.equal(Object.keys(result.counts).length, 83);
  for (const prefix of [
    ...DESKTOP_PREFIXES,
    ...NEW_DESKTOP_PREFIXES,
    ...SIDEBAR_AND_PANEL_PREFIXES,
  ]) {
    assert.ok(
      result.counts[prefix] >= 1,
      `Expected ${prefix} to appear in production Rust sources`
    );
  }
});

test('ignores desktop prefixes that appear only inside #[cfg(test)] modules', () => {
  const dir = mkdtempSync(join(tmpdir(), 'snapshot-prefix-desktop-tests-'));
  try {
    const desktopSrc = join(dir, 'packages', 'frontend', 'desktop', 'src');
    mkdirSync(join(desktopSrc, 'views_extra'), { recursive: true });
    const files = {
      'lib.rs': [
        'mod views_extra;',
        '#[cfg(test)]',
        'mod tests;',
        '#[cfg(all(test, feature = "harness"))]',
        'mod helpers {',
        '    const H: &str = "desktop.qs.doc.";',
        '}',
        "pub fn live_list() -> &'static str {",
        '    "desktop.list.doc."',
        '}',
      ],
      'tests.rs': ['const T: &str = "desktop.qs.cmd.";'],
      'views_extra/mod.rs': ['mod trash;', '#[cfg(test)]', 'mod tests;'],
      'views_extra/trash.rs': [
        'const T: &str = "desktop.trash.row.";',
        '#[cfg(test)]',
        'mod tests {',
        '    const FAKE: &str = "desktop.inspector.heading.";',
        '}',
      ],
      'views_extra/tests.rs': [
        'const ONLY_TEST: &str = "desktop.outline.rail.heading.";',
      ],
    };
    for (const [rel, lines] of Object.entries(files)) {
      writeFileSync(join(desktopSrc, rel), lines.join('\n') + '\n');
    }

    const result = verifySourcePrefixes({
      repoRoot: dir,
      prefixes: DESKTOP_PREFIXES,
    });
    assert.equal(result.scannedFiles, 3);
    assert.equal(result.ok, false);
    assert.deepEqual(result.counts, {
      'desktop.list.doc.': 1,
      'desktop.trash.row.': 1,
      'desktop.outline.rail.heading.': 0,
      'desktop.inspector.heading.': 0,
      'desktop.qs.doc.': 0,
      'desktop.qs.cmd.': 0,
    });
    assert.deepEqual(result.missing, [
      'desktop.outline.rail.heading.',
      'desktop.inspector.heading.',
      'desktop.qs.doc.',
      'desktop.qs.cmd.',
    ]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('fails CLI gate on desktop prefixes in Section 11 and ignores custom/code sections', () => {
  for (const prefix of [
    ...DESKTOP_PREFIXES,
    ...NEW_DESKTOP_PREFIXES,
    ...SIDEBAR_AND_PANEL_PREFIXES,
  ]) {
    const payload = `${prefix}item-1`;
    const wasm = buildWasm([buildPassiveDataSection([payload])]);
    const result = scanWasmDataPrefixes(wasm);
    const expectedHits = ZERO_IN_PRODUCTION.filter(candidate =>
      payload.includes(candidate)
    ).map(candidate => ({
      prefix: candidate,
      count: 1,
      firstSegment: 0,
      firstOffset: 0,
    }));
    assert.equal(result.ok, false, prefix);
    assert.deepEqual(result.hits, expectedHits);
  }

  const dir = mkdtempSync(join(tmpdir(), 'snapshot-prefix-desktop-wasm-'));
  try {
    const badWasm = join(dir, 'bad.wasm');
    writeFileSync(
      badWasm,
      buildWasm([buildPassiveDataSection(['desktop.qs.doc.doc-1'])])
    );
    const failRun = spawnSync(process.execPath, [SCRIPT_PATH, badWasm], {
      encoding: 'utf8',
    });
    assert.equal(failRun.status, 1);
    assert.match(failRun.stderr, /desktop\.qs\.doc\./);

    const nonDataPayload = Buffer.from(
      'desktop.qs.doc.doc-1 desktop.qs.cmd.0 desktop.list.doc.a',
      'utf8'
    );
    const cleanWasm = join(dir, 'clean.wasm');
    writeFileSync(
      cleanWasm,
      buildWasm([
        buildCustomSection('name', nonDataPayload.toString('utf8')),
        // Code section (ID 10) carrying non-data bytes must not trigger Data scan.
        buildSection(10, [
          1,
          nonDataPayload.length + 2,
          0,
          ...nonDataPayload,
          0x0b,
        ]),
        buildPassiveDataSection([
          'desktop.inspector.outline.empty',
          'desktop.trash.restore_selected',
          'desktop.trash.delete_selected',
          'desktop.pane.1.topbar.day.2026-12-01',
          'desktop.settings.appearance.title',
          'desktop.settings.appearance',
          'desktop.collections.add',
        ]),
      ])
    );
    const passRun = spawnSync(process.execPath, [SCRIPT_PATH, cleanWasm], {
      encoding: 'utf8',
    });
    assert.equal(passRun.status, 0, passRun.stderr);
    assert.match(passRun.stdout, /83\/83 prefixes at 0/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
