import { useMemo, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight, File, Folder, FolderInput, MoreHorizontal, ShieldCheck } from 'lucide-react';
import { formatBytes, formatCount } from '../format';
import emptyScan from '../assets/empty-scan.png';
import type { EntrySort, EntrySummary } from '../types';
import { buildBreadcrumbs, canEnterEntry, virtualWindow } from '../v2Model';

const ROW_HEIGHT = 54;
const OVERSCAN = 4;

type Props = {
  rows: EntrySummary[];
  total: number;
  rootSize: number;
  rootPath: string;
  currentPath: string;
  offset: number;
  limit: number;
  sort: EntrySort;
  pageError?: string | null;
  selectedPath: string | null;
  checkedPaths: Set<string>;
  canSelect: (row: EntrySummary) => boolean;
  onSelect: (row: EntrySummary) => void;
  onEnter: (path: string) => void;
  onPage: (offset: number) => void;
  onSort: (sort: EntrySort) => void;
  onToggle: (row: EntrySummary) => void;
  onToggleAll: () => void;
  onReveal: (path: string) => void;
};

const riskNames = {
  safe: '安全范围',
  low: '低风险',
  medium: '中风险',
  high: '高风险',
  protected: '系统保护',
  unknown: '待确认',
} as const;

function nextSort(current: EntrySort, field: EntrySort['field']): EntrySort {
  return {
    field,
    direction: current.field === field && current.direction === 'asc' ? 'desc' : 'asc',
  };
}

function sortMark(sort: EntrySort, field: EntrySort['field']) {
  return sort.field === field ? (sort.direction === 'asc' ? ' ↑' : ' ↓') : '';
}

