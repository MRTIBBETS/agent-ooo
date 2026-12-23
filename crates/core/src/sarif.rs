use crate::detox::sanitizer::TranscriptScanReport;
use crate::detox::scrub::InPlaceRedactionReceipt;
use crate::discharge::canary::CanaryStatus;
use crate::discharge::gate::{CanaryGateReport, GateMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const SARIF_SCHEMA_URI: &str =
    "https://raw.githubusercontent.com/oasis-tcs/sarif-spec/main/sarif-2.1/schema/sarif-schema-2.1.0.json";
pub const SARIF_VERSION: &str = "2.1.0";
pub const MAX_SARIF_RESULTS: usize = 1000;

const TOOL_NAME: &str = "agent-ooo";
const TOOL_INFORMATION_URI: &str = "https://github.com/mrtibbets/agent-ooo";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifLog {
    #[serde(rename = "$schema")]
    pub schema: String,
    pub version: String,
    pub runs: Vec<SarifRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifRun {
    pub tool: SarifTool,
    pub results: Vec<SarifResult>,
    #[serde(default)]
    pub invocations: Vec<SarifInvocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifTool {
    pub driver: SarifDriver,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifDriver {
    pub name: String,
    pub version: String,
    pub information_uri: String,
    pub rules: Vec<SarifReportingDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifReportingDescriptor {
    pub id: String,
    pub name: String,
    pub short_description: SarifMessage,
    pub full_description: SarifMessage,
    pub default_configuration: SarifReportingConfiguration,
    pub properties: SarifRuleProperties,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifMessage {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifReportingConfiguration {
    pub level: SarifLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifRuleProperties {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SarifLevel {
    Error,
    Warning,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifResult {
    pub rule_id: String,
    pub rule_index: usize,
    pub level: SarifLevel,
    pub message: SarifMessage,
    pub locations: Vec<SarifLocation>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub partial_fingerprints: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifLocation {
    pub physical_location: SarifPhysicalLocation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifPhysicalLocation {
    pub artifact_location: SarifArtifactLocation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<SarifRegion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifArtifactLocation {
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri_base_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifRegion {
    pub start_line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SarifInvocation {
    pub execution_successful: bool,
}

#[derive(Clone, Copy)]
struct RuleSpec<'a> {
    id: &'a str,
    name: &'a str,
    short_description: &'a str,
    full_description: &'a str,
    default_level: SarifLevel,
    tags: &'a [&'a str],
}

struct ResultInput<'a> {
    spec: RuleSpec<'a>,
    level: SarifLevel,
    message: String,
    uri: String,
    start_line: usize,
    end_line: Option<usize>,
    fingerprint_discriminator: &'a str,
}

struct SarifBuilder {
    rules: Vec<SarifReportingDescriptor>,
    rule_indices: BTreeMap<String, usize>,
    results: Vec<SarifResult>,
}

impl SarifBuilder {
    fn new() -> Self {
        Self {
            rules: Vec::new(),
            rule_indices: BTreeMap::new(),
            results: Vec::new(),
        }
    }

    fn ensure_rule(&mut self, spec: RuleSpec<'_>) -> usize {
        if let Some(&idx) = self.rule_indices.get(spec.id) {
            return idx;
        }
        let idx = self.rules.len();
        self.rules.push(SarifReportingDescriptor {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            short_description: SarifMessage {
                text: spec.short_description.to_string(),
            },
            full_description: SarifMessage {
                text: spec.full_description.to_string(),
            },
            default_configuration: SarifReportingConfiguration {
                level: spec.default_level,
            },
            properties: SarifRuleProperties {
                tags: spec.tags.iter().map(|t| (*t).to_string()).collect(),
            },
        });
        self.rule_indices.insert(spec.id.to_string(), idx);
        idx
    }

    fn add_result(&mut self, input: ResultInput<'_>) {
        if self.results.len() >= MAX_SARIF_RESULTS {
            return;
        }
        let rule_index = self.ensure_rule(input.spec);
        let line = input.start_line.max(1);
        let fingerprint = compute_primary_line_hash(
            input.spec.id,
            &input.uri,
            line,
            input.fingerprint_discriminator,
        );
        let mut partial_fingerprints = BTreeMap::new();
        partial_fingerprints.insert("primaryLocationLineHash".to_string(), fingerprint);

        let uri_base_id = if is_repo_relative_uri(&input.uri) {
            Some("%SRCROOT%".to_string())
        } else {
            None
        };

        self.results.push(SarifResult {
            rule_id: input.spec.id.to_string(),
            rule_index,
            level: input.level,
            message: SarifMessage {
                text: input.message,
            },
            locations: vec![SarifLocation {
                physical_location: SarifPhysicalLocation {
                    artifact_location: SarifArtifactLocation {
                        uri: input.uri,
                        uri_base_id,
                    },
                    region: Some(SarifRegion {
                        start_line: line,
                        end_line: input.end_line.map(|e| e.max(line)),
                    }),
                },
            }],
            partial_fingerprints,
        });
    }

    fn finish(self, execution_successful: bool) -> SarifLog {
        SarifLog {
            schema: SARIF_SCHEMA_URI.to_string(),
            version: SARIF_VERSION.to_string(),
            runs: vec![SarifRun {
                tool: SarifTool {
                    driver: SarifDriver {
                        name: TOOL_NAME.to_string(),
                        version: env!("CARGO_PKG_VERSION").to_string(),
                        information_uri: TOOL_INFORMATION_URI.to_string(),
                        rules: self.rules,
                    },
                },
                results: self.results,
                invocations: vec![SarifInvocation {
                    execution_successful,
                }],
            }],
        }
    }
}

/// Computes a deterministic blake3 fingerprint from non-secret metadata only.
fn compute_primary_line_hash(rule_id: &str, uri: &str, line: usize, discriminator: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(rule_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(uri.as_bytes());
    hasher.update(b"\0");
    hasher.update(&line.to_le_bytes());
    hasher.update(b"\0");
    hasher.update(discriminator.as_bytes());
    hasher.finalize().to_hex().to_string()
}

fn is_repo_relative_uri(uri: &str) -> bool {
    !uri.is_empty()
        && !uri.starts_with("file://")
        && !uri.starts_with('/')
        && !uri.starts_with('<')
        && !is_windows_drive_prefix(uri)
}

fn is_windows_drive_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn slugify_rule_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "unknown".to_string()
    } else {
        out
    }
}

fn to_rule_name(prefix: &str, raw: &str) -> String {
    let mut out = String::from(prefix);
    for segment in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if segment.is_empty() {
            continue;
        }
        let mut chars = segment.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            for ch in chars {
                out.push(ch.to_ascii_lowercase());
            }
        }
    }
    if out == prefix {
        format!("{prefix}Unknown")
    } else {
        out
    }
}

fn forward_slashes(s: &str) -> String {
    s.replace('\\', "/")
}

fn strip_leading_dot_slash(s: &str) -> String {
    let mut current = s;
    while let Some(rest) = current.strip_prefix("./") {
        current = rest;
    }
    if current.is_empty() {
        ".".to_string()
    } else {
        current.to_string()
    }
}

fn strip_workspace_prefix(source_path: &Path, workspace_root: &Path) -> Option<String> {
    if let Ok(rel) = source_path.strip_prefix(workspace_root) {
        return Some(strip_leading_dot_slash(&forward_slashes(
            &rel.to_string_lossy(),
        )));
    }

    if let Ok(canon_root) = std::fs::canonicalize(workspace_root) {
        if let Ok(canon_source) = std::fs::canonicalize(source_path) {
            if let Ok(rel) = canon_source.strip_prefix(&canon_root) {
                return Some(strip_leading_dot_slash(&forward_slashes(
                    &rel.to_string_lossy(),
                )));
            }
        }

        if let (Some(parent), Some(file_name)) = (source_path.parent(), source_path.file_name()) {
            if let Ok(canon_parent) = std::fs::canonicalize(parent) {
                let joined = canon_parent.join(file_name);
                if let Ok(rel) = joined.strip_prefix(&canon_root) {
                    return Some(strip_leading_dot_slash(&forward_slashes(
                        &rel.to_string_lossy(),
                    )));
                }
            }
        }
    }

    None
}

/// Normalizes a finding source path into a SARIF artifact URI.
///
/// Repo-internal paths relative to `workspace_root` become clean forward-slash
/// relative paths without leading `./`. External absolute paths become `file://`
/// URIs. Synthetic labels such as `<git-diff>` are returned unmodified.
pub fn normalize_artifact_uri(source: &str, workspace_root: Option<&Path>) -> String {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return ".".to_string();
    }
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        return trimmed.to_string();
    }
    if trimmed.starts_with("file://") {
        return forward_slashes(trimmed);
    }

    if let Some(root) = workspace_root {
        let source_path = Path::new(trimmed);
        if let Some(rel) = strip_workspace_prefix(source_path, root) {
            return rel;
        }
        // Handle forward-slash normalized relative prefixes if raw Path differs on Windows
        let norm_src = forward_slashes(trimmed);
        let norm_root = forward_slashes(&root.to_string_lossy());
        let norm_root_trimmed = norm_root.trim_end_matches('/');
        if !norm_root_trimmed.is_empty() {
            if let Some(rest) = norm_src.strip_prefix(norm_root_trimmed) {
                if let Some(rel) = rest.strip_prefix('/') {
                    return strip_leading_dot_slash(rel);
                }
            }
        }
    }

    let normalized = forward_slashes(trimmed);
    if normalized.starts_with('/') {
        format!("file://{normalized}")
    } else if is_windows_drive_prefix(&normalized) {
        format!("file:///{normalized}")
    } else {
        strip_leading_dot_slash(&normalized)
    }
}

/// Converts one or more transcript secret scan reports into an OASIS SARIF v2.1.0 log.
pub fn transcript_scans_to_sarif(
    scans: &[&TranscriptScanReport],
    workspace_root: Option<&Path>,
) -> SarifLog {
    let mut builder = SarifBuilder::new();
    let tags = ["security", "secret", "transcript"];

    for scan in scans {
        let uri = normalize_artifact_uri(&scan.scanned_path, workspace_root);
        for finding in &scan.findings {
            let slug = slugify_rule_component(&finding.secret_type);
            let rule_id = format!("agent-ooo/secret/{slug}");
            let rule_name = to_rule_name("Secret", &finding.secret_type);
            let short_desc = format!("Potential leaked secret ({})", finding.secret_type);
            let full_desc = "Detected a credential or secret pattern in an AI agent transcript. Masked previews and line locations are reported without exposing raw secret values.";

            let start_line = finding.first_line.max(1);
            let end_line = finding.last_line.max(start_line);
            let message = format!(
                "Detected {} [{}] ({} occurrence(s)) in session {} (lines {}..{})",
                finding.secret_type,
                finding.masked_preview,
                finding.occurrences,
                scan.session_id,
                start_line,
                end_line
            );

            builder.add_result(ResultInput {
                spec: RuleSpec {
                    id: &rule_id,
                    name: &rule_name,
                    short_description: &short_desc,
                    full_description: full_desc,
                    default_level: SarifLevel::Error,
                    tags: &tags,
                },
                level: SarifLevel::Error,
                message,
                uri: uri.clone(),
                start_line,
                end_line: Some(end_line),
                fingerprint_discriminator: &finding.masked_preview,
            });
        }
    }

    builder.finish(true)
}

/// Converts in-place redaction receipts and errors into an OASIS SARIF v2.1.0 log.
pub fn in_place_redactions_to_sarif(
    receipts: &[InPlaceRedactionReceipt],
    errors: &[(String, String)],
    workspace_root: Option<&Path>,
) -> SarifLog {
    let mut builder = SarifBuilder::new();
    let redaction_tags = ["security", "remediation"];
    let error_tags = ["reliability", "remediation"];

    for receipt in receipts {
        if !receipt.modified {
            continue;
        }
        let uri = normalize_artifact_uri(&receipt.target_path, workspace_root);
        let backup_note = match &receipt.backup_path {
            Some(bp) => format!(
                ", backup {} (verified: {})",
                normalize_artifact_uri(bp, workspace_root),
                receipt.backup_verified
            ),
            None => String::new(),
        };
        let message = format!(
            "Redacted {} secret(s) in place across {}/{} line(s) (BLAKE3 {} -> {}{})",
            receipt.redactions_count,
            receipt.lines_modified,
            receipt.lines_scanned,
            receipt.original_blake3,
            receipt.final_blake3,
            backup_note
        );

        builder.add_result(ResultInput {
            spec: RuleSpec {
                id: "agent-ooo/remediation/in-place-redaction",
                name: "InPlaceSecretRedaction",
                short_description: "Transcript credentials redacted in place",
                full_description:
                    "Leaked credentials in an AI agent transcript were atomically redacted in place.",
                default_level: SarifLevel::Note,
                tags: &redaction_tags,
            },
            level: SarifLevel::Note,
            message,
            uri,
            start_line: 1,
            end_line: None,
            fingerprint_discriminator: &receipt.final_blake3,
        });
    }

    for (target_path, err) in errors {
        let uri = normalize_artifact_uri(target_path, workspace_root);
        let message = format!("Failed to redact transcript in place: {err}");
        builder.add_result(ResultInput {
            spec: RuleSpec {
                id: "agent-ooo/remediation/in-place-error",
                name: "InPlaceRedactionError",
                short_description: "In-place transcript redaction failed",
                full_description:
                    "An error prevented atomic in-place secret redaction on a target transcript.",
                default_level: SarifLevel::Error,
                tags: &error_tags,
            },
            level: SarifLevel::Error,
            message,
            uri,
            start_line: 1,
            end_line: None,
            fingerprint_discriminator: err,
        });
    }

    builder.finish(errors.is_empty())
}

/// Converts a pre-push or pre-commit gate report into an OASIS SARIF v2.1.0 log.
pub fn gate_report_to_sarif(
    report: &CanaryGateReport,
    gate_kind: &str,
    workspace_root: Option<&Path>,
) -> SarifLog {
    let mut builder = SarifBuilder::new();
    let canary_tags = ["reliability", "canary", "agent-ooo"];
    let secret_tags = ["security", "secret", "git-hook"];

    let checkpoint_uri = match workspace_root {
        Some(root) if root.join(".agent-ooo/checkpoint.json").is_file() => {
            ".agent-ooo/checkpoint.json".to_string()
        }
        _ => ".agent-ooo".to_string(),
    };

    if let Some(ref canary_report) = report.canary_report {
        for finding in &canary_report.findings {
            let level = match finding.status {
                CanaryStatus::Pass => continue,
                CanaryStatus::Warn => SarifLevel::Warning,
                CanaryStatus::Fail => match report.mode {
                    GateMode::Block => SarifLevel::Error,
                    GateMode::WarnOnly => SarifLevel::Warning,
                },
            };

            let slug = slugify_rule_component(&finding.code);
            let rule_id = format!("agent-ooo/canary/{slug}");
            let rule_name = to_rule_name("Canary", &finding.code);
            let short_desc = format!("Canary check finding ({})", finding.code);
            let full_desc =
                "Checkpoint or workspace verification canary detected an unresolved reliability or drift condition.";
            let message = format!("[{gate_kind}] {}: {}", finding.code, finding.message);

            builder.add_result(ResultInput {
                spec: RuleSpec {
                    id: &rule_id,
                    name: &rule_name,
                    short_description: &short_desc,
                    full_description: full_desc,
                    default_level: SarifLevel::Warning,
                    tags: &canary_tags,
                },
                level,
                message,
                uri: checkpoint_uri.clone(),
                start_line: 1,
                end_line: None,
                fingerprint_discriminator: &finding.message,
            });
        }
    }

    let secret_level = match report.mode {
        GateMode::Block => SarifLevel::Error,
        GateMode::WarnOnly => SarifLevel::Warning,
    };

    for leak in &report.secret_leaks {
        let slug = slugify_rule_component(&leak.secret_type);
        let rule_id = format!("agent-ooo/secret/{slug}");
        let rule_name = to_rule_name("Secret", &leak.secret_type);
        let short_desc = format!("Potential leaked secret ({})", leak.secret_type);
        let full_desc =
            "Detected a credential or secret pattern in workspace diffs, untracked files, or checkpoint artifacts.";
        let uri = normalize_artifact_uri(&leak.source, workspace_root);
        let line = leak.line.max(1);
        let message = format!(
            "[{gate_kind}] Detected {} [{}] in {} at line {}",
            leak.secret_type, leak.masked_preview, uri, line
        );

        builder.add_result(ResultInput {
            spec: RuleSpec {
                id: &rule_id,
                name: &rule_name,
                short_description: &short_desc,
                full_description: full_desc,
                default_level: SarifLevel::Error,
                tags: &secret_tags,
            },
            level: secret_level,
            message,
            uri,
            start_line: line,
            end_line: None,
            fingerprint_discriminator: &leak.masked_preview,
        });
    }

    builder.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detox::sanitizer::{scan_transcript_secrets, SecretFinding};
    use crate::discharge::canary::{CanaryFinding, CanaryReport};
    use crate::discharge::gate::{GateOutcome, SecretLeakLocation};
    use tempfile::TempDir;

    #[test]
    fn test_clean_transcript_scan_produces_valid_empty_sarif() {
        let scan = TranscriptScanReport {
            session_id: "sess-clean".to_string(),
            scanned_path: "/tmp/clean.jsonl".to_string(),
            lines_scanned: 42,
            total_occurrences: 0,
            distinct_secrets: 0,
            findings: Vec::new(),
        };

        let log = transcript_scans_to_sarif(&[&scan], None);
        let json = serde_json::to_string_pretty(&log).expect("serialize SARIF");
        let parsed: SarifLog = serde_json::from_str(&json).expect("round-trip SARIF");

        assert_eq!(parsed.schema, SARIF_SCHEMA_URI);
        assert_eq!(parsed.version, SARIF_VERSION);
        assert_eq!(parsed.runs.len(), 1);
        assert_eq!(parsed.runs[0].tool.driver.name, "agent-ooo");
        assert_eq!(
            parsed.runs[0].tool.driver.version,
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(
            parsed.runs[0].tool.driver.information_uri,
            "https://github.com/mrtibbets/agent-ooo"
        );
        assert!(parsed.runs[0].tool.driver.rules.is_empty());
        assert!(parsed.runs[0].results.is_empty());
        assert_eq!(parsed.runs[0].invocations.len(), 1);
        assert!(parsed.runs[0].invocations[0].execution_successful);
    }

    #[test]
    fn test_transcript_scans_rule_deduplication_and_index_alignment() {
        let dir = TempDir::new().unwrap();
        let file_a = dir.path().join("logs/sess-a.jsonl");
        let file_b = dir.path().join("logs/sess-b.jsonl");

        let scan_a = TranscriptScanReport {
            session_id: "sess-a".to_string(),
            scanned_path: file_a.to_string_lossy().to_string(),
            lines_scanned: 20,
            total_occurrences: 3,
            distinct_secrets: 2,
            findings: vec![
                SecretFinding {
                    secret_type: "aws_access_key".to_string(),
                    masked_preview: "AKIAABC...MNOP".to_string(),
                    occurrences: 2,
                    first_line: 4,
                    last_line: 9,
                },
                SecretFinding {
                    secret_type: "anthropic_api_key".to_string(),
                    masked_preview: "sk-ant-...UvWx".to_string(),
                    occurrences: 1,
                    first_line: 12,
                    last_line: 12,
                },
            ],
        };
        let scan_b = TranscriptScanReport {
            session_id: "sess-b".to_string(),
            scanned_path: file_b.to_string_lossy().to_string(),
            lines_scanned: 15,
            total_occurrences: 1,
            distinct_secrets: 1,
            findings: vec![SecretFinding {
                secret_type: "aws_access_key".to_string(),
                masked_preview: "AKIAXYZ...1234".to_string(),
                occurrences: 1,
                first_line: 7,
                last_line: 7,
            }],
        };

        let log = transcript_scans_to_sarif(&[&scan_a, &scan_b], Some(dir.path()));
        let run = &log.runs[0];
        assert_eq!(run.tool.driver.rules.len(), 2);
        assert_eq!(run.results.len(), 3);

        for result in &run.results {
            assert_eq!(result.level, SarifLevel::Error);
            let rule = &run.tool.driver.rules[result.rule_index];
            assert_eq!(rule.id, result.rule_id);
            assert!(result
                .partial_fingerprints
                .contains_key("primaryLocationLineHash"));
        }

        assert_eq!(run.results[0].rule_id, "agent-ooo/secret/aws-access-key");
        assert_eq!(run.results[0].rule_index, run.results[2].rule_index);
        assert_eq!(
            run.results[0].locations[0]
                .physical_location
                .artifact_location
                .uri,
            "logs/sess-a.jsonl"
        );
        assert_eq!(
            run.results[0].locations[0]
                .physical_location
                .artifact_location
                .uri_base_id
                .as_deref(),
            Some("%SRCROOT%")
        );
        assert_eq!(
            run.results[0].locations[0]
                .physical_location
                .region
                .as_ref()
                .map(|r| (r.start_line, r.end_line)),
            Some((4, Some(9)))
        );
        assert!(run.results[0].message.text.contains("sess-a"));
        assert!(run.results[0].message.text.contains("AKIAABC...MNOP"));
        assert_ne!(
            run.results[0].partial_fingerprints["primaryLocationLineHash"],
            run.results[2].partial_fingerprints["primaryLocationLineHash"]
        );
    }

    #[test]
    fn test_gate_report_block_vs_warn_only_and_checkpoint_location() {
        let dir = TempDir::new().unwrap();
        let canary_report = CanaryReport {
            structural_integrity: false,
            behavioral_status: CanaryStatus::Fail,
            findings: vec![
                CanaryFinding {
                    code: "checkpoint_structural_integrity".to_string(),
                    status: CanaryStatus::Pass,
                    message: "ok".to_string(),
                },
                CanaryFinding {
                    code: "unresolved_tool_failure".to_string(),
                    status: CanaryStatus::Fail,
                    message: "last tool exited 1".to_string(),
                },
                CanaryFinding {
                    code: "environment_register_freshness".to_string(),
                    status: CanaryStatus::Warn,
                    message: "HEAD moved".to_string(),
                },
            ],
        };

        let base_report = CanaryGateReport {
            outcome: GateOutcome::Block,
            mode: GateMode::Block,
            canary_report: Some(canary_report.clone()),
            secret_leaks: vec![SecretLeakLocation {
                source: "./.env".to_string(),
                line: 3,
                secret_type: "aws_access_key".to_string(),
                masked_preview: "AKIAABC...MNOP".to_string(),
            }],
            files_scanned: 2,
            elapsed_ms: 1.5,
        };

        // Without .agent-ooo/checkpoint.json, canary location falls back to .agent-ooo
        let block_log = gate_report_to_sarif(&base_report, "pre-push", Some(dir.path()));
        let block_results = &block_log.runs[0].results;
        assert_eq!(block_results.len(), 3);
        assert_eq!(block_results[0].level, SarifLevel::Error);
        assert_eq!(
            block_results[0].rule_id,
            "agent-ooo/canary/unresolved-tool-failure"
        );
        assert_eq!(
            block_results[0].locations[0]
                .physical_location
                .artifact_location
                .uri,
            ".agent-ooo"
        );
        assert_eq!(block_results[1].level, SarifLevel::Warning);
        assert_eq!(block_results[2].level, SarifLevel::Error);
        assert_eq!(
            block_results[2].locations[0]
                .physical_location
                .artifact_location
                .uri,
            ".env"
        );

        // With .agent-ooo/checkpoint.json present and WarnOnly mode
        std::fs::create_dir_all(dir.path().join(".agent-ooo")).unwrap();
        std::fs::write(dir.path().join(".agent-ooo/checkpoint.json"), "{}").unwrap();
        let warn_report = CanaryGateReport {
            outcome: GateOutcome::Warn,
            mode: GateMode::WarnOnly,
            ..base_report
        };
        let warn_log = gate_report_to_sarif(&warn_report, "pre-push", Some(dir.path()));
        let warn_results = &warn_log.runs[0].results;
        assert_eq!(warn_results.len(), 3);
        assert_eq!(warn_results[0].level, SarifLevel::Warning);
        assert_eq!(
            warn_results[0].locations[0]
                .physical_location
                .artifact_location
                .uri,
            ".agent-ooo/checkpoint.json"
        );
        assert_eq!(warn_results[1].level, SarifLevel::Warning);
        assert_eq!(warn_results[2].level, SarifLevel::Warning);
    }

    #[test]
    fn test_in_place_redactions_and_errors_to_sarif() {
        let dir = TempDir::new().unwrap();
        let receipts = vec![
            InPlaceRedactionReceipt {
                target_path: dir.path().join("dirty.jsonl").to_string_lossy().to_string(),
                backup_path: Some(
                    dir.path()
                        .join("dirty.jsonl.bak")
                        .to_string_lossy()
                        .to_string(),
                ),
                backup_verified: true,
                modified: true,
                lines_scanned: 10,
                lines_modified: 2,
                redactions_count: 3,
                bytes_before: 500,
                bytes_after: 450,
                original_blake3: "orig111".to_string(),
                final_blake3: "final222".to_string(),
            },
            InPlaceRedactionReceipt {
                target_path: dir.path().join("clean.jsonl").to_string_lossy().to_string(),
                backup_path: None,
                backup_verified: false,
                modified: false,
                lines_scanned: 5,
                lines_modified: 0,
                redactions_count: 0,
                bytes_before: 100,
                bytes_after: 100,
                original_blake3: "same".to_string(),
                final_blake3: "same".to_string(),
            },
        ];
        let errors = vec![(
            dir.path()
                .join("broken.jsonl")
                .to_string_lossy()
                .to_string(),
            "permission denied".to_string(),
        )];

        let log = in_place_redactions_to_sarif(&receipts, &errors, Some(dir.path()));
        let run = &log.runs[0];
        assert!(!run.invocations[0].execution_successful);
        assert_eq!(run.results.len(), 2);
        assert_eq!(
            run.results[0].rule_id,
            "agent-ooo/remediation/in-place-redaction"
        );
        assert_eq!(run.results[0].level, SarifLevel::Note);
        assert_eq!(
            run.results[0].locations[0]
                .physical_location
                .artifact_location
                .uri,
            "dirty.jsonl"
        );
        assert_eq!(
            run.results[1].rule_id,
            "agent-ooo/remediation/in-place-error"
        );
        assert_eq!(run.results[1].level, SarifLevel::Error);
        assert_eq!(
            run.results[1].locations[0]
                .physical_location
                .artifact_location
                .uri,
            "broken.jsonl"
        );
    }

    #[test]
    fn test_normalize_artifact_uri_cases() {
        let dir = TempDir::new().unwrap();
        let nested = dir.path().join("src/auth/mod.rs");
        std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
        std::fs::write(&nested, "").unwrap();

        assert_eq!(
            normalize_artifact_uri(&nested.to_string_lossy(), Some(dir.path())),
            "src/auth/mod.rs"
        );
        assert_eq!(
            normalize_artifact_uri("./src\\auth\\mod.rs", None),
            "src/auth/mod.rs"
        );
        assert_eq!(
            normalize_artifact_uri("/external/home/.claude/sess.jsonl", Some(dir.path())),
            "file:///external/home/.claude/sess.jsonl"
        );
        assert_eq!(
            normalize_artifact_uri("<git-diff>", Some(dir.path())),
            "<git-diff>"
        );
    }

    #[test]
    fn test_max_sarif_results_cap_is_enforced() {
        let findings: Vec<SecretFinding> = (1..=(MAX_SARIF_RESULTS + 50))
            .map(|idx| SecretFinding {
                secret_type: "aws_access_key".to_string(),
                masked_preview: format!("AKIA{:04}...ZZZZ", idx),
                occurrences: 1,
                first_line: idx,
                last_line: idx,
            })
            .collect();

        let scan = TranscriptScanReport {
            session_id: "sess-huge".to_string(),
            scanned_path: "huge.jsonl".to_string(),
            lines_scanned: MAX_SARIF_RESULTS + 50,
            total_occurrences: MAX_SARIF_RESULTS + 50,
            distinct_secrets: MAX_SARIF_RESULTS + 50,
            findings,
        };

        let log = transcript_scans_to_sarif(&[&scan], None);
        assert_eq!(log.runs[0].results.len(), MAX_SARIF_RESULTS);
    }

    #[test]
    fn test_raw_secret_never_appears_in_serialized_sarif() {
        let dir = TempDir::new().unwrap();
        let transcript = dir.path().join("leak.jsonl");
        let raw_aws = concat!("AKIA", "9988776655443322");
        let raw_ant = concat!("sk-ant-", "api03-SecretBodyValue1234567890XYZ");
        std::fs::write(
            &transcript,
            format!(
                "{{\"source\":\"USER\",\"content\":\"aws={raw_aws}\"}}\n\
                 {{\"source\":\"USER\",\"content\":\"ant={raw_ant}\"}}\n"
            ),
        )
        .unwrap();

        let scan = scan_transcript_secrets(&transcript).expect("scan transcript");
        let log = transcript_scans_to_sarif(&[&scan], Some(dir.path()));
        let serialized = serde_json::to_string_pretty(&log).expect("serialize SARIF");

        assert!(!serialized.contains(raw_aws));
        assert!(!serialized.contains(raw_ant));
        assert!(serialized.contains("AKIA998...3322"));
        assert!(serialized.contains("sk-ant-...0XYZ"));
    }
}
