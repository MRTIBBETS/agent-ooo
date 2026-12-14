use super::arena::MemoryArena;
use super::rules::CustomRuleSet;
use super::sanitizer::sanitize_content_with_rules;
use super::spillover::manage_spillover_with_handle;
use super::DetoxReceipt;

use serde_json::Value;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

const MAX_RECALL_HANDLES: usize = 256;

fn push_recall_handle(handles: &mut Vec<String>, handle: String) {
    if !handles.contains(&handle) {
        if handles.len() >= MAX_RECALL_HANDLES {
            handles.remove(0);
        }
        handles.push(handle);
    }
}

/// Recursively sanitizes Claude Code style content: a plain string, or an array of
/// blocks whose `text`, `thinking`, or nested `content` fields carry strings.
/// Returns (redactions, net change in string length).
fn sanitize_nested(
    value: &mut Value,
    workspace_dir: &Path,
    rules: &CustomRuleSet,
    receipt: &mut DetoxReceipt,
) -> (usize, i64) {
    match value {
        Value::String(s) => {
            let original_len = s.len() as i64;
            let (clean, red) = sanitize_content_with_rules(s, rules);
            let final_str = match manage_spillover_with_handle(&clean, workspace_dir) {
                Ok((spilled_str, Some(handle))) => {
                    receipt.spilled_payloads_count += 1;
                    push_recall_handle(&mut receipt.recall_handles, handle);
                    spilled_str
                }
                Ok((unchanged, None)) => unchanged,
                Err(_) => clean,
            };
            let d = final_str.len() as i64 - original_len;
            *s = final_str;
            (red, d)
        }
        Value::Array(items) => items.iter_mut().fold((0, 0), |(r, d), item| {
            let (r2, d2) = sanitize_nested(item, workspace_dir, rules, receipt);
            (r + r2, d + d2)
        }),
        Value::Object(map) => {
            let mut totals = (0, 0);
            for (key, field) in map.iter_mut() {
                if matches!(
                    key.as_str(),
                    "id" | "tool_use_id"
                        | "uuid"
                        | "parentUuid"
                        | "sessionId"
                        | "type"
                        | "role"
                        | "source"
                        | "status"
                        | "name"
                        | "ToolName"
                ) {
                    continue;
                }
                let (r, d) = sanitize_nested(field, workspace_dir, rules, receipt);
                totals.0 += r;
                totals.1 += d;
            }
            totals
        }
        _ => (0, 0),
    }
}

