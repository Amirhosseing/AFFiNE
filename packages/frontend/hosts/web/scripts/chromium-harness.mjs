// @ts-check

/**
 * Lifecycle owner for the real-browser verification scripts.
 *
 * One harness owns one temporary work directory and each process group that
 * the script starts. The Chromium profile is in the work directory. Chromium
 * also uses the work directory as its temporary directory, so the harness
 * removes the files that Chromium leaves there.
 *
 * Each process starts detached, as the leader of its own process group, so
 * one signal reaches the process and all its descendants. The harness does
 * not own a server behind a URL that the caller passes in, and never signals
 * that server.
 *
 * A normal end, a failed assertion, `SIGINT`, and `SIGTERM` all go through
 * `close()`. `close()` waits a limited time for each process group, and
 * removes the work directory only after each process group is gone. A forced
 * `process.exit()` cannot wait, so the `exit` handler kills each process group
 * and then removes the work directory.
 *
 * When the harness cannot signal a process group, or the group stays alive,
 * the work directory stays and its path goes to stderr.
 *
 * Uses a preinstalled Chromium and never runs `playwright install`.
 */

import { execFileSync, spawn } from 'node:child_process';
import {
  closeSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readSync,
  rmSync,
} from 'node:fs';
import { constants, tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const DEFAULT_LIMITS = {
  /** How long a process group has to end after `SIGTERM`. */
  termGraceMs: 2000,
  /** How long a process group has to be gone after `SIGKILL`. */
  groupGoneTimeoutMs: 2000,
  /** How long a server has to answer its health check. */
  serverHealthTimeoutMs: 20000,
};
const GROUP_PROBE_INTERVAL_MS = 20;
const SERVER_HEALTH_INTERVAL_MS = 100;
const DEVTOOLS_TIMEOUT_MS = 15000;

const CHROMIUM_ARGS = [
  '--headless=new',
  '--no-sandbox',
  '--enable-unsafe-swiftshader',
  '--disable-dev-shm-usage',
  '--disable-background-networking',
  '--no-first-run',
  '--no-default-browser-check',
  '--password-store=basic',
  '--use-mock-keychain',
  '--disable-sync',
  '--disable-extensions',
  '--disable-component-update',
  '--disable-dbus',
  '--metrics-recording-only',
  '--remote-debugging-port=0',
];

/**
 * @typedef {object} OwnedGroup
 * @property {string} label
 * @property {number} pgid
 * @property {import('node:child_process').ChildProcess} child
 * @property {Promise<void>} exited Resolves when Node has reaped the direct child.
 * @property {boolean} gone
 */

/**
 * Sends `signal` to a process group and reports the answer of the kernel.
 *
 * @param {number} pgid
 * @param {NodeJS.Signals | 0} signal
 * @returns {'alive' | 'gone' | 'denied'}
 */
function signalGroup(pgid, signal) {
  try {
    process.kill(-pgid, signal);
    return 'alive';
  } catch (err) {
    const code = /** @type {NodeJS.ErrnoException} */ (err).code;
    if (code === 'ESRCH') {
      return 'gone';
    }
    if (code === 'EPERM') {
      return 'denied';
    }
    throw err;
  }
}

/** @param {string} bin */
function isShellScriptWrapper(bin) {
  try {
    const fd = openSync(bin, 'r');
    try {
      const buf = Buffer.alloc(2);
      return readSync(fd, buf, 0, 2, 0) === 2 && buf.toString() === '#!';
    } finally {
      closeSync(fd);
    }
  } catch {
    return false;
  }
}

/**
 * Uses the path from `CHROME_PATH` or `CHROME_BIN` as given. Without one, it
 * prefers a real browser binary. A launcher script (a snap or a distribution
 * wrapper) is used only when no binary is found.
 */
function findChromiumBinary() {
  const explicit = process.env.CHROME_PATH || process.env.CHROME_BIN;
  if (explicit) {
    if (!existsSync(explicit)) {
      throw new Error(
        `The browser path from CHROME_PATH or CHROME_BIN does not exist: ${explicit}`
      );
    }
    return explicit;
  }
  const candidates = [
    ...(process.platform === 'darwin'
      ? [
          '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
          '/Applications/Chromium.app/Contents/MacOS/Chromium',
        ]
      : []),
    '/usr/bin/google-chrome-stable',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
  ];
  let wrapperFallback = null;
  for (const bin of candidates) {
    if (!existsSync(bin)) {
      continue;
    }
    if (isShellScriptWrapper(bin)) {
      wrapperFallback ??= bin;
      continue;
    }
    return bin;
  }
  const pwDir = join(process.env.HOME || '', '.cache/ms-playwright');
  if (existsSync(pwDir)) {
    const found = execFileSync(
      'find',
      [pwDir, '-name', 'chrome', '-type', 'f'],
      { encoding: 'utf8' }
    )
      .split('\n')
      .map(line => line.trim())
      .find(Boolean);
    if (found) {
      return found;
    }
  }
  if (wrapperFallback) {
    return wrapperFallback;
  }
  throw new Error('No preinstalled Chromium binary found on this machine');
}

/**
 * @param {{ tmpPrefix: string, limits?: Partial<typeof DEFAULT_LIMITS> }} options
 *   `tmpPrefix` names the work directory under the system temporary directory.
 *   `limits` replaces time limits. Only the lifecycle tests pass it.
 */
export function createChromiumHarness({ tmpPrefix, limits: limitOverrides }) {
  const limits = { ...DEFAULT_LIMITS, ...limitOverrides };
  const workTmp = mkdtempSync(join(tmpdir(), tmpPrefix));
  const profileDir = join(workTmp, 'chrome-profile');
  mkdirSync(profileDir);

  /** @type {OwnedGroup[]} */
  const groups = [];
  /** `close()` aborts this controller. Then the teardown is in progress. */
  const teardown = new AbortController();
  /** @type {Promise<void> | null} */
  let closing = null;

  /**
   * Removes the work directory, or keeps it and prints why.
   *
   * @param {string[]} problems
   */
  const releaseWorkTmp = problems => {
    if (problems.length === 0) {
      try {
        rmSync(workTmp, {
          recursive: true,
          force: true,
          maxRetries: 5,
          retryDelay: 100,
        });
        return;
      } catch (err) {
        problems = [`removal failed: ${String(err)}`];
      }
    }
    console.error(`[chromium-harness] kept ${workTmp}: ${problems.join('; ')}`);
  };

  /**
   * @param {OwnedGroup} group
   * @param {boolean} denied
   */
  const describeSurvivor = (group, denied) =>
    `${group.label} process group ${group.pgid} ${
      denied ? 'cannot be signalled (EPERM)' : 'is still alive'
    }`;

  /**
   * Stops one process group and waits until it is gone.
   *
   * @param {OwnedGroup} group
   * @returns {Promise<string | null>} The reason the group survives, or `null`.
   */
  const reapGroup = async group => {
    if (group.gone) {
      return null;
    }
    let answer = signalGroup(group.pgid, 'SIGTERM');
    if (answer === 'alive') {
      /** @type {NodeJS.Timeout | undefined} */
      let grace;
      await Promise.race([
        group.exited,
        new Promise(resolve => {
          grace = setTimeout(resolve, limits.termGraceMs);
        }),
      ]);
      clearTimeout(grace);
    }
    if (!group.gone && answer !== 'gone') {
      // Kill the members that ignore `SIGTERM` or outlive the direct child.
      // Then probe. A zombie still answers signal 0. On macOS, a group that
      // holds only zombies answers `EPERM` until the system reaps them. Thus
      // only `ESRCH` means that every member is reaped.
      answer = signalGroup(group.pgid, 'SIGKILL');
      const deadline = Date.now() + limits.groupGoneTimeoutMs;
      while (answer !== 'gone' && Date.now() < deadline) {
        await delay(GROUP_PROBE_INTERVAL_MS);
        answer = signalGroup(group.pgid, 0);
      }
    }
    if (answer === 'gone') {
      group.gone = true;
    }
    if (group.gone) {
      return null;
    }
    // Let the script end although this child cannot be reaped.
    group.child.unref();
    group.child.stdout?.destroy();
    group.child.stderr?.destroy();
    return describeSurvivor(group, answer === 'denied');
  };

  const close = () => {
    teardown.abort();
    closing ??= (async () => {
      const survivors = await Promise.all(groups.map(reapGroup));
      process.off('exit', onExit);
      process.off('SIGINT', onSignal);
      process.off('SIGTERM', onSignal);
      releaseWorkTmp(survivors.filter(reason => reason !== null));
    })();
    return closing;
  };

  // The event loop has stopped: no child can be awaited, and a zombie still
  // answers signal 0. Kill each group without a probe.
  const onExit = () => {
    const problems = [];
    for (const group of groups) {
      if (!group.gone && signalGroup(group.pgid, 'SIGKILL') === 'denied') {
        problems.push(describeSurvivor(group, true));
      }
    }
    releaseWorkTmp(problems);
  };

  /** @param {NodeJS.Signals} signal */
  const onSignal = signal => {
    void close().then(() => process.exit(128 + constants.signals[signal]));
  };

  process.on('exit', onExit);
  process.on('SIGINT', onSignal);
  process.on('SIGTERM', onSignal);

  /** @param {string} label */
  const refuseDuringTeardown = label => {
    if (teardown.signal.aborted) {
      throw new Error(`Refused ${label}: teardown is in progress`);
    }
  };

  /**
   * Starts a detached process and registers its process group.
   *
   * @param {string} label
   * @param {string} bin
   * @param {string[]} args
   * @param {import('node:child_process').SpawnOptions} options
   */
  const spawnOwned = (label, bin, args, options) => {
    refuseDuringTeardown(`start of ${label}`);
    const child = spawn(bin, args, { ...options, detached: true });
    const pgid = child.pid;
    /** @type {Promise<void>} */
    const exited = new Promise(resolve => {
      child.once('exit', () => resolve());
      child.once('error', () => resolve());
    });
    if (pgid === undefined) {
      throw new Error(`Failed to start ${label}: ${bin}`);
    }
    const group = { label, pgid, child, exited, gone: false };
    // The group can be empty when its leader exits. Record that now. Later,
    // the system can give the same ID to a process group of a different owner.
    child.once('exit', () => {
      group.gone = signalGroup(pgid, 0) === 'gone';
    });
    groups.push(group);
    return child;
  };

  /**
   * Starts a server and waits until `<baseUrl>/healthz` answers.
   *
   * @param {{ bin: string, args: string[], baseUrl: string }} options
   */
  const startServer = async ({ bin, args, baseUrl }) => {
    const server = spawnOwned('server', bin, args, {
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let logs = '';
    for (const stream of [server.stdout, server.stderr]) {
      stream?.on('data', chunk => {
        logs += String(chunk);
      });
    }
    const deadline = Date.now() + limits.serverHealthTimeoutMs;
    let healthy = false;
    while (
      !healthy &&
      !teardown.signal.aborted &&
      server.exitCode === null &&
      server.signalCode === null &&
      Date.now() < deadline
    ) {
      try {
        // The time limit and the teardown each stop a request in flight.
        const res = await fetch(`${baseUrl}/healthz`, {
          signal: AbortSignal.any([
            teardown.signal,
            AbortSignal.timeout(Math.max(1, deadline - Date.now())),
          ]),
        });
        healthy = res.ok && Date.now() <= deadline;
      } catch {
        // Server still booting, or the request stopped.
      }
      if (!healthy) {
        await delay(SERVER_HEALTH_INTERVAL_MS);
      }
    }
    // A signal can start the teardown while the health request is in flight.
    refuseDuringTeardown(`use of the server at ${baseUrl}`);
    if (!healthy) {
      throw new Error(
        `Server at ${baseUrl} did not become healthy\nServer logs:\n${logs}`
      );
    }
  };

  /**
   * Starts headless Chromium on the harness profile.
   *
   * @returns {Promise<string>} The DevTools HTTP port.
   */
  const launchChromium = async () => {
    const chrome = spawnOwned(
      'Chromium',
      findChromiumBinary(),
      [...CHROMIUM_ARGS, `--user-data-dir=${profileDir}`, 'about:blank'],
      {
        stdio: ['ignore', 'ignore', 'pipe'],
        env: {
          ...process.env,
          TMPDIR: workTmp,
          // Chromium on macOS reads this name and not `TMPDIR`.
          MAC_CHROMIUM_TMPDIR: workTmp,
          DBUS_SESSION_BUS_ADDRESS: 'disabled:',
          DBUS_SYSTEM_BUS_ADDRESS: 'disabled:',
        },
      }
    );
    const stderr = /** @type {import('node:stream').Readable} */ (
      chrome.stderr
    );
    /** @type {string} */
    const browserWsUrl = await new Promise((resolveWs, rejectWs) => {
      let stderrBuf = '';
      const timer = setTimeout(
        () => rejectWs(new Error(`Chromium DevTools timeout: ${stderrBuf}`)),
        DEVTOOLS_TIMEOUT_MS
      );
      /** @param {unknown} chunk */
      const onData = chunk => {
        stderrBuf += String(chunk);
        const m = stderrBuf.match(/DevTools listening on (ws:\/\/\S+)/);
        if (m) {
          clearTimeout(timer);
          stderr.off('data', onData);
          stderr.resume();
          resolveWs(m[1]);
        }
      };
      stderr.on('data', onData);
      chrome.once('exit', code => {
        clearTimeout(timer);
        rejectWs(new Error(`Chromium exited early (${code}): ${stderrBuf}`));
      });
    });
    refuseDuringTeardown('use of Chromium');
    return new URL(browserWsUrl).port;
  };

  return { workTmp, profileDir, startServer, launchChromium, close };
}
