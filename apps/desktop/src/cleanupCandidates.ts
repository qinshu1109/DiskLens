import type { CleanupCandidateInput } from './types';

function safeRelativePath(value: string): string | null {
  const normalized = value.trim().replaceAll('/', '\\').replace(/^\.\\/, '');
  if (!normalized || normalized === '.' || normalized.startsWith('\\') || /^[A-Za-z]:/.test(normalized)) return null;
  const components = normalized.split('\\').filter(Boolean);
  if (components.length === 0 || components.some((component) => component === '.' || component === '..')) return null;
  return components.join('\\');
}

export function candidatesFromAdvice(
  rootPath: string,
  safeItems: readonly string[],
  selectedItems: ReadonlySet<string>,
): CleanupCandidateInput[] {
  const root = rootPath.replace(/[\\/]+$/, '');
  const seen = new Set<string>();
  const candidates: CleanupCandidateInput[] = [];
  for (const item of safeItems) {
    if (!selectedItems.has(item)) continue;
    const relative = safeRelativePath(item);
    if (!relative) continue;
    const key = relative.toLocaleLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    candidates.push({ path: `${root}\\${relative}`, basis: 'user_selected', selection_root: rootPath });
  }
  return candidates;
}
