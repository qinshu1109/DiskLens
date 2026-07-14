import { RotateCcw, ShieldCheck, Trash2, X } from 'lucide-react';
import { formatBytes } from '../format';
import selectionScope from '../assets/selection-scope.svg';

type Props = {
  count: number;
  measuredBytes: number | null;
  busy: boolean;
  onClear: () => void;
  onPreview: () => void;
};

export function CleanupBar({ count, measuredBytes, busy, onClear, onPreview }: Props) {
  if (count === 0) return null;
  return (
    <div className="cleanup-bar" role="region" aria-label="清理选择摘要">
      <div className="cleanup-selection">
        <span className="cleanup-selection-icon" aria-hidden="true"><img src={selectionScope} alt="" /><b>{count}</b></span>
        <div><strong>已选择 {count} 个具体项目</strong><span>执行资格与容量由后端预览复核</span></div>
      </div>
      <div className="cleanup-metric"><span>实测处理范围</span><strong>{measuredBytes == null ? '待预览' : formatBytes(measuredBytes)}</strong></div>
      <div className="cleanup-guarantees">
        <span><Trash2 size={14} />不永久删除</span>
        <span><RotateCcw size={14} />恢复方式如实区分</span>
        <span><ShieldCheck size={14} />执行前再次校验</span>
      </div>
      <button className="text-button" onClick={onClear}><X size={14} />清空选择</button>
      <button className="primary-button cleanup-action" disabled={busy} onClick={onPreview}>
        <Trash2 size={16} />{busy ? '正在准备…' : '查看清理范围'}
      </button>
    </div>
  );
}
