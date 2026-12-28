use super::rules::CustomRuleSet;
use crate::checkin::parser::MAX_JSON_TRANSCRIPT_BYTES;
use crate::detox::scrub::{has_json_extension, read_bounded_bytes, resolve_in_place_targets};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor};
use std::path::Path;
use std::sync::LazyLock;

// Using regex to strip ANSI codes: CSI sequences (colors, cursor moves, clears)
// and OSC sequences (window titles, hyperlinks).
static ANSI_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1B\[[0-9;?]*[A-Za-z]|\x1B\][^\x07\x1B]*(?:\x07|\x1B\\)").unwrap()
});

// Common secret patterns. Each requires a realistic token body so prose
// mentioning "Bearer tokens" or "sk-" prefixes is not redacted.
static SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\bsk-ant-[A-Za-z0-9_\-]{20,}",                      // Anthropic
        r"|\bsk-(?:proj-)?[A-Za-z0-9_\-]{20,}",               // OpenAI
        r"|AIza[0-9A-Za-z_\-]{35}|\bAQ\.[A-Za-z0-9_\-]{30,}", // Google / GCP / Vertex API key
        r"|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,}", // GitHub
        r"|AKIA[0-9A-Z]{16}",                                 // AWS access key ID
        r"|eyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}", // JWT
        r"|(?i:bearer)\s+[A-Za-z0-9\-._~+/]{20,}=*",          // Bearer token
        r"|-----BEGIN [A-Z ]*PRIVATE KEY-----",               // PEM private key header
    ))
    .unwrap()
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretFinding {
    pub secret_type: String,
    pub masked_preview: String,
    pub occurrences: usize,
    pub first_line: usize,
    pub last_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptScanReport {
    pub session_id: String,
    pub scanned_path: String,
    pub lines_scanned: usize,
    pub total_occurrences: usize,
    pub distinct_secrets: usize,
    pub findings: Vec<SecretFinding>,
}

/// Decodes a base64url (or standard base64) byte slice without external dependencies.
fn decode_base64url(input: &[u8]) -> Option<Vec<u8>> {
    if input.len() > 4096 {
        return None;
    }
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;

    for &b in input {
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

/// Extracts the `role` claim from a JWT payload segment if present and safe.
fn extract_jwt_role(jwt: &str) -> Option<String> {
    let mut parts = jwt.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let decoded = decode_base64url(payload_b64.as_bytes())?;
    let val: Value = serde_json::from_slice(&decoded).ok()?;
    let role = val.get("role")?.as_str()?;
    if !role.is_empty()
        && role.len() <= 64
        && role
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Some(role.to_string())
    } else {
        None
    }
}

/// Classifies a matched secret string into a canonical secret type identifier.
/// For JWTs carrying a `role` claim (such as Supabase `service_role`), appends the role.
pub fn classify_secret(matched: &str) -> String {
    if matched.starts_with("sk-ant-") {
        "anthropic_api_key".to_string()
    } else if matched.starts_with("sk-") {
        "openai_api_key".to_string()
    } else if matched.starts_with("AIza") || matched.starts_with("AQ.") {
        "google_api_key".to_string()
    } else if matched.starts_with("gh") || matched.starts_with("github_pat_") {
        "github_token".to_string()
    } else if matched.starts_with("AKIA") {
        "aws_access_key".to_string()
    } else if matched.starts_with("eyJ") {
        match extract_jwt_role(matched) {
            Some(role) => format!("jwt (role: {role})"),
            None => "jwt".to_string(),
        }
    } else if matched.starts_with("-----BEGIN ") {
        "pem_private_key".to_string()
    } else {
        "bearer_token".to_string()
    }
}

/// Extracts the underlying token material (stripping any leading `Bearer ` prefix).
fn normalize_secret_token(matched: &str) -> &str {
    if matched.len() > 7 && matched[..6].eq_ignore_ascii_case("bearer") {
        matched[6..].trim_start()
    } else {
        matched
    }
}

/// Produces a redacted preview (`first 7 chars...last 4 chars`) so raw credentials are never echoed.
pub fn mask_secret_preview(matched: &str) -> String {
    if matched.starts_with("-----BEGIN ") {
        return matched.to_string();
    }
    let token = normalize_secret_token(matched);
    let char_count = token.chars().count();
    if char_count > 14 {
        let prefix: String = token.chars().take(7).collect();
        let mut suffix_chars: Vec<char> = token.chars().rev().take(4).collect();
        suffix_chars.reverse();
        let suffix: String = suffix_chars.into_iter().collect();
        format!("{prefix}...{suffix}")
    } else {
        "[REDACTED_SECRET]".to_string()
    }
}

#[derive(Debug, Clone, Copy)]
enum MatchSource<'a> {
    Builtin,
    Custom(&'a str),
}

fn next_secret_match<'a>(
    text: &'a str,
    pos: usize,
    rules: &'a CustomRuleSet,
) -> Option<(usize, usize, MatchSource<'a>)> {
    if pos >= text.len() {
        return None;
    }

    let builtin = SECRET_RE.find_at(text, pos);
    let custom = if rules.is_empty() {
        None
    } else {
        rules.find_next_match(text, pos)
    };

    match (builtin, custom) {
        (Some(b), Some((cs, ce, name))) => {
            if b.start() < cs || (b.start() == cs && b.end() >= ce) {
                Some((b.start(), b.end(), MatchSource::Builtin))
            } else {
                Some((cs, ce, MatchSource::Custom(name)))
            }
        }
        (Some(b), None) => Some((b.start(), b.end(), MatchSource::Builtin)),
        (None, Some((cs, ce, name))) => Some((cs, ce, MatchSource::Custom(name))),
        (None, None) => None,
    }
}

/// Scans a single line for secret matches, returning `(secret_type, masked_preview)` pairs
/// (capped at 16 matches per line) without retaining raw secret material.
pub fn scan_line_for_secrets(line: &str) -> Vec<(String, String)> {
    scan_line_for_secrets_with_rules(line, &CustomRuleSet::empty())
}

/// Scans a single line for built-in and custom secret matches, returning `(secret_type, masked_preview)`
/// pairs (capped at 16 matches per line) without retaining raw secret material.
pub fn scan_line_for_secrets_with_rules(
    line: &str,
    rules: &CustomRuleSet,
) -> Vec<(String, String)> {
    if !has_secret_candidate_with_rules(line.as_bytes(), rules) {
        return Vec::new();
    }

    if rules.is_empty() {
        return SECRET_RE
            .find_iter(line)
            .take(16)
            .map(|mat| {
                let raw = mat.as_str();
                (classify_secret(raw), mask_secret_preview(raw))
            })
            .collect();
    }

    let mut hits = Vec::new();
    let mut pos = 0usize;
    while hits.len() < 16 {
        let Some((start, end, source)) = next_secret_match(line, pos, rules) else {
            break;
        };
        let raw = &line[start..end];
        let secret_type = match source {
            MatchSource::Builtin => classify_secret(raw),
            MatchSource::Custom(name) => name.to_string(),
        };
        hits.push((secret_type, mask_secret_preview(raw)));
        pos = end.max(pos + 1);
    }
    hits
}

/// Fast byte-slice pre-check for ANSI CSI/OSC escape sequences (`0x1B`).
#[inline]
pub fn has_ansi_candidate(bytes: &[u8]) -> bool {
    bytes.contains(&0x1B)
}

/// Fast byte-slice pre-check for any prefix and minimum length of `SECRET_RE`.
#[inline]
pub fn has_secret_candidate(bytes: &[u8]) -> bool {
    // Shortest SECRET_RE match is AKIA[0-9A-Z]{16} (20 bytes).
    if bytes.len() < 20 {
        return false;
    }

    for i in 0..=(bytes.len() - 20) {
        let tail = &bytes[i..];
        let matched = match tail[0] {
            b's' => tail.starts_with(b"sk-"),
            b'A' => {
                tail.starts_with(b"AIza") || tail.starts_with(b"AQ.") || tail.starts_with(b"AKIA")
            }
            b'g' => {
                (tail.len() >= 4
                    && tail[1] == b'h'
                    && matches!(tail[2], b'p' | b'o' | b'u' | b's' | b'r')
                    && tail[3] == b'_')
                    || tail.starts_with(b"github_pat_")
            }
            b'e' => tail.starts_with(b"eyJ"),
            b'b' | b'B' => tail.len() >= 27 && tail[..6].eq_ignore_ascii_case(b"bearer"),
            b'-' => tail.starts_with(b"-----BEGIN "),
            _ => false,
        };
        if matched {
            return true;
        }
    }

    false
}

/// Fast byte-slice pre-check for built-in `SECRET_RE` or any active custom secret rule.
#[inline]
pub fn has_secret_candidate_with_rules(bytes: &[u8], rules: &CustomRuleSet) -> bool {
    if rules.is_empty() {
        return has_secret_candidate(bytes);
    }
    has_secret_candidate(bytes) || rules.has_candidate(bytes)
}

/// Returns true when raw JSON bytes contain a `\u` escape that could decode into a secret prefix.
#[inline]
pub(crate) fn contains_json_unicode_escape(bytes: &[u8]) -> bool {
    bytes.windows(2).any(|w| w == b"\\u")
}

fn record_secret_finding(
    raw: &str,
    secret_type: String,
    token: &str,
    line_num: usize,
    index_by_hash: &mut HashMap<blake3::Hash, usize>,
    findings: &mut Vec<SecretFinding>,
    total_occurrences: &mut usize,
) {
    // Hash normalized token so raw secret material is never retained in memory.
    let hash = blake3::hash(token.as_bytes());
    *total_occurrences += 1;

    if let Some(&idx) = index_by_hash.get(&hash) {
        findings[idx].occurrences += 1;
        findings[idx].last_line = line_num;
    } else {
        let idx = findings.len();
        index_by_hash.insert(hash, idx);
        findings.push(SecretFinding {
            secret_type,
            masked_preview: mask_secret_preview(raw),
            occurrences: 1,
            first_line: line_num,
            last_line: line_num,
        });
    }
}

fn scan_str_into(
    text: &str,
    line_num: usize,
    rules: &CustomRuleSet,
    index_by_hash: &mut HashMap<blake3::Hash, usize>,
    findings: &mut Vec<SecretFinding>,
    total_occurrences: &mut usize,
) {
    if !has_secret_candidate_with_rules(text.as_bytes(), rules) {
        return;
    }

    if rules.is_empty() {
        for mat in SECRET_RE.find_iter(text) {
            let raw = mat.as_str();
            let token = normalize_secret_token(raw);
            record_secret_finding(
                raw,
                classify_secret(raw),
                token,
                line_num,
                index_by_hash,
                findings,
                total_occurrences,
            );
        }
        return;
    }

    let mut pos = 0usize;
    while let Some((start, end, source)) = next_secret_match(text, pos, rules) {
        let raw = &text[start..end];
        let (secret_type, token) = match source {
            MatchSource::Builtin => (classify_secret(raw), normalize_secret_token(raw)),
            MatchSource::Custom(name) => (name.to_string(), raw),
        };
        record_secret_finding(
            raw,
            secret_type,
            token,
            line_num,
            index_by_hash,
            findings,
            total_occurrences,
        );
        pos = end.max(pos + 1);
    }
}

fn scan_json_value(
    value: &Value,
    line_num: usize,
    rules: &CustomRuleSet,
    index_by_hash: &mut HashMap<blake3::Hash, usize>,
    findings: &mut Vec<SecretFinding>,
    total_occurrences: &mut usize,
) {
    match value {
        Value::String(s) => scan_str_into(
            s,
            line_num,
            rules,
            index_by_hash,
            findings,
            total_occurrences,
        ),
        Value::Array(items) => {
            for item in items {
                scan_json_value(
                    item,
                    line_num,
                    rules,
                    index_by_hash,
                    findings,
                    total_occurrences,
                );
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                scan_json_value(
                    val,
                    line_num,
                    rules,
                    index_by_hash,
                    findings,
                    total_occurrences,
                );
            }
        }
        _ => {}
    }
}

fn scan_streaming_reader<R: BufRead>(
    mut reader: R,
    rules: &CustomRuleSet,
    index_by_hash: &mut HashMap<blake3::Hash, usize>,
    findings: &mut Vec<SecretFinding>,
    total_occurrences: &mut usize,
    lines_scanned: &mut usize,
) -> crate::Result<()> {
    let mut line = String::new();
    let mut line_num = 0usize;

    loop {
        line.clear();
        let bytes_read = reader.read_line(&mut line)?;
        if bytes_read == 0 {
            break;
        }
        line_num += 1;

        if line.trim().is_empty() {
            continue;
        }
        *lines_scanned += 1;

        let line_bytes = line.as_bytes();
        if !has_secret_candidate_with_rules(line_bytes, rules)
            && !contains_json_unicode_escape(line_bytes)
        {
            continue;
        }

        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            scan_json_value(
                &value,
                line_num,
                rules,
                index_by_hash,
                findings,
                total_occurrences,
            );
        } else {
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
            scan_str_into(
                trimmed,
                line_num,
                rules,
                index_by_hash,
                findings,
                total_occurrences,
            );
        }
    }

    Ok(())
}

