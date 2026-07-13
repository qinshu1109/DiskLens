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
    let mut successful_entries = Vec::new();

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
                if !dry_run {
                    successful_entries.push(entry.clone());
                }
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

    if !successful_entries.is_empty() {
        write_log(undo_log, &successful_entries)?;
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
    Ok(())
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

fn write_log(undo_log: &Path, entries: &[UndoEntry]) -> anyhow::Result<()> {
    if let Some(parent) = undo_log.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(undo_log)?;
    for e in entries {
        writeln!(f, "{}", serde_json::to_string(e)?)?;
    }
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
}
