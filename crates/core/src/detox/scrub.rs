use super::rules::CustomRuleSet;
use super::sanitizer::{
    contains_json_unicode_escape, has_secret_candidate_with_rules, redact_secrets_only_with_rules,
};
use crate::checkin::discovery;
use crate::checkin::parser::{
    collect_sorted_json_files, find_opencode_storage_dir, is_safe_single_segment_id,
    read_json_bounded, MAX_JSON_TRANSCRIPT_BYTES, MAX_OPENCODE_MESSAGES,
    MAX_OPENCODE_MESSAGE_BYTES, MAX_OPENCODE_PARTS_PER_MESSAGE,
};
use crate::OooError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{File, Permissions};
use std::io::{BufRead, BufReader, BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const COPY_BUF_SIZE: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InPlaceRedactionReceipt {
    pub target_path: String,
    pub backup_path: Option<String>,
    pub backup_verified: bool,
    pub modified: bool,
    pub lines_scanned: usize,
    pub lines_modified: usize,
    pub redactions_count: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub original_blake3: String,
    pub final_blake3: String,
}

#[inline]
pub(crate) fn has_json_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
}

pub(crate) fn read_bounded_bytes(path: &Path, max_bytes: usize) -> crate::Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.len() > max_bytes as u64 {
        return Err(OooError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "JSON transcript {} exceeds {} byte limit",
                path.display(),
                max_bytes
            ),
        )));
    }
    let mut raw_bytes = Vec::new();
    file.take((max_bytes as u64) + 1)
        .read_to_end(&mut raw_bytes)?;
    if raw_bytes.len() > max_bytes {
        return Err(OooError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "JSON transcript {} exceeds {} byte limit",
                path.display(),
                max_bytes
            ),
        )));
    }
    Ok(raw_bytes)
}

/// Resolves all transcript files that should be scrubbed in place for a given input path.
/// When `path` is `transcript.jsonl` and a sibling `transcript_full.jsonl` exists,
/// both files are returned (`transcript_full.jsonl` first) so neither retains leaked secrets.
/// When `path` is an OpenCode split-storage session `.json`, expands all `msg_*.json` and
/// `prt_*.json` shards under `storage/message` and `storage/part`.
pub fn resolve_in_place_targets(path: &Path) -> Vec<PathBuf> {
    if path.is_dir() {
        let resolved = discovery::resolve_scan_target(path);
        if resolved != path
            && !resolved.is_dir()
            && std::fs::symlink_metadata(&resolved).is_ok_and(|m| m.is_file())
        {
            return resolve_in_place_targets(&resolved);
        }
        return vec![resolved];
    }
    if path.file_name().and_then(|n| n.to_str()) == Some("transcript.jsonl") {
        let full_path = path.with_file_name("transcript_full.jsonl");
        if full_path.is_file() {
            return vec![full_path, path.to_path_buf()];
        }
    }
    if path.file_name().and_then(|n| n.to_str()) == Some("transcript_full.jsonl") {
        let compact_path = path.with_file_name("transcript.jsonl");
        if compact_path.is_file() {
            return vec![path.to_path_buf(), compact_path];
        }
    }
    if has_json_extension(path) && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        if let Ok(root) = read_json_bounded(path, MAX_JSON_TRANSCRIPT_BYTES) {
            let fallback_id = discovery::session_id_for(path);
            let opencode_session_id = root
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or(&fallback_id);
            if is_safe_single_segment_id(opencode_session_id) {
                if let Some(storage_dir) = find_opencode_storage_dir(path, opencode_session_id) {
                    let msg_dir = storage_dir.join("message").join(opencode_session_id);
                    let msg_files =
                        collect_sorted_json_files(&msg_dir, "msg_", MAX_OPENCODE_MESSAGES);
                    if !msg_files.is_empty() {
                        let mut seen = HashSet::new();
                        let mut targets = Vec::new();
                        let mut push_unique = |p: PathBuf| {
                            if seen.insert(p.clone()) {
                                targets.push(p);
                            }
                        };
                        push_unique(path.to_path_buf());
                        let part_root = storage_dir.join("part");
                        for msg_path in msg_files {
                            push_unique(msg_path.clone());
                            let msg_id_owned =
                                read_json_bounded(&msg_path, MAX_OPENCODE_MESSAGE_BYTES)
                                    .ok()
                                    .and_then(|v| {
                                        v.get("id").and_then(|id| id.as_str()).map(str::to_string)
                                    })
                                    .or_else(|| {
                                        msg_path
                                            .file_stem()
                                            .and_then(|s| s.to_str())
                                            .map(str::to_string)
                                    });
                            if let Some(ref msg_id) = msg_id_owned {
                                if is_safe_single_segment_id(msg_id) {
                                    let part_dir = part_root.join(msg_id);
                                    if part_dir.is_dir() {
                                        for part_path in collect_sorted_json_files(
                                            &part_dir,
                                            "prt_",
                                            MAX_OPENCODE_PARTS_PER_MESSAGE,
                                        ) {
                                            push_unique(part_path);
                                        }
                                    }
                                }
                            }
                        }
                        return targets;
                    }
                }
            }
        }
    }
    vec![path.to_path_buf()]
}

fn is_structural_key(key: &str) -> bool {
    matches!(
        key,
        "id" | "tool_use_id"
            | "toolUseId"
            | "uuid"
            | "parentUuid"
            | "sessionId"
            | "session_id"
            | "sessionID"
            | "messageID"
            | "parentID"
            | "callID"
            | "modelID"
            | "providerID"
            | "projectID"
            | "type"
            | "role"
            | "source"
            | "status"
            | "created_at"
            | "timestamp"
    )
}

