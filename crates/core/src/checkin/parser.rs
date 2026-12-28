use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

const MAX_TRACKED_TOOLS: usize = 64;
const MAX_STORED_TOOL_CALLS: usize = 4096;
const MAX_UNKNOWN_TOP_LEVEL_KEYS: usize = 24;
const MAX_SUSPECTED_TOOL_KEYS: usize = 12;
const MAX_CHILD_SESSIONS: usize = 64;
pub(crate) const MAX_JSON_TRANSCRIPT_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_OPENCODE_MESSAGES: usize = 512;
pub(crate) const MAX_OPENCODE_MESSAGE_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_OPENCODE_PARTS_PER_MESSAGE: usize = 64;
const MAX_TRACKED_SUBAGENT_TOOL_USES: usize = 256;

const SUSPECTED_TOOL_KEY_NAMES: &[&str] = &[
    "tool",
    "tools",
    "function_call",
    "functionCall",
    "toolUse",
    "tool_use",
    "tool_executions",
    "actions",
    "invocations",
    "calls",
    "tool_input",
];

#[derive(Debug, Default, Clone)]
pub struct ParseDiagnostics {
    pub total_non_empty_lines: usize,
    pub valid_json_lines: usize,
    pub malformed_json_lines: usize,
    pub sidechain_skipped_lines: usize,
    pub recognized_role_turns: usize,
    pub unknown_role_turns: usize,
    pub unknown_top_level_keys: Vec<String>,
    pub suspected_tool_keys: Vec<String>,
}

fn push_unique_bounded(target: &mut Vec<String>, key: &str, max_len: usize) {
    if target.len() < max_len && !target.iter().any(|existing| existing == key) {
        target.push(key.to_string());
    }
}

