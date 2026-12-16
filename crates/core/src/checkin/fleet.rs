use crate::checkin::discovery::{self, SessionCandidate};
use crate::checkin::doctor;
use crate::checkin::parser;
use crate::checkin::triage::{self, ModelTier};
use crate::checkin::WellnessTier;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

pub const DEFAULT_MAX_FLEET_SESSIONS: usize = 500;
const TOP_HIGHLIGHTS_LIMIT: usize = 5;
const MAX_PARENT_ROLLUPS: usize = 10;
const MAX_ROLLUP_CHILDREN: usize = 16;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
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
pub struct SubagentChildSummary {
    pub session_id: String,
    pub agent_harness: String,
    pub model_id: String,
    pub condition: WellnessTier,
    pub rot_index: f64,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentSubagentRollup {
    pub parent_session_id: String,
    pub agent_harness: String,
    pub parent_model_id: String,
    pub parent_cost_usd: f64,
    pub subagent_count: usize,
    pub subagent_cost_usd: f64,
    pub combined_cost_usd: f64,
    pub subagent_api_input_tokens: u64,
    pub subagent_api_cache_read_tokens: u64,
    pub subagent_api_output_tokens: u64,
    pub children: Vec<SubagentChildSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubagentRollupSummary {
    pub parent_sessions_with_subagents: usize,
    pub total_subagent_sessions: usize,
    pub orphan_subagent_sessions: usize,
    pub subagent_api_input_tokens: u64,
    pub subagent_api_cache_read_tokens: u64,
    pub subagent_api_output_tokens: u64,
    pub subagent_estimated_cost_usd: f64,
    pub parent_rollups: Vec<ParentSubagentRollup>,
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
    pub subagent_rollup: SubagentRollupSummary,
}

/// Compact per-session record kept in memory after streaming parse + triage.
struct SessionFleetEntry {
    session_id: String,
    agent_harness: String,
    model_id: String,
    parent_session_id: Option<String>,
    child_session_ids: Vec<String>,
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
            parent_session_id: self.parent_session_id.clone(),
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

    fn to_subagent_child_summary(&self) -> SubagentChildSummary {
        SubagentChildSummary {
            session_id: self.session_id.clone(),
            agent_harness: self.agent_harness.clone(),
            model_id: self.model_id.clone(),
            condition: self.condition,
            rot_index: self.rot_index,
            api_input_tokens: self.api_input_tokens,
            api_cache_read_tokens: self.api_cache_read_tokens,
            api_output_tokens: self.api_output_tokens,
            estimated_cost_usd: self.estimated_cost_usd,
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
        parent_session_id: receipt.parent_session_id,
        child_session_ids: receipt.child_session_ids,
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

fn build_subagent_rollup(entries: &[SessionFleetEntry]) -> SubagentRollupSummary {
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(entries.len());
    for (idx, entry) in entries.iter().enumerate() {
        id_to_idx.entry(entry.session_id.as_str()).or_insert(idx);
    }

    let mut parent_to_children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut linked_children: HashSet<usize> = HashSet::new();

    // 1. Attribute children referenced in a parent's `child_session_ids` (authoritative spawn link)
    for (parent_idx, entry) in entries.iter().enumerate() {
        for cid in &entry.child_session_ids {
            if cid != &entry.session_id {
                if let Some(&child_idx) = id_to_idx.get(cid.as_str()) {
                    if child_idx != parent_idx && !linked_children.contains(&child_idx) {
                        let list = parent_to_children.entry(parent_idx).or_default();
                        if !list.contains(&child_idx) {
                            list.push(child_idx);
                        }
                        linked_children.insert(child_idx);
                    }
                }
            }
        }
    }

    // 2. Attribute children that declare `parent_session_id` (unless inverted or already linked)
    for (child_idx, entry) in entries.iter().enumerate() {
        if linked_children.contains(&child_idx) {
            continue;
        }
        if let Some(ref pid) = entry.parent_session_id {
            if pid != &entry.session_id {
                if let Some(&parent_idx) = id_to_idx.get(pid.as_str()) {
                    let would_invert = parent_to_children
                        .get(&child_idx)
                        .is_some_and(|children| children.contains(&parent_idx));
                    if parent_idx != child_idx && !would_invert {
                        let list = parent_to_children.entry(parent_idx).or_default();
                        if !list.contains(&child_idx) {
                            list.push(child_idx);
                        }
                        linked_children.insert(child_idx);
                    }
                }
            }
        }
    }

    // 3. Identify orphan subagents (parent_session_id present, parent not in analyzed entries)
    let mut orphan_indices = Vec::new();
    for (idx, entry) in entries.iter().enumerate() {
        if !linked_children.contains(&idx)
            && entry
                .parent_session_id
                .as_deref()
                .is_some_and(|p| p != entry.session_id && !id_to_idx.contains_key(p))
        {
            orphan_indices.push(idx);
        }
    }

    let mut subagent_api_input_tokens = 0u64;
    let mut subagent_api_cache_read_tokens = 0u64;
    let mut subagent_api_output_tokens = 0u64;
    let mut subagent_estimated_cost_usd = 0.0f64;

    for &idx in linked_children.iter().chain(orphan_indices.iter()) {
        let entry = &entries[idx];
        subagent_api_input_tokens += entry.api_input_tokens;
        subagent_api_cache_read_tokens += entry.api_cache_read_tokens;
        subagent_api_output_tokens += entry.api_output_tokens;
        subagent_estimated_cost_usd += entry.estimated_cost_usd;
    }

    let parent_sessions_with_subagents = parent_to_children.len();
    let total_subagent_sessions = linked_children.len() + orphan_indices.len();
    let orphan_subagent_sessions = orphan_indices.len();

    let mut parent_rollups = Vec::with_capacity(parent_to_children.len());
    for (parent_idx, mut child_indices) in parent_to_children {
        child_indices.sort_by(|&a, &b| {
            entries[b]
                .estimated_cost_usd
                .total_cmp(&entries[a].estimated_cost_usd)
                .then_with(|| entries[a].session_id.cmp(&entries[b].session_id))
        });

        let mut sub_in = 0u64;
        let mut sub_cache = 0u64;
        let mut sub_out = 0u64;
        let mut sub_cost = 0.0f64;
        for &cidx in &child_indices {
            let child = &entries[cidx];
            sub_in += child.api_input_tokens;
            sub_cache += child.api_cache_read_tokens;
            sub_out += child.api_output_tokens;
            sub_cost += child.estimated_cost_usd;
        }

        let parent = &entries[parent_idx];
        let children: Vec<SubagentChildSummary> = child_indices
            .iter()
            .take(MAX_ROLLUP_CHILDREN)
            .map(|&cidx| entries[cidx].to_subagent_child_summary())
            .collect();

        parent_rollups.push(ParentSubagentRollup {
            parent_session_id: parent.session_id.clone(),
            agent_harness: parent.agent_harness.clone(),
            parent_model_id: parent.model_id.clone(),
            parent_cost_usd: parent.estimated_cost_usd,
            subagent_count: child_indices.len(),
            subagent_cost_usd: sub_cost,
            combined_cost_usd: parent.estimated_cost_usd + sub_cost,
            subagent_api_input_tokens: sub_in,
            subagent_api_cache_read_tokens: sub_cache,
            subagent_api_output_tokens: sub_out,
            children,
        });
    }

    parent_rollups.sort_by(|a, b| {
        b.combined_cost_usd
            .total_cmp(&a.combined_cost_usd)
            .then_with(|| a.parent_session_id.cmp(&b.parent_session_id))
    });
    parent_rollups.truncate(MAX_PARENT_ROLLUPS);

    SubagentRollupSummary {
        parent_sessions_with_subagents,
        total_subagent_sessions,
        orphan_subagent_sessions,
        subagent_api_input_tokens,
        subagent_api_cache_read_tokens,
        subagent_api_output_tokens,
        subagent_estimated_cost_usd,
        parent_rollups,
    }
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

    let subagent_rollup = build_subagent_rollup(&entries);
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
        subagent_rollup,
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

        // 8. Gemini CLI (gemini-2.5-flash -> Flash / Haiku / Mini)
        let gem_path = dir.path().join("gem-1.jsonl");
        write_fixture(
            &gem_path,
            &[
                r#"{"type":"user","displayContent":"Summarize"}"#,
                r#"{"type":"gemini","model":"gemini-2.5-flash","content":"Summary","tokens":{"input":100000,"output":20000,"cached":100000}}"#,
            ],
        );

        // 9. Zed AI (claude-3-5-sonnet -> Sonnet / Argon / 4o)
        let zed_path = dir.path().join("zed-1.json");
        std::fs::write(
            &zed_path,
            r#"{"id":"zed-1","model":{"model":"claude-3-5-sonnet"},"messages":[{"role":"user","segments":[{"type":"text","text":"Check"}]},{"role":"assistant","segments":[{"type":"text","text":"Ok"}],"usage":{"input_tokens":100000,"output_tokens":10000}}]}"#,
        )
        .unwrap();

        // 10. OpenCode (gpt-4o-mini -> Flash / Haiku / Mini)
        let oc_path = dir.path().join("oc-1.json");
        std::fs::write(
            &oc_path,
            r#"{"id":"oc-1","modelID":"gpt-4o-mini","tokens":{"input":100000,"output":10000,"cache":{"read":100000}},"messages":[{"role":"user","content":"Go"},{"role":"assistant","content":"Done"}]}"#,
        )
        .unwrap();

        let candidates = vec![
            candidate(ag_path, "Antigravity"),
            candidate(cc_path, "Claude Code"),
            candidate(codex_path, "Codex CLI"),
            candidate(cursor_path, "Cursor"),
            candidate(windsurf_path, "Windsurf"),
            candidate(cline_path, "Cline"),
            candidate(ag_ide_path, "Antigravity IDE"),
            candidate(gem_path, "Gemini CLI"),
            candidate(zed_path, "Zed AI"),
            candidate(oc_path, "OpenCode"),
        ];

        let report = analyze_candidates(&candidates, DEFAULT_MAX_FLEET_SESSIONS);

        assert_eq!(report.total_sessions_discovered, 10);
        assert_eq!(report.sessions_analyzed, 10);
        assert_eq!(report.skipped_sessions, 0);
        assert_eq!(report.harnesses_discovered.len(), 10);
        assert!(report.harnesses_missing.is_empty());
        assert_eq!(report.loop_lock_sessions, 1);
        assert_eq!(report.max_rot_session_id.as_deref(), Some("cc-1"));
        assert!(report.avg_rot_index > 0.0);
        assert!(report.max_rot_index >= report.avg_rot_index);

        let total_conditions = report.conditions.elite
            + report.conditions.fit
            + report.conditions.fair
            + report.conditions.fatigued;
        assert_eq!(total_conditions, 10);
        assert!(report.conditions.fit >= 1);
        assert!(report.conditions.elite >= 1);

        // Verify cumulative tokens across all 10 sessions:
        // input: 3_300_000 + 100_000 + 100_000 + 100_000 = 3_600_000
        // cache_read: 1_000_000 + 100_000 + 0 + 100_000 = 1_200_000
        // output: 1_550_000 + 20_000 + 10_000 + 10_000 = 1_590_000
        assert_eq!(report.api_input_tokens, 3_600_000);
        assert_eq!(report.api_cache_read_tokens, 1_200_000);
        assert_eq!(report.api_output_tokens, 1_590_000);

        // Expected USD:
        // previous 7 = 22.25
        // gem-1 (FlashMini): 0.1M*0.30 + 0.1M*0.03 + 0.02M*2.50 = 0.03 + 0.003 + 0.05 = 0.083
        // zed-1 (Sonnet): 0.1M*3.00 + 0.01M*15.00 = 0.30 + 0.15 = 0.45
        // oc-1 (FlashMini): 0.1M*0.30 + 0.1M*0.03 + 0.01M*2.50 = 0.03 + 0.003 + 0.025 = 0.058
        // Total = 22.25 + 0.083 + 0.45 + 0.058 = 22.841
        assert!((report.total_estimated_cost_usd - 22.841).abs() < 1e-6);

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
        assert_eq!(report.model_tier_mix[0].sessions, 4);
        assert_eq!(report.model_tier_mix[1].sessions, 2);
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
        assert_eq!(report.harnesses_missing.len(), 10);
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
        assert_eq!(report.subagent_rollup.parent_sessions_with_subagents, 0);
        assert_eq!(report.subagent_rollup.total_subagent_sessions, 0);
        assert_eq!(report.subagent_rollup.orphan_subagent_sessions, 0);
        assert!(report.subagent_rollup.parent_rollups.is_empty());
    }

    #[test]
    fn attributes_linked_and_orphan_subagents_with_dedup_and_caps() {
        let dir = TempDir::new().unwrap();

        // Parent (Antigravity): cost = $2.50 + $1.50 = $4.00; declares child-1 via GENERIC
        let parent_path = dir
            .path()
            .join("parent-ag-1/.system_generated/logs/transcript.jsonl");
        write_fixture(
            &parent_path,
            &[
                r#"{"source":"USER","type":"USER_INPUT","content":"Orchestrate"}"#,
                r#"{"source":"MODEL","type":"PLANNER_RESPONSE","model":"gemini-2.5-pro","input_tokens":1000000,"output_tokens":100000,"tool_calls":[{"name":"invoke_subagent","args":{"Role":"Worker"}}]}"#,
                r#"{"source":"MODEL","type":"GENERIC","status":"DONE","content":"Created the following subagent:\n{\"conversationId\":\"child-ag-1\"}"}"#,
            ],
        );

        // Child 1 (Antigravity): linked BOTH by parent's child_session_ids AND own <SYSTEM_MESSAGE> sender=
        // Must be deduplicated and counted only once! Cost = 1M * 0.30 = $0.30
        let child_1_path = dir
            .path()
            .join("child-ag-1/.system_generated/logs/transcript.jsonl");
        write_fixture(
            &child_1_path,
            &[
                r#"{"source":"SYSTEM","type":"USER_INPUT","content":"<SYSTEM_MESSAGE>\n[Message] sender=parent-ag-1 content=work"}"#,
                r#"{"source":"MODEL","type":"PLANNER_RESPONSE","model":"gemini-2.5-flash","input_tokens":1000000,"output_tokens":0}"#,
            ],
        );

        // Child 2 (Claude Code subagent via path): parent = parent-ag-1 via JSON parent_session_id,
        // cost = 1M * 3.00 = $3.00
        let child_2_path = dir.path().join("parent-ag-1/subagents/agent-cc-sub2.jsonl");
        write_fixture(
            &child_2_path,
            &[
                r#"{"type":"user","message":{"role":"user","content":"Help"}}"#,
                r#"{"type":"assistant","message":{"role":"assistant","model":"claude-3-5-sonnet","usage":{"input_tokens":1000000,"output_tokens":0},"content":"ok"}}"#,
            ],
        );

        // Orphan subagent (OpenCode): parentID not present in candidates, cost = 1M * 0.30 = $0.30
        let orphan_path = dir.path().join("ses_orphan_1.json");
        std::fs::write(
            &orphan_path,
            r#"{"id":"ses_orphan_1","parentID":"ses_missing_parent","modelID":"gemini-2.5-flash","tokens":{"input":1000000,"output":0},"messages":[{"role":"user","content":"hi"}]}"#,
        )
        .unwrap();

        let candidates = vec![
            candidate(parent_path, "Antigravity"),
            candidate(child_1_path, "Antigravity"),
            candidate(child_2_path, "Claude Code"),
            candidate(orphan_path, "OpenCode"),
        ];

        let report = analyze_candidates(&candidates, DEFAULT_MAX_FLEET_SESSIONS);
        let rollup = &report.subagent_rollup;

        assert_eq!(rollup.parent_sessions_with_subagents, 1);
        assert_eq!(rollup.total_subagent_sessions, 3);
        assert_eq!(rollup.orphan_subagent_sessions, 1);
        assert_eq!(rollup.subagent_api_input_tokens, 3_000_000);
        // 0.30 + 3.00 + 0.30 = 3.60
        assert!((rollup.subagent_estimated_cost_usd - 3.60).abs() < 1e-6);

        assert_eq!(rollup.parent_rollups.len(), 1);
        let pr = &rollup.parent_rollups[0];
        assert_eq!(pr.parent_session_id, "parent-ag-1");
        assert_eq!(pr.subagent_count, 2);
        assert!((pr.parent_cost_usd - 4.00).abs() < 1e-6);
        assert!((pr.subagent_cost_usd - 3.30).abs() < 1e-6);
        assert!((pr.combined_cost_usd - 7.30).abs() < 1e-6);
        assert_eq!(pr.children.len(), 2);
        // Sorted by estimated_cost_usd desc
        assert_eq!(pr.children[0].session_id, "agent-cc-sub2");
        assert_eq!(pr.children[1].session_id, "child-ag-1");
    }
}