/// Streams a transcript file in constant memory and returns deduplicated, masked secret findings.
/// Automatically prefers a sibling `transcript_full.jsonl` when `path` is `transcript.jsonl`.
pub fn scan_transcript_secrets(path: &Path) -> crate::Result<TranscriptScanReport> {
    scan_transcript_secrets_with_rules(path, &CustomRuleSet::empty())
}

/// Streams a transcript file in constant memory using built-in and custom rules
/// (or reads bounded `.json` and OpenCode split-storage files), returning deduplicated,
/// masked secret findings.
pub fn scan_transcript_secrets_with_rules(
    path: &Path,
    rules: &CustomRuleSet,
) -> crate::Result<TranscriptScanReport> {
    let target_path = crate::checkin::discovery::resolve_scan_target(path);
    let session_id = crate::checkin::discovery::session_id_for(&target_path);

    let mut index_by_hash: HashMap<blake3::Hash, usize> = HashMap::new();
    let mut findings: Vec<SecretFinding> = Vec::new();
    let mut lines_scanned = 0usize;
    let mut total_occurrences = 0usize;

    if has_json_extension(&target_path) {
        let targets = resolve_in_place_targets(&target_path);
        for sub_target in targets {
            if has_json_extension(&sub_target) {
                let raw_bytes = read_bounded_bytes(&sub_target, MAX_JSON_TRANSCRIPT_BYTES)?;

                if let Ok(value) = serde_json::from_slice::<Value>(&raw_bytes) {
                    lines_scanned += raw_bytes
                        .split(|&b| b == b'\n')
                        .filter(|l| !l.iter().all(|b| b.is_ascii_whitespace()))
                        .count();
                    scan_json_value(
                        &value,
                        1,
                        rules,
                        &mut index_by_hash,
                        &mut findings,
                        &mut total_occurrences,
                    );
                } else {
                    scan_streaming_reader(
                        BufReader::new(Cursor::new(&raw_bytes)),
                        rules,
                        &mut index_by_hash,
                        &mut findings,
                        &mut total_occurrences,
                        &mut lines_scanned,
                    )?;
                }
            } else {
                let file = File::open(&sub_target)?;
                scan_streaming_reader(
                    BufReader::new(file),
                    rules,
                    &mut index_by_hash,
                    &mut findings,
                    &mut total_occurrences,
                    &mut lines_scanned,
                )?;
            }
        }
    } else {
        let file = File::open(&target_path)?;
        scan_streaming_reader(
            BufReader::new(file),
            rules,
            &mut index_by_hash,
            &mut findings,
            &mut total_occurrences,
            &mut lines_scanned,
        )?;
    }

    Ok(TranscriptScanReport {
        session_id,
        scanned_path: target_path.to_string_lossy().to_string(),
        lines_scanned,
        total_occurrences,
        distinct_secrets: findings.len(),
        findings,
    })
}

