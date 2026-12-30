use agent_ooo_core::checkin::{discovery, doctor, fleet, parser, trend, triage};
use agent_ooo_core::detox::{exporter, pipeline as detox_pipeline, rules, sanitizer};
use agent_ooo_core::discharge::pipeline as discharge_pipeline;
use agent_ooo_core::reset::{pipeline as reset_pipeline, serializer};
use serde_json::{json, Value};
use std::env;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{Instant, UNIX_EPOCH};

const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26"];

/// Processes a stream of newline-delimited JSON-RPC 2.0 requests from `reader`
/// and writes newline-delimited JSON-RPC 2.0 responses to `writer`.
pub fn serve_stdio<R: BufRead, W: Write>(reader: R, mut writer: W) -> anyhow::Result<()> {
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = handle_jsonrpc_message(trimmed) {
            let serialized = serde_json::to_string(&response)?;
            writeln!(writer, "{serialized}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

/// Handles a single JSON-RPC 2.0 message string.
/// Returns `None` for notifications (messages without an `id`).
pub fn handle_jsonrpc_message(raw: &str) -> Option<Value> {
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {e}"),
            ));
        }
    };

    // Ignore notifications (requests without an "id" field)
    let id = parsed.get("id")?.clone();

    let Some(method) = parsed.get("method").and_then(|m| m.as_str()) else {
        return Some(jsonrpc_error(id, -32600, "Invalid Request: missing method"));
    };

    let params = parsed.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            let protocol_version = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
                requested
            } else {
                DEFAULT_PROTOCOL_VERSION
            };

            Some(jsonrpc_result(
                id,
                json!({
                    "protocolVersion": protocol_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "agent-ooo-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ))
        }
        "ping" => Some(jsonrpc_result(id, json!({}))),
        "tools/list" => Some(jsonrpc_result(id, json!({ "tools": tool_definitions() }))),
        "resources/list" => Some(jsonrpc_result(id, json!({ "resources": [] }))),
        "prompts/list" => Some(jsonrpc_result(id, json!({ "prompts": [] }))),
        "tools/call" => Some(handle_tool_call(id, &params)),
        _ => Some(jsonrpc_error(
            id,
            -32601,
            &format!("Method not found: {method}"),
        )),
    }
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "spa",
            "description": "Run the full 4-step retreat (Checkin, Detox, Reset, Discharge) on a session transcript and write a Cap'n Proto checkpoint and spa report to workspace_dir/.agent-ooo/.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "transcript": {
                        "type": "string",
                        "description": "Optional path to a specific transcript file (.jsonl). Auto-discovers the most recent session if omitted."
                    },
                    "workspace_dir": {
                        "type": "string",
                        "description": "Target directory where .agent-ooo/ checkpoints and spa_report.md will be written. Defaults to the current working directory."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "checkin",
            "description": "Step 1: Parse transcripts and diagnose context rot, or list discovered sessions across Antigravity, Antigravity IDE, Claude Code, Codex CLI, Cursor, Windsurf, Cline, Gemini CLI, Zed AI, and OpenCode.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "transcript": {
                        "type": "string",
                        "description": "Optional path to a specific transcript file (.jsonl or .json). Auto-discovers the most recent session if omitted."
                    },
                    "list_sessions": {
                        "type": "boolean",
                        "description": "When true, lists discovered transcripts ordered from most recent to oldest instead of triaging a single session."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of sessions to return when list_sessions is true (default: 10)."
                    },
                    "doctor": {
                        "type": "boolean",
                        "description": "When true, runs the Schema Drift Doctor across all 10 discovered harnesses (or the specified transcript) to diagnose unrecognized JSONL/JSON schemas, missing token/tool telemetry, or zero-tool-call anomalies."
                    },
                    "all_sessions": {
                        "type": "boolean",
                        "description": "When true, aggregates machine-wide fleet vitals, Guest Condition distribution, Rot Index metrics, model tier mix, subagent parent-child attribution rollups, and cumulative API token + USD spend across all 10 discovered harnesses."
                    },
                    "trend": {
                        "type": "boolean",
                        "description": "When true (requires all_sessions: true), loads historical fleet snapshots, computes delta vs previous and rolling baseline, evaluates optional regression thresholds, and optionally persists the new snapshot."
                    },
                    "history_path": {
                        "type": "string",
                        "description": "Optional path to the fleet history JSONL file when trend is true. Defaults to workspace_dir/.agent-ooo/fleet_history.jsonl."
                    },
                    "workspace_dir": {
                        "type": "string",
                        "description": "Workspace directory containing .agent-ooo/fleet_history.jsonl when trend is true and history_path is omitted. Defaults to the current working directory."
                    },
                    "save_snapshot": {
                        "type": "boolean",
                        "description": "When trend is true, controls whether the new snapshot is persisted to history_path (default: true)."
                    },
                    "max_avg_rot": {
                        "type": "number",
                        "description": "Regression gate threshold: maximum allowed fleet average Rot Index."
                    },
                    "max_rot_index": {
                        "type": "number",
                        "description": "Regression gate threshold: maximum allowed single-session Rot Index."
                    },
                    "max_rot_delta": {
                        "type": "number",
                        "description": "Regression gate threshold: maximum allowed increase in fleet average Rot Index vs previous snapshot."
                    },
                    "max_loop_locks": {
                        "type": "integer",
                        "description": "Regression gate threshold: maximum allowed loop-locked sessions in the fleet."
                    },
                    "max_loop_lock_delta": {
                        "type": "integer",
                        "description": "Regression gate threshold: maximum allowed increase in loop-locked sessions vs previous snapshot."
                    },
                    "max_spend_usd": {
                        "type": "number",
                        "description": "Regression gate threshold: maximum allowed total estimated fleet spend in USD."
                    },
                    "max_spend_delta_usd": {
                        "type": "number",
                        "description": "Regression gate threshold: maximum allowed increase in estimated fleet spend (USD) vs previous snapshot."
                    },
                    "max_tokens_delta": {
                        "type": "integer",
                        "description": "Regression gate threshold: maximum allowed increase in uncached tokens vs previous snapshot."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "detox",
            "description": "Step 2: Strip ANSI noise, scan and mask leaked secrets (Anthropic, OpenAI, Google, GitHub, AWS, JWT, Bearer, PEM), and offload massive payloads (>512KB). Prefers sibling transcript_full.jsonl for Antigravity sessions and returns masked secret previews.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "transcript": {
                        "type": "string",
                        "description": "Optional path to a specific transcript file (.jsonl) or session directory. If omitted, uses the most recently modified session."
                    },
                    "all_sessions": {
                        "type": "boolean",
                        "description": "When true, scans all discovered sessions across Antigravity, Antigravity IDE, Claude Code, Codex CLI, Cursor, Windsurf, Cline, Gemini CLI, Zed AI, and OpenCode for leaked secrets."
                    },
                    "workspace_dir": {
                        "type": "string",
                        "description": "Directory for .agent-ooo/spillover when running on a single session. Defaults to the current working directory."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "reset",
            "description": "Step 3: Extract git environment registers and write zero-copy Cap'n Proto (.agent-ooo/checkpoint.capnp) and JSON (.agent-ooo/checkpoint.json) checkpoints.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "transcript": {
                        "type": "string",
                        "description": "Optional path to a specific transcript file (.jsonl). Auto-discovers the most recent session if omitted."
                    },
                    "workspace_dir": {
                        "type": "string",
                        "description": "Target directory where .agent-ooo/ checkpoints will be written. Defaults to the current working directory."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "discharge",
            "description": "Step 4: Run the Clinical & Behavioral Canary Suite and inspect .agent-ooo/checkpoint.capnp and checkpoint.json, or retrieve a bounded slice of a spilled CAS payload via recall_handle.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "workspace_dir": {
                        "type": "string",
                        "description": "Directory containing .agent-ooo/ (or the .agent-ooo directory itself). Defaults to the current working directory."
                    },
                    "recall_handle": {
                        "type": "string",
                        "description": "Optional <blake3>.bin CAS handle from LossManifest to read from .agent-ooo/spillover/ in bounded slices."
                    },
                    "offset": {
                        "type": "integer",
                        "description": "Optional byte offset into the spilled payload when recall_handle is set (default: 0)."
                    },
                    "max_bytes": {
                        "type": "integer",
                        "description": "Maximum bytes to return when recall_handle is set (clamped to 1..=32768, default: 8192)."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "export",
            "description": "Stream a secret-scrubbed, ANSI-stripped session transcript in 'jsonl', 'normalized', or 'handoff' format for agent handoffs or external verification tools.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "transcript": {
                        "type": "string",
                        "description": "Optional path to a specific transcript file (.jsonl). Auto-discovers the most recent session if omitted."
                    },
                    "format": {
                        "type": "string",
                        "enum": ["jsonl", "normalized", "handoff"],
                        "description": "Export format: 'jsonl', 'normalized', or 'handoff' (default: 'handoff')."
                    },
                    "max_turns": {
                        "type": "integer",
                        "description": "Maximum number of recent transient turns to include alongside pinned system turns (default: 50)."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Optional file path to write the exported transcript to disk instead of returning inline text."
                    },
                    "workspace_dir": {
                        "type": "string",
                        "description": "Workspace directory containing .agent-ooo/ checkpoints and spillover storage. Defaults to the current working directory."
                    }
                },
                "additionalProperties": false
            }
        }
    ])
}

