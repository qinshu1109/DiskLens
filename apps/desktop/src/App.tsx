import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  HardDrive,
  History as HistoryIcon,
  LoaderCircle,
  Maximize2,
  Minus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings as SettingsIcon,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import { CleanupBar } from './components/CleanupBar';
import { CleanupHistoryPage } from './components/CleanupHistoryPage';
import { DirectoryTable } from './components/DirectoryTable';
import { Inspector } from './components/Inspector';
import { Settings } from './components/Settings';
import { PRODUCT_NAME, PRODUCT_NAME_ZH } from './config';
import brandMark from './assets/disklens-mark.svg';
import volumeDrive from './assets/volume-drive.svg';
import { DEMO_ADVICE, DEMO_DIRECTORIES, DEMO_SCAN_RESULT, DEMO_VOLUME } from './demoData';
import { isTauri } from './env';
import { formatBytes, formatCount } from './format';
import type { AdvisorResponse, ChatSession, CleanupCandidateInput, CleanupExecutionResult, CleanupPreview as CleanupPreviewData, DirectoryEvidence, EntrySort, EntrySummary, ScanResult } from './types';
import { applyAdvisorRisk, canSelectForCleanup, diskSummaryCopy, filterDirectories, isDemoEnabled, selectionStats } from './v2Model';
import { candidatesFromAdvice } from './cleanupCandidates';
import {
  acceptChatRequestResult,
  advisorHistory,
  chatSession,
  chatSessionKey,
  createChatState,
  failChatRequest,
  setChatContext,
  setChatDraft,
  startChatRequest,
  type ChatState,
} from './chatSessions';

type ScanStatus = 'idle' | 'scanning' | 'complete' | 'error';
type Volume = { total: number; used: number; free: number; reclaimable: number };

interface ScanProgressEvent {
  files_seen: number;
  bytes_seen: number;
  current_path: string;
  total_items?: number | null;
  phase?: string;
}

interface ScanStatsEvent {
  mode: string;
  cmd_total_ms: number;
  fallback_reason?: string | null;
}

const demo = isDemoEnabled(window.location.search, import.meta.env.DEV);