export function DirectoryTable({
  rows,
  total,
  rootSize,
  rootPath,
  currentPath,
  offset,
  limit,
  sort,
  pageError,
  selectedPath,
  checkedPaths,
  canSelect,
  onSelect,
  onEnter,
  onPage,
  onSort,
  onToggle,
  onToggleAll,
  onReveal,
}: Props) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(560);
  const visible = virtualWindow(scrollTop, viewportHeight, ROW_HEIGHT, rows.length, OVERSCAN);
  const slice = useMemo(() => rows.slice(visible.start, visible.end), [rows, visible.end, visible.start]);
  const selectable = rows.filter(canSelect);
  const allChecked = selectable.length > 0 && selectable.every((row) => checkedPaths.has(row.path));
  const partiallyChecked = selectable.some((row) => checkedPaths.has(row.path));
  const crumbs = buildBreadcrumbs(rootPath, currentPath);
  const pageStart = total === 0 ? 0 : offset + 1;
  const pageEnd = Math.min(total, offset + rows.length);

  return (
    <section className="directory-list" aria-label="目录和文件列表">
      <div className="table-heading entry-heading">
        <div className="entry-heading-copy">
          <div className="entry-heading-title">
            <h2>当前目录</h2>
            <span>{total.toLocaleString()} 个直接子项</span>
          </div>
          <nav className="breadcrumbs" aria-label="当前路径">
            {crumbs.map((crumb, index) => (
              <span key={crumb.path}>
                {index > 0 && <i aria-hidden="true">/</i>}
                <button
                  type="button"
                  disabled={crumb.path.toLocaleLowerCase() === currentPath.toLocaleLowerCase()}
                  onClick={() => onEnter(crumb.path)}
                >
                  {crumb.label}
                </button>
              </span>
            ))}
          </nav>
        </div>
        <button
          className="secondary-button compact-button"
          type="button"
          disabled={crumbs.length <= 1}
          onClick={() => onEnter(crumbs[crumbs.length - 2]?.path ?? rootPath)}
        >
          <ChevronLeft size={15} />返回上级
        </button>
      </div>

      <div className="directory-grid directory-header" role="row">
        <label className="checkbox-cell" title="选择当前页可检查项">
          <input
            type="checkbox"
            checked={allChecked}
            ref={(input) => { if (input) input.indeterminate = !allChecked && partiallyChecked; }}
            onChange={onToggleAll}
            aria-label="选择当前页可检查项"
          />
        </label>
        <button className="sort-button" type="button" onClick={() => onSort(nextSort(sort, 'name'))}>名称{sortMark(sort, 'name')}</button>
        <button className="sort-button numeric-sort" type="button" onClick={() => onSort(nextSort(sort, 'size'))}>大小{sortMark(sort, 'size')}</button>
        <span className="optional-column usage-column">占用</span>
        <span className="optional-column count-column">子项</span>
        <button className="sort-button" type="button" onClick={() => onSort(nextSort(sort, 'type'))}>类型{sortMark(sort, 'type')}</button>
        <span>风险</span>
        <span aria-hidden="true" />
      </div>

      {pageError && <div className="entry-page-error">部分内容无法读取：{pageError}</div>}
      {rows.length === 0 ? (
        <div className="table-empty">
          <img className="empty-illustration scan-empty-illustration" src={emptyScan} alt="" />
          <strong>当前目录没有匹配项</strong>
          <span>清除搜索条件，或返回上级目录。</span>
        </div>
      ) : (
        <div
          className="directory-viewport"
          ref={viewportRef}
          onScroll={(event) => {
            setScrollTop(event.currentTarget.scrollTop);
            setViewportHeight(event.currentTarget.clientHeight);
          }}
          role="rowgroup"
          aria-label="虚拟化当前页"
        >
          <div className="virtual-spacer" style={{ height: visible.totalHeight }}>
            <div style={{ transform: `translateY(${visible.offset}px)` }}>
              {slice.map((row) => {
                const ratio = rootSize > 0 ? Math.min(100, (row.size / rootSize) * 100) : 0;
                const selected = row.path === selectedPath;
                const canEnter = canEnterEntry(row);
                const selectableForCleanup = canSelect(row);
                return (
                  <div
                    className={`directory-grid directory-row entry-row ${canEnter ? 'can-enter' : ''}${selected ? ' is-current' : ''}${row.error ? ' has-error' : ''}`}
                    style={{ height: ROW_HEIGHT }}
                    role="row"
                    aria-selected={selected}
                    key={row.path}
                    title={row.error ?? (canEnter ? '双击进入目录' : undefined)}
                    onClick={() => onSelect(row)}
                    onDoubleClick={() => { if (canEnter) onEnter(row.path); }}
                  >
                    <label className="checkbox-cell" onClick={(event) => event.stopPropagation()}>
                      <input
                        type="checkbox"
                        checked={checkedPaths.has(row.path)}
                        disabled={!selectableForCleanup}
                        onChange={() => onToggle(row)}
                        aria-label={!selectableForCleanup ? `${row.name} 不能直接加入清理范围` : `选择 ${row.name}`}
                      />
                    </label>
                    <div className="directory-name-cell">
                      <span className={`folder-glyph ${row.kind}`}>
                        {row.kind === 'directory' ? <Folder size={17} fill="currentColor" /> : row.kind === 'file' ? <File size={17} /> : <FolderInput size={17} />}
                      </span>
                      <span className="directory-copy">
                        <strong title={row.name}>{row.name}</strong>
                        <span title={row.error ?? row.path}>{row.error ?? (row.kind === 'directory' ? `${row.child_count} 个子目录` : row.extension ? `.${row.extension}` : '无扩展名')}</span>
                      </span>
                    </div>
                    <span className="numeric-cell">{formatBytes(row.size)}</span>
                    <div className="optional-column usage-cell" aria-label={`占当前扫描容量 ${ratio.toFixed(1)}%`}>
                      <span>{ratio.toFixed(ratio >= 10 ? 0 : 1)}%</span>
                      <div className="usage-track"><i style={{ width: `${Math.max(2, ratio)}%` }} /></div>
                    </div>
                    <span className="optional-column count-cell">{row.kind === 'directory' ? formatCount(row.child_count + row.file_count) : '—'}</span>
                    <span className="type-cell">{row.kind === 'directory' ? '目录' : row.kind === 'file' ? (row.extension ? `.${row.extension}` : '文件') : '未知'}</span>
                    <span
                      className={`risk-chip ${row.risk_assessment.level}`}
                      title={`${row.risk_assessment.reason}（${row.risk_assessment.source}）`}
                    >
                      {row.protected && <ShieldCheck size={12} />}{riskNames[row.risk_assessment.level]}
                    </span>
                    <button
                      className="icon-button subtle"
                      type="button"
                      title="在资源管理器中打开"
                      aria-label={`打开 ${row.name} 的位置`}
                      onClick={(event) => { event.stopPropagation(); onReveal(row.path); }}
                    >
                      <MoreHorizontal size={17} />
                    </button>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      )}

      <footer className="entry-pagination" aria-label="分页">
        <span>{pageStart.toLocaleString()}–{pageEnd.toLocaleString()} / {total.toLocaleString()}</span>
        <div>
          <button type="button" className="icon-button" disabled={offset === 0} onClick={() => onPage(Math.max(0, offset - limit))} aria-label="上一页"><ChevronLeft size={16} /></button>
          <button type="button" className="icon-button" disabled={offset + limit >= total} onClick={() => onPage(offset + limit)} aria-label="下一页"><ChevronRight size={16} /></button>
        </div>
      </footer>
    </section>
  );
}