fn handle_tool_call(id: Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(|n| n.as_str()) else {
        return jsonrpc_error(id, -32602, "Invalid params: missing tool name");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let execution = match name {
        "spa" => execute_spa(&args),
        "checkin" => execute_checkin(&args),
        "detox" => execute_detox(&args),
        "reset" => execute_reset(&args),
        "discharge" => execute_discharge(&args),
        "export" => execute_export(&args),
        _ => {
            return jsonrpc_error(id, -32602, &format!("Unknown tool: {name}"));
        }
    };

    match execution {
        Ok(payload) => {
            let text =
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
            jsonrpc_result(
                id,
                json!({
                    "content": [
                        {
                            "type": "text",
                            "text": text
                        }
                    ],
                    "isError": false
                }),
            )
        }
        Err(err) => jsonrpc_result(
            id,
            json!({
                "content": [
                    {
                        "type": "text",
                        "text": format!("{err:#}")
                    }
                ],
                "isError": true
            }),
        ),
    }
}

fn optional_f64(args: &Value, key: &str) -> anyhow::Result<Option<f64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("Invalid {key}: expected a number")),
    }
}

fn optional_usize(args: &Value, key: &str) -> anyhow::Result<Option<usize>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("Invalid {key}: expected a non-negative integer"))?;
            let converted = usize::try_from(n)
                .map_err(|_| anyhow::anyhow!("Invalid {key}: integer out of range"))?;
            Ok(Some(converted))
        }
    }
}