fn collect_suspected_tool_keys(
    value: &Value,
    message: Option<&Value>,
    diagnostics: &mut ParseDiagnostics,
) {
    if let Some(obj) = value.as_object() {
        for key in obj.keys() {
            if SUSPECTED_TOOL_KEY_NAMES.contains(&key.as_str()) {
                push_unique_bounded(
                    &mut diagnostics.suspected_tool_keys,
                    key,
                    MAX_SUSPECTED_TOOL_KEYS,
                );
            }
        }
    }
    if let Some(msg_obj) = message.and_then(|m| m.as_object()) {
        for key in msg_obj.keys() {
            if SUSPECTED_TOOL_KEY_NAMES.contains(&key.as_str()) {
                push_unique_bounded(
                    &mut diagnostics.suspected_tool_keys,
                    key,
                    MAX_SUSPECTED_TOOL_KEYS,
                );
            }
        }
        if let Some(blocks) = msg_obj.get("content").and_then(|c| c.as_array()) {
            for block in blocks {
                if let Some(block_obj) = block.as_object() {
                    for key in block_obj.keys() {
                        if SUSPECTED_TOOL_KEY_NAMES.contains(&key.as_str()) {
                            push_unique_bounded(
                                &mut diagnostics.suspected_tool_keys,
                                key,
                                MAX_SUSPECTED_TOOL_KEYS,
                            );
                        }
                    }
                    if let Some(block_type) = block_obj.get("type").and_then(|t| t.as_str()) {
                        if SUSPECTED_TOOL_KEY_NAMES.contains(&block_type) {
                            push_unique_bounded(
                                &mut diagnostics.suspected_tool_keys,
                                block_type,
                                MAX_SUSPECTED_TOOL_KEYS,
                            );
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct TranscriptMetrics {
    pub total_turns: usize,
    pub role_distribution: HashMap<String, usize>,
    pub tool_calls: Vec<String>,
    pub tool_call_signatures: Vec<u64>,
    pub total_tool_calls_count: usize,
    pub total_input_tokens: usize, // Estimation based on content length or actual field if present
    pub model_id: Option<String>,
    pub user_turns: usize,
    pub assistant_turns: usize,
    pub failed_tool_calls: usize,
    pub tool_frequency: HashMap<String, usize>,
    pub thinking_bytes: usize,
    pub output_bytes: usize,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub api_usage_turns: usize,
    pub parent_session_id: Option<String>,
    pub child_session_ids: Vec<String>,
}

fn fnv1a_signature(tool_name: &str, args_str: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in tool_name
        .as_bytes()
        .iter()
        .chain([0xff].iter())
        .chain(args_str.as_bytes().iter().take(4096))
    {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn slice_up_to_char_boundary(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn extract_antigravity_model_setting(text: &str) -> Option<String> {
    let tag_start = text.rfind("<USER_SETTINGS_CHANGE>")?;
    let tag_slice = &text[tag_start..];
    let marker = "Model Selection`";
    let idx = tag_slice.find(marker)?;
    let rest = &tag_slice[idx + marker.len()..];
    let to_idx = rest.find(" to ")?;
    let after_to = &rest[to_idx + 4..];
    let raw = match after_to.find(['.', '\n', '<']) {
        Some(end) => after_to[..end].trim(),
        None => slice_up_to_char_boundary(after_to, 64).trim(),
    };
    let candidate = match raw.find('(') {
        Some(paren_idx) => raw[..paren_idx].trim(),
        None => raw,
    };
    if candidate.is_empty() || candidate.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(candidate.to_string())
    }
}

fn is_valid_model_name(s: &str) -> bool {
    s.len() >= 2
        && s.chars().any(|c| c.is_ascii_alphabetic())
        && !s.chars().all(|c| !c.is_ascii_alphanumeric())
        && !s.eq_ignore_ascii_case("inherit")
        && !s.eq_ignore_ascii_case("none")
        && !s.eq_ignore_ascii_case("unknown")
}

pub(crate) fn extract_model_from_markers(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();

    // 1. Look for Model: "..." or Model: '...' or Model: `...` or unquoted Model: flash
    if let Some(pos) = lower.find("model:") {
        let rest = &text[pos + 6..].trim_start();
        if let Some(first) = rest.chars().next() {
            if first == '"' || first == '\'' || first == '`' {
                let quote = first;
                let after_quote = &rest[quote.len_utf8()..];
                if let Some(end_quote) = after_quote.find(quote) {
                    let candidate = after_quote[..end_quote].trim();
                    if is_valid_model_name(candidate) {
                        return Some(candidate.to_string());
                    }
                }
            } else {
                let end = rest
                    .find(|c: char| {
                        c.is_whitespace() || c == ',' || c == '\n' || c == '}' || c == ')'
                    })
                    .unwrap_or(rest.len());
                let candidate = rest[..end].trim().trim_matches(['"', '\'', '`']);
                if is_valid_model_name(candidate) {
                    return Some(candidate.to_string());
                }
            }
        }
    }

    // 2. Look for Tier-X (`model`) or Tier-X (model) with tight proximity (within 15 chars)
    if let Some(pos) = lower.find("tier-") {
        let rest = &text[pos..];
        if let Some(open) = rest.find('(') {
            if open <= 15 {
                let after_open = &rest[open + 1..];
                if let Some(close) = after_open.find(')') {
                    if close <= 32 {
                        let candidate = after_open[..close].trim().trim_matches(['`', '"', '\'']);
                        if is_valid_model_name(candidate) {
                            return Some(candidate.to_string());
                        }
                    }
                }
            }
        }
    }

    // 3. Known model slugs
    let known_slugs = [
        "gemini-2.5-flash",
        "gemini-2.5-pro",
        "gemini-2.0-flash",
        "gemini-1.5-flash",
        "gemini-1.5-pro",
        "claude-3-7-sonnet",
        "claude-3-5-sonnet",
        "claude-3-opus",
        "claude-3-haiku",
        "gpt-4o-mini",
        "gpt-4o",
        "o1-mini",
        "o3-mini",
        "o1",
    ];
    for slug in known_slugs {
        if *slug == *"o1" {
            if let Some(idx) = lower.find("o1") {
                let before_ok = idx == 0 || !lower.as_bytes()[idx - 1].is_ascii_alphanumeric();
                let after_idx = idx + 2;
                let after_ok = after_idx >= lower.len()
                    || !lower.as_bytes()[after_idx].is_ascii_alphanumeric();
                if before_ok && after_ok {
                    return Some("o1".to_string());
                }
            }
        } else if lower.contains(slug) {
            return Some((*slug).to_string());
        }
    }

    None
}

fn record_tool_call(metrics: &mut TranscriptMetrics, tool_name: &str, args_str: &str) {
    metrics.total_tool_calls_count += 1;
    if metrics.tool_calls.len() < MAX_STORED_TOOL_CALLS {
        metrics.tool_calls.push(tool_name.to_string());
        metrics
            .tool_call_signatures
            .push(fnv1a_signature(tool_name, args_str));
    }
    if let Some(count) = metrics.tool_frequency.get_mut(tool_name) {
        *count += 1;
    } else if metrics.tool_frequency.len() < MAX_TRACKED_TOOLS {
        metrics.tool_frequency.insert(tool_name.to_string(), 1);
    }
}

fn output_has_nonzero_exit_code(text: &str) -> bool {
    let marker = "Command exited with code ";
    let Some(idx) = text.find(marker) else {
        return false;
    };
    let rest = &text[idx + marker.len()..];
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    if digits.is_empty() {
        return false;
    }
    digits.parse::<i32>().map(|code| code != 0).unwrap_or(false)
}

fn is_failed_tool_block(obj: &Value, top_status_error: bool) -> bool {
    if top_status_error {
        return true;
    }
    if obj
        .get("is_error")
        .or_else(|| obj.get("isError"))
        .and_then(|v| v.as_bool())
        == Some(true)
    {
        return true;
    }
    if obj
        .get("status")
        .and_then(|v| v.as_str())
        .map(|s| s.eq_ignore_ascii_case("error") || s.eq_ignore_ascii_case("failed"))
        .unwrap_or(false)
    {
        return true;
    }
    if let Some(code) = obj
        .get("exit_code")
        .or_else(|| obj.get("returncode"))
        .or_else(|| obj.get("exitCode"))
        .and_then(|v| v.as_i64())
    {
        if code != 0 {
            return true;
        }
    }
    let text = obj
        .get("output")
        .or_else(|| obj.get("content"))
        .or_else(|| obj.get("error"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    output_has_nonzero_exit_code(text)
}

/// Sums the length of all text carried by a Claude Code / Gemini / Zed content value
/// (a plain string, or an array of `text` / `thinking` / `tool_result` / `functionCall` blocks).
fn content_text_len(content: &Value) -> usize {
    match content {
        Value::String(s) => s.len(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|b| {
                if let Some(s) = b.as_str() {
                    return s.len();
                }
                let text = b
                    .get("text")
                    .and_then(|v| v.as_str())
                    .map(|s| s.len())
                    .unwrap_or(0);
                let thinking = b
                    .get("thinking")
                    .and_then(|v| v.as_str())
                    .map(|s| s.len())
                    .unwrap_or(0);
                let thought = b
                    .get("thought")
                    .and_then(|v| v.as_str())
                    .map(|s| s.len())
                    .unwrap_or(0);
                let nested = b.get("content").map(content_text_len).unwrap_or(0);
                let input = b.get("input").map(|v| v.to_string().len()).unwrap_or(0);
                let fn_call = b
                    .get("functionCall")
                    .map(|v| v.to_string().len())
                    .unwrap_or(0);
                let fn_resp = b
                    .get("functionResponse")
                    .map(|v| v.to_string().len())
                    .unwrap_or(0);
                text + thinking + thought + nested + input + fn_call + fn_resp
            })
            .sum(),
        _ => 0,
    }
}

struct ParseState {
    own_session_ids: Vec<String>,
    subagent_tool_use_ids: HashSet<String>,
}

impl ParseState {
    fn new(own_session_id: String) -> Self {
        let mut own_session_ids = Vec::with_capacity(2);
        if !own_session_id.is_empty() {
            own_session_ids.push(own_session_id);
        }
        Self {
            own_session_ids,
            subagent_tool_use_ids: HashSet::new(),
        }
    }

    fn add_own_id(&mut self, id: &str) {
        if !id.is_empty()
            && self.own_session_ids.len() < 8
            && !self.own_session_ids.iter().any(|existing| existing == id)
        {
            self.own_session_ids.push(id.to_string());
        }
    }

    fn track_subagent_tool_use(&mut self, id: &str) {
        if !id.is_empty() && self.subagent_tool_use_ids.len() < MAX_TRACKED_SUBAGENT_TOOL_USES {
            self.subagent_tool_use_ids.insert(id.to_string());
        }
    }
}

fn is_valid_session_ref(id: &str) -> bool {
    (4..=128).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !matches!(
            id.to_ascii_lowercase().as_str(),
            "system" | "user" | "coordinator" | "assistant" | "model" | "unknown" | "none"
        )
}

fn is_valid_sender_ref(id: &str) -> bool {
    (8..=128).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !matches!(
            id.to_ascii_lowercase().as_str(),
            "system" | "user" | "coordinator"
        )
}

fn record_parent_session_id(metrics: &mut TranscriptMetrics, candidate: &str, state: &ParseState) {
    let trimmed = candidate.trim();
    if metrics.parent_session_id.is_none()
        && is_valid_session_ref(trimmed)
        && !state.own_session_ids.iter().any(|own| own == trimmed)
    {
        metrics.parent_session_id = Some(trimmed.to_string());
    }
}

fn record_child_session_id(metrics: &mut TranscriptMetrics, candidate: &str, state: &ParseState) {
    let trimmed = candidate.trim();
    if is_valid_session_ref(trimmed)
        && !state.own_session_ids.iter().any(|own| own == trimmed)
        && metrics.child_session_ids.len() < MAX_CHILD_SESSIONS
        && !metrics.child_session_ids.iter().any(|c| c == trimmed)
    {
        metrics.child_session_ids.push(trimmed.to_string());
    }
}

fn extract_parent_from_json_keys(obj: &Value, allow_ambiguous_parent_keys: bool) -> Option<&str> {
    const SESSION_PARENT_KEYS: &[&str] = &[
        "parent_session_id",
        "parentSessionId",
        "parent_conversation_id",
        "parentConversationId",
        "parent_task_id",
        "parentTaskId",
    ];
    for key in SESSION_PARENT_KEYS {
        if let Some(val) = obj
            .get(*key)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(val);
        }
    }
    if allow_ambiguous_parent_keys {
        const AMBIGUOUS_PARENT_KEYS: &[&str] = &["parentID", "parent_id", "parentId"];
        for key in AMBIGUOUS_PARENT_KEYS {
            if let Some(val) = obj
                .get(*key)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty() && !s.starts_with("msg_"))
            {
                return Some(val);
            }
        }
    }
    None
}

fn extract_parent_from_system_message(text: &str) -> Option<String> {
    let sys_idx = text.find("<SYSTEM_MESSAGE>")?;
    let after_tag = &text[sys_idx..];
    let end_idx = after_tag
        .find("</SYSTEM_MESSAGE>")
        .or_else(|| after_tag.find("content="))
        .unwrap_or(after_tag.len())
        .min(2048);
    let header = slice_up_to_char_boundary(after_tag, end_idx);
    let sender_idx = header.find("sender=")?;
    let after_sender = &header[sender_idx + "sender=".len()..];
    let candidate: String = after_sender
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(128)
        .collect();
    if is_valid_sender_ref(&candidate) {
        Some(candidate)
    } else {
        None
    }
}

fn is_subagent_tool_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "invoke_subagent" | "task" | "agent" | "spawn_agent"
    )
}

const CHILD_SESSION_KEYS: &[&str] = &[
    "conversationId",
    "child_session_id",
    "childSessionId",
    "subagent_session_id",
    "agentId",
];

fn extract_ids_for_key_in_text(
    text: &str,
    key: &str,
    metrics: &mut TranscriptMetrics,
    state: &ParseState,
) {
    let mut offset = 0usize;
    while let Some(rel_idx) = text[offset..].find(key) {
        let key_start = offset + rel_idx;
        let boundary_before = key_start == 0
            || !text.as_bytes()[key_start - 1].is_ascii_alphanumeric()
                && text.as_bytes()[key_start - 1] != b'_';
        let after_key_idx = key_start + key.len();
        offset = after_key_idx;
        if !boundary_before {
            continue;
        }
        let mut rest = &text[after_key_idx..];
        rest = rest.trim_start_matches(['\\', '"', '\'', ' ', '\t']);
        if !rest.starts_with(':') {
            continue;
        }
        rest = rest[1..].trim_start_matches([' ', '\t', '\\', '"', '\'']);
        let candidate: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(128)
            .collect();
        record_child_session_id(metrics, &candidate, state);
        if metrics.child_session_ids.len() >= MAX_CHILD_SESSIONS {
            break;
        }
    }
}

fn extract_child_ids_from_value(
    val: &Value,
    metrics: &mut TranscriptMetrics,
    state: &ParseState,
    allow_text_keys: bool,
    depth: usize,
) {
    if depth > 4 || metrics.child_session_ids.len() >= MAX_CHILD_SESSIONS {
        return;
    }
    match val {
        Value::Object(map) => {
            for key in CHILD_SESSION_KEYS {
                if let Some(s) = map.get(*key).and_then(|v| v.as_str()) {
                    record_child_session_id(metrics, s, state);
                }
            }
            for nested_key in [
                "metadata", "state", "result", "output", "response", "input", "content", "text",
            ] {
                if let Some(nested) = map.get(nested_key) {
                    extract_child_ids_from_value(
                        nested,
                        metrics,
                        state,
                        allow_text_keys,
                        depth + 1,
                    );
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter().take(64) {
                extract_child_ids_from_value(item, metrics, state, allow_text_keys, depth + 1);
            }
        }
        Value::String(s) => {
            let keys: &[&str] = if allow_text_keys {
                CHILD_SESSION_KEYS
            } else {
                &["child_session_id", "childSessionId", "subagent_session_id"]
            };
            for key in keys {
                extract_ids_for_key_in_text(s, key, metrics, state);
            }
        }
        _ => {}
    }
}

fn extract_model_value(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.as_str()),
        Value::Object(map) => map
            .get("model")
            .or_else(|| map.get("id"))
            .or_else(|| map.get("modelID"))
            .or_else(|| map.get("model_id"))
            .or_else(|| map.get("name"))
            .and_then(|inner| inner.as_str())
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn extract_token_usage(
    value: Option<&Value>,
    usage_obj: Option<&Value>,
    tokens_obj: Option<&Value>,
) -> (u64, u64, u64) {
    let top_in = value
        .and_then(|v| v.get("input_tokens"))
        .and_then(|v| v.as_u64());
    let top_cache = value
        .and_then(|v| v.get("cache_read_tokens"))
        .and_then(|v| v.as_u64());
    let top_out = value
        .and_then(|v| v.get("output_tokens"))
        .and_then(|v| v.as_u64());

    let usage_in = usage_obj.and_then(|u| {
        u.get("input_tokens")
            .or_else(|| u.get("prompt_tokens"))
            .or_else(|| u.get("promptTokenCount"))
            .and_then(|v| v.as_u64())
    });
    let usage_cache = usage_obj.and_then(|u| {
        u.get("cache_read_input_tokens")
            .or_else(|| u.get("cached_tokens"))
            .or_else(|| u.get("cached_content_token_count"))
            .or_else(|| u.get("cachedContentTokenCount"))
            .or_else(|| u.get("cache_read_tokens"))
            .or_else(|| {
                u.get("prompt_tokens_details")
                    .and_then(|d| d.get("cached_tokens"))
            })
            .or_else(|| {
                u.get("input_tokens_details")
                    .and_then(|d| d.get("cached_tokens"))
            })
            .and_then(|v| v.as_u64())
    });
    let usage_out = usage_obj.and_then(|u| {
        u.get("output_tokens")
            .or_else(|| u.get("completion_tokens"))
            .or_else(|| u.get("candidatesTokenCount"))
            .and_then(|v| v.as_u64())
    });

    let in_tok = top_in.or(usage_in).unwrap_or(0);
    let cache_tok = top_cache.or(usage_cache).unwrap_or(0);
    let out_tok = top_out.or(usage_out).unwrap_or(0);

    if in_tok > 0 || cache_tok > 0 || out_tok > 0 {
        return (in_tok, cache_tok, out_tok);
    }

    if let Some(t) = tokens_obj {
        let t_in = t.get("input").and_then(|v| v.as_u64()).unwrap_or(0)
            + t.get("tool").and_then(|v| v.as_u64()).unwrap_or(0);
        let t_cache = t
            .get("cached")
            .and_then(|v| v.as_u64())
            .or_else(|| {
                t.get("cache")
                    .and_then(|c| c.get("read"))
                    .and_then(|v| v.as_u64())
            })
            .unwrap_or(0);
        let t_out = t.get("output").and_then(|v| v.as_u64()).unwrap_or(0)
            + t.get("thoughts").and_then(|v| v.as_u64()).unwrap_or(0)
            + t.get("reasoning").and_then(|v| v.as_u64()).unwrap_or(0);
        return (t_in, t_cache, t_out);
    }

    (0, 0, 0)
}

fn process_turn_value(
    value: &Value,
    metrics: &mut TranscriptMetrics,
    diagnostics: &mut ParseDiagnostics,
    state: &mut ParseState,
) {
    if value.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) {
        diagnostics.sidechain_skipped_lines += 1;
        return;
    }

    let step_type = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let status_str = value.get("status").and_then(|v| v.as_str()).unwrap_or("");

    // Skip intermediate Antigravity async tool-launch notifications ("RUNNING");
    // the completed "DONE" or "ERROR" step is recorded when the tool finishes.
    if step_type.eq_ignore_ascii_case("GENERIC") && status_str.eq_ignore_ascii_case("RUNNING") {
        return;
    }

    metrics.total_turns += 1;
    let message = value.get("message").filter(|m| m.is_object());

    if let Some(sid) = value
        .get("sessionId")
        .or_else(|| value.get("session_id"))
        .or_else(|| value.get("sessionID"))
        .and_then(|v| v.as_str())
    {
        state.add_own_id(sid);
    }

    let is_session_meta = step_type.eq_ignore_ascii_case("session_metadata");
    if let Some(pid) = extract_parent_from_json_keys(value, is_session_meta)
        .or_else(|| message.and_then(|m| extract_parent_from_json_keys(m, false)))
    {
        record_parent_session_id(metrics, pid, state);
    }

    let is_antigravity_tool_result = step_type.eq_ignore_ascii_case("GENERIC");
    let is_patch_line = value.get("$set").is_some() || value.get("$rewindTo").is_some();

    // Count roles (e.g., source: "USER", "MODEL", "SYSTEM" or role: "user", "assistant", "gemini")
    let role = if is_antigravity_tool_result {
        "TOOL".to_string()
    } else if is_patch_line || step_type.eq_ignore_ascii_case("session_metadata") {
        "SYSTEM".to_string()
    } else {
        value
            .get("source")
            .or_else(|| value.get("role"))
            .or_else(|| message.and_then(|m| m.get("role")))
            .or_else(|| value.get("type"))
            .and_then(|v| v.as_str())
            .unwrap_or("UNKNOWN")
            .to_uppercase()
    };

    let is_user_role = matches!(role.as_str(), "USER" | "USER_EXPLICIT" | "USER_INPUT");
    let is_assistant_role = matches!(
        role.as_str(),
        "MODEL" | "ASSISTANT" | "PLANNER_RESPONSE" | "GEMINI"
    );

    let model_candidate = message
        .and_then(|m| m.get("model"))
        .and_then(extract_model_value)
        .or_else(|| value.get("model").and_then(extract_model_value))
        .or_else(|| value.get("model_id").and_then(extract_model_value))
        .or_else(|| value.get("model_name").and_then(extract_model_value))
        .or_else(|| value.get("modelID").and_then(extract_model_value))
        .or_else(|| {
            message
                .and_then(|m| m.get("model_id"))
                .and_then(extract_model_value)
        })
        .or_else(|| {
            message
                .and_then(|m| m.get("model_name"))
                .and_then(extract_model_value)
        })
        .or_else(|| {
            message
                .and_then(|m| m.get("modelID"))
                .and_then(extract_model_value)
        });

    let primary_content_val = value.get("content").or_else(|| value.get("displayContent"));

    if let Some(model_str) = model_candidate {
        metrics.model_id = Some(model_str.to_string());
    } else if is_user_role {
        if let Some(content_str) = primary_content_val.and_then(|v| v.as_str()) {
            if content_str.contains("<USER_SETTINGS_CHANGE>") {
                if let Some(selected) = extract_antigravity_model_setting(content_str) {
                    metrics.model_id = Some(selected);
                }
            } else if metrics.model_id.is_none() {
                if let Some(marker_model) = extract_model_from_markers(content_str) {
                    metrics.model_id = Some(marker_model);
                }
            }
        }
    }

    // Check Antigravity <SYSTEM_MESSAGE> sender=<id> header ONLY on the initial birth turn (turn 1)
    // so mid-session subagent completion replies (`sender=<child>`) do not invert parent attribution.
    if metrics.total_turns == 1
        && metrics.parent_session_id.is_none()
        && !is_antigravity_tool_result
    {
        if let Some(text) = primary_content_val.and_then(|v| v.as_str()).or_else(|| {
            message
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_str())
        }) {
            if let Some(sender_id) = extract_parent_from_system_message(text) {
                record_parent_session_id(metrics, &sender_id, state);
            }
        }
    }

    // Fallback: Check non-tool turns for model markers if still undetected
    if metrics.model_id.is_none() && !is_antigravity_tool_result {
        let content_candidate = primary_content_val.and_then(|v| v.as_str()).or_else(|| {
            message
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_str())
        });
        if let Some(text) = content_candidate {
            if let Some(marker_model) = extract_model_from_markers(text) {
                metrics.model_id = Some(marker_model);
            }
        } else if let Some(blocks) = message
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_array())
        {
            for block in blocks {
                if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                    if let Some(m) = extract_model_from_markers(t) {
                        metrics.model_id = Some(m);
                        break;
                    }
                }
            }
        }
    }

    if is_user_role {
        metrics.user_turns += 1;
    } else if is_assistant_role {
        metrics.assistant_turns += 1;
    }

    // Capture exact API token billing fields when present on turns
    let usage_obj = message
        .and_then(|m| m.get("usage"))
        .or_else(|| value.get("usage"))
        .or_else(|| message.and_then(|m| m.get("token_usage")))
        .or_else(|| value.get("token_usage"));
    let tokens_obj = message
        .and_then(|m| m.get("tokens"))
        .or_else(|| value.get("tokens"));
    let (turn_in_tok, turn_cache_tok, turn_out_tok) =
        extract_token_usage(Some(value), usage_obj, tokens_obj);
    if turn_in_tok > 0 || turn_cache_tok > 0 || turn_out_tok > 0 {
        metrics.api_input_tokens += turn_in_tok;
        metrics.api_cache_read_tokens += turn_cache_tok;
        metrics.api_output_tokens += turn_out_tok;
        metrics.api_usage_turns += 1;
    }

    let is_unknown_role = role == "UNKNOWN";
    let is_recognized_role = is_user_role
        || is_assistant_role
        || is_antigravity_tool_result
        || matches!(role.as_str(), "SYSTEM" | "SYSTEM_MESSAGE" | "TOOL" | "INFO");

    *metrics.role_distribution.entry(role).or_insert(0) += 1;

    // Track top-level thinking and Gemini CLI `thoughts` array bytes
    let mut turn_thinking_bytes = value
        .get("thinking")
        .and_then(|v| v.as_str())
        .map(|s| s.len())
        .unwrap_or(0);
    if let Some(thoughts) = value.get("thoughts").and_then(|v| v.as_array()) {
        for thought in thoughts {
            if let Some(s) = thought.as_str() {
                turn_thinking_bytes += s.len();
            } else if let Some(obj) = thought.as_object() {
                turn_thinking_bytes += obj
                    .get("subject")
                    .and_then(|v| v.as_str())
                    .map(|s| s.len())
                    .unwrap_or(0);
                turn_thinking_bytes += obj
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(|s| s.len())
                    .unwrap_or(0);
                turn_thinking_bytes += obj
                    .get("text")
                    .and_then(|v| v.as_str())
                    .map(|s| s.len())
                    .unwrap_or(0);
            }
        }
    }
    metrics.thinking_bytes += turn_thinking_bytes;

    if is_assistant_role {
        if let Some(c) = primary_content_val.and_then(|v| v.as_str()) {
            metrics.output_bytes += c.len();
        } else if let Some(blocks) = primary_content_val.and_then(|v| v.as_array()) {
            for b in blocks {
                if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                    metrics.output_bytes += t.len();
                }
            }
        }
    }

    let mut tool_args_bytes = 0usize;
    let mut turn_tool_calls = 0usize;

    // Extract tool call signatures from `tool_calls` (Antigravity) and `toolCalls` (Gemini CLI)
    let top_tool_calls = value
        .get("tool_calls")
        .or_else(|| value.get("toolCalls"))
        .or_else(|| message.and_then(|m| m.get("tool_calls")))
        .or_else(|| message.and_then(|m| m.get("toolCalls")))
        .and_then(|v| v.as_array());
    if let Some(tool_calls) = top_tool_calls {
        for tool_call in tool_calls {
            let args_val = tool_call
                .get("arguments")
                .or_else(|| tool_call.get("args"))
                .or_else(|| tool_call.get("input"))
                .or_else(|| tool_call.get("function").and_then(|f| f.get("arguments")));
            let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
            let arg_len = args_str.len();
            tool_args_bytes += arg_len;
            metrics.output_bytes += arg_len;

            let resolved_name = tool_call
                .get("name")
                .or_else(|| tool_call.get("ToolName"))
                .and_then(|v| v.as_str())
                .or_else(|| {
                    tool_call
                        .get("function")
                        .and_then(|f| f.get("name"))
                        .and_then(|v| v.as_str())
                });

            if let Some(tool_name) = resolved_name {
                record_tool_call(metrics, tool_name, &args_str);
                turn_tool_calls += 1;
                if is_subagent_tool_name(tool_name) {
                    if let Some(av) = args_val {
                        extract_child_ids_from_value(av, metrics, state, true, 0);
                    }
                    extract_child_ids_from_value(tool_call, metrics, state, true, 0);
                }
            }

            if is_failed_tool_block(tool_call, false) {
                metrics.failed_tool_calls += 1;
            }
        }
    }

    // Zed AI `tool_uses` array
    if let Some(tool_uses) = value.get("tool_uses").and_then(|v| v.as_array()) {
        for tool_use in tool_uses {
            let args_val = tool_use
                .get("input")
                .or_else(|| tool_use.get("arguments"))
                .or_else(|| tool_use.get("args"));
            let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
            let arg_len = args_str.len();
            tool_args_bytes += arg_len;
            metrics.output_bytes += arg_len;

            if let Some(tool_name) = tool_use.get("name").and_then(|v| v.as_str()) {
                record_tool_call(metrics, tool_name, &args_str);
                turn_tool_calls += 1;
                if is_subagent_tool_name(tool_name) {
                    if let Some(id) = tool_use.get("id").and_then(|v| v.as_str()) {
                        state.track_subagent_tool_use(id);
                    }
                    if let Some(av) = args_val {
                        extract_child_ids_from_value(av, metrics, state, true, 0);
                    }
                }
            }
        }
    }

    // Zed AI `tool_results` array
    if let Some(tool_results) = value.get("tool_results").and_then(|v| v.as_array()) {
        for res in tool_results {
            if is_failed_tool_block(res, false) {
                metrics.failed_tool_calls += 1;
            }
            let matched_subagent = res
                .get("tool_use_id")
                .and_then(|v| v.as_str())
                .is_some_and(|id| state.subagent_tool_use_ids.contains(id));
            extract_child_ids_from_value(res, metrics, state, matched_subagent, 0);
        }
    }

    // Zed AI `segments` array: [{ type, text }]
    let mut segments_len = 0usize;
    if let Some(segments) = value.get("segments").and_then(|v| v.as_array()) {
        for seg in segments {
            let seg_type = seg.get("type").and_then(|v| v.as_str()).unwrap_or("text");
            let seg_text = seg.get("text").and_then(|v| v.as_str()).unwrap_or("");
            segments_len += seg_text.len();
            if seg_type.eq_ignore_ascii_case("thinking") || seg_type.eq_ignore_ascii_case("thought")
            {
                metrics.thinking_bytes += seg_text.len();
            } else if is_assistant_role && seg_type.eq_ignore_ascii_case("text") {
                metrics.output_bytes += seg_text.len();
            } else if seg_type.eq_ignore_ascii_case("tool_use") {
                let args_val = seg.get("input").or_else(|| seg.get("arguments"));
                let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
                tool_args_bytes += args_str.len();
                metrics.output_bytes += args_str.len();
                if let Some(name) = seg.get("name").and_then(|v| v.as_str()) {
                    record_tool_call(metrics, name, &args_str);
                    turn_tool_calls += 1;
                    if is_subagent_tool_name(name) {
                        if let Some(av) = args_val {
                            extract_child_ids_from_value(av, metrics, state, true, 0);
                        }
                    }
                }
            }
        }
    }

    // Gemini `history` / API `parts` array: [{ text, thought, functionCall, functionResponse }]
    let mut parts_len = 0usize;
    if let Some(parts) = value.get("parts").and_then(|v| v.as_array()) {
        for part in parts {
            if let Some(thought_str) = part.get("thought").and_then(|v| v.as_str()) {
                metrics.thinking_bytes += thought_str.len();
                parts_len += thought_str.len();
            }
            if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                parts_len += text.len();
                if part.get("thought").and_then(|v| v.as_bool()) == Some(true) {
                    metrics.thinking_bytes += text.len();
                } else if is_assistant_role {
                    metrics.output_bytes += text.len();
                }
            }
            if let Some(fn_call) = part.get("functionCall").and_then(|v| v.as_object()) {
                let args_val = fn_call.get("args").or_else(|| fn_call.get("arguments"));
                let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
                tool_args_bytes += args_str.len();
                metrics.output_bytes += args_str.len();
                if let Some(name) = fn_call.get("name").and_then(|v| v.as_str()) {
                    record_tool_call(metrics, name, &args_str);
                    turn_tool_calls += 1;
                    if is_subagent_tool_name(name) {
                        if let Some(av) = args_val {
                            extract_child_ids_from_value(av, metrics, state, true, 0);
                        }
                    }
                }
            }
            if let Some(fn_resp) = part.get("functionResponse").and_then(|v| v.as_object()) {
                if let Some(resp) = fn_resp.get("response") {
                    parts_len += resp.to_string().len();
                    if resp.get("error").is_some() || is_failed_tool_block(resp, false) {
                        metrics.failed_tool_calls += 1;
                    }
                    let is_sub_resp = fn_resp
                        .get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(is_subagent_tool_name);
                    extract_child_ids_from_value(resp, metrics, state, is_sub_resp, 0);
                }
            }
        }
    }

    let top_status_error = status_str.eq_ignore_ascii_case("error");

    if is_antigravity_tool_result && is_failed_tool_block(value, top_status_error) {
        metrics.failed_tool_calls += 1;
    }

    if is_antigravity_tool_result {
        if let Some(content_str) = primary_content_val.and_then(|v| v.as_str()) {
            if content_str.contains("Created the following subagent:")
                && content_str.contains("conversationId")
            {
                extract_ids_for_key_in_text(content_str, "conversationId", metrics, state);
            }
        }
    }

    if let Some(tool_responses) = value.get("tool_responses").and_then(|v| v.as_array()) {
        for resp in tool_responses {
            if is_failed_tool_block(resp, top_status_error) {
                metrics.failed_tool_calls += 1;
            }
            let is_sub_resp = resp
                .get("name")
                .and_then(|v| v.as_str())
                .is_some_and(is_subagent_tool_name);
            extract_child_ids_from_value(resp, metrics, state, is_sub_resp, 0);
        }
    }

    // Check Claude Code format `message.content`
    if let Some(msg_content) = message.and_then(|m| m.get("content")) {
        if let Some(s) = msg_content.as_str() {
            if is_assistant_role {
                metrics.output_bytes += s.len();
            }
        } else if let Some(blocks) = msg_content.as_array() {
            for block in blocks {
                let block_type = block.get("type").and_then(|t| t.as_str()).unwrap_or("");
                match block_type {
                    "tool_use" => {
                        let args_val = block.get("input");
                        let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
                        metrics.output_bytes += args_str.len();
                        if let Some(name) = block.get("name").and_then(|v| v.as_str()) {
                            record_tool_call(metrics, name, &args_str);
                            turn_tool_calls += 1;
                            if is_subagent_tool_name(name) {
                                if let Some(id) = block.get("id").and_then(|v| v.as_str()) {
                                    state.track_subagent_tool_use(id);
                                }
                                if let Some(av) = args_val {
                                    extract_child_ids_from_value(av, metrics, state, true, 0);
                                }
                            }
                        }
                    }
                    "tool_result" => {
                        if is_failed_tool_block(block, false) {
                            metrics.failed_tool_calls += 1;
                        }
                        let matched_subagent = block
                            .get("tool_use_id")
                            .and_then(|v| v.as_str())
                            .is_some_and(|id| state.subagent_tool_use_ids.contains(id));
                        extract_child_ids_from_value(block, metrics, state, matched_subagent, 0);
                    }
                    "thinking" => {
                        if let Some(t) = block.get("thinking").and_then(|v| v.as_str()) {
                            metrics.thinking_bytes += t.len();
                        }
                    }
                    "text" if is_assistant_role => {
                        if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                            metrics.output_bytes += t.len();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if is_recognized_role || turn_tool_calls > 0 {
        diagnostics.recognized_role_turns += 1;
    }
    if is_unknown_role {
        diagnostics.unknown_role_turns += 1;
    }
    if is_unknown_role || (!is_recognized_role && turn_tool_calls == 0) {
        if let Some(obj) = value.as_object() {
            for key in obj.keys() {
                push_unique_bounded(
                    &mut diagnostics.unknown_top_level_keys,
                    key,
                    MAX_UNKNOWN_TOP_LEVEL_KEYS,
                );
            }
        }
    }
    if turn_tool_calls == 0 {
        collect_suspected_tool_keys(value, message, diagnostics);
    }

    // Naive token estimation: characters / 4
    let primary_text_len = primary_content_val
        .map(content_text_len)
        .filter(|&len| len > 0)
        .unwrap_or_else(|| {
            message
                .and_then(|m| m.get("content"))
                .map(content_text_len)
                .unwrap_or(0)
        });
    let content_len =
        primary_text_len + segments_len + parts_len + turn_thinking_bytes + tool_args_bytes;
    metrics.total_input_tokens += content_len / 4;
}

pub(crate) fn is_safe_single_segment_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && !id.contains('/')
        && !id.contains('\\')
        && id != "."
        && id != ".."
        && !id.contains('\0')
}

pub(crate) fn read_json_bounded(path: &Path, max_bytes: usize) -> io::Result<Value> {
    let file = File::open(path)?;
    if file.metadata()?.len() > max_bytes as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("JSON transcript exceeds {} byte limit", max_bytes),
        ));
    }
    let mut buf = Vec::new();
    file.take((max_bytes as u64) + 1).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("JSON transcript exceeds {} byte limit", max_bytes),
        ));
    }
    serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub(crate) fn collect_sorted_json_files(dir: &Path, prefix: &str, cap: usize) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .take(cap * 4)
        .filter_map(|entry| {
            let ft = entry.file_type().ok()?;
            if !ft.is_file() {
                return None;
            }
            let p = entry.path();
            let name = p.file_name()?.to_str()?;
            if name.starts_with(prefix) && name.ends_with(".json") {
                Some(p)
            } else {
                None
            }
        })
        .collect();
    files.sort();
    files.truncate(cap);
    files
}

