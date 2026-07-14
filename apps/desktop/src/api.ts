import { invoke } from '@tauri-apps/api/core';
import type {
  Node,
  ScanResult,
  EntryPage,
  EntrySort,
  Scaffold,
  AdvisorMessage,
  AnalyzeDirectoryResult,
  DirectoryEvidence,
  ChatSession,
  AdvisorConnectionTestResult,
  AdvisorSettings,
  AdvisorSettingsInput,
  Plan,
  UndoEntry,
  CleanupReport,
  CleanupCandidateInput,
  CleanupExecutionResult,
  CleanupOperation,
  CleanupPreview,
  RestoreResult,
  CondaEnv,
  SteamInventory,
  WorkshopItem,
} from './types';
import { isTauri } from './env';
import * as mocks from './mocks';

export const api = {
  scan: (path: string) =>
    isTauri ? invoke<ScanResult>('scan_path', { path }) : mockScanResult(path),

  cancelScan: () =>
    isTauri ? invoke<boolean>('cancel_scan') : Promise.resolve(false),

  listEntries: (parentPath: string, query: string, includeFiles: boolean, offset: number, limit: number, sort: EntrySort) =>
    isTauri
      ? invoke<EntryPage>('list_entries', { parentPath, query, includeFiles, offset, limit, sort })
      : mockScanResult(parentPath ?? '').then((result) => result.page),

  listScaffolds: () =>
    isTauri ? invoke<Scaffold[]>('list_scaffolds') : Promise.resolve(mocks.SCAFFOLDS),

  detectScaffold: (path: string) =>
    isTauri ? invoke<string | null>('detect_scaffold', { path }) : mocks.detectScaffold(path),

  scopeSizes: (
    scaffoldId: string,
    rootPath: string,
    scopeDays?: Record<string, number>,
    wxidFilter?: string[],
    envFilter?: string[],
  ) =>
    isTauri
      ? invoke<{ scope_id: string; bytes: number; file_count: number; total_bytes: number; total_files: number }[]>('scope_sizes', {
          scaffoldId,
          rootPath,
          scopeDays: scopeDays ?? null,
          wxidFilter: wxidFilter ?? null,
          envFilter: envFilter ?? null,
        })
      : mocks.scopeSizes(scaffoldId, rootPath),

  executeScope: (
    _scaffoldId: string,
    _scopeId: string,
    _rootPath: string,
    _dryRun: boolean,
    _olderThanDays?: number,
    _wxidFilter?: string[],
    _envFilter?: string[],
  ) => Promise.reject(new Error('旧版 scope 直执行路径已禁用；请使用 V2 安全清理预览')) as Promise<UndoEntry[]>,

  listCondaEnvs: (condaRoot: string) =>
    isTauri
      ? invoke<CondaEnv[]>('list_conda_envs', { condaRoot })
      : Promise.resolve([] as CondaEnv[]),

  buildDirectoryEvidence: (path: string) =>
    isTauri ? invoke<DirectoryEvidence>('build_directory_evidence', { path }) : Promise.reject(new Error('请在 Tauri 应用中建立目录证据')),

  analyzeDirectory: (requestId: string, path: string, question: string, history: AdvisorMessage[], contextPaths: string[]) =>
    isTauri
      ? invoke<AnalyzeDirectoryResult>('analyze_directory', { requestId, path, question, history, contextPaths })
      : mocks.analyzeDirectory(requestId, path, question),

  cancelAdvisor: (requestId: string) =>
    isTauri ? invoke<boolean>('cancel_advisor', { requestId }) : Promise.resolve(true),

  loadChatSessions: () =>
    isTauri ? invoke<ChatSession[]>('load_chat_sessions') : Promise.resolve([] as ChatSession[]),

  saveChatSession: (session: ChatSession) =>
    isTauri ? invoke<void>('save_chat_session', { session }) : Promise.resolve(),

  clearChatSession: (path: string) =>
    isTauri ? invoke<void>('clear_chat_session', { path }) : Promise.resolve(),

  inspect: (path: string, sampleCount: number) =>
    isTauri ? invoke<string[]>('inspect_path', { path, sampleCount }) : mocks.inspect(path, sampleCount),

  revealInExplorer: (path: string) =>
    isTauri ? invoke<void>('reveal_in_explorer', { path }) : Promise.resolve(),

  openRecycleBin: () =>
    isTauri ? invoke<void>('open_recycle_bin') : Promise.resolve(),

  previewCleanup: (items: CleanupCandidateInput[], action: 'recycle' | 'quarantine') =>
    isTauri
      ? invoke<CleanupPreview>('preview_cleanup', { items, action })
      : Promise.reject(new Error('清理预览只能在 Tauri 应用中执行')),

  executeCleanup: (previewId: string) =>
    isTauri
      ? invoke<CleanupExecutionResult>('execute_cleanup', { previewId })
      : Promise.reject(new Error('清理只能在 Tauri 应用中执行')),

  listCleanupHistory: () =>
    isTauri ? invoke<CleanupOperation[]>('list_cleanup_history') : Promise.resolve([]),

  restoreQuarantine: (operationId: string, itemId: string) =>
    isTauri
      ? invoke<RestoreResult>('restore_quarantine', { operationId, itemId })
      : Promise.reject(new Error('隔离恢复只能在 Tauri 应用中执行')),

  execute: (_plan: Plan, _dryRun: boolean) =>
    Promise.reject(new Error('任意路径清理已禁用；请使用 previewCleanup/executeCleanup')) as Promise<CleanupReport>,

  volumeInfo: (path: string) =>
    isTauri
      ? invoke<{ total_bytes: number; used_bytes: number; free_bytes: number }>('volume_info', { path })
      : Promise.resolve(null),

  setAdvisor: (
    provider: 'openai' | 'anthropic' | 'gemini' | 'ollama',
    model: string,
    apiKey?: string,
    baseUrl?: string,
  ) =>
    isTauri
      ? invoke<void>('set_advisor', {
          provider,
          apiKey: apiKey ?? null,
          model,
          baseUrl: baseUrl ?? null,
        })
      : Promise.resolve(),

  getAdvisorSettings: () =>
    isTauri
      ? invoke<AdvisorSettings>('get_advisor_settings')
      : Promise.resolve<AdvisorSettings>({
          base_url: 'https://api.openai.com/v1',
          model: 'gpt-4.1-mini',
          style: 'conservative',
          timeout_seconds: 30,
          redact_username_paths: true,
          configured: false,
        }),

  saveAdvisorSettings: (settings: AdvisorSettingsInput) =>
    isTauri
      ? invoke<AdvisorSettings>('save_advisor_settings', { settings })
      : Promise.resolve<AdvisorSettings>({ ...settings, configured: Boolean(settings.api_key) }),

  testAdvisor: (settings: AdvisorSettingsInput) =>
    isTauri
      ? invoke<AdvisorConnectionTestResult>('test_advisor', { settings })
      : Promise.resolve<AdvisorConnectionTestResult>({
          transport_ok: true,
          auth_ok: true,
          endpoint_ok: true,
          model_ok: true,
          response_received: true,
          structured_output_ok: true,
          latency_ms: 20,
          sanitized_error: null,
          error_kind: null,
          response_mode: 'structured_json',
        }),

  listSteamGames: () =>
    isTauri
      ? invoke<SteamInventory>('list_steam_games')
      : Promise.resolve(mocks.STEAM_INVENTORY),

  listSteamWorkshopItems: (libraryRoot: string, appid: number) =>
    isTauri
      ? invoke<WorkshopItem[]>('list_steam_workshop_items', { libraryRoot, appid })
      : Promise.resolve(mocks.steamWorkshopItems(appid)),

  fetchWorkshopTitles: (ids: number[]) =>
    isTauri
      ? invoke<Record<number, string>>('fetch_workshop_titles', { ids })
      : Promise.resolve(mocks.workshopTitles(ids)),

  openSteamUrl: (
    action: 'uninstall' | 'rungameid' | 'validate' | 'nav' | 'workshop_page',
    appid: number,
  ) =>
    isTauri ? invoke<void>('open_steam_url', { action, appid }) : Promise.resolve(),
};

async function mockScanResult(path: string): Promise<ScanResult> {
  const root = await mocks.scan(path);
  const summary = (node: Node) => ({
    kind: node.is_dir ? 'directory' as const : 'file' as const,
    name: node.name,
    path: node.path,
    size: node.size,
    file_count: node.file_count,
    child_count: node.children.filter((child) => child.is_dir).length,
    top_extensions: node.top_extensions,
    scaffold_id: node.scaffold_id,
    modified_time: null,
    related_application: node.scaffold_id,
    protected: false,
    protection_reason: null,
    extension: node.is_dir ? null : node.path.split('.').slice(-1)[0] ?? null,
    risk_assessment: {
      level: 'unknown' as const,
      source: 'unknown' as const,
      reason: '尚无确定性证据',
      confidence: 'low' as const,
      analyzed_at: null,
      evidence_hash: null,
      stale: false,
    },
    cleanup_scope: 'specific_items' as const,
    evidence_hash: null,
    error: null,
  });
  const items = root.children.filter((child) => child.is_dir).map(summary).sort((a, b) => b.size - a.size);
  return {
    root: summary(root),
    page: { items, total: items.length, offset: 0, limit: 200 },
  };
}
