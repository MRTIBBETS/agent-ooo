use agent_ooo_core::discharge::canary::CanaryStatus;
use agent_ooo_core::discharge::gate::{
    evaluate_pre_commit_gate, evaluate_pre_push_gate, parse_pre_push_ranges, CanaryGateReport,
    GateMode, GateOutcome,
};
use clap::Subcommand;
use colored::Colorize;
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const PRE_PUSH_MARKER: &str = "# Agent OOO Git Pre-Push Canary Gate";
pub const PRE_COMMIT_MARKER: &str = "# Agent OOO Git Pre-Commit Secret Hygiene Gate";
const LEGACY_PRE_PUSH_MARKER: &str = "# Agent OOO Git Pre-Push Canary Hook";
const MAX_HOOK_STDIN_BYTES: u64 = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookKind {
    PrePush,
    PreCommit,
}

impl HookKind {
    pub fn from_pre_commit(pre_commit: bool) -> Self {
        if pre_commit {
            Self::PreCommit
        } else {
            Self::PrePush
        }
    }

    fn hook_filename(self) -> &'static str {
        match self {
            Self::PrePush => "pre-push",
            Self::PreCommit => "pre-commit",
        }
    }

    fn marker(self) -> &'static str {
        match self {
            Self::PrePush => PRE_PUSH_MARKER,
            Self::PreCommit => PRE_COMMIT_MARKER,
        }
    }

    fn is_managed_content(self, content: &str) -> bool {
        match self {
            Self::PrePush => {
                content.contains(PRE_PUSH_MARKER) || content.contains(LEGACY_PRE_PUSH_MARKER)
            }
            Self::PreCommit => content.contains(PRE_COMMIT_MARKER),
        }
    }
}

#[derive(Subcommand)]
pub enum HookAction {
    /// Install an Agent OOO git lifecycle gate (.git/hooks/pre-push or .git/hooks/pre-commit).
    Install {
        /// Install the pre-commit secret hygiene gate (.git/hooks/pre-commit) instead of pre-push
        #[arg(long)]
        pre_commit: bool,
        /// Report canary failures and secret leaks as warnings without blocking the git action
        #[arg(long)]
        warn_only: bool,
        /// Overwrite an existing git hook script
        #[arg(short, long)]
        force: bool,
        /// Target workspace directory containing .git (defaults to current directory)
        #[arg(short, long)]
        path: Option<String>,
    },
    /// Remove an Agent OOO git hook from .git/hooks/.
    Uninstall {
        /// Remove the pre-commit hook (.git/hooks/pre-commit) instead of pre-push
        #[arg(long)]
        pre_commit: bool,
        /// Remove the hook even if it was not created by Agent OOO
        #[arg(short, long)]
        force: bool,
        /// Target workspace directory containing .git (defaults to current directory)
        #[arg(short, long)]
        path: Option<String>,
    },
    /// Inspect git hook installation status and mode.
    Status {
        /// Inspect the pre-commit hook (.git/hooks/pre-commit) instead of pre-push
        #[arg(long)]
        pre_commit: bool,
        /// Target workspace directory containing .git (defaults to current directory)
        #[arg(short, long)]
        path: Option<String>,
    },
    /// Execute the pre-push canary or pre-commit secret hygiene gate.
    Check {
        /// Run the pre-commit secret hygiene gate against staged git index changes
        #[arg(long)]
        pre_commit: bool,
        /// Report findings as warnings instead of blocking with a non-zero exit code
        #[arg(long)]
        warn_only: bool,
        /// Explicit git commit range or SHA to scan (e.g. origin/main..HEAD)
        #[arg(long)]
        range: Option<String>,
        /// Read git pre-push ref updates from stdin (up to 64 KB)
        #[arg(long)]
        stdin: bool,
        /// Output format: text, json, or sarif
        #[arg(long, value_enum, default_value_t = crate::OutputFormat::Text)]
        format: crate::OutputFormat,
        /// Target workspace directory (defaults to current directory)
        #[arg(short, long)]
        path: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookStatus {
    pub git_present: bool,
    pub hook_path: PathBuf,
    pub installed: bool,
    pub managed_by_ooo: bool,
    pub warn_only: bool,
    pub executable: bool,
    pub checkpoint_present: bool,
}

fn resolve_base_dir(path: Option<&str>) -> anyhow::Result<PathBuf> {
    match path {
        Some(p) => Ok(PathBuf::from(p)),
        None => Ok(env::current_dir()?),
    }
}

/// Builds the POSIX/bash git hook script for `kind` invoking `ooo hook check`.
pub fn build_hook_script(kind: HookKind, warn_only: bool) -> String {
    let extra_flag = if warn_only { " --warn-only" } else { "" };
    let marker = kind.marker();
    let (description, check_args) = match kind {
        HookKind::PrePush => (
            "# Verifies checkpoint integrity, workspace diff canaries, and secret hygiene prior to push.",
            format!("{extra_flag} --stdin"),
        ),
        HookKind::PreCommit => (
            "# Scans staged git index diffs for leaked credentials prior to commit.",
            format!(" --pre-commit{extra_flag}"),
        ),
    };
    format!(
        "#!/usr/bin/env bash\n\
         {marker}\n\
         {description}\n\
         \n\
         set -euo pipefail\n\
         \n\
         if command -v ooo >/dev/null 2>&1; then\n\
             ooo hook check{check_args}\n\
         elif command -v agent-ooo >/dev/null 2>&1; then\n\
             agent-ooo hook check{check_args}\n\
         else\n\
             exit 0\n\
         fi\n"
    )
}

/// Builds the POSIX/bash git `pre-push` hook script invoking `ooo hook check`.
pub fn build_pre_push_script(warn_only: bool) -> String {
    build_hook_script(HookKind::PrePush, warn_only)
}

/// Builds the POSIX/bash git `pre-commit` hook script invoking `ooo hook check --pre-commit`.
pub fn build_pre_commit_script(warn_only: bool) -> String {
    build_hook_script(HookKind::PreCommit, warn_only)
}

/// Installs `.git/hooks/<kind>` under `base_dir` with executable permissions on Unix.
pub fn install_hook(
    base_dir: &Path,
    kind: HookKind,
    warn_only: bool,
    force: bool,
) -> anyhow::Result<PathBuf> {
    let git_dir = base_dir.join(".git");
    if !git_dir.is_dir() {
        anyhow::bail!(
            "No .git directory found at {}. Run inside a git repository.",
            base_dir.display()
        );
    }

    let hooks_dir = git_dir.join("hooks");
    std::fs::create_dir_all(&hooks_dir)?;
    let hook_name = kind.hook_filename();
    let hook_path = hooks_dir.join(hook_name);

    if hook_path.exists() && !force {
        anyhow::bail!(
            "Git {} hook already exists at {}. Pass --force to overwrite.",
            hook_name,
            hook_path.display()
        );
    }

    let hook_script = build_hook_script(kind, warn_only);
    std::fs::write(&hook_path, hook_script)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = std::fs::metadata(&hook_path)?;
        let mut perms = metadata.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&hook_path, perms)?;
    }

