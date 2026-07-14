import {
  AlertTriangle,
  Bot,
  CheckCircle2,
  File,
  FolderOpen,
  Plus,
  RotateCcw,
  Send,
  ShieldCheck,
  Sparkles,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import { formatBytes, formatCount } from '../format';
import type { AdvisorResponse, ChatSession, EntrySummary } from '../types';
import emptyAi from '../assets/empty-ai.png';

type Props = {
  selected: EntrySummary | null;
  checked: boolean;
  tab: 'details' | 'ai';
  session: ChatSession | null;
  aiConfigured: boolean;
  contextPaths: string[];
  onTab: (tab: 'details' | 'ai') => void;
  onAdd: (row: EntrySummary) => void;
  onEnter: (path: string) => void;
  onReveal: (path: string) => void;
  onDraft: (draft: string) => void;
  onAnalyze: (question: string) => void;
  onCancel: () => void;
  onRetry: () => void;
  onClearSession: () => void;
  onOpenSettings: () => void;
  onReviewAdvice: (response: AdvisorResponse) => void;
  onPickContext: (kind: 'directory' | 'file') => void;
  onRemoveContext: (path: string) => void;
};

const riskNames = {
  safe: '安全范围', low: '低风险', medium: '中风险', high: '高风险', protected: '系统保护', unknown: '待确认',
} as const;

function Risk({ row }: { row: EntrySummary }) {
  return (
    <span className={`risk-chip ${row.risk_assessment.level}`} title={`${row.risk_assessment.reason}（${row.risk_assessment.source}）`}>
      {row.protected && <ShieldCheck size={12} />}{riskNames[row.risk_assessment.level]}
    </span>
  );
}

function Summary({ selected }: { selected: EntrySummary }) {
  return (
    <div className="inspector-summary">
      <span className="summary-icon">{selected.kind === 'file' ? <File size={20} /> : <FolderOpen size={20} />}</span>
      <div><h2 title={selected.name}>{selected.name}</h2><p title={selected.path}>{selected.path}</p></div>
      <strong>{formatBytes(selected.size)}</strong>
    </div>
  );
}

function contextLabel(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

export function Inspector({
  selected,
  checked,
  tab,
  session,
  aiConfigured,
  contextPaths,
  onTab,
  onAdd,
  onEnter,
  onReveal,
  onDraft,
  onAnalyze,
  onCancel,
  onRetry,
  onClearSession,
  onOpenSettings,
  onReviewAdvice,
  onPickContext,
  onRemoveContext,
}: Props) {
  const draft = session?.draft ?? '';

  return (
    <aside className="inspector" aria-label="项目检查器">
      <div className="inspector-tabs" role="tablist">
        <button className={tab === 'details' ? 'active' : ''} onClick={() => onTab('details')} role="tab" aria-selected={tab === 'details'}>项目详情</button>
        <button className={tab === 'ai' ? 'active' : ''} onClick={() => onTab('ai')} role="tab" aria-selected={tab === 'ai'}><Sparkles size={14} /> AI 分析</button>
      </div>

      {!selected ? (
        <div className="inspector-empty"><FolderOpen size={30} strokeWidth={1.4} /><strong>选择一个目录或文件</strong><span>右侧会显示真实元数据、风险来源和 AI 历史。</span></div>
      ) : tab === 'details' ? (
        <div className="inspector-scroll">
          <Summary selected={selected} />
          {selected.protected && <div className="safety-notice"><ShieldCheck size={17} /><div><strong>受保护，无法加入清理</strong><span>{selected.protection_reason ?? selected.risk_assessment.reason}</span></div></div>}
          {selected.error && <div className="ai-error"><AlertTriangle size={17} /><div><strong>读取不完整</strong><span>{selected.error}</span></div></div>}
          <dl className="detail-list">
            <div><dt>类型</dt><dd>{selected.kind === 'directory' ? '目录' : selected.kind === 'file' ? `文件${selected.extension ? ` (.${selected.extension})` : ''}` : '未知'}</dd></div>
            <div><dt>大小</dt><dd>{formatBytes(selected.size)}</dd></div>
            <div><dt>{selected.kind === 'directory' ? '文件 / 子目录' : '项目数'}</dt><dd>{selected.kind === 'directory' ? `${formatCount(selected.file_count)} / ${formatCount(selected.child_count)}` : '1'}</dd></div>
            <div><dt>最近修改</dt><dd>{selected.modified_time ? new Date(selected.modified_time * 1000).toLocaleString('zh-CN') : '未知'}</dd></div>
            <div><dt>所属应用或用途</dt><dd>{selected.related_application ?? '未识别'}</dd></div>
            <div><dt>风险状态</dt><dd><Risk row={selected} /></dd></div>
            <div><dt>判定来源</dt><dd title={selected.risk_assessment.reason}>{selected.risk_assessment.source}</dd></div>
          </dl>
          {selected.kind === 'directory' && <section className="type-section"><h3>主要文件类型</h3>{selected.top_extensions.length > 0 ? selected.top_extensions.slice(0, 4).map((item) => (
            <div className="type-row" key={item.ext}><span>.{item.ext || '无扩展名'}</span><div className="type-track"><i style={{ width: `${Math.max(4, selected.size ? item.bytes / selected.size * 100 : 0)}%` }} /></div><strong>{formatBytes(item.bytes)}</strong></div>
          )) : <p className="muted-copy">当前索引没有扩展名统计。</p>}</section>}
          <div className="inspector-actions">
            <button className="secondary-button" onClick={() => onReveal(selected.path)}><FolderOpen size={15} />打开位置</button>
            {selected.kind === 'directory' && <button className="secondary-button" onClick={() => onEnter(selected.path)}><FolderOpen size={15} />进入目录</button>}
            <button className="primary-button" disabled={selected.protected || Boolean(selected.error) || checked} onClick={() => onAdd(selected)}>{checked ? <CheckCircle2 size={15} /> : <Plus size={15} />}{checked ? '已选择' : '选择检查'}</button>
          </div>
        </div>
      ) : selected.kind !== 'directory' ? (
        <div className="inspector-empty"><File size={30} /><strong>先选择一个主目录</strong><span>进入文件所在目录后，可把一个或多个文件加入 AI 上下文。</span></div>
      ) : (
        <div className="ai-panel">
          <Summary selected={selected} />
          <section className="ai-context" aria-label="AI 分析上下文">
            <header>
              <span><strong>上下文</strong> · {contextPaths.length || 1}</span>
              <div>
                <button type="button" disabled={session?.loading} onClick={() => onPickContext('directory')}><Plus size={12} />文件夹</button>
                <button type="button" disabled={session?.loading} onClick={() => onPickContext('file')}><Plus size={12} />文件</button>
              </div>
            </header>
            <div className="ai-context-items">
              {(contextPaths.length ? contextPaths : [selected.path]).map((path, index) => (
                <span className="ai-context-chip" title={path} key={path.toLocaleLowerCase()}>
                  <i>{index === 0 ? '主' : '附'}</i>{contextLabel(path)}
                  {index > 0 && <button type="button" onClick={() => onRemoveContext(path)} aria-label={`移除上下文 ${path}`}><X size={11} /></button>}
                </span>
              ))}
            </div>
            <p>仅发送路径与元数据；附加项不会进入清理范围。</p>
          </section>
          <div className="ai-thread" aria-live="polite">
            {!aiConfigured && <div className="ai-state"><Bot size={24} /><strong>先配置 AI 接口</strong><span>不配置也能扫描、浏览和查看本地风险。</span><button className="secondary-button" onClick={onOpenSettings}>打开设置</button></div>}
            {aiConfigured && (!session || session.messages.length === 0) && !session?.loading && <div className="ai-state ai-empty-state"><img className="empty-illustration ai-empty-illustration" src={emptyAi} alt="" /><strong>从真实目录开始分析</strong><span>选择一个或多个文件夹、文件后直接提问。</span></div>}
            {session?.messages.map((message) => {
              const stale = Boolean(message.evidence_hash && session.last_evidence_hash && message.evidence_hash !== session.last_evidence_hash);
              if (message.role === 'system-status') return <div className="chat-status" key={message.id}>{message.content}</div>;
              if (message.role === 'user') return <div className="chat-bubble user" key={message.id}><span>{message.content}</span></div>;
              return <div className="assistant-turn" key={message.id}>{stale && <div className="stale-advice"><AlertTriangle size={14} />目录证据已变化，此建议已过期</div>}{message.advisor_response ? <Advice response={message.advisor_response} stale={stale} onReview={onReviewAdvice} /> : <div className="chat-bubble assistant"><Bot size={15} /><span>{message.content}</span></div>}</div>;
            })}
            {session?.loading && <div className="ai-state compact"><span className="spinner" /><span>正在重新构建目录证据并分析…</span><button className="text-button" onClick={onCancel}><Square size={13} />取消</button></div>}
            {session?.error && <div className="ai-error"><AlertTriangle size={17} /><div><strong>分析失败</strong><span>{session.error}</span><button className="text-button" onClick={onRetry}><RotateCcw size={13} />重试</button></div></div>}
          </div>
          <div className="quick-prompts" aria-label="常用问题">{['能删吗？', '有何影响？', '谁最占空间？', '保守方案'].map((prompt) => <button key={prompt} disabled={!aiConfigured || session?.loading} onClick={() => onAnalyze(prompt)}>{prompt}</button>)}</div>
          <form className="ai-compose" onSubmit={(event) => { event.preventDefault(); if (draft.trim()) onAnalyze(draft.trim()); }}>
            <input value={draft} onChange={(event) => onDraft(event.target.value)} aria-label="继续追问" placeholder="继续追问…" disabled={!aiConfigured} />
            <button type="button" className="icon-button subtle" aria-label="清除当前目录对话" title="清除当前目录对话" onClick={onClearSession} disabled={!session?.messages.length}><Trash2 size={15} /></button>
            <button type="submit" className="icon-button primary-icon" aria-label="发送问题" disabled={!aiConfigured || session?.loading || !draft.trim()}><Send size={16} /></button>
          </form>
        </div>
      )}
    </aside>
  );
}

function Advice({ response, stale, onReview }: { response: AdvisorResponse; stale: boolean; onReview: (response: AdvisorResponse) => void }) {
  const textFallback = !response.structured_output;
  return (
    <article className="advice-card">
      <div className="advice-title"><Bot size={17} /><strong>分析结论</strong><span className={`risk-chip ${response.risk_level}`}>{riskNames[response.risk_level]}</span></div>
      {textFallback && <div className="stale-advice"><AlertTriangle size={14} />服务未返回结构化结果，本次仅作为文字参考</div>}
      <section><h3>总体结论</h3><p>{response.summary}</p></section>
      <ListSection title="可处理候选" items={response.safe_items} />
      <ListSection title="建议保留" items={response.keep_items} />
      <ListSection title="可能影响" items={response.possible_effects} />
      <ListSection title="建议操作" items={response.recommended_actions} />
      {response.estimated_reclaimable_bytes != null && <div className="advice-release"><span>已验证候选容量</span><strong>{formatBytes(response.estimated_reclaimable_bytes)}</strong></div>}
      {response.evidence_notes.length > 0 && <ListSection title="证据" items={response.evidence_notes} />}
      {response.warnings.length > 0 && <ListSection title="警告" items={response.warnings} />}
      <p className="disclaimer">AI 建议不是清理依据；最终范围由后端保护策略和用户具体选择复核。</p>
      <div className="advice-actions"><button className="secondary-button" disabled={textFallback || stale || response.safe_items.length === 0} onClick={() => onReview(response)}>查看候选范围</button></div>
    </article>
  );
}

function ListSection({ title, items }: { title: string; items: string[] }) {
  if (items.length === 0) return null;
  return <section><h3>{title}</h3><ul>{items.map((item) => <li key={item}>{item}</li>)}</ul></section>;
}
