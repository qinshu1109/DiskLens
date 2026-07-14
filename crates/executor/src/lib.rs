//! Performs cleanup actions safely. Recycle (default), quarantine, or permanent delete.
//! Every action is appended to `undo.jsonl`.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Recycle,
    Quarantine,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub action: Action,
    pub paths: Vec<PathBuf>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoEntry {
    pub operation_id: String,
    pub timestamp: String,
    pub action: Action,
    pub source: PathBuf,
    pub destination: Option<PathBuf>,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct ProtectedPath {
    path: PathBuf,
    reason: String,
    descendants: bool,
}

impl ProtectedPath {
    pub fn exact(path: impl Into<PathBuf>, reason: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            reason: reason.into(),
            descendants: false,
        }
    }

    pub fn subtree(path: impl Into<PathBuf>, reason: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            reason: reason.into(),
            descendants: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProtectionPolicy {
    rules: Vec<ProtectedPath>,
}

impl ProtectionPolicy {
    pub fn new(rules: Vec<ProtectedPath>) -> Self {
        Self { rules }
    }

    pub fn protection_reason(&self, path: &Path) -> Option<String> {
        if !path.is_absolute() {
            return Some("cleanup paths must be absolute".into());
        }
        if path.parent().is_none() {
            return Some("drive or filesystem root is protected".into());
        }

        let candidate = comparable_path(path);
        self.rules.iter().find_map(|rule| {
            let protected = comparable_path(&rule.path);
            let matches = candidate == protected
                || (rule.descendants
                    && candidate
                        .strip_prefix(&protected)
                        .is_some_and(|suffix| suffix.starts_with(['\\', '/'])));
            matches.then(|| rule.reason.clone())
        })
    }

    fn validate_plan(&self, plan: &Plan) -> anyhow::Result<()> {
        anyhow::ensure!(
            plan.action != Action::Delete,
            "permanent delete is not available in the desktop app"
        );
        anyhow::ensure!(!plan.paths.is_empty(), "cleanup plan is empty");
        for path in &plan.paths {
            anyhow::ensure!(
                path.exists(),
                "cleanup path does not exist: {}",
                path.display()
            );
            if let Some(reason) = self.protection_reason(path) {
                anyhow::bail!("protected path rejected ({}): {}", reason, path.display());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemResult {
    pub path: PathBuf,
    pub success: bool,
    pub released_bytes: u64,
    pub error: Option<String>,
    pub entry: Option<UndoEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionReport {
    pub operation_id: String,
    pub dry_run: bool,
    pub results: Vec<ItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupHistoryItem {
    pub item_id: String,
    pub source: PathBuf,
    pub destination: Option<PathBuf>,
    pub success: bool,
    pub processed_bytes: u64,
    pub error: Option<String>,
    pub restored: bool,
    pub restored_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupOperation {
    pub operation_id: String,
    pub timestamp: String,
    pub action: Action,
    pub reason: String,
    pub item_count: usize,
    pub success_count: usize,
    pub failure_count: usize,
    pub processed_bytes: u64,
    pub actual_free_space_change: Option<i64>,
    pub can_auto_restore: bool,
    pub items: Vec<CleanupHistoryItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreResult {
    pub operation_id: String,
    pub item_id: String,
    pub source: PathBuf,
    pub restored: bool,
    pub restored_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct OperationRecordV2 {
    version: u32,
    event: String,
    operation: CleanupOperation,
}

#[derive(Debug, Serialize, Deserialize)]
struct RestoreRecordV2 {
    version: u32,
    event: String,
    operation_id: String,
    item_id: String,
    restored_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct DiskObservationRecordV2 {
    version: u32,
    event: String,
    operation_id: String,
    free_before: u64,
    free_after: u64,
    actual_free_space_change: i64,
}

pub fn execute(
    plan: &Plan,
    dry_run: bool,
    undo_log: &Path,
    quarantine_root: &Path,
) -> anyhow::Result<Vec<UndoEntry>> {
    let report = execute_report(
        plan,
        dry_run,
        undo_log,
        quarantine_root,
        &ProtectionPolicy::default(),
    )?;
    Ok(report
        .results
        .into_iter()
        .filter_map(|result| result.entry)
        .collect())
}

pub fn execute_report(
    plan: &Plan,
    dry_run: bool,
    undo_log: &Path,
    quarantine_root: &Path,
    policy: &ProtectionPolicy,
) -> anyhow::Result<ExecutionReport> {
    policy.validate_plan(plan)?;
    let operation_id = format!(
        "{}-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
        std::process::id()
    );
    let mut results = Vec::with_capacity(plan.paths.len());

    if !dry_run && plan.action == Action::Quarantine {
        std::fs::create_dir_all(quarantine_root)?;
    }

    for (index, path) in plan.paths.iter().enumerate() {
        let measured_bytes = measure_path(path);
        let action_result: anyhow::Result<Option<PathBuf>> = if dry_run {
            Ok(None)
        } else {
            match plan.action {
                Action::Recycle => trash::delete(path).map(|()| None).map_err(Into::into),
                Action::Quarantine => {
                    let leaf = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| "item".into());
                    let destination =
                        quarantine_root.join(format!("{operation_id}-{index}-{leaf}"));
                    std::fs::rename(path, &destination)
                        .or_else(|error| {
                            tracing::warn!(
                                "rename failed ({}); falling back to copy+remove",
                                error
                            );
                            copy_then_remove(path, &destination)
                        })
                        .map(|()| Some(destination))
                        .map_err(Into::into)
                }
                Action::Delete => unreachable!("permanent delete is rejected by policy"),
            }
        };

        match action_result {
            Ok(destination) => {
                let entry = UndoEntry {
                    operation_id: operation_id.clone(),
                    timestamp: chrono::Utc::now().to_rfc3339(),
                    action: plan.action,
                    source: path.clone(),
                    destination,
                    reason: if dry_run {
                        format!("dry-run: {}", plan.reason)
                    } else {
                        plan.reason.clone()
                    },
                };
                results.push(ItemResult {
                    path: path.clone(),
                    success: true,
                    released_bytes: measured_bytes,
                    error: None,
                    entry: Some(entry),
                });
            }
            Err(error) => results.push(ItemResult {
                path: path.clone(),
                success: false,
                released_bytes: 0,
                error: Some(error.to_string()),
                entry: None,
            }),
        }
    }

    if !dry_run {
        let items = results
            .iter()
            .enumerate()
            .map(|(index, result)| CleanupHistoryItem {
                item_id: format!("{operation_id}:{index}"),
                source: result.path.clone(),
                destination: result
                    .entry
                    .as_ref()
                    .and_then(|entry| entry.destination.clone()),
                success: result.success,
                processed_bytes: result.released_bytes,
                error: result.error.clone(),
                restored: false,
                restored_at: None,
            })
            .collect::<Vec<_>>();
        let success_count = items.iter().filter(|item| item.success).count();
        let operation = CleanupOperation {
            operation_id: operation_id.clone(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            action: plan.action,
            reason: plan.reason.clone(),
            item_count: items.len(),
            success_count,
            failure_count: items.len().saturating_sub(success_count),
            processed_bytes: items
                .iter()
                .map(|item| item.processed_bytes)
                .fold(0_u64, u64::saturating_add),
            actual_free_space_change: None,
            can_auto_restore: plan.action == Action::Quarantine && success_count > 0,
            items,
        };
        append_json_line(
            undo_log,
            &OperationRecordV2 {
                version: 2,
                event: "operation".into(),
                operation,
            },
        )?;
    }
    Ok(ExecutionReport {
        operation_id,
        dry_run,
        results,
    })
}

fn measure_path(path: &Path) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.file_type().is_symlink() {
        return 0;
    }
    if metadata.is_file() {
        return metadata.len();
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| measure_path(&entry.path()))
        .fold(0, u64::saturating_add)
}

pub fn restore_quarantine(entry: &UndoEntry, policy: &ProtectionPolicy) -> anyhow::Result<()> {
    anyhow::ensure!(
        entry.action == Action::Quarantine,
        "only quarantine entries can be restored automatically"
    );
    anyhow::ensure!(
        !entry.source.exists(),
        "restore destination already exists: {}",
        entry.source.display()
    );
    if let Some(reason) = policy.protection_reason(&entry.source) {
        anyhow::bail!(
            "protected restore destination rejected ({}): {}",
            reason,
            entry.source.display()
        );
    }
    let quarantined = entry
        .destination
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("quarantine entry has no destination"))?;
    anyhow::ensure!(quarantined.exists(), "quarantined item no longer exists");
    if let Some(parent) = entry.source.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(quarantined, &entry.source).or_else(|error| {
        tracing::warn!(
            "restore rename failed ({}); falling back to copy+remove",
            error
        );
        copy_then_remove(quarantined, &entry.source)
    })?;
    anyhow::ensure!(entry.source.exists(), "restore verification failed");
    Ok(())
}

pub fn list_cleanup_history(undo_log: &Path) -> anyhow::Result<Vec<CleanupOperation>> {
    if !undo_log.exists() {
        return Ok(Vec::new());
    }
    let content = std::fs::read_to_string(undo_log)?;
    let mut operations = Vec::<CleanupOperation>::new();
    let mut operation_index = std::collections::HashMap::<String, usize>::new();
    let mut restores = Vec::<RestoreRecordV2>::new();
    let mut observations = Vec::<DiskObservationRecordV2>::new();

    for line in content.lines().filter(|line| !line.trim().is_empty()) {
        let value: serde_json::Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!("skipping invalid cleanup history line: {error}");
                continue;
            }
        };
        if value.get("version").and_then(|value| value.as_u64()) == Some(2) {
            match value.get("event").and_then(|value| value.as_str()) {
                Some("operation") => {
                    let record: OperationRecordV2 = serde_json::from_value(value)?;
                    let index = operations.len();
                    operation_index.insert(record.operation.operation_id.clone(), index);
                    operations.push(record.operation);
                }
                Some("restore") => restores.push(serde_json::from_value(value)?),
                Some("disk_observation") => observations.push(serde_json::from_value(value)?),
                _ => tracing::warn!("skipping unknown cleanup history event"),
            }
            continue;
        }

        let entry: UndoEntry = match serde_json::from_value(value) {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!("skipping incompatible legacy history line: {error}");
                continue;
            }
        };
        let index = if let Some(index) = operation_index.get(&entry.operation_id).copied() {
            index
        } else {
            let index = operations.len();
            operation_index.insert(entry.operation_id.clone(), index);
            operations.push(CleanupOperation {
                operation_id: entry.operation_id.clone(),
                timestamp: entry.timestamp.clone(),
                action: entry.action,
                reason: entry.reason.clone(),
                item_count: 0,
                success_count: 0,
                failure_count: 0,
                processed_bytes: 0,
                actual_free_space_change: None,
                can_auto_restore: false,
                items: Vec::new(),
            });
            index
        };
        let operation = &mut operations[index];
        let item_id = format!("{}:{}", entry.operation_id, operation.items.len());
        operation.items.push(CleanupHistoryItem {
            item_id,
            source: entry.source,
            destination: entry.destination,
            success: true,
            processed_bytes: 0,
            error: None,
            restored: false,
            restored_at: None,
        });
        operation.item_count += 1;
        operation.success_count += 1;
    }

    for restore in restores {
        if let Some(operation) = operation_index
            .get(&restore.operation_id)
            .and_then(|index| operations.get_mut(*index))
        {
            if let Some(item) = operation
                .items
                .iter_mut()
                .find(|item| item.item_id == restore.item_id)
            {
                item.restored = true;
                item.restored_at = Some(restore.restored_at);
            }
        }
    }
    for observation in observations {
        if let Some(operation) = operation_index
            .get(&observation.operation_id)
            .and_then(|index| operations.get_mut(*index))
        {
            operation.actual_free_space_change = Some(observation.actual_free_space_change);
        }
    }
    for operation in &mut operations {
        operation.can_auto_restore = operation.action == Action::Quarantine
            && operation.items.iter().any(|item| {
                item.success
                    && !item.restored
                    && item.destination.as_deref().is_some_and(Path::exists)
            });
    }
    operations.sort_by(|left, right| right.timestamp.cmp(&left.timestamp));
    Ok(operations)
}

pub fn record_disk_observation(
    undo_log: &Path,
    operation_id: &str,
    free_before: u64,
    free_after: u64,
) -> anyhow::Result<()> {
    let change =
        (free_after as i128 - free_before as i128).clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    append_json_line(
        undo_log,
        &DiskObservationRecordV2 {
            version: 2,
            event: "disk_observation".into(),
            operation_id: operation_id.into(),
            free_before,
            free_after,
            actual_free_space_change: change,
        },
    )
}

pub fn restore_quarantine_item(
    undo_log: &Path,
    operation_id: &str,
    item_id: &str,
    policy: &ProtectionPolicy,
) -> anyhow::Result<RestoreResult> {
    let history = list_cleanup_history(undo_log)?;
    let operation = history
        .iter()
        .find(|operation| operation.operation_id == operation_id)
        .ok_or_else(|| anyhow::anyhow!("cleanup operation not found"))?;
    anyhow::ensure!(
        operation.action == Action::Quarantine,
        "recycle operations must be restored from Windows Recycle Bin"
    );
    let item = operation
        .items
        .iter()
        .find(|item| item.item_id == item_id)
        .ok_or_else(|| anyhow::anyhow!("cleanup history item not found"))?;
    anyhow::ensure!(item.success, "failed cleanup items cannot be restored");
    anyhow::ensure!(!item.restored, "cleanup item was already restored");
    let entry = UndoEntry {
        operation_id: operation.operation_id.clone(),
        timestamp: operation.timestamp.clone(),
        action: operation.action,
        source: item.source.clone(),
        destination: item.destination.clone(),
        reason: operation.reason.clone(),
    };
    restore_quarantine(&entry, policy)?;
    let restored_at = chrono::Utc::now().to_rfc3339();
    append_json_line(
        undo_log,
        &RestoreRecordV2 {
            version: 2,
            event: "restore".into(),
            operation_id: operation_id.into(),
            item_id: item_id.into(),
            restored_at: restored_at.clone(),
        },
    )?;
    Ok(RestoreResult {
        operation_id: operation_id.into(),
        item_id: item_id.into(),
        source: item.source.clone(),
        restored: true,
        restored_at,
    })
}

fn comparable_path(path: &Path) -> String {
    let normalized = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = normalized.to_string_lossy().replace('/', "\\");
    if cfg!(windows) {
        text.trim_end_matches('\\').to_lowercase()
    } else {
        text.trim_end_matches('\\').to_string()
    }
}

#[cfg(test)]
fn write_log(undo_log: &Path, entries: &[UndoEntry]) -> anyhow::Result<()> {
    for e in entries {
        append_json_line(undo_log, e)?;
    }
    Ok(())
}

fn append_json_line(path: &Path, value: &impl Serialize) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", serde_json::to_string(value)?)?;
    file.sync_data()?;
    Ok(())
}

fn copy_then_remove(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        copy_dir_recursive(src, dst)?;
        std::fs::remove_dir_all(src)?;
    } else {
        std::fs::copy(src, dst)?;
        std::fs::remove_file(src)?;
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let p = entry.path();
        let d = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &d)?;
        } else {
            std::fs::copy(&p, &d)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(root: &Path) -> ProtectionPolicy {
        ProtectionPolicy::new(vec![ProtectedPath::subtree(
            root.join("protected"),
            "test protected tree",
        )])
    }

    #[test]
    fn protected_descendant_is_rejected_before_dry_run() {
        let temp = tempfile::tempdir().unwrap();
        let protected = temp.path().join("protected").join("child");
        std::fs::create_dir_all(&protected).unwrap();
        let plan = Plan {
            action: Action::Recycle,
            paths: vec![protected],
            reason: "test".into(),
        };

        let error = execute_report(
            &plan,
            true,
            &temp.path().join("undo.jsonl"),
            &temp.path().join("quarantine"),
            &policy(temp.path()),
        )
        .unwrap_err();

        assert!(error.to_string().contains("test protected tree"));
        assert!(!temp.path().join("undo.jsonl").exists());
    }

    #[test]
    fn permanent_delete_is_not_an_allowed_app_action() {
        let temp = tempfile::tempdir().unwrap();
        let item = temp.path().join("cache.bin");
        std::fs::write(&item, b"x").unwrap();
        let plan = Plan {
            action: Action::Delete,
            paths: vec![item.clone()],
            reason: "test".into(),
        };

        let error = execute_report(
            &plan,
            false,
            &temp.path().join("undo.jsonl"),
            &temp.path().join("quarantine"),
            &ProtectionPolicy::default(),
        )
        .unwrap_err();

        assert!(error.to_string().contains("permanent delete"));
        assert!(item.exists());
    }

    #[test]
    fn dry_run_has_an_operation_id_and_does_not_write_history() {
        let temp = tempfile::tempdir().unwrap();
        let item = temp.path().join("cache.bin");
        std::fs::write(&item, b"x").unwrap();
        let log = temp.path().join("undo.jsonl");
        let report = execute_report(
            &Plan {
                action: Action::Recycle,
                paths: vec![item],
                reason: "test".into(),
            },
            true,
            &log,
            &temp.path().join("quarantine"),
            &ProtectionPolicy::default(),
        )
        .unwrap();

        assert!(!report.operation_id.is_empty());
        assert_eq!(report.results.len(), 1);
        assert!(report.results[0].success);
        assert_eq!(report.results[0].released_bytes, 1);
        assert!(!log.exists());
    }

    #[test]
    fn quarantine_can_be_undone_in_an_isolated_directory() {
        let temp = tempfile::tempdir().unwrap();
        let item = temp.path().join("safe-cache");
        std::fs::create_dir(&item).unwrap();
        std::fs::write(item.join("data.bin"), b"payload").unwrap();
        let report = execute_report(
            &Plan {
                action: Action::Quarantine,
                paths: vec![item.clone()],
                reason: "test substitute".into(),
            },
            false,
            &temp.path().join("undo.jsonl"),
            &temp.path().join("quarantine"),
            &ProtectionPolicy::default(),
        )
        .unwrap();

        assert!(!item.exists());
        let entry = report.results[0].entry.as_ref().unwrap();
        restore_quarantine(entry, &ProtectionPolicy::default()).unwrap();
        assert_eq!(std::fs::read(item.join("data.bin")).unwrap(), b"payload");
    }

    #[test]
    fn quarantine_history_restores_by_operation_and_item_id() {
        let temp = tempfile::tempdir().unwrap();
        let item = temp.path().join("safe-cache");
        std::fs::create_dir(&item).unwrap();
        std::fs::write(item.join("data.bin"), b"payload").unwrap();
        let log = temp.path().join("undo.jsonl");
        let report = execute_report(
            &Plan {
                action: Action::Quarantine,
                paths: vec![item.clone()],
                reason: "history test".into(),
            },
            false,
            &log,
            &temp.path().join("quarantine"),
            &ProtectionPolicy::default(),
        )
        .unwrap();

        let history = list_cleanup_history(&log).unwrap();
        assert_eq!(history.len(), 1);
        assert!(history[0].can_auto_restore);
        assert_eq!(history[0].items[0].processed_bytes, 7);
        let restored = restore_quarantine_item(
            &log,
            &report.operation_id,
            &history[0].items[0].item_id,
            &ProtectionPolicy::default(),
        )
        .unwrap();

        assert!(restored.restored);
        assert!(item.exists());
        let history = list_cleanup_history(&log).unwrap();
        assert!(history[0].items[0].restored);
        assert!(!history[0].can_auto_restore);
    }

    #[test]
    fn legacy_recycle_history_is_never_marked_app_restorable() {
        let temp = tempfile::tempdir().unwrap();
        let log = temp.path().join("undo.jsonl");
        write_log(
            &log,
            &[UndoEntry {
                operation_id: "legacy-recycle".into(),
                timestamp: "2026-01-01T00:00:00Z".into(),
                action: Action::Recycle,
                source: temp.path().join("already-recycled.bin"),
                destination: None,
                reason: "legacy".into(),
            }],
        )
        .unwrap();

        let history = list_cleanup_history(&log).unwrap();
        assert_eq!(history.len(), 1);
        assert!(!history[0].can_auto_restore);
        assert!(restore_quarantine_item(
            &log,
            "legacy-recycle",
            &history[0].items[0].item_id,
            &ProtectionPolicy::default(),
        )
        .is_err());
    }
}