fn redact_json_value(value: &mut Value, rules: &CustomRuleSet, redactions: &mut usize) {
    match value {
        Value::String(s) => {
            if has_secret_candidate_with_rules(s.as_bytes(), rules) {
                let (clean, count) = redact_secrets_only_with_rules(s, rules);
                if count > 0 {
                    *s = clean;
                    *redactions += count;
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_json_value(item, rules, redactions);
            }
        }
        Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                if is_structural_key(key) {
                    continue;
                }
                redact_json_value(val, rules, redactions);
            }
        }
        _ => {}
    }
}

fn split_line_ending(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else {
        (line, "")
    }
}

fn write_tracked<W: Write>(
    writer: &mut W,
    hasher: &mut blake3::Hasher,
    total_bytes: &mut u64,
    bytes: &[u8],
) -> crate::Result<()> {
    writer.write_all(bytes)?;
    hasher.update(bytes);
    *total_bytes += bytes.len() as u64;
    Ok(())
}

fn stream_hash_and_len(path: &Path) -> crate::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; COPY_BUF_SIZE];
    let mut total: u64 = 0;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }

    Ok((total, hasher.finalize().to_hex().to_string()))
}

fn create_verified_backup(
    src_path: &Path,
    parent_dir: &Path,
    backup_path: &Path,
    expected_bytes: u64,
    expected_blake3: &str,
    perms: &Permissions,
) -> crate::Result<()> {
    if std::fs::symlink_metadata(backup_path).is_ok() {
        return Err(OooError::General(format!(
            "Refusing to overwrite existing backup file: {}",
            backup_path.display()
        )));
    }

    let mut src = File::open(src_path)?;
    let mut backup_temp = NamedTempFile::new_in(parent_dir)?;
    let mut buf = [0u8; COPY_BUF_SIZE];
    let mut copied_bytes: u64 = 0;
    let mut copy_hasher = blake3::Hasher::new();

    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        backup_temp.as_file_mut().write_all(&buf[..n])?;
        copy_hasher.update(&buf[..n]);
        copied_bytes += n as u64;
    }

    backup_temp.as_file().sync_all()?;
    backup_temp.as_file().set_permissions(perms.clone())?;

    let copy_digest = copy_hasher.finalize().to_hex().to_string();
    if copied_bytes != expected_bytes || copy_digest != expected_blake3 {
        return Err(OooError::General(format!(
            "Backup verification failed before persistence for {} (expected {} bytes / {}, got {} bytes / {})",
            src_path.display(),
            expected_bytes,
            expected_blake3,
            copied_bytes,
            copy_digest
        )));
    }

    backup_temp
        .persist_noclobber(backup_path)
        .map_err(|e| OooError::Io(e.error))?;

    let (disk_bytes, disk_digest) = stream_hash_and_len(backup_path)?;
    if disk_bytes != expected_bytes || disk_digest != expected_blake3 {
        return Err(OooError::General(format!(
            "On-disk backup verification failed for {} (expected {} bytes / {}, got {} bytes / {})",
            backup_path.display(),
            expected_bytes,
            expected_blake3,
            disk_bytes,
            disk_digest
        )));
    }

    Ok(())
}

/// Safely scrubs leaked secrets from `path` in place using constant-memory streaming,
/// optional `.bak` verification, and atomic same-directory temp-file replacement.
pub fn redact_transcript_in_place(
    path: &Path,
    create_backup: bool,
) -> crate::Result<InPlaceRedactionReceipt> {
    redact_transcript_in_place_with_rules(path, create_backup, &CustomRuleSet::empty())
}

fn count_lines_exact(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    if bytes.ends_with(b"\n") {
        newlines
    } else {
        newlines + 1
    }
}

fn count_lines_with_redacted_marker(bytes: &[u8]) -> usize {
    const MARKER: &[u8] = b"[REDACTED_SECRET]";
    bytes
        .split(|&b| b == b'\n')
        .filter(|line| line.windows(MARKER.len()).any(|w| w == MARKER))
        .count()
}

