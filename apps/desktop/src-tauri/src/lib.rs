mod advisor_settings;

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use advisor_settings::{
    load_settings, read_api_key, save_settings, validate as validate_advisor_settings,
    AdvisorSettings, AdvisorSettingsInput, WindowsCredentialStore,
};
use include_dir::{include_dir, Dir};
use pinkbin_advisor::{
    advise_with_options, test_connection_with_options, AdvisorConnectionTestResult, AdvisorContext,
    AdvisorMessage, AdvisorRequest, AdvisorResponse, AdvisorRiskLevel, Provider,
};
use pinkbin_executor::{
    execute_report, list_cleanup_history as read_cleanup_history, record_disk_observation,
    restore_quarantine_item, Action as CleanupAction, CleanupOperation, ExecutionReport, Plan,
    ProtectedPath, ProtectionPolicy, RestoreResult,
};
use pinkbin_scaffold::{
    compile_all, detect_compiled, detect_for, expand_env, load_dir, parse_toml, CompiledScaffold,
    RecycleGranularity, Risk as ScaffoldRisk, Scaffold,
};
use pinkbin_scanner::{sample_paths, scan_with_stats, Node, ScanOptions, ScanStats};
use sha2::{Digest, Sha256};

use tauri::{AppHandle, Emitter, Manager, State};

// Compile-time embed of repo-root scaffolds/. Used as the lowest-priority
// fallback in load_all_scaffolds so a portable raw exe (no resource_dir,
// arbitrary cwd) still ships with all packaged scaffolds.
static EMBEDDED_SCAFFOLDS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../../scaffolds");

const APP_IDENTIFIER: &str = "io.github.qinshu1109.disklens";
const LEGACY_APP_IDENTIFIER: &str = "dev.pinkbin.app";
const LEGACY_MIGRATION_MARKER: &str = ".legacy-pinkbin-data-migrated";
const LEGACY_NON_SECRET_FILES: [&str; 3] =
    ["advisor-settings.json", "chat-sessions.json", "undo.jsonl"];

fn migrate_legacy_app_data(legacy_dir: &Path, current_dir: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(current_dir)?;
    let marker = current_dir.join(LEGACY_MIGRATION_MARKER);
    if marker.exists() {
        return Ok(());
    }

    if legacy_dir.is_dir() {
        for file_name in LEGACY_NON_SECRET_FILES {
            let source = legacy_dir.join(file_name);
            let destination = current_dir.join(file_name);
            if source.is_file() && !destination.exists() {
                fs::copy(source, destination)?;
            }
        }
    }

    fs::write(
        marker,
        b"version=1; copied=settings,chats,history; credentials=not-migrated; quarantine=not-moved\n",
    )?;
    Ok(())
}

#[derive(serde::Serialize, Clone)]
struct ScanProgressEvent {
    files_seen: u64,
    bytes_seen: u64,
    current_path: String,
    total_items: Option<u64>,
    phase: String,
}

