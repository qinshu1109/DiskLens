import { useState } from 'react';
import {
  AlertTriangle,
  Bot,
  CheckCircle2,
  FolderOpen,
  MessageSquareText,
  Plus,
  Send,
  ShieldCheck,
  Sparkles,
} from 'lucide-react';
import { formatBytes, formatCount } from '../format';
import type { AdvisorResponse, DirectorySummary } from '../types';

export type AdviceState =
  | { kind: 'unconfigured' }
  | { kind: 'idle' }
  | { kind: 'loading' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; response: AdvisorResponse };

type Props = {
  selected: DirectorySummary | null;
  checked: boolean;
  initialTab?: 'details' | 'ai';
  advice: AdviceState;
  onAdd: (row: DirectorySummary) => void;
  onReveal: (path: string) => void;
  onAnalyze: (question: string) => void;
  onOpenSettings: () => void;
  onReviewAdvice: () => void;
  onAddAdvice: () => void;
};

function Risk({ row }: { row: DirectorySummary }) {
  if (row.protected) {
    return <span className="risk-chip protected"><ShieldCheck size={12} />系统保护</span>;
  }
  return <span className={`risk-chip ${row.scaffold_id ? 'known' : 'unknown'}`}>{row.scaffold_id ? '可检查' : '待确认'}</span>;
}

function Summary({ selected }: { selected: DirectorySummary }) {
  return (
    <div className="inspector-summary">
      <span className="summary-icon"><FolderOpen size={20} /></span>
      <div>
        <h2 title={selected.name}>{selected.name}</h2>
        <p title={selected.path}>{selected.path}</p>
      </div>
      <strong>{formatBytes(selected.size)}</strong>
    </div>
  );
}