fn process_opencode_parts(
    part_dir: &Path,
    is_assistant_role: bool,
    metrics: &mut TranscriptMetrics,
    state: &mut ParseState,
) {
    let part_files = collect_sorted_json_files(part_dir, "prt_", MAX_OPENCODE_PARTS_PER_MESSAGE);
    let mut part_chars = 0usize;
    for part_path in part_files {
        let Ok(part) = read_json_bounded(&part_path, MAX_OPENCODE_MESSAGE_BYTES) else {
            continue;
        };
        let part_type = part.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match part_type {
            "text" => {
                if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                    part_chars += t.len();
                    if is_assistant_role {
                        metrics.output_bytes += t.len();
                    }
                }
            }
            "reasoning" | "thinking" => {
                if let Some(t) = part
                    .get("text")
                    .or_else(|| part.get("thinking"))
                    .and_then(|v| v.as_str())
                {
                    part_chars += t.len();
                    metrics.thinking_bytes += t.len();
                }
            }
            "tool" => {
                let tool_state = part.get("state");
                let args_val = tool_state
                    .and_then(|s| s.get("input"))
                    .or_else(|| part.get("input"))
                    .or_else(|| part.get("args"));
                let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
                part_chars += args_str.len();
                metrics.output_bytes += args_str.len();
                if let Some(name) = part
                    .get("tool")
                    .or_else(|| part.get("name"))
                    .and_then(|v| v.as_str())
                {
                    record_tool_call(metrics, name, &args_str);
                    if is_subagent_tool_name(name) {
                        if let Some(av) = args_val {
                            extract_child_ids_from_value(av, metrics, state, true, 0);
                        }
                        if let Some(ts) = tool_state {
                            extract_child_ids_from_value(ts, metrics, state, true, 0);
                        }
                    }
                }
                if let Some(ts) = tool_state {
                    if is_failed_tool_block(ts, false) {
                        metrics.failed_tool_calls += 1;
                    }
                }
            }
            "tool-invocation" => {
                if let Some(inv) = part.get("toolInvocation") {
                    let args_val = inv.get("args").or_else(|| inv.get("input"));
                    let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
                    part_chars += args_str.len();
                    metrics.output_bytes += args_str.len();
                    if let Some(name) = inv.get("toolName").and_then(|v| v.as_str()) {
                        record_tool_call(metrics, name, &args_str);
                        if is_subagent_tool_name(name) {
                            extract_child_ids_from_value(inv, metrics, state, true, 0);
                        }
                    }
                }
            }
            "tool_use" => {
                let args_val = part.get("input");
                let args_str = args_val.map(|v| v.to_string()).unwrap_or_default();
                part_chars += args_str.len();
                metrics.output_bytes += args_str.len();
                if let Some(name) = part.get("name").and_then(|v| v.as_str()) {
                    record_tool_call(metrics, name, &args_str);
                    if is_subagent_tool_name(name) {
                        if let Some(id) = part.get("id").and_then(|v| v.as_str()) {
                            state.track_subagent_tool_use(id);
                        }
                        if let Some(av) = args_val {
                            extract_child_ids_from_value(av, metrics, state, true, 0);
                        }
                    }
                }
            }
            "tool_result" => {
                if is_failed_tool_block(&part, false) {
                    metrics.failed_tool_calls += 1;
                }
                let matched = part
                    .get("tool_use_id")
                    .and_then(|v| v.as_str())
                    .is_some_and(|id| state.subagent_tool_use_ids.contains(id));
                extract_child_ids_from_value(&part, metrics, state, matched, 0);
            }
            _ => {}
        }
    }
    metrics.total_input_tokens += part_chars / 4;
}

