//! Windows-only NTFS Master File Table direct reader.
//!
//! The hot path streams `$MFT` once. File records are folded into their direct
//! parent immediately, while only directory records remain in memory. This
//! keeps both runtime and memory proportional to the directory count instead
//! of repeatedly asking `ntfs::Ntfs::file` to reconstruct every record.

use anyhow::{anyhow, Context};
use ntfs::attribute_value::NtfsAttributeValue;
use ntfs::{KnownNtfsFileRecordNumber, Ntfs};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ExtShare, Node};

const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const GENERIC_READ: u32 = 0x8000_0000;
const ROOT_FRN: u64 = KnownNtfsFileRecordNumber::RootDirectory as u64;
const FILE_NAME_ATTRIBUTE: u32 = 0x30;
const DATA_ATTRIBUTE: u32 = 0x80;
const ATTRIBUTE_END: u32 = u32::MAX;
const FILE_REFERENCE_MASK: u64 = (1_u64 << 48) - 1;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedRecord {
    name: String,
    parent_frn: u64,
    own_size: u64,
    is_dir: bool,
}

#[derive(Debug, Clone, Default)]
struct DirectStats {
    size: u64,
    file_count: u64,
    ext_bytes: HashMap<String, u64>,
    ext_count: HashMap<String, u64>,
}

impl DirectStats {
    fn add_file(&mut self, name: &str, size: u64) {
        self.size = self.size.saturating_add(size);
        self.file_count = self.file_count.saturating_add(1);
        let ext = extension_of(name);
        let bytes = self.ext_bytes.entry(ext.clone()).or_insert(0);
        *bytes = bytes.saturating_add(size);
        let count = self.ext_count.entry(ext).or_insert(0);
        *count = count.saturating_add(1);
    }
}

#[derive(Debug, Clone, Default)]
struct DirectoryEntry {
    name: String,
    parent_frn: u64,
    children: Vec<u64>,
    direct: DirectStats,
}

struct BuiltNode {
    node: Node,
    ext_bytes: HashMap<String, u64>,
    ext_count: HashMap<String, u64>,
}

/// Presents arbitrary `Read + Seek` semantics while ensuring that the wrapped
/// raw volume only receives sector-aligned I/O. Windows volume handles can
/// reject the tiny reads emitted by binary parsers with ERROR_INVALID_PARAMETER.
struct SectorReader<T> {
    inner: T,
    sector_size: u64,
    length: u64,
    position: u64,
    scratch: Vec<u8>,
}

impl<T> SectorReader<T> {
    fn new(inner: T, sector_size: u64, length: u64) -> Self {
        assert!(sector_size > 0);
        Self {
            inner,
            sector_size,
            length,
            position: 0,
            scratch: Vec::new(),
        }
    }
}

impl<T: Read + Seek> Read for SectorReader<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() || self.position >= self.length {
            return Ok(0);
        }
        let requested = (buffer.len() as u64).min(self.length - self.position);
        if self.position.is_multiple_of(self.sector_size)
            && requested.is_multiple_of(self.sector_size)
        {
            self.inner.seek(SeekFrom::Start(self.position))?;
            let read = self.inner.read(&mut buffer[..requested as usize])?;
            self.position = self.position.saturating_add(read as u64);
            return Ok(read);
        }

        let aligned_start = self.position / self.sector_size * self.sector_size;
        let requested_end = self.position.saturating_add(requested);
        let aligned_end = requested_end.saturating_add(self.sector_size - 1) / self.sector_size
            * self.sector_size;
        let aligned_end = aligned_end.min(self.length);
        let aligned_len = (aligned_end - aligned_start) as usize;
        self.scratch.resize(aligned_len, 0);
        self.inner.seek(SeekFrom::Start(aligned_start))?;
        self.inner.read_exact(&mut self.scratch)?;

        let source_start = (self.position - aligned_start) as usize;
        let copied = requested as usize;
        buffer[..copied].copy_from_slice(&self.scratch[source_start..source_start + copied]);
        self.position = self.position.saturating_add(requested);
        Ok(copied)
    }
}

