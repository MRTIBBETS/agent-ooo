pub mod banner;
pub mod card;
pub mod hook;
pub mod updater;

use agent_ooo_core::checkin::{discovery, doctor, fleet, parser, trend, triage};
use agent_ooo_core::detox::pipeline as detox_pipeline;
use agent_ooo_core::discharge::pipeline as discharge_pipeline;
use agent_ooo_core::reset::pipeline as reset_pipeline;
use clap::{Parser, Subcommand};
use colored::Colorize;
use std::env;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
    Sarif,
}

pub fn resolve_detox_format(
    json: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<OutputFormat> {
    match (json, format) {
        (true, None) | (true, Some(OutputFormat::Json)) => Ok(OutputFormat::Json),
        (true, Some(OutputFormat::Sarif)) => {
            anyhow::bail!("--json cannot be combined with --format sarif")
        }
        (true, Some(OutputFormat::Text)) => {
            anyhow::bail!("--json cannot be combined with --format text")
        }
        (false, Some(fmt)) => Ok(fmt),
        (false, None) => Ok(OutputFormat::Text),
    }
}

#[derive(Parser)]
#[command(name = "agent-ooo")]
#[command(bin_name = "agent-ooo")]
#[command(version)]
#[command(about = "Spa retreats for your AI. Reset, refresh, relax.", long_about = None)]
pub struct Cli {
    /// Automatically select the most recent session without interactive prompting
    #[arg(short = 'y', long = "latest", global = true)]
    pub latest: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Run the full 4-step retreat (Checkin, Detox, Reset, Discharge).
    #[command(display_order = 1)]
    Spa {
        /// Optional path to a specific transcript file (.jsonl)
        transcript: Option<String>,
    },
    /// Step 1: Parse transcripts and diagnose context rot.
    #[command(display_order = 2)]
    Checkin {
        /// Optional path to a specific transcript file (.jsonl)
        transcript: Option<String>,
        /// Render a compact, screenshot-ready ANSI terminal vitals card
        #[arg(long)]
        card: bool,
        /// Run the Schema Drift Doctor across all 10 discovered harnesses (or a single transcript)
        #[arg(long)]
        doctor: bool,
        /// Aggregate machine-wide fleet vitals and token FinOps rollup across all 10 discovered harnesses
        #[arg(short, long)]
        all: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Persist a fleet history snapshot, compute trend deltas, and evaluate regression gates (requires --all)
        #[arg(long)]
        trend: bool,
        /// Optional path to the fleet history JSONL file (defaults to .agent-ooo/fleet_history.jsonl)
        #[arg(long)]
        history: Option<String>,
        /// Evaluate trend deltas and regression gates without writing a new snapshot to history
        #[arg(long)]
        no_save: bool,
        /// Regression gate: maximum allowed fleet average Rot Index
        #[arg(long, allow_negative_numbers = true)]
        max_avg_rot: Option<f64>,
        /// Regression gate: maximum allowed single-session Rot Index in the fleet
        #[arg(long, allow_negative_numbers = true)]
        max_rot: Option<f64>,
        /// Regression gate: maximum allowed increase in fleet average Rot Index vs previous snapshot
        #[arg(long, allow_negative_numbers = true)]
        max_rot_delta: Option<f64>,
        /// Regression gate: maximum allowed loop-locked sessions in the fleet
        #[arg(long)]
        max_loop_locks: Option<usize>,
        /// Regression gate: maximum allowed increase in loop-locked sessions vs previous snapshot
        #[arg(long, allow_negative_numbers = true)]
        max_loop_lock_delta: Option<i64>,
        /// Regression gate: maximum allowed total estimated fleet spend in USD
        #[arg(long, allow_negative_numbers = true)]
        max_spend_usd: Option<f64>,
        /// Regression gate: maximum allowed increase in estimated fleet spend (USD) vs previous snapshot
        #[arg(long, allow_negative_numbers = true)]
        max_spend_delta_usd: Option<f64>,
        /// Regression gate: maximum allowed increase in uncached tokens vs previous snapshot
        #[arg(long)]
        max_tokens_delta: Option<u64>,
    },
    /// Step 2: Strip ANSI noise, mask secrets, and offload massive payloads.
    #[command(display_order = 3)]
    Detox {
        /// Optional path to a specific transcript file (.jsonl)
        transcript: Option<String>,
        /// Scan all discovered sessions across all local agent harnesses for leaked credentials
        #[arg(short, long)]
        all: bool,
        /// Safely scrub leaked secrets directly from source transcript files in place
        #[arg(long)]
        redact_in_place: bool,
        /// Create and verify a .bak copy before replacing a modified transcript in place (requires --redact-in-place)
        #[arg(long)]
        backup: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Output format: text, json, or sarif
        #[arg(long, value_enum)]
        format: Option<OutputFormat>,
    },
    /// Step 3: Sever error loops and write zero-copy checkpoints.
    #[command(display_order = 4)]
    Reset {
        /// Optional path to a specific transcript file (.jsonl)
        transcript: Option<String>,
    },
    /// Step 4: Verify health, inspect checkpoints, or recall a cold-storage CAS payload.
    #[command(display_order = 5)]
    Discharge {
        /// Optional path to a workspace directory containing .agent-ooo/
        transcript: Option<String>,
        /// Optional CAS spillover handle (<blake3> or <blake3>.bin) to recall from .agent-ooo/spillover/
        #[arg(long)]
        recall: Option<String>,
        /// Byte offset when recalling a spilled payload
        #[arg(long, default_value_t = 0)]
        offset: u64,
        /// Maximum bytes to read when recalling a spilled payload (clamped to 32 KB)
        #[arg(long, default_value_t = 8192)]
        max_bytes: usize,
    },
    /// Stream a secret-scrubbed session transcript to stdout or a file.
    #[command(display_order = 6)]
    Export {
        /// Optional path to a specific transcript file (.jsonl)
        transcript: Option<String>,
        /// Export format: jsonl, normalized, or handoff
        #[arg(short, long, default_value = "normalized")]
        format: String,
        /// Optional cap on the number of recent transient turns exported (System Gen 0 turns are always retained)
        #[arg(short, long)]
        max_turns: Option<usize>,
        /// Optional output file path. Writes directly to stdout when omitted.
        #[arg(short, long)]
        output: Option<String>,
    },
    /// Update agent-ooo, ooo, and agent-ooo-mcp to the latest verified release.
    #[command(display_order = 7)]
    Update {
        /// Check for updates and verify release asset metadata without downloading or installing
        #[arg(long)]
        check: bool,
        /// Target a specific release version tag (e.g. v0.6.0)
        #[arg(long)]
        version: Option<String>,
    },
    /// Step 8: Initialize turnkey agent skill bundle and git lifecycle hooks.
    #[command(display_order = 8, alias = "init-hooks")]
    InitSkill {
        /// Destination directory for the skill bundle (defaults to ./skills/agent-ooo)
        #[arg(short, long)]
        target: Option<String>,
        /// Target harness for instructions (antigravity, claude, cursor, codex, git, all)
        #[arg(short = 'H', long, default_value = "all")]
        harness: String,
        /// Install or generate git lifecycle hook scripts (e.g. .git/hooks/pre-push)
        #[arg(long)]
        hooks: bool,
        /// Overwrite existing files
        #[arg(short, long)]
        force: bool,
        /// Print generated skill markdown directly to stdout
        #[arg(long)]
        stdout: bool,
    },
    /// Manage and execute Git pre-push canary and pre-commit secret hygiene gates.
    #[command(display_order = 9)]
    Hook {
        #[command(subcommand)]
        action: hook::HookAction,
    },
}

pub fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();

    let quiet_stdout = matches!(&cli.command, Some(Commands::Export { output: None, .. }))
        || matches!(&cli.command, Some(Commands::InitSkill { stdout: true, .. }))
        || matches!(&cli.command, Some(Commands::Checkin { card: true, .. }))
        || matches!(&cli.command, Some(Commands::Checkin { json: true, .. }))
        || matches!(&cli.command, Some(Commands::Detox { json: true, .. }))
        || matches!(
            &cli.command,
            Some(Commands::Detox {
                format: Some(OutputFormat::Json | OutputFormat::Sarif),
                ..
            })
        )
        || matches!(
            &cli.command,
            Some(Commands::Hook {
                action: hook::HookAction::Check { .. }
            })
        );
    if !quiet_stdout {
        banner::print_banner();
    }

    match &cli.command {
        Some(Commands::Checkin {
            transcript,
            card,
            doctor,
            all,
            json,
            trend,
            history,
            no_save,
            max_avg_rot,
            max_rot,
            max_rot_delta,
            max_loop_locks,
            max_loop_lock_delta,
            max_spend_usd,
            max_spend_delta_usd,
            max_tokens_delta,
        }) => {
            let thresholds = trend::TrendThresholds {
                max_avg_rot: *max_avg_rot,
                max_rot_index: *max_rot,
                max_rot_delta: *max_rot_delta,
                max_loop_locks: *max_loop_locks,
                max_loop_lock_delta: *max_loop_lock_delta,
                max_spend_usd: *max_spend_usd,
                max_spend_delta_usd: *max_spend_delta_usd,
                max_tokens_delta: *max_tokens_delta,
            };
            validate_checkin_flags(*card, *doctor, *all, *json, transcript.is_some())?;
            validate_checkin_trend_flags(*all, *trend, history.is_some(), *no_save, &thresholds)?;
            if *all && *trend {
                if !*json {
                    println!(
                        "{} Scanning machine-wide agent fleet vitals and evaluating trend...",
                        "[CHECKIN FLEET TREND]".bold().green()
                    );
                }
                let current_dir = env::current_dir()?;
                let trend_report = trend::run_fleet_trend(
                    &current_dir,
                    history.as_deref().map(std::path::Path::new),
                    !*no_save,
                    thresholds,
                )?;
                emit_fleet_trend_report(&trend_report, *json)?;
            } else if *all {
                if !*json {
                    println!(
                        "{} Scanning machine-wide agent fleet vitals...",
                        "[CHECKIN FLEET]".bold().green()
                    );
                }
                let report = fleet::analyze_discovered_transcripts();
                if *json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    print_fleet_report(&report);
                }
            } else if *doctor {
                if !*json {
                    println!(
                        "{} Running Schema Drift Doctor...",
                        "[CHECKIN DOCTOR]".bold().green()
                    );
                }
                let report = match transcript.as_deref() {
                    Some(path) => doctor::diagnose_single_to_report(std::path::Path::new(path)),
                    None => doctor::diagnose_discovered_transcripts(),
                };
                if *json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    print_doctor_report(&report);
                }
            } else {
                if !*card && !*json {
                    println!(
                        "{} Admitting session for checkin triage...",
                        "[CHECKIN]".bold().green()
                    );
                }
                let path = discovery::resolve_transcript_path_with_mode(
                    transcript.as_deref(),
                    cli.latest || *json,
                )
                .map_err(|e| anyhow::anyhow!(e))?;
                let metrics = parser::parse_transcript(&path)?;
                let receipt = triage::calculate_triage(&path, metrics);
                if *json {
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                } else if *card {
                    let current_dir = env::current_dir()?;
                    let rules = agent_ooo_core::detox::rules::CustomRuleSet::load_from_workspace(
                        &current_dir,
                    )?;
                    let scan =
                        agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(
                            &path, &rules,
                        )?;
                    println!("{}", card::render_vitals_card(&receipt, &scan));
                } else {
                    println!("Session ID: {}", receipt.session_id);
                    println!(
                        "Guest Condition: {} | Rot Index: {:.2}/10.0",
                        receipt.condition.as_str().bold(),
                        receipt.degradation_score
                    );
                    println!(
                        "Harness: {} ({}) | Turns: {} | Tool Calls: {} ({} failed)",
                        receipt.vitals.agent_harness,
                        receipt.vitals.model_id,
                        receipt.vitals.total_turns,
                        receipt.vitals.total_tool_calls,
                        receipt.vitals.failed_tool_calls
                    );
                    if receipt.vitals.api_input_tokens > 0
                        || receipt.vitals.api_cache_read_tokens > 0
                        || receipt.vitals.api_output_tokens > 0
                    {
                        println!(
                            "API Ledger: {} in | {} cache_read | {} out (~${:.4} est. session spend)",
                            receipt.vitals.api_input_tokens,
                            receipt.vitals.api_cache_read_tokens,
                            receipt.vitals.api_output_tokens,
                            receipt.vitals.estimated_session_cost_usd
                        );
                    }
                }
            }
        }
        Some(Commands::Detox {
            transcript,
            all,
            redact_in_place,
            backup,
            json,
            format,
        }) => {
            let effective_format = resolve_detox_format(*json, *format)?;
            validate_detox_flags(*redact_in_place, *backup, *all, transcript.is_some())?;
            let current_dir = env::current_dir()?;
            let rules =
                agent_ooo_core::detox::rules::CustomRuleSet::load_from_workspace(&current_dir)?;
            if effective_format == OutputFormat::Text {
                println!(
                    "{} Syntactic cleanse initiated...",
                    "[DETOX]".bold().yellow()
                );
            }
            if *redact_in_place {
                handle_detox_in_place_with_format(
                    transcript.as_deref(),
                    cli.latest,
                    *all,
                    *backup,
                    effective_format,
                    &current_dir,
                    &rules,
                )?;
                return Ok(());
            }
            if *all {
                let candidates = discovery::discover_recent_transcripts();
                let mut sessions_with_secrets = 0usize;
                let mut total_occurrences = 0usize;
                let mut reports = Vec::new();

                let mut skipped_sessions = 0usize;
                for candidate in &candidates {
                    match agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(
                        &candidate.path,
                        &rules,
                    ) {
                        Ok(report) => {
                            if report.distinct_secrets > 0 {
                                sessions_with_secrets += 1;
                                total_occurrences += report.total_occurrences;
                                reports.push((candidate, report));
                            }
                        }
                        Err(_) => {
                            skipped_sessions += 1;
                        }
                    }
                }

                match effective_format {
                    OutputFormat::Sarif => {
                        let scan_refs: Vec<&_> = reports.iter().map(|(_, r)| r).collect();
                        let sarif = agent_ooo_core::sarif::transcript_scans_to_sarif(
                            &scan_refs,
                            Some(&current_dir),
                        );
                        println!("{}", serde_json::to_string_pretty(&sarif)?);
                    }
                    OutputFormat::Json => {
                        let fleet_report = build_detox_fleet_report(
                            candidates.len(),
                            skipped_sessions,
                            sessions_with_secrets,
                            total_occurrences,
                            &reports,
                        );
                        println!("{}", serde_json::to_string_pretty(&fleet_report)?);
                    }
                    OutputFormat::Text => {
                        if skipped_sessions > 0 {
                            println!(
                                "Sessions Scanned: {} ({} unreadable skipped) | Sessions With Secrets: {} | Total Occurrences: {}",
                                candidates.len().saturating_sub(skipped_sessions),
                                skipped_sessions,
                                sessions_with_secrets,
                                total_occurrences
                            );
                        } else {
                            println!(
                                "Sessions Scanned: {} | Sessions With Secrets: {} | Total Occurrences: {}",
                                candidates.len(),
                                sessions_with_secrets,
                                total_occurrences
                            );
                        }

                        if sessions_with_secrets == 0 {
                            println!(
                                "{}",
                                "Clean bill of health: No leaked secrets detected across any discovered sessions."
                                    .green()
                                    .bold()
                            );
                        } else {
                            for (candidate, report) in &reports {
                                let session_id = discovery::session_id_for(&candidate.path);
                                println!(
                                    "\n[{}] {} ({} distinct, {} total)",
                                    candidate.agent_type.bold(),
                                    session_id,
                                    report.distinct_secrets,
                                    report.total_occurrences
                                );
                                for finding in &report.findings {
                                    println!(
                                        "  * {} [{}]: {} occurrence(s) (lines {}..{})",
                                        finding.secret_type.bold(),
                                        finding.masked_preview,
                                        finding.occurrences,
                                        finding.first_line,
                                        finding.last_line
                                    );
                                }
                            }
                        }
                    }
                }
                return Ok(());
            }

            let path = discovery::resolve_transcript_path_with_mode(
                transcript.as_deref(),
                cli.latest || effective_format != OutputFormat::Text,
            )
            .map_err(|e| anyhow::anyhow!(e))?;
            let (_, receipt) = detox_pipeline::execute_detox(&path, &current_dir)
                .map_err(|e| anyhow::anyhow!(e))?;
            let scan = agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(
                &path, &rules,
            )?;
            match effective_format {
                OutputFormat::Sarif => {
                    let sarif = agent_ooo_core::sarif::transcript_scans_to_sarif(
                        &[&scan],
                        Some(&current_dir),
                    );
                    println!("{}", serde_json::to_string_pretty(&sarif)?);
                }
                OutputFormat::Json => {
                    let report = DetoxJsonReport {
                        session_id: discovery::session_id_for(&path),
                        scanned_path: scan.scanned_path.clone(),
                        receipt,
                        secrets: scan,
                    };
                    println!("{}", serde_json::to_string_pretty(&report)?);
                }
                OutputFormat::Text => {
                    println!(
                        "Raw Bytes: {} | Sanitized Bytes: {} | Spilled Payloads: {}",
                        receipt.raw_bytes, receipt.sanitized_bytes, receipt.spilled_payloads_count
                    );
                    println!(
                        "Secrets Masked: {} total across {} distinct credential(s)",
                        scan.total_occurrences, scan.distinct_secrets
                    );
                    for finding in &scan.findings {
                        println!(
                            "  * {} [{}]: {} occurrence(s) (lines {}..{})",
                            finding.secret_type.bold(),
                            finding.masked_preview,
                            finding.occurrences,
                            finding.first_line,
                            finding.last_line
                        );
                    }
                }
            }
        }
        Some(Commands::Reset { transcript }) => {
            println!(
                "{} Structural state alignment initiated...",
                "[RESET]".bold().blue()
            );
            let path =
                discovery::resolve_transcript_path_with_mode(transcript.as_deref(), cli.latest)
                    .map_err(|e| anyhow::anyhow!(e))?;
            let current_dir = env::current_dir()?;
            let (mut arena, detox_receipt) = detox_pipeline::execute_detox(&path, &current_dir)
                .map_err(|e| anyhow::anyhow!(e))?;
            let session_id = discovery::session_id_for(&path);
            let receipt = reset_pipeline::execute_reset(
                &session_id,
                &current_dir,
                &mut arena,
                &detox_receipt,
            )?;
            println!(
                "Severed Loops: {}, Constraints: {}, Tool Events: {}",
                receipt.severed_loops_count, receipt.constraints_count, receipt.event_stream_count
            );
            println!("Checkpoint size: {} bytes", receipt.checkpoint_capnp_bytes);
        }
        Some(Commands::Discharge {
            transcript,
            recall,
            offset,
            max_bytes,
        }) => {
            let target_dir = match transcript.as_deref() {
                Some(p) => std::path::PathBuf::from(p),
                None => env::current_dir()?,
            };
            if let Some(handle) = recall {
                println!(
                    "{} Recalling cold-storage CAS payload: {}",
                    "[DISCHARGE]".bold().magenta(),
                    handle
                );
                let rec = agent_ooo_core::detox::spillover::recall_spilled_payload(
                    &target_dir,
                    handle,
                    *offset,
                    *max_bytes,
                )?;
                println!(
                    "Handle: {} | Offset: {}..{} of {} bytes (has_more: {})\n",
                    rec.handle,
                    rec.offset,
                    rec.offset + rec.bytes_read as u64,
                    rec.total_bytes,
                    rec.has_more
                );
                println!("{}", rec.content);
                return Ok(());
            }
            println!(
                "{} Clinical verification initiated...",
                "[DISCHARGE]".bold().magenta()
            );
            let inspection = agent_ooo_core::reset::serializer::inspect_checkpoint(&target_dir)
                .map_err(|e| anyhow::anyhow!(e))?;
            println!("Session ID: {}", inspection.session_id);
            println!(
                "Checkpoint Integrity: {}",
                if inspection.integrity_passed {
                    "PASS".green()
                } else {
                    "FAIL".red()
                }
            );
            println!(
                "Cap'n Proto: {} bytes | JSON: {} bytes | Events: {} | Constraints: {}",
                inspection.checkpoint_capnp_bytes,
                inspection.checkpoint_json_bytes,
                inspection.event_stream_count,
                inspection.constraints.len()
            );
            for finding in &inspection.canary_report.findings {
                let badge = match finding.status {
                    agent_ooo_core::discharge::canary::CanaryStatus::Pass => "[PASS]".green(),
                    agent_ooo_core::discharge::canary::CanaryStatus::Warn => "[WARN]".yellow(),
                    agent_ooo_core::discharge::canary::CanaryStatus::Fail => "[FAIL]".red(),
                };
                println!("  {} {}: {}", badge, finding.code.bold(), finding.message);
            }
        }
        Some(Commands::Export {
            transcript,
            format,
            max_turns,
            output,
        }) => {
            let export_format = agent_ooo_core::detox::exporter::ExportFormat::parse_label(format)
                .map_err(|e| anyhow::anyhow!(e))?;
            let current_dir = env::current_dir()?;

            if let Some(out_path) = output {
                println!(
                    "{} Streaming sanitized transcript export...",
                    "[EXPORT]".bold().cyan()
                );
                let path =
                    discovery::resolve_transcript_path_with_mode(transcript.as_deref(), cli.latest)
                        .map_err(|e| anyhow::anyhow!(e))?;
                let mut out_file = std::fs::File::create(out_path)?;
                let receipt = agent_ooo_core::detox::exporter::export_transcript(
                    &path,
                    &current_dir,
                    export_format,
                    *max_turns,
                    &mut out_file,
                )?;
                println!(
                    "Exported {} lines ({} bytes) to {} [masked {} secret(s), spilled {} payload(s)]",
                    receipt.lines_exported,
                    receipt.bytes_written,
                    out_path,
                    receipt.redactions_count,
                    receipt.spilled_payloads_count
                );
            } else {
                let path = discovery::resolve_transcript_non_interactive(transcript.as_deref())
                    .map_err(|e| anyhow::anyhow!(e))?;
                let stdout = std::io::stdout();
                let mut handle = stdout.lock();
                if let Err(err) = agent_ooo_core::detox::exporter::export_transcript(
                    &path,
                    &current_dir,
                    export_format,
                    *max_turns,
                    &mut handle,
                ) {
                    if let agent_ooo_core::OooError::Io(ref io_err) = err {
                        if io_err.kind() == std::io::ErrorKind::BrokenPipe {
                            return Ok(());
                        }
                    }
                    return Err(err.into());
                }
            }
        }
        Some(Commands::Spa { transcript }) => {
            println!(
                "{} Starting The Spa Package (Steps 1 -> 4)...",
                "[SPA PACKAGE]".bold().cyan()
            );

            let start_time = Instant::now();
            let path =
                discovery::resolve_transcript_path_with_mode(transcript.as_deref(), cli.latest)
                    .map_err(|e| anyhow::anyhow!(e))?;
            println!("{} Discovered transcript: {}", "->".cyan(), path.display());

            let current_dir = env::current_dir()?;

            // 1. Checkin
            println!("\n{} Step 1: Checkin & Triage...", "=>".green());
            let metrics = parser::parse_transcript(&path)?;
            let triage_receipt = triage::calculate_triage(&path, metrics);
            println!(
                "   Condition: {}, Rot Index: {:.2}/10.0, Tokens: {}",
                triage_receipt.condition.as_str(),
                triage_receipt.degradation_score,
                triage_receipt.total_input_tokens
            );

            // 2. Detox
            println!("\n{} Step 2: Syntactic Cleanse (Detox)...", "=>".yellow());
            let (mut arena, detox_receipt) = detox_pipeline::execute_detox(&path, &current_dir)
                .map_err(|e| anyhow::anyhow!(e))?;
            println!(
                "   Masked {} secrets, saved {} bytes.",
                detox_receipt.redactions_count,
                detox_receipt
                    .raw_bytes
                    .saturating_sub(detox_receipt.sanitized_bytes)
            );

            // 3. Reset
            println!("\n{} Step 3: Structural Alignment (Reset)...", "=>".blue());
            let session_id = discovery::session_id_for(&path);
            let reset_receipt = reset_pipeline::execute_reset(
                &session_id,
                &current_dir,
                &mut arena,
                &detox_receipt,
            )?;
            println!(
                "   Severed {} loops, captured {} constraints. Zero-copy state locked.",
                reset_receipt.severed_loops_count, reset_receipt.constraints_count
            );

            // 4. Discharge
            println!("\n{} Step 4: Verification & Discharge...", "=>".magenta());
            // Measured before the report is written so spa_report.md and the terminal agree.
            let elapsed_ms = start_time.elapsed().as_secs_f64() * 1000.0;
            let cert = discharge_pipeline::execute_discharge(
                &current_dir,
                &triage_receipt,
                &detox_receipt,
                &reset_receipt,
                elapsed_ms,
            )?;

            println!(
                "\n{}",
                "============================================="
                    .bold()
                    .cyan()
            );
            println!("{} Spa Retreat Complete!", "★".yellow());
            println!("* Guest Condition: {}", cert.status.as_str().bold());
            println!("* Execution Time: {:.2} ms", cert.execution_time_ms);
            println!(
                "* Checkpoint Integrity: {}",
                if cert.canaries_passed {
                    "PASS".green()
                } else {
                    "FAIL".red()
                }
            );
            let behavioral_label = match cert.canary_report.behavioral_status {
                agent_ooo_core::discharge::canary::CanaryStatus::Pass => "PASS".green(),
                agent_ooo_core::discharge::canary::CanaryStatus::Warn => "WARN".yellow(),
                agent_ooo_core::discharge::canary::CanaryStatus::Fail => "FAIL".red(),
            };
            println!("* Behavioral Canaries: {}", behavioral_label);
            println!(
                "* State Footprint Reduction: {:.2}%",
                cert.token_reduction_percentage
            );
            println!("* Estimated Savings: ${:.4}", cert.net_savings_usd);
            println!("* Developer Hours Saved: {:.1}", cert.developer_hours_saved);
            println!("* Spa Report written to: {}", cert.spa_report_path);
            println!(
                "{}",
                "============================================="
                    .bold()
                    .cyan()
            );
        }
        Some(Commands::Update { check, version }) => {
            updater::run_update(updater::UpdateOptions {
                no_confirm: cli.latest || is_non_interactive_shell(),
                target_version: version.clone(),
                check_only: *check,
            })?;
        }
        Some(Commands::InitSkill {
            target,
            harness,
            hooks,
            force,
            stdout,
        }) => {
            handle_init_skill(target.as_deref(), harness, *hooks, *force, *stdout)?;
        }
        Some(Commands::Hook { action }) => {
            hook::handle_hook_command(action)?;
        }
        None => {
            println!(
                "Run '{}' or '{}' to begin.",
                "agent-ooo checkin".bold(),
                "agent-ooo spa".bold()
            );
        }
    }

    Ok(())
}

