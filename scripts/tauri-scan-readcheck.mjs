import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const scanPath = process.argv[2] || 'F:\\';
const repeat = Number(process.argv[3] || 3);
const output = resolve(process.argv[4] || 'artifacts/mft-readcheck.json');
const pages = await fetch('http://127.0.0.1:9223/json').then((response) => response.json());
const page = pages.find((candidate) => candidate.type === 'page' && candidate.title === 'DiskLens · 盘鉴');
if (!page) throw new Error('DiskLens CDP page not found');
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
const send = (method, params) => new Promise((accept, reject) => {
  const id = nextId++;
  pending.set(id, { resolve: accept, reject });
  socket.send(JSON.stringify({ id, method, params }));
});

const results = [];
for (let run = 1; run <= repeat; run += 1) {
  const expression = `(async () => {
    const started = performance.now();
    const result = await window.__TAURI_INTERNALS__.invoke('scan_path', { path: ${JSON.stringify(scanPath)} });
    return {
      run: ${run}, elapsed_ms: Math.round(performance.now() - started),
      root_path: result.root.path, bytes: result.root.size, files: result.root.file_count,
      direct_entries: result.page.total
    };
  })()`;
  const response = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (response.exceptionDetails) throw new Error(response.exceptionDetails.text || `scan run ${run} failed`);
  results.push(response.result.value);
}
socket.close();
const evidence = { executable_transport: 'real Tauri IPC via WebView2 CDP', scan_path: scanPath, results };
writeFileSync(output, `${JSON.stringify(evidence, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(evidence)}\n`);
