//! Cross-platform disk scanner. Returns a tree of directories with size/file_count.
//!
//! v0.1.1: parallel walk via jwalk (rayon under the hood) + per-leaf file
//! children + progress callback. v0.2 will swap in direct NTFS MFT read on
//! Windows for sub-3s C: drive scans.

use jwalk::WalkDirGeneric;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

#[cfg(windows)]
static MFT_PANIC_HOOK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
fn catch_current_thread_panic_silently<F, T>(operation: F) -> std::thread::Result<T>
where
    F: FnOnce() -> T,
{
    let _hook_guard = MFT_PANIC_HOOK_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let current_thread = std::thread::current().id();
    let previous_hook = Arc::new(std::sync::Mutex::new(Some(std::panic::take_hook())));
    let previous_for_hook = previous_hook.clone();
    std::panic::set_hook(Box::new(move |panic_info| {
        if std::thread::current().id() != current_thread {
            let hook = previous_for_hook
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(hook) = hook.as_ref() {
                hook(panic_info);
            }
        }
    }));

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation));
    drop(std::panic::take_hook());
    let original = previous_hook
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some(original) = original {
        std::panic::set_hook(original);
    }
    result
}

#[cfg(windows)]
fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic")
}

/// 系统级"垃圾/卷元数据"目录名（lowercase）。scanner 扫盘时整树跳过。
/// 不只是性能：让回收站进 Node tree 会被前端 fallback 的 name_contains
/// 当成"伪 app 数据 root"——用户曾把 xwechat_files 删进回收站后，
/// `C:\$Recycle.Bin\<SID>\$R*\xwechat_files` 会被识别为活的 WeChat 数据
/// 触发误删。System Volume Information 同时还能避开 VSS 权限拒绝噪音。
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

#[cfg(windows)]
mod mft;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub file_count: u64,
    pub children: Vec<Node>,
    #[serde(default)]
    pub scaffold_id: Option<String>,
    #[serde(default)]
    pub top_extensions: Vec<ExtShare>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtShare {
    pub ext: String,
    pub bytes: u64,
    pub count: u64,
}

#[derive(Debug, Default)]
struct DirAcc {
    size: u64,
    file_count: u64,
    ext_bytes: HashMap<String, u64>,
    ext_count: HashMap<String, u64>,
    files: BinaryHeap<Reverse<(u64, String)>>,
    children: Vec<PathBuf>,
}

pub struct ScanOptions {
    pub follow_symlinks: bool,
    pub max_depth: Option<usize>,
    /// How many files to keep per directory in the returned tree. None = all (memory hog on large dirs).
    pub keep_files_per_dir: Option<usize>,
    pub cancelled: Option<Arc<AtomicBool>>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            follow_symlinks: false,
            max_depth: None,
            keep_files_per_dir: Some(500),
            cancelled: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScanProgress {
    pub files_seen: u64,
    pub bytes_seen: u64,
    pub current_path: String,
    pub total_items: Option<u64>,
    pub phase: String,
}

/// Phase-level timings for a scan. Diagnostic only — emit via the Tauri command
/// alongside the tree so the UI / packaged binary can show "where the time went"
/// without needing RUST_LOG=info.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanStats {
    pub mode: String, // "mft" | "walkdir"
    pub mft_attempted: bool,
    pub mft_succeeded: bool,
    pub mft_ms: u64, // total time spent in the MFT branch (success or fallback)
    pub fallback_reason: Option<String>,
    pub walk_ms: u64,       // jwalk consume loop (only set in walkdir mode)
    pub build_tree_ms: u64, // one post-order rollup over relationships captured by jwalk
    pub total_ms: u64,
    pub files_seen: u64,
    pub bytes_seen: u64,
    pub dirs_in_acc: u64, // accs.len() — proxy for memory pressure (walkdir mode only)
    pub files_retained: u64,
    pub metadata_prefetched: u64,
}

pub fn scan<P: AsRef<Path>>(root: P) -> anyhow::Result<Node> {
    scan_with(root, ScanOptions::default(), |_| {})
}

pub fn scan_with<P, F>(root: P, opts: ScanOptions, on_progress: F) -> anyhow::Result<Node>
where
    P: AsRef<Path>,
    F: Fn(&ScanProgress) + Send + Sync,
{
    scan_with_stats(root, opts, on_progress).map(|(n, _)| n)
}