fn is_non_interactive_shell() -> bool {
    !discovery::is_interactive_terminal()
}

fn validate_checkin_flags(
    card: bool,
    doctor: bool,
    all: bool,
    json: bool,
    has_transcript: bool,
) -> anyhow::Result<()> {
    if card && doctor {
        anyhow::bail!("--card and --doctor cannot be used together");
    }
    if all && card {
        anyhow::bail!("--all and --card cannot be used together");
    }
    if all && doctor {
        anyhow::bail!("--all and --doctor cannot be used together");
    }
    if all && has_transcript {
        anyhow::bail!("--all cannot be used with an explicit transcript path");
    }
    if card && json {
        anyhow::bail!("--card and --json cannot be used together");
    }
    Ok(())
}

fn validate_checkin_trend_flags(
    all: bool,
    trend: bool,
    has_history: bool,
    no_save: bool,
    thresholds: &trend::TrendThresholds,
) -> anyhow::Result<()> {
    if trend && !all {
        anyhow::bail!("--trend requires --all");
    }
    if !trend && has_history {
        anyhow::bail!("--history requires --trend");
    }
    if !trend && no_save {
        anyhow::bail!("--no-save requires --trend");
    }
    if !trend && !thresholds.is_empty() {
        anyhow::bail!("--max-* regression gate flags require --trend");
    }
    thresholds.validate().map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

fn format_signed_usd(delta: f64) -> String {
    if delta >= 0.0 {
        format!("+${delta:.4}")
    } else {
        format!("-${:.4}", delta.abs())
    }
}

fn print_fleet_trend_report(report: &trend::FleetTrendReport) {
    print_fleet_report(&report.fleet);

    println!("\nTrend Analysis:");
    if let Some(delta) = &report.delta_vs_previous {
        println!(
            "  Delta vs Previous (epoch {}): Avg Rot {:+.2} | Max Rot {:+.2} | Loop Locks {:+} | Uncached Tokens {:+} | Est. Spend {}",
            delta.previous_timestamp_epoch_secs,
            delta.avg_rot_index_delta,
            delta.max_rot_index_delta,
            delta.loop_lock_sessions_delta,
            delta.total_uncached_tokens_delta,
            format_signed_usd(delta.total_estimated_cost_usd_delta),
        );
    } else {
        println!("  Delta vs Previous: baseline (no prior snapshots)");
    }

    if let Some(baseline) = &report.rolling_baseline {
        println!(
            "  Rolling Baseline (last {} snapshot(s)): Avg Rot {:.2} | Max Rot {:.2} | Avg Loop Locks {:.2} | Avg Uncached Tokens {:.0} | Avg Spend ${:.4}",
            baseline.window_size,
            baseline.avg_rot_index,
            baseline.max_rot_index,
            baseline.avg_loop_lock_sessions,
            baseline.avg_uncached_tokens,
            baseline.avg_estimated_cost_usd,
        );
    } else {
        println!("  Rolling Baseline: none (first snapshot)");
    }

    let persist_status = if report.snapshot_persisted {
        "persisted"
    } else {
        "no-save (read-only)"
    };
    println!(
        "  History Snapshot: {} | prior: {} | retained: {} | malformed skipped: {} | path: {}",
        persist_status,
        report.prior_snapshots_count,
        report.retained_snapshots_count,
        report.malformed_history_lines,
        report.history_path,
    );

    let gate_badge = if !report.gate.configured {
        "UNCONFIGURED".dimmed().bold()
    } else if report.gate.passed {
        "PASS".green().bold()
    } else {
        "FAIL".red().bold()
    };
    println!("  Regression Gate: {}", gate_badge);
    for violation in &report.gate.violations {
        println!("    - [{}] {}", violation.metric, violation.message);
    }
}

fn emit_fleet_trend_report(
    trend_report: &trend::FleetTrendReport,
    json: bool,
) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(trend_report)?);
    } else {
        print_fleet_trend_report(trend_report);
    }
    if !trend_report.gate.passed {
        anyhow::bail!(
            "Fleet regression gate failed ({} violation(s)).",
            trend_report.gate.violations.len()
        );
    }
    Ok(())
}