pub(crate) fn find_opencode_storage_dir(target_path: &Path, session_id: &str) -> Option<PathBuf> {
    if !is_safe_single_segment_id(session_id) {
        return None;
    }
    let session_dir = target_path.parent()?;
    if let Some(grandparent) = session_dir.parent() {
        if let Some(storage) = grandparent.parent() {
            if storage.join("message").join(session_id).is_dir() {
                return Some(storage.to_path_buf());
            }
        }
        if grandparent.join("message").join(session_id).is_dir() {
            return Some(grandparent.to_path_buf());
        }
    }
    None
}

fn parse_json_transcript(target_path: &Path) -> io::Result<(TranscriptMetrics, ParseDiagnostics)> {
    let root = read_json_bounded(target_path, MAX_JSON_TRANSCRIPT_BYTES)?;
    let mut metrics = TranscriptMetrics::default();
    let mut diagnostics = ParseDiagnostics::default();
    let own_file_id = crate::checkin::discovery::session_id_for(target_path);
    let mut state = ParseState::new(own_file_id.clone());

    let thread_obj = root.get("thread").filter(|t| t.is_object());

    if let Some(sid) = root
        .get("sessionId")
        .or_else(|| root.get("session_id"))
        .or_else(|| root.get("id"))
        .or_else(|| thread_obj.and_then(|t| t.get("id")))
        .and_then(|v| v.as_str())
    {
        state.add_own_id(sid);
    }

    if let Some(pid) = extract_parent_from_json_keys(&root, true)
        .or_else(|| thread_obj.and_then(|t| extract_parent_from_json_keys(t, true)))
    {
        record_parent_session_id(&mut metrics, pid, &state);
    }

    if let Some(root_model) = root
        .get("model")
        .and_then(extract_model_value)
        .or_else(|| root.get("modelID").and_then(extract_model_value))
        .or_else(|| root.get("model_id").and_then(extract_model_value))
        .or_else(|| {
            thread_obj
                .and_then(|t| t.get("model"))
                .and_then(extract_model_value)
        })
    {
        metrics.model_id = Some(root_model.to_string());
    }

    let inline_turns = root
        .get("messages")
        .and_then(|v| v.as_array())
        .or_else(|| root.get("history").and_then(|v| v.as_array()))
        .or_else(|| {
            thread_obj
                .and_then(|t| t.get("messages"))
                .and_then(|v| v.as_array())
        })
        .or_else(|| root.get("entries").and_then(|v| v.as_array()));

    if let Some(turns) = inline_turns {
        diagnostics.total_non_empty_lines = turns.len().max(1);
        diagnostics.valid_json_lines = turns.len().max(1);
        for turn in turns {
            process_turn_value(turn, &mut metrics, &mut diagnostics, &mut state);
        }
        if turns.is_empty()
            && (root.get("sessionId").is_some() || root.get("id").is_some() || thread_obj.is_some())
        {
            metrics.total_turns = 1;
            *metrics
                .role_distribution
                .entry("SYSTEM".to_string())
                .or_insert(0) += 1;
            diagnostics.recognized_role_turns = 1;
        }
    } else {
        // Check OpenCode split storage: storage/session/<project>/ses_*.json -> ../../message/<id>/msg_*.json
        let opencode_session_id = root
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or(&own_file_id);
        let mut loaded_split_messages = false;

        if is_safe_single_segment_id(opencode_session_id) {
            if let Some(storage_dir) = find_opencode_storage_dir(target_path, opencode_session_id) {
                let msg_dir = storage_dir.join("message").join(opencode_session_id);
                let msg_files = collect_sorted_json_files(&msg_dir, "msg_", MAX_OPENCODE_MESSAGES);
                if !msg_files.is_empty() {
                    loaded_split_messages = true;
                    diagnostics.total_non_empty_lines = msg_files.len();
                    diagnostics.valid_json_lines = msg_files.len();
                    let part_root = storage_dir.join("part");

                    for msg_path in msg_files {
                        let Ok(msg_val) = read_json_bounded(&msg_path, MAX_OPENCODE_MESSAGE_BYTES)
                        else {
                            diagnostics.malformed_json_lines += 1;
                            metrics.total_turns += 1;
                            continue;
                        };
                        let before_assistant = metrics.assistant_turns;
                        process_turn_value(&msg_val, &mut metrics, &mut diagnostics, &mut state);
                        let is_assistant_turn = metrics.assistant_turns > before_assistant;
                        if let Some(msg_id) = msg_val.get("id").and_then(|v| v.as_str()) {
                            if is_safe_single_segment_id(msg_id) {
                                let part_dir = part_root.join(msg_id);
                                if part_dir.is_dir() {
                                    process_opencode_parts(
                                        &part_dir,
                                        is_assistant_turn,
                                        &mut metrics,
                                        &mut state,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        if !loaded_split_messages {
            diagnostics.total_non_empty_lines = 1;
            diagnostics.valid_json_lines = 1;
            let looks_like_session_meta = root.get("id").is_some()
                || root.get("sessionId").is_some()
                || root.get("session_id").is_some()
                || thread_obj.is_some();
            if looks_like_session_meta {
                metrics.total_turns = 1;
                *metrics
                    .role_distribution
                    .entry("SYSTEM".to_string())
                    .or_insert(0) += 1;
                diagnostics.recognized_role_turns = 1;
            } else {
                metrics.total_turns = 1;
                diagnostics.unknown_role_turns = 1;
                if let Some(obj) = root.as_object() {
                    for key in obj.keys() {
                        push_unique_bounded(
                            &mut diagnostics.unknown_top_level_keys,
                            key,
                            MAX_UNKNOWN_TOP_LEVEL_KEYS,
                        );
                    }
                }
            }
        }
    }

    // Fallback root/thread token accounting when individual turns do not carry usage
    if metrics.api_usage_turns == 0 {
        let root_usage = root
            .get("usage")
            .or_else(|| root.get("token_usage"))
            .or_else(|| root.get("cumulative_token_usage"))
            .or_else(|| thread_obj.and_then(|t| t.get("cumulative_token_usage")))
            .or_else(|| thread_obj.and_then(|t| t.get("token_usage")))
            .or_else(|| thread_obj.and_then(|t| t.get("usage")));
        let root_tokens = root
            .get("tokens")
            .or_else(|| thread_obj.and_then(|t| t.get("tokens")));
        let (in_tok, cache_tok, out_tok) =
            extract_token_usage(Some(&root), root_usage, root_tokens);
        if in_tok > 0 || cache_tok > 0 || out_tok > 0 {
            metrics.api_input_tokens += in_tok;
            metrics.api_cache_read_tokens += cache_tok;
            metrics.api_output_tokens += out_tok;
            metrics.api_usage_turns += 1;
        }
    }

    if metrics.parent_session_id.is_none() {
        if let Some(path_parent) =
            crate::checkin::discovery::parent_session_id_from_path(target_path)
        {
            record_parent_session_id(&mut metrics, &path_parent, &state);
        }
    }

    Ok((metrics, diagnostics))
}

/// Streams a JSONL transcript file (or parses a bounded `.json` transcript) and extracts
/// metrics without loading unbounded files into memory.
pub fn parse_transcript<P: AsRef<Path>>(path: P) -> io::Result<TranscriptMetrics> {
    let (metrics, _) = parse_transcript_with_diagnostics(path)?;
    Ok(metrics)
}

/// Streams a JSONL transcript file using a reusable line buffer (or reads a bounded `.json`
/// transcript), returning both extracted metrics and schema diagnostics for the Schema Drift Doctor.
pub fn parse_transcript_with_diagnostics<P: AsRef<Path>>(
    path: P,
) -> io::Result<(TranscriptMetrics, ParseDiagnostics)> {
    let target_path = crate::checkin::discovery::resolve_scan_target(path.as_ref());
    if target_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return parse_json_transcript(&target_path);
    }

    let file = File::open(&target_path)?;
    let mut reader = BufReader::new(file);

    let mut metrics = TranscriptMetrics::default();
    let mut diagnostics = ParseDiagnostics::default();
    let own_file_id = crate::checkin::discovery::session_id_for(&target_path);
    let mut state = ParseState::new(own_file_id);
    let mut line = String::new();

    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        diagnostics.total_non_empty_lines += 1;

        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            diagnostics.valid_json_lines += 1;
            process_turn_value(&value, &mut metrics, &mut diagnostics, &mut state);
        } else {
            diagnostics.malformed_json_lines += 1;
            metrics.total_turns += 1;
        }
    }

    if metrics.parent_session_id.is_none() {
        if let Some(path_parent) =
            crate::checkin::discovery::parent_session_id_from_path(&target_path)
        {
            record_parent_session_id(&mut metrics, &path_parent, &state);
        }
    }

    Ok((metrics, diagnostics))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_parse_transcript() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(file, r#"{{"source": "USER", "content": "Hello"}}"#).unwrap();
        writeln!(
            file,
            r#"{{"source": "MODEL", "tool_calls": [{{"name": "test_tool"}}]}}"#
        )
        .unwrap();

        let metrics = parse_transcript(file.path()).unwrap();
        assert_eq!(metrics.total_turns, 2);
        assert_eq!(metrics.tool_calls.len(), 1);
        assert_eq!(metrics.tool_calls[0], "test_tool");
    }

    #[test]
    fn test_parse_claude_code_transcript() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"type":"file-history-snapshot","snapshot":{{}}}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"user","message":{{"role":"user","content":"list the files please"}}}}"#
        )
        .unwrap();
        writeln!(file, r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"Sure."}},{{"type":"tool_use","id":"t1","name":"Bash","input":{{"command":"ls"}}}}]}}}}"#).unwrap();
        writeln!(file, r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"a.txt b.txt c.txt d.txt"}}]}}}}"#).unwrap();

        let metrics = parse_transcript(file.path()).unwrap();
        assert_eq!(metrics.total_turns, 4);
        assert_eq!(metrics.tool_calls, vec!["Bash".to_string()]);
        assert_eq!(metrics.role_distribution.get("USER"), Some(&2));
        assert_eq!(metrics.role_distribution.get("ASSISTANT"), Some(&1));
        assert!(metrics.total_input_tokens > 0);
    }

    #[test]
    fn test_parse_antigravity_generic_tool_results_and_failures() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"Run tests"}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","thinking":"Let us run cargo test","tool_calls":[{{"name":"run_command","args":{{"CommandLine":"cargo test"}}}}]}}"#
        )
        .unwrap();
        // Intermediate RUNNING notification should be skipped
        writeln!(
            file,
            r#"{{"source":"MODEL","type":"GENERIC","status":"RUNNING","content":"Tool is running"}}"#
        )
        .unwrap();
        // Completed GENERIC tool output with non-zero exit code
        writeln!(
            file,
            r#"{{"source":"MODEL","type":"GENERIC","status":"DONE","content":"Command exited with code 101.\n\nerror: test failed"}}"#
        )
        .unwrap();

        let metrics = parse_transcript(file.path()).unwrap();
        assert_eq!(metrics.total_turns, 3);
        assert_eq!(metrics.user_turns, 1);
        assert_eq!(metrics.assistant_turns, 1);
        assert_eq!(metrics.role_distribution.get("TOOL"), Some(&1));
        assert_eq!(metrics.total_tool_calls_count, 1);
        assert_eq!(metrics.failed_tool_calls, 1);
    }

    #[test]
    fn test_antigravity_model_extraction_and_signature_streaks() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"source":"USER_EXPLICIT","type":"USER_INPUT","content":"<USER_REQUEST>Hi</USER_REQUEST>\n<USER_SETTINGS_CHANGE>\nThe user changed setting `Model Selection` from Gemini 4 Argon (Medium) to Gemini 4 Carbon (Medium). No need to comment.\n</USER_SETTINGS_CHANGE>"}}"#
        )
        .unwrap();
        // Parallel reads of distinct files must produce distinct intent signatures (streak = 1)
        writeln!(
            file,
            r#"{{"source":"MODEL","type":"PLANNER_RESPONSE","tool_calls":[{{"name":"read_file","args":{{"Path":"a.rs"}}}},{{"name":"read_file","args":{{"Path":"b.rs"}}}},{{"name":"read_file","args":{{"Path":"c.rs"}}}}]}}"#
        )
        .unwrap();

        let metrics = parse_transcript(file.path()).unwrap();
        assert_eq!(metrics.model_id.as_deref(), Some("Gemini 4 Carbon"));
        let receipt = crate::checkin::triage::calculate_triage(file.path(), metrics);
        assert!(!receipt.loop_lock_detected);
        assert_eq!(receipt.repetition_count, 1);
    }

    #[test]
    fn test_extract_model_from_markers_and_subagent_transcripts() {
        assert_eq!(
            extract_model_from_markers(r#"Model: "flash""#),
            Some("flash".to_string())
        );
        assert_eq!(
            extract_model_from_markers(r#"Model: 'flash_lite'"#),
            Some("flash_lite".to_string())
        );
        assert_eq!(
            extract_model_from_markers(r#"Model: "pro""#),
            Some("pro".to_string())
        );
        assert_eq!(
            extract_model_from_markers("You are the Tier-2 (`flash`) Implementation Author"),
            Some("flash".to_string())
        );
        assert_eq!(
            extract_model_from_markers("Running with gemini-2.5-flash model"),
            Some("gemini-2.5-flash".to_string())
        );

        // Subagent transcript with marker in system prompt turn
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"source":"SYSTEM","type":"USER_INPUT","content":"You are the Tier-2 (`flash`) Implementation Author for Cycle 2."}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"source":"MODEL","type":"PLANNER_RESPONSE","content":"Understood, beginning task."}}"#
        )
        .unwrap();

        let metrics = parse_transcript(file.path()).unwrap();
        assert_eq!(metrics.model_id.as_deref(), Some("flash"));

        // Transcript with explicit model_id key
        let mut file2 = NamedTempFile::new().unwrap();
        writeln!(
            file2,
            r#"{{"source":"MODEL","model_id":"claude-3-5-sonnet","content":"Here is the response."}}"#
        )
        .unwrap();
        let metrics2 = parse_transcript(file2.path()).unwrap();
        assert_eq!(metrics2.model_id.as_deref(), Some("claude-3-5-sonnet"));

        // Tool result turns containing code diffs or punctuation must not set model_id
        let mut file3 = NamedTempFile::new().unwrap();
        writeln!(
            file3,
            r#"{{"source":"SYSTEM","type":"SYSTEM_MESSAGE","content":"You are Tier-2 (`flash`) worker"}}"#
        )
        .unwrap();
        writeln!(
            file3,
            r#"{{"source":"MODEL","type":"GENERIC","status":"DONE","content":"diff --git a/file.rs\n- tier- code ('-')"}}"#
        )
        .unwrap();
        let metrics3 = parse_transcript(file3.path()).unwrap();
        assert_eq!(metrics3.model_id.as_deref(), Some("flash"));

        assert_eq!(extract_model_from_markers("-"), None);
        assert_eq!(extract_model_from_markers("tier-2"), None);
    }

    #[test]
    fn test_parse_gemini_cli_jsonl_and_json_formats() {
        let dir = tempfile::TempDir::new().unwrap();

        // 1. Gemini CLI JSONL (session_metadata, user displayContent, gemini, $set, thoughts, toolCalls, tokens)
        let jsonl_path = dir.path().join("session-gem-1.jsonl");
        std::fs::write(
            &jsonl_path,
            concat!(
                r#"{"type":"session_metadata","sessionId":"gem-1","model":"gemini-2.5-pro"}"#,
                "\n",
                r#"{"type":"user","displayContent":"Check Cargo.toml"}"#,
                "\n",
                r#"{"$set":{"model":"gemini-2.5-pro"}}"#,
                "\n",
                r#"{"type":"gemini","model":"gemini-2.5-pro","content":"All clear","thoughts":[{"subject":"Inspect","description":"Checking manifest"}],"toolCalls":[{"id":"c1","name":"read_file","args":{"path":"Cargo.toml"},"status":"success"}],"tokens":{"input":1000,"output":250,"cached":400,"thoughts":50,"tool":25}}"#,
                "\n"
            ),
        )
        .unwrap();

        let (m1, d1) = parse_transcript_with_diagnostics(&jsonl_path).unwrap();
        assert_eq!(m1.total_turns, 4);
        assert_eq!(m1.user_turns, 1);
        assert_eq!(m1.assistant_turns, 1);
        assert_eq!(m1.model_id.as_deref(), Some("gemini-2.5-pro"));
        assert_eq!(m1.tool_calls, vec!["read_file".to_string()]);
        assert_eq!(
            m1.thinking_bytes,
            "Inspect".len() + "Checking manifest".len()
        );
        assert_eq!(m1.api_input_tokens, 1025);
        assert_eq!(m1.api_cache_read_tokens, 400);
        assert_eq!(m1.api_output_tokens, 300);
        assert_eq!(m1.api_usage_turns, 1);
        assert_eq!(d1.unknown_role_turns, 0);
        assert_eq!(d1.recognized_role_turns, 4);

        // 2. Gemini CLI legacy JSON ({ sessionId, messages })
        let legacy_path = dir.path().join("session-gem-legacy.json");
        std::fs::write(
            &legacy_path,
            r#"{
                "sessionId": "gem-legacy",
                "messages": [
                    {"type":"user","content":"Hello"},
                    {"type":"gemini","model":"gemini-2.5-flash","content":"Hi","toolCalls":[{"name":"run_shell","args":{"cmd":"ls"},"status":"error"}],"tokens":{"input":500,"output":100,"cached":200}}
                ]
            }"#,
        )
        .unwrap();
        let m2 = parse_transcript(&legacy_path).unwrap();
        assert_eq!(m2.user_turns, 1);
        assert_eq!(m2.assistant_turns, 1);
        assert_eq!(m2.model_id.as_deref(), Some("gemini-2.5-flash"));
        assert_eq!(m2.total_tool_calls_count, 1);
        assert_eq!(m2.failed_tool_calls, 1);
        assert_eq!(m2.api_input_tokens, 500);
        assert_eq!(m2.api_cache_read_tokens, 200);
        assert_eq!(m2.api_output_tokens, 100);

        // 3. Gemini history checkpoint JSON ({ history: [{ role, parts }] })
        let history_path = dir.path().join("session-gem-history.json");
        std::fs::write(
            &history_path,
            r#"{
                "model": "gemini-2.5-pro",
                "history": [
                    {"role":"user","parts":[{"text":"Fix bug"}]},
                    {"role":"model","parts":[{"thought":true,"text":"Thinking deeply"},{"functionCall":{"name":"edit_file","args":{"path":"a.rs"}}}]},
                    {"role":"user","parts":[{"functionResponse":{"name":"edit_file","response":{"error":"permission denied"}}}]},
                    {"role":"model","parts":[{"text":"Failed to edit"}]}
                ]
            }"#,
        )
        .unwrap();
        let m3 = parse_transcript(&history_path).unwrap();
        assert_eq!(m3.user_turns, 2);
        assert_eq!(m3.assistant_turns, 2);
        assert_eq!(m3.thinking_bytes, "Thinking deeply".len());
        assert_eq!(m3.tool_calls, vec!["edit_file".to_string()]);
        assert_eq!(m3.failed_tool_calls, 1);
    }

    #[test]
    fn test_parse_zed_ai_and_opencode_formats() {
        let dir = tempfile::TempDir::new().unwrap();

        // 1. Zed AI ({ thread: { model: { model }, messages } }) with segments, tool_uses, tool_results
        let zed_path = dir.path().join("zed-thread.json");
        std::fs::write(
            &zed_path,
            r#"{
                "thread": {
                    "id": "zed-t1",
                    "model": {"provider":"anthropic","model":"claude-3-5-sonnet"},
                    "messages": [
                        {"role":"user","segments":[{"type":"text","text":"Run tests"}]},
                        {"role":"assistant","segments":[{"type":"thinking","text":"Let us check"},{"type":"text","text":"Running"}],"tool_uses":[{"id":"u1","name":"terminal","input":{"cmd":"cargo test"}}],"tool_results":[{"tool_use_id":"u1","is_error":false,"output":"ok"}],"usage":{"input_tokens":800,"cache_read_input_tokens":1200,"output_tokens":150}}
                    ]
                }
            }"#,
        )
        .unwrap();
        let zed_m = parse_transcript(&zed_path).unwrap();
        assert_eq!(zed_m.model_id.as_deref(), Some("claude-3-5-sonnet"));
        assert_eq!(zed_m.user_turns, 1);
        assert_eq!(zed_m.assistant_turns, 1);
        assert_eq!(zed_m.thinking_bytes, "Let us check".len());
        assert_eq!(zed_m.tool_calls, vec!["terminal".to_string()]);
        assert_eq!(zed_m.failed_tool_calls, 0);
        assert_eq!(zed_m.api_input_tokens, 800);
        assert_eq!(zed_m.api_cache_read_tokens, 1200);
        assert_eq!(zed_m.api_output_tokens, 150);

        // 2. Zed AI entries format
        let zed_entries = dir.path().join("zed-entries.json");
        std::fs::write(
            &zed_entries,
            r#"{
                "id": "zed-e1",
                "model": {"id":"gpt-4o"},
                "entries": [
                    {"role":"user","content":"Hi"},
                    {"role":"assistant","content":"Done"}
                ]
            }"#,
        )
        .unwrap();
        let zed_em = parse_transcript(&zed_entries).unwrap();
        assert_eq!(zed_em.model_id.as_deref(), Some("gpt-4o"));
        assert_eq!(zed_em.total_turns, 2);

        // 3. OpenCode single-file JSON
        let oc_single = dir.path().join("ses_single.json");
        std::fs::write(
            &oc_single,
            r#"{
                "id": "ses_single",
                "parentID": "ses_parent_0",
                "modelID": "claude-3-7-sonnet",
                "tokens": {"input":300,"output":75,"cache":{"read":600}},
                "messages": [
                    {"role":"user","content":"Audit"},
                    {"role":"assistant","content":"Complete"}
                ]
            }"#,
        )
        .unwrap();
        let oc_sm = parse_transcript(&oc_single).unwrap();
        assert_eq!(oc_sm.parent_session_id.as_deref(), Some("ses_parent_0"));
        assert_eq!(oc_sm.model_id.as_deref(), Some("claude-3-7-sonnet"));
        assert_eq!(oc_sm.api_input_tokens, 300);
        assert_eq!(oc_sm.api_cache_read_tokens, 600);
        assert_eq!(oc_sm.api_output_tokens, 75);

        // 4. OpenCode split storage: storage/session/<proj>/ses_*.json + message + part
        let oc_storage = dir.path().join("opencode/storage");
        let ses_path = oc_storage.join("session/proj-x/ses_split_1.json");
        let msg_dir = oc_storage.join("message/ses_split_1");
        let part_dir = oc_storage.join("part/msg_002");
        std::fs::create_dir_all(ses_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&msg_dir).unwrap();
        std::fs::create_dir_all(&part_dir).unwrap();

        std::fs::write(
            &ses_path,
            r#"{"id":"ses_split_1","parentID":"ses_root_1","modelID":"gemini-2.5-flash"}"#,
        )
        .unwrap();
        std::fs::write(
            msg_dir.join("msg_001.json"),
            r#"{"id":"msg_001","sessionID":"ses_split_1","role":"user"}"#,
        )
        .unwrap();
        std::fs::write(
            msg_dir.join("msg_002.json"),
            r#"{"id":"msg_002","sessionID":"ses_split_1","role":"assistant","modelID":"claude-3-5-sonnet","tokens":{"input":450,"output":120,"reasoning":30,"cache":{"read":900}}}"#,
        )
        .unwrap();
        std::fs::write(
            part_dir.join("prt_001.json"),
            r#"{"id":"prt_001","type":"reasoning","text":"Planning step"}"#,
        )
        .unwrap();
        std::fs::write(
            part_dir.join("prt_002.json"),
            r#"{"id":"prt_002","type":"tool","tool":"task","state":{"status":"completed","input":{"description":"sub"},"output":{"child_session_id":"ses_child_99"}}}"#,
        )
        .unwrap();

        let oc_split = parse_transcript(&ses_path).unwrap();
        assert_eq!(oc_split.parent_session_id.as_deref(), Some("ses_root_1"));
        assert_eq!(oc_split.child_session_ids, vec!["ses_child_99".to_string()]);
        assert_eq!(oc_split.model_id.as_deref(), Some("claude-3-5-sonnet"));
        assert_eq!(oc_split.user_turns, 1);
        assert_eq!(oc_split.assistant_turns, 1);
        assert_eq!(oc_split.thinking_bytes, "Planning step".len());
        assert_eq!(oc_split.tool_calls, vec!["task".to_string()]);
        assert_eq!(oc_split.api_input_tokens, 450);
        assert_eq!(oc_split.api_cache_read_tokens, 900);
        assert_eq!(oc_split.api_output_tokens, 150);

        // 5. OpenCode root session whose assistant message carries per-message `parentID: "msg_001"`
        // must NOT misattribute `msg_001` as a parent session ID.
        let oc_root_ses = oc_storage.join("session/proj-x/ses_root_only.json");
        let oc_root_msg_dir = oc_storage.join("message/ses_root_only");
        std::fs::create_dir_all(&oc_root_msg_dir).unwrap();
        std::fs::write(
            &oc_root_ses,
            r#"{"id":"ses_root_only","modelID":"claude-3-5-sonnet"}"#,
        )
        .unwrap();
        std::fs::write(
            oc_root_msg_dir.join("msg_001.json"),
            r#"{"id":"msg_001","sessionID":"ses_root_only","role":"user"}"#,
        )
        .unwrap();
        std::fs::write(
            oc_root_msg_dir.join("msg_002.json"),
            r#"{"id":"msg_002","sessionID":"ses_root_only","parentID":"msg_001","role":"assistant"}"#,
        )
        .unwrap();
        let oc_root_m = parse_transcript(&oc_root_ses).unwrap();
        assert_eq!(oc_root_m.parent_session_id, None);
    }

    #[test]
    fn test_subagent_parent_child_attribution_and_self_filtering() {
        let dir = tempfile::TempDir::new().unwrap();

        // 1. Antigravity parent extracting child conversationId from GENERIC and invoke_subagent
        let ag_parent = dir
            .path()
            .join("parent-uuid-1111/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(ag_parent.parent().unwrap()).unwrap();
        std::fs::write(
            &ag_parent,
            concat!(
                r#"{"source":"USER","type":"USER_INPUT","content":"Spawn helpers"}"#,
                "\n",
                r#"{"source":"MODEL","type":"PLANNER_RESPONSE","tool_calls":[{"name":"invoke_subagent","args":{"Role":"Helper"}},{"name":"invoke_subagent","args":{"conversationId":"parent-uuid-1111"}}]}"#,
                "\n",
                r#"{"source":"MODEL","type":"GENERIC","status":"DONE","content":"Created the following subagent:\n{\n  \"conversationId\": \"child-uuid-2222\"\n}"}"#,
                "\n",
                r#"{"source":"MODEL","type":"GENERIC","status":"DONE","content":"Created the following subagent:\n{\n  \"conversationId\": \"child-uuid-2222\"\n}"}"#,
                "\n",
                r#"{"source":"SYSTEM","type":"SYSTEM_MESSAGE","content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-16T17:05:00Z sender=child-uuid-2222 priority=HIGH content=finished"}"#,
                "\n"
            ),
        )
        .unwrap();
        let pm = parse_transcript(&ag_parent).unwrap();
        assert_eq!(pm.parent_session_id, None);
        assert_eq!(pm.child_session_ids, vec!["child-uuid-2222".to_string()]);

        // 2. Antigravity child extracting parent_session_id from <SYSTEM_MESSAGE> sender= on turn 1
        let ag_child = dir
            .path()
            .join("child-uuid-2222/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(ag_child.parent().unwrap()).unwrap();
        std::fs::write(
            &ag_child,
            concat!(
                r#"{"source":"SYSTEM","type":"USER_INPUT","content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-16T17:02:42Z sender=parent-uuid-1111 priority=HIGH content=do work"}"#,
                "\n",
                r#"{"source":"MODEL","type":"PLANNER_RESPONSE","content":"Working"}"#,
                "\n"
            ),
        )
        .unwrap();
        let cm = parse_transcript(&ag_child).unwrap();
        assert_eq!(cm.parent_session_id.as_deref(), Some("parent-uuid-1111"));

        // 2b. Reserved sender=system on turn 1 must still be ignored
        let ag_sys = dir
            .path()
            .join("sys-uuid-3333/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(ag_sys.parent().unwrap()).unwrap();
        std::fs::write(
            &ag_sys,
            r#"{"source":"SYSTEM","type":"USER_INPUT","content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-16T17:02:42Z sender=system priority=HIGH content=ignore"}"#,
        )
        .unwrap();
        let sm = parse_transcript(&ag_sys).unwrap();
        assert_eq!(sm.parent_session_id, None);

        // 3. Claude Code: ignore parentUuid per-message link, use path fallback + Task tool_result agentId
        let cc_parent = dir.path().join("cc-parent-9999.jsonl");
        std::fs::write(
            &cc_parent,
            concat!(
                r#"{"type":"user","parentUuid":"msg-0000","message":{"role":"user","content":"Delegate"}}"#,
                "\n",
                r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"tu_1","name":"Task","input":{"prompt":"check"}}]}}"#,
                "\n",
                r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu_1","content":"agentId: agent-sub-777\ndone"}]}}"#,
                "\n"
            ),
        )
        .unwrap();
        let ccm = parse_transcript(&cc_parent).unwrap();
        assert_eq!(ccm.parent_session_id, None);
        assert_eq!(ccm.child_session_ids, vec!["agent-sub-777".to_string()]);

        let cc_sub = dir
            .path()
            .join("cc-parent-9999/subagents/agent-sub-777.jsonl");
        std::fs::create_dir_all(cc_sub.parent().unwrap()).unwrap();
        std::fs::write(
            &cc_sub,
            r#"{"type":"user","parentUuid":"msg-1111","message":{"role":"user","content":"hello"}}"#,
        )
        .unwrap();
        let ccsm = parse_transcript(&cc_sub).unwrap();
        assert_eq!(ccsm.parent_session_id.as_deref(), Some("cc-parent-9999"));

        // 4. Multibyte UTF-8 characters straddling byte 2048 inside <SYSTEM_MESSAGE> must not panic
        let utf8_pad = format!("{}├", "x".repeat(2047 - "<SYSTEM_MESSAGE> ".len()));
        let utf8_msg = format!("<SYSTEM_MESSAGE> {}", utf8_pad);
        assert_eq!(extract_parent_from_system_message(&utf8_msg), None);
    }

    #[test]
    fn test_oversized_json_transcript_is_rejected() {
        let dir = tempfile::TempDir::new().unwrap();
        let big_path = dir.path().join("session-huge.json");
        let file = std::fs::File::create(&big_path).unwrap();
        file.set_len((MAX_JSON_TRANSCRIPT_BYTES as u64) + 128)
            .unwrap();
        let err = parse_transcript(&big_path).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