fn no_op_receipt(
    path: &Path,
    lines_scanned: usize,
    bytes_before: u64,
    original_blake3: String,
) -> InPlaceRedactionReceipt {
    InPlaceRedactionReceipt {
        target_path: path.to_string_lossy().to_string(),
        backup_path: None,
        backup_verified: false,
        modified: false,
        lines_scanned,
        lines_modified: 0,
        redactions_count: 0,
        bytes_before,
        bytes_after: bytes_before,
        original_blake3: original_blake3.clone(),
        final_blake3: original_blake3,
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_redacted_temp(
    path: &Path,
    parent_dir: &Path,
    redacted_temp: NamedTempFile,
    planned_backup: Option<PathBuf>,
    create_backup: bool,
    original_perms: &Permissions,
    lines_scanned: usize,
    lines_modified: usize,
    redactions_count: usize,
    bytes_before: u64,
    bytes_after: u64,
    original_blake3: String,
    final_blake3: String,
) -> crate::Result<InPlaceRedactionReceipt> {
    if let Some(ref bp) = planned_backup {
        create_verified_backup(
            path,
            parent_dir,
            bp,
            bytes_before,
            &original_blake3,
            original_perms,
        )?;
    }

    redacted_temp
        .as_file()
        .set_permissions(original_perms.clone())?;
    redacted_temp
        .persist(path)
        .map_err(|e| OooError::Io(e.error))?;

    let (disk_bytes, disk_digest) = stream_hash_and_len(path)?;
    if disk_bytes != bytes_after || disk_digest != final_blake3 {
        return Err(OooError::General(format!(
            "On-disk final verification failed for {} (expected {} bytes / {}, got {} bytes / {})",
            path.display(),
            bytes_after,
            final_blake3,
            disk_bytes,
            disk_digest
        )));
    }

    Ok(InPlaceRedactionReceipt {
        target_path: path.to_string_lossy().to_string(),
        backup_path: planned_backup.map(|p| p.to_string_lossy().to_string()),
        backup_verified: create_backup,
        modified: true,
        lines_scanned,
        lines_modified,
        redactions_count,
        bytes_before,
        bytes_after,
        original_blake3,
        final_blake3,
    })
}

#[allow(clippy::too_many_arguments)]
fn redact_streaming_reader<R: BufRead>(
    mut reader: R,
    path: &Path,
    parent_dir: &Path,
    planned_backup: Option<PathBuf>,
    create_backup: bool,
    bytes_before: u64,
    original_perms: &Permissions,
    rules: &CustomRuleSet,
) -> crate::Result<InPlaceRedactionReceipt> {
    let mut redacted_temp = NamedTempFile::new_in(parent_dir)?;

    let mut orig_hasher = blake3::Hasher::new();
    let mut final_hasher = blake3::Hasher::new();
    let mut bytes_after: u64 = 0;
    let mut lines_scanned: usize = 0;
    let mut lines_modified: usize = 0;
    let mut redactions_count: usize = 0;
    let mut line = String::new();

    {
        let mut writer = BufWriter::new(&mut redacted_temp);
        loop {
            line.clear();
            let bytes_read = reader.read_line(&mut line)?;
            if bytes_read == 0 {
                break;
            }
            orig_hasher.update(line.as_bytes());
            lines_scanned += 1;

            let line_bytes = line.as_bytes();
            if !has_secret_candidate_with_rules(line_bytes, rules)
                && !contains_json_unicode_escape(line_bytes)
            {
                write_tracked(&mut writer, &mut final_hasher, &mut bytes_after, line_bytes)?;
                continue;
            }

            let (body, eol) = split_line_ending(&line);
            if let Ok(mut val) = serde_json::from_str::<Value>(body) {
                let mut line_redactions = 0usize;
                redact_json_value(&mut val, rules, &mut line_redactions);
                if line_redactions > 0 {
                    let serialized = serde_json::to_vec(&val)?;
                    write_tracked(
                        &mut writer,
                        &mut final_hasher,
                        &mut bytes_after,
                        &serialized,
                    )?;
                    write_tracked(
                        &mut writer,
                        &mut final_hasher,
                        &mut bytes_after,
                        eol.as_bytes(),
                    )?;
                    lines_modified += 1;
                    redactions_count += line_redactions;
                } else {
                    write_tracked(&mut writer, &mut final_hasher, &mut bytes_after, line_bytes)?;
                }
            } else {
                let (clean, line_redactions) = redact_secrets_only_with_rules(body, rules);
                if line_redactions > 0 {
                    write_tracked(
                        &mut writer,
                        &mut final_hasher,
                        &mut bytes_after,
                        clean.as_bytes(),
                    )?;
                    write_tracked(
                        &mut writer,
                        &mut final_hasher,
                        &mut bytes_after,
                        eol.as_bytes(),
                    )?;
                    lines_modified += 1;
                    redactions_count += line_redactions;
                } else {
                    write_tracked(&mut writer, &mut final_hasher, &mut bytes_after, line_bytes)?;
                }
            }
        }
        writer.flush()?;
    }

    redacted_temp.as_file().sync_all()?;
    let original_blake3 = orig_hasher.finalize().to_hex().to_string();
    let final_blake3 = final_hasher.finalize().to_hex().to_string();

    if redactions_count == 0 {
        drop(redacted_temp);
        return Ok(no_op_receipt(
            path,
            lines_scanned,
            bytes_before,
            original_blake3,
        ));
    }

    commit_redacted_temp(
        path,
        parent_dir,
        redacted_temp,
        planned_backup,
        create_backup,
        original_perms,
        lines_scanned,
        lines_modified,
        redactions_count,
        bytes_before,
        bytes_after,
        original_blake3,
        final_blake3,
    )
}

/// Safely scrubs built-in and custom leaked secrets from `path` in place using
/// constant-memory streaming (or bounded 16 MB DOM redaction for `.json` transcripts),
/// optional `.bak` verification, and atomic temp-file replacement.
pub fn redact_transcript_in_place_with_rules(
    path: &Path,
    create_backup: bool,
    rules: &CustomRuleSet,
) -> crate::Result<InPlaceRedactionReceipt> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(OooError::General(format!(
            "Refusing to scrub non-regular file or symlink: {}",
            path.display()
        )));
    }

    let original_perms = meta.permissions();
    let bytes_before = meta.len();
    let parent_dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };

    let planned_backup = if create_backup {
        let mut os = path.as_os_str().to_os_string();
        os.push(".bak");
        Some(PathBuf::from(os))
    } else {
        None
    };

    if has_json_extension(path) {
        if bytes_before > MAX_JSON_TRANSCRIPT_BYTES as u64 {
            return Err(OooError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "JSON transcript {} exceeds {} byte limit",
                    path.display(),
                    MAX_JSON_TRANSCRIPT_BYTES
                ),
            )));
        }

        let raw_bytes = read_bounded_bytes(path, MAX_JSON_TRANSCRIPT_BYTES)?;

        let actual_bytes_before = raw_bytes.len() as u64;
        let original_blake3 = blake3::hash(&raw_bytes).to_hex().to_string();
        let lines_scanned = count_lines_exact(&raw_bytes);

        if let Ok(mut val) = serde_json::from_slice::<Value>(&raw_bytes) {
            let mut redactions_count = 0usize;
            redact_json_value(&mut val, rules, &mut redactions_count);
            if redactions_count == 0 {
                return Ok(no_op_receipt(
                    path,
                    lines_scanned,
                    actual_bytes_before,
                    original_blake3,
                ));
            }

            let is_pretty = raw_bytes.contains(&b'\n');
            let mut out_bytes = if is_pretty {
                serde_json::to_vec_pretty(&val)?
            } else {
                serde_json::to_vec(&val)?
            };
            if raw_bytes.ends_with(b"\r\n") {
                out_bytes.extend_from_slice(b"\r\n");
            } else if raw_bytes.ends_with(b"\n") {
                out_bytes.push(b'\n');
            }

            let mut redacted_temp = NamedTempFile::new_in(parent_dir)?;
            redacted_temp.as_file_mut().write_all(&out_bytes)?;
            redacted_temp.as_file().sync_all()?;

            let bytes_after = out_bytes.len() as u64;
            let final_blake3 = blake3::hash(&out_bytes).to_hex().to_string();
            let after_markers = count_lines_with_redacted_marker(&out_bytes);
            let before_markers = count_lines_with_redacted_marker(&raw_bytes);
            let lines_modified = after_markers
                .saturating_sub(before_markers)
                .max(1)
                .min(lines_scanned.max(1));

            return commit_redacted_temp(
                path,
                parent_dir,
                redacted_temp,
                planned_backup,
                create_backup,
                &original_perms,
                lines_scanned,
                lines_modified,
                redactions_count,
                actual_bytes_before,
                bytes_after,
                original_blake3,
                final_blake3,
            );
        }

        // Malformed .json within the 16 MB limit falls back to streaming line-by-line scrubbing.
        let reader = BufReader::new(Cursor::new(&raw_bytes));
        return redact_streaming_reader(
            reader,
            path,
            parent_dir,
            planned_backup,
            create_backup,
            actual_bytes_before,
            &original_perms,
            rules,
        );
    }

    let reader = BufReader::new(File::open(path)?);
    redact_streaming_reader(
        reader,
        path,
        parent_dir,
        planned_backup,
        create_backup,
        bytes_before,
        &original_perms,
        rules,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detox::sanitizer::scan_transcript_secrets;
    use tempfile::TempDir;

    #[test]
    fn test_in_place_redaction_with_backup_verification() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("session.jsonl");

        let clean_line_1 = "{\"id\":\"sk-ant-structural-12345678901234567890\",\"source\":\"USER\",\"content\":\"hello world\"}\r\n";
        let secret_nested = "{\"source\":\"MODEL\",\"content\":[{\"type\":\"text\",\"text\":\"leaked sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx and \x1b[31mred\x1b[0m\"}],\"tool_calls\":[{\"name\":\"bash\",\"args\":{\"cmd\":\"export AWS=AKIAABCDEFGHIJKLMNOP\"}}]}\r\n";
        let sidechain_line = "{\"isSidechain\":true,\"source\":\"MODEL\",\"content\":\"sidechain ghp_abcdefghijklmnopqrstuvwxyz0123456789\"}\n";
        let clean_line_2 = "  {\"source\":\"USER\",  \"content\": \"keep formatting exact\"}\n";
        let malformed_line = "not-json \x1b[32mBearer abcDEF1234567890ghijKLMN\x1b[0m";

        let original_content =
            format!("{clean_line_1}{secret_nested}{sidechain_line}{clean_line_2}{malformed_line}");
        std::fs::write(&file_path, &original_content).unwrap();

        let receipt = redact_transcript_in_place(&file_path, true).unwrap();
        assert!(receipt.modified);
        assert!(receipt.backup_verified);
        assert_eq!(receipt.lines_scanned, 5);
        assert_eq!(receipt.lines_modified, 3);
        assert_eq!(receipt.redactions_count, 4);
        assert_eq!(receipt.bytes_before, original_content.len() as u64);

        let backup_path = PathBuf::from(receipt.backup_path.as_ref().unwrap());
        assert!(backup_path.exists());
        let backup_bytes = std::fs::read(&backup_path).unwrap();
        assert_eq!(backup_bytes, original_content.as_bytes());
        assert_eq!(
            blake3::hash(&backup_bytes).to_hex().to_string(),
            receipt.original_blake3
        );

        let updated_bytes = std::fs::read(&file_path).unwrap();
        let updated_str = String::from_utf8(updated_bytes.clone()).unwrap();
        assert_eq!(updated_bytes.len() as u64, receipt.bytes_after);
        assert_eq!(
            blake3::hash(&updated_bytes).to_hex().to_string(),
            receipt.final_blake3
        );

        // Clean lines preserved byte-for-byte
        assert!(updated_str.starts_with(clean_line_1));
        assert!(updated_str.contains(clean_line_2));

        // Line endings, structural keys, and ANSI codes preserved
        assert!(updated_str.starts_with(clean_line_1));
        assert!(updated_str.contains(clean_line_2));
        assert!(updated_str.contains("\r\n"));
        assert!(updated_str.contains("\x1b[31mred\x1b[0m"));
        assert!(updated_str.contains("not-json \x1b[32m[REDACTED_SECRET]\x1b[0m"));
        assert!(!updated_str.ends_with('\n'));
    }

    #[test]
    fn test_in_place_redaction_idempotent_when_backup_already_exists_on_clean_file() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("idempotent.jsonl");
        let original =
            "{\"source\":\"USER\",\"content\":\"sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx\"}\n";
        std::fs::write(&file_path, original).unwrap();

        let first = redact_transcript_in_place(&file_path, true).unwrap();
        assert!(first.modified);
        assert!(first.backup_verified);

        // Second pass on the now-clean file must succeed as a no-op without failing on existing .bak
        let second = redact_transcript_in_place(&file_path, true).unwrap();
        assert!(!second.modified);
        assert_eq!(second.backup_path, None);
        assert_eq!(second.redactions_count, 0);
    }

    #[test]
    fn test_in_place_redaction_preserves_clean_lines_and_passes_scanner() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("clean_scan.jsonl");

        let clean_line_1 =
            "{\"id\":\"msg-12345\",\"source\":\"USER\",\"content\":\"hello world\"}\r\n";
        let secret_nested = "{\"source\":\"MODEL\",\"content\":[{\"type\":\"text\",\"text\":\"leaked sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx and \x1b[31mred\x1b[0m\"}],\"tool_calls\":[{\"name\":\"bash\",\"args\":{\"cmd\":\"export AWS=AKIAABCDEFGHIJKLMNOP\"}}]}\r\n";
        let sidechain_line = "{\"isSidechain\":true,\"source\":\"MODEL\",\"content\":\"sidechain ghp_abcdefghijklmnopqrstuvwxyz0123456789\"}\n";
        let clean_line_2 = "  {\"source\":\"USER\",  \"content\": \"keep formatting exact\"}\n";
        let malformed_line = "not-json \x1b[32mBearer abcDEF1234567890ghijKLMN\x1b[0m";

        let original_content =
            format!("{clean_line_1}{secret_nested}{sidechain_line}{clean_line_2}{malformed_line}");
        std::fs::write(&file_path, &original_content).unwrap();

        let receipt = redact_transcript_in_place(&file_path, true).unwrap();
        assert!(receipt.modified);
        assert!(receipt.backup_verified);
        assert_eq!(receipt.redactions_count, 4);

        let scan = scan_transcript_secrets(&file_path).unwrap();
        assert_eq!(scan.total_occurrences, 0);
        assert_eq!(scan.distinct_secrets, 0);
    }

    #[test]
    fn test_in_place_redaction_clean_file_is_noop() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("clean.jsonl");
        let content = "{\"source\":\"USER\",\"content\":\"Use Bearer tokens safely\"}\n";
        std::fs::write(&file_path, content).unwrap();

        let receipt = redact_transcript_in_place(&file_path, true).unwrap();
        assert!(!receipt.modified);
        assert_eq!(receipt.backup_path, None);
        assert!(!receipt.backup_verified);
        assert_eq!(receipt.lines_scanned, 1);
        assert_eq!(receipt.lines_modified, 0);
        assert_eq!(receipt.redactions_count, 0);
        assert_eq!(receipt.bytes_before, receipt.bytes_after);
        assert_eq!(receipt.original_blake3, receipt.final_blake3);

        let bak_path = dir.path().join("clean.jsonl.bak");
        assert!(!bak_path.exists());
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), content);
    }

    #[test]
    fn test_in_place_redaction_refuses_existing_backup_and_non_regular_files() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("transcript.jsonl");
        let bak_path = dir.path().join("transcript.jsonl.bak");
        let original =
            "{\"source\":\"USER\",\"content\":\"sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx\"}\n";

        std::fs::write(&file_path, original).unwrap();
        std::fs::write(&bak_path, "existing backup").unwrap();

        let err = redact_transcript_in_place(&file_path, true).unwrap_err();
        assert!(err.to_string().contains("existing backup"));
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), original);
        assert_eq!(
            std::fs::read_to_string(&bak_path).unwrap(),
            "existing backup"
        );

        let dir_err = redact_transcript_in_place(dir.path(), false).unwrap_err();
        assert!(dir_err.to_string().contains("non-regular file"));

        #[cfg(unix)]
        {
            let link_path = dir.path().join("link.jsonl");
            std::os::unix::fs::symlink(&file_path, &link_path).unwrap();
            let link_err = redact_transcript_in_place(&link_path, false).unwrap_err();
            assert!(link_err.to_string().contains("non-regular file"));
            assert_eq!(std::fs::read_to_string(&file_path).unwrap(), original);
        }
    }

    #[test]
    fn test_resolve_in_place_targets_with_sibling_full() {
        let dir = TempDir::new().unwrap();
        let compact = dir.path().join("transcript.jsonl");
        let full = dir.path().join("transcript_full.jsonl");
        let standalone = dir.path().join("custom.jsonl");

        std::fs::write(&compact, "{}\n").unwrap();
        assert_eq!(resolve_in_place_targets(&compact), vec![compact.clone()]);

        std::fs::write(&full, "{}\n").unwrap();
        assert_eq!(
            resolve_in_place_targets(&compact),
            vec![full.clone(), compact.clone()]
        );

        std::fs::write(&standalone, "{}\n").unwrap();
        assert_eq!(resolve_in_place_targets(&standalone), vec![standalone]);
    }

    #[test]
    fn test_in_place_redaction_with_custom_rules_and_unicode_escape() {
        let dir = TempDir::new().unwrap();
        let ooo_dir = dir.path().join(".agent-ooo");
        std::fs::create_dir_all(&ooo_dir).unwrap();
        std::fs::write(
            ooo_dir.join("rules.toml"),
            r#"
version = 1

[[rules]]
name = "stripe_restricted_key"
prefix = "rk_live_"

[[rules]]
name = "slack_bot_token"
prefix = "xoxb-"
pattern = 'xoxb-[0-9A-Za-z-]{20,}'
"#,
        )
        .unwrap();

        let rules = CustomRuleSet::load_from_workspace(dir.path()).unwrap();
        let file_path = dir.path().join("custom_scrub.jsonl");
        let clean_line = "{\"source\":\"USER\",\"content\":\"clean rk_live_ prose\"}\n";
        let escaped_line =
            "{\"source\":\"MODEL\",\"content\":\"escaped=\\u0072k_live_1234567890abcdef\"}\n";
        let slack_line = "raw slack=xoxb-1234567890-abcdefghij\n";
        std::fs::write(
            &file_path,
            format!("{clean_line}{escaped_line}{slack_line}"),
        )
        .unwrap();

        let receipt = redact_transcript_in_place_with_rules(&file_path, true, &rules).unwrap();
        assert!(receipt.modified);
        assert!(receipt.backup_verified);
        assert_eq!(receipt.lines_scanned, 3);
        assert_eq!(receipt.lines_modified, 2);
        assert_eq!(receipt.redactions_count, 2);

        let scrubbed = std::fs::read_to_string(&file_path).unwrap();
        assert!(scrubbed.starts_with(clean_line));
        assert!(!scrubbed.contains("rk_live_1234567890abcdef"));
        assert!(!scrubbed.contains("xoxb-1234567890-abcdefghij"));
        assert!(scrubbed.contains("raw slack=[REDACTED_SECRET]"));

        let post_scan =
            crate::detox::sanitizer::scan_transcript_secrets_with_rules(&file_path, &rules)
                .unwrap();
        assert_eq!(post_scan.total_occurrences, 0);
    }

    #[test]
    fn test_in_place_redaction_gemini_cli_json_formats_unicode_and_noop() {
        let dir = TempDir::new().unwrap();

        // 1. Gemini CLI legacy `messages` pretty-printed JSON with \uXXXX escape and structural sessionId
        let messages_path = dir.path().join("session-gem-messages.json");
        let gem_messages = concat!(
            "{\n",
            "  \"sessionId\": \"sk-ant-structural-session-id-1234567890\",\n",
            "  \"messages\": [\n",
            "    {\"type\": \"user\", \"content\": \"Run check\"},\n",
            "    {\"type\": \"gemini\", \"content\": \"escaped \\u0073k-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx\"}\n",
            "  ]\n",
            "}\n"
        );
        std::fs::write(&messages_path, gem_messages).unwrap();

        let receipt = redact_transcript_in_place(&messages_path, true).unwrap();
        assert!(receipt.modified);
        assert!(receipt.backup_verified);
        assert_eq!(receipt.redactions_count, 1);
        assert!(receipt.lines_modified >= 1);

        let bak_path = PathBuf::from(receipt.backup_path.as_ref().unwrap());
        let bak_bytes = std::fs::read(&bak_path).unwrap();
        assert_eq!(bak_bytes, gem_messages.as_bytes());
        assert_eq!(
            blake3::hash(&bak_bytes).to_hex().to_string(),
            receipt.original_blake3
        );

        let scrubbed_str = std::fs::read_to_string(&messages_path).unwrap();
        assert!(scrubbed_str.contains("sk-ant-structural-session-id-1234567890"));
        assert!(!scrubbed_str.contains("AbCdEfGhIjKlMnOpQrStUvWx"));
        assert!(scrubbed_str.contains("[REDACTED_SECRET]"));
        assert!(scrubbed_str.ends_with('\n'));
        assert!(scrubbed_str.matches('\n').count() > 1);

        // Clean no-op pass on already scrubbed file must not touch disk or fail on existing .bak
        let noop = redact_transcript_in_place(&messages_path, true).unwrap();
        assert!(!noop.modified);
        assert_eq!(noop.backup_path, None);
        assert!(!noop.backup_verified);
        assert_eq!(noop.redactions_count, 0);

        // 2. Gemini CLI `history` pretty-printed JSON with clean + dirty turns
        let history_path = dir.path().join("session-gem-history.json");
        let gem_history = concat!(
            "{\n",
            "  \"sessionId\": \"gem-hist-1\",\n",
            "  \"history\": [\n",
            "    {\"role\": \"user\", \"parts\": [{\"text\": \"Use Bearer tokens carefully\"}]},\n",
            "    {\"role\": \"model\", \"parts\": [{\"text\": \"AWS=AKIAABCDEFGHIJKLMNOP\"}]}\n",
            "  ]\n",
            "}\n"
        );
        std::fs::write(&history_path, gem_history).unwrap();
        let hist_receipt = redact_transcript_in_place(&history_path, true).unwrap();
        assert!(hist_receipt.modified);
        assert!(hist_receipt.backup_verified);
        assert_eq!(hist_receipt.redactions_count, 1);

        let hist_after = std::fs::read_to_string(&history_path).unwrap();
        assert!(!hist_after.contains("AKIAABCDEFGHIJKLMNOP"));
        assert!(hist_after.contains("Use Bearer tokens carefully"));
        assert!(hist_after.contains("[REDACTED_SECRET]"));

        // 3. Clean Gemini CLI JSON file is a pure no-op with no .bak created
        let clean_path = dir.path().join("session-gem-clean.json");
        let clean_json = "{\n  \"sessionId\": \"gem-clean\",\n  \"messages\": []\n}\n";
        std::fs::write(&clean_path, clean_json).unwrap();
        let clean_receipt = redact_transcript_in_place(&clean_path, true).unwrap();
        assert!(!clean_receipt.modified);
        assert_eq!(clean_receipt.backup_path, None);
        assert!(!dir.path().join("session-gem-clean.json.bak").exists());
    }

    #[test]
    fn test_in_place_redaction_zed_ai_json_and_custom_rules() {
        let dir = TempDir::new().unwrap();
        let ooo_dir = dir.path().join(".agent-ooo");
        std::fs::create_dir_all(&ooo_dir).unwrap();
        std::fs::write(
            ooo_dir.join("rules.toml"),
            r#"
version = 1

[[rules]]
name = "stripe_restricted_key"
prefix = "rk_live_"
"#,
        )
        .unwrap();
        let rules = CustomRuleSet::load_from_workspace(dir.path()).unwrap();

        // 1. Zed AI thread.messages format
        let thread_path = dir.path().join("zed-thread.json");
        let zed_thread = concat!(
            "{\n",
            "  \"thread\": {\n",
            "    \"id\": \"zed-t1\",\n",
            "    \"messages\": [\n",
            "      {\"role\": \"user\", \"segments\": [{\"type\": \"text\", \"text\": \"Check rk_live_1234567890abcdef\"}]},\n",
            "      {\"role\": \"assistant\", \"tool_uses\": [{\"id\": \"tu-1\", \"toolUseId\": \"tu-1\", \"name\": \"bash\", \"input\": {\"cmd\": \"echo ghp_abcdefghijklmnopqrstuvwxyz0123456789\"}}]}\n",
            "    ]\n",
            "  }\n",
            "}\n"
        );
        std::fs::write(&thread_path, zed_thread).unwrap();

        let receipt = redact_transcript_in_place_with_rules(&thread_path, true, &rules).unwrap();
        assert!(receipt.modified);
        assert!(receipt.backup_verified);
        assert_eq!(receipt.redactions_count, 2);

        let bak_path = PathBuf::from(receipt.backup_path.as_ref().unwrap());
        assert_eq!(std::fs::read(&bak_path).unwrap(), zed_thread.as_bytes());

        let after = std::fs::read_to_string(&thread_path).unwrap();
        assert!(!after.contains("rk_live_1234567890abcdef"));
        assert!(!after.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(after.contains("\"id\": \"zed-t1\""));
        assert!(after.contains("\"toolUseId\": \"tu-1\""));

        // 2. Zed AI entries format
        let entries_path = dir.path().join("zed-entries.json");
        let zed_entries = concat!(
            "{\n",
            "  \"id\": \"zed-e1\",\n",
            "  \"entries\": [\n",
            "    {\"role\": \"user\", \"content\": \"custom=rk_live_abcdef1234567890\"}\n",
            "  ]\n",
            "}\n"
        );
        std::fs::write(&entries_path, zed_entries).unwrap();
        let entries_receipt =
            redact_transcript_in_place_with_rules(&entries_path, true, &rules).unwrap();
        assert!(entries_receipt.modified);
        assert!(entries_receipt.backup_verified);
        assert_eq!(entries_receipt.redactions_count, 1);

        let scan =
            crate::detox::sanitizer::scan_transcript_secrets_with_rules(&thread_path, &rules)
                .unwrap();
        assert_eq!(scan.total_occurrences, 0);
    }

    #[test]
    fn test_in_place_redaction_opencode_single_split_traversal_oversized_and_malformed() {
        let dir = TempDir::new().unwrap();

        // 1. OpenCode single-file compact JSON
        let oc_single = dir.path().join("ses_single.json");
        let single_raw = "{\"id\":\"ses_single\",\"sessionID\":\"ses_single\",\"messages\":[{\"role\":\"user\",\"content\":\"token=sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx\"}]}";
        std::fs::write(&oc_single, single_raw).unwrap();
        let single_receipt = redact_transcript_in_place(&oc_single, true).unwrap();
        assert!(single_receipt.modified);
        assert!(single_receipt.backup_verified);
        let single_after = std::fs::read_to_string(&oc_single).unwrap();
        assert!(!single_after.contains('\n'));
        assert!(!single_after.contains("AbCdEfGhIjKlMnOpQrStUvWx"));
        assert!(single_after.contains("\"sessionID\":\"ses_single\""));

        // 2. OpenCode split storage: clean ses_ + dirty/clean msg_ + dirty/clean prt_
        let oc_storage = dir.path().join("opencode/storage");
        let ses_path = oc_storage.join("session/proj-x/ses_split_1.json");
        let msg_dir = oc_storage.join("message/ses_split_1");
        let part_dir_1 = oc_storage.join("part/msg_001");
        let part_dir_2 = oc_storage.join("part/msg_002");
        std::fs::create_dir_all(ses_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&msg_dir).unwrap();
        std::fs::create_dir_all(&part_dir_1).unwrap();
        std::fs::create_dir_all(&part_dir_2).unwrap();

        let msg_1 = msg_dir.join("msg_001.json");
        let msg_2 = msg_dir.join("msg_002.json");
        let prt_1_clean = part_dir_1.join("prt_001.json");
        let prt_2_dirty = part_dir_2.join("prt_001.json");

        std::fs::write(
            &ses_path,
            r#"{"id":"ses_split_1","projectID":"proj-x","modelID":"claude-3-5-sonnet"}"#,
        )
        .unwrap();
        std::fs::write(
            &msg_1,
            r#"{"id":"msg_001","sessionID":"ses_split_1","role":"user"}"#,
        )
        .unwrap();
        std::fs::write(
            &msg_2,
            r#"{"id":"msg_002","sessionID":"ses_split_1","parentID":"msg_001","callID":"call-sk-ant-structural-1234567890","providerID":"anthropic","modelID":"claude-3-5-sonnet","content":"key=AKIAABCDEFGHIJKLMNOP"}"#,
        )
        .unwrap();
        std::fs::write(
            &prt_1_clean,
            r#"{"id":"prt_001","messageID":"msg_001","sessionID":"ses_split_1","type":"text","text":"clean part"}"#,
        )
        .unwrap();
        std::fs::write(
            &prt_2_dirty,
            "{\n  \"id\": \"prt_001\",\n  \"messageID\": \"msg_002\",\n  \"sessionID\": \"ses_split_1\",\n  \"type\": \"tool\",\n  \"state\": {\"output\": \"ghp_abcdefghijklmnopqrstuvwxyz0123456789\"}\n}\n",
        )
        .unwrap();

        let resolved = resolve_in_place_targets(&ses_path);
        assert_eq!(
            resolved,
            vec![
                ses_path.clone(),
                msg_1.clone(),
                prt_1_clean.clone(),
                msg_2.clone(),
                prt_2_dirty.clone(),
            ]
        );

        let mut receipts = Vec::new();
        for target in &resolved {
            receipts.push(redact_transcript_in_place(target, true).unwrap());
        }
        // Clean shards untouched with no .bak
        assert!(!receipts[0].modified);
        assert!(!ses_path.with_file_name("ses_split_1.json.bak").exists());
        assert!(!receipts[1].modified);
        assert!(!msg_1.with_file_name("msg_001.json.bak").exists());
        assert!(!receipts[2].modified);
        assert!(!prt_1_clean.with_file_name("prt_001.json.bak").exists());

        // Dirty shards scrubbed with verified .bak and structural keys preserved
        assert!(receipts[3].modified);
        assert!(receipts[3].backup_verified);
        assert!(msg_2.with_file_name("msg_002.json.bak").exists());
        let msg_2_after = std::fs::read_to_string(&msg_2).unwrap();
        assert!(msg_2_after.contains("call-sk-ant-structural-1234567890"));
        assert!(!msg_2_after.contains("AKIAABCDEFGHIJKLMNOP"));

        assert!(receipts[4].modified);
        assert!(receipts[4].backup_verified);
        assert!(prt_2_dirty.with_file_name("prt_001.json.bak").exists());
        let prt_2_after = std::fs::read_to_string(&prt_2_dirty).unwrap();
        assert!(!prt_2_after.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(prt_2_after.contains("\"messageID\": \"msg_002\""));

        // Second pass is cleanly idempotent across all resolved targets
        for target in &resolve_in_place_targets(&ses_path) {
            let second = redact_transcript_in_place(target, true).unwrap();
            assert!(!second.modified);
            assert_eq!(second.redactions_count, 0);
        }

        // 3. Reject path-traversal IDs like `../escape`
        assert!(!is_safe_single_segment_id("../escape"));
        assert!(!is_safe_single_segment_id("a/b"));
        assert!(!is_safe_single_segment_id(".."));
        assert!(!is_safe_single_segment_id(""));

        let trav_ses = oc_storage.join("session/proj-x/ses_trav.json");
        let escape_msg_dir = oc_storage.join("escape");
        std::fs::create_dir_all(&escape_msg_dir).unwrap();
        std::fs::write(escape_msg_dir.join("msg_evil.json"), "{}").unwrap();
        std::fs::write(&trav_ses, r#"{"id":"../escape"}"#).unwrap();
        assert_eq!(resolve_in_place_targets(&trav_ses), vec![trav_ses]);

        let trav_msg_ses = oc_storage.join("session/proj-x/ses_msg_trav.json");
        let trav_msg_dir = oc_storage.join("message/ses_msg_trav");
        std::fs::create_dir_all(&trav_msg_dir).unwrap();
        let trav_msg = trav_msg_dir.join("msg_001.json");
        std::fs::write(&trav_msg_ses, r#"{"id":"ses_msg_trav"}"#).unwrap();
        std::fs::write(&trav_msg, r#"{"id":"../escape"}"#).unwrap();
        assert_eq!(
            resolve_in_place_targets(&trav_msg_ses),
            vec![trav_msg_ses, trav_msg]
        );

        // 4. Reject oversized .json (> 16 MB)
        let huge_json = dir.path().join("huge.json");
        let huge_file = File::create(&huge_json).unwrap();
        huge_file
            .set_len((MAX_JSON_TRANSCRIPT_BYTES as u64) + 64)
            .unwrap();
        let huge_err = redact_transcript_in_place(&huge_json, false).unwrap_err();
        assert!(huge_err.to_string().contains("byte limit"));

        // 5. Malformed .json falls back to streaming line-by-line scrubbing
        let malformed_json = dir.path().join("broken.json");
        let malformed_content = "{\"bad\": \nsecret=AKIAABCDEFGHIJKLMNOP\n\"unclosed\n";
        std::fs::write(&malformed_json, malformed_content).unwrap();
        let mal_receipt = redact_transcript_in_place(&malformed_json, true).unwrap();
        assert!(mal_receipt.modified);
        assert!(mal_receipt.backup_verified);
        assert_eq!(mal_receipt.lines_scanned, 3);
        assert_eq!(mal_receipt.lines_modified, 1);
        assert_eq!(mal_receipt.redactions_count, 1);
        let mal_after = std::fs::read_to_string(&malformed_json).unwrap();
        assert!(!mal_after.contains("AKIAABCDEFGHIJKLMNOP"));
        assert!(mal_after.contains("secret=[REDACTED_SECRET]"));
    }

    #[test]
    fn test_resolve_in_place_targets_dir_and_json_symlink_rejection() {
        let dir = TempDir::new().unwrap();
        let logs = dir.path().join(".system_generated/logs");
        std::fs::create_dir_all(&logs).unwrap();
        let full = logs.join("transcript_full.jsonl");
        let compact = logs.join("transcript.jsonl");
        std::fs::write(&full, "{}\n").unwrap();
        std::fs::write(&compact, "{}\n").unwrap();

        assert_eq!(
            resolve_in_place_targets(dir.path()),
            vec![full.clone(), compact.clone()]
        );

        #[cfg(unix)]
        {
            let target_json = dir.path().join("ses_real.json");
            std::fs::write(&target_json, r#"{"id":"ses_real"}"#).unwrap();
            let link_json = dir.path().join("ses_link.json");
            std::os::unix::fs::symlink(&target_json, &link_json).unwrap();
            assert_eq!(
                resolve_in_place_targets(&link_json),
                vec![link_json.clone()]
            );
            let link_err = redact_transcript_in_place(&link_json, false).unwrap_err();
            assert!(link_err.to_string().contains("non-regular file"));
        }
    }
}
