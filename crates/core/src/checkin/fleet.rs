use crate::checkin::discovery::{self, SessionCandidate};
use crate::checkin::doctor;
use crate::checkin::parser;
use crate::checkin::triage::{self, ModelTier};
use crate::checkin::WellnessTier;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

pub const DEFAULT_MAX_FLEET_SESSIONS: usize = 500;
const TOP_HIGHLIGHTS_LIMIT: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConditionDistribution {
    pub elite: usize,
    pub fit: usize,
    pub fair: usize,
    pub fatigued: usize,
}

impl ConditionDistribution {
    fn record(&mut self, condition: WellnessTier) {
        match condition {
            WellnessTier::Elite => self.elite += 1,
            WellnessTier::Fit => self.fit += 1,
            WellnessTier::Fair => self.fair += 1,
            WellnessTier::Fatigued => self.fatigued += 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelTierSummary {
    pub tier: String,
    pub sessions: usize,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessFleetSummary {
    pub agent_harness: String,
    pub sessions: usize,
    pub avg_rot_index: f64,
    pub max_rot_index: f64,
    pub loop_lock_sessions: usize,
    pub total_turns: usize,
    pub total_tool_calls: usize,
    pub failed_tool_calls: usize,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub estimated_cost_usd: f64,
    pub conditions: ConditionDistribution,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetSessionHighlight {
    pub session_id: String,
    pub agent_harness: String,
    pub model_id: String,
    pub condition: WellnessTier,
    pub rot_index: f64,
    pub loop_lock_detected: bool,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub estimated_cost_usd: f64,
    pub transcript_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetReport {
    pub total_sessions_discovered: usize,
    pub sessions_analyzed: usize,
    pub skipped_sessions: usize,
    pub elapsed_ms: f64,
    pub harnesses_discovered: Vec<String>,
    pub harnesses_missing: Vec<String>,
    pub conditions: ConditionDistribution,
    pub avg_rot_index: f64,
    pub max_rot_index: f64,
    pub max_rot_session_id: Option<String>,
    pub loop_lock_sessions: usize,
    pub total_turns: usize,
    pub total_tool_calls: usize,
    pub failed_tool_calls: usize,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub total_estimated_cost_usd: f64,
    pub harness_summaries: Vec<HarnessFleetSummary>,
    pub model_tier_mix: Vec<ModelTierSummary>,
    pub top_spend_sessions: Vec<FleetSessionHighlight>,
    pub highest_rot_sessions: Vec<FleetSessionHighlight>,
}

/// Compact per-session record kept in memory after streaming parse + triage.
struct SessionFleetEntry {
    session_id: String,
    agent_harness: String,
    model_id: String,
    condition: WellnessTier,
    rot_index: f64,
    loop_lock_detected: bool,
    total_turns: usize,
    total_tool_calls: usize,
    failed_tool_calls: usize,
    api_input_tokens: u64,
    api_cache_read_tokens: u64,
    api_output_tokens: u64,
    estimated_cost_usd: f64,
    transcript_path: String,
}

impl SessionFleetEntry {
    fn to_highlight(&self) -> FleetSessionHighlight {
        FleetSessionHighlight {
            session_id: self.session_id.clone(),
            agent_harness: self.agent_harness.clone(),
            model_id: self.model_id.clone(),
            condition: self.condition,
            rot_index: self.rot_index,
            loop_lock_detected: self.loop_lock_detected,
            api_input_tokens: self.api_input_tokens,
            api_cache_read_tokens: self.api_cache_read_tokens,
            api_output_tokens: self.api_output_tokens,
            estimated_cost_usd: self.estimated_cost_usd,
            transcript_path: self.transcript_path.clone(),
        }
    }
}

#[derive(Default)]
struct HarnessAccumulator {
    sessions: usize,
    rot_sum: f64,
    max_rot_index: f64,
    loop_lock_sessions: usize,
    total_turns: usize,
    total_tool_calls: usize,
    failed_tool_calls: usize,
    api_input_tokens: u64,
    api_cache_read_tokens: u64,
    api_output_tokens: u64,
    estimated_cost_usd: f64,
    conditions: ConditionDistribution,
}

impl HarnessAccumulator {
    fn add(&mut self, entry: &SessionFleetEntry) {
        self.sessions += 1;
        self.rot_sum += entry.rot_index;
        if entry.rot_index > self.max_rot_index {
            self.max_rot_index = entry.rot_index;
        }
        if entry.loop_lock_detected {
            self.loop_lock_sessions += 1;
        }
        self.total_turns += entry.total_turns;
        self.total_tool_calls += entry.total_tool_calls;
        self.failed_tool_calls += entry.failed_tool_calls;
        self.api_input_tokens += entry.api_input_tokens;
        self.api_cache_read_tokens += entry.api_cache_read_tokens;
        self.api_output_tokens += entry.api_output_tokens;
        self.estimated_cost_usd += entry.estimated_cost_usd;
        self.conditions.record(entry.condition);
    }

    fn into_summary(self, agent_harness: String) -> HarnessFleetSummary {
        let avg_rot_index = if self.sessions > 0 {
            self.rot_sum / self.sessions as f64
        } else {
            0.0
        };
        HarnessFleetSummary {
            agent_harness,
            sessions: self.sessions,
            avg_rot_index,
            max_rot_index: self.max_rot_index,
            loop_lock_sessions: self.loop_lock_sessions,
            total_turns: self.total_turns,
            total_tool_calls: self.total_tool_calls,
            failed_tool_calls: self.failed_tool_calls,
            api_input_tokens: self.api_input_tokens,
            api_cache_read_tokens: self.api_cache_read_tokens,
            api_output_tokens: self.api_output_tokens,
            estimated_cost_usd: self.estimated_cost_usd,
            conditions: self.conditions,
        }
    }
}

#[derive(Default)]
struct TierAccumulator {
    sessions: usize,
    api_input_tokens: u64,
    api_cache_read_tokens: u64,
    api_output_tokens: u64,
    estimated_cost_usd: f64,
}

impl TierAccumulator {
    fn add(&mut self, entry: &SessionFleetEntry) {
        self.sessions += 1;
        self.api_input_tokens += entry.api_input_tokens;
        self.api_cache_read_tokens += entry.api_cache_read_tokens;
        self.api_output_tokens += entry.api_output_tokens;
        self.estimated_cost_usd += entry.estimated_cost_usd;
    }
}

fn process_candidate(candidate: &SessionCandidate) -> Option<SessionFleetEntry> {
    let metrics = parser::parse_transcript(&candidate.path).ok()?;
    let mut receipt = triage::calculate_triage(&candidate.path, metrics);
    if !candidate.agent_type.is_empty() {
        receipt.vitals.agent_harness = candidate.agent_type.clone();
    }
    Some(SessionFleetEntry {
        session_id: receipt.session_id,
        agent_harness: receipt.vitals.agent_harness,
        model_id: receipt.vitals.model_id,
        condition: receipt.condition,
        rot_index: receipt.degradation_score,
        loop_lock_detected: receipt.loop_lock_detected,
        total_turns: receipt.vitals.total_turns,
        total_tool_calls: receipt.vitals.total_tool_calls,
        failed_tool_calls: receipt.vitals.failed_tool_calls,
        api_input_tokens: receipt.vitals.api_input_tokens,
        api_cache_read_tokens: receipt.vitals.api_cache_read_tokens,
        api_output_tokens: receipt.vitals.api_output_tokens,
        estimated_cost_usd: receipt.vitals.estimated_session_cost_usd,
        transcript_path: receipt.transcript_path,
    })
}

/// Analyzes up to `max_sessions` candidate transcripts and aggregates machine-wide vitals and FinOps spend.
pub fn analyze_candidates(candidates: &[SessionCandidate], max_sessions: usize) -> FleetReport {
    let start_time = Instant::now();
    let total_sessions_discovered = candidates.len();
    let limit = total_sessions_discovered.min(max_sessions);
    let slice = &candidates[..limit];

    let mut entries = Vec::with_capacity(limit);
    let mut skipped_sessions = 0usize;

    if limit <= 4 {
        for candidate in slice {
            match process_candidate(candidate) {
                Some(entry) => entries.push(entry),
                None => skipped_sessions += 1,
            }
        }
    } else {
        let num_workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(4)
            .min(limit);
        let next_idx = AtomicUsize::new(0);

        let worker_results: Vec<(Vec<SessionFleetEntry>, usize)> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(num_workers);
            for _ in 0..num_workers {
                handles.push(scope.spawn(|| {
                    let mut local_entries = Vec::new();
                    let mut local_skipped = 0usize;
                    loop {
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        if idx >= limit {
                            break;
                        }
                        match process_candidate(&slice[idx]) {
                            Some(entry) => local_entries.push(entry),
                            None => local_skipped += 1,
                        }
                    }
                    (local_entries, local_skipped)
                }));
            }

            let mut collected = Vec::with_capacity(num_workers);
            for handle in handles {
                if let Ok(result) = handle.join() {
                    collected.push(result);
                }
            }
            collected
        });

        for (local_entries, local_skipped) in worker_results {
            entries.extend(local_entries);
            skipped_sessions += local_skipped;
        }
    }

    let sessions_analyzed = entries.len();
    let mut conditions = ConditionDistribution::default();
    let mut rot_sum = 0.0f64;
    let mut max_rot_index = 0.0f64;
    let mut max_rot_session_id: Option<String> = None;
    let mut loop_lock_sessions = 0usize;
    let mut total_turns = 0usize;
    let mut total_tool_calls = 0usize;
    let mut failed_tool_calls = 0usize;
    let mut api_input_tokens = 0u64;
    let mut api_cache_read_tokens = 0u64;
    let mut api_output_tokens = 0u64;
    let mut total_estimated_cost_usd = 0.0f64;

    let mut per_harness: HashMap<String, HarnessAccumulator> = HashMap::new();
    let mut per_tier: BTreeMap<ModelTier, TierAccumulator> = BTreeMap::new();

    for entry in &entries {
        conditions.record(entry.condition);
        rot_sum += entry.rot_index;
        if max_rot_session_id.is_none()
            || entry.rot_index > max_rot_index
            || (entry.rot_index == max_rot_index
                && max_rot_session_id
                    .as_ref()
                    .is_some_and(|cur| entry.session_id < *cur))
        {
            max_rot_index = entry.rot_index;
            max_rot_session_id = Some(entry.session_id.clone());
        }
        if entry.loop_lock_detected {
            loop_lock_sessions += 1;
        }
        total_turns += entry.total_turns;
        total_tool_calls += entry.total_tool_calls;
        failed_tool_calls += entry.failed_tool_calls;
        api_input_tokens += entry.api_input_tokens;
        api_cache_read_tokens += entry.api_cache_read_tokens;
        api_output_tokens += entry.api_output_tokens;
        total_estimated_cost_usd += entry.estimated_cost_usd;

        per_harness
            .entry(entry.agent_harness.clone())
            .or_default()
            .add(entry);

        let tier = triage::classify_model_tier(&entry.model_id);
        per_tier.entry(tier).or_default().add(entry);
    }

    let avg_rot_index = if sessions_analyzed > 0 {
        rot_sum / sessions_analyzed as f64
    } else {
        0.0
    };

    let mut harnesses_discovered = Vec::new();
    let mut harnesses_missing = Vec::new();
    let mut harness_summaries = Vec::new();

    for &harness in &doctor::SUPPORTED_HARNESSES {
        if let Some(acc) = per_harness.remove(harness) {
            harnesses_discovered.push(harness.to_string());
            harness_summaries.push(acc.into_summary(harness.to_string()));
        } else {
            harnesses_missing.push(harness.to_string());
        }
    }

    let mut extra_harnesses: Vec<(String, HarnessAccumulator)> = per_harness.into_iter().collect();
    extra_harnesses.sort_by(|a, b| a.0.cmp(&b.0));
    for (harness, acc) in extra_harnesses {
        harnesses_discovered.push(harness.clone());
        harness_summaries.push(acc.into_summary(harness));
    }

    let model_tier_mix = per_tier
        .into_iter()
        .filter(|(_, acc)| acc.sessions > 0)
        .map(|(tier, acc)| ModelTierSummary {
            tier: tier.label().to_string(),
            sessions: acc.sessions,
            api_input_tokens: acc.api_input_tokens,
            api_cache_read_tokens: acc.api_cache_read_tokens,
            api_output_tokens: acc.api_output_tokens,
            estimated_cost_usd: acc.estimated_cost_usd,
        })
        .collect();

    let mut top_spend_indices: Vec<usize> = (0..entries.len()).collect();
    top_spend_indices.sort_by(|&a, &b| {
        entries[b]
            .estimated_cost_usd
            .total_cmp(&entries[a].estimated_cost_usd)
            .then_with(|| entries[a].session_id.cmp(&entries[b].session_id))
    });
    let top_spend_sessions = top_spend_indices
        .into_iter()
        .take(TOP_HIGHLIGHTS_LIMIT)
        .map(|idx| entries[idx].to_highlight())
        .collect();

    let mut highest_rot_indices: Vec<usize> = (0..entries.len()).collect();
    highest_rot_indices.sort_by(|&a, &b| {
        entries[b]
            .rot_index
            .total_cmp(&entries[a].rot_index)
            .then_with(|| entries[a].session_id.cmp(&entries[b].session_id))
    });
    let highest_rot_sessions = highest_rot_indices
        .into_iter()
        .take(TOP_HIGHLIGHTS_LIMIT)
        .map(|idx| entries[idx].to_highlight())
        .collect();

    let elapsed_ms = start_time.elapsed().as_secs_f64() * 1000.0;

    FleetReport {
        total_sessions_discovered,
        sessions_analyzed,
        skipped_sessions,
        elapsed_ms,
        harnesses_discovered,
        harnesses_missing,
        conditions,
        avg_rot_index,
        max_rot_index,
        max_rot_session_id,
        loop_lock_sessions,
        total_turns,
        total_tool_calls,
        failed_tool_calls,
        api_input_tokens,
        api_cache_read_tokens,
        api_output_tokens,
        total_estimated_cost_usd,
        harness_summaries,
        model_tier_mix,
        top_spend_sessions,
        highest_rot_sessions,
    }
}

/// Discovers transcripts across all supported local harnesses and aggregates fleet vitals and FinOps spend.
pub fn analyze_discovered_transcripts() -> FleetReport {
    let candidates = discovery::discover_recent_transcripts();
    analyze_candidates(&candidates, DEFAULT_MAX_FLEET_SESSIONS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::SystemTime;
    use tempfile::TempDir;

    fn write_fixture(path: &PathBuf, lines: &[&str]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut f = std::fs::File::create(path).unwrap();
        for line in lines {
            writeln!(f, "{line}").unwrap();
        }
    }

    fn candidate(path: PathBuf, agent_type: &str) -> SessionCandidate {
        let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        SessionCandidate {
            path,
            modified: SystemTime::UNIX_EPOCH,
            agent_type: agent_type.to_string(),
            size_bytes,
        }
    }

    #[test]
    fn aggregates_multi_harness_fleet_vitals_and_finops() {
        let dir = TempDir::new().unwrap();

        // 1. Antigravity (gemini-2.5-pro -> Carbon / Pro)
        let ag_path = dir
            .path()
            .join("ag-1/.system_generated/logs/transcript.jsonl");
        write_fixture(
            &ag_path,
            &[
                r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","content":"Audit auth"}"#,
                r#"{"source":"MODEL","type":"PLANNER_RESPONSE","model":"gemini-2.5-pro","input_tokens":1000000,"output_tokens":100000,"tool_calls":[{"name":"read_file","args":{"Path":"src/auth.rs"}}]}"#,
            ],
        );

        // 2. Claude Code (claude-3-5-sonnet -> Sonnet / Argon / 4o, with loop lock)
        let cc_path = dir.path().join("cc-1.jsonl");
        write_fixture(
            &cc_path,
            &[
                r#"{"type":"user","message":{"role":"user","content":"Fix tests"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","model":"claude-3-5-sonnet","usage":{"input_tokens":500000,"cache_read_input_tokens":1000000,"output_tokens":200000},"content":[{"type":"tool_use","id":"1","name":"Bash","input":{"command":"cargo test"}},{"type":"tool_use","id":"2","name":"Bash","input":{"command":"cargo test"}},{"type":"tool_use","id":"3","name":"Bash","input":{"command":"cargo test"}}]}}"#,
            ],
        );

        // 3. Codex CLI (gpt-4o-mini -> Flash / Haiku / Mini)
        let codex_path = dir.path().join("codex-1.jsonl");
        write_fixture(
            &codex_path,
            &[
                r#"{"type":"message","role":"user","content":"Check logs"}"#,
                r#"{"type":"message","role":"assistant","model":"gpt-4o-mini","usage":{"input_tokens":1000000,"output_tokens":1000000},"content":"Done"}"#,
            ],
        );

        // 4. Cursor (claude-3-opus -> Opus / o1)
        let cursor_path = dir.path().join("cursor-1.jsonl");
        write_fixture(
            &cursor_path,
            &[
                r#"{"role":"user","content":"Refactor"}"#,
                r#"{"role":"assistant","model":"claude-3-opus","usage":{"input_tokens":100000,"output_tokens":100000},"content":"Updated"}"#,
            ],
        );

        // 5. Windsurf (unspecified -> Unspecified (Default))
        let windsurf_path = dir.path().join("windsurf-1.jsonl");
        write_fixture(
            &windsurf_path,
            &[
                r#"{"role":"user","content":"Status"}"#,
                r#"{"role":"assistant","content":"All green"}"#,
            ],
        );

        // 6. Cline (gemini-2.5-flash -> Flash / Haiku / Mini)
        let cline_path = dir.path().join("cline-1.jsonl");
        write_fixture(
            &cline_path,
            &[
                r#"{"role":"user","content":"Lint"}"#,
                r#"{"role":"assistant","model":"gemini-2.5-flash","usage":{"input_tokens":500000,"output_tokens":100000},"content":"Clean"}"#,
            ],
        );

        // 7. Antigravity IDE (gemini-2.5-pro -> Carbon / Pro)
        let ag_ide_path = dir
            .path()
            .join("ag-ide-1/.system_generated/logs/transcript.jsonl");
        write_fixture(
            &ag_ide_path,
            &[
                r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","content":"Build"}"#,
                r#"{"source":"MODEL","type":"PLANNER_RESPONSE","model":"gemini-2.5-pro","input_tokens":200000,"output_tokens":50000}"#,
            ],
        );

        let candidates = vec![
            candidate(ag_path, "Antigravity"),
            candidate(cc_path, "Claude Code"),
            candidate(codex_path, "Codex CLI"),
            candidate(cursor_path, "Cursor"),
            candidate(windsurf_path, "Windsurf"),
            candidate(cline_path, "Cline"),
            candidate(ag_ide_path, "Antigravity IDE"),
        ];

        let report = analyze_candidates(&candidates, DEFAULT_MAX_FLEET_SESSIONS);

        assert_eq!(report.total_sessions_discovered, 7);
        assert_eq!(report.sessions_analyzed, 7);
        assert_eq!(report.skipped_sessions, 0);
        assert_eq!(report.harnesses_discovered.len(), 7);
        assert!(report.harnesses_missing.is_empty());
        assert_eq!(report.loop_lock_sessions, 1);
        assert_eq!(report.max_rot_session_id.as_deref(), Some("cc-1"));
        assert!(report.avg_rot_index > 0.0);
        assert!(report.max_rot_index >= report.avg_rot_index);

        let total_conditions = report.conditions.elite
            + report.conditions.fit
            + report.conditions.fair
            + report.conditions.fatigued;
        assert_eq!(total_conditions, 7);
        assert!(report.conditions.fit >= 1);
        assert!(report.conditions.elite >= 1);

        // Verify cumulative tokens across all 7 sessions:
        // input: 1_000_000 + 500_000 + 1_000_000 + 100_000 + 0 + 500_000 + 200_000 = 3_300_000
        // cache_read: 1_000_000
        // output: 100_000 + 200_000 + 1_000_000 + 100_000 + 0 + 100_000 + 50_000 = 1_550_000
        assert_eq!(report.api_input_tokens, 3_300_000);
        assert_eq!(report.api_cache_read_tokens, 1_000_000);
        assert_eq!(report.api_output_tokens, 1_550_000);

        // Expected USD:
        // ag-1 (Carbon/Pro): 1M*2.50 + 0.1M*15 = 4.00
        // cc-1 (Sonnet): 0.5M*3.00 + 1M*0.30 + 0.2M*15.00 = 1.50 + 0.30 + 3.00 = 4.80
        // codex-1 (FlashMini): 1M*0.30 + 1M*2.50 = 2.80
        // cursor-1 (Opus): 0.1M*15.00 + 0.1M*75.00 = 1.50 + 7.50 = 9.00
        // windsurf-1 (Unspecified): 0.0
        // cline-1 (FlashMini): 0.5M*0.30 + 0.1M*2.50 = 0.15 + 0.25 = 0.40
        // ag-ide-1 (Carbon/Pro): 0.2M*2.50 + 0.05M*15.00 = 0.50 + 0.75 = 1.25
        // Total = 22.25
        assert!((report.total_estimated_cost_usd - 22.25).abs() < 1e-6);

        // Verify deterministic model_tier_mix ordering:
        // FlashMini, SonnetArgon, CarbonPro, OpusO1, Unspecified
        let tier_names: Vec<&str> = report
            .model_tier_mix
            .iter()
            .map(|t| t.tier.as_str())
            .collect();
        assert_eq!(
            tier_names,
            vec![
                "Flash / Haiku / Mini",
                "Sonnet / Argon / 4o",
                "Carbon / Pro",
                "Opus / o1",
                "Unspecified (Default)",
            ]
        );
        assert_eq!(report.model_tier_mix[0].sessions, 2);
        assert_eq!(report.model_tier_mix[2].sessions, 2);

        // Verify top_spend_sessions capped at 5 and sorted descending
        assert_eq!(report.top_spend_sessions.len(), 5);
        assert_eq!(report.top_spend_sessions[0].session_id, "cursor-1");
        assert_eq!(report.top_spend_sessions[1].session_id, "cc-1");
        assert_eq!(report.top_spend_sessions[2].session_id, "ag-1");

        // Verify highest_rot_sessions capped at 5 and sorted descending
        assert_eq!(report.highest_rot_sessions.len(), 5);
        assert_eq!(report.highest_rot_sessions[0].session_id, "cc-1");
    }

    #[test]
    fn handles_unreadable_candidates_and_max_sessions_cap() {
        let dir = TempDir::new().unwrap();
        let valid_1 = dir.path().join("valid-1.jsonl");
        let valid_2 = dir.path().join("valid-2.jsonl");
        let valid_3 = dir.path().join("valid-3.jsonl");
        let missing = dir.path().join("does-not-exist.jsonl");

        for p in [&valid_1, &valid_2, &valid_3] {
            write_fixture(p, &[r#"{"role":"user","content":"hi"}"#]);
        }

        let candidates = vec![
            candidate(missing, "Claude Code"),
            candidate(valid_1.clone(), "Antigravity"),
            candidate(valid_2.clone(), "Cursor"),
            candidate(valid_3.clone(), "Codex CLI"),
        ];

        // Cap at 3 of 4 candidates (1 missing + 2 valid)
        let capped = analyze_candidates(&candidates, 3);
        assert_eq!(capped.total_sessions_discovered, 4);
        assert_eq!(capped.sessions_analyzed, 2);
        assert_eq!(capped.skipped_sessions, 1);

        // Also test parallel path (limit > 4) with missing candidates
        let missing_2 = dir.path().join("missing-2.jsonl");
        let many_candidates = vec![
            candidate(missing_2.clone(), "Claude Code"),
            candidate(valid_1, "Antigravity"),
            candidate(valid_2, "Cursor"),
            candidate(valid_3, "Codex CLI"),
            candidate(missing_2, "Windsurf"),
            candidate(dir.path().join("missing-3.jsonl"), "Cline"),
        ];
        let parallel_report = analyze_candidates(&many_candidates, 10);
        assert_eq!(parallel_report.total_sessions_discovered, 6);
        assert_eq!(parallel_report.sessions_analyzed, 3);
        assert_eq!(parallel_report.skipped_sessions, 3);
    }

    #[test]
    fn empty_candidates_returns_zeroed_report_with_all_harnesses_missing() {
        let report = analyze_candidates(&[], DEFAULT_MAX_FLEET_SESSIONS);
        assert_eq!(report.total_sessions_discovered, 0);
        assert_eq!(report.sessions_analyzed, 0);
        assert_eq!(report.skipped_sessions, 0);
        assert!(report.harnesses_discovered.is_empty());
        assert_eq!(report.harnesses_missing.len(), 7);
        assert_eq!(report.conditions, ConditionDistribution::default());
        assert_eq!(report.avg_rot_index, 0.0);
        assert_eq!(report.max_rot_index, 0.0);
        assert_eq!(report.max_rot_session_id, None);
        assert_eq!(report.loop_lock_sessions, 0);
        assert_eq!(report.total_estimated_cost_usd, 0.0);
        assert!(report.harness_summaries.is_empty());
        assert!(report.model_tier_mix.is_empty());
        assert!(report.top_spend_sessions.is_empty());
        assert!(report.highest_rot_sessions.is_empty());
    }
}