    Ok(hook_path)
}

/// Installs `.git/hooks/pre-push` under `base_dir` with executable permissions on Unix.
pub fn install_pre_push_hook(
    base_dir: &Path,
    warn_only: bool,
    force: bool,
) -> anyhow::Result<PathBuf> {
    install_hook(base_dir, HookKind::PrePush, warn_only, force)
}

/// Installs `.git/hooks/pre-commit` under `base_dir` with executable permissions on Unix.
pub fn install_pre_commit_hook(
    base_dir: &Path,
    warn_only: bool,
    force: bool,
) -> anyhow::Result<PathBuf> {
    install_hook(base_dir, HookKind::PreCommit, warn_only, force)
}

/// Removes `.git/hooks/<kind>` if managed by Agent OOO or if `force` is passed.
pub fn uninstall_hook(base_dir: &Path, kind: HookKind, force: bool) -> anyhow::Result<PathBuf> {
    let hook_name = kind.hook_filename();
    let hook_path = base_dir.join(".git").join("hooks").join(hook_name);
    if !hook_path.exists() {
        anyhow::bail!(
            "No git {} hook found at {}.",
            hook_name,
            hook_path.display()
        );
    }

    let content = std::fs::read_to_string(&hook_path).unwrap_or_default();
    let is_managed = kind.is_managed_content(&content);

    if !is_managed && !force {
        anyhow::bail!(
            "Hook at {} was not created by Agent OOO. Pass --force to remove it.",
            hook_path.display()
        );
    }

    std::fs::remove_file(&hook_path)?;
    Ok(hook_path)
}

/// Removes `.git/hooks/pre-push` if managed by Agent OOO or if `force` is passed.
pub fn uninstall_pre_push_hook(base_dir: &Path, force: bool) -> anyhow::Result<PathBuf> {
    uninstall_hook(base_dir, HookKind::PrePush, force)
}

