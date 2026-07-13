import { RotateCcw, ShieldCheck, Trash2, X } from 'lucide-react';
import { formatBytes } from '../format';

type Props = {
  count: number;
  bytes: number;
  busy: boolean;
  onClear: () => void;
  onPreview: () => void;
};

export function CleanupBar({ count, bytes, busy, onClear, onPreview }: Props) {
  if (count === 0) return null;
  return (
    <div className="cleanup-bar" role="region" aria-label="清理选择摘要">
      <div className="cleanup-selection">
        <span className="cleanup-count">{count}</span>
        <div><strong>已选择 {count} 个目录</strong><span>预计释放容量来自当前真实选择</span></div>
      </div>
      <div className="cleanup-metric"><span>预计释放</span><strong>{formatBytes(bytes)}</strong></div>
      <div className="cleanup-guarantees">
        <span><Trash2 size={14} />将移入回收站</span>
        <span><RotateCcw size={14} />可恢复</span>
        <span><ShieldCheck size={14} />执行前再次校验</span>
      </div>
      <button className="text-button" onClick={onClear}><X size={14} />清空选择</button>
      <button className="primary-button cleanup-action" disabled={busy} onClick={onPreview}>
        <Trash2 size={16} />{busy ? '正在准备…' : '预览并移至回收站'}
      </button>
    </div>
  );
}
