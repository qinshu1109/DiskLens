import { useMemo, useRef, useState } from 'react';
import { Folder, MoreHorizontal, ShieldCheck } from 'lucide-react';
import { formatBytes, formatCount } from '../format';
import type { DirectorySummary } from '../types';
import { sortDirectories, virtualWindow } from '../v2Model';

const ROW_HEIGHT = 54;
const OVERSCAN = 4;

type Props = {
  rows: DirectorySummary[];
  total: number;
  rootSize: number;
  selectedPath: string | null;
  checkedPaths: Set<string>;
  onSelect: (row: DirectorySummary) => void;
  onToggle: (row: DirectorySummary) => void;
  onToggleAll: () => void;
  onReveal: (path: string) => void;
};

function riskLabel(row: DirectorySummary): { label: string; tone: string } {
  if (row.protected) return { label: '系统保护', tone: 'protected' };
  if (row.scaffold_id) return { label: '可检查', tone: 'known' };
  return { label: '待确认', tone: 'unknown' };
}

export function DirectoryTable({
  rows,
  total,
  rootSize,
  selectedPath,
  checkedPaths,
  onSelect,
  onToggle,
  onToggleAll,
  onReveal,
}: Props) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(560);
  const [descending, setDescending] = useState(true);
  const sortedRows = useMemo(() => sortDirectories(rows, descending), [descending, rows]);
  const visible = virtualWindow(scrollTop, viewportHeight, ROW_HEIGHT, sortedRows.length, OVERSCAN);
  const slice = useMemo(() => sortedRows.slice(visible.start, visible.end), [sortedRows, visible.end, visible.start]);
  const selectable = rows.filter((row) => !row.protected);
  const allChecked = selectable.length > 0 && selectable.every((row) => checkedPaths.has(row.path));
  const partiallyChecked = selectable.some((row) => checkedPaths.has(row.path));

  return (
    <section className="directory-list" aria-label="目录列表">
      <div className="table-heading">
        <div>
          <h2>目录</h2>
        <span>{total.toLocaleString()} 个结果，按大小{descending ? '降序' : '升序'}</span>
        </div>
        <span className="table-help">勾选只会加入清理预览，不会立即删除</span>
      </div>

      <div className="directory-grid directory-header" role="row">
        <label className="checkbox-cell" title="选择当前已加载的安全目录">
          <input
            type="checkbox"
            checked={allChecked}
            ref={(input) => { if (input) input.indeterminate = !allChecked && partiallyChecked; }}
            onChange={onToggleAll}
            aria-label="选择全部可处理目录"
          />
        </label>
        <span>文件夹</span>
        <button className="sort-button" type="button" aria-label={`当前按大小${descending ? '降序' : '升序'}排列，点击切换`} onClick={() => setDescending((value) => !value)}>大小 {descending ? '↓' : '↑'}</button>
        <span className="optional-column usage-column">占用</span>
        <span className="optional-column count-column">项目</span>
        <span>风险</span>
        <span aria-hidden="true" />
      </div>

      {rows.length === 0 ? (
        <div className="table-empty">
          <Folder size={28} strokeWidth={1.5} />
          <strong>没有匹配的目录</strong>
          <span>换一个路径关键词，或重新扫描当前磁盘。</span>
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
          aria-label="虚拟化目录结果"
        >
          <div className="virtual-spacer" style={{ height: visible.totalHeight }}>
            <div style={{ transform: `translateY(${visible.offset}px)` }}>
              {slice.map((row) => {
                const risk = riskLabel(row);
                const ratio = rootSize > 0 ? Math.min(100, (row.size / rootSize) * 100) : 0;
                const selected = row.path === selectedPath;
                return (
                  <div
                    className={`directory-grid directory-row${selected ? ' is-current' : ''}`}
                    style={{ height: ROW_HEIGHT }}
                    role="row"
                    aria-selected={selected}
                    key={row.path}
                    onClick={() => onSelect(row)}
                  >
                    <label className="checkbox-cell" onClick={(event) => event.stopPropagation()}>
                      <input
                        type="checkbox"
                        checked={checkedPaths.has(row.path)}
                        disabled={row.protected}
                        onChange={() => onToggle(row)}
                        aria-label={row.protected ? `${row.name} 受保护，不能选择` : `选择 ${row.name}`}
                      />
                    </label>
                    <div className="directory-name-cell">
                      <span className="folder-glyph"><Folder size={17} fill="currentColor" /></span>
                      <span className="directory-copy">
                        <strong title={row.name}>{row.name}</strong>
                        <span title={row.path} aria-label={row.path}>{row.path}</span>
                      </span>
                    </div>
                    <span className="numeric-cell">{formatBytes(row.size)}</span>
                    <div className="optional-column usage-cell" aria-label={`占当前扫描容量 ${ratio.toFixed(1)}%`}>
                      <span>{ratio.toFixed(ratio >= 10 ? 0 : 1)}%</span>
                      <div className="usage-track"><i style={{ width: `${Math.max(2, ratio)}%` }} /></div>
                    </div>
                    <span className="optional-column count-cell">{formatCount(row.file_count)}</span>
                    <span className={`risk-chip ${risk.tone}`}>
                      {row.protected && <ShieldCheck size={12} />}{risk.label}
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
    </section>
  );
}