fn format_wellness_tier(tier: agent_ooo_core::checkin::WellnessTier) -> colored::ColoredString {
    match tier {
        agent_ooo_core::checkin::WellnessTier::Elite => tier.as_str().bright_green().bold(),
        agent_ooo_core::checkin::WellnessTier::Fit => tier.as_str().cyan().bold(),
        agent_ooo_core::checkin::WellnessTier::Fair => tier.as_str().yellow().bold(),
        agent_ooo_core::checkin::WellnessTier::Fatigued => tier.as_str().red().bold(),
    }
}

fn print_harness_fleet_line(summary: &fleet::HarnessFleetSummary) {
    println!(
        "  {:<16} {:>3} session(s) | avg rot {:.2} (max {:.2}) | loops: {} | E:{} Fit:{} Fair:{} Fat:{} | ~${:.4}",
        summary.agent_harness.bold(),
        summary.sessions,
        summary.avg_rot_index,
        summary.max_rot_index,
        summary.loop_lock_sessions,
        summary.conditions.elite,
        summary.conditions.fit,
        summary.conditions.fair,
        summary.conditions.fatigued,
        summary.estimated_cost_usd
    );
}

fn print_fleet_report(report: &fleet::FleetReport) {
    let max_rot_suffix = report
        .max_rot_session_id
        .as_deref()
        .map(|id| format!(" (session: {id})"))
        .unwrap_or_default();

    println!(
        "Fleet Vitals: {} discovered | {} analyzed | {} skipped | {:.1} ms",
        report.total_sessions_discovered.to_string().bold(),
        report.sessions_analyzed.to_string().bold(),
        report.skipped_sessions,
        report.elapsed_ms
    );
    println!(
        "Guest Condition: {} {} | {} {} | {} {} | {} {}",
        "Elite".bright_green().bold(),
        report.conditions.elite,
        "Fit".cyan().bold(),
        report.conditions.fit,
        "Fair".yellow().bold(),
        report.conditions.fair,
        "Fatigued".red().bold(),
        report.conditions.fatigued
    );
    println!(
        "Rot Index: avg {:.2}/10.0 | max {:.2}/10.0{} | Loop Locks: {}",
        report.avg_rot_index,
        report.max_rot_index,
        max_rot_suffix,
        if report.loop_lock_sessions > 0 {
            report.loop_lock_sessions.to_string().red().bold()
        } else {
            report.loop_lock_sessions.to_string().green().bold()
        }
    );
    println!(
        "Activity: {} turns | {} tool calls ({} failed)",
        report.total_turns, report.total_tool_calls, report.failed_tool_calls
    );
    println!(
        "Cumulative FinOps Ledger: {} in | {} cache_read | {} out | Total Est. Spend: {}",
        card::format_compact_tokens(report.api_input_tokens),
        card::format_compact_tokens(report.api_cache_read_tokens),
        card::format_compact_tokens(report.api_output_tokens),
        format!("${:.4}", report.total_estimated_cost_usd)
            .green()
            .bold()
    );

    if report.sessions_analyzed == 0 {
        println!(
            "\n{}",
            "No readable transcripts discovered across local agent harnesses.".yellow()
        );
        return;
    }

    println!(
        "\nHarness Breakdown ({} supported):",
        doctor::SUPPORTED_HARNESSES.len()
    );
    for harness in doctor::SUPPORTED_HARNESSES {
        if let Some(summary) = report
            .harness_summaries
            .iter()
            .find(|s| s.agent_harness == harness)
        {
            print_harness_fleet_line(summary);
        } else {
            println!("  {:<16} none on host", harness.dimmed());
        }
    }

    for summary in report
        .harness_summaries
        .iter()
        .filter(|s| !doctor::SUPPORTED_HARNESSES.contains(&s.agent_harness.as_str()))
    {
        print_harness_fleet_line(summary);
    }

    if !report.model_tier_mix.is_empty() {
        println!("\nModel Tier Mix:");
        for tier in &report.model_tier_mix {
            println!(
                "  {:<22} {:>3} session(s) | {} in | {} cache_read | {} out | ~${:.4}",
                tier.tier.bold(),
                tier.sessions,
                card::format_compact_tokens(tier.api_input_tokens),
                card::format_compact_tokens(tier.api_cache_read_tokens),
                card::format_compact_tokens(tier.api_output_tokens),
                tier.estimated_cost_usd
            );
        }
    }

    if !report.top_spend_sessions.is_empty() {
        println!("\nTop Spend Sessions:");
        for s in &report.top_spend_sessions {
            println!(
                "  ${:<8.4} {:<16} {:<24} {} (rot {:.2}/10.0) [{}]",
                s.estimated_cost_usd,
                s.agent_harness,
                s.session_id.bold(),
                format_wellness_tier(s.condition),
                s.rot_index,
                s.model_id
            );
        }
    }

    if !report.highest_rot_sessions.is_empty() {
        println!("\nHighest Rot Sessions:");
        for s in &report.highest_rot_sessions {
            let loop_note = if s.loop_lock_detected {
                " [LOOP LOCK]".red().bold().to_string()
            } else {
                String::new()
            };
            println!(
                "  {:.2}/10.0  {:<16} {:<24} {} (~${:.4}) [{}]{}",
                s.rot_index,
                s.agent_harness,
                s.session_id.bold(),
                format_wellness_tier(s.condition),
                s.estimated_cost_usd,
                s.model_id,
                loop_note
            );
        }
    }

    if report.subagent_rollup.total_subagent_sessions > 0 {
        let rollup = &report.subagent_rollup;
        let orphan_note = if rollup.orphan_subagent_sessions > 0 {
            format!(" | {} orphan(s)", rollup.orphan_subagent_sessions)
        } else {
            String::new()
        };
        println!(
            "\nSubagent Attribution: {} subagent session(s) across {} linked parent(s){}",
            rollup.total_subagent_sessions, rollup.parent_sessions_with_subagents, orphan_note
        );
        println!(
            "  Subagent Totals: {} in | {} cache_read | {} out | ~${:.4}",
            card::format_compact_tokens(rollup.subagent_api_input_tokens),
            card::format_compact_tokens(rollup.subagent_api_cache_read_tokens),
            card::format_compact_tokens(rollup.subagent_api_output_tokens),
            rollup.subagent_estimated_cost_usd
        );
        for parent in &rollup.parent_rollups {
            println!(
                "  {} ({}, {}): ${:.4} + {} subagent(s) ${:.4} = ${:.4} total",
                parent.parent_session_id.bold(),
                parent.agent_harness,
                parent.parent_model_id,
                parent.parent_cost_usd,
                parent.subagent_count,
                parent.subagent_cost_usd,
                parent.combined_cost_usd
            );
        }
    }
}

fn format_severity_badge(severity: doctor::DoctorSeverity) -> colored::ColoredString {
    match severity {
        doctor::DoctorSeverity::Pass => "[PASS]".green().bold(),
        doctor::DoctorSeverity::Warn => "[WARN]".yellow().bold(),
        doctor::DoctorSeverity::Fail => "[FAIL]".red().bold(),
    }
}

