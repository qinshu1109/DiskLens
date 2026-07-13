import type { DirectorySummary } from './types';

export function sortDirectories(rows: DirectorySummary[], descending: boolean): DirectorySummary[] {
  return [...rows].sort((left, right) => {
    const bySize = descending ? right.size - left.size : left.size - right.size;
    return bySize || left.path.localeCompare(right.path, 'zh-CN');
  });
}

export function filterDirectories(rows: DirectorySummary[], query: string): DirectorySummary[] {
  const normalized = query.trim().toLocaleLowerCase();
  if (!normalized) return rows;
  return rows.filter((row) => `${row.name} ${row.path}`.toLocaleLowerCase().includes(normalized));
}

export function toggleSelection(selected: ReadonlySet<string>, directory: DirectorySummary): Set<string> {
  const next = new Set(selected);
  if (directory.protected) {
    next.delete(directory.path);
  } else if (next.has(directory.path)) {
    next.delete(directory.path);
  } else {
    next.add(directory.path);
  }
  return next;
}

export function selectionStats(rows: DirectorySummary[], selected: ReadonlySet<string>) {
  const chosen = rows.filter((row) => selected.has(row.path) && !row.protected);
  return {
    count: chosen.length,
    bytes: chosen.reduce((total, row) => total + row.size, 0),
  };
}

export function virtualWindow(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  count: number,
  overscan = 4,
) {
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const visible = Math.ceil(viewportHeight / rowHeight);
  const end = Math.min(count, start + visible + overscan * 2);
  return { start, end, offset: start * rowHeight, totalHeight: count * rowHeight };
}

export function isDemoEnabled(search: string, isDevelopment: boolean): boolean {
  return isDevelopment && new URLSearchParams(search).get('demo') === '1';
}
