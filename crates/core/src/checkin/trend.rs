use crate::checkin::fleet::{self, ConditionDistribution, FleetReport};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;

pub const DEFAULT_FLEET_HISTORY_FILENAME: &str = "fleet_history.jsonl";
pub const MAX_HISTORY_SNAPSHOTS: usize = 256;
pub const MAX_HISTORY_FILE_BYTES: u64 = 1_048_576;
pub const FLEET_SNAPSHOT_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_ROLLING_WINDOW: usize = 10;

pub fn default_history_path(workspace_dir: &Path) -> PathBuf {
    workspace_dir
        .join(".agent-ooo")
        .join(DEFAULT_FLEET_HISTORY_FILENAME)
}

fn signed_delta_u64(current: u64, previous: u64) -> i64 {
    let diff = current as i128 - previous as i128;
    diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn signed_delta_usize(current: usize, previous: usize) -> i64 {
    let diff = current as i128 - previous as i128;
    diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetSnapshot {
    pub schema_version: u32,
    pub timestamp_epoch_secs: u64,
    pub total_sessions_discovered: usize,
    pub sessions_analyzed: usize,
    pub skipped_sessions: usize,
    pub avg_rot_index: f64,
    pub max_rot_index: f64,
    pub loop_lock_sessions: usize,
    pub total_turns: usize,
    pub total_tool_calls: usize,
    pub failed_tool_calls: usize,
    pub api_input_tokens: u64,
    pub api_cache_read_tokens: u64,
    pub api_output_tokens: u64,
    pub total_estimated_cost_usd: f64,
    pub conditions: ConditionDistribution,
    pub harnesses_discovered: Vec<String>,
}

impl FleetSnapshot {
    /// Captures a snapshot from `report` using the current system timestamp.
    pub fn from_report(report: &FleetReport) -> Self {
        let timestamp_epoch_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::from_report_at(report, timestamp_epoch_secs)
    }

    /// Captures a snapshot from `report` with an explicit epoch timestamp.
    pub fn from_report_at(report: &FleetReport, timestamp_epoch_secs: u64) -> Self {
        Self {
            schema_version: FLEET_SNAPSHOT_SCHEMA_VERSION,
            timestamp_epoch_secs,
            total_sessions_discovered: report.total_sessions_discovered,
            sessions_analyzed: report.sessions_analyzed,
            skipped_sessions: report.skipped_sessions,
            avg_rot_index: report.avg_rot_index,
            max_rot_index: report.max_rot_index,
            loop_lock_sessions: report.loop_lock_sessions,
            total_turns: report.total_turns,
            total_tool_calls: report.total_tool_calls,
            failed_tool_calls: report.failed_tool_calls,
            api_input_tokens: report.api_input_tokens,
            api_cache_read_tokens: report.api_cache_read_tokens,
            api_output_tokens: report.api_output_tokens,
            total_estimated_cost_usd: report.total_estimated_cost_usd,
            conditions: report.conditions.clone(),
            harnesses_discovered: report.harnesses_discovered.clone(),
        }
    }

    /// Returns total uncached tokens (input + output).
    pub fn uncached_tokens(&self) -> u64 {
        self.api_input_tokens.saturating_add(self.api_output_tokens)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetTrendDelta {
    pub previous_timestamp_epoch_secs: u64,
    pub sessions_analyzed_delta: i64,
    pub avg_rot_index_delta: f64,
    pub max_rot_index_delta: f64,
    pub loop_lock_sessions_delta: i64,
    pub fatigued_sessions_delta: i64,
    pub api_input_tokens_delta: i64,
    pub api_cache_read_tokens_delta: i64,
    pub api_output_tokens_delta: i64,
    pub total_uncached_tokens_delta: i64,
    pub total_estimated_cost_usd_delta: f64,
}

impl FleetTrendDelta {
    /// Computes signed deltas from `previous` to `current`.
    pub fn between(current: &FleetSnapshot, previous: &FleetSnapshot) -> Self {
        Self {
            previous_timestamp_epoch_secs: previous.timestamp_epoch_secs,
            sessions_analyzed_delta: signed_delta_usize(
                current.sessions_analyzed,
                previous.sessions_analyzed,
            ),
            avg_rot_index_delta: current.avg_rot_index - previous.avg_rot_index,
            max_rot_index_delta: current.max_rot_index - previous.max_rot_index,
            loop_lock_sessions_delta: signed_delta_usize(
                current.loop_lock_sessions,
                previous.loop_lock_sessions,
            ),
            fatigued_sessions_delta: signed_delta_usize(
                current.conditions.fatigued,
                previous.conditions.fatigued,
            ),
            api_input_tokens_delta: signed_delta_u64(
                current.api_input_tokens,
                previous.api_input_tokens,
            ),
            api_cache_read_tokens_delta: signed_delta_u64(
                current.api_cache_read_tokens,
                previous.api_cache_read_tokens,
            ),
            api_output_tokens_delta: signed_delta_u64(
                current.api_output_tokens,
                previous.api_output_tokens,
            ),
            total_uncached_tokens_delta: signed_delta_u64(
                current.uncached_tokens(),
                previous.uncached_tokens(),
            ),
            total_estimated_cost_usd_delta: current.total_estimated_cost_usd
                - previous.total_estimated_cost_usd,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetRollingWindow {
    pub window_size: usize,
    pub avg_rot_index: f64,
    pub max_rot_index: f64,
    pub avg_loop_lock_sessions: f64,
    pub avg_estimated_cost_usd: f64,
    pub avg_uncached_tokens: f64,
}

impl FleetRollingWindow {
    /// Computes rolling baseline metrics over the trailing `DEFAULT_ROLLING_WINDOW` snapshots.
    pub fn from_history(history: &VecDeque<FleetSnapshot>) -> Option<Self> {
        if history.is_empty() {
            return None;
        }
        let window_size = history.len().min(DEFAULT_ROLLING_WINDOW);
        let skip = history.len().saturating_sub(window_size);
        let mut rot_sum = 0.0f64;
        let mut max_rot = 0.0f64;
        let mut loop_sum = 0.0f64;
        let mut cost_sum = 0.0f64;
        let mut uncached_sum = 0.0f64;

        for (idx, snap) in history.iter().skip(skip).enumerate() {
            rot_sum += snap.avg_rot_index;
            if idx == 0 || snap.max_rot_index > max_rot {
                max_rot = snap.max_rot_index;
            }
            loop_sum += snap.loop_lock_sessions as f64;
            cost_sum += snap.total_estimated_cost_usd;
            uncached_sum += snap.uncached_tokens() as f64;
        }

        let denom = window_size as f64;
        Some(Self {
            window_size,
            avg_rot_index: rot_sum / denom,
            max_rot_index: max_rot,
            avg_loop_lock_sessions: loop_sum / denom,
            avg_estimated_cost_usd: cost_sum / denom,
            avg_uncached_tokens: uncached_sum / denom,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrendThresholds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_avg_rot: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rot_index: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rot_delta: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_loop_locks: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_loop_lock_delta: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_spend_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_spend_delta_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens_delta: Option<u64>,
}

impl TrendThresholds {
    /// Validates that all configured thresholds are finite and non-negative.
    pub fn validate(&self) -> crate::Result<()> {
        let float_checks = [
            ("max_avg_rot", self.max_avg_rot),
            ("max_rot_index", self.max_rot_index),
            ("max_rot_delta", self.max_rot_delta),
            ("max_spend_usd", self.max_spend_usd),
            ("max_spend_delta_usd", self.max_spend_delta_usd),
        ];
        for (name, val) in float_checks {
            if let Some(v) = val {
                if !v.is_finite() || v < 0.0 {
                    return Err(crate::OooError::General(format!(
                        "Invalid threshold {name}: must be a finite non-negative number"
                    )));
                }
            }
        }
        if let Some(v) = self.max_loop_lock_delta {
            if v < 0 {
                return Err(crate::OooError::General(
                    "Invalid threshold max_loop_lock_delta: must be non-negative".to_string(),
                ));
            }
        }
        Ok(())
    }

    /// Returns true if no threshold flags are configured.
    pub fn is_empty(&self) -> bool {
        self.max_avg_rot.is_none()
            && self.max_rot_index.is_none()
            && self.max_rot_delta.is_none()
            && self.max_loop_locks.is_none()
            && self.max_loop_lock_delta.is_none()
            && self.max_spend_usd.is_none()
            && self.max_spend_delta_usd.is_none()
            && self.max_tokens_delta.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendViolation {
    pub metric: String,
    pub observed: f64,
    pub threshold: f64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendGateResult {
    pub configured: bool,
    pub passed: bool,
    pub thresholds: TrendThresholds,
    pub violations: Vec<TrendViolation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetTrendReport {
    pub history_path: String,
    pub snapshot_persisted: bool,
    pub prior_snapshots_count: usize,
    pub retained_snapshots_count: usize,
    pub malformed_history_lines: usize,
    pub current: FleetSnapshot,
    pub delta_vs_previous: Option<FleetTrendDelta>,
    pub rolling_baseline: Option<FleetRollingWindow>,
    pub gate: TrendGateResult,
    pub fleet: FleetReport,
}

fn verify_parent_not_symlink(history_path: &Path) -> crate::Result<()> {
    if let Some(parent) = history_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        match std::fs::symlink_metadata(parent) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(crate::OooError::General(format!(
                        "Refusing symlinked fleet history directory: {}",
                        parent.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(crate::OooError::General(format!(
                        "Fleet history parent path is not a directory: {}",
                        parent.display()
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

/// Streams historical fleet snapshots from `history_path` with strict symlink, type, byte-size, and count caps.
pub fn load_fleet_history(history_path: &Path) -> crate::Result<(VecDeque<FleetSnapshot>, usize)> {
    verify_parent_not_symlink(history_path)?;

    match std::fs::symlink_metadata(history_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(crate::OooError::General(format!(
                    "Refusing symlinked fleet history file: {}",
                    history_path.display()
                )));
            }
            if !meta.is_file() {
                return Err(crate::OooError::General(format!(
                    "Refusing non-regular fleet history path: {}",
                    history_path.display()
                )));
            }
            if meta.len() > MAX_HISTORY_FILE_BYTES {
                return Err(crate::OooError::General(format!(
                    "Fleet history file exceeds {} byte cap ({} bytes): {}",
                    MAX_HISTORY_FILE_BYTES,
                    meta.len(),
                    history_path.display()
                )));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((VecDeque::new(), 0));
        }
        Err(err) => return Err(err.into()),
    }

    let file = File::open(history_path)?;
    let mut reader = BufReader::new(file.take(MAX_HISTORY_FILE_BYTES + 1));
    let mut snapshots = VecDeque::with_capacity(MAX_HISTORY_SNAPSHOTS.min(64));
    let mut malformed_lines = 0usize;
    let mut bytes_read = 0u64;
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        bytes_read = bytes_read.saturating_add(n as u64);
        if bytes_read > MAX_HISTORY_FILE_BYTES {
            return Err(crate::OooError::General(format!(
                "Fleet history stream exceeds {} byte cap: {}",
                MAX_HISTORY_FILE_BYTES,
                history_path.display()
            )));
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        match serde_json::from_str::<FleetSnapshot>(trimmed) {
            Ok(snapshot) => {
                if snapshots.len() >= MAX_HISTORY_SNAPSHOTS {
                    snapshots.pop_front();
                }
                snapshots.push_back(snapshot);
            }
            Err(_) => {
                malformed_lines += 1;
            }
        }
    }

    Ok((snapshots, malformed_lines))
}

/// Atomically writes up to `MAX_HISTORY_SNAPSHOTS` snapshots as JSONL to `history_path`.
pub fn persist_fleet_history(
    history_path: &Path,
    snapshots: &VecDeque<FleetSnapshot>,
) -> crate::Result<()> {
    verify_parent_not_symlink(history_path)?;

    let parent_dir = match history_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => {
            std::fs::create_dir_all(parent)?;
            verify_parent_not_symlink(history_path)?;
            parent
        }
        None => Path::new("."),
    };

    match std::fs::symlink_metadata(history_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(crate::OooError::General(format!(
                    "Refusing to overwrite symlinked fleet history file: {}",
                    history_path.display()
                )));
            }
            if !meta.is_file() {
                return Err(crate::OooError::General(format!(
                    "Refusing to overwrite non-regular fleet history path: {}",
                    history_path.display()
                )));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }

    let temp = NamedTempFile::new_in(parent_dir)?;
    let mut writer = BufWriter::new(temp);
    let skip = snapshots.len().saturating_sub(MAX_HISTORY_SNAPSHOTS);
    for snapshot in snapshots.iter().skip(skip) {
        serde_json::to_writer(&mut writer, snapshot)?;
        writer.write_all(b"\n")?;
    }
    writer.flush()?;

    let temp = writer
        .into_inner()
        .map_err(|e| crate::OooError::Io(e.into_error()))?;
    temp.as_file().sync_all()?;
    temp.persist(history_path)
        .map_err(|e| crate::OooError::Io(e.error))?;

    Ok(())
}

fn evaluate_thresholds(
    thresholds: &TrendThresholds,
    current: &FleetSnapshot,
    delta_vs_previous: Option<&FleetTrendDelta>,
) -> TrendGateResult {
    let mut violations = Vec::new();

    if let Some(limit) = thresholds.max_avg_rot {
        if current.avg_rot_index > limit {
            violations.push(TrendViolation {
                metric: "max_avg_rot".to_string(),
                observed: current.avg_rot_index,
                threshold: limit,
                message: format!(
                    "Fleet average Rot Index {:.2} exceeds max_avg_rot {:.2}",
                    current.avg_rot_index, limit
                ),
            });
        }
    }

    if let Some(limit) = thresholds.max_rot_index {
        if current.max_rot_index > limit {
            violations.push(TrendViolation {
                metric: "max_rot_index".to_string(),
                observed: current.max_rot_index,
                threshold: limit,
                message: format!(
                    "Fleet max Rot Index {:.2} exceeds max_rot_index {:.2}",
                    current.max_rot_index, limit
                ),
            });
        }
    }

    if let Some(limit) = thresholds.max_loop_locks {
        if current.loop_lock_sessions > limit {
            violations.push(TrendViolation {
                metric: "max_loop_locks".to_string(),
                observed: current.loop_lock_sessions as f64,
                threshold: limit as f64,
                message: format!(
                    "Loop-locked sessions ({}) exceed max_loop_locks ({})",
                    current.loop_lock_sessions, limit
                ),
            });
        }
    }

    if let Some(limit) = thresholds.max_spend_usd {
        if current.total_estimated_cost_usd > limit {
            violations.push(TrendViolation {
                metric: "max_spend_usd".to_string(),
                observed: current.total_estimated_cost_usd,
                threshold: limit,
                message: format!(
                    "Estimated fleet spend ${:.4} exceeds max_spend_usd ${:.4}",
                    current.total_estimated_cost_usd, limit
                ),
            });
        }
    }

    if let Some(delta) = delta_vs_previous {
        if let Some(limit) = thresholds.max_rot_delta {
            if delta.avg_rot_index_delta > limit {
                violations.push(TrendViolation {
                    metric: "max_rot_delta".to_string(),
                    observed: delta.avg_rot_index_delta,
                    threshold: limit,
                    message: format!(
                        "Fleet average Rot Index delta ({:+.2}) exceeds max_rot_delta ({:.2})",
                        delta.avg_rot_index_delta, limit
                    ),
                });
            }
        }

        if let Some(limit) = thresholds.max_loop_lock_delta {
            if delta.loop_lock_sessions_delta > limit {
                violations.push(TrendViolation {
                    metric: "max_loop_lock_delta".to_string(),
                    observed: delta.loop_lock_sessions_delta as f64,
                    threshold: limit as f64,
                    message: format!(
                        "Loop-locked sessions delta ({:+}) exceeds max_loop_lock_delta ({})",
                        delta.loop_lock_sessions_delta, limit
                    ),
                });
            }
        }

        if let Some(limit) = thresholds.max_spend_delta_usd {
            if delta.total_estimated_cost_usd_delta > limit {
                violations.push(TrendViolation {
                    metric: "max_spend_delta_usd".to_string(),
                    observed: delta.total_estimated_cost_usd_delta,
                    threshold: limit,
                    message: format!(
                        "Estimated fleet spend delta ({:+.4} USD) exceeds max_spend_delta_usd ({:.4} USD)",
                        delta.total_estimated_cost_usd_delta, limit
                    ),
                });
            }
        }

        if let Some(limit) = thresholds.max_tokens_delta {
            if (delta.total_uncached_tokens_delta as i128) > (limit as i128) {
                violations.push(TrendViolation {
                    metric: "max_tokens_delta".to_string(),
                    observed: delta.total_uncached_tokens_delta as f64,
                    threshold: limit as f64,
                    message: format!(
                        "Uncached tokens delta ({:+}) exceeds max_tokens_delta ({})",
                        delta.total_uncached_tokens_delta, limit
                    ),
                });
            }
        }
    }

    TrendGateResult {
        configured: !thresholds.is_empty(),
        passed: violations.is_empty(),
        thresholds: thresholds.clone(),
        violations,
    }
}

/// Evaluates fleet trends and regression thresholds against an existing `FleetReport` and history file.
pub fn evaluate_fleet_trend_from_report(
    report: FleetReport,
    history_path: &Path,
    save_snapshot: bool,
    thresholds: TrendThresholds,
    now_epoch_secs: Option<u64>,
) -> crate::Result<FleetTrendReport> {
    thresholds.validate()?;

    let (mut history, malformed_history_lines) = load_fleet_history(history_path)?;
    let prior_snapshots_count = history.len();

    let current = match now_epoch_secs {
        Some(ts) => FleetSnapshot::from_report_at(&report, ts),
        None => FleetSnapshot::from_report(&report),
    };

    let delta_vs_previous = history
        .back()
        .map(|prev| FleetTrendDelta::between(&current, prev));
    let rolling_baseline = FleetRollingWindow::from_history(&history);
    let gate = evaluate_thresholds(&thresholds, &current, delta_vs_previous.as_ref());

    if save_snapshot {
        while history.len() >= MAX_HISTORY_SNAPSHOTS {
            history.pop_front();
        }
        history.push_back(current.clone());
        persist_fleet_history(history_path, &history)?;
    }

    let retained_snapshots_count = history.len();

    Ok(FleetTrendReport {
        history_path: history_path.to_string_lossy().into_owned(),
        snapshot_persisted: save_snapshot,
        prior_snapshots_count,
        retained_snapshots_count,
        malformed_history_lines,
        current,
        delta_vs_previous,
        rolling_baseline,
        gate,
        fleet: report,
    })
}

/// Discovers local fleet transcripts, evaluates trends against `history_path` (or `.agent-ooo/fleet_history.jsonl`),
/// optionally persists the new snapshot, and checks regression thresholds.
pub fn run_fleet_trend(
    workspace_dir: &Path,
    history_path: Option<&Path>,
    save_snapshot: bool,
    thresholds: TrendThresholds,
) -> crate::Result<FleetTrendReport> {
    thresholds.validate()?;
    let resolved_history = match history_path {
        Some(path) => path.to_path_buf(),
        None => default_history_path(workspace_dir),
    };
    let report = fleet::analyze_discovered_transcripts();
    evaluate_fleet_trend_from_report(report, &resolved_history, save_snapshot, thresholds, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkin::fleet::SubagentRollupSummary;
    use tempfile::TempDir;

    struct SampleMetrics {
        sessions_analyzed: usize,
        avg_rot_index: f64,
        max_rot_index: f64,
        loop_lock_sessions: usize,
        fatigued: usize,
        api_input_tokens: u64,
        api_cache_read_tokens: u64,
        api_output_tokens: u64,
        total_estimated_cost_usd: f64,
    }

    fn sample_fleet_report(m: SampleMetrics) -> FleetReport {
        FleetReport {
            total_sessions_discovered: m.sessions_analyzed,
            sessions_analyzed: m.sessions_analyzed,
            skipped_sessions: 0,
            elapsed_ms: 1.5,
            harnesses_discovered: vec!["Claude Code".to_string(), "Antigravity".to_string()],
            harnesses_missing: vec![],
            conditions: ConditionDistribution {
                elite: m.sessions_analyzed.saturating_sub(m.fatigued),
                fit: 0,
                fair: 0,
                fatigued: m.fatigued,
            },
            avg_rot_index: m.avg_rot_index,
            max_rot_index: m.max_rot_index,
            max_rot_session_id: Some("sess-1".to_string()),
            loop_lock_sessions: m.loop_lock_sessions,
            total_turns: 20,
            total_tool_calls: 12,
            failed_tool_calls: 1,
            api_input_tokens: m.api_input_tokens,
            api_cache_read_tokens: m.api_cache_read_tokens,
            api_output_tokens: m.api_output_tokens,
            total_estimated_cost_usd: m.total_estimated_cost_usd,
            harness_summaries: vec![],
            model_tier_mix: vec![],
            top_spend_sessions: vec![],
            highest_rot_sessions: vec![],
            subagent_rollup: SubagentRollupSummary::default(),
        }
    }

    #[test]
    fn first_snapshot_creates_history_file_with_no_delta_or_baseline() {
        let dir = TempDir::new().unwrap();
        let history_path = default_history_path(dir.path());
        assert!(!history_path.exists());

        let report = sample_fleet_report(SampleMetrics {
            sessions_analyzed: 4,
            avg_rot_index: 2.5,
            max_rot_index: 4.0,
            loop_lock_sessions: 0,
            fatigued: 0,
            api_input_tokens: 100_000,
            api_cache_read_tokens: 50_000,
            api_output_tokens: 10_000,
            total_estimated_cost_usd: 1.25,
        });
        let trend = evaluate_fleet_trend_from_report(
            report,
            &history_path,
            true,
            TrendThresholds::default(),
            Some(1_700_000_000),
        )
        .unwrap();

        assert!(history_path.is_file());
        assert!(trend.snapshot_persisted);
        assert_eq!(trend.prior_snapshots_count, 0);
        assert_eq!(trend.retained_snapshots_count, 1);
        assert_eq!(trend.malformed_history_lines, 0);
        assert_eq!(trend.delta_vs_previous, None);
        assert_eq!(trend.rolling_baseline, None);
        assert!(!trend.gate.configured);
        assert!(trend.gate.passed);
        assert!(trend.gate.violations.is_empty());
        assert_eq!(trend.current.timestamp_epoch_secs, 1_700_000_000);
        assert_eq!(trend.current.schema_version, FLEET_SNAPSHOT_SCHEMA_VERSION);
    }

    #[test]
    fn computes_exact_delta_rolling_baseline_and_honors_no_save() {
        let dir = TempDir::new().unwrap();
        let history_path = default_history_path(dir.path());

        let r1 = sample_fleet_report(SampleMetrics {
            sessions_analyzed: 4,
            avg_rot_index: 2.0,
            max_rot_index: 3.0,
            loop_lock_sessions: 0,
            fatigued: 0,
            api_input_tokens: 100_000,
            api_cache_read_tokens: 20_000,
            api_output_tokens: 10_000,
            total_estimated_cost_usd: 1.00,
        });
        evaluate_fleet_trend_from_report(
            r1,
            &history_path,
            true,
            TrendThresholds::default(),
            Some(1000),
        )
        .unwrap();

        let r2 = sample_fleet_report(SampleMetrics {
            sessions_analyzed: 6,
            avg_rot_index: 4.0,
            max_rot_index: 7.0,
            loop_lock_sessions: 2,
            fatigued: 1,
            api_input_tokens: 300_000,
            api_cache_read_tokens: 60_000,
            api_output_tokens: 40_000,
            total_estimated_cost_usd: 3.00,
        });
        evaluate_fleet_trend_from_report(
            r2,
            &history_path,
            true,
            TrendThresholds::default(),
            Some(2000),
        )
        .unwrap();

        let before_nosave = std::fs::read_to_string(&history_path).unwrap();

        // Third evaluation with save_snapshot = false must compute deltas/baseline without mutating disk
        let r3 = sample_fleet_report(SampleMetrics {
            sessions_analyzed: 5,
            avg_rot_index: 5.5,
            max_rot_index: 8.0,
            loop_lock_sessions: 3,
            fatigued: 2,
            api_input_tokens: 400_000,
            api_cache_read_tokens: 50_000,
            api_output_tokens: 50_000,
            total_estimated_cost_usd: 4.50,
        });
        let trend = evaluate_fleet_trend_from_report(
            r3,
            &history_path,
            false,
            TrendThresholds::default(),
            Some(3000),
        )
        .unwrap();

        let after_nosave = std::fs::read_to_string(&history_path).unwrap();
        assert_eq!(before_nosave, after_nosave);
        assert!(!trend.snapshot_persisted);
        assert_eq!(trend.prior_snapshots_count, 2);
        assert_eq!(trend.retained_snapshots_count, 2);

        let delta = trend.delta_vs_previous.unwrap();
        assert_eq!(delta.previous_timestamp_epoch_secs, 2000);
        assert_eq!(delta.sessions_analyzed_delta, -1);
        assert!((delta.avg_rot_index_delta - 1.5).abs() < 1e-9);
        assert!((delta.max_rot_index_delta - 1.0).abs() < 1e-9);
        assert_eq!(delta.loop_lock_sessions_delta, 1);
        assert_eq!(delta.fatigued_sessions_delta, 1);
        assert_eq!(delta.api_input_tokens_delta, 100_000);
        assert_eq!(delta.api_cache_read_tokens_delta, -10_000);
        assert_eq!(delta.api_output_tokens_delta, 10_000);
        assert_eq!(delta.total_uncached_tokens_delta, 110_000);
        assert!((delta.total_estimated_cost_usd_delta - 1.50).abs() < 1e-9);

        let baseline = trend.rolling_baseline.unwrap();
        assert_eq!(baseline.window_size, 2);
        assert!((baseline.avg_rot_index - 3.0).abs() < 1e-9);
        assert!((baseline.max_rot_index - 7.0).abs() < 1e-9);
        assert!((baseline.avg_loop_lock_sessions - 1.0).abs() < 1e-9);
        assert!((baseline.avg_estimated_cost_usd - 2.0).abs() < 1e-9);
        // (110_000 + 340_000) / 2 = 225_000
        assert!((baseline.avg_uncached_tokens - 225_000.0).abs() < 1e-9);
    }

    #[test]
    fn enforces_bounded_fifo_eviction_at_max_history_snapshots() {
        let dir = TempDir::new().unwrap();
        let history_path = default_history_path(dir.path());

        for i in 0..(MAX_HISTORY_SNAPSHOTS + 10) {
            let report = sample_fleet_report(SampleMetrics {
                sessions_analyzed: 1,
                avg_rot_index: (i % 10) as f64,
                max_rot_index: 5.0,
                loop_lock_sessions: 0,
                fatigued: 0,
                api_input_tokens: 1000,
                api_cache_read_tokens: 0,
                api_output_tokens: 100,
                total_estimated_cost_usd: 0.1,
            });
            let trend = evaluate_fleet_trend_from_report(
                report,
                &history_path,
                true,
                TrendThresholds::default(),
                Some(10_000 + i as u64),
            )
            .unwrap();
            assert!(trend.retained_snapshots_count <= MAX_HISTORY_SNAPSHOTS);
        }

        let (loaded, malformed) = load_fleet_history(&history_path).unwrap();
        assert_eq!(malformed, 0);
        assert_eq!(loaded.len(), MAX_HISTORY_SNAPSHOTS);
        // Oldest 10 (10_000..10_010) were evicted, so front is 10_010
        assert_eq!(loaded.front().unwrap().timestamp_epoch_secs, 10_010);
        assert_eq!(
            loaded.back().unwrap().timestamp_epoch_secs,
            10_000 + (MAX_HISTORY_SNAPSHOTS as u64) + 9
        );
    }

    #[test]
    fn counts_malformed_lines_and_rejects_symlinks_and_oversized_history() {
        let dir = TempDir::new().unwrap();
        let history_path = default_history_path(dir.path());
        std::fs::create_dir_all(history_path.parent().unwrap()).unwrap();

        let valid_snap = FleetSnapshot::from_report_at(
            &sample_fleet_report(SampleMetrics {
                sessions_analyzed: 2,
                avg_rot_index: 1.5,
                max_rot_index: 2.0,
                loop_lock_sessions: 0,
                fatigued: 0,
                api_input_tokens: 1000,
                api_cache_read_tokens: 0,
                api_output_tokens: 500,
                total_estimated_cost_usd: 0.05,
            }),
            500,
        );
        let valid_line = serde_json::to_string(&valid_snap).unwrap();
        std::fs::write(
            &history_path,
            format!("not-json\n\n{valid_line}\n{{\"broken\":true}}\n"),
        )
        .unwrap();

        let (loaded, malformed) = load_fleet_history(&history_path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(malformed, 2);
        assert_eq!(loaded[0].timestamp_epoch_secs, 500);

        // Oversized > 1 MB file rejected
        let big_path = dir.path().join("oversized.jsonl");
        let big_file = File::create(&big_path).unwrap();
        big_file.set_len(MAX_HISTORY_FILE_BYTES + 1).unwrap();
        let big_err = load_fleet_history(&big_path).unwrap_err();
        assert!(big_err.to_string().contains("byte cap"));

        // Symlinked history file rejected on both load and persist
        #[cfg(unix)]
        {
            let link_path = dir.path().join("link_history.jsonl");
            std::os::unix::fs::symlink(&history_path, &link_path).unwrap();
            let link_load_err = load_fleet_history(&link_path).unwrap_err();
            assert!(link_load_err.to_string().contains("symlink"));
            let link_persist_err = persist_fleet_history(&link_path, &loaded).unwrap_err();
            assert!(link_persist_err.to_string().contains("symlink"));
        }
    }

    #[test]
    fn evaluates_all_threshold_types_and_rejects_invalid_thresholds() {
        let dir = TempDir::new().unwrap();
        let history_path = default_history_path(dir.path());

        let prev = sample_fleet_report(SampleMetrics {
            sessions_analyzed: 2,
            avg_rot_index: 2.0,
            max_rot_index: 3.0,
            loop_lock_sessions: 1,
            fatigued: 0,
            api_input_tokens: 100_000,
            api_cache_read_tokens: 0,
            api_output_tokens: 10_000,
            total_estimated_cost_usd: 1.00,
        });
        evaluate_fleet_trend_from_report(
            prev,
            &history_path,
            true,
            TrendThresholds::default(),
            Some(100),
        )
        .unwrap();

        let curr = sample_fleet_report(SampleMetrics {
            sessions_analyzed: 3,
            avg_rot_index: 5.5,
            max_rot_index: 9.0,
            loop_lock_sessions: 4,
            fatigued: 1,
            api_input_tokens: 500_000,
            api_cache_read_tokens: 0,
            api_output_tokens: 50_000,
            total_estimated_cost_usd: 5.25,
        });

        // Passing thresholds
        let pass_thresholds = TrendThresholds {
            max_avg_rot: Some(5.5),
            max_rot_index: Some(9.0),
            max_rot_delta: Some(3.5),
            max_loop_locks: Some(4),
            max_loop_lock_delta: Some(3),
            max_spend_usd: Some(5.25),
            max_spend_delta_usd: Some(4.25),
            max_tokens_delta: Some(440_000),
        };
        let pass_res = evaluate_fleet_trend_from_report(
            curr.clone(),
            &history_path,
            false,
            pass_thresholds,
            Some(200),
        )
        .unwrap();
        assert!(pass_res.gate.configured);
        assert!(pass_res.gate.passed);
        assert!(pass_res.gate.violations.is_empty());

        // Failing thresholds on all 8 dimensions
        let fail_thresholds = TrendThresholds {
            max_avg_rot: Some(5.0),
            max_rot_index: Some(8.5),
            max_rot_delta: Some(3.0),
            max_loop_locks: Some(3),
            max_loop_lock_delta: Some(2),
            max_spend_usd: Some(5.0),
            max_spend_delta_usd: Some(4.0),
            max_tokens_delta: Some(400_000),
        };
        let fail_res = evaluate_fleet_trend_from_report(
            curr,
            &history_path,
            false,
            fail_thresholds,
            Some(200),
        )
        .unwrap();
        assert!(fail_res.gate.configured);
        assert!(!fail_res.gate.passed);
        assert_eq!(fail_res.gate.violations.len(), 8);
        let metrics: Vec<&str> = fail_res
            .gate
            .violations
            .iter()
            .map(|v| v.metric.as_str())
            .collect();
        assert_eq!(
            metrics,
            vec![
                "max_avg_rot",
                "max_rot_index",
                "max_loop_locks",
                "max_spend_usd",
                "max_rot_delta",
                "max_loop_lock_delta",
                "max_spend_delta_usd",
                "max_tokens_delta",
            ]
        );

        // Invalid thresholds (negative, NaN, Inf)
        let neg_float = TrendThresholds {
            max_avg_rot: Some(-0.1),
            ..Default::default()
        };
        assert!(neg_float.validate().is_err());

        let nan_float = TrendThresholds {
            max_spend_usd: Some(f64::NAN),
            ..Default::default()
        };
        assert!(nan_float.validate().is_err());

        let inf_float = TrendThresholds {
            max_rot_delta: Some(f64::INFINITY),
            ..Default::default()
        };
        assert!(inf_float.validate().is_err());

        let neg_loop_delta = TrendThresholds {
            max_loop_lock_delta: Some(-1),
            ..Default::default()
        };
        assert!(neg_loop_delta.validate().is_err());
    }
}