/// Removes `.git/hooks/pre-commit` if managed by Agent OOO or if `force` is passed.
pub fn uninstall_pre_commit_hook(base_dir: &Path, force: bool) -> anyhow::Result<PathBuf> {
    uninstall_hook(base_dir, HookKind::PreCommit, force)
}

/// Inspects the installation and configuration status of `.git/hooks/<kind>`.
pub fn status_hook(base_dir: &Path, kind: HookKind) -> anyhow::Result<HookStatus> {
    let git_dir = base_dir.join(".git");
    let git_present = git_dir.is_dir();
    let hook_path = git_dir.join("hooks").join(kind.hook_filename());
    let installed = hook_path.exists();

    let (managed_by_ooo, warn_only, executable) = if installed {
        let content = std::fs::read_to_string(&hook_path).unwrap_or_default();
        let managed = kind.is_managed_content(&content);
        let warn = managed && content.contains("--warn-only");

        #[cfg(unix)]
        let exec = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(&hook_path)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        };
        #[cfg(not(unix))]
        let exec = true;

        (managed, warn, exec)
    } else {
        (false, false, false)
    };

    let ooo_dir = base_dir.join(".agent-ooo");
    let checkpoint_present =
        ooo_dir.join("checkpoint.capnp").exists() && ooo_dir.join("checkpoint.json").exists();

    Ok(HookStatus {
        git_present,
        hook_path,
        installed,
        managed_by_ooo,
        warn_only,
        executable,
        checkpoint_present,
    })
}

/// Inspects the installation and configuration status of `.git/hooks/pre-push`.
pub fn status_pre_push_hook(base_dir: &Path) -> anyhow::Result<HookStatus> {
    status_hook(base_dir, HookKind::PrePush)
}

/// Inspects the installation and configuration status of `.git/hooks/pre-commit`.
pub fn status_pre_commit_hook(base_dir: &Path) -> anyhow::Result<HookStatus> {
    status_hook(base_dir, HookKind::PreCommit)
}

fn read_bounded_stdin_ranges() -> anyhow::Result<Vec<String>> {
    let stdin = std::io::stdin();
    let mut limited = stdin.lock().take(MAX_HOOK_STDIN_BYTES);
    let mut raw = Vec::new();
    limited.read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw);
    Ok(parse_pre_push_ranges(&text))
}

fn gate_mode_from_warn_only(warn_only: bool) -> GateMode {
    if warn_only {
        GateMode::WarnOnly
    } else {
        GateMode::Block
    }
}

/// Runs the pre-commit secret hygiene gate against staged changes in `base_dir`.
pub fn run_hook_check_pre_commit(
    base_dir: &Path,
    warn_only: bool,
) -> anyhow::Result<CanaryGateReport> {
    run_hook_check_pre_commit_with_format(base_dir, warn_only, crate::OutputFormat::Text)
}

/// Runs the pre-commit secret hygiene gate against staged changes in `base_dir`
/// and emits output in the requested format.
pub fn run_hook_check_pre_commit_with_format(
    base_dir: &Path,
    warn_only: bool,
    format: crate::OutputFormat,
) -> anyhow::Result<CanaryGateReport> {
    let report = evaluate_pre_commit_gate(base_dir, gate_mode_from_warn_only(warn_only))?;
    emit_gate_report(HookKind::PreCommit, &report, format, base_dir)?;
    Ok(report)
}

/// Runs the pre-push canary gate against `base_dir` and prints a concise summary.
pub fn run_hook_check(
    base_dir: &Path,
    warn_only: bool,
    range: Option<&str>,
    use_stdin: bool,
) -> anyhow::Result<CanaryGateReport> {
    run_hook_check_with_format(
        base_dir,
        warn_only,
        range,
        use_stdin,
        crate::OutputFormat::Text,
    )
}

/// Runs the pre-push canary gate against `base_dir` and emits output in the requested format.
pub fn run_hook_check_with_format(
    base_dir: &Path,
    warn_only: bool,
    range: Option<&str>,
    use_stdin: bool,
    format: crate::OutputFormat,
) -> anyhow::Result<CanaryGateReport> {
    let mut push_ranges = if use_stdin {
        read_bounded_stdin_ranges()?
    } else {
        Vec::new()
    };

    if let Some(explicit_range) = range {
        let trimmed = explicit_range.trim();
        if !trimmed.is_empty() {
            push_ranges.push(trimmed.to_string());
        }
    }

    run_hook_check_with_ranges(base_dir, warn_only, &push_ranges, format)
}