fn print_doctor_report(report: &doctor::DoctorReport) {
    const MAX_RENDERED_SESSIONS: usize = 20;

    let overall_colored = match report.overall_status {
        doctor::DoctorSeverity::Pass => report.overall_status.as_str().green().bold(),
        doctor::DoctorSeverity::Warn => report.overall_status.as_str().yellow().bold(),
        doctor::DoctorSeverity::Fail => report.overall_status.as_str().red().bold(),
    };
    println!(
        "Overall Status: {} | Sessions Checked: {} | Pass: {} | Warn: {} | Fail: {}",
        overall_colored,
        report.sessions_checked,
        report.pass_count,
        report.warn_count,
        report.fail_count
    );

    println!(
        "\nHarness Coverage ({} supported):",
        doctor::SUPPORTED_HARNESSES.len()
    );
    for harness in doctor::SUPPORTED_HARNESSES {
        if let Some(summary) = report
            .harness_summaries
            .iter()
            .find(|s| s.agent_harness == harness)
        {
            println!(
                "  {} {:<16} {:>3} session(s) (pass: {}, warn: {}, fail: {})",
                format_severity_badge(summary.status),
                summary.agent_harness,
                summary.sessions_checked,
                summary.pass_count,
                summary.warn_count,
                summary.fail_count
            );
        } else {
            println!("  {} {:<16} none on host", "[----]".dimmed(), harness);
        }
    }

    for summary in report
        .harness_summaries
        .iter()
        .filter(|s| !doctor::SUPPORTED_HARNESSES.contains(&s.agent_harness.as_str()))
    {
        println!(
            "  {} {:<16} {:>3} session(s) (pass: {}, warn: {}, fail: {})",
            format_severity_badge(summary.status),
            summary.agent_harness,
            summary.sessions_checked,
            summary.pass_count,
            summary.warn_count,
            summary.fail_count
        );
    }

    let non_pass: Vec<&doctor::SessionDoctorResult> = report
        .sessions
        .iter()
        .filter(|s| s.status != doctor::DoctorSeverity::Pass)
        .collect();

    if non_pass.is_empty() {
        if report.sessions_checked == 0 {
            println!(
                "\n{}",
                "No transcripts discovered across local agent harnesses.".yellow()
            );
        } else {
            println!(
                "\n{}",
                "Clean bill of health: all checked sessions passed schema and telemetry checks."
                    .green()
                    .bold()
            );
        }
        return;
    }

    println!("\nNon-PASS Session Diagnostics:");
    for session in non_pass.iter().take(MAX_RENDERED_SESSIONS) {
        println!(
            "\n{} {} ({}) [lines: {}, valid: {}, malformed: {}, tools: {}, api_usage_turns: {}]",
            format_severity_badge(session.status),
            session.session_id.bold(),
            session.agent_harness,
            session.total_lines,
            session.valid_json_lines,
            session.malformed_json_lines,
            session.total_tool_calls,
            session.api_usage_turns
        );
        println!("  Path: {}", session.transcript_path);
        for finding in &session.findings {
            println!(
                "  * {} {}: {}",
                format_severity_badge(finding.severity),
                finding.code.bold(),
                finding.message
            );
            if !finding.sample_keys.is_empty() {
                println!("    sample_keys: {}", finding.sample_keys.join(", "));
            }
        }
    }

    if non_pass.len() > MAX_RENDERED_SESSIONS {
        println!(
            "\n... {} more non-PASS session(s) omitted (run MCP checkin with doctor: true for full JSON).",
            non_pass.len() - MAX_RENDERED_SESSIONS
        );
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DetoxJsonReport {
    pub session_id: String,
    pub scanned_path: String,
    pub receipt: agent_ooo_core::detox::DetoxReceipt,
    pub secrets: agent_ooo_core::detox::sanitizer::TranscriptScanReport,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DetoxFleetSessionReport {
    pub session_id: String,
    pub agent_harness: String,
    pub scanned_path: String,
    pub lines_scanned: usize,
    pub distinct_secrets: usize,
    pub total_occurrences: usize,
    pub findings: Vec<agent_ooo_core::detox::sanitizer::SecretFinding>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DetoxFleetReport {
    pub sessions_discovered: usize,
    pub sessions_scanned: usize,
    pub skipped_sessions: usize,
    pub sessions_with_secrets: usize,
    pub total_occurrences: usize,
    pub reports: Vec<DetoxFleetSessionReport>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DetoxInPlaceError {
    pub target_path: String,
    pub error: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DetoxInPlaceReport {
    pub targets_scanned: usize,
    pub files_modified: usize,
    pub total_redactions: usize,
    pub backups_verified: usize,
    pub failed: usize,
    pub receipts: Vec<agent_ooo_core::detox::scrub::InPlaceRedactionReceipt>,
    pub errors: Vec<DetoxInPlaceError>,
}

fn build_detox_fleet_report(
    sessions_discovered: usize,
    skipped_sessions: usize,
    sessions_with_secrets: usize,
    total_occurrences: usize,
    reports: &[(
        &discovery::SessionCandidate,
        agent_ooo_core::detox::sanitizer::TranscriptScanReport,
    )],
) -> DetoxFleetReport {
    let session_reports = reports
        .iter()
        .map(|(candidate, report)| DetoxFleetSessionReport {
            session_id: discovery::session_id_for(&candidate.path),
            agent_harness: candidate.agent_type.clone(),
            scanned_path: report.scanned_path.clone(),
            lines_scanned: report.lines_scanned,
            distinct_secrets: report.distinct_secrets,
            total_occurrences: report.total_occurrences,
            findings: report.findings.clone(),
        })
        .collect();

    DetoxFleetReport {
        sessions_discovered,
        sessions_scanned: sessions_discovered.saturating_sub(skipped_sessions),
        skipped_sessions,
        sessions_with_secrets,
        total_occurrences,
        reports: session_reports,
    }
}

fn validate_detox_flags(
    redact_in_place: bool,
    backup: bool,
    all: bool,
    has_transcript: bool,
) -> anyhow::Result<()> {
    if backup && !redact_in_place {
        anyhow::bail!("--backup requires --redact-in-place");
    }
    if all && has_transcript {
        anyhow::bail!("--all cannot be used with an explicit transcript path");
    }
    Ok(())
}

fn print_in_place_receipt(receipt: &agent_ooo_core::detox::scrub::InPlaceRedactionReceipt) {
    if receipt.modified {
        println!(
            "Target: {} | Status: {} | Lines Modified: {}/{} | Redactions: {} | Bytes: {} -> {}",
            receipt.target_path,
            "modified".yellow().bold(),
            receipt.lines_modified,
            receipt.lines_scanned,
            receipt.redactions_count,
            receipt.bytes_before,
            receipt.bytes_after
        );
        if let Some(ref bp) = receipt.backup_path {
            println!(
                "  Backup: {} (verified: {})",
                bp,
                if receipt.backup_verified {
                    "yes".green()
                } else {
                    "no".red()
                }
            );
        }
        println!(
            "  BLAKE3: {} -> {}",
            receipt.original_blake3, receipt.final_blake3
        );
    } else {
        println!(
            "Target: {} | Status: {} | Lines Scanned: {} | Bytes: {} | BLAKE3: {}",
            receipt.target_path,
            "clean (unchanged)".green(),
            receipt.lines_scanned,
            receipt.bytes_before,
            receipt.original_blake3
        );
    }
}

#[cfg(test)]
fn handle_detox_in_place(
    transcript: Option<&str>,
    latest: bool,
    all: bool,
    backup: bool,
    json: bool,
    rules: &agent_ooo_core::detox::rules::CustomRuleSet,
) -> anyhow::Result<()> {
    let current_dir = env::current_dir()?;
    let format = if json {
        OutputFormat::Json
    } else {
        OutputFormat::Text
    };
    handle_detox_in_place_with_format(transcript, latest, all, backup, format, &current_dir, rules)
}

fn handle_detox_in_place_with_format(
    transcript: Option<&str>,
    latest: bool,
    all: bool,
    backup: bool,
    format: OutputFormat,
    workspace_root: &std::path::Path,
    rules: &agent_ooo_core::detox::rules::CustomRuleSet,
) -> anyhow::Result<()> {
    let non_text = format != OutputFormat::Text;
    let mut seen = std::collections::HashSet::new();
    let mut targets = Vec::new();

    if all {
        let candidates = discovery::discover_recent_transcripts();
        for candidate in &candidates {
            for target in agent_ooo_core::detox::scrub::resolve_in_place_targets(&candidate.path) {
                if seen.insert(target.clone()) {
                    targets.push(target);
                }
            }
        }
    } else {
        let path = discovery::resolve_transcript_path_with_mode(transcript, latest || non_text)
            .map_err(|e| anyhow::anyhow!(e))?;
        for target in agent_ooo_core::detox::scrub::resolve_in_place_targets(&path) {
            if seen.insert(target.clone()) {
                targets.push(target);
            }
        }
    }

    let mut targets_scanned = 0usize;
    let mut files_modified = 0usize;
    let mut total_redactions = 0usize;
    let mut backups_verified = 0usize;
    let mut failed = 0usize;
    let mut receipts = Vec::new();
    let mut errors = Vec::new();

    for target in &targets {
        match agent_ooo_core::detox::scrub::redact_transcript_in_place_with_rules(
            target, backup, rules,
        ) {
            Ok(receipt) => {
                targets_scanned += 1;
                if receipt.modified {
                    files_modified += 1;
                    total_redactions += receipt.redactions_count;
                    if receipt.backup_verified {
                        backups_verified += 1;
                    }
                }
                if non_text {
                    if !all || receipt.modified {
                        receipts.push(receipt);
                    }
                } else if !all || receipt.modified {
                    print_in_place_receipt(&receipt);
                }
            }
            Err(err) => {
                if !all && !non_text {
                    return Err(anyhow::anyhow!(err));
                }
                failed += 1;
                if non_text {
                    errors.push(DetoxInPlaceError {
                        target_path: target.display().to_string(),
                        error: err.to_string(),
                    });
                } else {
                    eprintln!("  {} {}: {}", "[ERROR]".red().bold(), target.display(), err);
                }
            }
        }
    }

    match format {
        OutputFormat::Json => {
            let report = DetoxInPlaceReport {
                targets_scanned,
                files_modified,
                total_redactions,
                backups_verified,
                failed,
                receipts,
                errors,
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
            if failed > 0 {
                anyhow::bail!("{} target(s) failed during in-place redaction.", failed);
            }
            return Ok(());
        }
        OutputFormat::Sarif => {
            let error_pairs: Vec<(String, String)> = errors
                .iter()
                .map(|e| (e.target_path.clone(), e.error.clone()))
                .collect();
            let sarif = agent_ooo_core::sarif::in_place_redactions_to_sarif(
                &receipts,
                &error_pairs,
                Some(workspace_root),
            );
            println!("{}", serde_json::to_string_pretty(&sarif)?);
            if failed > 0 {
                anyhow::bail!("{} target(s) failed during in-place redaction.", failed);
            }
            return Ok(());
        }
        OutputFormat::Text => {}
    }

    if all {
        println!(
            "Targets Scanned: {} | Files Modified: {} | Total Redactions: {} | Backups Verified: {} | Errors: {}",
            targets_scanned, files_modified, total_redactions, backups_verified, failed
        );
        if files_modified == 0 && failed == 0 {
            println!(
                "{}",
                "Clean bill of health: No leaked secrets required in-place redaction."
                    .green()
                    .bold()
            );
        }
        if failed > 0 {
            anyhow::bail!("{} target(s) failed during in-place redaction.", failed);
        }
    }
    Ok(())
}

pub const SKILL_TEMPLATE: &str = include_str!("../assets/SKILL.md");

pub fn handle_init_skill(
    target: Option<&str>,
    harness: &str,
    hooks: bool,
    force: bool,
    stdout: bool,
) -> anyhow::Result<()> {
    let current_dir = env::current_dir()?;
    handle_init_skill_with_base(target, harness, hooks, force, stdout, &current_dir)
}

pub fn handle_init_skill_with_base(
    target: Option<&str>,
    harness: &str,
    hooks: bool,
    force: bool,
    stdout: bool,
    base_dir: &std::path::Path,
) -> anyhow::Result<()> {
    if stdout {
        print!("{}", SKILL_TEMPLATE);
        return Ok(());
    }

    println!(
        "{} Initializing Agent OOO skill bundle...",
        "[SKILL]".bold().cyan()
    );

    let raw_target = target.unwrap_or("./skills/agent-ooo");
    let target_dir = if std::path::Path::new(raw_target).is_absolute() {
        std::path::PathBuf::from(raw_target)
    } else {
        base_dir.join(raw_target)
    };
    std::fs::create_dir_all(&target_dir)?;

    let skill_path = target_dir.join("SKILL.md");
    if skill_path.exists() && !force {
        anyhow::bail!(
            "Skill file already exists at {}. Pass --force to overwrite.",
            skill_path.display()
        );
    }
    std::fs::write(&skill_path, SKILL_TEMPLATE)?;

    println!(
        "  {} Skill template written to: {}",
        "✓".green(),
        skill_path.display().to_string().bold()
    );

    let lower_harness = harness.to_ascii_lowercase();
    match lower_harness.as_str() {
        "antigravity" => {
            println!(
                "  * Antigravity: Discovered at {} or ~/.gemini/antigravity/skills/agent-ooo",
                skill_path.display()
            );
        }
        "claude" => {
            println!(
                "  * Claude Code: Reference via /skill or include in CLAUDE.md / .claude/skills/"
            );
        }
        "cursor" => {
            println!("  * Cursor: Include in .cursor/rules/agent-ooo.mdc or project prompts");
        }
        "codex" => {
            println!("  * OpenAI Codex: Reference in CODEX.md or project system prompt");
        }
        "git" => {
            println!("  * Git: Canary gate configured for .git/hooks/pre-push");
        }
        _ => {
            println!("  * Ready for Antigravity, Claude Code, Cursor, Codex CLI, and Git lifecycle hooks.");
        }
    }

    let should_install_hooks = hooks || lower_harness == "git";
    if should_install_hooks {
        let git_dir = base_dir.join(".git");
        if git_dir.is_dir() {
            let pre_push_path = hook::install_pre_push_hook(base_dir, false, force)?;
            println!(
                "  {} Git pre-push hook installed to: {}",
                "✓".green(),
                pre_push_path.display().to_string().bold()
            );
        } else {
            println!(
                "  {} No .git directory found at {}; skipped git lifecycle hook.",
                "!".yellow(),
                base_dir.display()
            );
        }
    }

    println!(
        "\n{} Verify installation with: '{}' or '{}'",
        "★".yellow(),
        "ooo checkin".bold(),
        "ooo discharge".bold()
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_checkin_card_flag_parsing() {
        let cli_default = Cli::try_parse_from(["ooo", "checkin"]).expect("parse checkin");
        match cli_default.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                trend,
                ..
            }) => {
                assert_eq!(transcript, None);
                assert!(!card);
                assert!(!doctor);
                assert!(!all);
                assert!(!json);
                assert!(!trend);
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        let cli_card =
            Cli::try_parse_from(["ooo", "checkin", "--card"]).expect("parse checkin --card");
        match cli_card.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                trend,
                ..
            }) => {
                assert_eq!(transcript, None);
                assert!(card);
                assert!(!doctor);
                assert!(!all);
                assert!(!json);
                assert!(!trend);
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        let cli_card_path = Cli::try_parse_from(["ooo", "checkin", "session.jsonl", "--card"])
            .expect("parse checkin path --card");
        match cli_card_path.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                trend,
                ..
            }) => {
                assert_eq!(transcript, Some("session.jsonl".to_string()));
                assert!(card);
                assert!(!doctor);
                assert!(!all);
                assert!(!json);
                assert!(!trend);
            }
            _ => panic!("Expected Commands::Checkin"),
        }
    }

    #[test]
    fn test_cli_checkin_doctor_flag_parsing() {
        let cli_doctor =
            Cli::try_parse_from(["ooo", "checkin", "--doctor"]).expect("parse checkin --doctor");
        match cli_doctor.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                ..
            }) => {
                assert_eq!(transcript, None);
                assert!(!card);
                assert!(doctor);
                assert!(!all);
                assert!(!json);
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        let cli_doctor_path = Cli::try_parse_from(["ooo", "checkin", "path.jsonl", "--doctor"])
            .expect("parse checkin path.jsonl --doctor");
        match cli_doctor_path.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                ..
            }) => {
                assert_eq!(transcript, Some("path.jsonl".to_string()));
                assert!(!card);
                assert!(doctor);
                assert!(!all);
                assert!(!json);
            }
            _ => panic!("Expected Commands::Checkin"),
        }
    }

    #[test]
    fn test_cli_checkin_all_and_json_flag_parsing_and_validation() {
        let cli_all =
            Cli::try_parse_from(["ooo", "checkin", "--all"]).expect("parse checkin --all");
        match cli_all.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                ..
            }) => {
                assert_eq!(transcript, None);
                assert!(!card);
                assert!(!doctor);
                assert!(all);
                assert!(!json);
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        let cli_all_json = Cli::try_parse_from(["ooo", "checkin", "-a", "--json"])
            .expect("parse checkin -a --json");
        match cli_all_json.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                ..
            }) => {
                assert_eq!(transcript, None);
                assert!(!card);
                assert!(!doctor);
                assert!(all);
                assert!(json);
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        let cli_json =
            Cli::try_parse_from(["ooo", "checkin", "--json"]).expect("parse checkin --json");
        match cli_json.command {
            Some(Commands::Checkin {
                transcript,
                card,
                doctor,
                all,
                json,
                ..
            }) => {
                assert_eq!(transcript, None);
                assert!(!card);
                assert!(!doctor);
                assert!(!all);
                assert!(json);
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        assert!(validate_checkin_flags(false, false, false, false, false).is_ok());
        assert!(validate_checkin_flags(true, false, false, false, true).is_ok());
        assert!(validate_checkin_flags(false, true, false, true, true).is_ok());
        assert!(validate_checkin_flags(false, false, true, false, false).is_ok());
        assert!(validate_checkin_flags(false, false, true, true, false).is_ok());
        assert!(validate_checkin_flags(false, false, false, true, true).is_ok());

        let err_card_doctor = validate_checkin_flags(true, true, false, false, false).unwrap_err();
        assert!(err_card_doctor
            .to_string()
            .contains("--card and --doctor cannot be used together"));

        let err_all_card = validate_checkin_flags(true, false, true, false, false).unwrap_err();
        assert!(err_all_card
            .to_string()
            .contains("--all and --card cannot be used together"));

        let err_all_doctor = validate_checkin_flags(false, true, true, false, false).unwrap_err();
        assert!(err_all_doctor
            .to_string()
            .contains("--all and --doctor cannot be used together"));

        let err_all_path = validate_checkin_flags(false, false, true, false, true).unwrap_err();
        assert!(err_all_path
            .to_string()
            .contains("--all cannot be used with an explicit transcript path"));

        let err_card_json = validate_checkin_flags(true, false, false, true, false).unwrap_err();
        assert!(err_card_json
            .to_string()
            .contains("--card and --json cannot be used together"));
    }

    #[test]
    fn test_cli_detox_all_flag_parsing() {
        let args = ["agent-ooo", "detox", "--all"];
        let cli = Cli::try_parse_from(args).expect("parse detox --all");
        match cli.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert!(all);
                assert_eq!(transcript, None);
                assert!(!redact_in_place);
                assert!(!backup);
                assert!(!json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let args_short = ["agent-ooo", "detox", "-a"];
        let cli_short = Cli::try_parse_from(args_short).expect("parse detox -a");
        match cli_short.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert!(all);
                assert_eq!(transcript, None);
                assert!(!redact_in_place);
                assert!(!backup);
                assert!(!json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let args_path = ["agent-ooo", "detox", "custom.jsonl"];
        let cli_path = Cli::try_parse_from(args_path).expect("parse detox path");
        match cli_path.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert!(!all);
                assert_eq!(transcript, Some("custom.jsonl".to_string()));
                assert!(!redact_in_place);
                assert!(!backup);
                assert!(!json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }
    }

    #[test]
    fn test_cli_detox_redact_in_place_flag_parsing() {
        let cli_in_place = Cli::try_parse_from(["ooo", "detox", "--redact-in-place"])
            .expect("parse detox --redact-in-place");
        match cli_in_place.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert_eq!(transcript, None);
                assert!(!all);
                assert!(redact_in_place);
                assert!(!backup);
                assert!(!json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let cli_backup = Cli::try_parse_from([
            "ooo",
            "detox",
            "--redact-in-place",
            "--backup",
            "session.jsonl",
        ])
        .expect("parse detox --redact-in-place --backup");
        match cli_backup.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert_eq!(transcript, Some("session.jsonl".to_string()));
                assert!(!all);
                assert!(redact_in_place);
                assert!(backup);
                assert!(!json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let cli_all_in_place =
            Cli::try_parse_from(["ooo", "detox", "--all", "--redact-in-place", "--backup"])
                .expect("parse detox --all --redact-in-place --backup");
        match cli_all_in_place.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert_eq!(transcript, None);
                assert!(all);
                assert!(redact_in_place);
                assert!(backup);
                assert!(!json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        assert!(validate_detox_flags(false, false, false, false).is_ok());
        assert!(validate_detox_flags(true, false, false, false).is_ok());
        assert!(validate_detox_flags(true, true, true, false).is_ok());

        let err_backup = validate_detox_flags(false, true, false, false).unwrap_err();
        assert!(err_backup
            .to_string()
            .contains("--backup requires --redact-in-place"));

        let err_all_path = validate_detox_flags(false, false, true, true).unwrap_err();
        assert!(err_all_path
            .to_string()
            .contains("--all cannot be used with an explicit transcript path"));
    }

    #[test]
    fn test_cli_detox_json_flag_parsing_and_serialization() {
        let cli_json = Cli::try_parse_from(["ooo", "detox", "--json"]).expect("parse detox --json");
        match cli_json.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert_eq!(transcript, None);
                assert!(!all);
                assert!(!redact_in_place);
                assert!(!backup);
                assert!(json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let cli_all_json = Cli::try_parse_from(["ooo", "detox", "--all", "--json"])
            .expect("parse detox --all --json");
        match cli_all_json.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert_eq!(transcript, None);
                assert!(all);
                assert!(!redact_in_place);
                assert!(!backup);
                assert!(json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let cli_in_place_json = Cli::try_parse_from([
            "ooo",
            "detox",
            "--redact-in-place",
            "--backup",
            "--json",
            "session.jsonl",
        ])
        .expect("parse detox --redact-in-place --backup --json");
        match cli_in_place_json.command {
            Some(Commands::Detox {
                transcript,
                all,
                redact_in_place,
                backup,
                json,
                format,
            }) => {
                assert_eq!(transcript, Some("session.jsonl".to_string()));
                assert!(!all);
                assert!(redact_in_place);
                assert!(backup);
                assert!(json);
                assert_eq!(format, None);
            }
            _ => panic!("Expected Commands::Detox"),
        }

        // Verify DetoxJsonReport serialization structure
        let single_report = DetoxJsonReport {
            session_id: "sess-123".to_string(),
            scanned_path: "/tmp/transcript.jsonl".to_string(),
            receipt: agent_ooo_core::detox::DetoxReceipt {
                raw_bytes: 1200,
                sanitized_bytes: 980,
                evicted_tokens: 0,
                evicted_bytes: 0,
                spilled_payloads_count: 1,
                redactions_count: 2,
                recall_handles: vec!["abc123".to_string()],
            },
            secrets: agent_ooo_core::detox::sanitizer::TranscriptScanReport {
                session_id: "sess-123".to_string(),
                scanned_path: "/tmp/transcript.jsonl".to_string(),
                lines_scanned: 10,
                total_occurrences: 2,
                distinct_secrets: 1,
                findings: vec![agent_ooo_core::detox::sanitizer::SecretFinding {
                    secret_type: "aws_access_key".to_string(),
                    masked_preview: "AKIAABC...MNOP".to_string(),
                    occurrences: 2,
                    first_line: 3,
                    last_line: 8,
                }],
            },
        };
        let single_val: serde_json::Value =
            serde_json::from_str(&serde_json::to_string_pretty(&single_report).unwrap()).unwrap();
        assert_eq!(single_val["session_id"], "sess-123");
        assert_eq!(single_val["scanned_path"], "/tmp/transcript.jsonl");
        assert_eq!(single_val["receipt"]["raw_bytes"], 1200);
        assert_eq!(single_val["receipt"]["spilled_payloads_count"], 1);
        assert_eq!(single_val["secrets"]["distinct_secrets"], 1);
        assert_eq!(
            single_val["secrets"]["findings"][0]["masked_preview"],
            "AKIAABC...MNOP"
        );

        // Verify DetoxFleetReport serialization structure via build_detox_fleet_report
        let candidate = discovery::SessionCandidate {
            path: std::path::PathBuf::from("/tmp/claude/sess-1.jsonl"),
            modified: std::time::SystemTime::UNIX_EPOCH,
            agent_type: "Claude Code".to_string(),
            size_bytes: 512,
        };
        let scan = agent_ooo_core::detox::sanitizer::TranscriptScanReport {
            session_id: "sess-1".to_string(),
            scanned_path: "/tmp/claude/sess-1.jsonl".to_string(),
            lines_scanned: 14,
            total_occurrences: 3,
            distinct_secrets: 2,
            findings: vec![agent_ooo_core::detox::sanitizer::SecretFinding {
                secret_type: "anthropic_api_key".to_string(),
                masked_preview: "sk-ant-...UvWx".to_string(),
                occurrences: 3,
                first_line: 2,
                last_line: 9,
            }],
        };
        let fleet_report = build_detox_fleet_report(5, 1, 1, 3, &[(&candidate, scan)]);
        let fleet_val: serde_json::Value =
            serde_json::from_str(&serde_json::to_string_pretty(&fleet_report).unwrap()).unwrap();
        assert_eq!(fleet_val["sessions_discovered"], 5);
        assert_eq!(fleet_val["sessions_scanned"], 4);
        assert_eq!(fleet_val["skipped_sessions"], 1);
        assert_eq!(fleet_val["sessions_with_secrets"], 1);
        assert_eq!(fleet_val["total_occurrences"], 3);
        assert_eq!(fleet_val["reports"].as_array().unwrap().len(), 1);
        assert_eq!(fleet_val["reports"][0]["agent_harness"], "Claude Code");
        assert_eq!(fleet_val["reports"][0]["distinct_secrets"], 2);
        assert_eq!(
            fleet_val["reports"][0]["findings"][0]["secret_type"],
            "anthropic_api_key"
        );
    }

    #[test]
    fn test_cli_detox_sarif_flag_parsing_and_conflict_resolution() {
        let cli_sarif = Cli::try_parse_from(["ooo", "detox", "--format", "sarif", "sess.jsonl"])
            .expect("parse detox --format sarif");
        match cli_sarif.command {
            Some(Commands::Detox {
                transcript,
                all,
                json,
                format,
                ..
            }) => {
                assert_eq!(transcript, Some("sess.jsonl".to_string()));
                assert!(!all);
                assert!(!json);
                assert_eq!(format, Some(OutputFormat::Sarif));
                assert_eq!(
                    resolve_detox_format(json, format).unwrap(),
                    OutputFormat::Sarif
                );
            }
            _ => panic!("Expected Commands::Detox"),
        }

        let cli_all_sarif = Cli::try_parse_from(["ooo", "detox", "--all", "--format", "sarif"])
            .expect("parse detox --all --format sarif");
        match cli_all_sarif.command {
            Some(Commands::Detox {
                all, json, format, ..
            }) => {
                assert!(all);
                assert!(!json);
                assert_eq!(format, Some(OutputFormat::Sarif));
            }
            _ => panic!("Expected Commands::Detox"),
        }

        // Backward-compatible --json resolutions and conflict rejection
        assert_eq!(
            resolve_detox_format(false, None).unwrap(),
            OutputFormat::Text
        );
        assert_eq!(
            resolve_detox_format(true, None).unwrap(),
            OutputFormat::Json
        );
        assert_eq!(
            resolve_detox_format(true, Some(OutputFormat::Json)).unwrap(),
            OutputFormat::Json
        );
        assert_eq!(
            resolve_detox_format(false, Some(OutputFormat::Sarif)).unwrap(),
            OutputFormat::Sarif
        );

        let err_sarif = resolve_detox_format(true, Some(OutputFormat::Sarif)).unwrap_err();
        assert!(err_sarif
            .to_string()
            .contains("--json cannot be combined with --format sarif"));

        let err_text = resolve_detox_format(true, Some(OutputFormat::Text)).unwrap_err();
        assert!(err_text
            .to_string()
            .contains("--json cannot be combined with --format text"));

        // Verify single-session and fleet SARIF output via CLI scan pipeline
        let dir = tempfile::TempDir::new().unwrap();
        let sess_a = dir.path().join("sess-a.jsonl");
        let sess_b = dir.path().join("sess-b.jsonl");
        let raw_aws = concat!("AKIA", "1122334455667788");
        let raw_ant = concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWx");
        std::fs::write(
            &sess_a,
            format!("{{\"source\":\"USER\",\"content\":\"aws={raw_aws}\"}}\n"),
        )
        .unwrap();
        std::fs::write(
            &sess_b,
            format!("{{\"source\":\"USER\",\"content\":\"ant={raw_ant}\"}}\n"),
        )
        .unwrap();

        let rules = agent_ooo_core::detox::rules::CustomRuleSet::empty();
        let scan_a =
            agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(&sess_a, &rules)
                .unwrap();
        let scan_b =
            agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(&sess_b, &rules)
                .unwrap();

        let single_sarif =
            agent_ooo_core::sarif::transcript_scans_to_sarif(&[&scan_a], Some(dir.path()));
        let single_json = serde_json::to_string_pretty(&single_sarif).unwrap();
        assert!(single_json.contains("agent-ooo/secret/aws-access-key"));
        assert!(!single_json.contains(raw_aws));

        let fleet_sarif =
            agent_ooo_core::sarif::transcript_scans_to_sarif(&[&scan_a, &scan_b], Some(dir.path()));
        let fleet_json = serde_json::to_string_pretty(&fleet_sarif).unwrap();
        assert_eq!(fleet_sarif.runs[0].results.len(), 2);
        assert!(!fleet_json.contains(raw_aws));
        assert!(!fleet_json.contains(raw_ant));

        // Verify in-place SARIF mode redacts cleanly
        handle_detox_in_place_with_format(
            Some(&sess_a.to_string_lossy()),
            true,
            false,
            false,
            OutputFormat::Sarif,
            dir.path(),
            &rules,
        )
        .expect("in-place detox SARIF");
        let after = std::fs::read_to_string(&sess_a).unwrap();
        assert!(!after.contains(raw_aws));
        assert!(after.contains("[REDACTED_SECRET]"));
    }

    #[test]
    fn test_init_skill_parsing_and_execution() {
        let args = [
            "agent-ooo",
            "init-skill",
            "--target",
            "custom-skill",
            "-H",
            "claude",
            "--force",
        ];
        let cli = Cli::try_parse_from(args).expect("parse init-skill");
        match cli.command {
            Some(Commands::InitSkill {
                target,
                harness,
                hooks,
                force,
                stdout,
            }) => {
                assert_eq!(target, Some("custom-skill".to_string()));
                assert_eq!(harness, "claude");
                assert!(!hooks);
                assert!(force);
                assert!(!stdout);
            }
            _ => panic!("Expected Commands::InitSkill"),
        }

        // Test alias init-hooks
        let args_alias = ["ooo", "init-hooks", "--hooks"];
        let cli_alias = Cli::try_parse_from(args_alias).expect("parse init-hooks alias");
        match cli_alias.command {
            Some(Commands::InitSkill { hooks, .. }) => {
                assert!(hooks);
            }
            _ => panic!("Expected Commands::InitSkill via alias"),
        }

        // Test execution with temp directory
        let temp_dir = tempfile::tempdir().unwrap();
        let target_str = temp_dir.path().join("skills/agent-ooo");
        let target_path_str = target_str.to_string_lossy().to_string();

        // 1. Initial generation
        handle_init_skill_with_base(
            Some(&target_path_str),
            "antigravity",
            false,
            false,
            false,
            temp_dir.path(),
        )
        .expect("write skill to temp dir");

        let generated_skill = target_str.join("SKILL.md");
        assert!(generated_skill.exists());
        let content = std::fs::read_to_string(&generated_skill).unwrap();
        assert!(content.contains("name: agent-ooo"));
        assert!(content.contains("## 1. Operational triggers and treatment menu"));

        // 2. Overwrite without force fails
        let err = handle_init_skill_with_base(
            Some(&target_path_str),
            "antigravity",
            false,
            false,
            false,
            temp_dir.path(),
        );
        assert!(err.is_err());

        // 3. Overwrite with force succeeds
        handle_init_skill_with_base(
            Some(&target_path_str),
            "antigravity",
            false,
            true,
            false,
            temp_dir.path(),
        )
        .expect("overwrite with force");

        // 4. Test git hook generation when .git is present
        let git_dir = temp_dir.path().join(".git");
        std::fs::create_dir_all(&git_dir).unwrap();

        handle_init_skill_with_base(
            Some(&target_path_str),
            "all",
            true,
            true,
            false,
            temp_dir.path(),
        )
        .expect("write hooks");

        let pre_push = git_dir.join("hooks").join("pre-push");
        assert!(pre_push.exists());
        let hook_content = std::fs::read_to_string(&pre_push).unwrap();
        assert!(hook_content.contains("ooo hook check"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::metadata(&pre_push).unwrap().permissions();
            assert_ne!(perms.mode() & 0o111, 0, "hook must be executable");
        }
    }

    #[test]
    fn test_cli_hook_subcommands_parsing_and_execution() {
        let cli_install = Cli::try_parse_from([
            "ooo",
            "hook",
            "install",
            "--warn-only",
            "--force",
            "--path",
            "/tmp/repo",
        ])
        .expect("parse hook install");
        match cli_install.command {
            Some(Commands::Hook {
                action:
                    hook::HookAction::Install {
                        pre_commit,
                        warn_only,
                        force,
                        path,
                    },
            }) => {
                assert!(!pre_commit);
                assert!(warn_only);
                assert!(force);
                assert_eq!(path, Some("/tmp/repo".to_string()));
            }
            _ => panic!("Expected Commands::Hook Install"),
        }

        let cli_status = Cli::try_parse_from(["ooo", "hook", "status"]).expect("parse hook status");
        assert!(matches!(
            cli_status.command,
            Some(Commands::Hook {
                action: hook::HookAction::Status {
                    pre_commit: false,
                    path: None
                }
            })
        ));

        let cli_uninstall = Cli::try_parse_from(["ooo", "hook", "uninstall", "--force"])
            .expect("parse hook uninstall");
        assert!(matches!(
            cli_uninstall.command,
            Some(Commands::Hook {
                action: hook::HookAction::Uninstall {
                    pre_commit: false,
                    force: true,
                    path: None
                }
            })
        ));

        let cli_check = Cli::try_parse_from([
            "ooo",
            "hook",
            "check",
            "--warn-only",
            "--stdin",
            "--range",
            "origin/main..HEAD",
        ])
        .expect("parse hook check");
        match cli_check.command {
            Some(Commands::Hook {
                action:
                    hook::HookAction::Check {
                        pre_commit,
                        warn_only,
                        range,
                        stdin,
                        format,
                        path,
                    },
            }) => {
                assert!(!pre_commit);
                assert!(warn_only);
                assert_eq!(range, Some("origin/main..HEAD".to_string()));
                assert!(stdin);
                assert_eq!(format, OutputFormat::Text);
                assert_eq!(path, None);
            }
            _ => panic!("Expected Commands::Hook Check"),
        }

        let cli_check_sarif =
            Cli::try_parse_from(["ooo", "hook", "check", "--pre-commit", "--format", "sarif"])
                .expect("parse hook check --format sarif");
        assert!(matches!(
            cli_check_sarif.command,
            Some(Commands::Hook {
                action: hook::HookAction::Check {
                    pre_commit: true,
                    warn_only: false,
                    range: None,
                    stdin: false,
                    format: OutputFormat::Sarif,
                    path: None
                }
            })
        ));

        // Pre-commit CLI flag parsing across install, status, uninstall, check
        let cli_pc_install =
            Cli::try_parse_from(["ooo", "hook", "install", "--pre-commit", "--warn-only"])
                .expect("parse hook install --pre-commit");
        assert!(matches!(
            cli_pc_install.command,
            Some(Commands::Hook {
                action: hook::HookAction::Install {
                    pre_commit: true,
                    warn_only: true,
                    force: false,
                    path: None
                }
            })
        ));

        let cli_pc_status = Cli::try_parse_from(["ooo", "hook", "status", "--pre-commit"])
            .expect("parse hook status --pre-commit");
        assert!(matches!(
            cli_pc_status.command,
            Some(Commands::Hook {
                action: hook::HookAction::Status {
                    pre_commit: true,
                    path: None
                }
            })
        ));

        let cli_pc_uninstall = Cli::try_parse_from(["ooo", "hook", "uninstall", "--pre-commit"])
            .expect("parse hook uninstall --pre-commit");
        assert!(matches!(
            cli_pc_uninstall.command,
            Some(Commands::Hook {
                action: hook::HookAction::Uninstall {
                    pre_commit: true,
                    force: false,
                    path: None
                }
            })
        ));

        let cli_pc_check = Cli::try_parse_from(["ooo", "hook", "check", "--pre-commit"])
            .expect("parse hook check --pre-commit");
        assert!(matches!(
            cli_pc_check.command,
            Some(Commands::Hook {
                action: hook::HookAction::Check {
                    pre_commit: true,
                    warn_only: false,
                    range: None,
                    stdin: false,
                    format: OutputFormat::Text,
                    path: None
                }
            })
        ));

        // End-to-end execution via handle_hook_command on a temporary repo
        let temp_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp_dir.path().join(".git")).unwrap();
        let path_str = temp_dir.path().to_string_lossy().to_string();

        hook::handle_hook_command(&hook::HookAction::Install {
            pre_commit: false,
            warn_only: true,
            force: false,
            path: Some(path_str.clone()),
        })
        .expect("install warn-only hook");

        let hook_file = temp_dir.path().join(".git/hooks/pre-push");
        let script = std::fs::read_to_string(&hook_file).unwrap();
        assert!(script.contains("ooo hook check --warn-only --stdin"));

        hook::handle_hook_command(&hook::HookAction::Status {
            pre_commit: false,
            path: Some(path_str.clone()),
        })
        .expect("status hook");

        hook::handle_hook_command(&hook::HookAction::Check {
            pre_commit: false,
            warn_only: false,
            range: None,
            stdin: false,
            format: OutputFormat::Text,
            path: Some(path_str.clone()),
        })
        .expect("check clean temp repo");

        hook::handle_hook_command(&hook::HookAction::Uninstall {
            pre_commit: false,
            force: false,
            path: Some(path_str.clone()),
        })
        .expect("uninstall hook");
        assert!(!hook_file.exists());

        // Pre-commit lifecycle via handle_hook_command
        hook::handle_hook_command(&hook::HookAction::Install {
            pre_commit: true,
            warn_only: false,
            force: false,
            path: Some(path_str.clone()),
        })
        .expect("install pre-commit hook");
        let pre_commit_file = temp_dir.path().join(".git/hooks/pre-commit");
        let pc_script = std::fs::read_to_string(&pre_commit_file).unwrap();
        assert!(pc_script.contains("ooo hook check --pre-commit"));

        hook::handle_hook_command(&hook::HookAction::Status {
            pre_commit: true,
            path: Some(path_str.clone()),
        })
        .expect("status pre-commit hook");

        hook::handle_hook_command(&hook::HookAction::Check {
            pre_commit: true,
            warn_only: false,
            range: None,
            stdin: false,
            format: OutputFormat::Text,
            path: Some(path_str.clone()),
        })
        .expect("check pre-commit clean temp repo");

        hook::handle_hook_command(&hook::HookAction::Uninstall {
            pre_commit: true,
            force: false,
            path: Some(path_str),
        })
        .expect("uninstall pre-commit hook");
        assert!(!pre_commit_file.exists());
    }

    #[test]
    fn crate_package_metadata_is_populated() {
        assert_eq!(env!("CARGO_PKG_NAME"), "agent-ooo");
        assert!(!env!("CARGO_PKG_VERSION").is_empty());
        assert!(!env!("CARGO_PKG_REPOSITORY").is_empty());
        assert!(!env!("CARGO_PKG_HOMEPAGE").is_empty());
        assert!(!env!("CARGO_PKG_DESCRIPTION").is_empty());
    }

    fn repo_root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("resolve workspace root from CARGO_MANIFEST_DIR")
            .to_path_buf()
    }

    #[cfg(unix)]
    fn host_archive_name() -> Option<&'static str> {
        let os_out = std::process::Command::new("uname")
            .arg("-s")
            .output()
            .expect("run uname -s");
        let arch_out = std::process::Command::new("uname")
            .arg("-m")
            .output()
            .expect("run uname -m");
        let os = String::from_utf8_lossy(&os_out.stdout).trim().to_string();
        let arch = String::from_utf8_lossy(&arch_out.stdout).trim().to_string();
        match (os.as_str(), arch.as_str()) {
            ("Darwin", "arm64" | "aarch64") => Some("agent-ooo-aarch64-apple-darwin.tar.gz"),
            ("Linux", "x86_64" | "amd64") => Some("agent-ooo-x86_64-unknown-linux-gnu.tar.gz"),
            ("Linux", "aarch64" | "arm64") => Some("agent-ooo-aarch64-unknown-linux-gnu.tar.gz"),
            _ => None,
        }
    }

    #[cfg(unix)]
    fn compute_file_sha256(path: &std::path::Path) -> String {
        let output = if let Ok(out) = std::process::Command::new("sha256sum").arg(path).output() {
            if out.status.success() {
                out
            } else {
                std::process::Command::new("shasum")
                    .args(["-a", "256"])
                    .arg(path)
                    .output()
                    .expect("run shasum -a 256")
            }
        } else {
            std::process::Command::new("shasum")
                .args(["-a", "256"])
                .arg(path)
                .output()
                .expect("run shasum -a 256")
        };
        assert!(
            output.status.success(),
            "sha256 computation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        stdout
            .split_whitespace()
            .next()
            .expect("parse sha256 digest")
            .to_lowercase()
    }

    #[cfg(unix)]
    fn create_mock_release_archive(staging_dir: &std::path::Path, archive_path: &std::path::Path) {
        std::fs::create_dir_all(staging_dir).expect("create staging dir");
        for bin in ["agent-ooo", "ooo", "agent-ooo-mcp"] {
            let bin_path = staging_dir.join(bin);
            std::fs::write(
                &bin_path,
                format!("#!/bin/sh\necho \"{} 0.0.0-test\"\n", bin),
            )
            .expect("write dummy binary");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = std::fs::metadata(&bin_path)
                    .expect("metadata")
                    .permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&bin_path, perms).expect("chmod dummy binary");
            }
        }
        let tar_status = std::process::Command::new("tar")
            .arg("-czf")
            .arg(archive_path)
            .arg("-C")
            .arg(staging_dir)
            .args(["agent-ooo", "ooo", "agent-ooo-mcp"])
            .status()
            .expect("run tar");
        assert!(tar_status.success(), "tar failed to create mock archive");
    }

    #[cfg(unix)]
    #[test]
    fn test_install_sh_syntax_and_help() {
        let root = repo_root();
        let installer = root.join("install.sh");
        assert!(installer.exists(), "install.sh must exist at repo root");

        let syntax = std::process::Command::new("sh")
            .arg("-n")
            .arg(&installer)
            .output()
            .expect("run sh -n install.sh");
        assert!(
            syntax.status.success(),
            "sh -n install.sh failed: {}",
            String::from_utf8_lossy(&syntax.stderr)
        );

        let help = std::process::Command::new("sh")
            .arg(&installer)
            .arg("--help")
            .output()
            .expect("run sh install.sh --help");
        assert!(help.status.success(), "install.sh --help must exit 0");
        let stdout = String::from_utf8_lossy(&help.stdout);
        assert!(
            stdout.contains("Usage:"),
            "help output should include Usage:"
        );
        assert!(stdout.contains("--version"));
        assert!(stdout.contains("--install-dir"));
        assert!(stdout.contains("--base-url"));
    }

    #[cfg(unix)]
    #[test]
    fn test_install_sh_e2e_checksum_and_fallback() {
        let Some(archive_name) = host_archive_name() else {
            return;
        };

        let root = repo_root();
        let installer = root.join("install.sh");
        let temp = tempfile::tempdir().expect("create tempdir");
        let repo_dir = temp.path().join("release");
        let staging_dir = temp.path().join("staging");
        std::fs::create_dir_all(&repo_dir).expect("create release dir");

        let archive_path = repo_dir.join(archive_name);
        create_mock_release_archive(&staging_dir, &archive_path);
        let digest = compute_file_sha256(&archive_path);
        let base_url = format!("file://{}", repo_dir.display());

        // 1. Verify happy path with <archive>.sha256
        let sha_file = repo_dir.join(format!("{}.sha256", archive_name));
        std::fs::write(&sha_file, format!("{}  {}\n", digest, archive_name))
            .expect("write .sha256 file");

        let dest_sha = temp.path().join("dest_sha");
        let run_sha = std::process::Command::new("sh")
            .arg(&installer)
            .args(["--base-url", &base_url])
            .arg("--install-dir")
            .arg(&dest_sha)
            .output()
            .expect("run install.sh with .sha256");
        assert!(
            run_sha.status.success(),
            "install.sh failed with .sha256: stdout={}, stderr={}",
            String::from_utf8_lossy(&run_sha.stdout),
            String::from_utf8_lossy(&run_sha.stderr)
        );
        for bin in ["agent-ooo", "ooo", "agent-ooo-mcp"] {
            let installed = dest_sha.join(bin);
            assert!(installed.is_file(), "{} should be installed", bin);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&installed)
                    .expect("metadata")
                    .permissions()
                    .mode();
                assert_ne!(mode & 0o111, 0, "{} must be executable", bin);
            }
        }

        // 2. Verify SHA256SUMS fallback when .sha256 is absent
        std::fs::remove_file(&sha_file).expect("remove .sha256 file");
        let sums_file = repo_dir.join("SHA256SUMS");
        let decoy_digest = "a".repeat(64);
        std::fs::write(
            &sums_file,
            format!(
                "{}  {}.extra\n{}  {}\n",
                decoy_digest, archive_name, digest, archive_name
            ),
        )
        .expect("write SHA256SUMS");

        let dest_sums = temp.path().join("dest_sums");
        let run_sums = std::process::Command::new("sh")
            .arg(&installer)
            .args(["--base-url", &base_url])
            .arg("--install-dir")
            .arg(&dest_sums)
            .output()
            .expect("run install.sh with SHA256SUMS fallback");
        assert!(
            run_sums.status.success(),
            "install.sh failed with SHA256SUMS: stdout={}, stderr={}",
            String::from_utf8_lossy(&run_sums.stdout),
            String::from_utf8_lossy(&run_sums.stderr)
        );
        for bin in ["agent-ooo", "ooo", "agent-ooo-mcp"] {
            assert!(
                dest_sums.join(bin).is_file(),
                "{} should be installed via SHA256SUMS",
                bin
            );
        }

        // 3. Verify checksum mismatch aborts without installing binaries
        std::fs::remove_file(&sums_file).expect("remove SHA256SUMS");
        let tampered_digest = if let Some(rest) = digest.strip_prefix('0') {
            format!("f{}", rest)
        } else {
            format!("0{}", &digest[1..])
        };
        std::fs::write(
            &sha_file,
            format!("{}  {}\n", tampered_digest, archive_name),
        )
        .expect("write tampered .sha256");

        let dest_bad = temp.path().join("dest_bad");
        let run_bad = std::process::Command::new("sh")
            .arg(&installer)
            .args(["--base-url", &base_url])
            .arg("--install-dir")
            .arg(&dest_bad)
            .output()
            .expect("run install.sh with tampered .sha256");
        assert!(
            !run_bad.status.success(),
            "install.sh must fail on checksum mismatch"
        );
        let stderr_bad = String::from_utf8_lossy(&run_bad.stderr);
        assert!(
            stderr_bad.contains("checksum mismatch"),
            "stderr should report checksum mismatch, got: {}",
            stderr_bad
        );
        for bin in ["agent-ooo", "ooo", "agent-ooo-mcp"] {
            assert!(
                !dest_bad.join(bin).exists(),
                "{} must not be installed on checksum mismatch",
                bin
            );
        }

        // 4. Verify missing checksum sources fail closed
        std::fs::remove_file(&sha_file).expect("remove tampered .sha256");
        let dest_missing = temp.path().join("dest_missing");
        let run_missing = std::process::Command::new("sh")
            .arg(&installer)
            .args(["--base-url", &base_url])
            .arg("--install-dir")
            .arg(&dest_missing)
            .output()
            .expect("run install.sh without checksum files");
        assert!(
            !run_missing.status.success(),
            "install.sh must fail closed when checksum files are unavailable"
        );
        for bin in ["agent-ooo", "ooo", "agent-ooo-mcp"] {
            assert!(!dest_missing.join(bin).exists());
        }
    }

    #[test]
    fn test_release_targets_consistent_across_distribution_files() {
        let root = repo_root();
        let ci_yml =
            std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci.yml");
        let release_yml = std::fs::read_to_string(root.join(".github/workflows/release.yml"))
            .expect("read release.yml");
        let formula_rb = std::fs::read_to_string(root.join("Formula/agent-ooo.rb"))
            .expect("read Formula/agent-ooo.rb");
        let action_yml = std::fs::read_to_string(root.join("action.yml")).expect("read action.yml");

        for target in [
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
        ] {
            assert!(
                release_yml.contains(target),
                "release.yml missing target {}",
                target
            );
            assert!(
                formula_rb.contains(target),
                "Formula/agent-ooo.rb missing target {}",
                target
            );
            assert!(
                action_yml.contains(target),
                "action.yml missing target {}",
                target
            );
        }

        assert!(release_yml.contains("x86_64-pc-windows-msvc"));
        assert!(release_yml.contains("agent-ooo-x86_64-pc-windows-msvc.zip"));
        assert!(release_yml.contains("runner.os == 'Windows'"));
        assert!(ci_yml.contains("x86_64-pc-windows-msvc"));
        assert!(action_yml.contains("x86_64-pc-windows-msvc"));
        assert!(action_yml.contains("agent-ooo-x86_64-pc-windows-msvc.zip"));

        assert!(release_yml.contains("ubuntu-24.04-arm"));
        assert!(release_yml.contains("runner.os == 'Linux'"));
        assert!(release_yml.contains("runner.os == 'macOS'"));
        assert!(release_yml.contains("SHA256SUMS"));
        assert!(release_yml.contains(".sha256"));
    }

    #[test]
    fn test_cli_update_flag_parsing() {
        let bare = Cli::try_parse_from(["ooo", "update"]).expect("parse bare update");
        assert!(matches!(
            bare.command,
            Some(Commands::Update {
                check: false,
                version: None,
            })
        ));

        let with_flags =
            Cli::try_parse_from(["agent-ooo", "update", "--check", "--version", "v0.6.0"])
                .expect("parse update --check --version");
        assert!(matches!(
            with_flags.command,
            Some(Commands::Update {
                check: true,
                version: Some(ref ver),
            }) if ver == "v0.6.0"
        ));
    }

    #[test]
    fn test_ci_and_release_publish_gates_configured() {
        let root = repo_root();
        let ci_yml =
            std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci.yml");
        let release_yml = std::fs::read_to_string(root.join(".github/workflows/release.yml"))
            .expect("read release.yml");

        for expected in [
            "cargo package -p agent-ooo-core --locked",
            "cargo package --list -p agent-ooo --locked",
            "cargo package --list -p agent-ooo-mcp --locked",
        ] {
            assert!(
                ci_yml.contains(expected),
                "ci.yml missing crate packaging verification `{}`",
                expected
            );
        }

        for expected in [
            "publish-crates:",
            "needs: create-release",
            "CARGO_REGISTRY_TOKEN",
            "cargo publish -p",
            "--locked",
            "agent-ooo-core",
            "agent-ooo",
            "agent-ooo-mcp",
            "publish-mcp-registry:",
            "needs: [create-release, publish-crates]",
            "id-token: write",
            "mcp-publisher",
            "cosign verify-blob",
            "mcp-publisher validate server.json",
            "mcp-publisher login github-oidc",
            "mcp-publisher publish server.json",
        ] {
            assert!(
                release_yml.contains(expected),
                "release.yml missing publish gate requirement `{}`",
                expected
            );
        }
    }

    #[test]
    fn test_workspace_release_version_consistency() {
        let root = repo_root();
        let cargo_toml_path = root.join("Cargo.toml");
        let changelog_path = root.join("CHANGELOG.md");
        if !cargo_toml_path.exists() || !changelog_path.exists() {
            return;
        }

        let pkg_version = env!("CARGO_PKG_VERSION");
        let cargo_toml =
            std::fs::read_to_string(&cargo_toml_path).expect("read workspace Cargo.toml");
        let core_dep_line = cargo_toml
            .lines()
            .find(|line| line.trim_start().starts_with("agent-ooo-core"))
            .expect("find agent-ooo-core in workspace Cargo.toml");
        let expected_version_fragment = format!("version = \"{}\"", pkg_version);
        assert!(
            core_dep_line.contains(&expected_version_fragment),
            "workspace dependency agent-ooo-core line `{}` should contain `{}`",
            core_dep_line,
            expected_version_fragment
        );

        let changelog = std::fs::read_to_string(&changelog_path).expect("read CHANGELOG.md");
        let expected_heading = format!("## [{}]", pkg_version);
        assert!(
            changelog.contains(&expected_heading),
            "CHANGELOG.md should contain release section `{}`",
            expected_heading
        );

        let server_json_path = root.join("server.json");
        if server_json_path.exists() {
            let server_raw = std::fs::read_to_string(&server_json_path).expect("read server.json");
            let server_json: serde_json::Value =
                serde_json::from_str(&server_raw).expect("parse server.json");
            assert_eq!(
                server_json.get("version").and_then(|v| v.as_str()),
                Some(pkg_version),
                "server.json top-level version should match CARGO_PKG_VERSION"
            );
            let pkg0_version = server_json
                .get("packages")
                .and_then(|p| p.as_array())
                .and_then(|arr| arr.first())
                .and_then(|pkg| pkg.get("version"))
                .and_then(|v| v.as_str());
            assert_eq!(
                pkg0_version,
                Some(pkg_version),
                "server.json packages[0].version should match CARGO_PKG_VERSION"
            );
        }

        let expected_action_pin = format!("mrtibbets/agent-ooo@v{}", pkg_version);
        let readme_path = root.join("README.md");
        if readme_path.exists() {
            let readme = std::fs::read_to_string(&readme_path).expect("read README.md");
            assert!(
                readme.contains(&expected_action_pin),
                "README.md should contain CI action pin `{}`",
                expected_action_pin
            );
        }

        let skill_path = root.join("skills/agent-ooo/SKILL.md");
        if skill_path.exists() {
            let skill_md =
                std::fs::read_to_string(&skill_path).expect("read skills/agent-ooo/SKILL.md");
            assert!(
                skill_md.contains(&expected_action_pin),
                "skills/agent-ooo/SKILL.md should contain CI action pin `{}`",
                expected_action_pin
            );
        }
    }

    #[test]
    fn test_cli_custom_rules_in_place_detox_and_vitals_card() {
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
name = "slack_bot_token"
prefix = "xoxb-"
pattern = 'xoxb-[0-9A-Za-z-]{20,}'
"#,
        )
        .unwrap();

        let transcript = dir.path().join("session.jsonl");
        let rk = concat!("rk_live_", "1234567890abcdef");
        let slack = concat!("xoxb-", "1234567890-abcdefghij");
        std::fs::write(
            &transcript,
            format!("{{\"source\":\"USER\",\"content\":\"keys: {rk} and {slack}\"}}\n"),
        )
        .unwrap();

        let rules = agent_ooo_core::detox::rules::CustomRuleSet::load_from_workspace(dir.path())
            .expect("load custom rules");

        // 1. Checkin --card helper path sees custom secrets
        let metrics = parser::parse_transcript(&transcript).expect("parse transcript");
        let receipt = triage::calculate_triage(&transcript, metrics);
        let pre_scan = agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(
            &transcript,
            &rules,
        )
        .expect("scan transcript with custom rules");
        assert_eq!(pre_scan.distinct_secrets, 2);
        let rendered_card = card::render_vitals_card(&receipt, &pre_scan);
        assert!(rendered_card.contains("2 distinct"));

        // 2. handle_detox_in_place scrubs custom secrets with backup verification
        let transcript_str = transcript.to_string_lossy().to_string();
        handle_detox_in_place(Some(&transcript_str), true, false, true, true, &rules)
            .expect("in-place redaction with custom rules");

        let scrubbed = std::fs::read_to_string(&transcript).expect("read scrubbed transcript");
        assert!(!scrubbed.contains(rk));
        assert!(!scrubbed.contains(slack));
        assert!(scrubbed.contains("[REDACTED_SECRET]"));
        assert!(dir.path().join("session.jsonl.bak").is_file());
    }

    #[test]
    fn test_cli_10_harnesses_and_subagent_rollup_rendering() {
        assert_eq!(doctor::SUPPORTED_HARNESSES.len(), 10);
        assert!(doctor::SUPPORTED_HARNESSES.contains(&"Gemini CLI"));
        assert!(doctor::SUPPORTED_HARNESSES.contains(&"Zed AI"));
        assert!(doctor::SUPPORTED_HARNESSES.contains(&"OpenCode"));

        let dir = tempfile::TempDir::new().unwrap();
        let parent_path = dir.path().join("parent-1.jsonl");
        let child_path = dir.path().join("parent-1/subagents/agent-child-1.jsonl");
        std::fs::create_dir_all(child_path.parent().unwrap()).unwrap();

        std::fs::write(
            &parent_path,
            concat!(
                r#"{"type":"user","message":{"role":"user","content":"Delegate"}}"#,
                "\n",
                r#"{"type":"assistant","message":{"role":"assistant","model":"claude-3-5-sonnet","usage":{"input_tokens":100000,"output_tokens":10000},"content":[{"type":"tool_use","id":"t1","name":"Task","input":{"prompt":"work"}}]}}"#,
                "\n"
            ),
        )
        .unwrap();
        std::fs::write(
            &child_path,
            concat!(
                r#"{"type":"user","message":{"role":"user","content":"Work"}}"#,
                "\n",
                r#"{"type":"assistant","message":{"role":"assistant","model":"gemini-2.5-flash","usage":{"input_tokens":100000,"output_tokens":10000},"content":"done"}}"#,
                "\n"
            ),
        )
        .unwrap();

        let child_metrics = parser::parse_transcript(&child_path).unwrap();
        let child_receipt = triage::calculate_triage(&child_path, child_metrics);
        assert_eq!(child_receipt.parent_session_id.as_deref(), Some("parent-1"));

        let candidates = vec![
            discovery::SessionCandidate {
                path: parent_path.clone(),
                modified: std::time::SystemTime::UNIX_EPOCH,
                agent_type: "Claude Code".to_string(),
                size_bytes: 100,
            },
            discovery::SessionCandidate {
                path: child_path.clone(),
                modified: std::time::SystemTime::UNIX_EPOCH,
                agent_type: "Claude Code".to_string(),
                size_bytes: 100,
            },
        ];

        let fleet_report = fleet::analyze_candidates(&candidates, 100);
        assert_eq!(
            fleet_report.subagent_rollup.parent_sessions_with_subagents,
            1
        );
        assert_eq!(fleet_report.subagent_rollup.total_subagent_sessions, 1);
        print_fleet_report(&fleet_report);

        let doctor_report = doctor::diagnose_candidates(&candidates, 100);
        print_doctor_report(&doctor_report);
    }

    #[test]
    fn test_cli_detox_in_place_json_and_opencode_split_storage() {
        let dir = tempfile::TempDir::new().unwrap();
        let rules = agent_ooo_core::detox::rules::CustomRuleSet::empty();

        // 1. Gemini CLI pretty-printed .json
        let gem_path = dir.path().join("session-gem-cli.json");
        let raw_ant = concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWx");
        std::fs::write(
            &gem_path,
            format!(
                "{{\n  \"sessionId\": \"gem-cli-1\",\n  \"messages\": [\n    {{\"type\": \"gemini\", \"content\": \"secret={raw_ant}\"}}\n  ]\n}}\n"
            ),
        )
        .unwrap();
        handle_detox_in_place_with_format(
            Some(&gem_path.to_string_lossy()),
            true,
            false,
            true,
            OutputFormat::Json,
            dir.path(),
            &rules,
        )
        .expect("Gemini CLI JSON in-place detox");
        assert!(dir.path().join("session-gem-cli.json.bak").is_file());
        let gem_post =
            agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(&gem_path, &rules)
                .unwrap();
        assert_eq!(gem_post.total_occurrences, 0);

        // 2. Zed AI pretty-printed .json (SARIF format)
        let zed_path = dir.path().join("zed-thread.json");
        let raw_aws = concat!("AKIA", "ABCDEFGHIJKLMNOP");
        std::fs::write(
            &zed_path,
            format!(
                "{{\n  \"thread\": {{\n    \"id\": \"zed-t1\",\n    \"messages\": [\n      {{\"role\": \"user\", \"segments\": [{{\"type\": \"text\", \"text\": \"aws={raw_aws}\"}}]}}\n    ]\n  }}\n}}\n"
            ),
        )
        .unwrap();
        handle_detox_in_place_with_format(
            Some(&zed_path.to_string_lossy()),
            true,
            false,
            true,
            OutputFormat::Sarif,
            dir.path(),
            &rules,
        )
        .expect("Zed AI JSON in-place detox SARIF");
        assert!(dir.path().join("zed-thread.json.bak").is_file());
        let zed_post =
            agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(&zed_path, &rules)
                .unwrap();
        assert_eq!(zed_post.total_occurrences, 0);

        // 3. OpenCode split-storage session
        let oc_storage = dir.path().join("opencode/storage");
        let ses_path = oc_storage.join("session/proj-x/ses_cli_1.json");
        let msg_dir = oc_storage.join("message/ses_cli_1");
        let part_dir = oc_storage.join("part/msg_001");
        std::fs::create_dir_all(ses_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&msg_dir).unwrap();
        std::fs::create_dir_all(&part_dir).unwrap();

        let msg_path = msg_dir.join("msg_001.json");
        let prt_path = part_dir.join("prt_001.json");
        let raw_gh = concat!("ghp_", "abcdefghijklmnopqrstuvwxyz0123456789");

        std::fs::write(
            &ses_path,
            r#"{"id":"ses_cli_1","modelID":"claude-3-5-sonnet"}"#,
        )
        .unwrap();
        std::fs::write(
            &msg_path,
            r#"{"id":"msg_001","sessionID":"ses_cli_1","role":"assistant"}"#,
        )
        .unwrap();
        std::fs::write(
            &prt_path,
            format!(
                "{{\n  \"id\": \"prt_001\",\n  \"messageID\": \"msg_001\",\n  \"sessionID\": \"ses_cli_1\",\n  \"type\": \"tool\",\n  \"state\": {{\"output\": \"gh={raw_gh}\"}}\n}}\n"
            ),
        )
        .unwrap();

        handle_detox_in_place_with_format(
            Some(&ses_path.to_string_lossy()),
            true,
            false,
            true,
            OutputFormat::Json,
            dir.path(),
            &rules,
        )
        .expect("OpenCode split-storage in-place detox");
        assert!(!ses_path.with_file_name("ses_cli_1.json.bak").exists());
        assert!(!msg_path.with_file_name("msg_001.json.bak").exists());
        assert!(prt_path.with_file_name("prt_001.json.bak").is_file());

        let oc_post =
            agent_ooo_core::detox::sanitizer::scan_transcript_secrets_with_rules(&ses_path, &rules)
                .unwrap();
        assert_eq!(oc_post.total_occurrences, 0);
    }

    #[test]
    fn test_cli_checkin_trend_flag_parsing_validation_and_gate_emission() {
        let cli_trend = Cli::try_parse_from([
            "ooo",
            "checkin",
            "--all",
            "--trend",
            "--json",
            "--no-save",
            "--history",
            "/tmp/fleet.jsonl",
            "--max-avg-rot",
            "4.5",
            "--max-rot",
            "8.0",
            "--max-rot-delta",
            "1.5",
            "--max-loop-locks",
            "2",
            "--max-loop-lock-delta",
            "1",
            "--max-spend-usd",
            "12.5",
            "--max-spend-delta-usd",
            "3.0",
            "--max-tokens-delta",
            "500000",
        ])
        .expect("parse checkin --all --trend");

        match cli_trend.command {
            Some(Commands::Checkin {
                all,
                json,
                trend,
                history,
                no_save,
                max_avg_rot,
                max_rot,
                max_rot_delta,
                max_loop_locks,
                max_loop_lock_delta,
                max_spend_usd,
                max_spend_delta_usd,
                max_tokens_delta,
                ..
            }) => {
                assert!(all);
                assert!(json);
                assert!(trend);
                assert_eq!(history.as_deref(), Some("/tmp/fleet.jsonl"));
                assert!(no_save);
                assert_eq!(max_avg_rot, Some(4.5));
                assert_eq!(max_rot, Some(8.0));
                assert_eq!(max_rot_delta, Some(1.5));
                assert_eq!(max_loop_locks, Some(2));
                assert_eq!(max_loop_lock_delta, Some(1));
                assert_eq!(max_spend_usd, Some(12.5));
                assert_eq!(max_spend_delta_usd, Some(3.0));
                assert_eq!(max_tokens_delta, Some(500_000));
            }
            _ => panic!("Expected Commands::Checkin"),
        }

        // Validation error cases
        let empty = trend::TrendThresholds::default();
        assert!(validate_checkin_trend_flags(true, true, true, true, &empty).is_ok());

        let err_trend_without_all =
            validate_checkin_trend_flags(false, true, false, false, &empty).unwrap_err();
        assert!(err_trend_without_all
            .to_string()
            .contains("--trend requires --all"));

        let err_history_without_trend =
            validate_checkin_trend_flags(true, false, true, false, &empty).unwrap_err();
        assert!(err_history_without_trend
            .to_string()
            .contains("--history requires --trend"));

        let err_nosave_without_trend =
            validate_checkin_trend_flags(true, false, false, true, &empty).unwrap_err();
        assert!(err_nosave_without_trend
            .to_string()
            .contains("--no-save requires --trend"));

        let with_limit = trend::TrendThresholds {
            max_avg_rot: Some(5.0),
            ..Default::default()
        };
        let err_limit_without_trend =
            validate_checkin_trend_flags(true, false, false, false, &with_limit).unwrap_err();
        assert!(err_limit_without_trend
            .to_string()
            .contains("--max-* regression gate flags require --trend"));

        let neg_limit = trend::TrendThresholds {
            max_avg_rot: Some(-1.0),
            ..Default::default()
        };
        assert!(validate_checkin_trend_flags(true, true, false, false, &neg_limit).is_err());

        // Gate failure behavior and JSON serialization
        let dir = tempfile::TempDir::new().unwrap();
        let history_path = trend::default_history_path(dir.path());
        let report_pass = fleet::analyze_candidates(&[], 10);
        let pass_trend = trend::evaluate_fleet_trend_from_report(
            report_pass,
            &history_path,
            true,
            trend::TrendThresholds {
                max_avg_rot: Some(5.0),
                ..Default::default()
            },
            Some(1_700_000_000),
        )
        .unwrap();
        assert!(emit_fleet_trend_report(&pass_trend, true).is_ok());
        assert!(emit_fleet_trend_report(&pass_trend, false).is_ok());

        // Failing gate emits report and returns Err
        let mut failing_fleet = fleet::analyze_candidates(&[], 10);
        failing_fleet.avg_rot_index = 6.5;
        failing_fleet.max_rot_index = 8.0;
        failing_fleet.loop_lock_sessions = 2;
        let fail_trend = trend::evaluate_fleet_trend_from_report(
            failing_fleet,
            &history_path,
            false,
            trend::TrendThresholds {
                max_avg_rot: Some(4.0),
                max_loop_locks: Some(1),
                ..Default::default()
            },
            Some(1_700_000_100),
        )
        .unwrap();
        assert!(!fail_trend.gate.passed);
        assert_eq!(fail_trend.gate.violations.len(), 2);

        let json_serialized = serde_json::to_string_pretty(&fail_trend).unwrap();
        let reparsed: serde_json::Value = serde_json::from_str(&json_serialized).unwrap();
        assert_eq!(reparsed["gate"]["passed"], false);
        assert_eq!(reparsed["gate"]["violations"].as_array().unwrap().len(), 2);

        let gate_err_json = emit_fleet_trend_report(&fail_trend, true).unwrap_err();
        assert!(gate_err_json
            .to_string()
            .contains("Fleet regression gate failed (2 violation(s))."));
        let gate_err_text = emit_fleet_trend_report(&fail_trend, false).unwrap_err();
        assert!(gate_err_text
            .to_string()
            .contains("Fleet regression gate failed (2 violation(s))."));
    }
}
