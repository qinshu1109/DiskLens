import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const workspace = resolve(import.meta.dirname, '..');
const output = resolve(process.argv[2] || 'artifacts/ai-compatibility-runtime.json');
const cdpPort = Number(process.env.PINKBIN_CDP_PORT || 9223);
const basePort = 8790;
const cases = [
  ['structured', true, null],
  ['preamble', true, null],
  ['fence', true, null],
  ['plain', false, 'json_parse'],
  ['unauthorized', false, 'auth'],
  ['notfound', false, 'endpoint'],
  ['model_missing', false, 'model'],
  ['rate_limit', false, 'rate_limit'],
  ['timeout', false, 'timeout'],
  ['unsupported_response_format', true, null],
];
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function connect() {
  const deadline = Date.now() + 20_000;
  let page;
  while (Date.now() < deadline) {
    try {
      const pages = await fetch(`http://127.0.0.1:${cdpPort}/json`).then((response) => response.json());
      page = pages.find((candidate) => candidate.type === 'page' && candidate.title === 'DiskLens · 盘鉴');
      if (page) break;
    } catch { /* Tauri is still starting. */ }
    await sleep(150);
  }
  assert(page, 'DiskLens CDP target did not appear');
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((accept, reject) => {
    socket.addEventListener('open', accept, { once: true });
    socket.addEventListener('error', reject, { once: true });
  });
  let nextId = 1;
  const pending = new Map();
  socket.addEventListener('message', (event) => {
    const message = JSON.parse(event.data);
    const request = pending.get(message.id);
    if (!request) return;
    pending.delete(message.id);
    if (message.error) request.reject(new Error(message.error.message)); else request.resolve(message.result);
  });
  const send = (method, params = {}) => new Promise((accept, reject) => {
    const id = nextId++;
    pending.set(id, { resolve: accept, reject });
    socket.send(JSON.stringify({ id, method, params }));
  });
  const invoke = async (command, args = {}) => {
    const expression = `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`;
    const response = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description || response.exceptionDetails.text);
    return response.result.value;
  };
  return { invoke, close: () => socket.close() };
}

function startMock(mode, port) {
  const child = spawn(process.execPath, [join(workspace, 'scripts', 'openai-compatible-mock.mjs')], {
    cwd: workspace,
    env: { ...process.env, PINKBIN_MOCK_PORT: String(port), PINKBIN_MOCK_MODE: mode },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  return new Promise((accept, reject) => {
    const timer = setTimeout(() => reject(new Error(`mock startup timed out: ${mode}`)), 5_000);
    child.stdout.on('data', (chunk) => {
      if (String(chunk).includes('PINKBIN_MOCK_READY')) {
        clearTimeout(timer);
        accept(child);
      }
    });
    child.once('exit', (code) => {
      clearTimeout(timer);
      reject(new Error(`mock exited early (${mode}): ${code}`));
    });
  });
}

async function stopMock(child) {
  if (child.exitCode != null) return;
  child.kill();
  await Promise.race([new Promise((accept) => child.once('exit', accept)), sleep(2_000)]);
}

const cdp = await connect();
const configured = await cdp.invoke('get_advisor_settings');
assert(configured.configured, 'Credential Manager target DiskLens/AI/OpenAICompatible is not configured');
const results = [];
try {
  for (let index = 0; index < cases.length; index += 1) {
    const [mode, expectsStructured, expectedError] = cases[index];
    const port = basePort + index;
    const mock = await startMock(mode, port);
    try {
      const result = await cdp.invoke('test_advisor', {
        settings: {
          base_url: `http://127.0.0.1:${port}/v1`,
          api_key: null,
          model: 'disklens-e2e',
          style: 'conservative',
          timeout_seconds: 5,
          redact_username_paths: true,
        },
      });
      assert.equal(result.structured_output_ok, expectsStructured, `${mode}: structured_output_ok`);
      assert.equal(result.error_kind, expectedError, `${mode}: error_kind`);
      if (mode === 'plain') {
        assert.equal(result.response_received, true);
        assert.equal(result.response_mode, 'text_fallback');
      }
      if (mode === 'unsupported_response_format') {
        assert.equal(result.response_mode, 'structured_json_without_response_format');
      }
      results.push({ mode, ...result });
    } finally {
      await stopMock(mock);
    }
  }
} finally {
  cdp.close();
}

const evidence = {
  executable_transport: 'real Tauri IPC via WebView2 CDP',
  credential_source: 'Windows Credential Manager target existence only; secret was never logged',
  cases: results,
  completed_at: new Date().toISOString(),
};
writeFileSync(output, `${JSON.stringify(evidence, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ cases: results.length, output })}\n`);