struct AppState {
    scaffolds: Mutex<Vec<Scaffold>>,
    advisor: Mutex<Option<Provider>>,
    advisor_cancellations: Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
    ai_risk_cache: Mutex<HashMap<String, CachedAiRisk>>,
    cleanup_previews: Mutex<HashMap<String, CleanupPreview>>,
    scan_cancel: Mutex<Option<Arc<AtomicBool>>>,
    scan_index: Mutex<Option<Arc<ScanIndex>>>,
    protection: ProtectionPolicy,
    advisor_settings_path: PathBuf,
    quarantine_root: PathBuf,
    undo_log: PathBuf,
    chat_sessions_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum CleanupBasis {
    VerifiedScaffold,
    LocalSafeRule,
    UserSelected,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct CleanupCandidateInput {
    path: String,
    basis: CleanupBasis,
    selection_root: String,
}

#[derive(Debug, Clone, serde::Serialize)]
struct CleanupPreviewItem {
    path: String,
    kind: EntryKind,
    size: u64,
    risk_assessment: RiskAssessment,
    basis: CleanupBasis,
    evidence_hash: String,
    #[serde(skip_serializing)]
    selection_root: String,
}

#[derive(Debug, Clone, serde::Serialize)]
struct CleanupPreview {
    preview_id: String,
    action: CleanupAction,
    items: Vec<CleanupPreviewItem>,
    total_processed_bytes: u64,
    created_at: String,
}

#[derive(Debug, serde::Serialize)]
struct CleanupExecutionResult {
    report: ExecutionReport,
    processed_bytes: u64,
    actual_free_space_change: Option<i64>,
    action: CleanupAction,
}

#[derive(Debug, Clone)]
struct CachedAiRisk {
    assessment: RiskAssessment,
    evidence_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ChatRole {
    User,
    Assistant,
    SystemStatus,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ChatMessage {
    id: String,
    role: ChatRole,
    content: String,
    created_at: i64,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    evidence_hash: Option<String>,
    #[serde(default)]
    structured_output: Option<bool>,
    #[serde(default)]
    advisor_response: Option<AdvisorResponse>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ChatSession {
    path: String,
    #[serde(default)]
    context_paths: Vec<String>,
    #[serde(default)]
    messages: Vec<ChatMessage>,
    #[serde(default)]
    draft: String,
    #[serde(default)]
    loading: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    active_request_id: Option<String>,
    #[serde(default)]
    last_evidence_hash: Option<String>,
    updated_at: i64,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct ChatSessionStore {
    version: u32,
    #[serde(default)]
    sessions: Vec<ChatSession>,
}

impl Default for ChatSessionStore {
    fn default() -> Self {
        Self {
            version: 1,
            sessions: Vec::new(),
        }
    }
}

fn read_chat_store(path: &Path) -> Result<ChatSessionStore, String> {
    if !path.exists() {
        return Ok(ChatSessionStore::default());
    }
    let store: ChatSessionStore = serde_json::from_slice(
        &fs::read(path).map_err(|error| format!("读取对话历史失败：{error}"))?,
    )
    .map_err(|error| format!("解析对话历史失败：{error}"))?;
    if store.version != 1 {
        return Err(format!("不支持的对话历史版本：{}", store.version));
    }
    Ok(store)
}

fn atomic_write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);

    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let source: Vec<u16> = temporary
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let moved = unsafe {
            MoveFileExW(
                source.as_ptr(),
                target.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if moved == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    #[cfg(not(windows))]
    fs::rename(&temporary, path).map_err(|error| error.to_string())?;
    Ok(())
}

fn sanitize_chat_session(session: &mut ChatSession, secret: Option<&str>) {
    let Some(secret) = secret.filter(|secret| !secret.is_empty()) else {
        return;
    };
    session.draft = session.draft.replace(secret, "[REDACTED]");
    if let Some(error) = &mut session.error {
        *error = error.replace(secret, "[REDACTED]");
    }
    for message in &mut session.messages {
        message.content = message.content.replace(secret, "[REDACTED]");
    }
}

fn persist_chat_session(
    path: &Path,
    mut session: ChatSession,
    secret: Option<&str>,
) -> Result<(), String> {
    sanitize_chat_session(&mut session, secret);
    if session.messages.len() > 50 {
        session.messages = session.messages.split_off(session.messages.len() - 50);
    }
    let mut store = read_chat_store(path)?;
    let key = index_path_key(Path::new(&session.path));
    store
        .sessions
        .retain(|existing| index_path_key(Path::new(&existing.path)) != key);
    store.sessions.push(session);
    store
        .sessions
        .sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    store.sessions.truncate(50);
    atomic_write_json(path, &store)
}

fn load_chat_sessions_file(path: &Path) -> Result<Vec<ChatSession>, String> {
    let mut store = read_chat_store(path)?;
    let mut changed = false;
    for session in &mut store.sessions {
        if session.loading || session.active_request_id.is_some() {
            session.loading = false;
            session.active_request_id = None;
            session.error = Some("上次 AI 请求已中断".into());
            session.messages.push(ChatMessage {
                id: format!("interrupted-{}", session.updated_at),
                role: ChatRole::SystemStatus,
                content: "上次 AI 请求已中断".into(),
                created_at: session.updated_at,
                request_id: None,
                evidence_hash: session.last_evidence_hash.clone(),
                structured_output: None,
                advisor_response: None,
            });
            if session.messages.len() > 50 {
                session.messages = session.messages.split_off(session.messages.len() - 50);
            }
            changed = true;
        }
    }
    if changed {
        atomic_write_json(path, &store)?;
    }
    Ok(store.sessions)
}

#[tauri::command]
fn load_chat_sessions(state: State<'_, AppState>) -> Result<Vec<ChatSession>, String> {
    load_chat_sessions_file(&state.chat_sessions_path)
}

#[tauri::command]
fn save_chat_session(state: State<'_, AppState>, session: ChatSession) -> Result<(), String> {
    let secret = read_api_key(&WindowsCredentialStore).ok();
    persist_chat_session(&state.chat_sessions_path, session, secret.as_deref())
}

#[tauri::command]
fn clear_chat_session(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let mut store = read_chat_store(&state.chat_sessions_path)?;
    let key = index_path_key(Path::new(&path));
    store
        .sessions
        .retain(|session| index_path_key(Path::new(&session.path)) != key);
    atomic_write_json(&state.chat_sessions_path, &store)
}

fn desktop_protection_policy() -> ProtectionPolicy {
    let mut rules = Vec::new();
    let mut add_env = |name: &str, descendants: bool, reason: &str| {
        if let Some(path) = std::env::var_os(name).filter(|value| !value.is_empty()) {
            let rule = if descendants {
                ProtectedPath::subtree(PathBuf::from(path), reason)
            } else {
                ProtectedPath::exact(PathBuf::from(path), reason)
            };
            rules.push(rule);
        }
    };

    add_env("SystemRoot", true, "Windows 系统目录");
    add_env("ProgramFiles", true, "应用安装目录");
    add_env("ProgramFiles(x86)", true, "32 位应用安装目录");
    add_env("ProgramData", true, "系统级应用数据目录");
    add_env("USERPROFILE", false, "当前用户根目录");

    if let Some(system_drive) = std::env::var_os("SystemDrive") {
        let drive = PathBuf::from(system_drive);
        rules.push(ProtectedPath::exact(
            drive.join("Users"),
            "Windows 用户数据根目录",
        ));
        rules.push(ProtectedPath::subtree(
            drive.join("System Volume Information"),
            "系统卷信息目录",
        ));
        rules.push(ProtectedPath::subtree(
            drive.join("$Recycle.Bin"),
            "Windows 回收站目录",
        ));
    }

    if let Some(app_data) = std::env::var_os("APPDATA") {
        rules.push(ProtectedPath::subtree(
            PathBuf::from(app_data).join("Microsoft/Windows/Start Menu/Programs/Startup"),
            "当前用户启动目录",
        ));
    }
    if let Some(program_data) = std::env::var_os("ProgramData") {
        rules.push(ProtectedPath::subtree(
            PathBuf::from(program_data).join("Microsoft/Windows/Start Menu/Programs/Startup"),
            "系统启动目录",
        ));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(parent) = executable.parent() {
            rules.push(ProtectedPath::subtree(parent, "DiskLens 安装目录"));
        }
    }
    if let Some(repository) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3) {
        rules.push(ProtectedPath::subtree(repository, "DiskLens 源码仓库"));
    }

    ProtectionPolicy::new(rules)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum EntryKind {
    Directory,
    File,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum EntrySortField {
    Name,
    Size,
    Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct EntrySort {
    field: EntrySortField,
    direction: SortDirection,
}

impl Default for EntrySort {
    fn default() -> Self {
        Self {
            field: EntrySortField::Name,
            direction: SortDirection::Asc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum RiskLevel {
    Safe,
    Low,
    Medium,
    High,
    Protected,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum RiskSource {
    ProtectionPolicy,
    VerifiedScaffold,
    LocalHeuristic,
    AiAdvice,
    Unknown,
}

#[derive(Debug, Clone, serde::Serialize)]
struct RiskAssessment {
    level: RiskLevel,
    source: RiskSource,
    reason: String,
    confidence: String,
    analyzed_at: Option<String>,
    evidence_hash: Option<String>,
    stale: bool,
}

impl Default for RiskAssessment {
    fn default() -> Self {
        Self {
            level: RiskLevel::Unknown,
            source: RiskSource::Unknown,
            reason: "尚无确定性证据".into(),
            confidence: "low".into(),
            analyzed_at: None,
            evidence_hash: None,
            stale: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum CleanupScope {
    Whole,
    SpecificItems,
    Blocked,
}

#[derive(Debug, Clone, serde::Serialize)]
struct EntrySummary {
    kind: EntryKind,
    name: String,
    path: String,
    size: u64,
    file_count: u64,
    child_count: usize,
    top_extensions: Vec<pinkbin_scanner::ExtShare>,
    scaffold_id: Option<String>,
    modified_time: Option<u64>,
    related_application: Option<String>,
    protected: bool,
    protection_reason: Option<String>,
    extension: Option<String>,
    risk_assessment: RiskAssessment,
    cleanup_scope: CleanupScope,
    evidence_hash: Option<String>,
    error: Option<String>,
}

impl EntrySummary {
    fn from_node(node: &Node) -> Self {
        Self {
            kind: if node.is_dir {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            name: node.name.clone(),
            path: node.path.clone(),
            size: node.size,
            file_count: node.file_count,
            child_count: node.children.iter().filter(|child| child.is_dir).count(),
            top_extensions: node.top_extensions.clone(),
            scaffold_id: node.scaffold_id.clone(),
            modified_time: None,
            related_application: node.scaffold_id.clone(),
            protected: false,
            protection_reason: None,
            extension: (!node.is_dir)
                .then(|| Path::new(&node.path).extension())
                .flatten()
                .map(|extension| extension.to_string_lossy().to_ascii_lowercase()),
            risk_assessment: RiskAssessment::default(),
            cleanup_scope: CleanupScope::SpecificItems,
            evidence_hash: None,
            error: None,
        }
    }

    fn unknown(path: PathBuf, error: impl Into<String>) -> Self {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Self {
            kind: EntryKind::Unknown,
            name,
            path: path.to_string_lossy().into_owned(),
            size: 0,
            file_count: 0,
            child_count: 0,
            top_extensions: Vec::new(),
            scaffold_id: None,
            modified_time: None,
            related_application: None,
            protected: false,
            protection_reason: None,
            extension: None,
            risk_assessment: RiskAssessment::default(),
            cleanup_scope: CleanupScope::Blocked,
            evidence_hash: None,
            error: Some(error.into()),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
struct EntryPage {
    items: Vec<EntrySummary>,
    total: usize,
    offset: usize,
    limit: usize,
    page_error: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct ScanResult {
    root: EntrySummary,
    page: EntryPage,
}

#[derive(Debug, Clone)]
struct ScanIndex {
    root: EntrySummary,
    children_by_parent: HashMap<String, Vec<EntrySummary>>,
    directory_by_path: HashMap<String, EntrySummary>,
}

fn scan_index_snapshot(holder: &Mutex<Option<Arc<ScanIndex>>>) -> Option<Arc<ScanIndex>> {
    holder.lock().unwrap().clone()
}

fn index_path_key(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('/', "\\");
    if cfg!(windows) {
        normalized.to_ascii_lowercase()
    } else {
        normalized
    }
}

fn modified_time_seconds(metadata: &fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

fn risk(
    level: RiskLevel,
    source: RiskSource,
    reason: impl Into<String>,
    confidence: &str,
) -> RiskAssessment {
    RiskAssessment {
        level,
        source,
        reason: reason.into(),
        confidence: confidence.into(),
        analyzed_at: None,
        evidence_hash: None,
        stale: false,
    }
}

fn assess_deterministic_risk(
    path: &Path,
    scaffold: Option<&Scaffold>,
    protection: &ProtectionPolicy,
) -> (RiskAssessment, CleanupScope) {
    if let Some(reason) = protection.protection_reason(path) {
        return (
            risk(
                RiskLevel::Protected,
                RiskSource::ProtectionPolicy,
                reason,
                "high",
            ),
            CleanupScope::Blocked,
        );
    }

    if let Some(scaffold) = scaffold {
        let level = match scaffold.risk {
            ScaffoldRisk::Low => RiskLevel::Low,
            ScaffoldRisk::Medium => RiskLevel::Medium,
            ScaffoldRisk::High => RiskLevel::High,
        };
        return (
            risk(
                level,
                RiskSource::VerifiedScaffold,
                format!("已验证的 {} 清理规则", scaffold.name),
                "high",
            ),
            CleanupScope::SpecificItems,
        );
    }

    let is_current_temp = ["TEMP", "TMP"].iter().any(|name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .is_some_and(|temp| index_path_key(&temp) == index_path_key(path))
    });
    if is_current_temp {
        return (
            risk(
                RiskLevel::Safe,
                RiskSource::LocalHeuristic,
                "当前 Windows 用户临时目录",
                "high",
            ),
            CleanupScope::Whole,
        );
    }

    let normalized = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let components: Vec<_> = normalized
        .split('\\')
        .filter(|component| !component.is_empty())
        .collect();
    let is_user_content = components.iter().any(|component| {
        matches!(
            *component,
            "documents" | "pictures" | "desktop" | "music" | "videos" | "downloads" | "onedrive"
        )
    });
    if is_user_content {
        return (
            risk(
                RiskLevel::High,
                RiskSource::LocalHeuristic,
                "用户内容目录，不允许整体清理",
                "high",
            ),
            CleanupScope::Blocked,
        );
    }

    let basename = components.last().copied().unwrap_or_default();
    if matches!(
        basename,
        "windows" | "program files" | "program files (x86)" | "programdata" | "users"
    ) {
        return (
            risk(
                RiskLevel::High,
                RiskSource::LocalHeuristic,
                "路径名称似系统目录，但不在当前系统保护根内",
                "medium",
            ),
            CleanupScope::SpecificItems,
        );
    }

    if matches!(
        basename,
        "temp" | "tmp" | "cache" | "caches" | "logs" | "log" | "crashdumps" | "crashes"
    ) {
        return (
            risk(
                RiskLevel::Low,
                RiskSource::LocalHeuristic,
                "命中常见可再生目录名，仍需检查具体项",
                "medium",
            ),
            CleanupScope::SpecificItems,
        );
    }

    (
        risk(
            RiskLevel::Medium,
            RiskSource::Unknown,
            "未匹配确定性规则，默认按中风险复核",
            "low",
        ),
        CleanupScope::SpecificItems,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceCompleteness {
    Complete,
    Partial,
}

#[derive(Debug, Clone, serde::Serialize)]
struct ProtectionStatus {
    protected: bool,
    reason: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct DirectoryEvidence {
    path: String,
    directory_name: String,
    size: u64,
    file_count: u64,
    child_count: usize,
    modified_time: Option<u64>,
    top_extensions: Vec<pinkbin_scanner::ExtShare>,
    sample_paths: Vec<String>,
    sibling_directory_names: Vec<String>,
    parent_directory: Option<String>,
    related_application: Option<String>,
    scaffold_hint: Option<String>,
    protection: ProtectionStatus,
    deterministic_risk: RiskAssessment,
    evidence_hash: String,
    completeness: EvidenceCompleteness,
    warnings: Vec<String>,
}

fn redact_user_profile(value: &str) -> String {
    let Some(profile) = std::env::var_os("USERPROFILE") else {
        return value.to_string();
    };
    let profile = profile.to_string_lossy();
    let value_key = value.replace('/', "\\").to_lowercase();
    let profile_key = profile.replace('/', "\\").to_lowercase();
    if value_key == profile_key {
        return "%USERPROFILE%".into();
    }
    if value_key.starts_with(&format!("{profile_key}\\")) {
        return format!("%USERPROFILE%{}", &value[profile.len()..]);
    }
    value.to_string()
}

fn partial_directory_summary(path: &Path, warnings: &mut Vec<String>) -> EntrySummary {
    let mut size = 0_u64;
    let mut file_count = 0_u64;
    let mut child_count = 0_usize;
    let mut extension_bytes: HashMap<String, (u64, u64)> = HashMap::new();
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        warnings.push(format!("读取子项失败：{error}"));
                        continue;
                    }
                };
                match entry.metadata() {
                    Ok(metadata) if metadata.is_dir() => child_count += 1,
                    Ok(metadata) if metadata.is_file() => {
                        size = size.saturating_add(metadata.len());
                        file_count = file_count.saturating_add(1);
                        let extension = entry
                            .path()
                            .extension()
                            .map(|value| value.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_default();
                        let aggregate = extension_bytes.entry(extension).or_insert((0, 0));
                        aggregate.0 = aggregate.0.saturating_add(metadata.len());
                        aggregate.1 = aggregate.1.saturating_add(1);
                    }
                    Ok(_) => warnings.push(format!(
                        "忽略不支持的文件系统项：{}",
                        entry.path().display()
                    )),
                    Err(error) => warnings.push(format!(
                        "读取元数据失败：{} ({error})",
                        entry.path().display()
                    )),
                }
            }
        }
        Err(error) => warnings.push(format!("读取目录失败：{error}")),
    }
    let mut top_extensions: Vec<_> = extension_bytes
        .into_iter()
        .map(|(ext, (bytes, count))| pinkbin_scanner::ExtShare { ext, bytes, count })
        .collect();
    top_extensions.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| left.ext.cmp(&right.ext))
    });
    top_extensions.truncate(8);

    EntrySummary {
        kind: EntryKind::Directory,
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        path: path.to_string_lossy().into_owned(),
        size,
        file_count,
        child_count,
        top_extensions,
        scaffold_id: None,
        modified_time: fs::metadata(path)
            .ok()
            .as_ref()
            .and_then(modified_time_seconds),
        related_application: None,
        protected: false,
        protection_reason: None,
        extension: None,
        risk_assessment: RiskAssessment::default(),
        cleanup_scope: CleanupScope::SpecificItems,
        evidence_hash: None,
        error: None,
    }
}

fn build_directory_evidence_impl(
    path: &Path,
    index: Option<&ScanIndex>,
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
    redact_username: bool,
) -> Result<DirectoryEvidence, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("路径无法读取：{error}"))?;
    if !metadata.is_dir() {
        return Err("只能为单个目录建立证据".into());
    }

    let mut warnings = Vec::new();
    let (summary, completeness) = match index.and_then(|index| index.summary(path)) {
        Some(summary) => (summary.clone(), EvidenceCompleteness::Complete),
        None => {
            warnings.push("目录不在当前扫描索引中，容量与数量仅包含直接子项".into());
            (
                partial_directory_summary(path, &mut warnings),
                EvidenceCompleteness::Partial,
            )
        }
    };

    let scaffold_id = detect_for(scaffolds, path);
    let scaffold = scaffold_id
        .as_deref()
        .and_then(|id| scaffolds.iter().find(|scaffold| scaffold.id == id));
    let (deterministic_risk, _) = assess_deterministic_risk(path, scaffold, protection);
    let protection_reason = protection.protection_reason(path);

    let mut samples = sample_paths(path, 20);
    samples.sort_by_key(|sample| sample.to_lowercase());
    let parent_directory = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned());
    let mut sibling_directory_names = Vec::new();
    if let Some(parent) = path.parent() {
        match fs::read_dir(parent) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    if entry.path() != path && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        sibling_directory_names
                            .push(entry.file_name().to_string_lossy().into_owned());
                    }
                }
            }
            Err(error) => warnings.push(format!("无法读取同级目录：{error}")),
        }
    }
    sibling_directory_names.sort_by_key(|name| name.to_lowercase());
    sibling_directory_names.truncate(20);

    let mut evidence = DirectoryEvidence {
        path: path.to_string_lossy().into_owned(),
        directory_name: summary.name,
        size: summary.size,
        file_count: summary.file_count,
        child_count: summary.child_count,
        modified_time: modified_time_seconds(&metadata),
        top_extensions: summary.top_extensions,
        sample_paths: samples,
        sibling_directory_names,
        parent_directory,
        related_application: scaffold.map(|scaffold| scaffold.name.clone()),
        scaffold_hint: scaffold_id,
        protection: ProtectionStatus {
            protected: protection_reason.is_some(),
            reason: protection_reason,
        },
        deterministic_risk,
        evidence_hash: String::new(),
        completeness,
        warnings,
    };
    let serialized = serde_json::to_vec(&evidence).map_err(|error| error.to_string())?;
    let evidence_hash = Sha256::digest(serialized)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence.evidence_hash.clone_from(&evidence_hash);
    evidence.deterministic_risk.evidence_hash = Some(evidence_hash);

    if redact_username {
        evidence.path = redact_user_profile(&evidence.path);
        evidence.sample_paths = evidence
            .sample_paths
            .iter()
            .map(|sample| redact_user_profile(sample))
            .collect();
        evidence.parent_directory = evidence
            .parent_directory
            .as_deref()
            .map(redact_user_profile);
        if let Ok(username) = std::env::var("USERNAME") {
            for sibling in &mut evidence.sibling_directory_names {
                if sibling.eq_ignore_ascii_case(&username) {
                    *sibling = "%USERNAME%".into();
                }
            }
        }
    }
    Ok(evidence)
}

fn normalize_advisor_context_paths(
    primary: &str,
    selected: Vec<String>,
) -> Result<Vec<PathBuf>, String> {
    let primary_key = index_path_key(Path::new(primary));
    let mut unique = HashMap::<String, PathBuf>::new();
    let mut order = Vec::new();
    for value in selected {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let path = PathBuf::from(value);
        if !path.is_absolute() {
            return Err(format!("AI 上下文必须是绝对路径：{value}"));
        }
        let key = index_path_key(&path);
        if key == primary_key || unique.contains_key(&key) {
            continue;
        }
        unique.insert(key.clone(), path.clone());
        order.push(key);
    }
    if order.len() > 20 {
        return Err("一次最多选择 20 个附加上下文路径".into());
    }
    Ok(order
        .into_iter()
        .filter_map(|key| unique.remove(&key))
        .collect())
}

fn build_advisor_context_impl(
    path: &Path,
    index: Option<&ScanIndex>,
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
    redact_username: bool,
) -> Result<AdvisorContext, String> {
    let metadata = fs::metadata(path).map_err(|error| format!("上下文路径无法读取：{error}"))?;
    if metadata.is_dir() {
        let evidence =
            build_directory_evidence_impl(path, index, scaffolds, protection, redact_username)?;
        let size = evidence.size;
        return Ok(AdvisorContext {
            path: evidence.path,
            kind: "directory".into(),
            size_bytes: size,
            file_count: evidence.file_count,
            child_count: evidence.child_count,
            modified_time: evidence.modified_time,
            top_extensions: evidence
                .top_extensions
                .into_iter()
                .map(|item| pinkbin_advisor::ExtShare {
                    ext: item.ext,
                    share: if size == 0 {
                        0.0
                    } else {
                        item.bytes as f32 / size as f32
                    },
                })
                .collect(),
            sample_paths: evidence.sample_paths,
            related_application: evidence.related_application,
            protected: evidence.protection.protected,
            deterministic_risk: risk_level_name(evidence.deterministic_risk.level).into(),
            evidence_hash: evidence.evidence_hash,
        });
    }
    if !metadata.is_file() {
        return Err("AI 上下文只支持文件或目录".into());
    }

    let scaffold_id = detect_for(scaffolds, path);
    let scaffold = scaffold_id
        .as_deref()
        .and_then(|id| scaffolds.iter().find(|scaffold| scaffold.id == id));
    let (risk, _) = assess_deterministic_risk(path, scaffold, protection);
    let protected = protection.protection_reason(path).is_some();
    let extension = path
        .extension()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut context = AdvisorContext {
        path: path.to_string_lossy().into_owned(),
        kind: "file".into(),
        size_bytes: metadata.len(),
        file_count: 1,
        child_count: 0,
        modified_time: modified_time_seconds(&metadata),
        top_extensions: vec![pinkbin_advisor::ExtShare {
            ext: extension,
            share: 1.0,
        }],
        sample_paths: Vec::new(),
        related_application: scaffold.map(|item| item.name.clone()),
        protected,
        deterministic_risk: risk_level_name(risk.level).into(),
        evidence_hash: String::new(),
    };
    let serialized = serde_json::to_vec(&context).map_err(|error| error.to_string())?;
    context.evidence_hash = Sha256::digest(serialized)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if redact_username {
        context.path = redact_user_profile(&context.path);
    }
    Ok(context)
}

fn ensure_context_evidence_current(
    expected: &[AdvisorContext],
    current: &[AdvisorContext],
) -> Result<(), String> {
    if expected.len() == current.len()
        && expected
            .iter()
            .zip(current)
            .all(|(left, right)| left.evidence_hash == right.evidence_hash)
    {
        Ok(())
    } else {
        Err("上下文证据已变化，本次 AI 结果已丢弃，请重试".into())
    }
}

impl ScanIndex {
    fn from_node(root: Node) -> Self {
        fn visit(
            node: Node,
            parent: Option<&str>,
            children_by_parent: &mut HashMap<String, Vec<EntrySummary>>,
            directory_by_path: &mut HashMap<String, EntrySummary>,
        ) -> EntrySummary {
            let summary = EntrySummary::from_node(&node);
            directory_by_path.insert(index_path_key(Path::new(&summary.path)), summary.clone());
            if let Some(parent) = parent {
                children_by_parent
                    .entry(index_path_key(Path::new(parent)))
                    .or_default()
                    .push(summary.clone());
            }
            for child in node.children.into_iter().filter(|child| child.is_dir) {
                visit(
                    child,
                    Some(&summary.path),
                    children_by_parent,
                    directory_by_path,
                );
            }
            summary
        }

        let mut children_by_parent = HashMap::new();
        let mut directory_by_path = HashMap::new();
        let root = visit(root, None, &mut children_by_parent, &mut directory_by_path);
        Self {
            root,
            children_by_parent,
            directory_by_path,
        }
    }

    fn entries(
        &self,
        parent_path: &Path,
        query: &str,
        include_files: bool,
        offset: usize,
        limit: usize,
        sort: EntrySort,
    ) -> Result<EntryPage, String> {
        let parent_key = index_path_key(parent_path);
        if !self.directory_by_path.contains_key(&parent_key) {
            return Err(format!(
                "path is outside the active scan index: {}",
                parent_path.display()
            ));
        }

        let query = query.trim().to_lowercase();
        let mut items = self
            .children_by_parent
            .get(&parent_key)
            .cloned()
            .unwrap_or_default();
        let mut page_error = None;

        if include_files {
            match fs::read_dir(parent_path) {
                Ok(entries) => {
                    for entry in entries {
                        let entry = match entry {
                            Ok(entry) => entry,
                            Err(error) => {
                                items.push(EntrySummary::unknown(
                                    parent_path.join("无法读取的项目"),
                                    error.to_string(),
                                ));
                                continue;
                            }
                        };
                        let path = entry.path();
                        let file_type = match entry.file_type() {
                            Ok(file_type) => file_type,
                            Err(error) => {
                                items.push(EntrySummary::unknown(path, error.to_string()));
                                continue;
                            }
                        };
                        if file_type.is_dir() {
                            continue;
                        }
                        if !file_type.is_file() {
                            items.push(EntrySummary::unknown(path, "不支持的文件系统项类型"));
                            continue;
                        }
                        match entry.metadata() {
                            Ok(metadata) => items.push(EntrySummary {
                                kind: EntryKind::File,
                                name: entry.file_name().to_string_lossy().into_owned(),
                                path: path.to_string_lossy().into_owned(),
                                size: metadata.len(),
                                file_count: 1,
                                child_count: 0,
                                top_extensions: Vec::new(),
                                scaffold_id: None,
                                modified_time: None,
                                related_application: None,
                                protected: false,
                                protection_reason: None,
                                extension: path.extension().map(|extension| {
                                    extension.to_string_lossy().to_ascii_lowercase()
                                }),
                                risk_assessment: RiskAssessment::default(),
                                cleanup_scope: CleanupScope::SpecificItems,
                                evidence_hash: None,
                                error: None,
                            }),
                            Err(error) => {
                                items.push(EntrySummary::unknown(path, error.to_string()))
                            }
                        }
                    }
                }
                Err(error) => page_error = Some(error.to_string()),
            }
        }

        if !query.is_empty() {
            items.retain(|item| {
                item.name.to_lowercase().contains(&query)
                    || item.path.to_lowercase().contains(&query)
            });
        }

        items.sort_by(|left, right| {
            let ordering = match sort.field {
                EntrySortField::Name => left.name.to_lowercase().cmp(&right.name.to_lowercase()),
                EntrySortField::Size => left.size.cmp(&right.size),
                EntrySortField::Type => {
                    let rank = |kind| match kind {
                        EntryKind::Directory => 0,
                        EntryKind::File => 1,
                        EntryKind::Unknown => 2,
                    };
                    rank(left.kind).cmp(&rank(right.kind))
                }
            };
            let ordering = if sort.direction == SortDirection::Desc {
                ordering.reverse()
            } else {
                ordering
            };
            ordering.then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
        });
        let total = items.len();
        let limit = limit.clamp(1, 200);
        let mut items: Vec<_> = items.into_iter().skip(offset).take(limit).collect();
        for item in &mut items {
            match fs::metadata(&item.path) {
                Ok(metadata) => item.modified_time = modified_time_seconds(&metadata),
                Err(error) => {
                    if item.error.is_none() {
                        item.error = Some(error.to_string());
                    }
                }
            }
        }
        Ok(EntryPage {
            items,
            total,
            offset,
            limit,
            page_error,
        })
    }

    fn summary(&self, path: &Path) -> Option<&EntrySummary> {
        self.directory_by_path.get(&index_path_key(path))
    }

    fn initial_result(&self) -> Result<ScanResult, String> {
        let mut root = self.root.clone();
        if let Ok(metadata) = fs::metadata(&root.path) {
            root.modified_time = modified_time_seconds(&metadata);
        }
        Ok(ScanResult {
            root,
            page: self.entries(
                Path::new(&self.root.path),
                "",
                true,
                0,
                200,
                EntrySort::default(),
            )?,
        })
    }
}

fn request_scan_cancel(slot: &Mutex<Option<Arc<AtomicBool>>>) -> bool {
    let active = slot.lock().unwrap();
    if let Some(token) = active.as_ref() {
        token.store(true, Ordering::SeqCst);
        true
    } else {
        false
    }
}

#[tauri::command]
fn cancel_scan(state: State<'_, AppState>) -> bool {
    request_scan_cancel(&state.scan_cancel)
}

#[tauri::command]
async fn scan_path(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<ScanResult, String> {
    let p = PathBuf::from(&path);
    let app_for_progress = app.clone();
    let app_for_stats = app.clone();
    let cmd_t0 = std::time::Instant::now();
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut active = state.scan_cancel.lock().unwrap();
        if let Some(previous) = active.replace(cancelled.clone()) {
            previous.store(true, Ordering::SeqCst);
        }
    }
    let cancelled_for_scan = cancelled.clone();

    let scaffolds = state.scaffolds.lock().unwrap().clone();

    let result = tokio::task::spawn_blocking(move || {
        scan_with_stats(
            p,
            ScanOptions {
                keep_files_per_dir: Some(0),
                cancelled: Some(cancelled_for_scan),
                ..ScanOptions::default()
            },
            |progress| {
                let _ = app_for_progress.emit(
                    "scan-progress",
                    ScanProgressEvent {
                        files_seen: progress.files_seen,
                        bytes_seen: progress.bytes_seen,
                        current_path: progress.current_path.clone(),
                        total_items: progress.total_items,
                        phase: progress.phase.clone(),
                    },
                );
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?;

    {
        let mut active = state.scan_cancel.lock().unwrap();
        if active
            .as_ref()
            .is_some_and(|token| Arc::ptr_eq(token, &cancelled))
        {
            *active = None;
        }
    }

    match result {
        Ok((node, stats)) => {
            let index = ScanIndex::from_node(node);
            let mut response = index.initial_result()?;
            let tag_t0 = std::time::Instant::now();
            let compiled = compile_all(&scaffolds);
            tag_summary(&mut response.root, &compiled, &scaffolds, &state.protection);
            tag_page(&mut response.page, &compiled, &scaffolds, &state.protection);
            let ai_risk_cache = state.ai_risk_cache.lock().unwrap().clone();
            apply_ai_risk_cache(
                &mut response.page,
                &index,
                &ai_risk_cache,
                &scaffolds,
                &state.protection,
            );
            let tag_ms = tag_t0.elapsed().as_millis() as u64;
            let cmd_ms = cmd_t0.elapsed().as_millis() as u64;
            tracing::info!(
                "scan_path: cmd_ms={} scanner_ms={} tag_ms={} overhead={}ms",
                cmd_ms,
                stats.total_ms,
                tag_ms,
                cmd_ms.saturating_sub(stats.total_ms).saturating_sub(tag_ms),
            );
            let _ = app_for_stats.emit(
                "scan-stats",
                &ScanStatsEvent::from((cmd_ms, tag_ms, &stats)),
            );
            *state.scan_index.lock().unwrap() = Some(Arc::new(index));
            Ok(response)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn tag_summary(
    summary: &mut EntrySummary,
    compiled: &[CompiledScaffold],
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
) {
    let scaffold_id = (summary.kind == EntryKind::Directory)
        .then(|| detect_compiled(compiled, Path::new(&summary.path)))
        .flatten();
    summary.scaffold_id = scaffold_id.clone();
    let scaffold = scaffold_id
        .as_deref()
        .and_then(|id| scaffolds.iter().find(|scaffold| scaffold.id == id));
    summary.related_application = scaffold.map(|scaffold| scaffold.name.clone());
    let protection_reason = protection.protection_reason(Path::new(&summary.path));
    summary.protected = protection_reason.is_some();
    summary.protection_reason = protection_reason.clone();
    let (risk_assessment, cleanup_scope) =
        assess_deterministic_risk(Path::new(&summary.path), scaffold, protection);
    summary.risk_assessment = risk_assessment;
    summary.cleanup_scope = cleanup_scope;
}

fn tag_page(
    page: &mut EntryPage,
    compiled: &[CompiledScaffold],
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
) {
    for summary in &mut page.items {
        tag_summary(summary, compiled, scaffolds, protection);
    }
}

fn apply_ai_risk_cache(
    page: &mut EntryPage,
    index: &ScanIndex,
    cache: &HashMap<String, CachedAiRisk>,
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
) {
    for summary in &mut page.items {
        if summary.kind != EntryKind::Directory
            || summary.risk_assessment.source != RiskSource::Unknown
        {
            continue;
        }
        let Some(cached) = cache.get(&index_path_key(Path::new(&summary.path))) else {
            continue;
        };
        match build_directory_evidence_impl(
            Path::new(&summary.path),
            Some(index),
            scaffolds,
            protection,
            false,
        ) {
            Ok(evidence) => {
                summary.evidence_hash = Some(evidence.evidence_hash.clone());
                let mut assessment = cached.assessment.clone();
                assessment.stale = evidence.evidence_hash != cached.evidence_hash;
                summary.risk_assessment = assessment;
            }
            Err(_) => {
                let mut assessment = cached.assessment.clone();
                assessment.stale = true;
                summary.risk_assessment = assessment;
            }
        }
    }
}

#[tauri::command]
async fn list_entries(
    state: State<'_, AppState>,
    parent_path: String,
    query: Option<String>,
    include_files: bool,
    offset: usize,
    limit: usize,
    sort: Option<EntrySort>,
) -> Result<EntryPage, String> {
    let index = scan_index_snapshot(&state.scan_index)
        .ok_or_else(|| "scan index is not ready".to_string())?;
    let scaffolds = state.scaffolds.lock().unwrap().clone();
    let protection = state.protection.clone();
    let ai_risk_cache = state.ai_risk_cache.lock().unwrap().clone();
    tokio::task::spawn_blocking(move || {
        let mut page = index.entries(
            Path::new(&parent_path),
            query.as_deref().unwrap_or_default(),
            include_files,
            offset,
            limit,
            sort.unwrap_or_default(),
        )?;
        let compiled = compile_all(&scaffolds);
        tag_page(&mut page, &compiled, &scaffolds, &protection);
        apply_ai_risk_cache(&mut page, &index, &ai_risk_cache, &scaffolds, &protection);
        Ok(page)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(serde::Serialize, Clone)]
struct ScanStatsEvent {
    mode: String,
    mft_attempted: bool,
    mft_succeeded: bool,
    mft_ms: u64,
    fallback_reason: Option<String>,
    walk_ms: u64,
    build_tree_ms: u64,
    /// Time inside `scan_with_stats` (mft_ms + walk_ms + build_tree_ms + overhead).
    scanner_total_ms: u64,
    /// Time spent tagging the initial response page on demand.
    tag_ms: u64,
    /// Time inside the `scan_path` command (scanner_total_ms + tag_ms + spawn_blocking overhead).
    cmd_total_ms: u64,
    files_seen: u64,
    bytes_seen: u64,
    dirs_in_acc: u64,
    files_retained: u64,
}

impl From<(u64, u64, &ScanStats)> for ScanStatsEvent {
    fn from((cmd_ms, tag_ms, s): (u64, u64, &ScanStats)) -> Self {
        Self {
            mode: s.mode.clone(),
            mft_attempted: s.mft_attempted,
            mft_succeeded: s.mft_succeeded,
            mft_ms: s.mft_ms,
            fallback_reason: s.fallback_reason.clone(),
            walk_ms: s.walk_ms,
            build_tree_ms: s.build_tree_ms,
            scanner_total_ms: s.total_ms,
            tag_ms,
            cmd_total_ms: cmd_ms,
            files_seen: s.files_seen,
            bytes_seen: s.bytes_seen,
            dirs_in_acc: s.dirs_in_acc,
            files_retained: s.files_retained,
        }
    }
}

#[tauri::command]
fn list_scaffolds(state: State<'_, AppState>) -> Vec<Scaffold> {
    state.scaffolds.lock().unwrap().clone()
}

#[derive(serde::Serialize, Clone)]
struct VolumeInfo {
    total_bytes: u64,
    used_bytes: u64,
    free_bytes: u64,
}

#[tauri::command]
fn volume_info(path: String) -> Result<VolumeInfo, String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let mut wide: Vec<u16> = std::ffi::OsStr::new(&path).encode_wide().collect();
        // Trim to drive root for the Win32 API.
        let root: Vec<u16> = if wide.len() >= 2 && wide[1] == b':' as u16 {
            vec![wide[0], wide[1], b'\\' as u16, 0]
        } else {
            wide.push(0);
            wide
        };
        let mut free_to_caller: u64 = 0;
        let mut total: u64 = 0;
        let mut total_free: u64 = 0;
        // SAFETY: calling documented Win32 API with valid wide-char buffers.
        let ok = unsafe {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetDiskFreeSpaceExW(
                    lpDirectoryName: *const u16,
                    lpFreeBytesAvailable: *mut u64,
                    lpTotalNumberOfBytes: *mut u64,
                    lpTotalNumberOfFreeBytes: *mut u64,
                ) -> i32;
            }
            GetDiskFreeSpaceExW(
                root.as_ptr(),
                &mut free_to_caller,
                &mut total,
                &mut total_free,
            )
        };
        if ok == 0 {
            return Err("GetDiskFreeSpaceExW failed".into());
        }
        Ok(VolumeInfo {
            total_bytes: total,
            used_bytes: total.saturating_sub(total_free),
            free_bytes: total_free,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("volume_info only implemented on Windows".into())
    }
}

#[tauri::command]
fn detect_scaffold(state: State<'_, AppState>, path: String) -> Option<String> {
    detect_for(
        &state.scaffolds.lock().unwrap(),
        std::path::Path::new(&path),
    )
}

#[derive(serde::Serialize, Clone)]
struct ScopeSize {
    scope_id: String,
    /// Bytes that would be cleaned at the current `scope_days` setting (i.e.
    /// files matching the glob AND older than retention). This is what the
    /// "X 待清理" pill in the modal renders.
    bytes: u64,
    file_count: u64,
    /// Bytes inside the scope **regardless of retention** — useful so the UI
    /// can show "你共有 12 GB 视频，0 GB 超过 90 天可清". Without this the
    /// modal can't distinguish "scope is empty" from "everything is within
    /// retention" (which used to render as a misleading "空").
    total_bytes: u64,
    total_files: u64,
}

/// Walk `root_path` and tally how many bytes / files each `[[scope]]` glob
/// True when `path`'s first `wxid_*` segment is in `allow`. Paths with no
/// `wxid_*` segment (e.g. `all_users/`, `%APPDATA%/Tencent/xwechat/log/`)
/// always pass — those are cross-account or roaming-only data that aren't
/// wxid-scoped. `None` or an empty allow-list disables the filter entirely.
fn path_passes_wxid(path: &Path, wxid_filter: Option<&[String]>) -> bool {
    let Some(allowed) = wxid_filter else {
        return true;
    };
    if allowed.is_empty() {
        return true;
    }
    for component in path.components() {
        if let Some(s) = component.as_os_str().to_str() {
            if s.starts_with("wxid_") {
                return allowed.iter().any(|w| w == s);
            }
        }
    }
    true
}

/// True when `path` has an `envs/<name>` segment whose `<name>` is in `allow`,
/// OR has no `envs/` segment at all (paths from non-env scopes pass through —
/// `pkgs/cache/foo`, `<conda-root>/python.exe`, etc.). Mirrors `path_passes_wxid`'s
/// "filter only narrows the targeted layer" semantics so a single
/// Scope filters are preserved in preview metadata for mixed scopes.
/// `None` or empty allow-list disables the filter entirely.
fn path_passes_env(path: &Path, env_filter: Option<&[String]>) -> bool {
    let Some(allowed) = env_filter else {
        return true;
    };
    if allowed.is_empty() {
        return true;
    }
    let mut comps = path.components().peekable();
    while let Some(c) = comps.next() {
        if let Some(s) = c.as_os_str().to_str() {
            if s.eq_ignore_ascii_case("envs") {
                if let Some(next) = comps.peek() {
                    if let Some(name) = next.as_os_str().to_str() {
                        return allowed.iter().any(|n| n == name);
                    }
                }
                return false;
            }
        }
    }
    true
}

/// 系统级"垃圾/卷元数据"目录名（lowercase，比较时不区分大小写）。任何 scaffold
/// 路径扫描遇到这些目录直接整树跳过——回收站里的东西是用户已经决定先放着的，
/// 把它们当成可清理 cache 是事故；System Volume Information 是 VSS / 索引快照，
/// 既不可清理也容易触发权限拒绝拖慢扫描。
const PRUNED_SYSTEM_DIRS: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    ".trash",
    ".trashes",
];

fn is_pruned_system_dir(name: &std::ffi::OsStr) -> bool {
    let Some(s) = name.to_str() else { return false };
    let lower = s.to_ascii_lowercase();
    PRUNED_SYSTEM_DIRS.iter().any(|p| *p == lower)
}

/// 本文件里所有 scaffold 侧路径扫描共用的 walker 构造器。两条策略集中在这里：
/// (a) `skip_hidden(false)`——很多 app cache 落在 dotted 目录里，必须能进；
/// (b) `process_read_dir` 在读目录时直接 prune 系统垃圾箱/卷元数据子树，
///     比"扫完再过滤路径"省一个数量级 IO，并彻底排除"glob 撞回收站"事故面。
/// scanner crate 的"主页大盘占用扫描"故意不走这里——那边用户期望看到回收站占用。
fn pinkbin_walker(root: &Path) -> jwalk::WalkDir {
    jwalk::WalkDir::new(root)
        .skip_hidden(false)
        .follow_links(false)
        .process_read_dir(|_, _, _, children| {
            children.retain(|res| {
                let Ok(entry) = res else { return true };
                if !entry.file_type.is_dir() {
                    return true;
                }
                !is_pruned_system_dir(&entry.file_name)
            });
        })
}

/// Walk `root` and return directories whose path matches `glob_set`, after
/// pruning any candidate whose ancestor is also matched. Used by directory-
/// granularity scopes (recycle the directory as one unit, not file-by-file).
///
/// **Why ancestor dedup**: globset is configured with `literal_separator(false)`
/// for backwards compat with media-bucket file scopes — meaning `*` crosses
/// `/`. A glob like `**/pkgs/*` matches both `pkgs/numpy` AND `pkgs/numpy/info`;
/// dedup keeps only the shallowest match per subtree so the recycle plan
/// touches each logical unit exactly once. `path == root` is dropped
/// unconditionally — even if a misconfigured glob hits root, recycling the
/// scan root would nuke the user's whole conda install.
fn find_matching_dirs(
    root: &Path,
    glob_set: &globset::GlobSet,
    wxid_filter: Option<&[String]>,
    env_filter: Option<&[String]>,
    older_than_days: Option<u32>,
) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for entry in pinkbin_walker(root).into_iter().flatten() {
        if !entry.file_type().is_dir() {
            continue;
        }
        let path = entry.path();
        if path == root {
            continue;
        }
        if !path_passes_wxid(&path, wxid_filter) || !path_passes_env(&path, env_filter) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if !mtime_older_than(&metadata, older_than_days) {
            continue;
        }
        let path_str = path.to_string_lossy().replace('\\', "/");
        if glob_set.is_match(&path_str) {
            candidates.push(path);
        }
    }
    candidates.sort_by_key(|p| p.as_os_str().len());
    let mut keep: Vec<PathBuf> = Vec::with_capacity(candidates.len());
    for c in candidates {
        if !keep.iter().any(|k| c.starts_with(k)) {
            keep.push(c);
        }
    }
    keep
}

/// True when `metadata.modified()` is older than `now - days * 86400s`.
/// `days = None` skips the filter. Files whose mtime can't be read pass —
/// we don't silently drop data the user expects to see because of a transient
/// OS error.
fn mtime_older_than(metadata: &std::fs::Metadata, days: Option<u32>) -> bool {
    let Some(d) = days else { return true };
    let Ok(modified) = metadata.modified() else {
        return true;
    };
    let threshold = SystemTime::now()
        .checked_sub(Duration::from_secs(d as u64 * 86_400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    modified <= threshold
}

/// in `scaffold_id` would match. Used by the Studio panel to show per-scope
/// occupancy alongside the generic "largest sub-items" view. Files matching
/// multiple scopes are counted once per matching scope (the same physical
/// bytes — overlap means cleaning either scope reclaims them).
#[tauri::command]
async fn scope_sizes(
    state: State<'_, AppState>,
    scaffold_id: String,
    root_path: String,
    scope_days: Option<HashMap<String, u32>>,
    wxid_filter: Option<Vec<String>>,
    env_filter: Option<Vec<String>>,
) -> Result<Vec<ScopeSize>, String> {
    let scaffold = state
        .scaffolds
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.id == scaffold_id)
        .cloned()
        .ok_or_else(|| format!("scaffold not found: {scaffold_id}"))?;

    // Partition scopes by granularity. File scopes share one walk; directory
    // scopes each get find_matching_dirs + per-dir size sum. Mixed-granularity
    // scaffolds walk twice but each walk only does its own work.
    struct ScopeBuild {
        id: String,
        set: globset::GlobSet,
        granularity: RecycleGranularity,
    }
    let mut builds: Vec<ScopeBuild> = Vec::with_capacity(scaffold.scopes.len());
    for sc in &scaffold.scopes {
        let pattern = expand_env(&sc.glob);
        let glob = globset::GlobBuilder::new(&pattern)
            .literal_separator(false)
            .case_insensitive(true)
            .build()
            .map_err(|e| format!("scope `{}` has invalid glob `{}`: {e}", sc.id, sc.glob))?;
        let mut b = globset::GlobSetBuilder::new();
        b.add(glob);
        builds.push(ScopeBuild {
            id: sc.id.clone(),
            set: b.build().map_err(|e| e.to_string())?,
            granularity: sc.recycle_granularity,
        });
    }

    let root = PathBuf::from(&root_path);
    let wxid_filter_owned = wxid_filter;
    let env_filter_owned = env_filter;
    let scope_days_owned = scope_days;
    tokio::task::spawn_blocking(move || -> Vec<ScopeSize> {
        let mut results: Vec<ScopeSize> = Vec::with_capacity(builds.len());
        let file_indices: Vec<usize> = builds
            .iter()
            .enumerate()
            .filter(|(_, b)| b.granularity == RecycleGranularity::File)
            .map(|(i, _)| i)
            .collect();
        let dir_indices: Vec<usize> = builds
            .iter()
            .enumerate()
            .filter(|(_, b)| b.granularity == RecycleGranularity::Directory)
            .map(|(i, _)| i)
            .collect();

        // ── File scopes: single walk, tally per-file across all file scopes.
        // Track BOTH "eligible at the requested retention" (`tally`) and
        // "total in scope ignoring retention" (`total`) — UI uses the gap to
        // explain "X GB total · 0 GB older than 90d will be cleaned" instead
        // of the previous misleading "空".
        let mut tally: Vec<(u64, u64)> = vec![(0, 0); builds.len()];
        let mut total: Vec<(u64, u64)> = vec![(0, 0); builds.len()];
        if !file_indices.is_empty() {
            for entry in pinkbin_walker(&root).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let metadata = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if !path_passes_wxid(&path, wxid_filter_owned.as_deref())
                    || !path_passes_env(&path, env_filter_owned.as_deref())
                {
                    continue;
                }
                let path_str = path.to_string_lossy().replace('\\', "/");
                let size = metadata.len();
                for &i in &file_indices {
                    let b = &builds[i];
                    if !b.set.is_match(&path_str) {
                        continue;
                    }
                    total[i].0 = total[i].0.saturating_add(size);
                    total[i].1 = total[i].1.saturating_add(1);
                    let days = scope_days_owned
                        .as_ref()
                        .and_then(|m| m.get(&b.id).copied());
                    if !mtime_older_than(&metadata, days) {
                        continue;
                    }
                    tally[i].0 = tally[i].0.saturating_add(size);
                    tally[i].1 = tally[i].1.saturating_add(1);
                }
            }
        }

        // ── Directory scopes: each gets its own dir walk + size sum.
        for &i in &dir_indices {
            let b = &builds[i];
            // Total: dirs matching the glob ignoring retention.
            let total_dirs = find_matching_dirs(
                &root,
                &b.set,
                wxid_filter_owned.as_deref(),
                env_filter_owned.as_deref(),
                None,
            );
            let mut t_bytes: u64 = 0;
            for d in &total_dirs {
                t_bytes = t_bytes.saturating_add(dir_size_excluding(d, &[]));
            }
            total[i] = (t_bytes, total_dirs.len() as u64);
            // Eligible: same but with retention applied.
            let days = scope_days_owned
                .as_ref()
                .and_then(|m| m.get(&b.id).copied());
            let dirs = find_matching_dirs(
                &root,
                &b.set,
                wxid_filter_owned.as_deref(),
                env_filter_owned.as_deref(),
                days,
            );
            let mut bytes: u64 = 0;
            let mut count: u64 = 0;
            for d in &dirs {
                bytes = bytes.saturating_add(dir_size_excluding(d, &[]));
                count = count.saturating_add(1);
            }
            tally[i] = (bytes, count);
        }

        // Build output preserving builds order.
        for (i, b) in builds.into_iter().enumerate() {
            results.push(ScopeSize {
                scope_id: b.id,
                bytes: tally[i].0,
                file_count: tally[i].1,
                total_bytes: total[i].0,
                total_files: total[i].1,
            });
        }
        results
    })
    .await
    .map_err(|e| e.to_string())
}

/// Per-env metadata for the conda card's env list. `last_active_ts` is the
/// mtime of `<env>/conda-meta/history`, conda's own "last operation" timestamp
/// (install/remove/update). Pure `conda activate` does NOT update history —
/// "every-day-but-don't-install" envs may show stale; mode = recycle keeps
/// that recoverable. `default_checked` is the backend's recommendation
/// (!is_base && stale > 90d) that the UI uses to seed checkbox state.
#[derive(serde::Serialize, Clone)]
struct CondaEnv {
    name: String,
    path: String,
    size_bytes: u64,
    last_active_ts: Option<u64>,
    is_base: bool,
    default_checked: bool,
}

const CONDA_STALE_DAYS: u64 = 90;

#[tauri::command]
async fn list_conda_envs(conda_root: String) -> Result<Vec<CondaEnv>, String> {
    let root = PathBuf::from(&conda_root);
    if !root.exists() {
        return Err(format!("conda root does not exist: {conda_root}"));
    }
    tokio::task::spawn_blocking(move || -> Vec<CondaEnv> {
        let mut out = Vec::new();
        let now_secs = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let stale_cutoff_secs = CONDA_STALE_DAYS * 86_400;

        // Base env occupies <root>/ itself. Exclude envs/ and pkgs/ subtrees
        // when summing — those have their own scope cards and shouldn't be
        // double-counted in the base row's size.
        let envs_subdir = root.join("envs");
        let pkgs_subdir = root.join("pkgs");
        let base_history = root.join("conda-meta/history");
        let base_last = read_mtime_secs(&base_history);
        let base_size = dir_size_excluding(&root, &[envs_subdir.clone(), pkgs_subdir]);
        out.push(CondaEnv {
            name: "base".to_string(),
            path: root.to_string_lossy().replace('\\', "/"),
            size_bytes: base_size,
            last_active_ts: base_last,
            is_base: true,
            default_checked: false,
        });

        // User envs at <root>/envs/<name>/
        if let Ok(rd) = std::fs::read_dir(&envs_subdir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let name = match p.file_name() {
                    Some(n) => n.to_string_lossy().into_owned(),
                    None => continue,
                };
                let history = p.join("conda-meta/history");
                let last = read_mtime_secs(&history);
                let size = dir_size_excluding(&p, &[]);
                let default_checked = match last {
                    Some(ts) => now_secs.saturating_sub(ts) > stale_cutoff_secs,
                    // No history → no signal. Conservative: don't auto-select.
                    None => false,
                };
                out.push(CondaEnv {
                    name,
                    path: p.to_string_lossy().replace('\\', "/"),
                    size_bytes: size,
                    last_active_ts: last,
                    is_base: false,
                    default_checked,
                });
            }
        }
        out
    })
    .await
    .map_err(|e| e.to_string())
}

fn read_mtime_secs(p: &Path) -> Option<u64> {
    let md = std::fs::metadata(p).ok()?;
    let modified = md.modified().ok()?;
    modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Recursive byte sum under `dir`, skipping any file whose path starts with
/// one of the `excludes` prefixes (after normalizing slashes + lowercasing).
/// Used to compute base env size without counting the envs/ + pkgs/ subtrees.
fn dir_size_excluding(dir: &Path, excludes: &[PathBuf]) -> u64 {
    let exclude_prefixes: Vec<String> = excludes
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/").to_lowercase())
        .collect();
    let mut total: u64 = 0;
    for entry in pinkbin_walker(dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry
            .path()
            .to_string_lossy()
            .replace('\\', "/")
            .to_lowercase();
        if exclude_prefixes.iter().any(|e| p.starts_with(e)) {
            continue;
        }
        if let Ok(md) = entry.metadata() {
            total = total.saturating_add(md.len());
        }
    }
    total
}

#[tauri::command]
async fn build_directory_evidence(
    state: State<'_, AppState>,
    path: String,
) -> Result<DirectoryEvidence, String> {
    let index = scan_index_snapshot(&state.scan_index);
    let scaffolds = state.scaffolds.lock().unwrap().clone();
    let protection = state.protection.clone();
    let redact_username = load_settings(&state.advisor_settings_path, &WindowsCredentialStore)
        .map(|settings| settings.redact_username_paths)
        .unwrap_or(true);
    tokio::task::spawn_blocking(move || {
        build_directory_evidence_impl(
            Path::new(&path),
            index.as_deref(),
            &scaffolds,
            &protection,
            redact_username,
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn analyze_directory(
    state: State<'_, AppState>,
    request_id: String,
    path: String,
    question: String,
    history: Vec<AdvisorMessage>,
    context_paths: Vec<String>,
) -> Result<AnalyzeDirectoryResult, String> {
    if request_id.trim().is_empty() {
        return Err("请求 ID 不能为空".into());
    }
    if question.trim().is_empty() {
        return Err("问题不能为空".into());
    }
    let provider = state
        .advisor
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "advisor not configured — open Settings".to_string())?;
    let settings = load_settings(&state.advisor_settings_path, &WindowsCredentialStore)
        .map_err(|error| error.to_string())?;
    let index = scan_index_snapshot(&state.scan_index);
    let scaffolds = state.scaffolds.lock().unwrap().clone();
    let protection = state.protection.clone();
    let evidence_path = PathBuf::from(&path);
    let context_paths = normalize_advisor_context_paths(&path, context_paths)?;
    let redact_username = settings.redact_username_paths;
    let evidence_index = index.clone();
    let initial_context_paths = context_paths.clone();
    let (evidence, context) = tokio::task::spawn_blocking(move || {
        let evidence = build_directory_evidence_impl(
            &evidence_path,
            evidence_index.as_deref(),
            &scaffolds,
            &protection,
            redact_username,
        )?;
        let context = initial_context_paths
            .iter()
            .map(|path| {
                build_advisor_context_impl(
                    path,
                    evidence_index.as_deref(),
                    &scaffolds,
                    &protection,
                    redact_username,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok::<_, String>((evidence, context))
    })
    .await
    .map_err(|error| error.to_string())??;

    let request = AdvisorRequest {
        question: question.trim().into(),
        path: evidence.path.clone(),
        size_bytes: evidence.size,
        file_count: evidence.file_count,
        child_count: evidence.child_count,
        modified_time: evidence.modified_time,
        top_extensions: evidence
            .top_extensions
            .iter()
            .map(|item| pinkbin_advisor::ExtShare {
                ext: item.ext.clone(),
                share: if evidence.size == 0 {
                    0.0
                } else {
                    item.bytes as f32 / evidence.size as f32
                },
            })
            .collect(),
        sample_paths: evidence.sample_paths.clone(),
        neighbors: evidence.sibling_directory_names.clone(),
        parent_directory: evidence.parent_directory.clone(),
        related_application: evidence.related_application.clone(),
        scaffold_hint: evidence.scaffold_hint.clone(),
        protected: evidence.protection.protected,
        deterministic_risk: risk_level_name(evidence.deterministic_risk.level).into(),
        evidence_hash: evidence.evidence_hash.clone(),
        context: context.clone(),
        history,
    };

    let (cancel, mut cancelled) = tokio::sync::watch::channel(false);
    if let Some(previous) = state
        .advisor_cancellations
        .lock()
        .unwrap()
        .insert(request_id.clone(), cancel)
    {
        let _ = previous.send(true);
    }
    let response = tokio::select! {
        result = advise_with_options(
            &provider,
            &request,
            settings.style,
            Duration::from_secs(settings.timeout_seconds),
        ) => result.map_err(|error| error.to_string()),
        changed = cancelled.changed() => {
            let _ = changed;
            Err("AI 请求已取消".into())
        }
    };
    state
        .advisor_cancellations
        .lock()
        .unwrap()
        .remove(&request_id);
    let response = response?;

    let current_index = scan_index_snapshot(&state.scan_index);
    let current_scaffolds = state.scaffolds.lock().unwrap().clone();
    let current_protection = state.protection.clone();
    let current_path = PathBuf::from(&path);
    let current_context_paths = context_paths;
    let (current_evidence, current_context) = tokio::task::spawn_blocking(move || {
        let evidence = build_directory_evidence_impl(
            &current_path,
            current_index.as_deref(),
            &current_scaffolds,
            &current_protection,
            redact_username,
        )?;
        let context = current_context_paths
            .iter()
            .map(|path| {
                build_advisor_context_impl(
                    path,
                    current_index.as_deref(),
                    &current_scaffolds,
                    &current_protection,
                    redact_username,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok::<_, String>((evidence, context))
    })
    .await
    .map_err(|error| error.to_string())??;
    ensure_current_evidence_hash(&evidence.evidence_hash, &current_evidence.evidence_hash)?;
    ensure_context_evidence_current(&context, &current_context)?;

    let actual_path = PathBuf::from(&path);
    let protection_for_items = state.protection.clone();
    let deterministic = evidence.deterministic_risk.clone();
    let mut response = tokio::task::spawn_blocking(move || {
        finalize_advisor_response(
            response,
            &actual_path,
            &protection_for_items,
            &deterministic,
        )
    })
    .await
    .map_err(|error| error.to_string())?;

    if response.structured_output && evidence.deterministic_risk.source == RiskSource::Unknown {
        let assessment = ai_risk_assessment(&response, &evidence.evidence_hash);
        state.ai_risk_cache.lock().unwrap().insert(
            index_path_key(Path::new(&path)),
            CachedAiRisk {
                assessment,
                evidence_hash: evidence.evidence_hash.clone(),
            },
        );
    }
    if !response.structured_output {
        response.safe_items.clear();
        response.estimated_reclaimable_bytes = None;
    }
    Ok(AnalyzeDirectoryResult {
        request_id,
        path,
        evidence_hash: evidence.evidence_hash,
        response,
    })
}

#[derive(Debug, serde::Serialize)]
struct AnalyzeDirectoryResult {
    request_id: String,
    path: String,
    evidence_hash: String,
    response: AdvisorResponse,
}

fn ensure_current_evidence_hash(expected: &str, current: &str) -> Result<(), String> {
    if expected == current {
        Ok(())
    } else {
        Err("目录证据已变化，本次 AI 结果已丢弃，请重试".into())
    }
}

fn risk_level_name(level: RiskLevel) -> &'static str {
    match level {
        RiskLevel::Safe => "safe",
        RiskLevel::Low => "low",
        RiskLevel::Medium => "medium",
        RiskLevel::High => "high",
        RiskLevel::Protected => "protected",
        RiskLevel::Unknown => "unknown",
    }
}

fn risk_rank(level: AdvisorRiskLevel) -> u8 {
    match level {
        AdvisorRiskLevel::Safe => 0,
        AdvisorRiskLevel::Low => 1,
        AdvisorRiskLevel::Medium => 2,
        AdvisorRiskLevel::High => 3,
        AdvisorRiskLevel::Protected => 4,
        AdvisorRiskLevel::Unknown => 0,
    }
}

fn advisor_risk(level: RiskLevel) -> AdvisorRiskLevel {
    match level {
        RiskLevel::Safe => AdvisorRiskLevel::Safe,
        RiskLevel::Low => AdvisorRiskLevel::Low,
        RiskLevel::Medium => AdvisorRiskLevel::Medium,
        RiskLevel::High => AdvisorRiskLevel::High,
        RiskLevel::Protected => AdvisorRiskLevel::Protected,
        RiskLevel::Unknown => AdvisorRiskLevel::Unknown,
    }
}

fn relative_safe_items(
    root: &Path,
    items: Vec<String>,
    protection: &ProtectionPolicy,
) -> Vec<(String, PathBuf)> {
    let Ok(canonical_root) = fs::canonicalize(root) else {
        return Vec::new();
    };
    let mut accepted = Vec::new();
    for item in items {
        let relative = Path::new(&item);
        if relative.is_absolute() || item.trim().is_empty() {
            continue;
        }
        let candidate = canonical_root.join(relative);
        let Ok(canonical) = fs::canonicalize(&candidate) else {
            continue;
        };
        if !canonical.starts_with(&canonical_root)
            || protection.protection_reason(&canonical).is_some()
        {
            continue;
        }
        let Ok(relative) = canonical.strip_prefix(&canonical_root) else {
            continue;
        };
        accepted.push((relative.to_string_lossy().replace('/', "\\"), canonical));
    }
    accepted.sort_by_key(|item| item.0.to_lowercase());
    accepted.dedup_by(|left, right| left.0.eq_ignore_ascii_case(&right.0));
    accepted
}

fn measured_path_size(path: &Path) -> u64 {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        Ok(metadata) if metadata.is_dir() => dir_size_excluding(path, &[]),
        _ => 0,
    }
}

fn finalize_advisor_response(
    mut response: AdvisorResponse,
    root: &Path,
    protection: &ProtectionPolicy,
    deterministic: &RiskAssessment,
) -> AdvisorResponse {
    let accepted = relative_safe_items(root, response.safe_items, protection);
    response.safe_items = accepted
        .iter()
        .map(|(relative, _)| relative.clone())
        .collect();
    response.estimated_reclaimable_bytes = if response.safe_items.is_empty() {
        None
    } else {
        let mut measured_roots: Vec<&Path> = Vec::new();
        for (_, path) in &accepted {
            if measured_roots.iter().any(|root| path.starts_with(root)) {
                continue;
            }
            measured_roots.retain(|root| !root.starts_with(path));
            measured_roots.push(path);
        }
        let measured = measured_roots
            .into_iter()
            .map(measured_path_size)
            .fold(0_u64, u64::saturating_add);
        Some(measured.min(measured_path_size(root)))
    };

    if deterministic.source != RiskSource::Unknown {
        let minimum = advisor_risk(deterministic.level);
        if risk_rank(response.risk_level) < risk_rank(minimum) {
            response.risk_level = minimum;
        }
        if deterministic.level == RiskLevel::Protected {
            response.risk_level = AdvisorRiskLevel::Protected;
            response.can_delete_whole_directory = false;
            response.safe_items.clear();
            response.estimated_reclaimable_bytes = None;
            response.requires_manual_review = true;
        } else if deterministic.level == RiskLevel::High {
            response.can_delete_whole_directory = false;
            response.requires_manual_review = true;
        }
    }
    response
}

fn ai_risk_assessment(response: &AdvisorResponse, evidence_hash: &str) -> RiskAssessment {
    let level = match response.risk_level {
        AdvisorRiskLevel::Safe => RiskLevel::Safe,
        AdvisorRiskLevel::Low => RiskLevel::Low,
        AdvisorRiskLevel::Medium => RiskLevel::Medium,
        AdvisorRiskLevel::High => RiskLevel::High,
        AdvisorRiskLevel::Protected => RiskLevel::Protected,
        AdvisorRiskLevel::Unknown => RiskLevel::Unknown,
    };
    let confidence = match response.confidence {
        pinkbin_advisor::Confidence::Low => "low",
        pinkbin_advisor::Confidence::Medium => "medium",
        pinkbin_advisor::Confidence::High => "high",
    };
    RiskAssessment {
        level,
        source: RiskSource::AiAdvice,
        reason: response.summary.clone(),
        confidence: confidence.into(),
        analyzed_at: Some(chrono::Utc::now().to_rfc3339()),
        evidence_hash: Some(evidence_hash.into()),
        stale: false,
    }
}

#[tauri::command]
fn cancel_advisor(state: State<'_, AppState>, request_id: String) -> bool {
    state
        .advisor_cancellations
        .lock()
        .unwrap()
        .get(&request_id)
        .is_some_and(|cancel| cancel.send(true).is_ok())
}

#[tauri::command]
fn inspect_path(path: String, sample_count: usize) -> Vec<String> {
    sample_paths(&path, sample_count)
}

/// Open the OS file manager and reveal `path`. On Windows this uses
/// `explorer.exe /select,...` for files (so the file is highlighted) or just
/// the directory itself for directories. On macOS it's `open -R`. On Linux
/// it's `xdg-open` of the parent directory (no portable "select" verb).
#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("path does not exist: {path}"));
    }
    #[cfg(target_os = "windows")]
    {
        if p.is_dir() {
            std::process::Command::new("explorer")
                .arg(p)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", p.display()))
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(p)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = if p.is_dir() {
            p.to_path_buf()
        } else {
            p.parent().unwrap_or(p).to_path_buf()
        };
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[tauri::command]
fn open_recycle_bin() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg("shell:RecycleBinFolder")
            .spawn()
            .map_err(|error| error.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Windows Recycle Bin is unavailable on this platform".into())
    }
}

fn cleanup_path_snapshot(path: &Path) -> Result<(u64, String), String> {
    let root = path
        .canonicalize()
        .map_err(|error| format!("无法解析清理路径 {}：{error}", path.display()))?;
    let root_metadata = fs::symlink_metadata(&root)
        .map_err(|error| format!("无法读取清理路径 {}：{error}", root.display()))?;
    if root_metadata.file_type().is_symlink() {
        return Err(format!("不允许直接清理符号链接：{}", root.display()));
    }

    let mut records = Vec::<(String, u64, Option<u64>, u8)>::new();
    let root_kind = if root_metadata.is_file() { 1 } else { 2 };
    let root_size = if root_metadata.is_file() {
        root_metadata.len()
    } else {
        0
    };
    records.push((
        ".".into(),
        root_size,
        modified_time_seconds(&root_metadata),
        root_kind,
    ));

    if root_metadata.is_dir() {
        for entry in pinkbin_walker(&root).into_iter().flatten() {
            let entry_path = entry.path();
            if entry_path == root {
                continue;
            }
            let relative = entry_path
                .strip_prefix(&root)
                .unwrap_or(&entry_path)
                .to_string_lossy()
                .replace('\\', "/");
            match fs::symlink_metadata(&entry_path) {
                Ok(metadata) => {
                    let kind = if metadata.file_type().is_symlink() {
                        3
                    } else if metadata.is_file() {
                        1
                    } else {
                        2
                    };
                    records.push((
                        relative,
                        if metadata.is_file() {
                            metadata.len()
                        } else {
                            0
                        },
                        modified_time_seconds(&metadata),
                        kind,
                    ));
                }
                Err(error) => {
                    return Err(format!("无法完整读取 {}：{error}", entry_path.display()));
                }
            }
        }
    }
    records.sort_by(|left, right| left.0.cmp(&right.0));

    let mut size = 0_u64;
    let mut hasher = Sha256::new();
    hasher.update(index_path_key(&root).as_bytes());
    for (relative, bytes, modified, kind) in records {
        size = size.saturating_add(bytes);
        hasher.update(relative.as_bytes());
        hasher.update(bytes.to_le_bytes());
        hasher.update(modified.unwrap_or_default().to_le_bytes());
        hasher.update([kind]);
    }
    let digest = hasher.finalize();
    let evidence_hash = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok((size, evidence_hash))
}

fn scaffold_scope_matches(
    candidate: &Path,
    selection_root: &Path,
    scaffolds: &[Scaffold],
) -> Result<bool, String> {
    let Some(scaffold_id) = detect_for(scaffolds, selection_root) else {
        return Ok(false);
    };
    let Some(scaffold) = scaffolds.iter().find(|item| item.id == scaffold_id) else {
        return Ok(false);
    };
    let candidate_text = candidate.to_string_lossy().replace('\\', "/");
    for scope in &scaffold.scopes {
        let pattern = expand_env(&scope.glob).replace('\\', "/");
        let glob = globset::GlobBuilder::new(&pattern)
            .literal_separator(false)
            .case_insensitive(cfg!(windows))
            .build()
            .map_err(|error| format!("scaffold scope `{}` 无效：{error}", scope.id))?;
        if glob.compile_matcher().is_match(&candidate_text) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn validate_cleanup_candidate(
    input: &CleanupCandidateInput,
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
) -> Result<CleanupPreviewItem, String> {
    let path = PathBuf::from(&input.path);
    let selection_root = PathBuf::from(&input.selection_root);
    if !path.is_absolute() || !selection_root.is_absolute() {
        return Err("清理路径和选择根目录必须是绝对路径".into());
    }
    let path = path
        .canonicalize()
        .map_err(|error| format!("清理路径不存在或不可访问：{error}"))?;
    let selection_root = selection_root
        .canonicalize()
        .map_err(|error| format!("选择根目录不存在或不可访问：{error}"))?;
    if !selection_root.is_dir() {
        return Err("选择根目录不是目录".into());
    }
    if let Some(reason) = protection.protection_reason(&path) {
        return Err(format!("受保护路径不能加入清理范围：{reason}"));
    }

    let scaffold = scaffolds
        .iter()
        .find(|scaffold| detect_for(std::slice::from_ref(*scaffold), &path).is_some());
    let (risk_assessment, cleanup_scope) = assess_deterministic_risk(&path, scaffold, protection);
    if cleanup_scope == CleanupScope::Blocked {
        return Err(format!(
            "风险规则禁止清理此路径：{}",
            risk_assessment.reason
        ));
    }

    match input.basis {
        CleanupBasis::UserSelected => {
            if path == selection_root || !path.starts_with(&selection_root) {
                return Err("用户选择必须是选择根目录内的具体后代路径，不能选择根目录本身".into());
            }
        }
        CleanupBasis::LocalSafeRule => {
            let (local_risk, local_scope) = assess_deterministic_risk(&path, None, protection);
            if local_risk.source != RiskSource::LocalHeuristic
                || local_risk.level != RiskLevel::Safe
                || local_scope != CleanupScope::Whole
            {
                return Err("该路径不满足本地确定性整目录安全规则".into());
            }
        }
        CleanupBasis::VerifiedScaffold => {
            if path == selection_root || !scaffold_scope_matches(&path, &selection_root, scaffolds)?
            {
                return Err("该路径不属于已验证 scaffold 的具体清理 scope".into());
            }
        }
    }

    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() {
        return Err("符号链接必须人工检查，不能加入清理范围".into());
    }
    let kind = if metadata.is_file() {
        EntryKind::File
    } else if metadata.is_dir() {
        EntryKind::Directory
    } else {
        return Err("仅支持清理文件或目录".into());
    };
    let (size, evidence_hash) = cleanup_path_snapshot(&path)?;
    Ok(CleanupPreviewItem {
        path: path.to_string_lossy().into_owned(),
        kind,
        size,
        risk_assessment,
        basis: input.basis,
        evidence_hash,
        selection_root: selection_root.to_string_lossy().into_owned(),
    })
}

fn preview_cleanup_impl(
    inputs: Vec<CleanupCandidateInput>,
    action: CleanupAction,
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
) -> Result<CleanupPreview, String> {
    if action == CleanupAction::Delete {
        return Err("桌面应用不允许永久删除".into());
    }
    if inputs.is_empty() {
        return Err("清理范围为空".into());
    }

    let mut items = Vec::<CleanupPreviewItem>::new();
    for input in inputs {
        let item = validate_cleanup_candidate(&input, scaffolds, protection)?;
        let item_path = Path::new(&item.path);
        if items.iter().any(|existing| {
            let existing_path = Path::new(&existing.path);
            item_path == existing_path
                || item_path.starts_with(existing_path)
                || existing_path.starts_with(item_path)
        }) {
            continue;
        }
        items.push(item);
    }
    if items.is_empty() {
        return Err("清理范围在去重后为空".into());
    }
    items.sort_by(|left, right| {
        index_path_key(Path::new(&left.path)).cmp(&index_path_key(Path::new(&right.path)))
    });
    let total_processed_bytes = items
        .iter()
        .map(|item| item.size)
        .fold(0_u64, u64::saturating_add);
    Ok(CleanupPreview {
        preview_id: format!(
            "{}-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            std::process::id()
        ),
        action,
        items,
        total_processed_bytes,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}

fn validate_cleanup_preview(
    preview: &CleanupPreview,
    scaffolds: &[Scaffold],
    protection: &ProtectionPolicy,
) -> Result<(), String> {
    for item in &preview.items {
        let refreshed = validate_cleanup_candidate(
            &CleanupCandidateInput {
                path: item.path.clone(),
                basis: item.basis,
                selection_root: item.selection_root.clone(),
            },
            scaffolds,
            protection,
        )?;
        if refreshed.evidence_hash != item.evidence_hash || refreshed.size != item.size {
            return Err(format!("清理预览已过期，请重新检查：{}", item.path));
        }
    }
    Ok(())
}

#[tauri::command]
async fn preview_cleanup(
    state: State<'_, AppState>,
    items: Vec<CleanupCandidateInput>,
    action: CleanupAction,
) -> Result<CleanupPreview, String> {
    let scaffolds = state.scaffolds.lock().unwrap().clone();
    let protection = state.protection.clone();
    let preview = tokio::task::spawn_blocking(move || {
        preview_cleanup_impl(items, action, &scaffolds, &protection)
    })
    .await
    .map_err(|error| error.to_string())??;
    let mut previews = state.cleanup_previews.lock().unwrap();
    if previews.len() >= 20 {
        previews.clear();
    }
    previews.insert(preview.preview_id.clone(), preview.clone());
    Ok(preview)
}

#[tauri::command]
async fn execute_cleanup(
    state: State<'_, AppState>,
    preview_id: String,
) -> Result<CleanupExecutionResult, String> {
    let preview = state
        .cleanup_previews
        .lock()
        .unwrap()
        .remove(&preview_id)
        .ok_or_else(|| "清理预览不存在或已经使用，请重新预览".to_string())?;
    let scaffolds = state.scaffolds.lock().unwrap().clone();
    let protection = state.protection.clone();
    let undo_log = state.undo_log.clone();
    let quarantine_root = state.quarantine_root.clone();
    tokio::task::spawn_blocking(move || {
        validate_cleanup_preview(&preview, &scaffolds, &protection)?;
        let first_path = preview.items.first().map(|item| item.path.clone());
        let free_before = first_path
            .as_ref()
            .and_then(|path| volume_info(path.clone()).ok())
            .map(|info| info.free_bytes);
        let plan = Plan {
            action: preview.action,
            paths: preview
                .items
                .iter()
                .map(|item| PathBuf::from(&item.path))
                .collect(),
            reason: format!("DiskLens reviewed cleanup preview {}", preview.preview_id),
        };
        let report = execute_report(&plan, false, &undo_log, &quarantine_root, &protection)
            .map_err(|error| error.to_string())?;
        let free_after = first_path
            .as_ref()
            .and_then(|path| volume_info(path.clone()).ok())
            .map(|info| info.free_bytes);
        if let (Some(before), Some(after)) = (free_before, free_after) {
            record_disk_observation(&undo_log, &report.operation_id, before, after)
                .map_err(|error| error.to_string())?;
        }
        let actual_free_space_change = free_before.zip(free_after).map(|(before, after)| {
            (after as i128 - before as i128).clamp(i64::MIN as i128, i64::MAX as i128) as i64
        });
        Ok(CleanupExecutionResult {
            processed_bytes: report
                .results
                .iter()
                .filter(|result| result.success)
                .map(|result| result.released_bytes)
                .fold(0_u64, u64::saturating_add),
            report,
            actual_free_space_change,
            action: preview.action,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn list_cleanup_history(state: State<'_, AppState>) -> Result<Vec<CleanupOperation>, String> {
    read_cleanup_history(&state.undo_log).map_err(|error| error.to_string())
}

#[tauri::command]
async fn restore_quarantine(
    state: State<'_, AppState>,
    operation_id: String,
    item_id: String,
) -> Result<RestoreResult, String> {
    let undo_log = state.undo_log.clone();
    let protection = state.protection.clone();
    tokio::task::spawn_blocking(move || {
        restore_quarantine_item(&undo_log, &operation_id, &item_id, &protection)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Inspect the Steam install (registry + default paths). Returns a full
/// inventory: every library root, every installed/ghost game, with
/// recommendation flags pre-computed in the backend per design doc §6.5.
/// Frontend never has to recompute the dormancy heuristic.
#[tauri::command]
async fn list_steam_games() -> Result<pinkbin_steam_inspector::SteamInventory, String> {
    tokio::task::spawn_blocking(pinkbin_steam_inspector::inspect)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("steam inspect failed: {e:#}"))
}

/// Lazily enumerate every Workshop item under one game's
/// `<library>/steamapps/workshop/content/<appid>/`. Each item entry includes
/// the recursive size and folder mtime — slow enough that we do this on
/// click rather than during the bulk inspect.
#[tauri::command]
async fn list_steam_workshop_items(
    library_root: String,
    appid: u32,
) -> Result<Vec<pinkbin_steam_inspector::WorkshopItem>, String> {
    let path = PathBuf::from(library_root);
    tokio::task::spawn_blocking(move || pinkbin_steam_inspector::list_workshop_items(&path, appid))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("workshop scan failed: {e:#}"))
}

/// Resolve workshop item IDs to human-readable titles via Steam's public
/// `ISteamRemoteStorage/GetPublishedFileDetails` endpoint. No API key, no
/// auth — just a batched POST. Returns ID → title for every item Steam
/// reports `result: 1` (OK); deleted/private items are simply absent from
/// the map and the frontend renders the bare ID as fallback.
///
/// Network resilience: in mainland China `api.steampowered.com` is often
/// reachable only through a proxy, so we honor the Windows system proxy
/// (`HKCU\...\Internet Settings\ProxyEnable + ProxyServer`) — most VPN
/// clients (Clash, V2RayN, Shadowrocket-PC, etc.) write that key when
/// they're on. One automatic retry with 800ms backoff smooths transient
/// flakes. Frontend caches successful results in localStorage so demos
/// don't need to re-fetch over an unstable connection.
///
/// Privacy: the IDs we send are the same ones the user already received
/// from Steam by virtue of subscribing. We're not sending paths, names of
/// other games, or anything Steam doesn't already have. This goes to
/// Steam directly — never to an LLM (where opaque numeric IDs would be
/// useless anyway).
#[tauri::command]
async fn fetch_workshop_titles(ids: Vec<u64>) -> Result<HashMap<u64, String>, String> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    #[derive(serde::Deserialize)]
    struct Resp {
        response: RespInner,
    }
    #[derive(serde::Deserialize)]
    struct RespInner {
        #[serde(default)]
        publishedfiledetails: Vec<Item>,
    }
    #[derive(serde::Deserialize)]
    struct Item {
        publishedfileid: String,
        result: i32,
        #[serde(default)]
        title: Option<String>,
    }

    let mut form: Vec<(String, String)> = Vec::with_capacity(ids.len() + 1);
    form.push(("itemcount".to_string(), ids.len().to_string()));
    for (i, id) in ids.iter().enumerate() {
        form.push((format!("publishedfileids[{i}]"), id.to_string()));
    }

    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(10));
    if let Some(proxy_str) = system_https_proxy() {
        match reqwest::Proxy::all(&proxy_str) {
            Ok(p) => {
                tracing::info!("workshop title fetch: using system proxy {}", proxy_str);
                builder = builder.proxy(p);
            }
            Err(e) => {
                tracing::warn!(
                    "workshop title fetch: ignoring malformed system proxy {:?}: {}",
                    proxy_str,
                    e
                );
            }
        }
    }
    let client = builder
        .build()
        .map_err(|e| format!("steam api client build failed: {e}"))?;

    let url = "https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/";
    let mut last_err: Option<String> = None;
    let mut resp_opt: Option<reqwest::Response> = None;
    for attempt in 0..2u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(800)).await;
        }
        match client.post(url).form(&form).send().await {
            Ok(r) => {
                resp_opt = Some(r);
                last_err = None;
                break;
            }
            Err(e) => {
                tracing::warn!("workshop title fetch attempt {} failed: {}", attempt + 1, e);
                last_err = Some(e.to_string());
            }
        }
    }
    let resp = resp_opt.ok_or_else(|| {
        format!(
            "Steam 服务器无响应（重试 1 次后仍失败）: {}",
            last_err.unwrap_or_else(|| "unknown".to_string())
        )
    })?;
    if !resp.status().is_success() {
        return Err(format!("Steam 服务器返回 HTTP {}", resp.status()));
    }
    let parsed: Resp = resp
        .json()
        .await
        .map_err(|e| format!("Steam 服务器响应解析失败: {e}"))?;
    let mut out: HashMap<u64, String> = HashMap::new();
    for item in parsed.response.publishedfiledetails {
        if item.result != 1 {
            continue; // 9 = deleted, 16 = banned, etc. — fall back to ID display.
        }
        if let (Ok(id), Some(title)) = (item.publishedfileid.parse::<u64>(), item.title) {
            if !title.is_empty() {
                out.insert(id, title);
            }
        }
    }
    Ok(out)
}

/// Read the system HTTPS proxy if one is configured, normalized into a URL
/// reqwest can consume. Windows-only — on mac/linux reqwest already honors
/// `HTTPS_PROXY` env var by default, which is the standard convention.
#[cfg(windows)]
fn system_https_proxy() -> Option<String> {
    let raw = read_windows_proxy_server()?;
    parse_proxy_server(&raw)
}

#[cfg(not(windows))]
fn system_https_proxy() -> Option<String> {
    None
}

/// Read `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings`
/// and return the `ProxyServer` REG_SZ value when `ProxyEnable` is non-zero.
/// Returns the raw string Steam-side parsing will normalize.
#[cfg(windows)]
fn read_windows_proxy_server() -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
        REG_SZ,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0"
        .encode_utf16()
        .collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey)
            != ERROR_SUCCESS
        {
            return None;
        }

        // ProxyEnable (DWORD) — 0 = disabled.
        let mut proxy_enable: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut ty: u32 = 0;
        let name: Vec<u16> = "ProxyEnable\0".encode_utf16().collect();
        let res = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            &mut proxy_enable as *mut _ as *mut u8,
            &mut size,
        );
        if res != ERROR_SUCCESS || ty != REG_DWORD || proxy_enable == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }

        // ProxyServer (REG_SZ).
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        let mut ty: u32 = 0;
        let name: Vec<u16> = "ProxyServer\0".encode_utf16().collect();
        let res = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut len,
        );
        let _ = RegCloseKey(hkey);
        if res != ERROR_SUCCESS || ty != REG_SZ {
            return None;
        }
        let u16_len = (len as usize / 2).saturating_sub(1);
        let s = OsString::from_wide(&buf[..u16_len]);
        s.to_str().map(|s| s.to_string())
    }
}

/// Normalize the IE `ProxyServer` value into a single URL reqwest can use.
/// Accepts the two formats Windows writes:
///   "127.0.0.1:7890"                                 → http://127.0.0.1:7890
///   "http=127.0.0.1:7890;https=127.0.0.1:7890;..."   → pick the https= entry
#[cfg(windows)]
fn parse_proxy_server(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let with_scheme = |s: &str| -> String {
        if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("socks5://") {
            s.to_string()
        } else {
            format!("http://{s}")
        }
    };
    if raw.contains('=') {
        // Per-protocol form. Prefer https=, fall back to http=.
        let parts: Vec<&str> = raw.split(';').map(|p| p.trim()).collect();
        if let Some(p) = parts.iter().find_map(|p| p.strip_prefix("https=")) {
            return Some(with_scheme(p));
        }
        if let Some(p) = parts.iter().find_map(|p| p.strip_prefix("http=")) {
            return Some(with_scheme(p));
        }
        return None;
    }
    Some(with_scheme(raw))
}

#[cfg(all(test, windows))]
mod proxy_parse_tests {
    use super::parse_proxy_server;

    #[test]
    fn single_value_gets_http_scheme() {
        assert_eq!(
            parse_proxy_server("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890"),
        );
    }

    #[test]
    fn already_scheme_kept_as_is() {
        assert_eq!(
            parse_proxy_server("http://10.0.0.1:8080").as_deref(),
            Some("http://10.0.0.1:8080"),
        );
    }

    #[test]
    fn per_protocol_prefers_https() {
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7891;ftp=127.0.0.1:7892")
                .as_deref(),
            Some("http://127.0.0.1:7891"),
        );
    }

    #[test]
    fn per_protocol_falls_back_to_http_only() {
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:7890;ftp=127.0.0.1:7891").as_deref(),
            Some("http://127.0.0.1:7890"),
        );
    }

    #[test]
    fn empty_returns_none() {
        assert_eq!(parse_proxy_server(""), None);
        assert_eq!(parse_proxy_server("   "), None);
    }
}

/// Hand off to Steam via its custom URI scheme. Action whitelist + numeric
/// id means the URL surface can't be poisoned by arbitrary frontend
/// strings — this is the only way a Steam Inspector destructive intent
/// (uninstall) leaves the app, and it's Steam itself that runs the action.
/// `id` is appid for game actions, or workshop file id for `url/CommunityFilePage`.
#[tauri::command]
fn open_steam_url(action: String, appid: u64) -> Result<(), String> {
    // Whitelist actions; `url/CommunityFilePage` is the workshop-item page.
    let url = match action.as_str() {
        "uninstall" | "rungameid" | "validate" | "nav" => format!("steam://{action}/{appid}"),
        "workshop_page" => format!("steam://url/CommunityFilePage/{appid}"),
        other => return Err(format!("unsupported steam action: {other}")),
    };

    #[cfg(target_os = "windows")]
    {
        // `cmd /c start "" "<url>"` is the standard Windows recipe for
        // launching a registered URL handler without inheriting the parent
        // window. The empty `""` is the start command's required title arg.
        std::process::Command::new("cmd")
            .args(["/c", "start", "", &url])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[tauri::command]
fn set_advisor(
    state: State<'_, AppState>,
    provider: String,
    api_key: Option<String>,
    model: String,
    base_url: Option<String>,
) -> Result<(), String> {
    let p = match provider.as_str() {
        "openai" => Provider::OpenAI {
            api_key: api_key.ok_or_else(|| "api_key required".to_string())?,
            model,
            base_url: base_url.unwrap_or_else(|| "https://api.openai.com/v1".to_string()),
        },
        "anthropic" => Provider::Anthropic {
            api_key: api_key.ok_or_else(|| "api_key required".to_string())?,
            model,
            base_url: base_url.unwrap_or_else(|| "https://api.anthropic.com".to_string()),
        },
        "ollama" => Provider::Ollama {
            base_url: base_url.unwrap_or_else(|| "http://localhost:11434".to_string()),
            model,
        },
        "gemini" => Provider::Gemini {
            api_key: api_key.ok_or_else(|| "api_key required".to_string())?,
            model,
            base_url: base_url
                .unwrap_or_else(|| "https://generativelanguage.googleapis.com".to_string()),
        },
        other => return Err(format!("unknown provider: {other}")),
    };
    *state.advisor.lock().unwrap() = Some(p);
    Ok(())
}

#[tauri::command]
fn get_advisor_settings(state: State<'_, AppState>) -> Result<AdvisorSettings, String> {
    load_settings(&state.advisor_settings_path, &WindowsCredentialStore)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn save_advisor_settings(
    state: State<'_, AppState>,
    settings: AdvisorSettingsInput,
) -> Result<AdvisorSettings, String> {
    let saved = save_settings(
        &state.advisor_settings_path,
        &WindowsCredentialStore,
        settings,
    )
    .map_err(|error| error.to_string())?;
    let api_key = read_api_key(&WindowsCredentialStore).map_err(|error| error.to_string())?;
    *state.advisor.lock().unwrap() = Some(Provider::OpenAI {
        api_key,
        model: saved.model.clone(),
        base_url: saved.base_url.clone(),
    });
    Ok(saved)
}

#[tauri::command]
async fn test_advisor(
    settings: AdvisorSettingsInput,
) -> Result<AdvisorConnectionTestResult, String> {
    validate_advisor_settings(&settings).map_err(|error| error.to_string())?;
    let api_key = match settings.api_key.as_deref().map(str::trim) {
        Some(key) if !key.is_empty() => key.to_string(),
        _ => read_api_key(&WindowsCredentialStore).map_err(|error| error.to_string())?,
    };
    let provider = Provider::OpenAI {
        api_key,
        model: settings.model.clone(),
        base_url: settings.base_url.clone(),
    };
    let request = AdvisorRequest {
        question: "请用简体中文返回结构化 JSON，确认连接正常。".into(),
        path: "C:\\DiskLens-connection-test".into(),
        size_bytes: 0,
        file_count: 0,
        child_count: 0,
        modified_time: None,
        top_extensions: Vec::new(),
        sample_paths: Vec::new(),
        neighbors: Vec::new(),
        parent_directory: None,
        related_application: None,
        scaffold_hint: None,
        protected: false,
        deterministic_risk: "unknown".into(),
        evidence_hash: "connection-test".into(),
        context: Vec::new(),
        history: Vec::new(),
    };
    Ok(test_connection_with_options(
        &provider,
        &request,
        settings.style,
        Duration::from_secs(settings.timeout_seconds),
    )
    .await)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from(".disklens"));
            if data_dir.file_name().and_then(|name| name.to_str()) == Some(APP_IDENTIFIER) {
                if let Some(parent) = data_dir.parent() {
                    let legacy_dir = parent.join(LEGACY_APP_IDENTIFIER);
                    if let Err(error) = migrate_legacy_app_data(&legacy_dir, &data_dir) {
                        tracing::warn!("legacy non-secret app data migration failed: {}", error);
                    }
                }
            }
            std::fs::create_dir_all(&data_dir).ok();
            let undo_log = data_dir.join("undo.jsonl");
            let quarantine_root = data_dir.join("quarantine");
            let advisor_settings_path = data_dir.join("advisor-settings.json");
            let chat_sessions_path = data_dir.join("chat-sessions.json");
            let advisor = load_settings(&advisor_settings_path, &WindowsCredentialStore)
                .ok()
                .filter(|settings| settings.configured)
                .and_then(|settings| {
                    read_api_key(&WindowsCredentialStore)
                        .ok()
                        .map(|api_key| Provider::OpenAI {
                            api_key,
                            model: settings.model,
                            base_url: settings.base_url,
                        })
                });

            let scaffolds = load_all_scaffolds(app.handle());
            tracing::info!("loaded {} scaffolds", scaffolds.len());

            app.manage(AppState {
                scaffolds: Mutex::new(scaffolds),
                advisor: Mutex::new(advisor),
                advisor_cancellations: Mutex::new(HashMap::new()),
                ai_risk_cache: Mutex::new(HashMap::new()),
                cleanup_previews: Mutex::new(HashMap::new()),
                scan_cancel: Mutex::new(None),
                scan_index: Mutex::new(None),
                protection: desktop_protection_policy(),
                advisor_settings_path,
                quarantine_root,
                undo_log,
                chat_sessions_path,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scan_path,
            cancel_scan,
            list_entries,
            list_scaffolds,
            detect_scaffold,
            scope_sizes,
            list_conda_envs,
            build_directory_evidence,
            load_chat_sessions,
            save_chat_session,
            clear_chat_session,
            analyze_directory,
            cancel_advisor,
            inspect_path,
            reveal_in_explorer,
            open_recycle_bin,
            preview_cleanup,
            execute_cleanup,
            list_cleanup_history,
            restore_quarantine,
            set_advisor,
            get_advisor_settings,
            save_advisor_settings,
            test_advisor,
            volume_info,
            list_steam_games,
            list_steam_workshop_items,
            fetch_workshop_titles,
            open_steam_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn load_all_scaffolds(handle: &AppHandle) -> Vec<Scaffold> {
    use std::collections::HashMap;
    let mut by_id: HashMap<String, Scaffold> = HashMap::new();
    let mut candidates: Vec<PathBuf> = Vec::new();
    // Resource dir takes precedence — packaged scaffolds. Then user override
    // (app_data_dir) — community-contributed scaffolds win over bundled ones
    // with the same id.
    if let Ok(p) = handle.path().resource_dir() {
        candidates.push(p.join("scaffolds"));
    }
    candidates.push(PathBuf::from("scaffolds"));
    candidates.push(PathBuf::from("../../scaffolds"));
    candidates.push(PathBuf::from("../../../scaffolds"));
    if let Ok(p) = handle.path().app_data_dir() {
        candidates.push(p.join("scaffolds"));
    }
    for p in &candidates {
        if !p.exists() {
            continue;
        }
        match load_dir(p) {
            Ok(v) => {
                for s in v {
                    by_id.insert(s.id.clone(), s);
                }
            }
            Err(e) => tracing::warn!("could not load scaffolds from {:?}: {}", p, e),
        }
    }
    // Lowest-priority fallback: if no external source provided a given id,
    // fill it from the compile-time embed. This is what makes the portable
    // raw exe (cwd=Downloads, no resource_dir/scaffolds) usable.
    for f in EMBEDDED_SCAFFOLDS.files() {
        if f.path().extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let Some(text) = f.contents_utf8() else {
            continue;
        };
        match parse_toml(text) {
            Ok(s) => {
                by_id.entry(s.id.clone()).or_insert(s);
            }
            Err(e) => {
                tracing::warn!("embedded scaffold parse error in {:?}: {}", f.path(), e)
            }
        }
    }
    let mut out: Vec<Scaffold> = by_id.into_values().collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::Ordering;

    #[test]
    fn legacy_app_data_migration_copies_only_non_secret_state() {
        let fixture = tempfile::tempdir().unwrap();
        let legacy = fixture.path().join("dev.pinkbin.app");
        let current = fixture.path().join("io.github.qinshu1109.disklens");
        fs::create_dir_all(legacy.join("quarantine")).unwrap();
        fs::write(legacy.join("advisor-settings.json"), b"settings").unwrap();
        fs::write(legacy.join("chat-sessions.json"), b"chats").unwrap();
        fs::write(legacy.join("undo.jsonl"), b"history").unwrap();
        fs::write(legacy.join("api-key.txt"), b"must-not-migrate").unwrap();
        fs::write(legacy.join("quarantine/item.bin"), b"payload").unwrap();

        migrate_legacy_app_data(&legacy, &current).unwrap();

        assert_eq!(
            fs::read(current.join("advisor-settings.json")).unwrap(),
            b"settings"
        );
        assert_eq!(
            fs::read(current.join("chat-sessions.json")).unwrap(),
            b"chats"
        );
        assert_eq!(fs::read(current.join("undo.jsonl")).unwrap(), b"history");
        assert!(!current.join("api-key.txt").exists());
        assert!(!current.join("quarantine").exists());
        assert!(current.join(".legacy-pinkbin-data-migrated").exists());
    }

    #[test]
    fn legacy_app_data_migration_never_overwrites_current_state() {
        let fixture = tempfile::tempdir().unwrap();
        let legacy = fixture.path().join("dev.pinkbin.app");
        let current = fixture.path().join("io.github.qinshu1109.disklens");
        fs::create_dir_all(&legacy).unwrap();
        fs::create_dir_all(&current).unwrap();
        fs::write(legacy.join("chat-sessions.json"), b"legacy").unwrap();
        fs::write(current.join("chat-sessions.json"), b"current").unwrap();

        migrate_legacy_app_data(&legacy, &current).unwrap();

        assert_eq!(
            fs::read(current.join("chat-sessions.json")).unwrap(),
            b"current"
        );
    }

    #[cfg(windows)]
    #[test]
    fn desktop_policy_blocks_required_windows_roots_and_allows_temp_fixture() {
        let policy = desktop_protection_policy();
        let mut protected = Vec::new();
        for name in [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
            "USERPROFILE",
        ] {
            if let Some(path) = std::env::var_os(name) {
                protected.push(PathBuf::from(path));
            }
        }
        if let Some(system_drive) = std::env::var_os("SystemDrive") {
            let drive = PathBuf::from(system_drive);
            protected.extend([
                PathBuf::from(format!("{}\\", drive.display())),
                drive.join("Users"),
                drive.join("System Volume Information"),
                drive.join("$Recycle.Bin"),
            ]);
        }
        if let Some(app_data) = std::env::var_os("APPDATA") {
            protected.push(
                PathBuf::from(app_data).join("Microsoft/Windows/Start Menu/Programs/Startup"),
            );
        }
        if let Ok(executable) = std::env::current_exe() {
            protected.push(executable.parent().unwrap().to_path_buf());
        }
        protected.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(3)
                .unwrap()
                .to_path_buf(),
        );

        for path in protected {
            assert!(
                policy.protection_reason(&path).is_some(),
                "required path was not protected: {}",
                path.display()
            );
        }
        let fixture = tempfile::tempdir().unwrap();
        assert!(policy.protection_reason(fixture.path()).is_none());
    }

    /// Verifies `pinkbin_walker` skips system trash / volume metadata directories
    /// at directory-read time. Without this prune a scope glob with a leading
    /// `**` (literal_separator=false makes `**` cross `/`) can match files
    /// inside `$Recycle.Bin/<SID>/$R*/...` because Windows preserves the
    /// original directory tree there — meaning a "clean WeChat cache" preview
    /// would list files the user already chose to put in the trash.
    #[test]
    fn pinkbin_walker_skips_system_trash_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let normal = root.join("normal_dir");
        fs::create_dir_all(&normal).unwrap();
        fs::write(normal.join("keep.txt"), b"x").unwrap();

        for trashy in &[
            "$RECYCLE.BIN",
            "System Volume Information",
            ".Trash",
            ".Trashes",
        ] {
            let d = root.join(trashy);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("inside.txt"), b"x").unwrap();
        }

        let mut files: Vec<String> = pinkbin_walker(root)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().to_string_lossy().replace('\\', "/"))
            .collect();
        files.sort();

        assert!(
            files.iter().any(|p| p.ends_with("/normal_dir/keep.txt")),
            "walker must still visit non-system dirs, got: {files:?}"
        );
        for trashy in &[
            "$RECYCLE.BIN",
            "System Volume Information",
            ".Trash",
            ".Trashes",
        ] {
            assert!(
                !files.iter().any(|p| p.contains(trashy)),
                "walker leaked into pruned dir `{trashy}`: {files:?}"
            );
        }
    }

    #[test]
    fn pinkbin_walker_prune_is_case_insensitive() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let lower = root.join("$recycle.bin");
        fs::create_dir_all(&lower).unwrap();
        fs::write(lower.join("inside.txt"), b"x").unwrap();

        let leaked = pinkbin_walker(root)
            .into_iter()
            .flatten()
            .any(|e| e.file_type().is_file());
        assert!(
            !leaked,
            "lowercase $recycle.bin variant must also be pruned"
        );
    }

    #[test]
    fn request_scan_cancel_sets_the_active_token() {
        let token = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let slot = Mutex::new(Some(token.clone()));

        assert!(request_scan_cancel(&slot));
        assert!(token.load(Ordering::SeqCst));
    }

    #[test]
    fn scan_stats_event_copies_fallback_details() {
        let stats = ScanStats {
            fallback_reason: Some("access denied".into()),
            files_retained: 7,
            ..ScanStats::default()
        };

        let event = ScanStatsEvent::from((11, 2, &stats));

        assert_eq!(event.fallback_reason.as_deref(), Some("access denied"));
        assert_eq!(event.files_retained, 7);
    }

    #[test]
    fn scan_index_sorts_pages_and_scopes_search_to_the_current_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let root_path = fixture.path();
        let alpha = root_path.join("alpha");
        let nested = alpha.join("Nested");
        for path in [
            root_path.join("beta"),
            alpha.clone(),
            nested.clone(),
            root_path.join("gamma"),
        ] {
            fs::create_dir_all(path).unwrap();
        }
        let leaf = |name: &str, path: PathBuf, size: u64| Node {
            name: name.into(),
            path: path.to_string_lossy().into_owned(),
            is_dir: true,
            size,
            file_count: 1,
            children: Vec::new(),
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let root = Node {
            name: root_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            path: root_path.to_string_lossy().into_owned(),
            is_dir: true,
            size: 40,
            file_count: 4,
            children: vec![
                leaf("beta", root_path.join("beta"), 10),
                Node {
                    children: vec![leaf("Nested", nested.clone(), 5)],
                    ..leaf("alpha", alpha.clone(), 10)
                },
                leaf("gamma", root_path.join("gamma"), 20),
            ],
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let index = ScanIndex::from_node(root);

        let first = index
            .entries(
                root_path,
                "",
                false,
                0,
                2,
                EntrySort {
                    field: EntrySortField::Size,
                    direction: SortDirection::Desc,
                },
            )
            .unwrap();
        assert_eq!(first.total, 3);
        assert_eq!(
            first
                .items
                .iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>(),
            vec!["gamma", "alpha"]
        );

        let root_search = index
            .entries(root_path, "NESTED", false, 0, 20, EntrySort::default())
            .unwrap();
        assert_eq!(root_search.total, 0);
        let search = index
            .entries(&alpha, "NESTED", false, 0, 20, EntrySort::default())
            .unwrap();
        assert_eq!(search.total, 1);
        assert_eq!(search.items[0].path, nested.to_string_lossy());
    }

    #[test]
    fn scan_index_snapshot_shares_the_existing_index() {
        let root = Node {
            name: "root".into(),
            path: "F:\\".into(),
            is_dir: true,
            size: 0,
            file_count: 0,
            children: Vec::new(),
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let original = Arc::new(ScanIndex::from_node(root));
        let holder = Mutex::new(Some(Arc::clone(&original)));

        let snapshot = scan_index_snapshot(&holder).unwrap();

        assert!(Arc::ptr_eq(&original, &snapshot));
    }

    #[test]
    fn entry_page_lists_only_the_current_directory_and_includes_files() {
        let fixture = tempfile::tempdir().unwrap();
        let root_path = fixture.path();
        let cache = root_path.join("cache");
        let browser = cache.join("browser");
        fs::create_dir_all(&browser).unwrap();
        fs::write(cache.join("direct.tmp"), b"1234").unwrap();
        fs::write(browser.join("nested.cache"), b"nested").unwrap();

        let root = Node {
            name: root_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            path: root_path.to_string_lossy().into_owned(),
            is_dir: true,
            size: 10,
            file_count: 2,
            children: vec![Node {
                name: "cache".into(),
                path: cache.to_string_lossy().into_owned(),
                is_dir: true,
                size: 10,
                file_count: 2,
                children: vec![Node {
                    name: "browser".into(),
                    path: browser.to_string_lossy().into_owned(),
                    is_dir: true,
                    size: 6,
                    file_count: 1,
                    children: Vec::new(),
                    scaffold_id: None,
                    top_extensions: Vec::new(),
                }],
                scaffold_id: None,
                top_extensions: Vec::new(),
            }],
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let index = ScanIndex::from_node(root);

        let page = index
            .entries(&cache, "", true, 0, 200, EntrySort::default())
            .unwrap();

        assert_eq!(page.total, 2);
        assert_eq!(
            page.items
                .iter()
                .map(|item| (item.kind, item.name.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (EntryKind::Directory, "browser"),
                (EntryKind::File, "direct.tmp")
            ]
        );
        assert!(page.items.iter().all(|item| item.modified_time.is_some()));
        let file = page
            .items
            .iter()
            .find(|item| item.kind == EntryKind::File)
            .unwrap();
        assert_eq!(file.size, 4);
        assert_eq!(file.extension.as_deref(), Some("tmp"));
    }

    #[test]
    fn entry_page_search_and_total_are_scoped_and_independent_of_page_size() {
        let fixture = tempfile::tempdir().unwrap();
        let root_path = fixture.path();
        let alpha = root_path.join("alpha");
        let nested = alpha.join("nested-match");
        fs::create_dir_all(&nested).unwrap();
        for name in ["match-1.tmp", "match-2.log", "match-3.cache"] {
            fs::write(root_path.join(name), name.as_bytes()).unwrap();
        }

        let leaf = |name: &str, path: &Path| Node {
            name: name.into(),
            path: path.to_string_lossy().into_owned(),
            is_dir: true,
            size: 1,
            file_count: 0,
            children: Vec::new(),
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let root = Node {
            name: root_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            path: root_path.to_string_lossy().into_owned(),
            is_dir: true,
            size: 3,
            file_count: 3,
            children: vec![Node {
                children: vec![leaf("nested-match", &nested)],
                ..leaf("alpha", &alpha)
            }],
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let index = ScanIndex::from_node(root);

        let first = index
            .entries(root_path, "match", true, 0, 2, EntrySort::default())
            .unwrap();
        let second = index
            .entries(root_path, "match", true, 2, 2, EntrySort::default())
            .unwrap();

        assert_eq!(
            first.total, 3,
            "nested descendants must not leak into search"
        );
        assert_eq!(first.items.len(), 2);
        assert_eq!(second.items.len(), 1);
    }

    #[test]
    fn directory_summary_is_tagged_on_demand() {
        let scaffold = parse_toml(
            r#"
id = "cache-demo"
name = "Cache demo"
risk = "low"
disclaimer = "test"
detect = ["**/cache"]
"#,
        )
        .unwrap();
        let compiled = compile_all(std::slice::from_ref(&scaffold));
        let node = Node {
            name: "cache".into(),
            path: "F:\\cache".into(),
            is_dir: true,
            size: 1,
            file_count: 1,
            children: Vec::new(),
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let mut summary = EntrySummary::from_node(&node);

        tag_summary(
            &mut summary,
            &compiled,
            std::slice::from_ref(&scaffold),
            &ProtectionPolicy::default(),
        );

        assert_eq!(summary.scaffold_id.as_deref(), Some("cache-demo"));
        assert_eq!(summary.related_application.as_deref(), Some("Cache demo"));
    }

    #[test]
    fn deterministic_risk_respects_protection_scaffold_and_local_priority() {
        let scaffold = parse_toml(
            r#"
id = "cache-demo"
name = "Cache Demo"
risk = "low"
disclaimer = "test"
detect = ["**/cache"]
"#,
        )
        .unwrap();
        let protected_cache = PathBuf::from("F:\\cache");
        let policy = ProtectionPolicy::new(vec![ProtectedPath::subtree(
            &protected_cache,
            "test protection",
        )]);

        let (protected, scope) =
            assess_deterministic_risk(&protected_cache, Some(&scaffold), &policy);
        assert_eq!(protected.level, RiskLevel::Protected);
        assert_eq!(protected.source, RiskSource::ProtectionPolicy);
        assert_eq!(scope, CleanupScope::Blocked);

        let (verified, scope) = assess_deterministic_risk(
            Path::new("F:\\other-cache"),
            Some(&scaffold),
            &ProtectionPolicy::default(),
        );
        assert_eq!(verified.level, RiskLevel::Low);
        assert_eq!(verified.source, RiskSource::VerifiedScaffold);
        assert_eq!(scope, CleanupScope::SpecificItems);

        let (content, scope) = assess_deterministic_risk(
            Path::new("F:\\Users\\someone\\Documents"),
            None,
            &ProtectionPolicy::default(),
        );
        assert_eq!(content.level, RiskLevel::High);
        assert_eq!(content.source, RiskSource::LocalHeuristic);
        assert_eq!(scope, CleanupScope::Blocked);

        let (regenerable, scope) = assess_deterministic_risk(
            Path::new("F:\\work\\Cache"),
            None,
            &ProtectionPolicy::default(),
        );
        assert_eq!(regenerable.level, RiskLevel::Low);
        assert_eq!(scope, CleanupScope::SpecificItems);

        let (unmatched, scope) = assess_deterministic_risk(
            Path::new("F:\\Projects\\Acme"),
            None,
            &ProtectionPolicy::default(),
        );
        assert_eq!(unmatched.level, RiskLevel::Medium);
        assert_eq!(unmatched.source, RiskSource::Unknown);
        assert_eq!(scope, CleanupScope::SpecificItems);
    }

    #[test]
    fn directory_evidence_contains_real_samples_neighbors_and_stable_hash() {
        let fixture = tempfile::tempdir().unwrap();
        let root_path = fixture.path();
        let cache = root_path.join("cache");
        let sibling = root_path.join("documents");
        fs::create_dir_all(cache.join("browser")).unwrap();
        fs::create_dir_all(&sibling).unwrap();
        fs::write(cache.join("browser/a.cache"), b"1234").unwrap();
        fs::write(cache.join("direct.tmp"), b"12").unwrap();

        let root = Node {
            name: root_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            path: root_path.to_string_lossy().into_owned(),
            is_dir: true,
            size: 6,
            file_count: 2,
            children: vec![
                Node {
                    name: "cache".into(),
                    path: cache.to_string_lossy().into_owned(),
                    is_dir: true,
                    size: 6,
                    file_count: 2,
                    children: vec![Node {
                        name: "browser".into(),
                        path: cache.join("browser").to_string_lossy().into_owned(),
                        is_dir: true,
                        size: 4,
                        file_count: 1,
                        children: Vec::new(),
                        scaffold_id: None,
                        top_extensions: vec![pinkbin_scanner::ExtShare {
                            ext: "cache".into(),
                            bytes: 4,
                            count: 1,
                        }],
                    }],
                    scaffold_id: None,
                    top_extensions: vec![
                        pinkbin_scanner::ExtShare {
                            ext: "cache".into(),
                            bytes: 4,
                            count: 1,
                        },
                        pinkbin_scanner::ExtShare {
                            ext: "tmp".into(),
                            bytes: 2,
                            count: 1,
                        },
                    ],
                },
                Node {
                    name: "documents".into(),
                    path: sibling.to_string_lossy().into_owned(),
                    is_dir: true,
                    size: 0,
                    file_count: 0,
                    children: Vec::new(),
                    scaffold_id: None,
                    top_extensions: Vec::new(),
                },
            ],
            scaffold_id: None,
            top_extensions: Vec::new(),
        };
        let index = ScanIndex::from_node(root);

        let first = build_directory_evidence_impl(
            &cache,
            Some(&index),
            &[],
            &ProtectionPolicy::default(),
            false,
        )
        .unwrap();
        let second = build_directory_evidence_impl(
            &cache,
            Some(&index),
            &[],
            &ProtectionPolicy::default(),
            false,
        )
        .unwrap();

        assert_eq!(first.size, 6);
        assert_eq!(first.file_count, 2);
        assert_eq!(first.child_count, 1);
        assert_eq!(first.sample_paths.len(), 2);
        assert!(first.sibling_directory_names.contains(&"documents".into()));
        assert_eq!(
            first.parent_directory.as_deref(),
            Some(root_path.to_string_lossy().as_ref())
        );
        assert_eq!(first.evidence_hash, second.evidence_hash);
        assert_eq!(first.completeness, EvidenceCompleteness::Complete);
    }

    #[test]
    fn stale_advisor_response_is_rejected_when_directory_evidence_changes() {
        assert!(ensure_current_evidence_hash("before", "before").is_ok());
        let error = ensure_current_evidence_hash("before", "after").unwrap_err();
        assert!(error.contains("目录证据已变化"));
    }

    #[test]
    fn selected_advisor_context_paths_are_unique_and_capped() {
        let primary = "C:\\cache";
        let selected = vec![
            primary.into(),
            "D:\\".into(),
            "C:\\logs".into(),
            "c:\\LOGS".into(),
            "C:\\readme.txt".into(),
        ];
        let paths = normalize_advisor_context_paths(primary, selected).unwrap();
        assert_eq!(
            paths,
            vec![
                PathBuf::from("D:\\"),
                PathBuf::from("C:\\logs"),
                PathBuf::from("C:\\readme.txt")
            ]
        );

        let too_many = (0..21).map(|index| format!("C:\\item-{index}")).collect();
        assert!(normalize_advisor_context_paths(primary, too_many).is_err());
    }

    #[test]
    fn selected_file_context_uses_metadata_without_file_contents() {
        let fixture = tempfile::tempdir().unwrap();
        let file = fixture.path().join("secret.txt");
        fs::write(&file, b"content-must-not-enter-prompt").unwrap();

        let context =
            build_advisor_context_impl(&file, None, &[], &ProtectionPolicy::default(), false)
                .unwrap();

        assert_eq!(context.kind, "file");
        assert_eq!(context.size_bytes, 29);
        assert!(context.sample_paths.is_empty());
        assert!(!serde_json::to_string(&context)
            .unwrap()
            .contains("content-must-not-enter-prompt"));
    }

    #[test]
    fn chat_sessions_are_isolated_capped_and_interrupted_requests_are_recovered() {
        let fixture = tempfile::tempdir().unwrap();
        let store_path = fixture.path().join("chat-sessions.json");
        for index in 0..55 {
            persist_chat_session(
                &store_path,
                ChatSession {
                    path: format!("C:\\folder-{index}"),
                    context_paths: vec![format!("C:\\folder-{index}")],
                    messages: vec![ChatMessage {
                        id: format!("message-{index}"),
                        role: ChatRole::User,
                        content: format!("question-{index}"),
                        created_at: index,
                        request_id: None,
                        evidence_hash: None,
                        structured_output: None,
                        advisor_response: None,
                    }],
                    draft: String::new(),
                    loading: index == 54,
                    error: None,
                    active_request_id: (index == 54).then(|| "request-54".into()),
                    last_evidence_hash: None,
                    updated_at: index,
                },
                None,
            )
            .unwrap();
        }

        let sessions = load_chat_sessions_file(&store_path).unwrap();
        assert_eq!(sessions.len(), 50);
        assert!(sessions
            .iter()
            .all(|session| session.path != "C:\\folder-0"));
        let interrupted = sessions
            .iter()
            .find(|session| session.path == "C:\\folder-54")
            .unwrap();
        assert!(!interrupted.loading);
        assert!(interrupted.active_request_id.is_none());
        assert_eq!(interrupted.error.as_deref(), Some("上次 AI 请求已中断"));
    }

    #[test]
    fn chat_persistence_redacts_a_credential_if_it_appears_in_an_error() {
        let fixture = tempfile::tempdir().unwrap();
        let store_path = fixture.path().join("chat-sessions.json");
        persist_chat_session(
            &store_path,
            ChatSession {
                path: "C:\\cache".into(),
                context_paths: vec!["C:\\cache".into()],
                messages: Vec::new(),
                draft: String::new(),
                loading: false,
                error: Some("request failed with secret-token".into()),
                active_request_id: None,
                last_evidence_hash: None,
                updated_at: 1,
            },
            Some("secret-token"),
        )
        .unwrap();

        let persisted = fs::read_to_string(store_path).unwrap();
        assert!(!persisted.contains("secret-token"));
        assert!(persisted.contains("[REDACTED]"));
    }

    #[test]
    fn advisor_reclaimable_bytes_count_nested_safe_items_only_once() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("root");
        let cache = root.join("cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("a.tmp"), b"1234").unwrap();
        fs::write(cache.join("b.tmp"), b"123456").unwrap();
        let response: AdvisorResponse = serde_json::from_value(serde_json::json!({
            "summary": "test",
            "category": "cache",
            "risk_level": "low",
            "confidence": "medium",
            "can_delete_whole_directory": false,
            "safe_items": ["cache", "cache/a.tmp"],
            "keep_items": [],
            "possible_effects": [],
            "recommended_actions": [],
            "estimated_reclaimable_bytes": 999,
            "requires_manual_review": true,
            "evidence_notes": [],
            "warnings": [],
            "suggested_scaffold": null,
            "response_language": "zh-CN",
            "structured_output": true,
            "response_mode": "structured_json"
        }))
        .unwrap();

        let finalized = finalize_advisor_response(
            response,
            &root,
            &ProtectionPolicy::default(),
            &RiskAssessment::default(),
        );

        assert_eq!(finalized.estimated_reclaimable_bytes, Some(10));
    }

    #[test]
    fn cleanup_preview_rejects_an_unknown_whole_directory_but_accepts_a_direct_child() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("unknown-root");
        fs::create_dir_all(&root).unwrap();
        let file = root.join("specific.tmp");
        let nested = root.join("nested").join("deep.tmp");
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(&file, b"1234").unwrap();
        fs::write(&nested, b"12").unwrap();

        let whole = preview_cleanup_impl(
            vec![CleanupCandidateInput {
                path: root.to_string_lossy().into_owned(),
                basis: CleanupBasis::UserSelected,
                selection_root: root.to_string_lossy().into_owned(),
            }],
            pinkbin_executor::Action::Quarantine,
            &[],
            &ProtectionPolicy::default(),
        );
        assert!(whole.is_err());

        let specific = preview_cleanup_impl(
            vec![CleanupCandidateInput {
                path: file.to_string_lossy().into_owned(),
                basis: CleanupBasis::UserSelected,
                selection_root: root.to_string_lossy().into_owned(),
            }],
            pinkbin_executor::Action::Quarantine,
            &[],
            &ProtectionPolicy::default(),
        )
        .unwrap();
        assert_eq!(specific.total_processed_bytes, 4);
        assert_eq!(specific.items[0].basis, CleanupBasis::UserSelected);

        let nested_specific = preview_cleanup_impl(
            vec![CleanupCandidateInput {
                path: nested.to_string_lossy().into_owned(),
                basis: CleanupBasis::UserSelected,
                selection_root: root.to_string_lossy().into_owned(),
            }],
            pinkbin_executor::Action::Quarantine,
            &[],
            &ProtectionPolicy::default(),
        )
        .unwrap();
        assert_eq!(nested_specific.total_processed_bytes, 2);
    }

    #[test]
    fn cleanup_preview_becomes_stale_when_a_selected_file_changes() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let file = root.join("specific.tmp");
        fs::write(&file, b"1").unwrap();
        let preview = preview_cleanup_impl(
            vec![CleanupCandidateInput {
                path: file.to_string_lossy().into_owned(),
                basis: CleanupBasis::UserSelected,
                selection_root: root.to_string_lossy().into_owned(),
            }],
            pinkbin_executor::Action::Quarantine,
            &[],
            &ProtectionPolicy::default(),
        )
        .unwrap();
        fs::write(&file, b"changed").unwrap();

        assert!(validate_cleanup_preview(&preview, &[], &ProtectionPolicy::default()).is_err());
    }
}
