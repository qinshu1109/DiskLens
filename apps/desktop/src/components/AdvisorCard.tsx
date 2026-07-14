import { ShieldCheck, ShieldAlert, ShieldX, Loader2, X } from 'lucide-react';
import type { Node, AdvisorResponse } from '../types';
import { formatBytes } from '../format';

type Props = {
  node: Node;
  advice: AdvisorResponse | null;
  onComplete: (reclaimedBytes: number) => void;
  onSkip: () => void;
  onInspect: () => Promise<void>;
};

export function AdvisorCard({ node, advice, onComplete, onSkip, onInspect }: Props) {
  void onComplete;

  const ShieldIcon = !advice
    ? Loader2
    : advice.risk_level === 'safe' || advice.risk_level === 'low'
      ? ShieldCheck
      : advice.risk_level === 'medium'
        ? ShieldAlert
        : ShieldX;

  const accent =
    advice?.risk_level === 'safe' || advice?.risk_level === 'low' ? '#4b9b72' : advice?.risk_level === 'medium' ? '#d1903a' : advice?.risk_level === 'high' || advice?.risk_level === 'protected' ? '#c95c5c' : '#7b8797';

  return (
    <div className="card" style={{ borderColor: accent }}>
      <div className="card-head">
        <ShieldIcon size={18} className={!advice ? 'spin' : ''} style={{ color: accent }} />
        <div className="card-title">
          <div className="card-name" title={node.path}>{node.name}</div>
          <div className="card-path">{node.path}</div>
        </div>
        <button className="ghost icon" onClick={onSkip} title="Skip"><X size={16} /></button>
      </div>

      <div className="card-meta">
        <strong>{formatBytes(node.size)}</strong>
        <span>· {node.file_count.toLocaleString()} 个文件</span>
        {advice?.suggested_scaffold && <span>· 建议脚本：<code>{advice.suggested_scaffold}</code></span>}
      </div>

      {!advice ? (
        <div className="card-body muted">AI 思考中…</div>
      ) : (
        <>
          <div className="card-what"><strong>这是什么：</strong> {advice.summary}</div>
          {advice.recommended_actions.length > 0 && <div className="card-reason">{advice.recommended_actions.join('；')}</div>}
          {advice.requires_manual_review && (
            <button className="ghost full" onClick={onInspect}>让 AI 看更深（抽样子路径再判一次）</button>
          )}
        </>
      )}

      <div className="card-actions">
        <button className="primary" disabled>需在 V2 清理范围中选择具体项</button>
        <button className="ghost" onClick={onSkip}>保留</button>
      </div>
    </div>
  );
}
