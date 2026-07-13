import { invoke } from '@tauri-apps/api/core';
import type {
  Node,
  ScanResult,
  DirectoryPage,
  Scaffold,
  AdvisorRequest,
  AdvisorResponse,
  AdvisorSettings,
  AdvisorSettingsInput,
  Plan,
  UndoEntry,
  CleanupReport,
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

  listDirectories: (parentPath: string | null, query: string, offset: number, limit: number) =>
    isTauri
      ? invoke<DirectoryPage>('list_directories', { parentPath, query, offset, limit })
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
    scaffoldId: string,
    scopeId: string,
    rootPath: string,
    dryRun: boolean,
    olderThanDays?: number,
    wxidFilter?: string[],
    envFilter?: string[],
  ) =>
    isTauri
      ? invoke<UndoEntry[]>('execute_scope', {
          scaffoldId,
          scopeId,
          rootPath,
          dryRun,
          olderThanDays: olderThanDays ?? null,
          wxidFilter: wxidFilter ?? null,
          envFilter: envFilter ?? null,
        })
      : Promise.resolve([] as UndoEntry[]),

  listCondaEnvs: (condaRoot: string) =>
    isTauri
      ? invoke<CondaEnv[]>('list_conda_envs', { condaRoot })
      : Promise.resolve([] as CondaEnv[]),

  advise: (req: AdvisorRequest) =>
    isTauri ? invoke<AdvisorResponse>('advise', { req }) : mocks.advise(req),

  inspect: (path: string, sampleCount: number) =>
    isTauri ? invoke<string[]>('inspect_path', { path, sampleCount }) : mocks.inspect(path, sampleCount),

  revealInExplorer: (path: string) =>
    isTauri ? invoke<void>('reveal_in_explorer', { path }) : Promise.resolve(),

  openRecycleBin: () =>
    isTauri ? invoke<void>('open_recycle_bin') : Promise.resolve(),

  execute: (plan: Plan, dryRun: boolean) =>
    isTauri ? invoke<CleanupReport>('execute_plan', { plan, dryRun }) : mocks.execute(plan, dryRun),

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
          configured: false,
        }),

  saveAdvisorSettings: (settings: AdvisorSettingsInput) =>
    isTauri
      ? invoke<AdvisorSettings>('save_advisor_settings', { settings })
      : Promise.resolve<AdvisorSettings>({ ...settings, configured: Boolean(settings.api_key) }),

  testAdvisor: (settings: AdvisorSettingsInput) =>
    isTauri
      ? invoke<void>('test_advisor', { settings })
      : new Promise<void>((resolve) => window.setTimeout(resolve, 450)),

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
  });
  const items = root.children.filter((child) => child.is_dir).map(summary).sort((a, b) => b.size - a.size);
  return {
    root: summary(root),
    page: { items, total: items.length, offset: 0, limit: 200 },
  };
}
