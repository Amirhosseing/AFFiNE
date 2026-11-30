import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

import {
  closeBrowserResources,
  createChromiumHarness,
  openPageTarget,
} from '../scripts/chromium-harness.mjs';
import { connectCdpTarget } from '../scripts/verify-canary-dual-shell-e2e.mjs';
import { openSignIn } from '../scripts/verify-workerd-bundle-e2e.mjs';
import { writeWasmFixture } from './dual-shell-wasm-fixture.mjs';

async function listen(server) {
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  return 'http://127.0.0.1:' + server.address().port;
}

await test('sign-in consumes the provider configuration before checking the buttons', async t => {
  for (const sameOrigin of [true, false]) {
    await t.test(
      sameOrigin
        ? 'same origin shows Google'
        : 'cross-origin proxy hides Google',
      async () => {
        const requested = Promise.withResolvers();
        const release = Promise.withResolvers();
        let harness;
        let tab;
        let server;
        let url;
        try {
          server = createServer(async (req, res) => {
            const pathname = new URL(req.url, url).pathname;
            if (pathname === '/sign-in' || pathname === '/src/sign-in.js') {
              const html = pathname === '/sign-in';
              res.setHeader(
                'Content-Type',
                html ? 'text/html' : 'text/javascript'
              );
              res.end(
                readFileSync(
                  new URL(
                    html ? '../sign-in.html' : '../src/sign-in.js',
                    import.meta.url
                  )
                )
              );
              return;
            }
            res.setHeader('Content-Type', 'application/json');
            if (pathname === '/graphql') {
              requested.resolve();
              await release.promise;
              const serverConfig = {
                name: 'Local',
                baseUrl: sameOrigin ? url : 'https://upstream.example',
                features: ['OAuth'],
                oauthProviders: ['Google'],
              };
              res.end(JSON.stringify({ data: { serverConfig } }));
            } else {
              res.end('{}');
            }
          });
          url = await listen(server);
          harness = createChromiumHarness({ tmpPrefix: 'affine-provider-' });
          const port = await harness.launchChromium({
            args: ['--disable-gpu'],
          });
          const target = await openPageTarget(port);
          tab = await connectCdpTarget(target.webSocketDebuggerUrl);
          let settled = false;
          const ready = openSignIn(tab, url).finally(() => {
            settled = true;
          });
          await Promise.race([requested.promise, ready]);
          const form = await tab.send('Runtime.evaluate', {
            expression:
              "getEventListeners(document.querySelector('form')).submit.length > 0 && document.querySelector('#oauth-providers').hidden",
            includeCommandLineAPI: true,
            returnByValue: true,
          });
          assert.equal(form.result.value, true);
          assert.equal(
            settled,
            false,
            'Configuration response is still on hold'
          );
          release.resolve();
          const { config, ui } = await ready;
          assert.deepEqual(config.oauthProviders, ['Google']);
          assert.deepEqual(ui, {
            hidden: !sameOrigin,
            providers: sameOrigin ? ['Google'] : [],
          });
        } finally {
          release.resolve();
          await closeBrowserResources(harness, tab, server);
        }
      }
    );
  }
});

await test('the legacy CLI requires an interactive shell and reaps Chromium', async t => {
  const dir = mkdtempSync(join(tmpdir(), 'legacy-fixtures-'));
  const wasm = join(dir, 'wasm');
  const legacy = join(dir, 'legacy');
  const cli = fileURLToPath(
    new URL('../scripts/verify-canary-dual-shell-e2e.mjs', import.meta.url)
  );
  const cases = [
    ['interactive', '<button>Open workspace</button>', null],
    [
      'CSS entrance',
      `<style>
        @keyframes enter { from { opacity: 0 } to { opacity: 1 } }
        button { animation: enter 100ms ease 400ms both }
      </style><button>Open workspace</button>`,
      null,
    ],
    [
      'exception after progress',
      '<script>document.querySelector("#app").append(document.createElement("progress"));throw Error("editor startup failed")</script>',
      /editor startup failed/,
    ],
    [
      'missing entry',
      '<script type="module" src="/missing.js"></script>',
      /404.*missing\.js/,
    ],
    ['invalid module', '<script type="module">const =</script>', /SyntaxError/],
    ['progress only', '<progress></progress>', /visible interactive control/],
    [
      'CSS-hidden control',
      '<progress></progress><div style="visibility:hidden"><button>Open workspace</button></div>',
      /visible interactive control/,
    ],
    [
      'zero-area control',
      '<progress></progress><button style="border:0;padding:0;width:0;height:0"></button>',
      /visible interactive control/,
    ],
  ];
  try {
    mkdirSync(wasm);
    mkdirSync(legacy);
    writeWasmFixture(wasm);
    for (const [name, body, error] of cases) {
      await t.test(name, async () => {
        let server;
        let pid;
        const temp = mkdtempSync('/tmp/v-');
        const index = join(legacy, 'index.html');
        try {
          writeFileSync(
            index,
            '<!doctype html><div id="app">' + body + '</div>'
          );
          server = createServer((req, res) => {
            if (new URL(req.url, 'http://localhost').pathname !== '/') {
              res.writeHead(404).end();
              return;
            }
            const work = readdirSync(temp).find(value =>
              value.startsWith('affine-canary-')
            );
            if (work) {
              const lock = readlinkSync(
                join(temp, work, 'chrome-profile', 'SingletonLock')
              );
              pid = Number(lock.slice(lock.lastIndexOf('-') + 1));
            }
            res.writeHead(200, {
              'Content-Type': 'text/html',
              'Set-Cookie': 'affine_shell=legacy; Path=/',
            });
            res.end(readFileSync(index));
          });
          const url = await listen(server);
          const run = promisify(execFile)(
            process.execPath,
            [
              cli,
              '--legacy-dir',
              legacy,
              '--wasm-dir',
              wasm,
              '--base-url',
              url,
            ],
            {
              env: {
                ...process.env,
                TMPDIR: temp,
                AFFINE_LEGACY_CONTROL_TIMEOUT_MS: '2000',
              },
            }
          );
          if (error) {
            await assert.rejects(run, failure => {
              assert.equal(failure.code, 1);
              assert.match(failure.stderr, error);
              return true;
            });
          } else {
            assert.match((await run).stdout, /mounted on the legacy route/);
          }
          assert.ok(pid > 0);
          assert.throws(() => process.kill(-pid, 0), { code: 'ESRCH' });
          assert.deepEqual(readdirSync(temp), []);
        } finally {
          await closeBrowserResources(undefined, undefined, server);
          rmSync(temp, { recursive: true, force: true });
        }
      });
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
