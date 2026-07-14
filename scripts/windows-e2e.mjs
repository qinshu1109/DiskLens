import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';

const workspace = resolve(import.meta.dirname, '..');
const fixture = resolve(process.argv[2] || join(process.env.LOCALAPPDATA, 'Temp', 'DiskLens-E2E-Functional-Gaps'));
const exe = resolve(process.argv[3] || join(workspace, 'target', 'debug', 'DiskLens.exe'));
const artifacts = join(workspace, 'artifacts');
const cdpPort = 9223;
const mockPort = 8789;

assert(existsSync(fixture), `fixture missing: ${fixture}`);
assert(existsSync(exe), `Tauri executable missing: ${exe}`);
mkdirSync(artifacts, { recursive: true });
const progressPath = join(artifacts, 'windows-e2e-progress.log');
writeFileSync(progressPath, '');

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const mark = (stage) => {
  const line = `${new Date().toISOString()} E2E_STAGE ${stage}\n`;
  appendFileSync(progressPath, line);
  process.stdout.write(line);
};

class Cdp {
  constructor(socket, appPid) {
    this.socket = socket;
    this.appPid = appPid;
    this.nextId = 1;
    this.pending = new Map();
    socket.addEventListener('message', (event) => {
      const message = JSON.parse(event.data);
      if (message.id && this.pending.has(message.id)) {
        const { resolve: accept, reject } = this.pending.get(message.id);
        this.pending.delete(message.id);
        if (message.error) reject(new Error(message.error.message)); else accept(message.result);
      }
      if (message.method === 'Page.javascriptDialogOpening') {
        void this.send('Page.handleJavaScriptDialog', { accept: true });
      }
    });
    const rejectPending = () => {
      const error = new Error('DiskLens CDP connection closed');
      for (const pending of this.pending.values()) pending.reject(error);
      this.pending.clear();
    };
    socket.addEventListener('close', rejectPending);
    socket.addEventListener('error', rejectPending);
  }

  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolvePromise, reject) => {
      this.pending.set(id, { resolve: resolvePromise, reject });
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }

  async evaluate(expression) {
    const response = await this.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (response.exceptionDetails) throw new Error(response.exceptionDetails.text || 'CDP evaluation failed');
    return response.result.value;
  }

  async wait(expression, label, timeout = 30_000) {
    const deadline = Date.now() + timeout;
    let lastError;
    while (Date.now() < deadline) {
      try {
        if (await this.evaluate(expression)) return;
      } catch (error) { lastError = error; }
      await sleep(120);
    }
    throw new Error(`timeout waiting for ${label}${lastError ? `: ${lastError}` : ''}`);
  }

  async clickText(selector, text) {
    const clicked = await this.evaluate(`(() => {
      const element = [...document.querySelectorAll(${JSON.stringify(selector)})]
        .find((item) => item.textContent?.trim().includes(${JSON.stringify(text)}));
      if (!element) return false;
      element.click(); return true;
    })()`);
    assert(clicked, `element not found: ${selector} containing ${text}`);
  }

  async setValue(selector, value) {
    const changed = await this.evaluate(`(() => {
      const element = document.querySelector(${JSON.stringify(selector)});
      if (!element) return false;
      const prototype = element instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(prototype, 'value').set.call(element, ${JSON.stringify(value)});
      element.dispatchEvent(new Event('input', { bubbles: true }));
      element.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    })()`);
    assert(changed, `input not found: ${selector}`);
  }

  async screenshot(filename) {
    const result = await this.send('Page.captureScreenshot', { format: 'png', fromSurface: true });
    writeFileSync(join(artifacts, filename), Buffer.from(result.data, 'base64'));
  }

  async resize(width, height) {
    const script = `
      Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class PinkbinE2EWindow {
  [DllImport("user32.dll", SetLastError = true)]
  public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int x, int y, int cx, int cy, uint flags);
}
'@;
      $handle = (Get-Process -Id ${this.appPid} -ErrorAction Stop).MainWindowHandle;
      if ($handle -eq [IntPtr]::Zero -or -not [PinkbinE2EWindow]::SetWindowPos($handle, [IntPtr]::Zero, 0, 0, ${width}, ${height}, 6)) { exit 1 }
    `;
    const resized = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], {
      encoding: 'utf8',
      windowsHide: true,
    });
    assert.equal(resized.status, 0, `native window resize failed: ${resized.stderr}`);
    await sleep(250);
    const noOverflow = await this.evaluate(`document.documentElement.scrollWidth <= innerWidth && document.documentElement.scrollHeight <= innerHeight`);
    assert(noOverflow, `page overflow at ${width}x${height}`);
  }

  close() { this.socket.close(); }
}

