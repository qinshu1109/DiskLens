import assert from 'node:assert/strict';
import test from 'node:test';
import type { DirectorySummary } from './types.ts';
import {
  buildBreadcrumbs,
  applyAdvisorRisk,
  canEnterEntry,
  canSelectForCleanup,
  diskSummaryCopy,
  filterDirectories,
  isDemoEnabled,
  selectionStats,
  sortDirectories,
  toggleSelection,
  virtualWindow,
} from './v2Model.ts';

test('disk roots are shown once while directory summaries keep their path', () => {
  assert.deepEqual(diskSummaryCopy('D:\\', 'D:\\'), { title: 'D:\\', subtitle: null });
  assert.deepEqual(diskSummaryCopy('D:', 'D:\\'), { title: 'D:\\', subtitle: null });
  assert.deepEqual(diskSummaryCopy('WeGameApps', 'D:\\WeGameApps'), {
    title: 'WeGameApps',
    subtitle: 'D:\\WeGameApps',
  });
});

const directory = (path: string, size: number, protectedPath = false): DirectorySummary => ({
  kind: 'directory',
  name: path.split('\\').pop() || path,
  path,
  size,
  file_count: 1,
  child_count: 0,
  top_extensions: [],
  protected: protectedPath,
  protection_reason: protectedPath ? '系统保护目录' : null,
  extension: null,
  risk_assessment: {
    level: protectedPath ? 'protected' : 'unknown',
    source: protectedPath ? 'protection_policy' : 'unknown',
    reason: protectedPath ? '系统保护目录' : '尚无确定性证据',
    confidence: protectedPath ? 'high' : 'low',
    stale: false,
  },
  cleanup_scope: protectedPath ? 'blocked' : 'specific_items',
  error: null,
});

test('protected directories cannot enter cleanup selection', () => {
  const windows = directory('C:\\Windows', 500, true);
  const selected = toggleSelection(new Set<string>(), windows);

  assert.deepEqual([...selected], []);
});

test('selection totals come from selected real rows', () => {
  const rows = [directory('C:\\Cache', 120), directory('C:\\Windows', 500, true)];
  const stats = selectionStats(rows, new Set(rows.map((row) => row.path)));

  assert.deepEqual(stats, { count: 1, bytes: 120 });
});

test('virtual window renders only visible rows plus overscan', () => {
  const window = virtualWindow(540, 270, 54, 1_000, 3);

  assert.deepEqual(window, { start: 7, end: 18, offset: 378, totalHeight: 54_000 });
});

test('demo mode is impossible in production', () => {
  assert.equal(isDemoEnabled('?demo=1', true), true);
  assert.equal(isDemoEnabled('?demo=1', false), false);
  assert.equal(isDemoEnabled('', true), false);
});

test('directory sorting is stable for equal sizes', () => {
  const rows = [directory('C:\\beta', 20), directory('C:\\alpha', 20), directory('C:\\large', 30)];

  assert.deepEqual(sortDirectories(rows, true).map((row) => row.path), ['C:\\large', 'C:\\alpha', 'C:\\beta']);
  assert.deepEqual(sortDirectories(rows, false).map((row) => row.path), ['C:\\alpha', 'C:\\beta', 'C:\\large']);
});

test('directory search matches name or long path case-insensitively', () => {
  const rows = [directory('C:\\Users\\alex\\WeChat Files', 20), directory('D:\\Cache', 10)];

  assert.deepEqual(filterDirectories(rows, 'WECHAT').map((row) => row.path), ['C:\\Users\\alex\\WeChat Files']);
  assert.deepEqual(filterDirectories(rows, 'users\\alex').map((row) => row.path), ['C:\\Users\\alex\\WeChat Files']);
});

test('breadcrumbs keep the scanned root and allow returning to any ancestor', () => {
  assert.deepEqual(buildBreadcrumbs('C:\\fixture', 'C:\\fixture\\cache\\browser'), [
    { label: 'fixture', path: 'C:\\fixture' },
    { label: 'cache', path: 'C:\\fixture\\cache' },
    { label: 'browser', path: 'C:\\fixture\\cache\\browser' },
  ]);
});

test('breadcrumbs under a disk root keep every ancestor and allow returning upward', () => {
  assert.deepEqual(buildBreadcrumbs('C:\\', 'C:\\fixture\\cache'), [
    { label: 'C:', path: 'C:\\' },
    { label: 'fixture', path: 'C:\\fixture' },
    { label: 'cache', path: 'C:\\fixture\\cache' },
  ]);
});

test('only directory entries can be entered', () => {
  assert.equal(canEnterEntry({ kind: 'directory', error: null }), true);
  assert.equal(canEnterEntry({ kind: 'file', error: null }), false);
  assert.equal(canEnterEntry({ kind: 'directory', error: '目录已消失' }), false);
});

test('an unknown directory at the scan root cannot mean whole-directory cleanup', () => {
  const unknown = directory('C:\\fixture\\unknown', 100);

  assert.equal(canSelectForCleanup(unknown, 'C:\\fixture', 'C:\\fixture'), false);
  assert.equal(canSelectForCleanup(unknown, 'C:\\fixture\\parent', 'C:\\fixture'), true);
});

test('structured AI advice updates only an unknown matching directory risk label', () => {
  const unknown = directory('C:\\fixture\\cache', 100);
  const protectedRow = directory('C:\\Windows', 500, true);
  const response = {
    risk_level: 'low' as const,
    confidence: 'medium' as const,
    summary: '仅检查明确缓存文件',
  };

  const updated = applyAdvisorRisk(unknown, unknown.path, 'hash-1', response, '2026-07-14T00:00:00Z');
  assert.equal(updated.risk_assessment.source, 'ai_advice');
  assert.equal(updated.risk_assessment.level, 'low');
  assert.equal(updated.evidence_hash, 'hash-1');
  assert.equal(applyAdvisorRisk(protectedRow, protectedRow.path, 'hash-2', response, 'now'), protectedRow);
});