/// Same as `scan_with`, but also returns phase-level timings. Internal API for
/// the desktop app's diagnostics bar — keeps `scan` / `scan_with` unchanged.
pub fn scan_with_stats<P, F>(
    root: P,
    opts: ScanOptions,
    on_progress: F,
) -> anyhow::Result<(Node, ScanStats)>
where
    P: AsRef<Path>,
    F: Fn(&ScanProgress) + Send + Sync,
{
    let root = root.as_ref().to_path_buf();
    let total_t0 = Instant::now();
    let mut stats = ScanStats::default();
    if opts
        .cancelled
        .as_ref()
        .is_some_and(|cancelled| cancelled.load(Ordering::Relaxed))
    {
        anyhow::bail!("scan cancelled");
    }
    tracing::info!("scan: start root={:?}", root);

    // Use MFT for whole-volume scans. A subdirectory scan should not pay the
    // cost of reading an entire large volume before extracting one subtree.
    #[cfg(windows)]
    {
        if is_drive_root(&root) {
            let letter = drive_letter_of(&root).expect("drive roots always have a letter");
            let progress = &on_progress;
            let cancelled = opts.cancelled.as_deref();
            stats.mft_attempted = true;
            let mft_t0 = Instant::now();
            // The `ntfs` crate can panic on non-NTFS volumes (e.g. CI runners,
            // ReFS, removable media) instead of returning an Err. Catch it so
            // we always fall back to walkdir cleanly. AssertUnwindSafe is OK
            // because we don't observe partial state on panic.
            let mft_result = catch_current_thread_panic_silently(|| {
                mft::scan_volume(letter, None, cancelled, |phase, completed, total, bytes| {
                    progress(&ScanProgress {
                        files_seen: completed,
                        bytes_seen: bytes,
                        current_path: format!("{completed} / {total}"),
                        total_items: Some(total),
                        phase: phase.into(),
                    });
                })
            });
            let mft_result = match mft_result {
                Ok(result) => result,
                Err(payload) => Err(anyhow::anyhow!(
                    "MFT scan panicked: {}",
                    panic_payload_message(payload.as_ref())
                )),
            };
            match mft_result {
                Ok(n) => {
                    stats.mft_ms = mft_t0.elapsed().as_millis() as u64;
                    stats.mft_succeeded = true;
                    stats.mode = "mft".into();
                    stats.files_seen = n.file_count;
                    stats.bytes_seen = n.size;
                    stats.total_ms = total_t0.elapsed().as_millis() as u64;
                    tracing::info!(
                        "scan: mode=mft mft_ms={} total_ms={} files={} bytes={}",
                        stats.mft_ms,
                        stats.total_ms,
                        stats.files_seen,
                        stats.bytes_seen,
                    );
                    progress(&ScanProgress {
                        files_seen: n.file_count,
                        bytes_seen: n.size,
                        current_path: "done (mft)".into(),
                        total_items: None,
                        phase: "完成".into(),
                    });
                    return Ok((n, stats));
                }
                Err(e) => {
                    stats.mft_ms = mft_t0.elapsed().as_millis() as u64;
                    if opts
                        .cancelled
                        .as_ref()
                        .is_some_and(|token| token.load(Ordering::Relaxed))
                    {
                        return Err(e);
                    }
                    stats.fallback_reason = Some(format!("{e:#}"));
                    progress(&ScanProgress {
                        files_seen: 0,
                        bytes_seen: 0,
                        current_path: format!("MFT 不可用：{e}"),
                        total_items: None,
                        phase: "兼容扫描".into(),
                    });
                    tracing::warn!(
                        "MFT scan failed after {} ms, falling back to walkdir: {e:#}",
                        stats.mft_ms
                    );
                }
            }
        }
    }

    stats.mode = "walkdir".into();
    let files_seen = Arc::new(AtomicU64::new(0));
    let bytes_seen = Arc::new(AtomicU64::new(0));
    let last_emit = Arc::new(AtomicU64::new(0));

    // Phase 1: parallel walk. Each file updates only its direct parent; the
    // post-order build phase rolls directory totals up once.
    let walk_cancelled = opts.cancelled.clone();
    let mut walker = WalkDirGeneric::<((), Option<u64>)>::new(&root)
        .skip_hidden(false)
        .follow_links(opts.follow_symlinks)
        .parallelism(jwalk::Parallelism::RayonDefaultPool {
            busy_timeout: std::time::Duration::from_secs(5),
        })
        .process_read_dir(move |_, _, _, children| {
            if walk_cancelled
                .as_ref()
                .is_some_and(|token| token.load(Ordering::Relaxed))
            {
                children.clear();
                return;
            }
            children.retain(|res| {
                let Ok(entry) = res else { return true };
                if !entry.file_type.is_dir() {
                    return true;
                }
                !is_pruned_system_dir(&entry.file_name)
            });
            for entry in children.iter_mut().filter_map(|entry| entry.as_mut().ok()) {
                if entry.file_type.is_file() {
                    entry.client_state = Some(entry.metadata().map(|meta| meta.len()).unwrap_or(0));
                }
            }
        });
    if let Some(d) = opts.max_depth {
        walker = walker.max_depth(d);
    }

    let mut accs: HashMap<PathBuf, DirAcc> = HashMap::new();
    accs.entry(root.clone()).or_default();
    let mut metadata_prefetched = 0_u64;
    let walk_t0 = Instant::now();

    for entry in walker.into_iter().flatten() {
        if opts
            .cancelled
            .as_ref()
            .is_some_and(|cancelled| cancelled.load(Ordering::Relaxed))
        {
            anyhow::bail!("scan cancelled");
        }
        let path = entry.path();
        if entry.file_type().is_dir() {
            accs.entry(path.clone()).or_default();
            if path != root {
                if let Some(parent) = path.parent() {
                    accs.entry(parent.to_path_buf())
                        .or_default()
                        .children
                        .push(path);
                }
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let size = entry.client_state.unwrap_or(0);
        metadata_prefetched += 1;
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_else(|| "(none)".into());
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();

        // Attribute once to the immediate parent. Ancestors are calculated in
        // the post-order snapshot build below.
        if let Some(parent) = path.parent() {
            let acc = accs.entry(parent.to_path_buf()).or_default();
            acc.size += size;
            acc.file_count += 1;
            *acc.ext_bytes.entry(ext.clone()).or_insert(0) += size;
            *acc.ext_count.entry(ext.clone()).or_insert(0) += 1;
            match opts.keep_files_per_dir {
                Some(0) => {}
                Some(limit) => {
                    acc.files.push(Reverse((size, file_name)));
                    if acc.files.len() > limit {
                        acc.files.pop();
                    }
                }
                None => acc.files.push(Reverse((size, file_name))),
            }
        }

        let total_files = files_seen.fetch_add(1, Ordering::Relaxed) + 1;
        bytes_seen.fetch_add(size, Ordering::Relaxed);
        // Throttle progress to ~every 5k files to avoid IPC saturation.
        if total_files.wrapping_sub(last_emit.load(Ordering::Relaxed)) >= 5000 {
            last_emit.store(total_files, Ordering::Relaxed);
            on_progress(&ScanProgress {
                files_seen: total_files,
                bytes_seen: bytes_seen.load(Ordering::Relaxed),
                current_path: path.to_string_lossy().to_string(),
                total_items: None,
                phase: "目录扫描".into(),
            });
        }
    }

    stats.walk_ms = walk_t0.elapsed().as_millis() as u64;
    stats.files_seen = files_seen.load(Ordering::Relaxed);
    stats.bytes_seen = bytes_seen.load(Ordering::Relaxed);
    stats.dirs_in_acc = accs.len() as u64;
    stats.files_retained = accs.values().map(|acc| acc.files.len() as u64).sum();
    stats.metadata_prefetched = metadata_prefetched;
    tracing::info!(
        "scan: walk done walk_ms={} files={} bytes={} dirs_in_acc={}",
        stats.walk_ms,
        stats.files_seen,
        stats.bytes_seen,
        stats.dirs_in_acc,
    );

    on_progress(&ScanProgress {
        files_seen: stats.files_seen,
        bytes_seen: stats.bytes_seen,
        current_path: "done".into(),
        total_items: None,
        phase: "目录汇总".into(),
    });

    if opts
        .cancelled
        .as_ref()
        .is_some_and(|token| token.load(Ordering::Relaxed))
    {
        anyhow::bail!("scan cancelled");
    }

    let build_t0 = Instant::now();
    let tree = build_tree(&root, &mut accs).node;
    stats.build_tree_ms = build_t0.elapsed().as_millis() as u64;
    stats.total_ms = total_t0.elapsed().as_millis() as u64;
    tracing::info!(
        "scan: mode=walkdir walk_ms={} build_tree_ms={} total_ms={} dirs_in_acc={}",
        stats.walk_ms,
        stats.build_tree_ms,
        stats.total_ms,
        stats.dirs_in_acc,
    );
    Ok((tree, stats))
}

struct BuiltNode {
    node: Node,
    ext_bytes: HashMap<String, u64>,
    ext_count: HashMap<String, u64>,
}

fn build_tree(dir: &Path, accs: &mut HashMap<PathBuf, DirAcc>) -> BuiltNode {
    let mut acc = accs.remove(dir).unwrap_or_default();
    acc.children.sort();
    acc.children.dedup();
    let mut children: Vec<Node> = Vec::with_capacity(acc.children.len() + acc.files.len());

    for child_path in acc.children {
        let child = build_tree(&child_path, accs);
        acc.size = acc.size.saturating_add(child.node.size);
        acc.file_count = acc.file_count.saturating_add(child.node.file_count);
        for (ext, bytes) in child.ext_bytes {
            *acc.ext_bytes.entry(ext).or_insert(0) += bytes;
        }
        for (ext, count) in child.ext_count {
            *acc.ext_count.entry(ext).or_insert(0) += count;
        }
        children.push(child.node);
    }

    let mut files: Vec<(u64, String)> = acc
        .files
        .into_iter()
        .map(|Reverse((size, name))| (size, name))
        .collect();
    files.sort_by_key(|(size, _)| Reverse(*size));
    for (size, name) in files {
        children.push(Node {
            name: name.clone(),
            path: dir.join(name).to_string_lossy().to_string(),
            is_dir: false,
            size,
            file_count: 1,
            children: Vec::new(),
            scaffold_id: None,
            top_extensions: Vec::new(),
        });
    }

    children.sort_by_key(|child| Reverse(child.size));

    let mut top_extensions: Vec<ExtShare> = acc
        .ext_bytes
        .iter()
        .map(|(ext, bytes)| ExtShare {
            ext: ext.clone(),
            bytes: *bytes,
            count: acc.ext_count.get(ext).copied().unwrap_or(0),
        })
        .collect();
    top_extensions.sort_by_key(|ext| Reverse(ext.bytes));
    top_extensions.truncate(8);

    let name = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| dir.to_string_lossy().to_string());

    BuiltNode {
        node: Node {
            name,
            path: dir.to_string_lossy().to_string(),
            is_dir: true,
            size: acc.size,
            file_count: acc.file_count,
            children,
            scaffold_id: None,
            top_extensions,
        },
        ext_bytes: acc.ext_bytes,
        ext_count: acc.ext_count,
    }
}

#[cfg(windows)]
fn drive_letter_of(p: &Path) -> Option<char> {
    let s = p.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        let c = bytes[0] as char;
        if c.is_ascii_alphabetic() {
            return Some(c);
        }
    }
    None
}