fn optional_i64(args: &Value, key: &str) -> anyhow::Result<Option<i64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("Invalid {key}: expected an integer")),
    }
}

fn optional_u64(args: &Value, key: &str) -> anyhow::Result<Option<u64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("Invalid {key}: expected a non-negative integer")),
    }
}

fn execute_checkin(args: &Value) -> anyhow::Result<Value> {
    let doctor_mode = args
        .get("doctor")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let all_sessions = args
        .get("all_sessions")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let trend_mode = args.get("trend").and_then(|v| v.as_bool()).unwrap_or(false);

    if doctor_mode && all_sessions {
        anyhow::bail!("doctor and all_sessions cannot both be true");
    }
    if doctor_mode && trend_mode {
        anyhow::bail!("doctor and trend cannot both be true");
    }
    if trend_mode && !all_sessions {
        anyhow::bail!("trend requires all_sessions to be true");
    }

    if all_sessions && trend_mode {
        let workspace_dir = match args.get("workspace_dir").and_then(|v| v.as_str()) {
            Some(p) => PathBuf::from(p),
            None => env::current_dir()?,
        };
        let history_path = args
            .get("history_path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let save_snapshot = args
            .get("save_snapshot")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let thresholds = trend::TrendThresholds {
            max_avg_rot: optional_f64(args, "max_avg_rot")?,
            max_rot_index: optional_f64(args, "max_rot_index")?,
            max_rot_delta: optional_f64(args, "max_rot_delta")?,
            max_loop_locks: optional_usize(args, "max_loop_locks")?,
            max_loop_lock_delta: optional_i64(args, "max_loop_lock_delta")?,
            max_spend_usd: optional_f64(args, "max_spend_usd")?,
            max_spend_delta_usd: optional_f64(args, "max_spend_delta_usd")?,
            max_tokens_delta: optional_u64(args, "max_tokens_delta")?,
        };
        let trend_report = trend::run_fleet_trend(
            &workspace_dir,
            history_path.as_deref(),
            save_snapshot,
            thresholds,
        )?;
        return Ok(serde_json::to_value(trend_report)?);
    }

    if all_sessions {
        return Ok(serde_json::to_value(
            fleet::analyze_discovered_transcripts(),
        )?);
    }

    if doctor_mode {
        if let Some(explicit_transcript) = args.get("transcript").and_then(|v| v.as_str()) {
            let path = discovery::resolve_transcript_non_interactive(Some(explicit_transcript))
                .map_err(|e| anyhow::anyhow!(e))?;
            return Ok(serde_json::to_value(doctor::diagnose_single_to_report(
                &path,
            ))?);
        }
        return Ok(serde_json::to_value(
            doctor::diagnose_discovered_transcripts(),
        )?);
    }

    let list_sessions = args
        .get("list_sessions")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if list_sessions {
        let limit =
            (args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize).clamp(1, 200);
        let candidates = discovery::discover_recent_transcripts();
        let sessions: Vec<Value> = candidates
            .into_iter()
            .take(limit)
            .map(|c| {
                let session_id = discovery::session_id_for(&c.path);
                let scan_target = discovery::resolve_scan_target(&c.path);
                let modified_epoch_secs = c
                    .modified
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                json!({
                    "session_id": session_id,
                    "agent_type": c.agent_type,
                    "path": c.path.to_string_lossy(),
                    "scan_target_path": scan_target.to_string_lossy(),
                    "modified_epoch_secs": modified_epoch_secs,
                    "size_bytes": c.size_bytes,
                })
            })
            .collect();

        return Ok(json!({
            "count": sessions.len(),
            "sessions": sessions
        }));
    }

    let explicit_transcript = args.get("transcript").and_then(|v| v.as_str());
    let path = discovery::resolve_transcript_non_interactive(explicit_transcript)
        .map_err(|e| anyhow::anyhow!(e))?;
    let metrics = parser::parse_transcript(&path)?;
    let receipt = triage::calculate_triage(&path, metrics);
    Ok(serde_json::to_value(receipt)?)
}

fn execute_detox(args: &Value) -> anyhow::Result<Value> {
    let workspace_dir = match args.get("workspace_dir").and_then(|v| v.as_str()) {
        Some(p) => PathBuf::from(p),
        None => env::current_dir()?,
    };
    let custom_rules = rules::CustomRuleSet::load_from_workspace(&workspace_dir)?;

    let all_sessions = args
        .get("all_sessions")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if all_sessions {
        let candidates = discovery::discover_recent_transcripts();
        let mut reports = Vec::new();
        let mut sessions_with_secrets = 0usize;
        let mut total_occurrences = 0usize;

        for candidate in &candidates {
            let report =
                sanitizer::scan_transcript_secrets_with_rules(&candidate.path, &custom_rules)
                    .map_err(|e| {
                        anyhow::anyhow!("Failed scanning {}: {e}", candidate.path.display())
                    })?;
            if report.distinct_secrets > 0 {
                sessions_with_secrets += 1;
                total_occurrences += report.total_occurrences;
            }
            reports.push(report);
        }

        return Ok(serde_json::to_value(json!({
            "sessions_scanned": candidates.len(),
            "sessions_with_secrets": sessions_with_secrets,
            "total_occurrences": total_occurrences,
            "reports": reports,
        }))?);
    }

    let explicit_transcript = args.get("transcript").and_then(|v| v.as_str());
    let raw_path = discovery::resolve_transcript_non_interactive(explicit_transcript)
        .map_err(|e| anyhow::anyhow!(e))?;
    let scan_target = discovery::resolve_scan_target(&raw_path);

    let (_, receipt) = detox_pipeline::execute_detox(&scan_target, &workspace_dir)
        .map_err(|e| anyhow::anyhow!(e))?;
    let secrets = sanitizer::scan_transcript_secrets_with_rules(&raw_path, &custom_rules)?;

    Ok(json!({
        "receipt": receipt,
        "secrets": secrets,
    }))
}

fn execute_reset(args: &Value) -> anyhow::Result<Value> {
    let explicit_transcript = args.get("transcript").and_then(|v| v.as_str());
    let path = discovery::resolve_transcript_non_interactive(explicit_transcript)
        .map_err(|e| anyhow::anyhow!(e))?;
    let workspace_dir = match args.get("workspace_dir").and_then(|v| v.as_str()) {
        Some(p) => PathBuf::from(p),
        None => env::current_dir()?,
    };

    let (mut arena, detox_receipt) =
        detox_pipeline::execute_detox(&path, &workspace_dir).map_err(|e| anyhow::anyhow!(e))?;
    let session_id = discovery::session_id_for(&path);
    let receipt =
        reset_pipeline::execute_reset(&session_id, &workspace_dir, &mut arena, &detox_receipt)?;

    Ok(json!({
        "session_id": session_id,
        "receipt": receipt,
    }))
}

fn execute_discharge(args: &Value) -> anyhow::Result<Value> {
    let dir = match args.get("workspace_dir").and_then(|v| v.as_str()) {
        Some(p) => PathBuf::from(p),
        None => env::current_dir()?,
    };
    if let Some(handle) = args.get("recall_handle").and_then(|v| v.as_str()) {
        let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0);
        let max_bytes = args
            .get("max_bytes")
            .and_then(|v| v.as_u64())
            .unwrap_or(8192) as usize;
        let recalled = agent_ooo_core::detox::spillover::recall_spilled_payload(
            &dir, handle, offset, max_bytes,
        )?;
        return Ok(serde_json::to_value(recalled)?);
    }
    let inspection = serializer::inspect_checkpoint(&dir)?;
    Ok(serde_json::to_value(inspection)?)
}

