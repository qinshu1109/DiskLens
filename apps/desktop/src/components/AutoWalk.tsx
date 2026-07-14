import { useEffect } from 'react';
import { ChevronRight, Pause } from 'lucide-react';
import { api } from '../api';
import { useStore } from '../store';
import { AdvisorCard } from './AdvisorCard';
import { ScaffoldPanel } from './ScaffoldPanel';
import { formatBytes } from '../format';
import type { AdvisorResponse } from '../types';

function unavailableAdvice(error: unknown): AdvisorResponse {
  return {
    summary: String(error), category: 'unknown', risk_level: 'unknown', confidence: 'low', can_delete_whole_directory: false,
    safe_items: [], keep_items: [], possible_effects: [], recommended_actions: [], estimated_reclaimable_bytes: null,
    requires_manual_review: true, evidence_notes: [], warnings: ['AI 分析不可用'], suggested_scaffold: null,
    response_language: 'zh-CN', structured_output: false, response_mode: 'text_fallback',
  };
}

export function AutoWalk() {
  const walk = useStore((s) => s.walkQueue);
  const i = useStore((s) => s.walkIndex);
  const advance = useStore((s) => s.advanceWalk);
  const patch = useStore((s) => s.patchWalkItem);
  const reclaimed = useStore((s) => s.reclaimedBytes);
  const addReclaimed = useStore((s) => s.addReclaimed);
  const scaffolds = useStore((s) => s.scaffolds);

  const item = walk[i];
  const scaffold = item?.scaffoldId ? scaffolds.find((s) => s.id === item.scaffoldId) ?? null : null;

  useEffect(() => {
    if (!item || scaffold || item.advice || item.status === 'advising' || item.status === 'done') return;
    let cancelled = false;
    patch(i, { status: 'advising' });
    (async () => {
      try {
        const result = await api.analyzeDirectory(crypto.randomUUID(), item.node.path, '能删吗？', [], [item.node.path]);
        const advice = result.response;
        if (!cancelled) patch(i, { advice, status: 'ready' });
      } catch (e) {
        if (!cancelled) patch(i, { status: 'ready', advice: unavailableAdvice(e) });
      }
    })();
    return () => { cancelled = true; };
  }, [i, item, patch, scaffold]);

  if (!item) {
    return (
      <div className="walk empty">
        <div className="empty-title">巡查待启动</div>
        <div className="empty-sub">先扫描，然后点 <strong>开始巡查</strong>。</div>
      </div>
    );
  }

  const progress = `${i + 1} / ${walk.length}`;

  return (
    <div className="walk">
      <div className="walk-bar">
        <div>正在审阅 <strong>{progress}</strong></div>
        <div>已释放 <strong>{formatBytes(reclaimed)}</strong></div>
        <button className="ghost" onClick={() => advance()} title="Skip">
          <Pause size={14} /> 跳过
        </button>
      </div>

      {scaffold ? (
        <ScaffoldPanel
          node={item.node}
          scaffold={scaffold}
          onComplete={(b) => { addReclaimed(b); patch(i, { status: 'done' }); advance(); }}
          onSkip={() => { patch(i, { status: 'skipped' }); advance(); }}
        />
      ) : (
        <AdvisorCard
          node={item.node}
          advice={item.advice ?? null}
          onComplete={(b) => { addReclaimed(b); patch(i, { status: 'done' }); advance(); }}
          onSkip={() => { patch(i, { status: 'skipped' }); advance(); }}
          onInspect={async () => {
            const result = await api.analyzeDirectory(
              crypto.randomUUID(),
              item.node.path,
              '重新分析',
              [],
              [item.node.path],
            );
            patch(i, { advice: result.response });
          }}
        />
      )}

      <div className="walk-foot">
        <button className="ghost" onClick={() => advance()}>
          下一个 <ChevronRight size={14} />
        </button>
      </div>
    </div>
  );
}
