export interface ExtShare {
  ext: string;
  bytes: number;
  count: number;
}

export interface Node {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  file_count: number;
  children: Node[];
  scaffold_id?: string | null;
  top_extensions: ExtShare[];
}

export type EntryKind = 'directory' | 'file' | 'unknown';
export interface EntrySort {
  field: 'name' | 'size' | 'type';
  direction: 'asc' | 'desc';
}
export type RiskLevel = 'safe' | 'low' | 'medium' | 'high' | 'protected' | 'unknown';
export type RiskSource = 'protection_policy' | 'verified_scaffold' | 'local_heuristic' | 'ai_advice' | 'unknown';
export type CleanupScope = 'whole' | 'specific_items' | 'blocked';

export interface RiskAssessment {
  level: RiskLevel;
  source: RiskSource;
  reason: string;
  confidence: 'low' | 'medium' | 'high';
  analyzed_at?: string | null;
  evidence_hash?: string | null;
  stale: boolean;
}

export interface EntrySummary {
  kind: EntryKind;
  name: string;
  path: string;
  size: number;
  file_count: number;
  child_count: number;
  top_extensions: ExtShare[];
  scaffold_id?: string | null;
  modified_time?: number | null;
  related_application?: string | null;
  protected: boolean;
  protection_reason?: string | null;
  extension?: string | null;
  risk_assessment: RiskAssessment;
  cleanup_scope: CleanupScope;
  evidence_hash?: string | null;
  error?: string | null;
}

/** Temporary source compatibility while V2 components move to the unified entry contract. */
export type DirectorySummary = EntrySummary;

export interface EntryPage {
  items: EntrySummary[];
  total: number;
  offset: number;
  limit: number;
  page_error?: string | null;
}

export type DirectoryPage = EntryPage;

export interface ScanResult {
  root: EntrySummary;
  page: EntryPage;
}

export type Risk = 'low' | 'medium' | 'high';
export type Mode = 'recycle' | 'quarantine' | 'delete';
export type Action = Mode | 'keep' | 'custom';

export interface Scope {
  id: string;
  label: string;
  glob: string;
  mode: Mode;
  category?: 'cache' | 'media' | 'backup' | 'envs';
  variant?: string;
  recycle_granularity?: RecycleGranularity;
  prompt?:
    | { kind: 'none' }
    | { kind: 'days'; default: number; label?: string }
    | { kind: 'bytes'; default: number; label?: string }
    | { kind: 'choice'; default: string; options: string[]; label?: string }
    | { kind: 'confirm'; label?: string };
}

export interface Scaffold {
  id: string;
  name: string;
  homepage?: string;
  risk: Risk;
  disclaimer: string;
  detect: string[];
  match: { name_contains?: string[]; must_have_child?: string[] };
  scopes: Scope[];
}

export interface AdvisorResponse {
  summary: string;
  category: string;
  risk_level: RiskLevel;
  confidence: 'low' | 'medium' | 'high';
  can_delete_whole_directory: boolean;
  safe_items: string[];
  keep_items: string[];
  possible_effects: string[];
  recommended_actions: string[];
  estimated_reclaimable_bytes?: number | null;
  requires_manual_review: boolean;
  evidence_notes: string[];
  warnings: string[];
  suggested_scaffold?: string | null;
  response_language: string;
  structured_output: boolean;
  response_mode: 'structured_json' | 'structured_json_without_response_format' | 'text_fallback';
}

export interface AdvisorMessage {
  role: 'user' | 'assistant';
  content: string;
}

export interface AnalyzeDirectoryResult {
  request_id: string;
  path: string;
  evidence_hash: string;
  response: AdvisorResponse;
}

export interface DirectoryEvidence {
  path: string;
  directory_name: string;
  size: number;
  file_count: number;
  child_count: number;
  modified_time?: number | null;
  top_extensions: ExtShare[];
  sample_paths: string[];
  sibling_directory_names: string[];
  parent_directory?: string | null;
  related_application?: string | null;
  scaffold_hint?: string | null;
  protection: { protected: boolean; reason?: string | null };
  deterministic_risk: RiskAssessment;
  evidence_hash: string;
  completeness: 'complete' | 'partial';
  warnings: string[];
}

export interface ChatMessage {
  id: string;
  role: 'user' | 'assistant' | 'system-status';
  content: string;
  created_at: number;
  request_id?: string | null;
  evidence_hash?: string | null;
  structured_output?: boolean | null;
  advisor_response?: AdvisorResponse | null;
}

export interface ChatSession {
  path: string;
  context_paths: string[];
  messages: ChatMessage[];
  draft: string;
  loading: boolean;
  error?: string | null;
  active_request_id?: string | null;
  last_evidence_hash?: string | null;
  updated_at: number;
}

export interface AdvisorConnectionTestResult {
  transport_ok: boolean;
  auth_ok: boolean;
  endpoint_ok: boolean;
  model_ok: boolean;
  response_received: boolean;
  structured_output_ok: boolean;
  latency_ms: number;
  sanitized_error?: string | null;
  error_kind?: 'network' | 'timeout' | 'auth' | 'endpoint' | 'model' | 'rate_limit' | 'http' | 'invalid_response' | 'json_parse' | null;
  response_mode?: AdvisorResponse['response_mode'] | null;
}

