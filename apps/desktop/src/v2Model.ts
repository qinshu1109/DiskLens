import type { AdvisorResponse, DirectorySummary } from './types';

export function diskSummaryCopy(name: string, path: string) {
  const comparable = (value: string) => value.replace(/\//g, '\\').replace(/\\+$/, '').toLocaleLowerCase();
  const sameLocation = Boolean(name && path && comparable(name) === comparable(path));
  return {
    title: sameLocation ? path : name || path,
    subtitle: sameLocation ? null : path || null,
  };
}

export interface Breadcrumb {
  label: string;
  path: string;
}

function trimTrailingSeparators(path: string): string {
  if (/^[A-Za-z]:[\\/]$/.test(path)) return path.replace('/', '\\');
  return path.replace(/[\\/]+$/, '');
}

function pathLabel(path: string): string {
  const segments = path.split(/[\\/]/).filter(Boolean);
  return segments[segments.length - 1] ?? path;
}

export function buildBreadcrumbs(rootPath: string, currentPath: string): Breadcrumb[] {
  const root = trimTrailingSeparators(rootPath);
  const current = trimTrailingSeparators(currentPath);
  const rootLower = root.toLocaleLowerCase();
  const currentLower = current.toLocaleLowerCase();
  const rootPrefix = /[\\/]$/.test(rootLower) ? rootLower : `${rootLower}\\`;
  if (currentLower !== rootLower && !currentLower.startsWith(rootPrefix)) {
    return [{ label: pathLabel(root), path: root }];
  }

  const crumbs: Breadcrumb[] = [{ label: pathLabel(root), path: root }];
  const remainder = current.slice(root.length).replace(/^[\\/]+/, '');
  if (!remainder) return crumbs;
  let path = root;
  for (const segment of remainder.split(/[\\/]/).filter(Boolean)) {
    const separator = path.endsWith('\\') || path.endsWith('/') ? '' : '\\';
    path = `${path}${separator}${segment}`;
    crumbs.push({ label: segment, path });
  }
  return crumbs;
}

export function canEnterEntry(entry: { kind: string; error?: string | null }): boolean {
  return entry.kind === 'directory' && !entry.error;
}

export function applyAdvisorRisk(
  row: DirectorySummary,
  path: string,
  evidenceHash: string,
  response: Pick<AdvisorResponse, 'risk_level' | 'confidence' | 'summary'>,
  analyzedAt: string,
): DirectorySummary {
  if (row.path !== path || row.risk_assessment.source !== 'unknown') return row;
  return {
    ...row,
    evidence_hash: evidenceHash,
    risk_assessment: {
      level: response.risk_level,
      source: 'ai_advice',
      reason: response.summary,
      confidence: response.confidence,
      analyzed_at: analyzedAt,
      evidence_hash: evidenceHash,
      stale: false,
    },
  };
}

export function canSelectForCleanup(entry: DirectorySummary, currentPath: string, scanRoot: string): boolean {
  if (entry.protected || entry.error || entry.cleanup_scope === 'blocked') return false;
  if (entry.kind !== 'directory') return entry.kind === 'file';
  const atScanRoot = trimTrailingSeparators(currentPath).toLocaleLowerCase()
    === trimTrailingSeparators(scanRoot).toLocaleLowerCase();
  if (!atScanRoot) return true;
  return entry.risk_assessment.source === 'local_heuristic'
    && entry.risk_assessment.level === 'safe'
    && entry.cleanup_scope === 'whole';
}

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