impl<T: Read + Seek> Seek for SectorReader<T> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let (base, offset) = match from {
            SeekFrom::Start(position) => {
                self.position = position;
                return Ok(position);
            }
            SeekFrom::Current(offset) => (self.position, offset),
            SeekFrom::End(offset) => (self.length, offset),
        };
        let next = base as i128 + offset as i128;
        if !(0..=u64::MAX as i128).contains(&next) {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                "invalid seek before start or past u64 range",
            ));
        }
        self.position = next as u64;
        Ok(self.position)
    }
}

#[derive(Debug, Clone, Copy)]
struct DataRunDescriptor {
    position: Option<u64>,
    length: u64,
}

struct DataRunReader<T> {
    inner: T,
    runs: Vec<DataRunDescriptor>,
    run_index: usize,
    run_offset: u64,
    remaining: u64,
}

impl<T> DataRunReader<T> {
    fn new(inner: T, runs: Vec<DataRunDescriptor>, length: u64) -> Self {
        Self {
            inner,
            runs,
            run_index: 0,
            run_offset: 0,
            remaining: length,
        }
    }
}

impl<T: Read + Seek> Read for DataRunReader<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut written = 0;
        while written < buffer.len() && self.remaining > 0 {
            let Some(run) = self.runs.get(self.run_index).copied() else {
                break;
            };
            if self.run_offset >= run.length {
                self.run_index += 1;
                self.run_offset = 0;
                continue;
            }
            let available = run.length - self.run_offset;
            let wanted = (buffer.len() - written) as u64;
            let take = available.min(wanted).min(self.remaining) as usize;
            if let Some(position) = run.position {
                if self.run_offset == 0 {
                    self.inner.seek(SeekFrom::Start(position))?;
                }
                let read = self.inner.read(&mut buffer[written..written + take])?;
                if read == 0 {
                    break;
                }
                written += read;
                self.run_offset += read as u64;
                self.remaining -= read as u64;
                if read < take {
                    break;
                }
            } else {
                buffer[written..written + take].fill(0);
                written += take;
                self.run_offset += take as u64;
                self.remaining -= take as u64;
            }
        }
        Ok(written)
    }
}