export function Inspector({
  selected,
  checked,
  initialTab = 'details',
  advice,
  onAdd,
  onReveal,
  onAnalyze,
  onOpenSettings,
  onReviewAdvice,
  onAddAdvice,
}: Props) {
  const [tab, setTab] = useState<'details' | 'ai'>(initialTab);
  const [question, setQuestion] = useState('这个文件夹能删吗？');

  return (
    <aside className="inspector" aria-label="目录检查器">
      <div className="inspector-tabs" role="tablist">
        <button className={tab === 'details' ? 'active' : ''} onClick={() => setTab('details')} role="tab" aria-selected={tab === 'details'}>
          目录详情
        </button>
        <button className={tab === 'ai' ? 'active' : ''} onClick={() => setTab('ai')} role="tab" aria-selected={tab === 'ai'}>
          <Sparkles size={14} /> AI 分析
        </button>
      </div>

      {!selected ? (
        <div className="inspector-empty">
          <FolderOpen size={30} strokeWidth={1.4} />
          <strong>选择一个目录</strong>
          <span>右侧会显示用途、风险和可处理建议。</span>
        </div>
      ) : tab === 'details' ? (
        <div className="inspector-scroll">
          <Summary selected={selected} />
          {selected.protected && (
            <div className="safety-notice">
              <ShieldCheck size={17} />
              <div><strong>受保护，无法加入清理</strong><span>{selected.protection_reason ?? '安全策略禁止处理此目录。'}</span></div>
            </div>
          )}
          <dl className="detail-list">
            <div><dt>大小</dt><dd>{formatBytes(selected.size)}</dd></div>
            <div><dt>项目数量</dt><dd>{formatCount(selected.file_count)}</dd></div>
            <div><dt>最近修改</dt><dd>{selected.modified_time ? new Date(selected.modified_time * 1000).toLocaleDateString('zh-CN') : '未知'}</dd></div>
            <div><dt>所属应用或用途</dt><dd>{selected.related_application ?? '尚未识别'}</dd></div>
            <div><dt>风险状态</dt><dd><Risk row={selected} /></dd></div>
          </dl>
          <section className="type-section">
            <h3>主要文件类型</h3>
            {selected.top_extensions.length > 0 ? selected.top_extensions.slice(0, 4).map((item) => (
              <div className="type-row" key={item.ext}>
                <span>.{item.ext || '无扩展名'}</span>
                <div className="type-track"><i style={{ width: `${Math.max(4, selected.size ? item.bytes / selected.size * 100 : 0)}%` }} /></div>
                <strong>{formatBytes(item.bytes)}</strong>
              </div>
            )) : <p className="muted-copy">没有可用的扩展名统计。</p>}
          </section>
          <div className="inspector-actions">
            <button className="secondary-button" onClick={() => onReveal(selected.path)}><FolderOpen size={15} />打开位置</button>
            <button className="primary-button" disabled={selected.protected || checked} onClick={() => onAdd(selected)}>
              {checked ? <CheckCircle2 size={15} /> : <Plus size={15} />}{checked ? '已加入待处理' : '加入待处理'}
            </button>
          </div>
        </div>
      ) : (
        <div className="ai-panel">
          <Summary selected={selected} />
          <div className="ai-thread" aria-live="polite">
            <div className="chat-bubble user"><MessageSquareText size={15} /><span>{question}</span></div>
            {advice.kind === 'unconfigured' && (
              <div className="ai-state">
                <Bot size={24} />
                <strong>先配置 AI 接口</strong>
                <span>不配置也能扫描和安全清理；AI 仅用于解释目录元数据。</span>
                <button className="secondary-button" onClick={onOpenSettings}>打开设置</button>
              </div>
            )}
            {advice.kind === 'idle' && (
              <div className="ai-state compact"><Bot size={22} /><span>准备好后，发送问题以分析这个目录。</span></div>
            )}
            {advice.kind === 'loading' && (
              <div className="ai-state compact"><span className="spinner" /><span>正在分析目录元数据，不会读取文件内容…</span></div>
            )}
            {advice.kind === 'error' && (
              <div className="ai-error"><AlertTriangle size={17} /><div><strong>分析失败</strong><span>{advice.message}</span></div></div>
            )}
            {advice.kind === 'ready' && <Advice response={advice.response} selected={selected} onReview={onReviewAdvice} onAdd={onAddAdvice} />}
          </div>
          <div className="quick-prompts" aria-label="常用问题">
            {['这个文件夹能删吗？', '删了会影响什么？', '哪些内容最占空间？', '给我一个保守方案。'].map((prompt) => (
              <button key={prompt} onClick={() => { setQuestion(prompt); onAnalyze(prompt); }}>{prompt}</button>
            ))}
          </div>
          <form className="ai-compose" onSubmit={(event) => { event.preventDefault(); onAnalyze(question); }}>
            <input value={question} onChange={(event) => setQuestion(event.target.value)} aria-label="继续追问" placeholder="继续追问…" />
            <button type="submit" className="icon-button primary-icon" aria-label="发送问题" disabled={advice.kind === 'loading'}><Send size={16} /></button>
          </form>
        </div>
      )}
    </aside>
  );
}

function Advice({ response, selected, onReview, onAdd }: { response: AdvisorResponse; selected: DirectorySummary; onReview: () => void; onAdd: () => void }) {
  const affected = response.safe_to_delete ? '仅影响可重新生成的缓存；执行前仍需检查范围。' : '整体删除可能影响应用数据或历史记录。';
  const reclaimable = response.safe_to_delete ? selected.size * 0.7 : selected.size * 0.28;
  return (
    <article className="advice-card">
      <div className="advice-title"><Bot size={17} /><strong>分析结论</strong><span className={`risk-chip ${response.risk}`}>{response.risk === 'low' ? '低风险' : response.risk === 'medium' ? '中风险' : '高风险'}</span></div>
      <section><h3>总体结论</h3><p>{response.what}</p></section>
      <section><h3>可处理内容</h3><p>{response.reasoning}</p></section>
      <section><h3>建议保留</h3><p>{response.safe_to_delete ? '应用配置、账号数据和无法重新下载的原始文件。' : '目录本身以及用途不明确的文件。'}</p></section>
      <section><h3>可能影响</h3><p>{affected}</p></section>
      <div className="advice-release"><span>预计可释放</span><strong>{formatBytes(reclaimable)}</strong></div>
      <p className="disclaimer">AI 仅根据目录元数据提供建议，结果可能不完整。最终范围由本地安全规则复核。</p>
      <div className="advice-actions"><button className="secondary-button" onClick={onReview}>查看清理范围</button><button className="primary-button" disabled={!response.safe_to_delete} onClick={onAdd}>按建议加入待处理</button></div>
    </article>
  );
}