fn mask_secrets_cow_with_rules<'a>(
    content: &'a str,
    rules: &CustomRuleSet,
) -> (std::borrow::Cow<'a, str>, usize) {
    if !has_secret_candidate_with_rules(content.as_bytes(), rules) {
        return (std::borrow::Cow::Borrowed(content), 0);
    }

    if rules.is_empty() {
        let mut redactions = 0;
        let masked = SECRET_RE.replace_all(content, |_: &regex::Captures| {
            redactions += 1;
            "[REDACTED_SECRET]"
        });
        return (masked, redactions);
    }

    let Some((mut start, mut end, _)) = next_secret_match(content, 0, rules) else {
        return (std::borrow::Cow::Borrowed(content), 0);
    };

    let mut out = String::with_capacity(content.len());
    let mut last_copied = 0usize;
    let mut redactions = 0usize;

    loop {
        out.push_str(&content[last_copied..start]);
        out.push_str("[REDACTED_SECRET]");
        redactions += 1;
        last_copied = end;

        let next_pos = end.max(start + 1);
        match next_secret_match(content, next_pos, rules) {
            Some((s, e, _)) => {
                start = s;
                end = e;
            }
            None => break,
        }
    }

    out.push_str(&content[last_copied..]);
    (std::borrow::Cow::Owned(out), redactions)
}