export interface AdvisorSettings {
  base_url: string;
  model: string;
  style: 'conservative' | 'balanced' | 'aggressive';
  timeout_seconds: number;
  redact_username_paths: boolean;
  configured: boolean;
}

export interface AdvisorSettingsInput {
  base_url: string;
  api_key?: string | null;
  model: string;
  style: AdvisorSettings['style'];
  timeout_seconds: number;
  redact_username_paths: boolean;
}

export interface Plan {
  action: 'recycle' | 'quarantine' | 'delete';
  paths: string[];
  reason: string;
}

export interface UndoEntry {
  operation_id: string;
  timestamp: string;
  action: 'recycle' | 'quarantine' | 'delete';
  source: string;
  destination?: string | null;
  reason: string;
}

export interface CleanupItemResult {
  path: string;
  success: boolean;
  released_bytes: number;
  error?: string | null;
  entry?: UndoEntry | null;
}

export interface CleanupReport {
  operation_id: string;
  dry_run: boolean;
  results: CleanupItemResult[];
}

export type CleanupBasis = 'verified_scaffold' | 'local_safe_rule' | 'user_selected';

export interface CleanupCandidateInput {
  path: string;
  basis: CleanupBasis;
  selection_root: string;
}

export interface CleanupPreviewItem {
  path: string;
  kind: EntryKind;
  size: number;
  risk_assessment: RiskAssessment;
  basis: CleanupBasis;
  evidence_hash: string;
}

export interface CleanupPreview {
  preview_id: string;
  action: 'recycle' | 'quarantine';
  items: CleanupPreviewItem[];
  total_processed_bytes: number;
  created_at: string;
}

export interface CleanupExecutionResult {
  report: CleanupReport;
  processed_bytes: number;
  actual_free_space_change?: number | null;
  action: 'recycle' | 'quarantine';
}

export interface CleanupHistoryItem {
  item_id: string;
  source: string;
  destination?: string | null;
  success: boolean;
  processed_bytes: number;
  error?: string | null;
  restored: boolean;
  restored_at?: string | null;
}

export interface CleanupOperation {
  operation_id: string;
  timestamp: string;
  action: 'recycle' | 'quarantine' | 'delete';
  reason: string;
  item_count: number;
  success_count: number;
  failure_count: number;
  processed_bytes: number;
  actual_free_space_change?: number | null;
  can_auto_restore: boolean;
  items: CleanupHistoryItem[];
}

export interface RestoreResult {
  operation_id: string;
  item_id: string;
  source: string;
  restored: boolean;
  restored_at: string;
}

/// Mirror of Rust's CondaEnv (apps/desktop/src-tauri/src/lib.rs). Returned
/// by list_conda_envs and consumed by Studio's conda card. `last_active_ts`
/// is unix epoch seconds of <env>/conda-meta/history mtime; null when
/// missing. `default_checked` is the backend's stale-90d recommendation.
export interface CondaEnv {
  name: string;
  path: string;
  size_bytes: number;
  last_active_ts: number | null;
  is_base: boolean;
  default_checked: boolean;
}

/// Mirror of Rust's RecycleGranularity (crates/scaffold/src/lib.rs). Drives
/// whether a scope's glob matches files (default — file-by-file recycle) or
/// directories (one Recycle Bin entry per matched dir). Read by frontend
/// for display only; the actual file-vs-dir branching happens in the Tauri
/// backend's execute_scope / scope_sizes commands.
export type RecycleGranularity = 'file' | 'directory';

// ---------------------------------------------------------------------------
// Steam Inspector — mirror of crates/steam-inspector/src/lib.rs
// ---------------------------------------------------------------------------

/// Mirror of Rust's SteamGame. Returned (nested in SteamLibrary) by the
/// list_steam_games Tauri command. The Inspector is **read-only** — there is
/// no "uninstall" or "delete" command; the right-rail [Steam 中卸载] button
/// triggers the steam:// deep link in the frontend, letting Steam itself
/// handle the destructive action.
export interface SteamGame {
  appid: number;
  name_en: string;
  name_cn: string | null;
  install_dir_name: string;
  install_path: string;
  appmanifest_path: string;
  size_bytes: number;
  last_played_ts: number | null;
  library_root: string;
  state_flags: number;
  is_fully_installed: boolean;
  is_ghost: boolean;
  default_recommended: boolean;
  recommendation_reason: string | null;
  workshop_item_count: number;
}

/// Mirror of Rust's WorkshopItem. Returned by list_steam_workshop_items.
/// `last_modified_ts` is folder mtime — a proxy for "Steam last updated this
/// item", **not** "user last used this item" (Steam doesn't record that).
/// UI must label it as "上次更新" not "上次使用".
export interface WorkshopItem {
  id: number;
  size_bytes: number;
  last_modified_ts: number;
  path: string;
}

export interface SteamLibrary {
  root: string;
  games: SteamGame[];
  total_size_bytes: number;
}

export interface SteamInventory {
  /// Where Steam was found, or null when nothing was. When null, the empty-
  /// state UI shows `candidates_checked` so the user knows where we looked.
  steam_root: string | null;
  candidates_checked: string[];
  libraries: SteamLibrary[];
}