fn run_hook_check_with_ranges(
    base_dir: &Path,
    warn_only: bool,
    push_ranges: &[String],
    format: crate::OutputFormat,
) -> anyhow::Result<CanaryGateReport> {
    let report =
        evaluate_pre_push_gate(base_dir, gate_mode_from_warn_only(warn_only), push_ranges)?;
    emit_gate_report(HookKind::PrePush, &report, format, base_dir)?;
    Ok(report)
}

fn gate_kind_label(kind: HookKind) -> &'static str {
    match kind {
        HookKind::PrePush => "pre-push",
        HookKind::PreCommit => "pre-commit",
    }
}

pub fn format_gate_report(
    kind: HookKind,
    report: &CanaryGateReport,
    format: crate::OutputFormat,
    workspace_root: &Path,
) -> anyhow::Result<Option<String>> {
    match format {
        crate::OutputFormat::Text => Ok(None),
        crate::OutputFormat::Json => Ok(Some(serde_json::to_string_pretty(report)?)),
        crate::OutputFormat::Sarif => {
            let sarif = agent_ooo_core::sarif::gate_report_to_sarif(
                report,
                gate_kind_label(kind),
                Some(workspace_root),
            );
            Ok(Some(serde_json::to_string_pretty(&sarif)?))
        }
    }
}

fn emit_gate_report(
    kind: HookKind,
    report: &CanaryGateReport,
    format: crate::OutputFormat,
    workspace_root: &Path,
) -> anyhow::Result<()> {
    if let Some(rendered) = format_gate_report(kind, report, format, workspace_root)? {
        println!("{rendered}");
    } else {
        print_gate_text_report(kind, report);
    }

    if report.outcome == GateOutcome::Block {
        match kind {
            HookKind::PrePush => anyhow::bail!(
                "Pre-push canary gate blocked push (resolve findings or run with --warn-only)."
            ),
            HookKind::PreCommit => anyhow::bail!(
                "Pre-commit secret hygiene gate blocked commit (remove secrets or run with --warn-only)."
            ),
        }
    }

    Ok(())
}

fn print_gate_text_report(kind: HookKind, report: &CanaryGateReport) {
    let prefix = match kind {
        HookKind::PrePush => "CANARY GATE",
        HookKind::PreCommit => "PRE-COMMIT GATE",
    };
    let badge = match report.outcome {
        GateOutcome::Pass => format!("[{prefix}] PASS").green().bold(),
        GateOutcome::Warn => format!("[{prefix}] WARN").yellow().bold(),
        GateOutcome::Block => format!("[{prefix}] BLOCK").red().bold(),
    };

    println!(
        "{} ({} file(s) scanned in {:.2} ms)",
        badge, report.files_scanned, report.elapsed_ms
    );

    if let Some(ref canary_report) = report.canary_report {
        let non_passing: Vec<_> = canary_report
            .findings
            .iter()
            .filter(|f| f.status != CanaryStatus::Pass)
            .collect();
        if non_passing.is_empty() {
            println!("  {} Checkpoint canaries: all passed", "[PASS]".green());
        } else {
            for finding in non_passing {
                let f_badge = match finding.status {
                    CanaryStatus::Pass => "[PASS]".green(),
                    CanaryStatus::Warn => "[WARN]".yellow(),
                    CanaryStatus::Fail => "[FAIL]".red(),
                };
                println!("  {} {}: {}", f_badge, finding.code.bold(), finding.message);
            }
        }
    } else if kind == HookKind::PreCommit && report.outcome == GateOutcome::Pass {
        println!(
            "  {} Staged changes: no secret leaks detected",
            "[PASS]".green()
        );
    }

    if !report.secret_leaks.is_empty() {
        println!(
            "  {} Detected {} secret leak(s) (masked previews only):",
            "[SECRET]".red().bold(),
            report.secret_leaks.len()
        );
        for leak in &report.secret_leaks {
            println!(
                "    * {}:{} [{}] {}",
                leak.source, leak.line, leak.secret_type, leak.masked_preview
            );
        }
    }
}