/// Masks detected secrets in `content` without stripping ANSI escape sequences.
pub fn redact_secrets_only(content: &str) -> (String, usize) {
    redact_secrets_only_with_rules(content, &CustomRuleSet::empty())
}

/// Masks built-in and custom secrets in `content` without stripping ANSI escape sequences.
pub fn redact_secrets_only_with_rules(content: &str, rules: &CustomRuleSet) -> (String, usize) {
    let (masked, redactions) = mask_secrets_cow_with_rules(content, rules);
    (masked.into_owned(), redactions)
}

/// Sanitizes a string by stripping ANSI escape codes and masking detected secrets.
pub fn sanitize_content(content: &str) -> (String, usize) {
    sanitize_content_with_rules(content, &CustomRuleSet::empty())
}

/// Sanitizes a string by stripping ANSI escape codes and masking built-in and custom secrets.
pub fn sanitize_content_with_rules(content: &str, rules: &CustomRuleSet) -> (String, usize) {
    let check_ansi = has_ansi_candidate(content.as_bytes());
    let (masked, redactions) = mask_secrets_cow_with_rules(content, rules);

    if !check_ansi {
        return (masked.into_owned(), redactions);
    }

    let cleaned = ANSI_RE.replace_all(&masked, "");
    (cleaned.into_owned(), redactions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_ansi() {
        let input = "Hello \x1B[31mWorld\x1B[0m!";
        let (output, _) = sanitize_content(input);
        assert_eq!(output, "Hello World!");
    }

    #[test]
    fn test_sanitize_secrets() {
        let input = "My key is sk-1234567890abcdef1234567890abcdef1234567890abcdef and Bearer abcDEF1234567890ghijKLMN";
        let (output, count) = sanitize_content(input);
        assert!(output.contains("[REDACTED_SECRET]"));
        assert_eq!(count, 2);
    }

    #[test]
    fn test_sanitize_cloud_keys() {
        let input = concat!(
            "anthropic=sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx ",
            "gcp=AIzaSyA1234567890abcdefghijklmnopqrstuv ",
            "gh=ghp_abcdefghijklmnopqrstuvwxyz0123456789 ",
            "aws=AKIAABCDEFGHIJKLMNOP ",
            "jwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N",
        );
        let (output, count) = sanitize_content(input);
        assert_eq!(count, 5, "output was: {output}");
        assert!(!output.contains("AKIA"));
    }

    #[test]
    fn test_prose_is_not_redacted() {
        let input = "Use Bearer tokens for auth. The bearer token. Prefix keys with sk- and rotate them. Run task-before-startup-sequence-hook, see #ask-multiple-agents-together.";
        let (output, count) = sanitize_content(input);
        assert_eq!(count, 0);
        assert_eq!(output, input);
    }

    #[test]
    fn test_sanitize_extended_ansi() {
        let input = "\x1B[2K\x1B[1;32mok\x1B[0m \x1B]0;title\x07done";
        let (output, _) = sanitize_content(input);
        assert_eq!(output, "ok done");
    }

    #[test]
    fn test_scan_transcript_secrets_deduplicates_and_masks() {
        use std::io::Write;
        let dir = tempfile::TempDir::new().unwrap();
        let compact = dir.path().join("transcript.jsonl");
        let full = dir.path().join("transcript_full.jsonl");

        // Write truncated compact transcript with no secrets
        std::fs::write(&compact, r#"{"source":"USER","content":"truncated"}"#).unwrap();

        // Write full transcript with duplicate Anthropic keys and an AWS key
        let mut f = File::create(&full).unwrap();
        writeln!(
            f,
            r#"{{"source":"USER","content":"key1=sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx"}}"#
        )
        .unwrap();
        writeln!(
            f,
            r#"{{"source":"MODEL","tool_calls":[{{"name":"run","args":"export K=sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx && aws=AKIAABCDEFGHIJKLMNOP"}}]}}"#
        )
        .unwrap();

        // Passing `compact` should automatically scan sibling `transcript_full.jsonl`
        let report = scan_transcript_secrets(&compact).unwrap();
        assert!(report.scanned_path.ends_with("transcript_full.jsonl"));
        assert_eq!(report.lines_scanned, 2);
        assert_eq!(report.total_occurrences, 3);
        assert_eq!(report.distinct_secrets, 2);

        assert_eq!(report.findings[0].secret_type, "anthropic_api_key");
        assert_eq!(report.findings[0].masked_preview, "sk-ant-...UvWx");
        assert_eq!(report.findings[0].occurrences, 2);
        assert_eq!(report.findings[0].first_line, 1);
        assert_eq!(report.findings[0].last_line, 2);

        assert_eq!(report.findings[1].secret_type, "aws_access_key");
        assert_eq!(report.findings[1].masked_preview, "AKIAABC...MNOP");
        assert_eq!(report.findings[1].occurrences, 1);
    }

    #[test]
    fn test_jwt_role_extraction() {
        // Payload is {"role":"service_role","iss":"supabase"} -> eyJyb2xlIjoic2VydmljZV9yb2xlIiwiaXNzIjoic3VwYWJhc2UifQ
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoic2VydmljZV9yb2xlIiwiaXNzIjoic3VwYWJhc2UifQ.signature12345";
        assert_eq!(classify_secret(jwt), "jwt (role: service_role)");
    }

    #[test]
    fn test_scan_line_for_secrets_masks_and_caps() {
        assert!(scan_line_for_secrets("clean log line without credentials").is_empty());

        let aws = concat!("AKIA", "ABCDEFGHIJKLMNOP");
        let ant = concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWx");
        let line = format!("aws={aws} ant={ant}");
        let hits = scan_line_for_secrets(&line);
        assert_eq!(hits.len(), 2);
        assert_eq!(
            hits[0],
            ("aws_access_key".to_string(), "AKIAABC...MNOP".to_string())
        );
        assert_eq!(
            hits[1],
            (
                "anthropic_api_key".to_string(),
                "sk-ant-...UvWx".to_string()
            )
        );

        let repeated = std::iter::repeat_n(aws, 20).collect::<Vec<_>>().join(" ");
        let capped = scan_line_for_secrets(&repeated);
        assert_eq!(capped.len(), 16);
    }

    #[test]
    fn test_custom_rules_sanitize_scan_overlap_and_unicode_escape() {
        use std::io::Write;
        let dir = tempfile::TempDir::new().unwrap();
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
name = "acme_internal_key"
prefix = "acme_key_"

[[rules]]
name = "slack_bot_token"
prefix = "xoxb-"
pattern = 'xoxb-[0-9A-Za-z-]{20,}'

[[rules]]
name = "unprefixed_vault_token"
pattern = 'VAULT_TOKEN_[A-Z0-9]{12}'

[[rules]]
name = "disabled_secret"
prefix = "dis_key_"
enabled = false

[[rules]]
name = "extended_anthropic"
prefix = "sk-ant-"
pattern = 'sk-ant-[A-Za-z0-9_\-]{20,}:EXT'
"#,
        )
        .unwrap();

        let rules = CustomRuleSet::load_from_workspace(dir.path()).unwrap();

        // Prose and disabled rules are untouched
        let prose =
            "Use rk_live_ prefixes carefully. Ignore dis_key_1234567890abcdef and acme_key_short.";
        assert_eq!(
            sanitize_content_with_rules(prose, &rules),
            (prose.to_string(), 0)
        );
        assert!(scan_line_for_secrets_with_rules(prose, &rules).is_empty());

        // Custom rules + overlapping built-in rules resolve deterministically without double counting
        let mixed = "s=rk_live_1234567890abcdef internal=acme_key_1234567890ab slack=xoxb-1234567890-abcdefghij v=VAULT_TOKEN_ABCD1234EFGH auth=Bearer rk_live_1234567890abcdef ant=sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx:EXT";
        let (redacted, count) = redact_secrets_only_with_rules(mixed, &rules);
        assert_eq!(count, 6);
        assert!(!redacted.contains("rk_live_"));
        assert!(!redacted.contains("acme_key_"));
        assert!(!redacted.contains("xoxb-"));
        assert!(!redacted.contains("VAULT_TOKEN_"));
        assert!(!redacted.contains(":EXT"));

        let hits = scan_line_for_secrets_with_rules(mixed, &rules);
        assert_eq!(hits.len(), 6);
        assert_eq!(hits[0].0, "stripe_restricted_key");
        assert_eq!(hits[1].0, "acme_internal_key");
        assert_eq!(hits[2].0, "slack_bot_token");
        assert_eq!(hits[3].0, "unprefixed_vault_token");
        assert_eq!(hits[4].0, "bearer_token");
        assert_eq!(hits[5].0, "extended_anthropic");

        // JSON unicode-escaped custom secret (\u0072 -> 'r') in transcript scan
        let transcript = dir.path().join("transcript.jsonl");
        let mut f = File::create(&transcript).unwrap();
        writeln!(
            f,
            r#"{{"source":"MODEL","content":"escaped=\u0072k_live_1234567890abcdef"}}"#
        )
        .unwrap();
        let report = scan_transcript_secrets_with_rules(&transcript, &rules).unwrap();
        assert_eq!(report.total_occurrences, 1);
        assert_eq!(report.distinct_secrets, 1);
        assert_eq!(report.findings[0].secret_type, "stripe_restricted_key");
        assert_eq!(report.findings[0].masked_preview, "rk_live...cdef");
    }

    #[test]
    fn test_scan_pretty_json_unicode_escape_and_opencode_split_storage() {
        let dir = tempfile::TempDir::new().unwrap();

        // 1. Pretty-printed .json with \uXXXX escape
        let gem_json = dir.path().join("session-gem.json");
        std::fs::write(
            &gem_json,
            concat!(
                "{\n",
                "  \"sessionId\": \"gem-scan-1\",\n",
                "  \"messages\": [\n",
                "    {\"type\": \"gemini\", \"content\": \"escaped \\u0073k-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx\"}\n",
                "  ]\n",
                "}\n"
            ),
        )
        .unwrap();
        let gem_report = scan_transcript_secrets(&gem_json).unwrap();
        assert_eq!(gem_report.session_id, "session-gem");
        assert_eq!(gem_report.total_occurrences, 1);
        assert_eq!(gem_report.distinct_secrets, 1);
        assert_eq!(gem_report.findings[0].secret_type, "anthropic_api_key");
        assert!(gem_report.lines_scanned >= 5);

        // 2. OpenCode split-storage (ses_ + msg_ + prt_)
        let oc_storage = dir.path().join("opencode/storage");
        let ses_path = oc_storage.join("session/proj-x/ses_scan_1.json");
        let msg_dir = oc_storage.join("message/ses_scan_1");
        let part_dir = oc_storage.join("part/msg_001");
        std::fs::create_dir_all(ses_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&msg_dir).unwrap();
        std::fs::create_dir_all(&part_dir).unwrap();

        std::fs::write(&ses_path, r#"{"id":"ses_scan_1"}"#).unwrap();
        std::fs::write(
            msg_dir.join("msg_001.json"),
            r#"{"id":"msg_001","sessionID":"ses_scan_1","content":"aws=AKIAABCDEFGHIJKLMNOP"}"#,
        )
        .unwrap();
        std::fs::write(
            part_dir.join("prt_001.json"),
            "{\n  \"id\": \"prt_001\",\n  \"type\": \"tool\",\n  \"output\": \"gh=ghp_abcdefghijklmnopqrstuvwxyz0123456789\"\n}\n",
        )
        .unwrap();

        let oc_report = scan_transcript_secrets(&ses_path).unwrap();
        assert_eq!(oc_report.session_id, "ses_scan_1");
        assert_eq!(oc_report.scanned_path, ses_path.to_string_lossy());
        assert_eq!(oc_report.total_occurrences, 2);
        assert_eq!(oc_report.distinct_secrets, 2);

        // 3. Oversized .json (> 16 MB) is rejected cleanly
        let huge_json = dir.path().join("huge_scan.json");
        let f = File::create(&huge_json).unwrap();
        f.set_len((MAX_JSON_TRANSCRIPT_BYTES as u64) + 128).unwrap();
        let err = scan_transcript_secrets(&huge_json).unwrap_err();
        assert!(err.to_string().contains("byte limit"));
    }
}