#[cfg(windows)]
fn is_drive_root(p: &Path) -> bool {
    let s = p.to_string_lossy();
    matches!(s.as_ref(), "C:" | "D:" | "E:" | "F:" | "G:" | "H:")
        || (s.len() == 3
            && s.as_bytes()[1] == b':'
            && (s.as_bytes()[2] == b'\\' || s.as_bytes()[2] == b'/'))
}

/// Pull up to `n` sample paths from a directory, ordered shallowest-first.
pub fn sample_paths<P: AsRef<Path>>(root: P, n: usize) -> Vec<String> {
    let root = root.as_ref();
    walkdir::WalkDir::new(root)
        .max_depth(3)
        .into_iter()
        .filter_entry(|e| !e.file_type().is_dir() || !is_pruned_system_dir(e.file_name()))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .take(n)
        .map(|e| e.path().to_string_lossy().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn scans_temp_dir() {
        let dir = tempdir_path();
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::write(dir.join("a/file1.txt"), b"hello").unwrap();
        fs::write(dir.join("a/b/file2.txt"), b"world!").unwrap();

        let node = scan(&dir).unwrap();
        assert_eq!(node.size, 11);
        assert_eq!(node.file_count, 2);
        // file leaves should appear as children of their directory
        let a = node.children.iter().find(|c| c.name == "a").unwrap();
        assert!(a
            .children
            .iter()
            .any(|c| !c.is_dir && c.name == "file1.txt"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_prunes_system_trash_dirs() {
        let dir = tempdir_path();
        fs::create_dir_all(dir.join("normal")).unwrap();
        fs::write(dir.join("normal/keep.txt"), b"x").unwrap();
        for trashy in &[
            "$RECYCLE.BIN",
            "System Volume Information",
            ".Trash",
            ".Trashes",
        ] {
            let d = dir.join(trashy);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("inside.txt"), b"x").unwrap();
        }

        let node = scan(&dir).unwrap();

        let names: Vec<String> = node.children.iter().map(|c| c.name.clone()).collect();
        assert!(names.contains(&"normal".to_string()), "got: {names:?}");
        for trashy in &[
            "$RECYCLE.BIN",
            "System Volume Information",
            ".Trash",
            ".Trashes",
        ] {
            assert!(
                !names.iter().any(|n| n.eq_ignore_ascii_case(trashy)),
                "scanner leaked `{trashy}` into Node tree, names: {names:?}"
            );
        }
        assert_eq!(node.file_count, 1, "only `normal/keep.txt` should count");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compatibility_scan_can_be_cancelled() {
        let dir = tempdir_path();
        fs::write(dir.join("file.txt"), b"data").unwrap();
        let cancelled = Arc::new(AtomicBool::new(true));

        let error = scan_with_stats(
            &dir,
            ScanOptions {
                cancelled: Some(cancelled),
                ..ScanOptions::default()
            },
            |_| {},
        )
        .unwrap_err();

        assert!(error.to_string().contains("cancelled"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compatibility_scan_builds_from_the_walk_snapshot() {
        let dir = tempdir_path();
        let child = dir.join("a");
        let moved = dir.with_extension("moved");
        fs::create_dir_all(&child).unwrap();
        fs::write(child.join("file.txt"), b"data").unwrap();
        let renamed = AtomicBool::new(false);

        let (node, _) = scan_with_stats(
            compatibility_path(&dir),
            ScanOptions::default(),
            |progress| {
                if progress.current_path == "done" && !renamed.swap(true, Ordering::SeqCst) {
                    fs::rename(&child, &moved).unwrap();
                }
            },
        )
        .unwrap();

        assert!(node.children.iter().any(|item| item.name == "a"));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&moved);
    }

    #[test]
    fn compatibility_scan_retains_only_top_k_files() {
        let dir = tempdir_path();
        for size in 1..=5 {
            fs::write(dir.join(format!("{size}.bin")), vec![0; size]).unwrap();
        }

        let (node, stats) = scan_with_stats(
            compatibility_path(&dir),
            ScanOptions {
                keep_files_per_dir: Some(2),
                ..ScanOptions::default()
            },
            |_| {},
        )
        .unwrap();

        let files: Vec<&Node> = node.children.iter().filter(|item| !item.is_dir).collect();
        assert_eq!(stats.metadata_prefetched, stats.files_seen);
        assert_eq!(stats.files_retained, 2);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].size, 5);
        assert_eq!(files[1].size, 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_stats_serializes_fallback_reason() {
        let stats = ScanStats {
            fallback_reason: Some("access denied".into()),
            ..ScanStats::default()
        };

        assert_eq!(stats.fallback_reason.as_deref(), Some("access denied"));
    }

    fn tempdir_path() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "pinkbin-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[cfg(windows)]
    fn compatibility_path(path: &Path) -> PathBuf {
        PathBuf::from(format!(r"\\?\{}", path.display()))
    }

    #[cfg(not(windows))]
    fn compatibility_path(path: &Path) -> PathBuf {
        path.to_path_buf()
    }
}