async function connectCdp(appPid, timeout = 20_000) {
  const deadline = Date.now() + timeout;
  let page;
  while (Date.now() < deadline) {
    try {
      const pages = await fetch(`http://127.0.0.1:${cdpPort}/json`).then((response) => response.json());
      page = pages.find((candidate) => candidate.type === 'page' && candidate.title === 'DiskLens · 盘鉴');
      if (page) break;
    } catch { /* process still starting */ }
    await sleep(150);
  }
  assert(page, 'DiskLens CDP target did not appear');
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((accept, reject) => {
    socket.addEventListener('open', accept, { once: true });
    socket.addEventListener('error', reject, { once: true });
  });
  const cdp = new Cdp(socket, appPid);
  await cdp.send('Page.enable');
  await cdp.send('Runtime.enable');
  await cdp.wait(`document.readyState === 'complete' && Boolean(document.querySelector('.toolbar'))`, 'DiskLens UI');
  return cdp;
}

function startMock() {
  const child = spawn(process.execPath, [join(workspace, 'scripts', 'openai-compatible-mock.mjs')], {
    cwd: workspace,
    env: { ...process.env, PINKBIN_MOCK_PORT: String(mockPort), PINKBIN_MOCK_MODE: 'structured' },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  return new Promise((accept, reject) => {
    const timeout = setTimeout(() => reject(new Error('mock server startup timed out')), 5_000);
    child.stdout.on('data', (chunk) => {
      if (String(chunk).includes('PINKBIN_MOCK_READY')) { clearTimeout(timeout); accept(child); }
    });
    child.once('exit', (code) => { clearTimeout(timeout); reject(new Error(`mock exited early: ${code}`)); });
  });
}

function startApp() {
  const child = spawn(exe, [], { cwd: workspace, stdio: 'ignore', windowsHide: false });
  child.once('exit', (code, signal) => mark(`app-exit code=${code ?? 'null'} signal=${signal ?? 'none'}`));
  return child;
}

async function stopApp(child) {
  if (child.exitCode != null) return;
  child.kill();
  await Promise.race([new Promise((accept) => child.once('exit', accept)), sleep(5_000)]);
}

async function chooseAndScan(cdp) {
  mark('folder-dialog-opening');
  const clicked = await cdp.evaluate(`(() => { const button = document.querySelector('.path-picker'); if (!button) return false; button.click(); return true; })()`);
  assert(clicked, 'path picker button not found');
  mark('folder-dialog-open-requested');
  const selected = spawnSync('powershell.exe', [
    '-NoProfile', '-NonInteractive', '-File', join(workspace, 'scripts', 'windows-native-ui.ps1'),
    '-Action', 'select-folder', '-AppProcessId', String(cdp.appPid), '-DirectoryPath', fixture,
  ], { encoding: 'utf8', windowsHide: true });
  assert.equal(selected.status, 0, `native folder selection failed: ${selected.stderr}`);
  mark('folder-dialog-submitted');
  await cdp.wait(
    `document.querySelector('.path-picker span')?.textContent?.includes(${JSON.stringify(basename(fixture))})`,
    'native folder selection',
    180_000,
  );
  mark('folder-selection-observed');
  await cdp.clickText('.scan-button', '扫描');
  mark('scan-clicked');
  await cdp.wait(`document.querySelector('.scan-status.complete') && document.body.textContent.includes('loose-file.txt')`, 'fixture scan and direct files', 45_000);
}

async function doubleClickRow(cdp, name) {
  const opened = await cdp.evaluate(`(() => {
    const row = [...document.querySelectorAll('.directory-row')].find((item) =>
      item.querySelector('.directory-copy strong')?.textContent === ${JSON.stringify(name)});
    if (!row) return false;
    row.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, button: 0, detail: 2 }));
    return true;
  })()`);
  assert(opened, `row not found: ${name}`);
}

async function clickRow(cdp, name) {
  const clicked = await cdp.evaluate(`(() => {
    const row = [...document.querySelectorAll('.directory-row')].find((item) =>
      item.querySelector('.directory-copy strong')?.textContent === ${JSON.stringify(name)});
    if (!row) return false; row.click(); return true;
  })()`);
  assert(clicked, `row not found: ${name}`);
}

async function configureMock(cdp) {
  await cdp.evaluate(`document.querySelector('[aria-label="AI 设置"]')?.click()`);
  await cdp.wait(`document.querySelector('.settings-modal input') && !document.querySelector('.settings-body')?.getAttribute('aria-busy')?.includes('true')`, 'AI settings');
  const baseSelector = '.settings-body .form-field:nth-of-type(1) input';
  const modelSelector = '.settings-body .form-field:nth-of-type(3) input';
  await cdp.setValue(baseSelector, `http://127.0.0.1:${mockPort}/v1`);
  await cdp.setValue(modelSelector, 'disklens-e2e');
  await cdp.clickText('.modal-actions button', '测试连接');
  await cdp.wait(`document.querySelector('.form-status.success')?.textContent?.includes('结构化响应已验证')`, 'strict structured connection test');
  await cdp.clickText('.modal-actions button', '保存');
  await cdp.wait(`!document.querySelector('.settings-modal')`, 'settings saved');
}

async function dragRowToInspector(cdp, name) {
  const points = await cdp.evaluate(`(() => {
    const row = [...document.querySelectorAll('.directory-row')].find((item) => item.querySelector('.directory-copy strong')?.textContent === ${JSON.stringify(name)});
    const target = document.querySelector('.inspector');
    if (!row || !target) return null;
    const from = row.getBoundingClientRect(); const to = target.getBoundingClientRect();
    return { x1: from.left + from.width * .35, y1: from.top + from.height / 2, x2: to.left + to.width / 2, y2: to.top + to.height / 2 };
  })()`);
  assert(points, `drag source not found: ${name}`);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: points.x1, y: points.y1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: points.x1, y: points.y1, button: 'left', buttons: 1, clickCount: 1 });
  for (let step = 1; step <= 12; step += 1) {
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: points.x1 + (points.x2 - points.x1) * step / 12, y: points.y1 + (points.y2 - points.y1) * step / 12, button: 'left', buttons: 1 });
    await sleep(30);
  }
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: points.x2, y: points.y2, button: 'left', buttons: 0, clickCount: 1 });
}