/// Dispatches `ooo hook <subcommand>`.
pub fn handle_hook_command(action: &HookAction) -> anyhow::Result<()> {
    match action {
        HookAction::Install {
            pre_commit,
            warn_only,
            force,
            path,
        } => {
            let kind = HookKind::from_pre_commit(*pre_commit);
            let base_dir = resolve_base_dir(path.as_deref())?;
            let hook_path = install_hook(&base_dir, kind, *warn_only, *force)?;
            let mode_label = if *warn_only { "warn-only" } else { "block" };
            let gate_label = match kind {
                HookKind::PrePush => "Git pre-push canary gate",
                HookKind::PreCommit => "Git pre-commit secret hygiene gate",
            };
            println!(
                "{} {} installed ({}) at: {}",
                "[HOOK]".bold().cyan(),
                gate_label,
                mode_label,
                hook_path.display().to_string().bold()
            );
        }
        HookAction::Uninstall {
            pre_commit,
            force,
            path,
        } => {
            let kind = HookKind::from_pre_commit(*pre_commit);
            let base_dir = resolve_base_dir(path.as_deref())?;
            let hook_path = uninstall_hook(&base_dir, kind, *force)?;
            println!(
                "{} Git {} hook removed from: {}",
                "[HOOK]".bold().cyan(),
                kind.hook_filename(),
                hook_path.display()
            );
        }
        HookAction::Status { pre_commit, path } => {
            let kind = HookKind::from_pre_commit(*pre_commit);
            let base_dir = resolve_base_dir(path.as_deref())?;
            let st = status_hook(&base_dir, kind)?;
            let title = match kind {
                HookKind::PrePush => "Pre-push hook status:",
                HookKind::PreCommit => "Pre-commit hook status:",
            };
            println!("{} {}", "[HOOK]".bold().cyan(), title);
            if !st.git_present {
                println!("  Git Repository: {}", "not found (.git missing)".yellow());
                return Ok(());
            }
            println!("  Hook Path: {}", st.hook_path.display());
            println!(
                "  Installed: {}",
                if st.installed {
                    "yes".green()
                } else {
                    "no".yellow()
                }
            );
            if st.installed {
                println!(
                    "  Managed by Agent OOO: {}",
                    if st.managed_by_ooo {
                        "yes".green()
                    } else {
                        "no (custom hook)".yellow()
                    }
                );
                if st.managed_by_ooo {
                    println!(
                        "  Gate Mode: {}",
                        if st.warn_only {
                            "warn-only".yellow()
                        } else {
                            "block".green()
                        }
                    );
                }
                println!(
                    "  Executable: {}",
                    if st.executable {
                        "yes".green()
                    } else {
                        "no".red()
                    }
                );
            }
            if kind == HookKind::PrePush {
                println!(
                    "  Checkpoint Pair (.agent-ooo/): {}",
                    if st.checkpoint_present {
                        "present".green()
                    } else {
                        "none".normal()
                    }
                );
            }
        }
        HookAction::Check {
            pre_commit,
            warn_only,
            range,
            stdin,
            format,
            path,
        } => {
            if *pre_commit && (range.is_some() || *stdin) {
                anyhow::bail!("--pre-commit cannot be used with --range or --stdin");
            }
            let base_dir = resolve_base_dir(path.as_deref())?;
            if *pre_commit {
                let _ = run_hook_check_pre_commit_with_format(&base_dir, *warn_only, *format)?;
            } else {
                let _ = run_hook_check_with_format(
                    &base_dir,
                    *warn_only,
                    range.as_deref(),
                    *stdin,
                    *format,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::TempDir;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git should execute");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn test_build_pre_push_script_modes() {
        let block_script = build_pre_push_script(false);
        assert!(block_script.contains(PRE_PUSH_MARKER));
        assert!(block_script.contains("ooo hook check --stdin"));
        assert!(block_script.contains("agent-ooo hook check --stdin"));
        assert!(!block_script.contains("--warn-only"));
        assert!(block_script.contains("exit 0"));

        let warn_script = build_pre_push_script(true);
        assert!(warn_script.contains(PRE_PUSH_MARKER));
        assert!(warn_script.contains("ooo hook check --warn-only --stdin"));
        assert!(warn_script.contains("agent-ooo hook check --warn-only --stdin"));
    }

    #[test]
    fn test_install_status_uninstall_lifecycle() {
        let dir = TempDir::new().unwrap();

        // Missing .git fails install
        assert!(install_pre_push_hook(dir.path(), false, false).is_err());

        std::fs::create_dir_all(dir.path().join(".git")).unwrap();

        let status_empty = status_pre_push_hook(dir.path()).unwrap();
        assert!(status_empty.git_present);
        assert!(!status_empty.installed);

        let installed = install_pre_push_hook(dir.path(), false, false).unwrap();
        assert!(installed.exists());

        // Refuses overwrite without --force
        assert!(install_pre_push_hook(dir.path(), true, false).is_err());

        // Overwrite with --force switches to --warn-only
        install_pre_push_hook(dir.path(), true, true).unwrap();
        let status_warn = status_pre_push_hook(dir.path()).unwrap();
        assert!(status_warn.installed);
        assert!(status_warn.managed_by_ooo);
        assert!(status_warn.warn_only);
        assert!(status_warn.executable);

        // Uninstall removes managed hook
        uninstall_pre_push_hook(dir.path(), false).unwrap();
        assert!(!installed.exists());

        // Custom hook requires --force to uninstall
        std::fs::create_dir_all(dir.path().join(".git/hooks")).unwrap();
        std::fs::write(&installed, "#!/bin/sh\necho custom\n").unwrap();
        assert!(uninstall_pre_push_hook(dir.path(), false).is_err());
        uninstall_pre_push_hook(dir.path(), true).unwrap();
        assert!(!installed.exists());
    }

    #[test]
    fn test_run_hook_check_blocks_and_warns() {
        let dir = TempDir::new().unwrap();
        run_git(dir.path(), &["init"]);
        run_git(dir.path(), &["config", "user.email", "test@example.com"]);
        run_git(dir.path(), &["config", "user.name", "Test"]);
        std::fs::write(dir.path().join("README.md"), "# Clean\n").unwrap();
        run_git(dir.path(), &["add", "README.md"]);
        run_git(dir.path(), &["commit", "-m", "init"]);

        // Clean check passes
        let pass = run_hook_check(dir.path(), false, None, false).unwrap();
        assert_eq!(pass.outcome, GateOutcome::Pass);

        // Untracked secret blocks by default and warns with warn_only
        let dummy_aws = concat!("AKIA", "ABCDEFGHIJKLMNOP");
        std::fs::write(dir.path().join(".env"), format!("AWS={dummy_aws}\n")).unwrap();

        let blocked = run_hook_check(dir.path(), false, None, false);
        assert!(blocked.is_err());

        let warned = run_hook_check(dir.path(), true, None, false).unwrap();
        assert_eq!(warned.outcome, GateOutcome::Warn);
        assert_eq!(warned.secret_leaks.len(), 1);
    }

    #[test]
    fn test_run_hook_check_with_explicit_range() {
        let dir = TempDir::new().unwrap();
        run_git(dir.path(), &["init"]);
        run_git(dir.path(), &["config", "user.email", "test@example.com"]);
        run_git(dir.path(), &["config", "user.name", "Test"]);

        std::fs::write(dir.path().join("app.rs"), "pub fn init() {}\n").unwrap();
        run_git(dir.path(), &["add", "app.rs"]);
        run_git(dir.path(), &["commit", "-m", "base"]);
        let base_out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(dir.path())
            .output()
            .expect("git rev-parse should execute");
        assert!(base_out.status.success());
        let base_sha = String::from_utf8_lossy(&base_out.stdout).trim().to_string();

        let dummy_ant = concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWx");
        std::fs::write(
            dir.path().join("app.rs"),
            format!("pub fn init() {{ let _k = \"{dummy_ant}\"; }}\n"),
        )
        .unwrap();
        run_git(dir.path(), &["add", "app.rs"]);
        run_git(dir.path(), &["commit", "-m", "add secret"]);
        let head_out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(dir.path())
            .output()
            .expect("git rev-parse should execute");
        assert!(head_out.status.success());
        let head_sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

        let range = format!("{base_sha}..{head_sha}");
        let blocked = run_hook_check(dir.path(), false, Some(&range), false);
        assert!(blocked.is_err());

        let warned = run_hook_check(dir.path(), true, Some(&range), false).unwrap();
        assert_eq!(warned.outcome, GateOutcome::Warn);
        assert_eq!(warned.secret_leaks.len(), 1);
        assert_eq!(warned.secret_leaks[0].secret_type, "anthropic_api_key");
    }

    #[test]
    fn test_build_pre_commit_script_modes() {
        let block_script = build_pre_commit_script(false);
        assert!(block_script.contains(PRE_COMMIT_MARKER));
        assert!(block_script.contains("ooo hook check --pre-commit"));
        assert!(block_script.contains("agent-ooo hook check --pre-commit"));
        assert!(!block_script.contains("--warn-only"));
        assert!(block_script.contains("exit 0"));

        let warn_script = build_pre_commit_script(true);
        assert!(warn_script.contains(PRE_COMMIT_MARKER));
        assert!(warn_script.contains("ooo hook check --pre-commit --warn-only"));
        assert!(warn_script.contains("agent-ooo hook check --pre-commit --warn-only"));
    }

    #[test]
    fn test_pre_commit_install_status_uninstall_lifecycle() {
        let dir = TempDir::new().unwrap();

        // Missing .git fails install
        assert!(install_pre_commit_hook(dir.path(), false, false).is_err());

        std::fs::create_dir_all(dir.path().join(".git")).unwrap();

        let status_empty = status_pre_commit_hook(dir.path()).unwrap();
        assert!(status_empty.git_present);
        assert!(!status_empty.installed);
        assert!(status_empty.hook_path.ends_with(".git/hooks/pre-commit"));

        let installed = install_pre_commit_hook(dir.path(), false, false).unwrap();
        assert!(installed.exists());
        assert!(installed.ends_with(".git/hooks/pre-commit"));

        // Refuses overwrite without --force
        assert!(install_pre_commit_hook(dir.path(), true, false).is_err());

        // Overwrite with --force switches to --warn-only
        install_pre_commit_hook(dir.path(), true, true).unwrap();
        let status_warn = status_pre_commit_hook(dir.path()).unwrap();
        assert!(status_warn.installed);
        assert!(status_warn.managed_by_ooo);
        assert!(status_warn.warn_only);
        assert!(status_warn.executable);

        // Uninstall removes managed hook
        uninstall_pre_commit_hook(dir.path(), false).unwrap();
        assert!(!installed.exists());

        // Custom hook requires --force to uninstall
        std::fs::create_dir_all(dir.path().join(".git/hooks")).unwrap();
        std::fs::write(&installed, "#!/bin/sh\necho custom\n").unwrap();
        assert!(uninstall_pre_commit_hook(dir.path(), false).is_err());
        uninstall_pre_commit_hook(dir.path(), true).unwrap();
        assert!(!installed.exists());
    }

    #[test]
    fn test_run_hook_check_pre_commit_blocks_passes_and_warns() {
        let dir = TempDir::new().unwrap();
        run_git(dir.path(), &["init"]);
        run_git(dir.path(), &["config", "user.email", "test@example.com"]);
        run_git(dir.path(), &["config", "user.name", "Test"]);
        std::fs::write(dir.path().join("README.md"), "# Clean\n").unwrap();
        run_git(dir.path(), &["add", "README.md"]);
        run_git(dir.path(), &["commit", "-m", "init"]);

        // Unstaged/untracked secret passes pre-commit
        let dummy_aws = concat!("AKIA", "ABCDEFGHIJKLMNOP");
        std::fs::write(dir.path().join(".env"), format!("AWS={dummy_aws}\n")).unwrap();
        let pass = run_hook_check_pre_commit(dir.path(), false).unwrap();
        assert_eq!(pass.outcome, GateOutcome::Pass);
        assert!(pass.secret_leaks.is_empty());

        // Staged secret blocks by default and warns with warn_only
        run_git(dir.path(), &["add", ".env"]);
        let blocked = run_hook_check_pre_commit(dir.path(), false);
        assert!(blocked.is_err());

        let warned = run_hook_check_pre_commit(dir.path(), true).unwrap();
        assert_eq!(warned.outcome, GateOutcome::Warn);
        assert_eq!(warned.secret_leaks.len(), 1);
        assert_eq!(warned.secret_leaks[0].source, ".env");
        assert_eq!(warned.secret_leaks[0].secret_type, "aws_access_key");
    }

    #[test]
    fn test_pre_commit_check_rejects_range_and_stdin() {
        let err_range = handle_hook_command(&HookAction::Check {
            pre_commit: true,
            warn_only: false,
            range: Some("HEAD~1..HEAD".to_string()),
            stdin: false,
            format: crate::OutputFormat::Text,
            path: None,
        })
        .unwrap_err();
        assert!(err_range
            .to_string()
            .contains("--pre-commit cannot be used with --range or --stdin"));

        let err_stdin = handle_hook_command(&HookAction::Check {
            pre_commit: true,
            warn_only: false,
            range: None,
            stdin: true,
            format: crate::OutputFormat::Text,
            path: None,
        })
        .unwrap_err();
        assert!(err_stdin
            .to_string()
            .contains("--pre-commit cannot be used with --range or --stdin"));
    }

    #[test]
    fn test_run_hook_check_sarif_passing_warning_and_blocking() {
        use agent_ooo_core::sarif::{SarifLevel, SarifLog, SARIF_VERSION};

        let dir = TempDir::new().unwrap();
        run_git(dir.path(), &["init"]);
        run_git(dir.path(), &["config", "user.email", "test@example.com"]);
        run_git(dir.path(), &["config", "user.name", "Test"]);
        std::fs::write(dir.path().join("README.md"), "# Clean\n").unwrap();
        run_git(dir.path(), &["add", "README.md"]);
        run_git(dir.path(), &["commit", "-m", "init"]);

        // 1. Passing check emits valid SARIF with 0 results
        let pass =
            run_hook_check_with_format(dir.path(), false, None, false, crate::OutputFormat::Sarif)
                .unwrap();
        assert_eq!(pass.outcome, GateOutcome::Pass);
        let pass_sarif_str = format_gate_report(
            HookKind::PrePush,
            &pass,
            crate::OutputFormat::Sarif,
            dir.path(),
        )
        .unwrap()
        .expect("SARIF string");
        let pass_sarif: SarifLog = serde_json::from_str(&pass_sarif_str).unwrap();
        assert_eq!(pass_sarif.version, SARIF_VERSION);
        assert!(pass_sarif.runs[0].results.is_empty());

        // 2. Introduce untracked secret
        let dummy_aws = concat!("AKIA", "ABCDEFGHIJKLMNOP");
        std::fs::write(dir.path().join(".env"), format!("AWS={dummy_aws}\n")).unwrap();

        // Warn-only emits warning SARIF and succeeds
        let warned =
            run_hook_check_with_format(dir.path(), true, None, false, crate::OutputFormat::Sarif)
                .unwrap();
        assert_eq!(warned.outcome, GateOutcome::Warn);
        let warn_sarif_str = format_gate_report(
            HookKind::PrePush,
            &warned,
            crate::OutputFormat::Sarif,
            dir.path(),
        )
        .unwrap()
        .expect("SARIF string");
        let warn_sarif: SarifLog = serde_json::from_str(&warn_sarif_str).unwrap();
        assert_eq!(warn_sarif.runs[0].results.len(), 1);
        assert_eq!(warn_sarif.runs[0].results[0].level, SarifLevel::Warning);
        assert!(!warn_sarif_str.contains(dummy_aws));

        // Blocking mode renders error SARIF before returning Err
        let block_report = evaluate_pre_push_gate(dir.path(), GateMode::Block, &[]).unwrap();
        assert_eq!(block_report.outcome, GateOutcome::Block);
        let block_sarif_str = format_gate_report(
            HookKind::PrePush,
            &block_report,
            crate::OutputFormat::Sarif,
            dir.path(),
        )
        .unwrap()
        .expect("SARIF string");
        let block_sarif: SarifLog = serde_json::from_str(&block_sarif_str).unwrap();
        assert_eq!(block_sarif.runs[0].results.len(), 1);
        assert_eq!(block_sarif.runs[0].results[0].level, SarifLevel::Error);

        let blocked =
            run_hook_check_with_format(dir.path(), false, None, false, crate::OutputFormat::Sarif);
        assert!(blocked.is_err());

        // Pre-commit SARIF check on staged secret
        run_git(dir.path(), &["add", ".env"]);
        let pc_warned =
            run_hook_check_pre_commit_with_format(dir.path(), true, crate::OutputFormat::Sarif)
                .unwrap();
        assert_eq!(pc_warned.outcome, GateOutcome::Warn);
        let pc_sarif_str = format_gate_report(
            HookKind::PreCommit,
            &pc_warned,
            crate::OutputFormat::Sarif,
            dir.path(),
        )
        .unwrap()
        .expect("SARIF string");
        let pc_sarif: SarifLog = serde_json::from_str(&pc_sarif_str).unwrap();
        assert_eq!(pc_sarif.runs[0].results.len(), 1);
        assert_eq!(
            pc_sarif.runs[0].results[0].locations[0]
                .physical_location
                .artifact_location
                .uri,
            ".env"
        );

        let pc_blocked =
            run_hook_check_pre_commit_with_format(dir.path(), false, crate::OutputFormat::Sarif);
        assert!(pc_blocked.is_err());
    }
}