/// Executes the detox pipeline on a given transcript path.
pub fn execute_detox(
    transcript_path: &Path,
    workspace_dir: &Path,
) -> Result<(MemoryArena, DetoxReceipt), String> {
    let rules = CustomRuleSet::load_from_workspace(workspace_dir).map_err(|e| e.to_string())?;
    let target_path = crate::checkin::discovery::resolve_scan_target(transcript_path);
    let file = File::open(target_path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);

    // Initialize the generational arena (let's say we hold up to 100 turns in transient before evicting)
    let mut arena = MemoryArena::new(100);
    // Sanitized byte size of each transient item, in the same order as the arena ring buffer
    let mut transient_sizes: VecDeque<usize> = VecDeque::with_capacity(101);

    let mut receipt = DetoxReceipt {
        raw_bytes: 0,
        sanitized_bytes: 0,
        evicted_tokens: 0,
        evicted_bytes: 0,
        spilled_payloads_count: 0,
        redactions_count: 0,
        recall_handles: Vec::new(),
    };

    for line in reader.lines() {
        let line = line.map_err(|e| e.to_string())?;

        if let Ok(mut value) = serde_json::from_str::<Value>(&line) {
            // Skip Claude Code sidechain sub-queries so they do not pollute the main session
            if value.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }

            // Count raw bytes only for parsed lines so raw and sanitized totals are comparable
            receipt.raw_bytes += line.len();
            // Check if it's a root system prompt to pin it (excluding transient runtime notifications)
            let source = value
                .get("source")
                .or_else(|| value.get("role"))
                .or_else(|| value.get("type"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_uppercase();
            let step_type = value
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_uppercase();

            let is_system = (source == "SYSTEM" || source == "SYSTEM_PROMPT")
                && step_type != "SYSTEM_MESSAGE"
                && step_type != "CHECKPOINT";
            let is_explicit_user =
                matches!(source.as_str(), "USER" | "USER_EXPLICIT" | "USER_INPUT")
                    && value
                        .get("message")
                        .and_then(|m| m.get("content"))
                        .and_then(|c| c.as_array())
                        .map(|blocks| {
                            blocks.iter().any(|b| {
                                b.get("type").and_then(|t| t.as_str()) != Some("tool_result")
                            })
                        })
                        .unwrap_or(true);

            // Net change in decoded string length for this line (negative = bytes removed)
            let mut delta: i64 = 0;

            // Sanitize content and top-level thinking
            for top_key in ["content", "thinking"] {
                if let Some(content_val) = value.get_mut(top_key) {
                    if let Some(content_str) = content_val.as_str() {
                        let original_len = content_str.len() as i64;
                        let (sanitized_str, red_count) =
                            sanitize_content_with_rules(content_str, &rules);
                        receipt.redactions_count += red_count;

                        // Check for spillover (large tool outputs)
                        let final_str =
                            match manage_spillover_with_handle(&sanitized_str, workspace_dir) {
                                Ok((final_str, Some(handle))) => {
                                    receipt.spilled_payloads_count += 1;
                                    push_recall_handle(&mut receipt.recall_handles, handle);
                                    final_str
                                }
                                Ok((final_str, None)) => final_str,
                                Err(e) => {
                                    eprintln!("Warning: Spillover failed - {}", e);
                                    sanitized_str
                                }
                            };
                        delta += final_str.len() as i64 - original_len;
                        *content_val = Value::String(final_str);
                    }
                }
            }

            // Also check tool call payloads if they are embedded differently
            if let Some(tool_responses) = value
                .get_mut("tool_responses")
                .and_then(|v| v.as_array_mut())
            {
                for resp in tool_responses {
                    if let Some(output_val) = resp.get_mut("output") {
                        if let Some(output_str) = output_val.as_str() {
                            let original_len = output_str.len() as i64;
                            let (sanitized_str, red_count) =
                                sanitize_content_with_rules(output_str, &rules);
                            receipt.redactions_count += red_count;

                            if let Ok((final_str, maybe_handle)) =
                                manage_spillover_with_handle(&sanitized_str, workspace_dir)
                            {
                                if let Some(handle) = maybe_handle {
                                    receipt.spilled_payloads_count += 1;
                                    push_recall_handle(&mut receipt.recall_handles, handle);
                                }
                                delta += final_str.len() as i64 - original_len;
                                *output_val = Value::String(final_str);
                            }
                        }
                    }
                }
            }

            // Also sanitize tool_calls arguments (Antigravity / OpenAI function call schema)
            if let Some(tool_calls) = value.get_mut("tool_calls") {
                let (red_count, d) =
                    sanitize_nested(tool_calls, workspace_dir, &rules, &mut receipt);
                receipt.redactions_count += red_count;
                delta += d;
            }

            // Claude Code nests text under message.content (string or array of blocks)
            if let Some(message_content) =
                value.get_mut("message").and_then(|m| m.get_mut("content"))
            {
                let (red_count, d) =
                    sanitize_nested(message_content, workspace_dir, &rules, &mut receipt);
                receipt.redactions_count += red_count;
                delta += d;
            }

            // Sanitized size = raw line size adjusted by the real change in field lengths.
            // Re-serializing would silently unescape sequences like \u003c and inflate savings.
            let line_sanitized = (line.len() as i64 + delta).max(0) as usize;
            receipt.sanitized_bytes += line_sanitized;

            // Load into arena
            if is_system {
                arena.pin_gen0(value);
            } else {
                if is_explicit_user {
                    arena.pin_user_anchor(value.clone());
                }
                transient_sizes.push_back(line_sanitized);
                if arena.push_transient(value).is_some() {
                    let evicted_size = transient_sizes.pop_front().unwrap_or(0);
                    receipt.evicted_bytes += evicted_size as u64;
                    receipt.evicted_tokens += evicted_size / 4; // Naive token estimation
                }
            }
        }
    }

    Ok((arena, receipt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::{NamedTempFile, TempDir};

    #[test]
    fn escaped_characters_are_not_counted_as_savings() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"source":"MODEL","content":"\u003cdiv\u003e plain html \u003c/div\u003e"}}"#
        )
        .unwrap();
        let dir = TempDir::new().unwrap();

        let (_, receipt) = execute_detox(file.path(), dir.path()).unwrap();
        assert_eq!(receipt.raw_bytes, receipt.sanitized_bytes);
        assert_eq!(receipt.redactions_count, 0);
    }

    #[test]
    fn claude_code_content_is_sanitized() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(file, r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","content":"\u001b[31mkey=AKIAABCDEFGHIJKLMNOP\u001b[0m"}}]}}}}"#).unwrap();
        writeln!(file, "not json").unwrap();
        let dir = TempDir::new().unwrap();

        let (_, receipt) = execute_detox(file.path(), dir.path()).unwrap();
        assert_eq!(receipt.redactions_count, 1);
        // Unparseable lines are excluded from both totals
        assert!(receipt.raw_bytes > 0);
        assert!(receipt.sanitized_bytes < receipt.raw_bytes + "[REDACTED_SECRET]".len());
    }

    #[test]
    fn skips_sidechain_and_tracks_recall_handles_and_evicted_bytes() {
        let mut file = NamedTempFile::new().unwrap();
        // Sidechain line should be skipped completely
        writeln!(
            file,
            r#"{{"isSidechain":true,"source":"USER","content":"sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx"}}"#
        )
        .unwrap();
        // Oversized payload (>512 KB) should spill and populate recall_handles
        let big = "a".repeat(512 * 1024 + 64);
        writeln!(file, r#"{{"source":"MODEL","content":"{big}"}}"#).unwrap();

        let dir = TempDir::new().unwrap();
        let (arena, receipt) = execute_detox(file.path(), dir.path()).unwrap();
        assert_eq!(receipt.redactions_count, 0);
        assert_eq!(arena.transient().len(), 1);
        assert_eq!(receipt.spilled_payloads_count, 1);
        assert_eq!(receipt.recall_handles.len(), 1);
        assert!(receipt.recall_handles[0].ends_with(".bin"));
    }
}