/// Scan an NTFS volume by reading `$MFT` sequentially.
///
/// Progress arguments are `(phase, completed, total, bytes_seen)`. The cancel
/// token is checked in every phase and during the recursive roll-up.
pub fn scan_volume<F>(
    volume_letter: char,
    subroot: Option<&Path>,
    cancelled: Option<&AtomicBool>,
    mut on_progress: F,
) -> anyhow::Result<Node>
where
    F: FnMut(&str, u64, u64, u64),
{
    ensure_not_cancelled(cancelled)?;
    let path = format!(r"\\.\{}:", volume_letter.to_ascii_uppercase());
    let mut file = OpenOptions::new()
        .read(true)
        .access_mode(GENERIC_READ)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(&path)
        .with_context(|| format!("opening volume {} (admin required)", path))?;

    let mut boot_sector = [0_u8; 512];
    file.read_exact(&mut boot_sector)
        .context("reading aligned NTFS boot sector")?;
    let sector_size = read_u16(&boot_sector, 11).unwrap_or(0) as u64;
    let total_sectors = read_u64(&boot_sector, 40).unwrap_or(0);
    if sector_size < 512 || !sector_size.is_power_of_two() || total_sectors == 0 {
        anyhow::bail!("invalid NTFS boot sector geometry");
    }
    let volume_length = sector_size
        .checked_mul(total_sectors)
        .ok_or_else(|| anyhow!("NTFS volume size overflow"))?;
    let volume = SectorReader::new(file, sector_size, volume_length);
    let mut reader = BufReader::with_capacity(1 << 20, volume);
    let ntfs = Ntfs::new(&mut reader).context("parsing NTFS boot sector")?;
    ensure_not_cancelled(cancelled)?;
    let record_size = ntfs.file_record_size() as usize;
    let sector_size = ntfs.sector_size() as usize;
    if record_size < 512 || !record_size.is_power_of_two() || record_size > 1024 * 1024 {
        anyhow::bail!("unsupported NTFS file record size: {record_size}");
    }
    if sector_size < 512 || !sector_size.is_power_of_two() {
        anyhow::bail!("unsupported NTFS sector size: {sector_size}");
    }

    let mft_file = ntfs
        .file(&mut reader, KnownNtfsFileRecordNumber::MFT as u64)
        .context("locating $MFT")?;
    let mft_data = mft_file
        .data(&mut reader, "")
        .ok_or_else(|| anyhow!("$MFT has no $DATA attribute"))?
        .context("reading $MFT $DATA")?;
    let mft_data_attribute = mft_data.to_attribute()?;
    let mft_data_value = mft_data_attribute.value(&mut reader)?;
    let total_size = mft_data_value.len();
    let total_records = total_size / record_size as u64;
    let runs = match mft_data_value {
        NtfsAttributeValue::NonResident(value) => value
            .data_runs()
            .map(|run| {
                let run = run.context("parsing $MFT data run")?;
                Ok(DataRunDescriptor {
                    position: run.data_position().value().map(|position| position.get()),
                    length: run.allocated_size(),
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?,
        _ => anyhow::bail!("$MFT data uses an unsupported resident or attribute-list layout"),
    };
    ensure_not_cancelled(cancelled)?;
    let mut stream = DataRunReader::new(&mut reader, runs, total_size);

    tracing::info!(
        "MFT stream scan: volume={} record_size={} total_records={}",
        volume_letter,
        record_size,
        total_records
    );

    let mut directories = HashMap::<u64, DirectoryEntry>::new();
    let mut direct_files = HashMap::<u64, DirectStats>::new();
    let mut bytes_seen = 0_u64;
    let mut record = vec![0_u8; record_size];

    for record_num in 0..total_records {
        if record_num % 4096 == 0 {
            ensure_not_cancelled(cancelled)?;
        }
        match stream.read_exact(&mut record) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => break,
            Err(error) => {
                return Err(error).with_context(|| format!("reading MFT record {record_num}"));
            }
        }

        if let Some(parsed) = parse_record(&mut record, sector_size)? {
            if parsed.is_dir {
                if record_num == ROOT_FRN || record_num >= 16 {
                    directories.insert(
                        record_num,
                        DirectoryEntry {
                            name: parsed.name,
                            parent_frn: parsed.parent_frn,
                            ..DirectoryEntry::default()
                        },
                    );
                }
            } else if record_num >= 16 {
                bytes_seen = bytes_seen.saturating_add(parsed.own_size);
                direct_files
                    .entry(parsed.parent_frn)
                    .or_default()
                    .add_file(&parsed.name, parsed.own_size);
            }
        }

        if record_num % 25_000 == 0 {
            on_progress("MFT 读取", record_num, total_records, bytes_seen);
        }
    }
    on_progress("MFT 读取", total_records, total_records, bytes_seen);
    drop(stream);

    ensure_not_cancelled(cancelled)?;
    let volume_root = format!("{}:\\", volume_letter.to_ascii_uppercase());
    directories
        .entry(ROOT_FRN)
        .or_insert_with(|| DirectoryEntry {
            name: volume_root.clone(),
            parent_frn: ROOT_FRN,
            ..DirectoryEntry::default()
        });

    for (parent_frn, stats) in direct_files {
        if let Some(directory) = directories.get_mut(&parent_frn) {
            directory.direct = stats;
        } else if parent_frn >= 16 {
            anyhow::bail!("missing MFT parent directory FRN {parent_frn} for file records");
        }
    }

    validate_directory_parent_chains(&directories)?;

    let links: Vec<(u64, u64)> = directories
        .iter()
        .map(|(&frn, entry)| (frn, entry.parent_frn))
        .collect();
    let total_directories = links.len() as u64;
    for (index, (frn, parent_frn)) in links.into_iter().enumerate() {
        if index % 4096 == 0 {
            ensure_not_cancelled(cancelled)?;
            on_progress("MFT 关联", index as u64, total_directories, bytes_seen);
        }
        if frn != parent_frn {
            if let Some(parent) = directories.get_mut(&parent_frn) {
                parent.children.push(frn);
            } else if parent_frn >= 16 {
                anyhow::bail!("missing MFT parent directory FRN {parent_frn} for directory {frn}");
            }
        }
    }
    on_progress("MFT 关联", total_directories, total_directories, bytes_seen);

    let start_frn = match subroot {
        Some(path) => find_frn_for_path(path, ROOT_FRN, &directories)
            .ok_or_else(|| anyhow!("subroot not found in MFT: {}", path.display()))?,
        None => ROOT_FRN,
    };
    let start_path = subroot
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(&volume_root));
    let mut visiting = HashSet::new();
    let mut built = 0_u64;
    let result = build_node(
        start_frn,
        &start_path,
        &directories,
        &mut visiting,
        cancelled,
        &mut on_progress,
        &mut built,
        total_directories,
        bytes_seen,
    )?;
    on_progress("MFT 汇总", built, total_directories, result.node.size);
    Ok(result.node)
}

fn ensure_not_cancelled(cancelled: Option<&AtomicBool>) -> anyhow::Result<()> {
    if cancelled.is_some_and(|token| token.load(Ordering::Relaxed)) {
        anyhow::bail!("scan cancelled");
    }
    Ok(())
}

fn parse_record(record: &mut [u8], sector_size: usize) -> anyhow::Result<Option<ParsedRecord>> {
    if record.len() < 48 || record.get(0..4) != Some(b"FILE") {
        return Ok(None);
    }
    if !apply_update_sequence_fixup(record, sector_size) {
        anyhow::bail!("invalid MFT update sequence fixup");
    }
    let flags = read_u16(record, 0x16).unwrap_or(0);
    if flags & 1 == 0 {
        return Ok(None);
    }
    let base_reference = read_u64(record, 0x20).unwrap_or(0) & FILE_REFERENCE_MASK;
    if base_reference != 0 {
        return Ok(None);
    }
    let is_dir = flags & 2 != 0;
    let mut offset = read_u16(record, 0x14).unwrap_or(0) as usize;
    let mut best_name: Option<(u8, String, u64, u64)> = None;
    let mut data_size = None;

    while offset
        .checked_add(16)
        .is_some_and(|end| end <= record.len())
    {
        let attribute_type = match read_u32(record, offset) {
            Some(ATTRIBUTE_END) | None => break,
            Some(value) => value,
        };
        let attribute_len = read_u32(record, offset + 4).unwrap_or(0) as usize;
        if attribute_len < 16 || offset + attribute_len > record.len() {
            break;
        }
        let non_resident = record[offset + 8] != 0;
        let name_length = record[offset + 9];

        if attribute_type == FILE_NAME_ATTRIBUTE && !non_resident {
            if let Some(candidate) = parse_file_name_attribute(record, offset, attribute_len) {
                if is_better_file_name(best_name.as_ref(), &candidate) {
                    best_name = Some(candidate);
                }
            }
        } else if attribute_type == DATA_ATTRIBUTE && name_length == 0 && data_size.is_none() {
            data_size = if non_resident {
                read_u64(record, offset + 48)
            } else {
                read_u32(record, offset + 16).map(u64::from)
            };
        }
        offset += attribute_len;
    }

    let Some((_, name, parent_frn, file_name_size)) = best_name else {
        return Ok(None);
    };
    Ok(Some(ParsedRecord {
        name,
        parent_frn,
        own_size: if is_dir {
            0
        } else {
            data_size.unwrap_or(file_name_size)
        },
        is_dir,
    }))
}

fn apply_update_sequence_fixup(record: &mut [u8], sector_size: usize) -> bool {
    if sector_size < 2 {
        return false;
    }
    let Some(update_offset) = read_u16(record, 4).map(usize::from) else {
        return false;
    };
    let Some(update_count) = read_u16(record, 6).map(usize::from) else {
        return false;
    };
    let expected_count = record.len().div_ceil(sector_size).saturating_add(1);
    if update_count != expected_count || update_offset + update_count * 2 > record.len() {
        return false;
    }
    let update_sequence = [record[update_offset], record[update_offset + 1]];
    for index in 1..update_count {
        let Some(sector_end) = index
            .checked_mul(sector_size)
            .map(|position| position.min(record.len()))
        else {
            return false;
        };
        let Some(trailer) = sector_end.checked_sub(2) else {
            return false;
        };
        if trailer + 2 > record.len()
            || record[trailer..trailer + 2] != update_sequence
            || update_offset + index * 2 + 2 > record.len()
        {
            return false;
        }
        let replacement = [
            record[update_offset + index * 2],
            record[update_offset + index * 2 + 1],
        ];
        record[trailer..trailer + 2].copy_from_slice(&replacement);
    }
    true
}

fn is_better_file_name(
    current: Option<&(u8, String, u64, u64)>,
    candidate: &(u8, String, u64, u64),
) -> bool {
    let Some(current) = current else {
        return true;
    };
    candidate.0 > current.0
        || (candidate.0 == current.0
            && (candidate.2, candidate.1.to_lowercase(), &candidate.1)
                < (current.2, current.1.to_lowercase(), &current.1))
}

fn validate_directory_parent_chains(
    directories: &HashMap<u64, DirectoryEntry>,
) -> anyhow::Result<()> {
    for &start in directories.keys() {
        let mut current = start;
        let mut seen = HashSet::new();
        loop {
            if current == ROOT_FRN {
                break;
            }
            if !seen.insert(current) {
                anyhow::bail!("MFT directory cycle at FRN {current}");
            }
            let entry = directories
                .get(&current)
                .ok_or_else(|| anyhow!("missing MFT directory FRN {current}"))?;
            if entry.parent_frn < 16 && entry.parent_frn != ROOT_FRN {
                break;
            }
            if !directories.contains_key(&entry.parent_frn) {
                anyhow::bail!(
                    "missing MFT parent directory FRN {} for directory {current}",
                    entry.parent_frn
                );
            }
            current = entry.parent_frn;
        }
    }
    Ok(())
}

fn parse_file_name_attribute(
    record: &[u8],
    offset: usize,
    attribute_len: usize,
) -> Option<(u8, String, u64, u64)> {
    let content_len = read_u32(record, offset + 16)? as usize;
    let content_offset = read_u16(record, offset + 20)? as usize;
    let content = offset.checked_add(content_offset)?;
    let content_end = content.checked_add(content_len)?;
    if content_len < 66
        || content_end > record.len()
        || content_offset + content_len > attribute_len
    {
        return None;
    }
    let name_length = *record.get(content + 64)? as usize;
    let namespace = *record.get(content + 65)?;
    let name_bytes = name_length.checked_mul(2)?;
    let name_start = content + 66;
    if name_start.checked_add(name_bytes)? > content_end {
        return None;
    }
    let mut utf16 = Vec::with_capacity(name_length);
    for index in 0..name_length {
        utf16.push(read_u16(record, name_start + index * 2)?);
    }
    let rank = match namespace {
        0 => 4, // POSIX
        1 => 3, // Win32
        3 => 2, // Win32 + DOS
        2 => 1, // DOS
        _ => 0,
    };
    Some((
        rank,
        String::from_utf16_lossy(&utf16),
        read_u64(record, content)? & FILE_REFERENCE_MASK,
        read_u64(record, content + 48)?,
    ))
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

fn extension_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "(none)".into())
}

fn merge_counts(target: &mut HashMap<String, u64>, source: HashMap<String, u64>) {
    for (key, value) in source {
        let current = target.get(&key).copied().unwrap_or(0);
        target.insert(key, current.saturating_add(value));
    }
}

fn find_frn_for_path(
    target: &Path,
    root_frn: u64,
    directories: &HashMap<u64, DirectoryEntry>,
) -> Option<u64> {
    let mut current = root_frn;
    for component in target.components().filter_map(|component| match component {
        std::path::Component::Normal(value) => Some(value.to_string_lossy()),
        _ => None,
    }) {
        let entry = directories.get(&current)?;
        current = entry.children.iter().copied().find(|frn| {
            directories
                .get(frn)
                .is_some_and(|child| child.name.eq_ignore_ascii_case(&component))
        })?;
    }
    Some(current)
}

#[allow(clippy::too_many_arguments)]
fn build_node<F>(
    frn: u64,
    path: &Path,
    directories: &HashMap<u64, DirectoryEntry>,
    visiting: &mut HashSet<u64>,
    cancelled: Option<&AtomicBool>,
    on_progress: &mut F,
    built: &mut u64,
    total_directories: u64,
    bytes_seen: u64,
) -> anyhow::Result<BuiltNode>
where
    F: FnMut(&str, u64, u64, u64),
{
    ensure_not_cancelled(cancelled)?;
    if !visiting.insert(frn) {
        anyhow::bail!("MFT directory cycle at FRN {frn}");
    }
    let entry = directories
        .get(&frn)
        .ok_or_else(|| anyhow!("missing MFT directory FRN {frn}"))?;
    let mut size = entry.direct.size;
    let mut file_count = entry.direct.file_count;
    let mut ext_bytes = entry.direct.ext_bytes.clone();
    let mut ext_count = entry.direct.ext_count.clone();
    let mut child_nodes = Vec::new();

    for child_frn in &entry.children {
        let Some(child) = directories.get(child_frn) else {
            continue;
        };
        if super::is_pruned_system_dir(std::ffi::OsStr::new(&child.name)) {
            continue;
        }
        let child_path = path.join(&child.name);
        let built_child = build_node(
            *child_frn,
            &child_path,
            directories,
            visiting,
            cancelled,
            on_progress,
            built,
            total_directories,
            bytes_seen,
        )?;
        size = size.saturating_add(built_child.node.size);
        file_count = file_count.saturating_add(built_child.node.file_count);
        merge_counts(&mut ext_bytes, built_child.ext_bytes);
        merge_counts(&mut ext_count, built_child.ext_count);
        child_nodes.push(built_child.node);
    }

    visiting.remove(&frn);
    child_nodes.sort_by_key(|child| std::cmp::Reverse(child.size));
    *built = built.saturating_add(1);
    if (*built).is_multiple_of(1024) {
        on_progress("MFT 汇总", *built, total_directories, bytes_seen);
    }

    let mut top_extensions: Vec<ExtShare> = ext_bytes
        .iter()
        .map(|(ext, bytes)| ExtShare {
            ext: ext.clone(),
            bytes: *bytes,
            count: ext_count.get(ext).copied().unwrap_or(0),
        })
        .collect();
    top_extensions.sort_by_key(|extension| std::cmp::Reverse(extension.bytes));
    top_extensions.truncate(8);

    let name = if frn == ROOT_FRN {
        path.to_string_lossy().to_string()
    } else {
        entry.name.clone()
    };
    Ok(BuiltNode {
        node: Node {
            name,
            path: path.to_string_lossy().to_string(),
            is_dir: true,
            size,
            file_count,
            children: child_nodes,
            scaffold_id: None,
            top_extensions,
        },
        ext_bytes,
        ext_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Seek, SeekFrom};

    fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn align_eight(value: usize) -> usize {
        (value + 7) & !7
    }

    fn raw_record(name: &str, parent_frn: u64, is_dir: bool, size: u64) -> Vec<u8> {
        let mut record = vec![0_u8; 1024];
        record[0..4].copy_from_slice(b"FILE");
        write_u16(&mut record, 4, 0x28);
        write_u16(&mut record, 6, 3);
        write_u16(&mut record, 0x14, 0x38);
        write_u16(&mut record, 0x16, if is_dir { 3 } else { 1 });

        let update_sequence = [0xaa, 0xbb];
        record[0x28..0x2a].copy_from_slice(&update_sequence);
        record[0x2a..0x2c].copy_from_slice(&[0x11, 0x22]);
        record[0x2c..0x2e].copy_from_slice(&[0x33, 0x44]);
        record[510..512].copy_from_slice(&update_sequence);
        record[1022..1024].copy_from_slice(&update_sequence);

        let name_utf16: Vec<u16> = name.encode_utf16().collect();
        let file_name_content_len = 66 + name_utf16.len() * 2;
        let file_name_attr_len = align_eight(24 + file_name_content_len);
        let attr = 0x38;
        write_u32(&mut record, attr, FILE_NAME_ATTRIBUTE);
        write_u32(&mut record, attr + 4, file_name_attr_len as u32);
        write_u32(&mut record, attr + 16, file_name_content_len as u32);
        write_u16(&mut record, attr + 20, 24);
        let content = attr + 24;
        write_u64(&mut record, content, parent_frn);
        write_u64(&mut record, content + 48, size);
        record[content + 64] = name_utf16.len() as u8;
        record[content + 65] = 1;
        for (index, unit) in name_utf16.iter().enumerate() {
            write_u16(&mut record, content + 66 + index * 2, *unit);
        }

        let mut next = attr + file_name_attr_len;
        if !is_dir {
            write_u32(&mut record, next, DATA_ATTRIBUTE);
            write_u32(&mut record, next + 4, 64);
            record[next + 8] = 1;
            write_u64(&mut record, next + 48, size);
            next += 64;
        }
        write_u32(&mut record, next, ATTRIBUTE_END);
        record
    }

    #[test]
    fn sector_reader_turns_small_unaligned_reads_into_aligned_reads() {
        let data: Vec<u8> = (0..2048).map(|value| (value % 251) as u8).collect();
        let mut reader = SectorReader::new(Cursor::new(data.clone()), 512, data.len() as u64);
        reader.seek(SeekFrom::Start(509)).unwrap();
        let mut actual = [0_u8; 9];

        reader.read_exact(&mut actual).unwrap();

        assert_eq!(actual.as_slice(), &data[509..518]);
        assert_eq!(reader.stream_position().unwrap(), 518);
    }

    #[test]
    fn sector_reader_supports_seek_from_end_without_touching_the_device() {
        let data: Vec<u8> = (0..1024).map(|value| (value % 251) as u8).collect();
        let mut reader = SectorReader::new(Cursor::new(data.clone()), 512, data.len() as u64);

        reader.seek(SeekFrom::End(-4)).unwrap();
        let mut actual = [0_u8; 4];
        reader.read_exact(&mut actual).unwrap();

        assert_eq!(actual.as_slice(), &data[1020..]);
    }

    #[test]
    fn data_run_reader_seeks_once_per_run_and_handles_sparse_ranges() {
        let data: Vec<u8> = (0..2048).map(|value| (value % 251) as u8).collect();
        let runs = vec![
            DataRunDescriptor {
                position: Some(512),
                length: 4,
            },
            DataRunDescriptor {
                position: None,
                length: 3,
            },
            DataRunDescriptor {
                position: Some(1024),
                length: 4,
            },
        ];
        let mut reader = DataRunReader::new(Cursor::new(data.clone()), runs, 11);
        let mut actual = [0xff_u8; 11];

        reader.read_exact(&mut actual).unwrap();

        assert_eq!(&actual[..4], &data[512..516]);
        assert_eq!(&actual[4..7], &[0, 0, 0]);
        assert_eq!(&actual[7..], &data[1024..1028]);
    }

    #[test]
    fn parses_file_record_from_a_sequential_mft_buffer() {
        let mut record = raw_record("movie.bin", 42, false, 987_654);

        let parsed = parse_record(&mut record, 512).unwrap().unwrap();

        assert_eq!(parsed.name, "movie.bin");
        assert_eq!(parsed.parent_frn, 42);
        assert_eq!(parsed.own_size, 987_654);
        assert!(!parsed.is_dir);
    }

    #[test]
    fn parses_directory_record_without_counting_it_as_a_file() {
        let mut record = raw_record("Photos", 5, true, 123);

        let parsed = parse_record(&mut record, 512).unwrap().unwrap();

        assert_eq!(parsed.name, "Photos");
        assert_eq!(parsed.parent_frn, 5);
        assert_eq!(parsed.own_size, 0);
        assert!(parsed.is_dir);
    }

    #[test]
    fn damaged_update_sequence_trailer_rejects_the_record_instead_of_silently_skipping_it() {
        let mut record = raw_record("damaged.bin", 42, false, 4);
        record[1022] ^= 0xff;

        let error = parse_record(&mut record, 512).unwrap_err();

        assert!(error.to_string().contains("update sequence"));
    }

    #[test]
    fn update_sequence_fixup_supports_4096_byte_sectors() {
        let mut record = vec![0_u8; 4096];
        record[0..4].copy_from_slice(b"FILE");
        write_u16(&mut record, 4, 0x30);
        write_u16(&mut record, 6, 2);
        record[0x30..0x32].copy_from_slice(&[0xaa, 0xbb]);
        record[0x32..0x34].copy_from_slice(&[0x11, 0x22]);
        record[4094..4096].copy_from_slice(&[0xaa, 0xbb]);

        assert!(apply_update_sequence_fixup(&mut record, 4096));
        assert_eq!(&record[4094..4096], &[0x11, 0x22]);
    }

    #[test]
    fn update_sequence_fixup_rejects_an_incomplete_sector_count() {
        let mut record = raw_record("count.bin", 42, false, 4);
        write_u16(&mut record, 6, 2);

        assert!(!apply_update_sequence_fixup(&mut record, 512));
    }

    #[test]
    fn same_rank_hard_link_names_have_a_deterministic_parent_and_name() {
        let current = (3, "zeta.bin".to_string(), 42, 4);
        let lower_parent = (3, "alpha.bin".to_string(), 41, 4);
        let same_parent_lower_name = (3, "alpha.bin".to_string(), 42, 4);

        assert!(is_better_file_name(Some(&current), &lower_parent));
        assert!(is_better_file_name(Some(&current), &same_parent_lower_name));
        assert!(!is_better_file_name(Some(&lower_parent), &current));
    }

    #[test]
    fn missing_directory_parent_and_parent_cycles_are_rejected() {
        let mut missing = HashMap::new();
        missing.insert(
            ROOT_FRN,
            DirectoryEntry {
                parent_frn: ROOT_FRN,
                ..DirectoryEntry::default()
            },
        );
        missing.insert(
            20,
            DirectoryEntry {
                parent_frn: 99,
                ..DirectoryEntry::default()
            },
        );
        assert!(validate_directory_parent_chains(&missing)
            .unwrap_err()
            .to_string()
            .contains("missing MFT parent"));

        let mut cycle = HashMap::new();
        cycle.insert(
            ROOT_FRN,
            DirectoryEntry {
                parent_frn: ROOT_FRN,
                ..DirectoryEntry::default()
            },
        );
        cycle.insert(
            20,
            DirectoryEntry {
                parent_frn: 21,
                ..DirectoryEntry::default()
            },
        );
        cycle.insert(
            21,
            DirectoryEntry {
                parent_frn: 20,
                ..DirectoryEntry::default()
            },
        );
        assert!(validate_directory_parent_chains(&cycle)
            .unwrap_err()
            .to_string()
            .contains("cycle"));
    }

    #[test]
    fn mft_tree_keeps_all_directories_but_no_file_leaves() {
        let mut directories = HashMap::new();
        let mut children = Vec::new();
        for frn in 10..211 {
            children.push(frn);
            directories.insert(
                frn,
                DirectoryEntry {
                    name: format!("dir-{frn}"),
                    parent_frn: ROOT_FRN,
                    direct: DirectStats {
                        size: 1,
                        file_count: 1,
                        ..DirectStats::default()
                    },
                    ..DirectoryEntry::default()
                },
            );
        }
        let mut root_stats = DirectStats::default();
        root_stats.add_file("file.bin", 7);
        directories.insert(
            ROOT_FRN,
            DirectoryEntry {
                name: "C:\\".into(),
                parent_frn: ROOT_FRN,
                children,
                direct: root_stats,
            },
        );

        let mut visiting = HashSet::new();
        let mut built = 0;
        let node = build_node(
            ROOT_FRN,
            Path::new("C:\\"),
            &directories,
            &mut visiting,
            None,
            &mut |_, _, _, _| {},
            &mut built,
            directories.len() as u64,
            0,
        )
        .unwrap()
        .node;

        assert_eq!(node.children.len(), 201);
        assert!(node.children.iter().all(|child| child.is_dir));
        assert_eq!(node.file_count, 202);
        assert_eq!(node.top_extensions[0].ext, "bin");
        assert_eq!(node.top_extensions[0].bytes, 7);
    }

    #[test]
    fn mft_tree_rollup_honors_cancellation() {
        let mut directories = HashMap::new();
        directories.insert(
            ROOT_FRN,
            DirectoryEntry {
                name: "C:\\".into(),
                parent_frn: ROOT_FRN,
                ..DirectoryEntry::default()
            },
        );
        let cancelled = AtomicBool::new(true);
        let error = build_node(
            ROOT_FRN,
            Path::new("C:\\"),
            &directories,
            &mut HashSet::new(),
            Some(&cancelled),
            &mut |_, _, _, _| {},
            &mut 0,
            1,
            0,
        )
        .err()
        .unwrap();

        assert!(error.to_string().contains("cancelled"));
    }
}