fn execute_export(args: &Value) -> anyhow::Result<Value> {
    let explicit_transcript = args.get("transcript").and_then(|v| v.as_str());
    let path = discovery::resolve_transcript_non_interactive(explicit_transcript)
        .map_err(|e| anyhow::anyhow!(e))?;

    let format_str = args
        .get("format")
        .and_then(|v| v.as_str())
        .unwrap_or("handoff");
    let format = exporter::ExportFormat::parse_label(format_str)?;

    let workspace_dir = match args.get("workspace_dir").and_then(|v| v.as_str()) {
        Some(p) => PathBuf::from(p),
        None => env::current_dir()?,
    };

    if let Some(output_path) = args.get("output_path").and_then(|v| v.as_str()) {
        let max_turns = args
            .get("max_turns")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        let mut out_file = std::fs::File::create(output_path)?;
        let receipt =
            exporter::export_transcript(&path, &workspace_dir, format, max_turns, &mut out_file)?;
        return Ok(json!({
            "receipt": receipt,
            "output_path": output_path,
        }));
    }

    let max_turns =
        (args.get("max_turns").and_then(|v| v.as_u64()).unwrap_or(50) as usize).clamp(1, 500);

    let mut buf: Vec<u8> = Vec::new();
    let receipt =
        exporter::export_transcript(&path, &workspace_dir, format, Some(max_turns), &mut buf)?;
    let exported = String::from_utf8_lossy(&buf).to_string();

    Ok(json!({
        "receipt": receipt,
        "exported": exported,
    }))
}

