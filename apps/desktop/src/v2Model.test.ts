import assert from 'node:assert/strict';
import test from 'node:test';
import type { DirectorySummary } from './types.ts';
import { isDemoEnabled, selectionStats, toggleSelection, virtualWindow } from './v2Model.ts';

const directory = (path: string, size: number, protectedPath = false): DirectorySummary => ({
  name: path.split('\\').pop() || path,
  path,
  size,
  file_count: 1,
  child_count: 0,
  top_extensions: [],
  protected: protectedPath,
  protection_reason: protectedPath ? '系统保护目录' : null,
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

