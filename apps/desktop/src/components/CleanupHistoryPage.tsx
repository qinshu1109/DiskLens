import { useCallback, useEffect, useMemo, useState } from 'react';
import { ArchiveRestore, ChevronDown, ChevronUp, History, LoaderCircle, RefreshCw, RotateCcw } from 'lucide-react';
import { api } from '../api';
import { formatBytes } from '../format';
import type { CleanupOperation } from '../types';
import emptyHistory from '../assets/empty-history.png';

type Props = {
  revision: number;
  onNotice: (tone: 'success' | 'warning', text: string) => void;
  onOpenRecycle: () => void;
  onRestored: () => void;
};

type Filter = 'all' | 'recycle' | 'quarantine' | 'failed';

const actionLabel = {
  recycle: 'Windows 回收站',
  quarantine: '应用隔离区',
  delete: '永久删除（旧记录）',
} as const;

function formatDiskChange(value?: number | null) {
  if (value == null) return '未取得磁盘观测';
  return `${value >= 0 ? '+' : '-'}${formatBytes(Math.abs(value))}`;
}

export function CleanupHistoryPage({ revision, onNotice, onOpenRecycle, onRestored }: Props) {
  const [operations, setOperations] = useState<CleanupOperation[]>([]);
  const [filter, setFilter] = useState<Filter>('all');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [restoring, setRestoring] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setOperations(await api.listCleanupHistory());
    } catch (loadError) {
      setError(String(loadError));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { void load(); }, [load, revision]);

  const visible = useMemo(() => operations.filter((operation) => {
    if (filter === 'all') return true;
    if (filter === 'failed') return operation.failure_count > 0;
    return operation.action === filter;
  }), [filter, operations]);

  const restore = async (operation: CleanupOperation, itemId: string) => {
    if (!window.confirm('确认把这个项目从 DiskLens 隔离区恢复到原路径？')) return;
    setRestoring(itemId);
    try {
      const result = await api.restoreQuarantine(operation.operation_id, itemId);
      onNotice('success', `已恢复：${result.source}`);
      onRestored();
      await load();
    } catch (restoreError) {
      onNotice('warning', `恢复失败：${String(restoreError)}`);
    } finally {
      setRestoring(null);
    }
  };

  return (
    <main className="history-page" aria-label="清理历史">
      <header className="history-heading">
        <div><span className="history-mark"><History size={20} /></span><div><h1>清理历史</h1><p>区分 Windows 回收站与应用隔离区的真实恢复能力</p></div></div>
        <button type="button" className="secondary-button" onClick={() => void load()} disabled={loading}><RefreshCw size={15} className={loading ? 'spin' : ''} />刷新</button>
      </header>

      <div className="history-filters" role="group" aria-label="筛选清理历史">
        {(['all', 'recycle', 'quarantine', 'failed'] as const).map((value) => (
          <button key={value} type="button" className={filter === value ? 'active' : ''} onClick={() => setFilter(value)}>
            {value === 'all' ? '全部' : value === 'recycle' ? '回收站' : value === 'quarantine' ? '隔离区' : '含失败'}
          </button>
        ))}
      </div>

      {loading ? <div className="history-empty"><LoaderCircle className="spin" size={22} />正在读取清理历史…</div>
        : error ? <div className="history-empty error">读取失败：{error}<button onClick={() => void load()}>重试</button></div>
          : visible.length === 0 ? <div className="history-empty"><img className="empty-illustration history-empty-illustration" src={emptyHistory} alt="" /><strong>暂无符合条件的清理记录</strong><span>执行过的回收站与隔离区操作会显示在这里。</span></div>
            : <div className="history-list">{visible.map((operation) => {
              const open = expanded === operation.operation_id;
              return (
                <article className="history-operation" key={operation.operation_id}>
                  <button className="history-summary" type="button" onClick={() => setExpanded(open ? null : operation.operation_id)} aria-expanded={open}>
                    <span className={`history-action ${operation.action}`}>{operation.action === 'quarantine' ? <ArchiveRestore size={17} /> : <RotateCcw size={17} />}{actionLabel[operation.action]}</span>
                    <span><strong>{new Date(operation.timestamp).toLocaleString('zh-CN')}</strong><small>{operation.operation_id}</small></span>
                    <span><strong>{operation.success_count}/{operation.item_count} 成功</strong><small>{operation.failure_count > 0 ? `${operation.failure_count} 项失败` : '全部项目已记录'}</small></span>
                    <span><strong>{formatBytes(operation.processed_bytes)} 已处理</strong><small>磁盘变化 {formatDiskChange(operation.actual_free_space_change)}</small></span>
                    {open ? <ChevronUp size={17} /> : <ChevronDown size={17} />}
                  </button>
                  {open && <div className="history-details">
                    {operation.action === 'recycle' && <div className="history-recovery-note"><RotateCcw size={16} /><span>此操作不能在应用内一键恢复，需要在 Windows 回收站中恢复。</span><button className="secondary-button compact-button" onClick={onOpenRecycle}>打开回收站</button></div>}
                    {operation.items.map((item) => (
                      <div className="history-item" key={item.item_id}>
                        <span><strong title={item.source}>{item.source}</strong><small>{item.error ?? `${formatBytes(item.processed_bytes)} · ${item.restored ? `已于 ${new Date(item.restored_at ?? '').toLocaleString('zh-CN')} 恢复` : item.success ? '处理成功' : '处理失败'}`}</small></span>
                        {operation.action === 'quarantine' && item.success && !item.restored && <button type="button" className="secondary-button compact-button" disabled={restoring === item.item_id} onClick={() => void restore(operation, item.item_id)}>{restoring === item.item_id ? <LoaderCircle className="spin" size={14} /> : <ArchiveRestore size={14} />}恢复</button>}
                      </div>
                    ))}
                  </div>}
                </article>
              );
            })}</div>}
    </main>
  );
}