async function dragExplorerDirectory(cdp, directoryName) {
  const target = await cdp.evaluate(`(() => {
    const rect = document.querySelector('.inspector')?.getBoundingClientRect();
    return rect ? { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2) } : null;
  })()`);
  assert(target, 'AI inspector drop target not found');
  const dragged = spawnSync('powershell.exe', [
    '-NoProfile', '-NonInteractive', '-File', join(workspace, 'scripts', 'windows-native-ui.ps1'),
    '-Action', 'drag-directory', '-AppProcessId', String(cdp.appPid), '-DirectoryPath', fixture,
    '-DirectoryName', directoryName, '-TargetX', String(target.x), '-TargetY', String(target.y),
  ], { encoding: 'utf8', windowsHide: true, timeout: 30_000 });
  assert.equal(dragged.status, 0, `Explorer directory drag failed: ${dragged.stderr}`);
  await cdp.wait(
    `document.querySelector('.inspector-summary')?.textContent?.includes(${JSON.stringify(directoryName)}) && document.body.textContent.includes('第 1 轮中文回答')`,
    'Explorer native directory drop',
    180_000,
  );
}

async function ask(cdp, question, expectedTurn) {
  await cdp.setValue('[aria-label="继续追问"]', question);
  await cdp.evaluate(`document.querySelector('.ai-compose')?.requestSubmit()`);
  await cdp.wait(`document.body.textContent.includes(${JSON.stringify(`第 ${expectedTurn} 轮中文回答`)})`, `AI turn ${expectedTurn}`, 20_000);
}