export default function App() {
  const [result, setResult] = useState<ScanResult | null>(demo ? DEMO_SCAN_RESULT : null);
  const [rows, setRows] = useState<EntrySummary[]>(demo ? DEMO_DIRECTORIES : []);
  const [knownRows, setKnownRows] = useState<EntrySummary[]>(demo ? DEMO_DIRECTORIES : []);
  const [pickedPath, setPickedPath] = useState(demo ? 'C:\\' : '');
  const [currentPath, setCurrentPath] = useState(demo ? 'C:\\' : '');
  const [pageTotal, setPageTotal] = useState(demo ? DEMO_DIRECTORIES.length : 0);
  const [pageOffset, setPageOffset] = useState(0);
  const [pageLimit, setPageLimit] = useState(200);
  const [pageError, setPageError] = useState<string | null>(null);
  const [entrySort, setEntrySort] = useState<EntrySort>({ field: 'size', direction: 'desc' });
  const [selectedPath, setSelectedPath] = useState<string | null>(demo ? DEMO_DIRECTORIES[2].path : null);
  const [cleanupCandidates, setCleanupCandidates] = useState<Map<string, CleanupCandidateInput>>(() => new Map());
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState<ScanStatus>(demo ? 'complete' : 'idle');
  const [error, setError] = useState<string | null>(null);
  const [elapsedMs, setElapsedMs] = useState<number | null>(demo ? 842 : null);
  const [compatibility, setCompatibility] = useState<string | null>(demo ? null : null);
  const [progress, setProgress] = useState<ScanProgressEvent | null>(null);
  const [cancelPending, setCancelPending] = useState(false);
  const [volume, setVolume] = useState<Volume | null>(demo ? DEMO_VOLUME : null);
  const [showSettings, setShowSettings] = useState(() => demo && new URLSearchParams(window.location.search).get('settings') === '1');
  const [aiConfigured, setAiConfigured] = useState(demo);
  const [chatState, setChatState] = useState<ChatState>(() => demo ? createChatState([demoChatSession()]) : createChatState([]));
  const chatStateRef = useRef(chatState);
  const [inspectorTab, setInspectorTab] = useState<'details' | 'ai'>(demo ? 'ai' : 'details');
  const [view, setView] = useState<'scan' | 'history'>('scan');
  const [previewOpen, setPreviewOpen] = useState(false);
  const [cleanupPreview, setCleanupPreview] = useState<CleanupPreviewData | null>(null);
  const [cleanupAction, setCleanupAction] = useState<'recycle' | 'quarantine'>('recycle');
  const [cleanupBusy, setCleanupBusy] = useState(false);
  const [cleanupResult, setCleanupResult] = useState<CleanupExecutionResult | null>(null);
  const [pageRevision, setPageRevision] = useState(0);
  const [historyRevision, setHistoryRevision] = useState(0);
  const [adviceReview, setAdviceReview] = useState<{ rootPath: string; response: AdvisorResponse; selected: Set<string> } | null>(null);
  const [notice, setNotice] = useState<{ tone: 'success' | 'warning'; text: string } | null>(null);
  const lastStats = useRef<ScanStatsEvent | null>(null);
  const cancelRequested = useRef(false);

  const selected = useMemo(() => knownRows.find((row) => row.path === selectedPath) ?? result?.root ?? null, [knownRows, result, selectedPath]);
  const activeSession = useMemo(() => selected?.kind === 'directory' ? chatState[chatSessionKey(selected.path)] ?? null : null, [chatState, selected]);
  const checkedPaths = useMemo(() => new Set(cleanupCandidates.keys()), [cleanupCandidates]);
  const checked = useMemo(() => selectionStats(knownRows, checkedPaths), [checkedPaths, knownRows]);

  useEffect(() => {
    if (demo) return;
    api.getAdvisorSettings()
      .then((settings) => {
        setAiConfigured(settings.configured);
      })
      .catch(() => setAiConfigured(false));
    api.loadChatSessions()
      .then((sessions) => {
        const loaded = createChatState(sessions);
        chatStateRef.current = loaded;
        setChatState(loaded);
      })
      .catch((loadError) => setNotice({ tone: 'warning', text: `读取 AI 对话历史失败：${String(loadError)}` }));
  }, []);

  useEffect(() => {
    chatStateRef.current = chatState;
  }, [chatState]);

  useEffect(() => {
    if (demo || !activeSession) return;
    const timer = window.setTimeout(() => {
      api.saveChatSession(activeSession).catch((saveError) => {
        setNotice({ tone: 'warning', text: `保存 AI 对话历史失败：${String(saveError)}` });
      });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [activeSession]);

  useEffect(() => {
    if (!isTauri) return;
    const progressListener = listen<ScanProgressEvent>('scan-progress', (event) => setProgress(event.payload));
    const statsListener = listen<ScanStatsEvent>('scan-stats', (event) => { lastStats.current = event.payload; });
    return () => { progressListener.then((unlisten) => unlisten()); statsListener.then((unlisten) => unlisten()); };
  }, []);

  useEffect(() => {
    if (!result || !currentPath) return;
    const timer = window.setTimeout(async () => {
      if (demo) {
        setRows(filterDirectories(DEMO_DIRECTORIES, query));
        setPageTotal(filterDirectories(DEMO_DIRECTORIES, query).length);
        return;
      }
      try {
        const page = await api.listEntries(currentPath, query, true, pageOffset, 200, entrySort);
        setRows(page.items);
        setPageTotal(page.total);
        setPageLimit(page.limit);
        setPageError(page.page_error ?? null);
        setKnownRows((current) => {
          const merged = new Map(current.map((row) => [row.path, row]));
          for (const row of page.items) merged.set(row.path, row);
          return [...merged.values()];
        });
      } catch (loadError) {
        setError(`读取目录索引失败：${String(loadError)}`);
      }
    }, 180);
    return () => window.clearTimeout(timer);
  }, [currentPath, entrySort, pageOffset, pageRevision, query, result]);

  const pickDirectory = async () => {
    if (!isTauri) {
      const value = window.prompt('开发预览：输入一个目录路径', pickedPath || 'C:\\');
      if (value) setPickedPath(value);
      return;
    }
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === 'string') setPickedPath(picked);
  };

  const updateVolume = async (path: string, scanResult: ScanResult) => {
    const info = await api.volumeInfo(path).catch(() => null);
    if (info) {
      setVolume({ total: info.total_bytes, used: info.used_bytes, free: info.free_bytes, reclaimable: 0 });
    } else {
      setVolume({ total: scanResult.root.size, used: scanResult.root.size, free: 0, reclaimable: 0 });
    }
  };

  const scan = async () => {
    if (!pickedPath) { await pickDirectory(); return; }
    if (demo) {
      setStatus('scanning'); setProgress({ files_seen: 284_100, bytes_seen: 127 * 1024 ** 3, current_path: 'C:\\Users\\alex\\AppData', total_items: 500_000, phase: 'MFT 读取' });
      window.setTimeout(() => { setStatus('complete'); setProgress(null); setElapsedMs(842); setNotice(null); }, 480);
      return;
    }
    cancelRequested.current = false; setCancelPending(false);
    setStatus('scanning'); setError(null); setNotice(null); setProgress(null); setElapsedMs(null); setCompatibility(null); lastStats.current = null;
    const started = performance.now();
    try {
      const next = await api.scan(pickedPath);
      const measured = performance.now() - started;
      setResult(next); setRows(next.page.items); setKnownRows(next.page.items); setCurrentPath(next.root.path); setPageTotal(next.page.total); setPageOffset(0); setPageLimit(next.page.limit); setPageError(next.page.page_error ?? null); setSelectedPath(next.page.items[0]?.path ?? next.root.path); setCleanupCandidates(new Map()); setCleanupPreview(null); setQuery('');
      const backendStats = lastStats.current as unknown as ScanStatsEvent | null;
      setElapsedMs(backendStats?.cmd_total_ms ?? measured);
      if (backendStats?.mode === 'walkdir') setCompatibility(backendStats.fallback_reason ?? 'MFT 快速扫描不可用');
      await updateVolume(pickedPath, next);
      setStatus('complete');
    } catch (scanError) {
      const message = String(scanError);
      if (cancelRequested.current && /cancelled|canceled|已取消/i.test(message)) {
        setError(null); setStatus('idle'); setNotice({ tone: 'warning', text: '扫描已取消。' });
      } else {
        setError(message); setStatus('error');
      }
    } finally {
      cancelRequested.current = false; setCancelPending(false); setProgress(null);
    }
  };

  const cancelScan = async () => {
    if (cancelPending) return;
    cancelRequested.current = true;
    setCancelPending(true);
    const cancelled = await api.cancelScan().catch(() => false);
    if (cancelled) {
      setNotice({ tone: 'warning', text: '正在取消扫描，请稍候…' });
    } else {
      cancelRequested.current = false;
      setCancelPending(false);
      setNotice({ tone: 'warning', text: '当前没有可取消的扫描。' });
    }
  };

  const candidateFor = (row: EntrySummary): CleanupCandidateInput => ({
    path: row.path,
    basis: row.risk_assessment.source === 'local_heuristic' && row.risk_assessment.level === 'safe' && row.cleanup_scope === 'whole'
      ? 'local_safe_rule'
      : 'user_selected',
    selection_root: currentPath,
  });
  const toggleRow = (row: EntrySummary) => {
    const scanRoot = result?.root.path ?? currentPath;
    if (!canSelectForCleanup(row, currentPath, scanRoot)) {
      setNotice({ tone: 'warning', text: '扫描根层的未知目录不能代表整目录删除；请进入目录后选择具体文件或直接子目录。' });
      return;
    }
    setCleanupPreview(null);
    setCleanupCandidates((current) => {
      const next = new Map(current);
      if (next.has(row.path)) next.delete(row.path);
      else next.set(row.path, candidateFor(row));
      return next;
    });
  };
  const toggleAll = () => {
    const scanRoot = result?.root.path ?? currentPath;
    const selectable = rows.filter((row) => canSelectForCleanup(row, currentPath, scanRoot));
    const shouldClear = selectable.length > 0 && selectable.every((row) => checkedPaths.has(row.path));
    setCleanupPreview(null);
    setCleanupCandidates((current) => {
      const next = new Map(current);
      for (const row of selectable) shouldClear ? next.delete(row.path) : next.set(row.path, candidateFor(row));
      return next;
    });
  };

  const commitChatState = useCallback((next: ChatState) => {
    chatStateRef.current = next;
    setChatState(next);
  }, []);

  const pickAdvisorContext = useCallback(async (kind: 'directory' | 'file') => {
    if (!selected || selected.kind !== 'directory') return;
    if (!isTauri) {
      setNotice({ tone: 'warning', text: '请在 Tauri 应用中选择 AI 上下文。' });
      return;
    }
    try {
      const picked = await open({ directory: kind === 'directory', multiple: true });
      const paths = typeof picked === 'string' ? [picked] : picked ?? [];
      if (paths.length === 0) return;
      const current = chatSession(chatStateRef.current, selected.path);
      const next = setChatContext(
        chatStateRef.current,
        selected.path,
        [...current.context_paths, ...paths],
        Date.now(),
      );
      commitChatState(next);
      await api.saveChatSession(next[chatSessionKey(selected.path)]);
      if (next[chatSessionKey(selected.path)].context_paths.length < current.context_paths.length + paths.length) {
        setNotice({ tone: 'warning', text: 'AI 上下文最多保留 20 个附加路径，重复或超出的项目已忽略。' });
      }
    } catch (pickError) {
      setNotice({ tone: 'warning', text: `选择 AI 上下文失败：${String(pickError)}` });
    }
  }, [commitChatState, selected]);

  const removeAdvisorContext = useCallback((path: string) => {
    if (!selected || selected.kind !== 'directory' || path.toLocaleLowerCase() === selected.path.toLocaleLowerCase()) return;
    const current = chatSession(chatStateRef.current, selected.path);
    const next = setChatContext(
      chatStateRef.current,
      selected.path,
      current.context_paths.filter((item) => item.toLocaleLowerCase() !== path.toLocaleLowerCase()),
      Date.now(),
    );
    commitChatState(next);
    if (!demo) void api.saveChatSession(next[chatSessionKey(selected.path)]);
  }, [commitChatState, selected]);

  const sendQuestionForPath = useCallback(async (path: string, question: string, suppliedEvidence?: DirectoryEvidence) => {
    if (!aiConfigured) {
      setShowSettings(true);
      return;
    }
    const trimmed = question.trim();
    if (!trimmed) return;
    let requestId = '';
    try {
      const evidence = suppliedEvidence ?? await api.buildDirectoryEvidence(path);
      requestId = crypto.randomUUID();
      const before = chatSession(chatStateRef.current, path);
      const started = startChatRequest(
        chatStateRef.current,
        path,
        requestId,
        evidence.evidence_hash,
        trimmed,
        Date.now(),
        before.context_paths,
      );
      commitChatState(started);
      const startedSession = started[chatSessionKey(path)];
      if (!demo) await api.saveChatSession(startedSession);
      const result = demo
        ? { request_id: requestId, path, evidence_hash: evidence.evidence_hash, response: DEMO_ADVICE }
        : await api.analyzeDirectory(requestId, path, trimmed, advisorHistory(before), startedSession.context_paths);
      const completed = acceptChatRequestResult(chatStateRef.current, result, Date.now());
      if (completed) {
        commitChatState(completed);
        if (!demo) await api.saveChatSession(completed[chatSessionKey(path)]);
        if (result.response.structured_output) {
          const analyzedAt = new Date().toISOString();
          const updateRisk = (row: EntrySummary): EntrySummary => applyAdvisorRisk(
            row, path, result.evidence_hash, result.response, analyzedAt,
          );
          setRows((current) => current.map(updateRisk));
          setKnownRows((current) => current.map(updateRisk));
        }
      }
    } catch (adviceError) {
      if (!requestId) {
        setNotice({ tone: 'warning', text: `无法建立目录证据：${String(adviceError)}` });
        return;
      }
      const failed = failChatRequest(chatStateRef.current, path, requestId, String(adviceError), Date.now());
      commitChatState(failed);
      const failedSession = failed[chatSessionKey(path)];
      if (!demo && failedSession) void api.saveChatSession(failedSession);
    }
  }, [aiConfigured, commitChatState]);

  const prepareCleanupPreview = async (action: 'recycle' | 'quarantine' = cleanupAction) => {
    if (cleanupCandidates.size === 0) return;
    setCleanupBusy(true); setNotice(null);
    try {
      const preview = await api.previewCleanup([...cleanupCandidates.values()], action);
      setCleanupAction(action);
      setCleanupPreview(preview);
      setPreviewOpen(true);
    } catch (cleanupError) {
      setPreviewOpen(false);
      setCleanupPreview(null);
      setNotice({ tone: 'warning', text: `无法建立安全清理预览：${String(cleanupError)}` });
    } finally {
      setCleanupBusy(false);
    }
  };

  const executeCleanup = async () => {
    if (!cleanupPreview) return;
    setCleanupBusy(true); setNotice(null);
    try {
      const execution = await api.executeCleanup(cleanupPreview.preview_id);
      setPreviewOpen(false); setCleanupCandidates(new Map()); setCleanupPreview(null);
      setCleanupResult(execution);
      setHistoryRevision((value) => value + 1);
      setPageRevision((value) => value + 1);
      if (result) await updateVolume(pickedPath || result.root.path, result);
    } catch (cleanupError) {
      setCleanupPreview(null);
      setNotice({ tone: 'warning', text: `清理未完成：${String(cleanupError)}` });
    } finally {
      setCleanupBusy(false);
    }
  };

  return (
    <div className={`v2-app${checked.count > 0 ? ' has-cleanup' : ''}`}>
      <Toolbar
        view={view}
        pickedPath={pickedPath}
        query={query}
        status={status}
        cancelPending={cancelPending}
        elapsedMs={elapsedMs}
        onPick={pickDirectory}
        onQuery={(value) => { setQuery(value); setPageOffset(0); }}
        onScan={scan}
        onCancel={cancelScan}
        onSettings={() => setShowSettings(true)}
        onView={setView}
      />

      {notice && <div className={`app-banner ${notice.tone}`}><span>{notice.text}</span><button aria-label="关闭提示" onClick={() => setNotice(null)}><X size={15} /></button></div>}
      {view === 'scan' ? <>
      <DiskSummary result={result} volume={volume} reclaimable={cleanupPreview?.total_processed_bytes ?? 0} compatibility={compatibility} />
      {status === 'scanning' && <ScanBanner progress={progress} cancelPending={cancelPending} onCancel={cancelScan} />}
      {status === 'error' && <div className="app-banner error"><span>扫描失败：{error}</span><button onClick={scan}>重试</button></div>}
      <main className="workspace">
        <DirectoryTable
          rows={rows}
          total={pageTotal}
          rootSize={result?.root.size ?? 0}
          rootPath={result?.root.path ?? currentPath}
          currentPath={currentPath || result?.root.path || ''}
          offset={pageOffset}
          limit={pageLimit}
          sort={entrySort}
          pageError={pageError}
          selectedPath={selectedPath}
          checkedPaths={checkedPaths}
          canSelect={(row) => canSelectForCleanup(row, currentPath, result?.root.path ?? currentPath)}
          onSelect={(row) => setSelectedPath(row.path)}
          onEnter={(path) => { setCurrentPath(path); setSelectedPath(path); setQuery(''); setPageOffset(0); setPageError(null); }}
          onPage={setPageOffset}
          onSort={(sort) => { setEntrySort(sort); setPageOffset(0); }}
          onToggle={toggleRow}
          onToggleAll={toggleAll}
          onReveal={(path) => api.revealInExplorer(path).catch((revealError) => setError(String(revealError)))}
        />
        <Inspector
          selected={selected}
          checked={Boolean(selected && checkedPaths.has(selected.path))}
          tab={inspectorTab}
          session={activeSession}
          aiConfigured={aiConfigured}
          contextPaths={activeSession?.context_paths ?? (selected?.kind === 'directory' ? [selected.path] : [])}
          onTab={setInspectorTab}
          onAdd={toggleRow}
          onEnter={(path) => { setCurrentPath(path); setSelectedPath(path); setQuery(''); setPageOffset(0); }}
          onReveal={(path) => api.revealInExplorer(path).catch((revealError) => setError(String(revealError)))}
          onDraft={(draft) => {
            if (!selected || selected.kind !== 'directory') return;
            commitChatState(setChatDraft(chatStateRef.current, selected.path, draft, Date.now()));
          }}
          onAnalyze={(question) => { if (selected?.kind === 'directory') void sendQuestionForPath(selected.path, question); }}
          onCancel={() => {
            if (!selected || !activeSession?.active_request_id) return;
            const requestId = activeSession.active_request_id;
            void api.cancelAdvisor(requestId).finally(() => {
              const failed = failChatRequest(chatStateRef.current, selected.path, requestId, 'AI 请求已取消', Date.now());
              commitChatState(failed);
              if (!demo) void api.saveChatSession(failed[chatSessionKey(selected.path)]);
            });
          }}
          onRetry={() => {
            if (!selected) return;
            const lastQuestion = activeSession?.messages.filter((message) => message.role === 'user').slice(-1)[0]?.content;
            if (lastQuestion) void sendQuestionForPath(selected.path, lastQuestion);
          }}
          onClearSession={() => {
            if (!selected) return;
            if (activeSession?.active_request_id) void api.cancelAdvisor(activeSession.active_request_id);
            const next = { ...chatStateRef.current };
            delete next[chatSessionKey(selected.path)];
            commitChatState(next);
            if (!demo) void api.clearChatSession(selected.path);
          }}
          onOpenSettings={() => setShowSettings(true)}
          onReviewAdvice={(response) => {
            if (!selected) return;
            setAdviceReview({ rootPath: selected.path, response, selected: new Set() });
          }}
          onPickContext={(kind) => { void pickAdvisorContext(kind); }}
          onRemoveContext={removeAdvisorContext}
        />
      </main>

      <CleanupBar count={checked.count} measuredBytes={cleanupPreview?.total_processed_bytes ?? null} busy={cleanupBusy} onClear={() => { setCleanupCandidates(new Map()); setCleanupPreview(null); }} onPreview={() => void prepareCleanupPreview()} />
      </> : <CleanupHistoryPage
        revision={historyRevision}
        onNotice={(tone, text) => setNotice({ tone, text })}
        onOpenRecycle={() => api.openRecycleBin().catch((recoverError) => setNotice({ tone: 'warning', text: `无法打开回收站：${String(recoverError)}` }))}
        onRestored={() => setPageRevision((value) => value + 1)}
      />}

      {showSettings && <Settings onClose={() => setShowSettings(false)} onSaved={setAiConfigured} />}
      {adviceReview && <AdviceScopeReview
        review={adviceReview}
        onChange={(selectedItems) => setAdviceReview({ ...adviceReview, selected: selectedItems })}
        onCancel={() => setAdviceReview(null)}
        onConfirm={() => {
          const candidates = candidatesFromAdvice(adviceReview.rootPath, adviceReview.response.safe_items, adviceReview.selected);
          if (candidates.length === 0) {
            setNotice({ tone: 'warning', text: '请至少明确选择一个具体候选项。' });
            return;
          }
          setCleanupCandidates((current) => {
            const next = new Map(current);
            for (const candidate of candidates) next.set(candidate.path, candidate);
            return next;
          });
          setCleanupPreview(null);
          setAdviceReview(null);
          setNotice({ tone: 'success', text: `已将 ${candidates.length} 个具体候选加入待检查范围；执行前仍需后端预览。` });
        }}
      />}
      {previewOpen && cleanupPreview && <CleanupPreview preview={cleanupPreview} busy={cleanupBusy} onAction={(action) => void prepareCleanupPreview(action)} onCancel={() => setPreviewOpen(false)} onConfirm={executeCleanup} />}
      {cleanupResult && <CleanupResultModal result={cleanupResult} onClose={() => setCleanupResult(null)} onHistory={() => { setCleanupResult(null); setView('history'); }} onRecover={() => api.openRecycleBin().catch((recoverError) => setNotice({ tone: 'warning', text: `无法打开回收站：${String(recoverError)}` }))} />}
    </div>
  );
}

function demoChatSession(): ChatSession {
  return {
    path: DEMO_DIRECTORIES[2].path,
    context_paths: [DEMO_DIRECTORIES[2].path],
    messages: [
      { id: 'demo-user', role: 'user', content: '这个文件夹能删吗？', created_at: Date.now() - 1, request_id: 'demo', evidence_hash: 'demo-evidence' },
      { id: 'demo-assistant', role: 'assistant', content: DEMO_ADVICE.summary, created_at: Date.now(), request_id: 'demo', evidence_hash: 'demo-evidence', structured_output: true, advisor_response: DEMO_ADVICE },
    ],
    draft: '',
    loading: false,
    error: null,
    active_request_id: null,
    last_evidence_hash: 'demo-evidence',
    updated_at: Date.now(),
  };
}

function Toolbar({ view, pickedPath, query, status, cancelPending, elapsedMs, onPick, onQuery, onScan, onCancel, onSettings, onView }: {
  view: 'scan' | 'history';
  pickedPath: string; query: string; status: ScanStatus; cancelPending: boolean; elapsedMs: number | null;
  onPick: () => void; onQuery: (value: string) => void; onScan: () => void; onCancel: () => void; onSettings: () => void; onView: (view: 'scan' | 'history') => void;
}) {
  const windowAction = (action: 'minimize' | 'maximize' | 'close') => {
    if (!isTauri) return;
    const appWindow = getCurrentWindow();
    if (action === 'minimize') void appWindow.minimize();
    if (action === 'maximize') void appWindow.toggleMaximize();
    if (action === 'close') void appWindow.close();
  };
  return (
    <header className="toolbar" data-tauri-drag-region>
      <div className="brand-lockup" data-tauri-drag-region><span className="app-icon"><img src={brandMark} alt="" /></span><strong>{PRODUCT_NAME}<small>{PRODUCT_NAME_ZH}</small></strong></div>
      <nav className="primary-nav" aria-label="主导航">
        <button type="button" className={view === 'scan' ? 'active' : ''} onClick={() => onView('scan')}><HardDrive size={14} />扫描</button>
        <button type="button" className={view === 'history' ? 'active' : ''} onClick={() => onView('history')}><HistoryIcon size={14} />清理历史</button>
      </nav>
      {view === 'scan' ? <>
      <button className="path-picker" onClick={onPick} title={pickedPath || '选择磁盘或目录'}><HardDrive size={15} /><span>{pickedPath || '选择磁盘或目录'}</span><ChevronDown size={14} /></button>
      <button className="scan-button" disabled={cancelPending} onClick={status === 'scanning' ? onCancel : onScan}>{status === 'scanning' ? <LoaderCircle className="spin" size={15} /> : <RefreshCw size={15} />}{cancelPending ? '正在取消…' : status === 'scanning' ? '取消扫描' : pickedPath ? '重新扫描' : '开始扫描'}</button>
      <label className="search-field"><Search size={15} /><input value={query} onChange={(event) => onQuery(event.target.value)} placeholder="搜索目录或路径" aria-label="搜索目录或路径" /></label>
      <div className={`scan-status ${status}`}><span />{status === 'complete' ? `扫描完成 · ${elapsedMs ? `${(elapsedMs / 1000).toFixed(2)} 秒` : '耗时未知'}` : status === 'scanning' ? '正在扫描' : status === 'error' ? '扫描失败' : '等待扫描'}</div>
      </> : <div className="toolbar-history-title">操作记录与恢复</div>}
      <button className="icon-button toolbar-settings" onClick={onSettings} aria-label="AI 设置"><SettingsIcon size={17} /></button>
      <div className="window-controls" aria-label="窗口控制">
        <button onClick={() => windowAction('minimize')} aria-label="最小化"><Minus size={15} /></button>
        <button onClick={() => windowAction('maximize')} aria-label="最大化"><Maximize2 size={13} /></button>
        <button className="window-close" onClick={() => windowAction('close')} aria-label="关闭"><X size={16} /></button>
      </div>
    </header>
  );
}

function DiskSummary({ result, volume, reclaimable, compatibility }: { result: ScanResult | null; volume: Volume | null; reclaimable: number; compatibility: string | null }) {
  const usedPercent = volume?.total ? volume.used / volume.total * 100 : 0;
  const copy = diskSummaryCopy(result?.root.name ?? '尚未选择磁盘', result?.root.path ?? '选择一个磁盘或目录开始');
  return (
    <section className="disk-summary" aria-label="磁盘摘要">
      <div className="disk-name"><span className="drive-icon"><img src={volumeDrive} alt="" /></span><div><strong>{copy.title}</strong>{copy.subtitle && <span>{copy.subtitle}</span>}</div></div>
      <div className="capacity-block"><div><span>已用 {volume ? formatBytes(volume.used) : '—'} / {volume ? formatBytes(volume.total) : '—'}</span><strong>{volume ? `${usedPercent.toFixed(0)}%` : '—'}</strong></div><div className="capacity-track"><i style={{ width: `${usedPercent}%` }} /></div></div>
      <div className="summary-facts"><div><span>剩余空间</span><strong>{volume ? formatBytes(volume.free) : '—'}</strong></div><div><span>可处理空间</span><strong>{formatBytes(reclaimable || volume?.reclaimable || 0)}</strong></div><div><span>已扫描项目</span><strong>{result ? formatCount(result.root.file_count) : '—'}</strong></div></div>
      {compatibility && <span className="compatibility-badge" title={compatibility}>兼容模式</span>}
    </section>
  );
}

function ScanBanner({ progress, cancelPending, onCancel }: { progress: ScanProgressEvent | null; cancelPending: boolean; onCancel: () => void }) {
  const determinate = Boolean(progress?.total_items && progress.total_items > 0);
  const percent = determinate ? Math.min(100, progress!.files_seen / progress!.total_items! * 100) : 0;
  const progressProps = determinate ? { 'aria-valuenow': Math.round(percent), 'aria-valuemin': 0, 'aria-valuemax': 100 } : {};
  return (
    <div className="scan-banner" aria-live="polite">
      <div className="scan-banner-content">
        <div className="scan-banner-copy"><LoaderCircle className="spin" size={17} /><span>{progress ? `${progress.phase ?? '正在扫描'} · ${formatCount(progress.files_seen)} 个项目 · ${formatBytes(progress.bytes_seen)}` : '正在准备扫描…'}</span><code title={progress?.current_path}>{progress?.current_path}</code></div>
        <div className={`scan-progress-track${determinate ? '' : ' indeterminate'}`} role="progressbar" aria-label={progress?.phase ?? '扫描进度'} {...progressProps}><i style={determinate ? { width: `${percent}%` } : undefined} /></div>
      </div>
      <button onClick={onCancel} disabled={cancelPending}>{cancelPending ? '正在取消…' : '取消'}</button>
    </div>
  );
}

function AdviceScopeReview({ review, onChange, onCancel, onConfirm }: {
  review: { rootPath: string; response: AdvisorResponse; selected: Set<string> };
  onChange: (selected: Set<string>) => void;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const toggle = (item: string) => {
    const next = new Set(review.selected);
    if (next.has(item)) next.delete(item); else next.add(item);
    onChange(next);
  };
  return (
    <div className="modal-backdrop" role="presentation">
      <section className="cleanup-modal" role="dialog" aria-modal="true" aria-labelledby="advice-scope-title">
        <header className="modal-titlebar"><div><span className="modal-mark"><ShieldCheck size={18} /></span><div><h2 id="advice-scope-title">查看 AI 候选范围</h2><p>AI 不能加入整个目录；下列具体项默认均未选择</p></div></div><button className="icon-button subtle" onClick={onCancel} aria-label="关闭"><X size={18} /></button></header>
        <div className="advice-scope-root"><span>证据根目录</span><code title={review.rootPath}>{review.rootPath}</code></div>
        <div className="advice-scope-list">
          {review.response.safe_items.map((item) => <label key={item}><input type="checkbox" checked={review.selected.has(item)} onChange={() => toggle(item)} /><span><strong>{item}</strong><small>仅把此具体后代路径交给后端测量和保护复核</small></span></label>)}
        </div>
        {review.response.keep_items.length > 0 && <div className="advice-scope-keep"><strong>模型建议保留</strong><span>{review.response.keep_items.join('、')}</span></div>}
        <p className="preview-warning">选择只代表候选，不代表允许删除。非后代路径、不存在路径、符号链接、受保护路径和 stale 证据会在后端被拒绝。</p>
        <footer className="modal-actions"><div className="action-spacer" /><button className="secondary-button" onClick={onCancel}>取消</button><button className="primary-button" disabled={review.selected.size === 0} onClick={onConfirm}>加入 {review.selected.size} 个具体候选</button></footer>
      </section>
    </div>
  );
}

function CleanupPreview({ preview, busy, onAction, onCancel, onConfirm }: { preview: CleanupPreviewData; busy: boolean; onAction: (action: 'recycle' | 'quarantine') => void; onCancel: () => void; onConfirm: () => void }) {
  const basisNames = { verified_scaffold: '已验证清理规则', local_safe_rule: '本地确定性安全规则', user_selected: '用户明确选择' } as const;
  const riskNames = { safe: '安全', low: '低风险', medium: '中风险', high: '高风险', protected: '受保护', unknown: '待确认' } as const;
  return (
    <div className="modal-backdrop" role="presentation">
      <section className="cleanup-modal" role="dialog" aria-modal="true" aria-labelledby="cleanup-title">
        <header className="modal-titlebar"><div><span className="modal-mark trash"><Trash2 size={18} /></span><div><h2 id="cleanup-title">确认清理范围</h2><p>容量、风险与依据均来自后端实测预览</p></div></div><button className="icon-button subtle" onClick={onCancel} aria-label="关闭"><X size={18} /></button></header>
        <div className="cleanup-mode-picker" role="group" aria-label="清理方式">
          <button type="button" className={preview.action === 'recycle' ? 'active' : ''} disabled={busy} onClick={() => onAction('recycle')}><RotateCcw size={15} /><span><strong>Windows 回收站</strong><small>需在回收站中手动恢复</small></span></button>
          <button type="button" className={preview.action === 'quarantine' ? 'active' : ''} disabled={busy} onClick={() => onAction('quarantine')}><ShieldCheck size={15} /><span><strong>DiskLens 隔离区</strong><small>可从清理历史中恢复</small></span></button>
        </div>
        <div className="cleanup-preview-list">{preview.items.map((item) => <div key={item.path}><span><strong>{item.path.split(/[\\/]/).pop() || item.path}</strong><small title={item.path}>{item.path}</small><small>{riskNames[item.risk_assessment.level]} · {item.risk_assessment.source} · {basisNames[item.basis]}</small></span><b>{formatBytes(item.size)}</b></div>)}</div>
        <div className="preview-total"><span>实测处理 {preview.items.length} 个项目</span><strong>{formatBytes(preview.total_processed_bytes)}</strong></div>
        <p className="preview-warning">执行时后端会再次测量并比对证据哈希；路径变化、保护策略变化或预览过期都会被拒绝。此容量是处理范围，不冒充磁盘实际释放量。</p>
        <footer className="modal-actions"><div className="action-spacer" /><button className="secondary-button" onClick={onCancel} disabled={busy}>取消</button><button className="primary-button danger-action" onClick={onConfirm} disabled={busy}>{busy ? '正在处理…' : preview.action === 'quarantine' ? '移入隔离区' : '移入回收站'}</button></footer>
      </section>
    </div>
  );
}

function CleanupResultModal({ result, onClose, onRecover, onHistory }: { result: CleanupExecutionResult; onClose: () => void; onRecover: () => void; onHistory: () => void }) {
  const report = result.report;
  const successes = report.results.filter((item) => item.success);
  const failures = report.results.filter((item) => !item.success);
  const complete = failures.length === 0;
  return (
    <div className="modal-backdrop" role="presentation">
      <section className="cleanup-modal result-modal" role="dialog" aria-modal="true" aria-labelledby="result-title">
        <header className="modal-titlebar">
          <div>
            <span className={`modal-mark ${complete ? 'success-mark' : 'warning-mark'}`}>{complete ? <CheckCircle2 size={20} /> : <AlertTriangle size={20} />}</span>
            <div><h2 id="result-title">{complete ? '清理已完成' : '清理部分完成'}</h2><p>每个项目均已独立记录结果</p></div>
          </div>
          <button className="icon-button subtle" onClick={onClose} aria-label="关闭清理结果"><X size={18} /></button>
        </header>
        <div className="result-body">
          <div className="result-metrics">
            <div><span>已处理范围</span><strong>{formatBytes(result.processed_bytes)}</strong></div>
            <div><span>成功</span><strong>{successes.length}</strong></div>
            <div><span>失败</span><strong>{failures.length}</strong></div>
          </div>
          <div className="operation-id"><span>磁盘可用空间变化</span><code>{result.actual_free_space_change == null ? '未取得观测' : `${result.actual_free_space_change >= 0 ? '+' : '-'}${formatBytes(Math.abs(result.actual_free_space_change))}`}</code></div>
          <div className="operation-id"><span>操作 ID</span><code>{report.operation_id}</code></div>
          {failures.length > 0 && <div className="failure-list"><strong>未完成项目</strong>{failures.map((item) => <div key={item.path}><span title={item.path}>{item.path}</span><small>{item.error ?? '未知错误'}</small></div>)}</div>}
          <div className="recovery-notice"><RotateCcw size={17} /><div><strong>{result.action === 'quarantine' ? '可在应用内恢复' : '需要恢复？'}</strong><span>{result.action === 'quarantine' ? '项目已移入 DiskLens 隔离区，可在“清理历史”中逐项恢复。' : '项目已移入 Windows 回收站；请在回收站中选择对应项目并执行“还原”。'}</span></div></div>
        </div>
        <footer className="modal-actions"><button className="secondary-button" onClick={result.action === 'quarantine' ? onHistory : onRecover}><RotateCcw size={15} />{result.action === 'quarantine' ? '前往清理历史恢复' : '打开回收站恢复'}</button><div className="action-spacer" /><button className="primary-button" onClick={onClose}>完成</button></footer>
      </section>
    </div>
  );
}
