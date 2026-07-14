import { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  HardDrive,
  LoaderCircle,
  Maximize2,
  Minus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings as SettingsIcon,
  Trash2,
  X,
} from 'lucide-react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import { CleanupBar } from './components/CleanupBar';
import { DirectoryTable } from './components/DirectoryTable';
import { Inspector, type AdviceState } from './components/Inspector';
import { Settings } from './components/Settings';
import { PROJECT_NAME } from './config';
import { DEMO_ADVICE, DEMO_DIRECTORIES, DEMO_SCAN_RESULT, DEMO_VOLUME } from './demoData';
import { isTauri } from './env';
import { formatBytes, formatCount } from './format';
import type { CleanupReport, DirectorySummary, ScanResult } from './types';
import { filterDirectories, isDemoEnabled, selectionStats, toggleSelection } from './v2Model';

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
  const [rows, setRows] = useState<DirectorySummary[]>(demo ? DEMO_DIRECTORIES : []);
  const [knownRows, setKnownRows] = useState<DirectorySummary[]>(demo ? DEMO_DIRECTORIES : []);
  const [pickedPath, setPickedPath] = useState(demo ? 'C:\\' : '');
  const [selectedPath, setSelectedPath] = useState<string | null>(demo ? DEMO_DIRECTORIES[2].path : null);
  const [checkedPaths, setCheckedPaths] = useState<Set<string>>(() => demo ? new Set([DEMO_DIRECTORIES[2].path, DEMO_DIRECTORIES[8].path]) : new Set());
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
  const [advice, setAdvice] = useState<AdviceState>(demo ? { kind: 'ready', response: DEMO_ADVICE } : { kind: 'unconfigured' });
  const [previewOpen, setPreviewOpen] = useState(false);
  const [cleanupBusy, setCleanupBusy] = useState(false);
  const [cleanupResult, setCleanupResult] = useState<CleanupReport | null>(null);
  const [notice, setNotice] = useState<{ tone: 'success' | 'warning'; text: string } | null>(null);
  const lastStats = useRef<ScanStatsEvent | null>(null);
  const cancelRequested = useRef(false);

  const selected = useMemo(() => knownRows.find((row) => row.path === selectedPath) ?? result?.root ?? null, [knownRows, result, selectedPath]);
  const checked = useMemo(() => selectionStats(knownRows, checkedPaths), [checkedPaths, knownRows]);
  const selectedRows = useMemo(() => knownRows.filter((row) => checkedPaths.has(row.path) && !row.protected), [checkedPaths, knownRows]);

  useEffect(() => {
    if (demo) return;
    api.getAdvisorSettings()
      .then((settings) => {
        setAiConfigured(settings.configured);
        setAdvice(settings.configured ? { kind: 'idle' } : { kind: 'unconfigured' });
      })
      .catch(() => setAdvice({ kind: 'unconfigured' }));
  }, []);

  useEffect(() => {
    if (!isTauri) return;
    const progressListener = listen<ScanProgressEvent>('scan-progress', (event) => setProgress(event.payload));
    const statsListener = listen<ScanStatsEvent>('scan-stats', (event) => { lastStats.current = event.payload; });
    return () => { progressListener.then((unlisten) => unlisten()); statsListener.then((unlisten) => unlisten()); };
  }, []);

  useEffect(() => {
    if (!result) return;
    const timer = window.setTimeout(async () => {
      if (demo) {
        setRows(filterDirectories(DEMO_DIRECTORIES, query));
        return;
      }
      try {
        const page = await api.listDirectories(query.trim() ? null : result.root.path, query, 0, 500);
        setRows(page.items);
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
  }, [query, result]);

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
      setResult(next); setRows(next.page.items); setKnownRows(next.page.items); setSelectedPath(next.page.items[0]?.path ?? next.root.path); setCheckedPaths(new Set()); setQuery('');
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

  const toggleRow = (row: DirectorySummary) => setCheckedPaths((current) => toggleSelection(current, row));
  const toggleAll = () => {
    const selectable = rows.filter((row) => !row.protected);
    const shouldClear = selectable.length > 0 && selectable.every((row) => checkedPaths.has(row.path));
    setCheckedPaths((current) => {
      const next = new Set(current);
      for (const row of selectable) shouldClear ? next.delete(row.path) : next.add(row.path);
      return next;
    });
  };

  const analyze = async (question: string) => {
    if (!selected || !aiConfigured) { setAdvice({ kind: 'unconfigured' }); return; }
    if (demo) { setAdvice({ kind: 'loading' }); window.setTimeout(() => setAdvice({ kind: 'ready', response: DEMO_ADVICE }), 520); return; }
    setAdvice({ kind: 'loading' });
    try {
      const response = await api.advise({
        question,
        path: selected.path,
        size_bytes: selected.size,
        file_count: selected.file_count,
        top_extensions: selected.top_extensions.map((item) => ({ ext: item.ext, share: selected.size ? item.bytes / selected.size : 0 })),
        sample_paths: [],
        neighbors: [],
        scaffold_hint: selected.scaffold_id,
      });
      setAdvice({ kind: 'ready', response });
    } catch (adviceError) {
      setAdvice({ kind: 'error', message: String(adviceError) });
    }
  };

  const executeCleanup = async () => {
    if (selectedRows.length === 0) return;
    setCleanupBusy(true); setNotice(null);
    try {
      const report = await api.execute({ action: 'recycle', paths: selectedRows.map((row) => row.path), reason: 'V2 reviewed cleanup' }, false);
      setPreviewOpen(false); setCheckedPaths(new Set());
      setCleanupResult(report);
      if (!demo && result) await scan();
    } catch (cleanupError) {
      setNotice({ tone: 'warning', text: `清理未完成：${String(cleanupError)}` });
    } finally {
      setCleanupBusy(false);
    }
  };

  return (
    <div className={`v2-app${checked.count > 0 ? ' has-cleanup' : ''}`}>
      <Toolbar
        pickedPath={pickedPath}
        query={query}
        status={status}
        cancelPending={cancelPending}
        elapsedMs={elapsedMs}
        onPick={pickDirectory}
        onQuery={setQuery}
        onScan={scan}
        onCancel={cancelScan}
        onSettings={() => setShowSettings(true)}
      />

      <DiskSummary result={result} volume={volume} reclaimable={checked.bytes} compatibility={compatibility} />

      {status === 'scanning' && <ScanBanner progress={progress} cancelPending={cancelPending} onCancel={cancelScan} />}
      {status === 'error' && <div className="app-banner error"><span>扫描失败：{error}</span><button onClick={scan}>重试</button></div>}
      {notice && <div className={`app-banner ${notice.tone}`}><span>{notice.text}</span><button aria-label="关闭提示" onClick={() => setNotice(null)}><X size={15} /></button></div>}

      <main className="workspace">
        <DirectoryTable
          rows={rows}
          total={query ? rows.length : result?.page.total ?? rows.length}
          rootSize={result?.root.size ?? 0}
          selectedPath={selectedPath}
          checkedPaths={checkedPaths}
          onSelect={(row) => setSelectedPath(row.path)}
          onToggle={toggleRow}
          onToggleAll={toggleAll}
          onReveal={(path) => api.revealInExplorer(path).catch((revealError) => setError(String(revealError)))}
        />
        <Inspector
          key={selected?.path ?? 'empty'}
          selected={selected}
          checked={Boolean(selected && checkedPaths.has(selected.path))}
          initialTab={demo ? 'ai' : 'details'}
          advice={advice}
          onAdd={toggleRow}
          onReveal={(path) => api.revealInExplorer(path).catch((revealError) => setError(String(revealError)))}
          onAnalyze={analyze}
          onOpenSettings={() => setShowSettings(true)}
          onReviewAdvice={() => {
            if (!selected || advice.kind !== 'ready') return;
            if (!advice.response.safe_to_delete) {
              setNotice({ tone: 'warning', text: 'AI 未给出可直接处理的安全范围；请在“目录详情”中人工检查后再选择。' });
              return;
            }
            setCheckedPaths((current) => current.has(selected.path) ? current : toggleSelection(current, selected));
            setPreviewOpen(true);
          }}
          onAddAdvice={() => {
            if (selected && advice.kind === 'ready' && advice.response.safe_to_delete && !checkedPaths.has(selected.path)) toggleRow(selected);
          }}
        />
      </main>

      <CleanupBar count={checked.count} bytes={checked.bytes} busy={cleanupBusy} onClear={() => setCheckedPaths(new Set())} onPreview={() => setPreviewOpen(true)} />

      {showSettings && <Settings onClose={() => setShowSettings(false)} onSaved={(configured) => { setAiConfigured(configured); setAdvice(configured ? { kind: 'idle' } : { kind: 'unconfigured' }); }} />}
      {previewOpen && <CleanupPreview rows={selectedRows} bytes={checked.bytes} busy={cleanupBusy} onCancel={() => setPreviewOpen(false)} onConfirm={executeCleanup} />}
      {cleanupResult && <CleanupResultModal report={cleanupResult} onClose={() => setCleanupResult(null)} onRecover={() => api.openRecycleBin().catch((recoverError) => setNotice({ tone: 'warning', text: `无法打开回收站：${String(recoverError)}` }))} />}
    </div>
  );
}

function Toolbar({ pickedPath, query, status, cancelPending, elapsedMs, onPick, onQuery, onScan, onCancel, onSettings }: {
  pickedPath: string; query: string; status: ScanStatus; cancelPending: boolean; elapsedMs: number | null;
  onPick: () => void; onQuery: (value: string) => void; onScan: () => void; onCancel: () => void; onSettings: () => void;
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
      <div className="brand-lockup" data-tauri-drag-region><span className="app-icon"><HardDrive size={18} /></span><strong>{PROJECT_NAME}</strong></div>
      <button className="path-picker" onClick={onPick} title={pickedPath || '选择磁盘或目录'}><HardDrive size={15} /><span>{pickedPath || '选择磁盘或目录'}</span><ChevronDown size={14} /></button>
      <button className="scan-button" disabled={cancelPending} onClick={status === 'scanning' ? onCancel : onScan}>{status === 'scanning' ? <LoaderCircle className="spin" size={15} /> : <RefreshCw size={15} />}{cancelPending ? '正在取消…' : status === 'scanning' ? '取消扫描' : pickedPath ? '重新扫描' : '开始扫描'}</button>
      <label className="search-field"><Search size={15} /><input value={query} onChange={(event) => onQuery(event.target.value)} placeholder="搜索目录或路径" aria-label="搜索目录或路径" /></label>
      <div className={`scan-status ${status}`}><span />{status === 'complete' ? `扫描完成 · ${elapsedMs ? `${(elapsedMs / 1000).toFixed(2)} 秒` : '耗时未知'}` : status === 'scanning' ? '正在扫描' : status === 'error' ? '扫描失败' : '等待扫描'}</div>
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
  return (
    <section className="disk-summary" aria-label="磁盘摘要">
      <div className="disk-name"><span className="drive-icon"><HardDrive size={19} /></span><div><strong>{result?.root.name ?? '尚未选择磁盘'}</strong><span>{result?.root.path ?? '选择一个磁盘或目录开始'}</span></div></div>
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

function CleanupPreview({ rows, bytes, busy, onCancel, onConfirm }: { rows: DirectorySummary[]; bytes: number; busy: boolean; onCancel: () => void; onConfirm: () => void }) {
  return (
    <div className="modal-backdrop" role="presentation">
      <section className="cleanup-modal" role="dialog" aria-modal="true" aria-labelledby="cleanup-title">
        <header className="modal-titlebar"><div><span className="modal-mark trash"><Trash2 size={18} /></span><div><h2 id="cleanup-title">确认清理范围</h2><p>所有项目将移入 Windows 回收站</p></div></div><button className="icon-button subtle" onClick={onCancel} aria-label="关闭"><X size={18} /></button></header>
        <div className="cleanup-preview-list">{rows.map((row) => <div key={row.path}><span><strong>{row.name}</strong><small title={row.path}>{row.path}</small></span><b>{formatBytes(row.size)}</b></div>)}</div>
        <div className="preview-total"><span>预计释放 {rows.length} 个目录</span><strong>{formatBytes(bytes)}</strong></div>
        <p className="preview-warning">执行前后端会再次检查受保护路径。移入回收站后可手动恢复；若单项失败，其余结果会单独记录。</p>
        <footer className="modal-actions"><div className="action-spacer" /><button className="secondary-button" onClick={onCancel} disabled={busy}>取消</button><button className="primary-button danger-action" onClick={onConfirm} disabled={busy}>{busy ? '正在处理…' : '移至回收站'}</button></footer>
      </section>
    </div>
  );
}

function CleanupResultModal({ report, onClose, onRecover }: { report: CleanupReport; onClose: () => void; onRecover: () => void }) {
  const successes = report.results.filter((item) => item.success);
  const failures = report.results.filter((item) => !item.success);
  const released = successes.reduce((total, item) => total + item.released_bytes, 0);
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
            <div><span>实际释放</span><strong>{formatBytes(released)}</strong></div>
            <div><span>成功</span><strong>{successes.length}</strong></div>
            <div><span>失败</span><strong>{failures.length}</strong></div>
          </div>
          <div className="operation-id"><span>操作 ID</span><code>{report.operation_id}</code></div>
          {failures.length > 0 && <div className="failure-list"><strong>未完成项目</strong>{failures.map((item) => <div key={item.path}><span title={item.path}>{item.path}</span><small>{item.error ?? '未知错误'}</small></div>)}</div>}
          <div className="recovery-notice"><RotateCcw size={17} /><div><strong>需要撤销？</strong><span>项目已移入 Windows 回收站。打开回收站，选择对应项目并执行“还原”。</span></div></div>
        </div>
        <footer className="modal-actions"><button className="secondary-button" onClick={onRecover}><RotateCcw size={15} />打开回收站恢复</button><div className="action-spacer" /><button className="primary-button" onClick={onClose}>完成</button></footer>
      </section>
    </div>
  );
}