async function initialRun(app) {
  mark('initial-connect');
  const cdp = await connectCdp(app.pid);
  await cdp.resize(1536, 960);
  await chooseAndScan(cdp);
  mark('fixture-scanned');
  for (const name of ['cache', 'documents', 'app', 'loose-file.txt']) {
    assert(await cdp.evaluate(`document.body.textContent.includes(${JSON.stringify(name)})`), `root entry missing: ${name}`);
  }
  await doubleClickRow(cdp, 'cache');
  await cdp.wait(`document.body.textContent.includes('browser') && document.body.textContent.includes('logs')`, 'second-level directories');
  await doubleClickRow(cdp, 'browser');
  await cdp.wait(`document.body.textContent.includes('a.cache') && document.body.textContent.includes('b.tmp')`, 'third-level files');
  await cdp.screenshot('ui-nested-files.png');
  mark('nested-navigation');

  await cdp.clickText('.breadcrumbs button', basename(fixture));
  await cdp.wait(`document.body.textContent.includes('loose-file.txt')`, 'return to root breadcrumb');
  await configureMock(cdp);
  mark('advisor-configured');
  await dragRowToInspector(cdp, 'app');
  await cdp.wait(`document.body.textContent.includes('第 1 轮中文回答')`, 'internal drag auto analysis', 20_000);
  mark('internal-drag');
  await dragExplorerDirectory(cdp, 'documents');
  mark('explorer-drag');
  await cdp.resize(1536, 960);
  await cdp.clickText('.breadcrumbs button', basename(fixture));
  await clickRow(cdp, 'app');
  await cdp.clickText('.inspector-tabs button', 'AI 分析');
  await cdp.wait(`document.body.textContent.includes('第 1 轮中文回答')`, 'return to app chat session');
  await ask(cdp, '第二个问题：有什么影响？', 2);
  await ask(cdp, '第三个问题：给出保守方案。', 3);
  assert.equal(await cdp.evaluate(`document.querySelectorAll('.chat-bubble.user').length`), 3);
  await cdp.resize(1280, 720);
  await cdp.screenshot('ui-drag-ai-chat.png');
  await cdp.screenshot('ui-risk-updated.png');
  mark('three-turn-chat');

  await cdp.clickText('.breadcrumbs button', basename(fixture));
  await doubleClickRow(cdp, 'cache');
  await cdp.wait(`document.body.textContent.includes('browser') && document.body.textContent.includes('logs')`, 'cache directory page');
  await doubleClickRow(cdp, 'browser');
  await cdp.wait(`document.body.textContent.includes('a.cache')`, 'cleanup file page');
  const selected = await cdp.evaluate(`(() => {
    const row = [...document.querySelectorAll('.directory-row')].find((item) => item.querySelector('.directory-copy strong')?.textContent === 'a.cache');
    const checkbox = row?.querySelector('input[type="checkbox"]'); if (!checkbox || checkbox.disabled) return false; checkbox.click(); return true;
  })()`);
  assert(selected, 'specific cleanup file could not be selected');
  await cdp.clickText('.cleanup-action', '查看清理范围');
  await cdp.wait(`document.querySelector('.cleanup-modal') && document.body.textContent.includes('实测处理 1 个项目')`, 'backend cleanup preview');
  await cdp.clickText('.cleanup-mode-picker button', 'DiskLens 隔离区');
  await cdp.wait(`document.querySelector('.cleanup-mode-picker button.active')?.textContent.includes('DiskLens 隔离区')`, 'quarantine preview');
  await cdp.clickText('.danger-action', '移入隔离区');
  await cdp.wait(`document.querySelector('.result-modal') && document.body.textContent.includes('可在应用内恢复')`, 'quarantine result');
  await cdp.clickText('.result-modal .primary-button', '完成');
  await sleep(1_000);
  mark('quarantine-executed');
  cdp.close();
}

async function restartRun(app) {
  mark('restart-connect');
  const cdp = await connectCdp(app.pid);
  await cdp.resize(1536, 960);
  await cdp.clickText('.primary-nav button', '清理历史');
  await cdp.wait(`document.body.textContent.includes('应用隔离区')`, 'persistent cleanup history');
  await cdp.clickText('.history-summary', '应用隔离区');
  await cdp.wait(`document.querySelector('.history-item button')`, 'quarantine restore action');
  await cdp.clickText('.history-item button', '恢复');
  await cdp.wait(`document.body.textContent.includes('已于')`, 'quarantine restore completion');
  assert(existsSync(join(fixture, 'cache', 'browser', 'a.cache')), 'restored source path did not reappear');
  await cdp.screenshot('ui-cleanup-history.png');
  mark('history-restored');

  await cdp.clickText('.primary-nav button', '扫描');
  await chooseAndScan(cdp);
  await clickRow(cdp, 'app');
  await cdp.clickText('.inspector-tabs button', 'AI 分析');
  await cdp.wait(`document.body.textContent.includes('第 3 轮中文回答') && document.querySelectorAll('.chat-bubble.user').length === 3`, 'chat history after process restart');
  mark('chat-restored');
  cdp.close();
}

let mock;
let app;
try {
  mark('mock-starting');
  mock = await startMock();
  mark('app-starting');
  app = startApp();
  await initialRun(app);
  await stopApp(app);
  await sleep(800);
  app = startApp();
  await restartRun(app);
  const identity = {
    path: exe,
    sha256: createHash('sha256').update(readFileSync(exe)).digest('hex').toUpperCase(),
    pid: app.pid,
    fixture,
    verified: ['native-folder-dialog', 'three-level-navigation', 'files', 'internal-drag', 'explorer-directory-drop', 'three-turn-chat', 'chat-restart', 'quarantine-history-restart-restore', '1536x960', '1280x720'],
  };
  writeFileSync(join(artifacts, 'windows-e2e-runtime.json'), `${JSON.stringify(identity, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(identity)}\n`);
} finally {
  if (app) await stopApp(app);
  if (mock && mock.exitCode == null) mock.kill();
}