fn execute_spa(args: &Value) -> anyhow::Result<Value> {
    let start_time = Instant::now();
    let explicit_transcript = args.get("transcript").and_then(|v| v.as_str());
    let path = discovery::resolve_transcript_non_interactive(explicit_transcript)
        .map_err(|e| anyhow::anyhow!(e))?;

    let workspace_dir = match args.get("workspace_dir").and_then(|v| v.as_str()) {
        Some(p) => PathBuf::from(p),
        None => env::current_dir()?,
    };

    let custom_rules = rules::CustomRuleSet::load_from_workspace(&workspace_dir)?;
    let metrics = parser::parse_transcript(&path)?;
    let triage_receipt = triage::calculate_triage(&path, metrics);
    let (mut arena, detox_receipt) =
        detox_pipeline::execute_detox(&path, &workspace_dir).map_err(|e| anyhow::anyhow!(e))?;
    let secrets = sanitizer::scan_transcript_secrets_with_rules(&path, &custom_rules)?;
    let session_id = discovery::session_id_for(&path);
    let reset_receipt =
        reset_pipeline::execute_reset(&session_id, &workspace_dir, &mut arena, &detox_receipt)?;
    let elapsed_ms = start_time.elapsed().as_secs_f64() * 1000.0;
    let discharge_cert = discharge_pipeline::execute_discharge(
        &workspace_dir,
        &triage_receipt,
        &detox_receipt,
        &reset_receipt,
        elapsed_ms,
    )?;

    Ok(json!({
        "triage": triage_receipt,
        "detox": detox_receipt,
        "secrets": secrets,
        "reset": reset_receipt,
        "discharge": discharge_cert,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn initialize_and_tools_list_match_cli_commands() {
        let init_resp = handle_jsonrpc_message(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
        )
        .unwrap();
        assert_eq!(init_resp["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "agent-ooo-mcp");

        // Notifications return None
        assert!(handle_jsonrpc_message(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());

        let list_resp =
            handle_jsonrpc_message(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(
            names,
            vec!["spa", "checkin", "detox", "reset", "discharge", "export"]
        );
    }

    #[test]
    fn end_to_end_detox_spa_and_discharge_tools() {
        let dir = TempDir::new().unwrap();
        let transcript = dir.path().join("transcript.jsonl");
        let full = dir.path().join("transcript_full.jsonl");

        std::fs::write(&transcript, r#"{"source":"USER","content":"hello"}"#).unwrap();
        let mut f = std::fs::File::create(&full).unwrap();
        writeln!(
            f,
            r#"{{"source":"USER","content":"leaked sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx"}}"#
        )
        .unwrap();

        // 1. Call detox on transcript.jsonl (should scan sibling transcript_full.jsonl)
        let detox_req = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "detox",
                "arguments": {
                    "transcript": transcript.to_string_lossy(),
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let detox_resp = handle_jsonrpc_message(&detox_req.to_string()).unwrap();
        assert_eq!(detox_resp["result"]["isError"], false);
        let detox_text = detox_resp["result"]["content"][0]["text"].as_str().unwrap();
        let detox_json: Value = serde_json::from_str(detox_text).unwrap();
        assert_eq!(detox_json["secrets"]["distinct_secrets"], 1);
        assert_eq!(
            detox_json["secrets"]["findings"][0]["secret_type"],
            "anthropic_api_key"
        );
        assert_eq!(
            detox_json["secrets"]["findings"][0]["masked_preview"],
            "sk-ant-...UvWx"
        );

        // 2. Call spa to generate checkpoints in dir
        let spa_req = json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "spa",
                "arguments": {
                    "transcript": full.to_string_lossy(),
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let spa_resp = handle_jsonrpc_message(&spa_req.to_string()).unwrap();
        assert_eq!(spa_resp["result"]["isError"], false);

        // 3. Call discharge on dir to inspect checkpoint
        let discharge_req = json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "discharge",
                "arguments": {
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let discharge_resp = handle_jsonrpc_message(&discharge_req.to_string()).unwrap();
        assert_eq!(discharge_resp["result"]["isError"], false);
        let discharge_text = discharge_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let discharge_json: Value = serde_json::from_str(discharge_text).unwrap();
        assert_eq!(discharge_json["integrity_passed"], true);
        assert_eq!(
            discharge_json["canary_report"]["structural_integrity"],
            true
        );
        assert!(discharge_json["checkpoint_capnp_bytes"].as_u64().unwrap() > 0);

        // 4. Call export on transcript.jsonl (resolves sibling transcript_full.jsonl and masks secrets)
        let export_req = json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "export",
                "arguments": {
                    "transcript": transcript.to_string_lossy(),
                    "format": "normalized",
                    "max_turns": 10,
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let export_resp = handle_jsonrpc_message(&export_req.to_string()).unwrap();
        assert_eq!(export_resp["result"]["isError"], false);
        let export_text = export_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let export_json: Value = serde_json::from_str(export_text).unwrap();
        assert_eq!(export_json["receipt"]["redactions_count"], 1);
        assert_eq!(export_json["receipt"]["lines_exported"], 1);
        let exported_payload = export_json["exported"].as_str().unwrap();
        assert!(exported_payload.contains("[REDACTED_SECRET]"));
        assert!(!exported_payload.contains("sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx"));
    }

    #[test]
    fn checkin_doctor_schema_and_drifted_transcript_report() {
        let list_resp =
            handle_jsonrpc_message(r#"{"jsonrpc":"2.0","id":20,"method":"tools/list"}"#).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        let checkin_tool = tools.iter().find(|t| t["name"] == "checkin").unwrap();
        assert!(checkin_tool["inputSchema"]["properties"]["doctor"].is_object());
        assert_eq!(
            checkin_tool["inputSchema"]["properties"]["doctor"]["type"],
            "boolean"
        );

        let dir = TempDir::new().unwrap();
        let drifted = dir.path().join("drifted.jsonl");
        std::fs::write(
            &drifted,
            concat!(
                r#"{"kind":"turn","actor":"human","body":"hello"}"#,
                "\n",
                r#"{"kind":"turn","actor":"bot","body":"hi"}"#,
                "\n"
            ),
        )
        .unwrap();

        let doctor_req = json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "transcript": drifted.to_string_lossy(),
                    "doctor": true
                }
            }
        });
        let doctor_resp = handle_jsonrpc_message(&doctor_req.to_string()).unwrap();
        assert_eq!(doctor_resp["result"]["isError"], false);
        let report_text = doctor_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let report_json: Value = serde_json::from_str(report_text).unwrap();
        assert_eq!(report_json["overall_status"], "Fail");
        assert_eq!(report_json["sessions_checked"], 1);
        assert_eq!(report_json["fail_count"], 1);
        let findings = report_json["sessions"][0]["findings"].as_array().unwrap();
        assert!(findings.iter().any(|f| f["code"] == "unrecognized_schema"));

        let missing_req = json!({
            "jsonrpc": "2.0",
            "id": 22,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "transcript": dir.path().join("missing.jsonl").to_string_lossy(),
                    "doctor": true
                }
            }
        });
        let missing_resp = handle_jsonrpc_message(&missing_req.to_string()).unwrap();
        assert_eq!(missing_resp["result"]["isError"], true);
    }

    #[test]
    fn checkin_all_sessions_schema_and_fleet_report() {
        let list_resp =
            handle_jsonrpc_message(r#"{"jsonrpc":"2.0","id":30,"method":"tools/list"}"#).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        let checkin_tool = tools.iter().find(|t| t["name"] == "checkin").unwrap();
        assert!(checkin_tool["inputSchema"]["properties"]["all_sessions"].is_object());
        assert_eq!(
            checkin_tool["inputSchema"]["properties"]["all_sessions"]["type"],
            "boolean"
        );

        let fleet_req = json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "all_sessions": true
                }
            }
        });
        let fleet_resp = handle_jsonrpc_message(&fleet_req.to_string()).unwrap();
        assert_eq!(fleet_resp["result"]["isError"], false);
        let fleet_text = fleet_resp["result"]["content"][0]["text"].as_str().unwrap();
        let fleet_json: Value = serde_json::from_str(fleet_text).unwrap();
        assert!(fleet_json["total_sessions_discovered"].is_u64());
        assert!(fleet_json["sessions_analyzed"].is_u64());
        assert!(fleet_json["skipped_sessions"].is_u64());
        assert!(fleet_json["harnesses_discovered"].is_array());
        assert!(fleet_json["harnesses_missing"].is_array());
        assert!(fleet_json["conditions"]["elite"].is_u64());
        assert!(fleet_json["harness_summaries"].is_array());
        assert!(fleet_json["model_tier_mix"].is_array());
        assert!(fleet_json["top_spend_sessions"].is_array());
        assert!(fleet_json["highest_rot_sessions"].is_array());
        assert!(fleet_json["total_estimated_cost_usd"].is_f64());
        assert!(fleet_json["subagent_rollup"].is_object());
        assert!(fleet_json["subagent_rollup"]["total_subagent_sessions"].is_u64());
        assert!(fleet_json["subagent_rollup"]["parent_rollups"].is_array());

        let conflict_req = json!({
            "jsonrpc": "2.0",
            "id": 32,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "doctor": true,
                    "all_sessions": true
                }
            }
        });
        let conflict_resp = handle_jsonrpc_message(&conflict_req.to_string()).unwrap();
        assert_eq!(conflict_resp["result"]["isError"], true);
        let conflict_text = conflict_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(conflict_text.contains("doctor and all_sessions cannot both be true"));
    }

    fn strip_html_comments(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut rest = input;
        while let Some(start) = rest.find("<!--") {
            out.push_str(&rest[..start]);
            match rest[start + 4..].find("-->") {
                Some(end) => {
                    rest = &rest[start + 4 + end + 3..];
                }
                None => {
                    rest = "";
                    break;
                }
            }
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn crate_metadata_and_mcp_registry_manifest_are_consistent() {
        assert!(!env!("CARGO_PKG_VERSION").is_empty());
        assert!(!env!("CARGO_PKG_REPOSITORY").is_empty());
        assert!(!env!("CARGO_PKG_HOMEPAGE").is_empty());
        assert!(!env!("CARGO_PKG_DESCRIPTION").is_empty());

        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let server_json_path = manifest_dir.join("../../server.json");
        if server_json_path.exists() {
            let raw =
                std::fs::read_to_string(&server_json_path).expect("server.json should be readable");
            let doc: Value =
                serde_json::from_str(&raw).expect("server.json should parse as valid JSON");

            assert_eq!(
                doc.get("$schema").and_then(|v| v.as_str()),
                Some(
                    "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json"
                )
            );
            assert_eq!(
                doc.get("name").and_then(|v| v.as_str()),
                Some("io.github.MRTIBBETS/agent-ooo")
            );

            let title = doc
                .get("title")
                .and_then(|v| v.as_str())
                .expect("server.json title must be a string");
            assert!((1..=100).contains(&title.chars().count()));

            let description = doc
                .get("description")
                .and_then(|v| v.as_str())
                .expect("server.json description must be a string");
            assert!((1..=100).contains(&description.chars().count()));

            assert_eq!(
                doc.get("version").and_then(|v| v.as_str()),
                Some(env!("CARGO_PKG_VERSION"))
            );
            assert_eq!(
                doc.get("websiteUrl").and_then(|v| v.as_str()),
                Some("https://github.com/MRTIBBETS/agent-ooo")
            );

            let repo = doc
                .get("repository")
                .expect("server.json repository object must exist");
            assert_eq!(
                repo.get("url").and_then(|v| v.as_str()),
                Some("https://github.com/MRTIBBETS/agent-ooo")
            );
            assert_eq!(repo.get("source").and_then(|v| v.as_str()), Some("github"));
            assert_eq!(repo.get("id").and_then(|v| v.as_str()), Some("1389566574"));
            assert_eq!(
                repo.get("subfolder").and_then(|v| v.as_str()),
                Some("crates/mcp")
            );

            let packages = doc
                .get("packages")
                .and_then(|v| v.as_array())
                .expect("server.json packages must be an array");
            assert!(!packages.is_empty());
            let pkg = &packages[0];
            assert_eq!(
                pkg.get("registryType").and_then(|v| v.as_str()),
                Some("cargo")
            );
            assert_eq!(
                pkg.get("registryBaseUrl").and_then(|v| v.as_str()),
                Some("https://crates.io")
            );
            assert_eq!(
                pkg.get("identifier").and_then(|v| v.as_str()),
                Some(env!("CARGO_PKG_NAME"))
            );
            assert_eq!(
                pkg.get("version").and_then(|v| v.as_str()),
                Some(env!("CARGO_PKG_VERSION"))
            );
            assert_eq!(
                pkg.get("transport")
                    .and_then(|t| t.get("type"))
                    .and_then(|v| v.as_str()),
                Some("stdio")
            );
        }

        let packaged_readme = manifest_dir.join("README.md");
        let workspace_readme = manifest_dir.join("../../README.md");
        let readme_path = if packaged_readme.exists() {
            Some(packaged_readme)
        } else if workspace_readme.exists() {
            Some(workspace_readme)
        } else {
            None
        };
        if let Some(readme_path) = readme_path {
            let readme =
                std::fs::read_to_string(&readme_path).expect("README.md should be readable");
            let visible = strip_html_comments(&readme);
            assert!(
                visible.contains("mcp-name: io.github.MRTIBBETS/agent-ooo"),
                "README.md must contain visible MCP Registry ownership tag"
            );
        }
    }

    #[test]
    fn mcp_detox_spa_and_export_apply_workspace_custom_rules() {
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

        let transcript = dir.path().join("custom_sess.jsonl");
        let rk = concat!("rk_live_", "1234567890abcdef");
        let slack = concat!("xoxb-", "1234567890-abcdefghij");
        std::fs::write(
            &transcript,
            format!("{{\"source\":\"USER\",\"content\":\"rk={rk} slack={slack}\"}}\n"),
        )
        .unwrap();

        // 1. MCP detox detects custom rules
        let detox_req = json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "tools/call",
            "params": {
                "name": "detox",
                "arguments": {
                    "transcript": transcript.to_string_lossy(),
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let detox_resp = handle_jsonrpc_message(&detox_req.to_string()).unwrap();
        assert_eq!(detox_resp["result"]["isError"], false);
        let detox_json: Value =
            serde_json::from_str(detox_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(detox_json["receipt"]["redactions_count"], 2);
        assert_eq!(detox_json["secrets"]["distinct_secrets"], 2);
        let findings = detox_json["secrets"]["findings"].as_array().unwrap();
        assert!(findings
            .iter()
            .any(|f| f["secret_type"] == "stripe_restricted_key"));
        assert!(findings
            .iter()
            .any(|f| f["secret_type"] == "slack_bot_token"));

        // 2. MCP export scrubs custom secrets
        let export_req = json!({
            "jsonrpc": "2.0",
            "id": 101,
            "method": "tools/call",
            "params": {
                "name": "export",
                "arguments": {
                    "transcript": transcript.to_string_lossy(),
                    "format": "normalized",
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let export_resp = handle_jsonrpc_message(&export_req.to_string()).unwrap();
        assert_eq!(export_resp["result"]["isError"], false);
        let export_json: Value = serde_json::from_str(
            export_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(export_json["receipt"]["redactions_count"], 2);
        let exported = export_json["exported"].as_str().unwrap();
        assert!(!exported.contains(rk));
        assert!(!exported.contains(slack));
        assert!(exported.contains("[REDACTED_SECRET]"));

        // 3. MCP spa propagates custom rules to detox + secrets report
        let spa_req = json!({
            "jsonrpc": "2.0",
            "id": 102,
            "method": "tools/call",
            "params": {
                "name": "spa",
                "arguments": {
                    "transcript": transcript.to_string_lossy(),
                    "workspace_dir": dir.path().to_string_lossy()
                }
            }
        });
        let spa_resp = handle_jsonrpc_message(&spa_req.to_string()).unwrap();
        assert_eq!(spa_resp["result"]["isError"], false);
        let spa_json: Value =
            serde_json::from_str(spa_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(spa_json["detox"]["redactions_count"], 2);
        assert_eq!(spa_json["secrets"]["distinct_secrets"], 2);
    }

    #[test]
    fn checkin_trend_schema_validation_and_execution() {
        let list_resp =
            handle_jsonrpc_message(r#"{"jsonrpc":"2.0","id":200,"method":"tools/list"}"#).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        let checkin_tool = tools.iter().find(|t| t["name"] == "checkin").unwrap();
        let props = &checkin_tool["inputSchema"]["properties"];

        assert_eq!(props["trend"]["type"], "boolean");
        assert_eq!(props["history_path"]["type"], "string");
        assert_eq!(props["workspace_dir"]["type"], "string");
        assert_eq!(props["save_snapshot"]["type"], "boolean");
        for num_prop in [
            "max_avg_rot",
            "max_rot_index",
            "max_rot_delta",
            "max_spend_usd",
            "max_spend_delta_usd",
        ] {
            assert_eq!(props[num_prop]["type"], "number");
        }
        for int_prop in ["max_loop_locks", "max_loop_lock_delta", "max_tokens_delta"] {
            assert_eq!(props[int_prop]["type"], "integer");
        }

        // trend without all_sessions fails cleanly
        let no_all_req = json!({
            "jsonrpc": "2.0",
            "id": 201,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "trend": true
                }
            }
        });
        let no_all_resp = handle_jsonrpc_message(&no_all_req.to_string()).unwrap();
        assert_eq!(no_all_resp["result"]["isError"], true);
        assert!(no_all_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("trend requires all_sessions to be true"));

        // doctor + trend fails cleanly
        let doctor_trend_req = json!({
            "jsonrpc": "2.0",
            "id": 202,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "doctor": true,
                    "trend": true
                }
            }
        });
        let doctor_trend_resp = handle_jsonrpc_message(&doctor_trend_req.to_string()).unwrap();
        assert_eq!(doctor_trend_resp["result"]["isError"], true);
        assert!(doctor_trend_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("doctor and trend cannot both be true"));

        // Valid execution with isolated temp history_path + save_snapshot: true then false
        let dir = TempDir::new().unwrap();
        let history_path = dir.path().join("custom_fleet_history.jsonl");
        let trend_req_1 = json!({
            "jsonrpc": "2.0",
            "id": 203,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "all_sessions": true,
                    "trend": true,
                    "history_path": history_path.to_string_lossy(),
                    "save_snapshot": true,
                    "max_avg_rot": 10.0,
                    "max_loop_locks": 100000
                }
            }
        });
        let trend_resp_1 = handle_jsonrpc_message(&trend_req_1.to_string()).unwrap();
        assert_eq!(trend_resp_1["result"]["isError"], false);
        let trend_json_1: Value = serde_json::from_str(
            trend_resp_1["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(trend_json_1["snapshot_persisted"], true);
        assert_eq!(trend_json_1["prior_snapshots_count"], 0);
        assert_eq!(trend_json_1["retained_snapshots_count"], 1);
        assert!(trend_json_1["delta_vs_previous"].is_null());
        assert!(trend_json_1["rolling_baseline"].is_null());
        assert_eq!(trend_json_1["gate"]["configured"], true);
        assert_eq!(trend_json_1["gate"]["passed"], true);
        assert!(history_path.is_file());

        // Second call with save_snapshot: false computes delta + rolling baseline without increasing retained count
        let trend_req_2 = json!({
            "jsonrpc": "2.0",
            "id": 204,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "all_sessions": true,
                    "trend": true,
                    "history_path": history_path.to_string_lossy(),
                    "save_snapshot": false
                }
            }
        });
        let trend_resp_2 = handle_jsonrpc_message(&trend_req_2.to_string()).unwrap();
        assert_eq!(trend_resp_2["result"]["isError"], false);
        let trend_json_2: Value = serde_json::from_str(
            trend_resp_2["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(trend_json_2["snapshot_persisted"], false);
        assert_eq!(trend_json_2["prior_snapshots_count"], 1);
        assert_eq!(trend_json_2["retained_snapshots_count"], 1);
        assert!(trend_json_2["delta_vs_previous"].is_object());
        assert!(trend_json_2["rolling_baseline"].is_object());
        assert_eq!(trend_json_2["rolling_baseline"]["window_size"], 1);

        // Negative threshold is rejected cleanly with isError: true
        let bad_threshold_req = json!({
            "jsonrpc": "2.0",
            "id": 205,
            "method": "tools/call",
            "params": {
                "name": "checkin",
                "arguments": {
                    "all_sessions": true,
                    "trend": true,
                    "history_path": history_path.to_string_lossy(),
                    "save_snapshot": false,
                    "max_avg_rot": -0.5
                }
            }
        });
        let bad_threshold_resp = handle_jsonrpc_message(&bad_threshold_req.to_string()).unwrap();
        assert_eq!(bad_threshold_resp["result"]["isError"], true);
    }
}
