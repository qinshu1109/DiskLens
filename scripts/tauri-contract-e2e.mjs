import assert from 'node:assert/strict';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';

const phase = process.argv[2];
const fixture = resolve(process.argv[3]);
const statePath = resolve(process.argv[4] || 'artifacts/tauri-contract-state.json');
const resultPath = resolve(process.argv[5] || 'artifacts/tauri-contract-e2e.json');
const cdpPort = Number(process.env.PINKBIN_CDP_PORT || 9223);
const sessionPath = join(fixture, 'app');

assert(['prepare', 'restore'].includes(phase), 'phase must be prepare or restore');
assert(existsSync(fixture), `fixture missing: ${fixture}`);

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function connect() {
  const deadline = Date.now() + 20_000;
  let page;
  while (Date.now() < deadline) {
    try {
      const pages = await fetch(`http://127.0.0.1:${cdpPort}/json`).then((response) => response.json());
      page = pages.find((candidate) => candidate.type === 'page' && candidate.title === 'DiskLens · 盘鉴');
      if (page) break;
    } catch { /* Tauri/WebView2 is still starting. */ }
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

const cdp = await connect();
try {
  if (phase === 'prepare') {
    const scan = await cdp.invoke('scan_path', { path: fixture });
    assert.equal(scan.page.total, 4);
    assert.deepEqual(
      new Set(scan.page.items.map((item) => item.name)),
      new Set(['app', 'cache', 'documents', 'loose-file.txt']),
    );
    assert(scan.page.items.every((item) => item.modified_time != null));

    const cachePage = await cdp.invoke('list_entries', {
      parentPath: join(fixture, 'cache'), query: '', includeFiles: true, offset: 0, limit: 200,
      sort: { field: 'name', direction: 'asc' },
    });
    assert.deepEqual(new Set(cachePage.items.map((item) => item.name)), new Set(['browser', 'logs']));
    const browserPage = await cdp.invoke('list_entries', {
      parentPath: join(fixture, 'cache', 'browser'), query: '', includeFiles: true, offset: 0, limit: 200,
      sort: { field: 'type', direction: 'asc' },
    });
    assert.deepEqual(new Set(browserPage.items.map((item) => item.name)), new Set(['a.cache', 'b.tmp']));
    assert(browserPage.items.every((item) => item.kind === 'file' && item.modified_time != null));
    const searched = await cdp.invoke('list_entries', {
      parentPath: join(fixture, 'cache', 'browser'), query: 'a.cache', includeFiles: true, offset: 0, limit: 1,
      sort: { field: 'size', direction: 'desc' },
    });
    assert.equal(searched.total, 1);
    assert.equal(searched.items[0].name, 'a.cache');

    const evidence = await cdp.invoke('build_directory_evidence', { path: join(fixture, 'cache') });
    assert(evidence.sample_paths.length > 0);
    assert(evidence.sibling_directory_names.includes('documents'));
    assert(evidence.evidence_hash.length === 64);

    const now = Math.floor(Date.now() / 1000);
    await cdp.invoke('save_chat_session', {
      session: {
        path: sessionPath,
        messages: [1, 2, 3].map((turn) => ({
          id: `contract-turn-${turn}`,
          role: turn % 2 ? 'user' : 'assistant',
          content: `contract persisted message ${turn}`,
          created_at: now + turn,
          request_id: null,
          evidence_hash: evidence.evidence_hash,
          structured_output: turn % 2 === 0,
          advisor_response: null,
        })),
        draft: 'persisted draft',
        loading: false,
        error: null,
        active_request_id: null,
        last_evidence_hash: evidence.evidence_hash,
        updated_at: now + 4,
      },
    });

    const cleanupPath = join(fixture, 'cache', 'browser', 'a.cache');
    const preview = await cdp.invoke('preview_cleanup', {
      items: [{ path: cleanupPath, basis: 'user_selected', selection_root: fixture }],
      action: 'quarantine',
    });
    assert.equal(preview.items.length, 1);
    assert.equal(preview.total_processed_bytes, 64);
    const execution = await cdp.invoke('execute_cleanup', { previewId: preview.preview_id });
    assert.equal(execution.report.results[0].success, true);
    assert.equal(execution.processed_bytes, 64);
    assert(!existsSync(cleanupPath));
    const history = await cdp.invoke('list_cleanup_history');
    const operation = history.find((item) => item.operation_id === execution.report.operation_id);
    assert(operation?.can_auto_restore);
    assert.equal(operation.items[0].restored, false);

    writeFileSync(statePath, `${JSON.stringify({
      operation_id: operation.operation_id,
      item_id: operation.items[0].item_id,
      cleanup_path: cleanupPath,
      evidence_hash: evidence.evidence_hash,
      root_entries: scan.page.total,
      third_level_files: browserPage.total,
    }, null, 2)}\n`);
    process.stdout.write('TAURI_CONTRACT_PREPARED\n');
  } else {
    const prepared = JSON.parse(readFileSync(statePath, 'utf8'));
    const sessions = await cdp.invoke('load_chat_sessions');
    const session = sessions.find((item) => item.path.toLowerCase() === sessionPath.toLowerCase());
    assert(session, 'persisted chat session missing after process restart');
    assert.equal(session.messages.length, 3);
    assert.equal(session.draft, 'persisted draft');
    assert.equal(session.last_evidence_hash, prepared.evidence_hash);

    const history = await cdp.invoke('list_cleanup_history');
    const operation = history.find((item) => item.operation_id === prepared.operation_id);
    assert(operation, 'cleanup history missing after process restart');
    assert.equal(operation.can_auto_restore, true);
    const restored = await cdp.invoke('restore_quarantine', {
      operationId: prepared.operation_id,
      itemId: prepared.item_id,
    });
    assert.equal(restored.restored, true);
    assert(existsSync(prepared.cleanup_path), 'restored source path did not reappear');
    const refreshedHistory = await cdp.invoke('list_cleanup_history');
    const refreshed = refreshedHistory.find((item) => item.operation_id === prepared.operation_id);
    assert.equal(refreshed.items.find((item) => item.item_id === prepared.item_id).restored, true);
    await cdp.invoke('clear_chat_session', { path: sessionPath });

    const result = {
      executable_transport: 'real Tauri IPC via WebView2 CDP',
      fixture,
      root_entries: prepared.root_entries,
      third_level_files: prepared.third_level_files,
      chat_messages_after_restart: session.messages.length,
      cleanup_operation_id: prepared.operation_id,
      quarantine_restored_after_restart: true,
      source_reappeared: true,
      completed_at: new Date().toISOString(),
    };
    writeFileSync(resultPath, `${JSON.stringify(result, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(result)}\n`);
  }
} finally {
  cdp.close();
}
