use dialoguer::{theme::ColorfulTheme, Select};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_TREE_CANDIDATES: usize = 512;

#[derive(Debug, Clone)]
pub struct SessionCandidate {
    pub path: PathBuf,
    pub modified: std::time::SystemTime,
    pub agent_type: String,
    pub size_bytes: u64,
}

fn push_candidate(candidates: &mut Vec<SessionCandidate>, path: PathBuf, agent_type: &str) {
    if let Ok(metadata) = fs::metadata(&path) {
        if metadata.is_file() {
            candidates.push(SessionCandidate {
                path,
                modified: metadata
                    .modified()
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH),
                agent_type: agent_type.to_string(),
                size_bytes: metadata.len(),
            });
        }
    }
}

/// Scans `<brain_dir>/<session>/` for a transcript. Prefers the current
/// `.system_generated/logs/transcript.jsonl` layout and falls back to the legacy flat layout.
fn scan_antigravity_brain(
    candidates: &mut Vec<SessionCandidate>,
    brain_dir: &Path,
    agent_type: &str,
) {
    let Ok(entries) = fs::read_dir(brain_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let current = entry
            .path()
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let legacy = entry.path().join("transcript.jsonl");
        if current.is_file() {
            push_candidate(candidates, current, agent_type);
        } else if legacy.is_file() {
            push_candidate(candidates, legacy, agent_type);
        }
    }
}

fn is_skipped_tree_dir(dir_name: &std::ffi::OsStr) -> bool {
    dir_name == "node_modules"
        || dir_name == ".git"
        || dir_name == "target"
        || dir_name == ".venv"
        || dir_name == "chunks"
}

fn scan_transcript_tree_inner<F, D>(
    candidates: &mut Vec<SessionCandidate>,
    dir: &Path,
    agent_type: &str,
    max_depth: usize,
    tree_added: &mut usize,
    predicate: &F,
    skip_dir: &D,
) where
    F: Fn(&Path) -> bool,
    D: Fn(&Path) -> bool,
{
    if max_depth == 0 || *tree_added >= MAX_TREE_CANDIDATES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(MAX_TREE_CANDIDATES) {
        if *tree_added >= MAX_TREE_CANDIDATES {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_file() {
            if predicate(&path) {
                let before = candidates.len();
                push_candidate(candidates, path, agent_type);
                if candidates.len() > before {
                    *tree_added += 1;
                }
            }
        } else if file_type.is_dir() && max_depth > 1 {
            let dir_name = entry.file_name();
            if is_skipped_tree_dir(&dir_name) || skip_dir(&path) {
                continue;
            }
            scan_transcript_tree_inner(
                candidates,
                &path,
                agent_type,
                max_depth - 1,
                tree_added,
                predicate,
                skip_dir,
            );
        }
    }
}

/// Recursively scans `dir` up to `max_depth` for transcript files matching `predicate`
/// (capped at `MAX_TREE_CANDIDATES` files per tree). `max_depth = 1` checks files directly in `dir`.
pub fn scan_transcript_tree<F>(
    candidates: &mut Vec<SessionCandidate>,
    dir: &Path,
    agent_type: &str,
    max_depth: usize,
    predicate: F,
) where
    F: Fn(&Path) -> bool,
{
    let mut tree_added = 0usize;
    scan_transcript_tree_inner(
        candidates,
        dir,
        agent_type,
        max_depth,
        &mut tree_added,
        &predicate,
        &|_| false,
    );
}

fn is_jsonl_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("jsonl")
}

/// Recursively scans `dir` up to `max_depth` for `*.jsonl` files (capped at 512 files per tree).
/// `max_depth = 1` checks files directly in `dir`.
pub fn scan_jsonl_tree(
    candidates: &mut Vec<SessionCandidate>,
    dir: &Path,
    agent_type: &str,
    max_depth: usize,
) {
    scan_transcript_tree(candidates, dir, agent_type, max_depth, is_jsonl_file);
}

/// Pushes every `*.jsonl` file directly inside `dir`.
fn scan_jsonl_dir(candidates: &mut Vec<SessionCandidate>, dir: &Path, agent_type: &str) {
    scan_jsonl_tree(candidates, dir, agent_type, 1);
}

fn is_gemini_cli_transcript(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some("jsonl") => true,
        Some("json") => {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            name.starts_with("session-") && !name.starts_with("checkpoint-") && name != "logs.json"
        }
        _ => false,
    }
}

fn is_zed_ai_transcript(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("jsonl" | "json")
    )
}

fn is_opencode_shard_dir(root: &Path, dir: &Path) -> bool {
    let rel = dir.strip_prefix(root).unwrap_or(dir);
    let mut prev_storage = false;
    for comp in rel.components() {
        let s = comp.as_os_str();
        if prev_storage && (s == "message" || s == "part") {
            return true;
        }
        prev_storage = s == "storage";
    }
    false
}

fn is_opencode_transcript(root: &Path, path: &Path) -> bool {
    if is_opencode_shard_dir(root, path) {
        return false;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("jsonl") => true,
        Some("json") => {
            let Some(parent) = path.parent() else {
                return false;
            };
            let rel_parent = parent.strip_prefix(root).unwrap_or(parent);
            rel_parent.components().any(|c| {
                let s = c.as_os_str();
                s == "session" || s == "sessions"
            })
        }
        _ => false,
    }
}

/// Discovers transcript files across all 10 supported harnesses under explicit root directories.
pub fn discover_transcripts_in_roots(
    home: &Path,
    xdg_data_home: Option<&Path>,
    gemini_cli_home: Option<&Path>,
) -> Vec<SessionCandidate> {
    let mut candidates = Vec::new();
    let xdg_data_dir = xdg_data_home
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));

    // 1. Antigravity: ~/.gemini/antigravity/brain/<id>/.system_generated/logs/transcript.jsonl
    scan_antigravity_brain(
        &mut candidates,
        &home.join(".gemini").join("antigravity").join("brain"),
        "Antigravity",
    );

    // 2. Antigravity IDE: ~/.gemini/antigravity-ide/brain/<id>/.system_generated/logs/transcript.jsonl
    scan_antigravity_brain(
        &mut candidates,
        &home.join(".gemini").join("antigravity-ide").join("brain"),
        "Antigravity IDE",
    );

    // 3. Claude Code: ~/.claude/projects/<project>/<session>.jsonl and subagents/agent-*.jsonl
    if let Ok(projects) = fs::read_dir(home.join(".claude").join("projects")) {
        for project in projects.flatten() {
            if project.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                scan_jsonl_tree(&mut candidates, &project.path(), "Claude Code", 3);
            }
        }
    }
    scan_jsonl_dir(
        &mut candidates,
        &home.join(".claude").join("logs"),
        "Claude Code",
    );

    // 4. Cursor: ~/.cursor/sessions/*.jsonl
    scan_jsonl_dir(
        &mut candidates,
        &home.join(".cursor").join("sessions"),
        "Cursor",
    );

    // 5. Codex CLI: ~/.codex/sessions/**/*.jsonl (depth up to 4)
    scan_jsonl_tree(
        &mut candidates,
        &home.join(".codex").join("sessions"),
        "Codex CLI",
        4,
    );

    // 6. Windsurf: ~/.codeium/windsurf and ~/.windsurf/sessions (*.jsonl up to depth 3)
    scan_jsonl_tree(
        &mut candidates,
        &home.join(".codeium").join("windsurf"),
        "Windsurf",
        3,
    );
    scan_jsonl_tree(
        &mut candidates,
        &home.join(".windsurf").join("sessions"),
        "Windsurf",
        3,
    );

    // 7. Cline: ~/.cline and ~/.roo-code (*.jsonl up to depth 3)
    scan_jsonl_tree(&mut candidates, &home.join(".cline"), "Cline", 3);
    scan_jsonl_tree(&mut candidates, &home.join(".roo-code"), "Cline", 3);

    // 8. Gemini CLI: $GEMINI_CLI_HOME/tmp and ~/.gemini/tmp (depth up to 4)
    let default_gemini_dir = home.join(".gemini");
    let primary_gemini_dir = gemini_cli_home.unwrap_or(&default_gemini_dir);
    scan_transcript_tree(
        &mut candidates,
        &primary_gemini_dir.join("tmp"),
        "Gemini CLI",
        4,
        is_gemini_cli_transcript,
    );
    if primary_gemini_dir != default_gemini_dir {
        scan_transcript_tree(
            &mut candidates,
            &default_gemini_dir.join("tmp"),
            "Gemini CLI",
            4,
            is_gemini_cli_transcript,
        );
    }

    // 9. Zed AI: threads and conversations directories (depth up to 3)
    let zed_roots = [
        home.join("Library")
            .join("Application Support")
            .join("Zed")
            .join("threads"),
        home.join("Library")
            .join("Application Support")
            .join("Zed")
            .join("conversations"),
        xdg_data_dir.join("zed").join("threads"),
        xdg_data_dir.join("zed").join("conversations"),
        home.join(".zed").join("threads"),
        home.join(".zed").join("conversations"),
    ];
    for zed_root in &zed_roots {
        scan_transcript_tree(&mut candidates, zed_root, "Zed AI", 3, is_zed_ai_transcript);
    }

    // 10. OpenCode: XDG data dir, macOS Application Support, and ~/.opencode (depth up to 6)
    let opencode_roots = [
        xdg_data_dir.join("opencode"),
        home.join("Library")
            .join("Application Support")
            .join("opencode"),
        home.join(".opencode"),
    ];
    for opencode_root in &opencode_roots {
        let mut tree_added = 0usize;
        scan_transcript_tree_inner(
            &mut candidates,
            opencode_root,
            "OpenCode",
            6,
            &mut tree_added,
            &|p| is_opencode_transcript(opencode_root, p),
            &|d| is_opencode_shard_dir(opencode_root, d),
        );
    }

    // Deduplicate paths when environment overrides overlap default directories
    let mut seen_paths = HashSet::with_capacity(candidates.len());
    candidates.retain(|c| seen_paths.insert(c.path.clone()));

    // Sort by most recent first
    candidates.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    candidates
}

/// Finds the most recently modified transcript files across known agent directories.
pub fn discover_recent_transcripts() -> Vec<SessionCandidate> {
    let home_str = env::var("HOME").unwrap_or_else(|_| String::from("~"));
    let home = Path::new(&home_str);
    let xdg_data_home = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let gemini_cli_home = env::var_os("GEMINI_CLI_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    discover_transcripts_in_roots(home, xdg_data_home.as_deref(), gemini_cli_home.as_deref())
}

/// Derives a stable session identifier from a transcript path.
/// Antigravity transcripts live under `<session-id>/.system_generated/logs/`, so the
/// session directory is used. Other transcripts use the file stem (Claude Code names files by session UUID).
pub fn session_id_for(path: &Path) -> String {
    let components: Vec<_> = path.components().collect();
    if let Some(idx) = components
        .iter()
        .position(|c| c.as_os_str() == ".system_generated")
    {
        if idx > 0 {
            return components[idx - 1]
                .as_os_str()
                .to_string_lossy()
                .to_string();
        }
    }
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n == "transcript.jsonl" || n == "transcript_full.jsonl")
        .unwrap_or(false)
    {
        if let Some(parent) = path.parent().and_then(|p| p.file_name()) {
            return parent.to_string_lossy().to_string();
        }
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown_session".to_string())
}

/// Derives a parent session identifier from nested subagent transcript paths
/// matching `.../<parent_session_id>/subagents/<file>.jsonl`.
pub fn parent_session_id_from_path(path: &Path) -> Option<String> {
    if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
        return None;
    }
    let parent = path.parent()?;
    if parent.file_name().and_then(|n| n.to_str()) != Some("subagents") {
        return None;
    }
    let grandparent = parent.parent()?;
    let id = grandparent
        .file_name()?
        .to_string_lossy()
        .trim()
        .to_string();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// Identifies the originating agent harness from a transcript path.
pub fn agent_harness_for(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s.contains("antigravity-ide") {
        "Antigravity IDE".to_string()
    } else if s.contains("antigravity") || s.contains(".system_generated") {
        "Antigravity".to_string()
    } else if s.contains(".claude") {
        "Claude Code".to_string()
    } else if s.contains(".cursor") {
        "Cursor".to_string()
    } else if s.contains(".codex") {
        "Codex CLI".to_string()
    } else if s.contains("windsurf") || s.contains(".codeium") {
        "Windsurf".to_string()
    } else if s.contains(".cline") || s.contains(".roo-code") {
        "Cline".to_string()
    } else if s.contains("/.gemini/tmp/")
        || s.contains("\\.gemini\\tmp\\")
        || s.contains("/gemini/tmp/")
        || s.contains("\\gemini\\tmp\\")
    {
        "Gemini CLI".to_string()
    } else if s.contains("/Zed/threads")
        || s.contains("\\Zed\\threads")
        || s.contains("/Zed/conversations")
        || s.contains("\\Zed\\conversations")
        || s.contains("/zed/threads")
        || s.contains("\\zed\\threads")
        || s.contains("/zed/conversations")
        || s.contains("\\zed\\conversations")
        || s.contains("/.zed/")
        || s.contains("\\.zed\\")
    {
        "Zed AI".to_string()
    } else if s.contains("/opencode/")
        || s.contains("\\opencode\\")
        || s.contains("/.opencode/")
        || s.contains("\\.opencode\\")
    {
        "OpenCode".to_string()
    } else {
        "Generic JSONL".to_string()
    }
}

/// Prefers the untruncated sibling `transcript_full.jsonl` when `path` points to `transcript.jsonl`
/// and `transcript_full.jsonl` exists in the same directory. Also resolves session directories
/// directly to their nested transcript file.
pub fn resolve_scan_target(path: &Path) -> PathBuf {
    if path.is_dir() {
        let candidates = [
            path.join(".system_generated")
                .join("logs")
                .join("transcript_full.jsonl"),
            path.join(".system_generated")
                .join("logs")
                .join("transcript.jsonl"),
            path.join("transcript_full.jsonl"),
            path.join("transcript.jsonl"),
        ];
        for candidate in candidates {
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    if path.file_name().and_then(|n| n.to_str()) == Some("transcript.jsonl") {
        let full_path = path.with_file_name("transcript_full.jsonl");
        if full_path.is_file() {
            return full_path;
        }
    }
    path.to_path_buf()
}

/// Resolves the transcript path without terminal interaction or stdout/stderr writes.
/// Selects `explicit_path` if provided, or the most recent discovered transcript.
pub fn resolve_transcript_non_interactive(explicit_path: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path_str) = explicit_path {
        let path = PathBuf::from(path_str);
        if path.exists() {
            return Ok(path);
        } else {
            return Err(format!("Explicit transcript path not found: {}", path_str));
        }
    }

    let candidates = discover_recent_transcripts();
    candidates
        .into_iter()
        .next()
        .map(|c| c.path)
        .ok_or_else(|| {
            "Could not auto-discover any agent transcripts in ~/.gemini (Antigravity / Gemini CLI), ~/.claude, ~/.codex, ~/.cursor, ~/.windsurf, ~/.cline, Zed, or OpenCode"
                .to_string()
        })
}

/// Returns `true` when stdin/stdout are attached to an interactive terminal
/// outside CI and non-interactive agent harness environments.
pub fn is_interactive_terminal() -> bool {
    let term_ok = env::var("TERM")
        .map(|t| !t.is_empty() && !t.eq_ignore_ascii_case("dumb"))
        .unwrap_or(false);
    std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stdout())
        && term_ok
        && env::var_os("CI").is_none()
        && env::var_os("AGENT_OOO_NON_INTERACTIVE").is_none()
        && env::var_os("ANTIGRAVITY_AGENT").is_none()
        && env::var_os("ANTIGRAVITY_CLI_ALIAS").is_none()
        && env::var_os("CLAUDECODE").is_none()
}

/// Resolves the transcript path, either from explicit user input or via auto-discovery.
/// When `latest` is true (or when running in a non-interactive/agent environment), selects
/// the most recently modified transcript without prompting.
pub fn resolve_transcript_path_with_mode(
    explicit_path: Option<&str>,
    latest: bool,
) -> Result<PathBuf, String> {
    if let Some(path_str) = explicit_path {
        let path = PathBuf::from(path_str);
        if path.exists() {
            return Ok(path);
        } else {
            return Err(format!("Explicit transcript path not found: {}", path_str));
        }
    }

    let candidates = discover_recent_transcripts();

    if candidates.is_empty() {
        return Err(
            "Could not auto-discover any agent transcripts in ~/.gemini (Antigravity / Gemini CLI), ~/.claude, ~/.codex, ~/.cursor, ~/.windsurf, ~/.cline, Zed, or OpenCode"
                .to_string(),
        );
    }

    if candidates.len() == 1 || latest {
        return Ok(candidates[0].path.clone());
    }

    // Non-interactive callers (scripts, CI, other agents) get the most recent session
    if !is_interactive_terminal() {
        eprintln!(
            "Non-interactive session detected. Using most recent session: {}",
            candidates[0].path.display()
        );
        return Ok(candidates[0].path.clone());
    }

    // Interactive prompt for top 5 candidates
    let display_count = candidates.len().min(5);
    let mut options = Vec::new();

    let now = std::time::SystemTime::now();

    for candidate in candidates.iter().take(display_count) {
        let elapsed = now
            .duration_since(candidate.modified)
            .unwrap_or(std::time::Duration::from_secs(0));
        let mins = elapsed.as_secs() / 60;
        let time_str = if mins == 0 {
            "just now".to_string()
        } else if mins < 60 {
            format!("{} mins ago", mins)
        } else {
            format!("{} hrs ago", mins / 60)
        };

        let sess_id = session_id_for(&candidate.path);
        let short_id: String = sess_id.chars().take(12).collect();
        let kb = candidate.size_bytes / 1024;
        let size_str = if kb >= 1024 {
            format!("{:.1} MB", kb as f64 / 1024.0)
        } else {
            format!("{} KB", kb.max(1))
        };

        options.push(format!(
            "{:<15} [{:<12}] {:>7} (last active: {})",
            candidate.agent_type, short_id, size_str, time_str
        ));
    }

    println!();
    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt("Which agent session would you like to check into the spa?")
        .default(0)
        .items(&options)
        .interact()
        .map_err(|e| e.to_string())?;

    Ok(candidates[selection].path.clone())
}

/// Resolves the transcript path, either from explicit user input or via interactive auto-discovery.
pub fn resolve_transcript_path(explicit_path: Option<&str>) -> Result<PathBuf, String> {
    resolve_transcript_path_with_mode(explicit_path, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_antigravity_system_generated() {
        let p = Path::new(
            "/h/.gemini/antigravity/brain/abc-123/.system_generated/logs/transcript.jsonl",
        );
        assert_eq!(session_id_for(p), "abc-123");
    }

    #[test]
    fn session_id_antigravity_legacy() {
        let p = Path::new("/h/.gemini/antigravity/brain/abc-123/transcript.jsonl");
        assert_eq!(session_id_for(p), "abc-123");
    }

    #[test]
    fn session_id_claude_code() {
        let p = Path::new("/h/.claude/projects/-Users-me/882c47e8-b7ab.jsonl");
        assert_eq!(session_id_for(p), "882c47e8-b7ab");
    }

    #[test]
    fn resolve_scan_target_prefers_sibling_transcript_full() {
        let dir = tempfile::TempDir::new().unwrap();
        let compact = dir.path().join("transcript.jsonl");
        let full = dir.path().join("transcript_full.jsonl");
        fs::write(&compact, "{}\n").unwrap();
        assert_eq!(resolve_scan_target(&compact), compact);

        fs::write(&full, "{}\n").unwrap();
        assert_eq!(resolve_scan_target(&compact), full);
    }

    #[test]
    fn test_scan_jsonl_tree_nested() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let nested = dir.path().join("2026").join("11").join("13");
        fs::create_dir_all(&nested).expect("create nested dirs");

        let file1 = nested.join("rollout-abc.jsonl");
        fs::write(&file1, "{}\n").expect("write file");

        let flat = dir.path().join("flat-session.jsonl");
        fs::write(&flat, "{}\n").expect("write file");

        // file at depth 5: dir -> a (1) -> b (2) -> c (3) -> d (4) -> deep.jsonl (5)
        let too_deep = dir.path().join("a").join("b").join("c").join("d");
        fs::create_dir_all(&too_deep).expect("create too deep");
        let file_deep = too_deep.join("deep.jsonl");
        fs::write(&file_deep, "{}\n").expect("write deep file");

        let mut candidates = Vec::new();
        scan_jsonl_tree(&mut candidates, dir.path(), "Codex CLI", 4);

        let paths: Vec<_> = candidates.iter().map(|c| c.path.clone()).collect();
        assert!(paths.contains(&file1));
        assert!(paths.contains(&flat));
        assert!(!paths.contains(&file_deep));
    }

    #[test]
    fn test_agent_harness_for() {
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.codex/sessions/2026/11/13/session.jsonl"
            )),
            "Codex CLI"
        );
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.codeium/windsurf/cascade/session.jsonl"
            )),
            "Windsurf"
        );
        assert_eq!(
            agent_harness_for(Path::new("/home/user/.windsurf/sessions/session.jsonl")),
            "Windsurf"
        );
        assert_eq!(
            agent_harness_for(Path::new("/home/user/.cline/tasks/session.jsonl")),
            "Cline"
        );
        assert_eq!(
            agent_harness_for(Path::new("/home/user/.roo-code/session.jsonl")),
            "Cline"
        );
        assert_eq!(
            agent_harness_for(Path::new("/home/user/.claude/projects/proj/session.jsonl")),
            "Claude Code"
        );
        assert_eq!(
            agent_harness_for(Path::new("/home/user/.cursor/sessions/session.jsonl")),
            "Cursor"
        );
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.gemini/antigravity/brain/session/transcript.jsonl"
            )),
            "Antigravity"
        );
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.gemini/antigravity-ide/brain/session/transcript.jsonl"
            )),
            "Antigravity IDE"
        );
    }

    #[test]
    fn test_session_id_for_codex_and_windsurf() {
        let codex = Path::new("/home/user/.codex/sessions/2026/11/13/rollout-abc.jsonl");
        assert_eq!(session_id_for(codex), "rollout-abc");

        let windsurf = Path::new("/home/user/.windsurf/sessions/cascade-session-123.jsonl");
        assert_eq!(session_id_for(windsurf), "cascade-session-123");

        let windsurf_transcript =
            Path::new("/home/user/.codeium/windsurf/cascade/session-456/transcript.jsonl");
        assert_eq!(session_id_for(windsurf_transcript), "session-456");
    }

    #[test]
    fn test_agent_harness_for_new_harnesses_and_priority() {
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.gemini/tmp/proj/chats/session-1.json"
            )),
            "Gemini CLI"
        );
        assert_eq!(
            agent_harness_for(Path::new(
                r"C:\Users\me\.gemini\tmp\proj\chats\session-1.jsonl"
            )),
            "Gemini CLI"
        );
        assert_eq!(
            agent_harness_for(Path::new("/opt/gemini/tmp/proj/session-2.json")),
            "Gemini CLI"
        );
        // Antigravity must stay ahead of Gemini CLI
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.gemini/antigravity/brain/abc/.system_generated/logs/transcript.jsonl"
            )),
            "Antigravity"
        );
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.gemini/antigravity-ide/brain/abc/.system_generated/logs/transcript.jsonl"
            )),
            "Antigravity IDE"
        );

        assert_eq!(
            agent_harness_for(Path::new(
                "/Users/me/Library/Application Support/Zed/threads/thread-1.json"
            )),
            "Zed AI"
        );
        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.local/share/zed/conversations/conv-1.json"
            )),
            "Zed AI"
        );
        assert_eq!(
            agent_harness_for(Path::new(r"C:\Users\me\.zed\threads\t1.jsonl")),
            "Zed AI"
        );

        assert_eq!(
            agent_harness_for(Path::new(
                "/home/user/.local/share/opencode/storage/session/proj/ses_123.json"
            )),
            "OpenCode"
        );
        assert_eq!(
            agent_harness_for(Path::new("/home/user/.opencode/sessions/s1.jsonl")),
            "OpenCode"
        );
    }

    #[test]
    fn test_parent_session_id_from_path() {
        let subagent = Path::new(
            "/home/user/.claude/projects/-Users-me-repo/parent-uuid-123/subagents/agent-a1b2.jsonl",
        );
        assert_eq!(
            parent_session_id_from_path(subagent).as_deref(),
            Some("parent-uuid-123")
        );

        let top_level =
            Path::new("/home/user/.claude/projects/-Users-me-repo/parent-uuid-123.jsonl");
        assert_eq!(parent_session_id_from_path(top_level), None);

        let wrong_ext = Path::new(
            "/home/user/.claude/projects/-Users-me-repo/parent-uuid-123/subagents/agent-a1b2.json",
        );
        assert_eq!(parent_session_id_from_path(wrong_ext), None);
    }

    #[test]
    fn test_discover_transcripts_in_roots_10_harnesses_and_exclusions() {
        let root = tempfile::TempDir::new().expect("temp root");
        let home = root.path().join("home");
        let xdg = root.path().join("xdg");
        let custom_gemini = root.path().join("custom_gemini");

        let write = |p: PathBuf| {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(&p, "{}\n").expect("write fixture");
            p
        };

        // 1-2. Antigravity & Antigravity IDE
        let ag = write(
            home.join(".gemini/antigravity/brain/ag-1/.system_generated/logs/transcript.jsonl"),
        );
        let ag_ide = write(home.join(
            ".gemini/antigravity-ide/brain/ag-ide-1/.system_generated/logs/transcript.jsonl",
        ));

        // 3. Claude Code parent + subagent
        let cc_parent = write(home.join(".claude/projects/proj/parent-1.jsonl"));
        let cc_child =
            write(home.join(".claude/projects/proj/parent-1/subagents/agent-sub1.jsonl"));

        // 4-7. Cursor, Codex, Windsurf, Cline
        let cursor = write(home.join(".cursor/sessions/cur-1.jsonl"));
        let codex = write(home.join(".codex/sessions/2026/12/rollout-1.jsonl"));
        let windsurf = write(home.join(".windsurf/sessions/ws-1.jsonl"));
        let cline = write(home.join(".cline/tasks/cline-1.jsonl"));

        // 8. Gemini CLI (custom GEMINI_CLI_HOME + default ~/.gemini/tmp + excluded files)
        let gem_json = write(custom_gemini.join("tmp/proj-a/chats/session-2026-01.json"));
        let gem_jsonl = write(home.join(".gemini/tmp/proj-b/chats/session-2026-02.jsonl"));
        let gem_ckpt = write(custom_gemini.join("tmp/proj-a/chats/checkpoint-1.json"));
        let gem_logs = write(custom_gemini.join("tmp/proj-a/logs.json"));

        // 9. Zed AI (threads + conversations + excluded db/wal/shm/sqlite)
        let zed_thread = write(home.join("Library/Application Support/Zed/threads/t1.json"));
        let zed_conv = write(xdg.join("zed/conversations/c1.jsonl"));
        let zed_db = write(xdg.join("zed/threads/threads.db"));
        let zed_wal = write(xdg.join("zed/threads/threads.db-wal"));
        let zed_sqlite = write(home.join(".zed/threads/data.sqlite"));
        let zed_shm = write(home.join(".zed/conversations/data.shm"));

        // 10. OpenCode (storage/session + jsonl + excluded message/part shards + root config)
        let oc_ses = write(xdg.join("opencode/storage/session/proj/ses_001.json"));
        let oc_jsonl = write(home.join(".opencode/events.jsonl"));
        let oc_msg_shard = write(xdg.join("opencode/storage/message/ses_001/msg_001.json"));
        let oc_part_shard = write(xdg.join("opencode/storage/part/msg_001/prt_001.json"));
        let oc_config = write(xdg.join("opencode/opencode.json"));

        // Skipped dirs (.venv, chunks)
        let skipped_venv = write(home.join(".cline/.venv/ignored.jsonl"));
        let skipped_chunks = write(home.join(".cline/chunks/ignored.jsonl"));

        let discovered = discover_transcripts_in_roots(&home, Some(&xdg), Some(&custom_gemini));
        let paths: Vec<PathBuf> = discovered.iter().map(|c| c.path.clone()).collect();

        for expected in [
            &ag,
            &ag_ide,
            &cc_parent,
            &cc_child,
            &cursor,
            &codex,
            &windsurf,
            &cline,
            &gem_json,
            &gem_jsonl,
            &zed_thread,
            &zed_conv,
            &oc_ses,
            &oc_jsonl,
        ] {
            assert!(paths.contains(expected), "missing expected: {:?}", expected);
        }

        for excluded in [
            &gem_ckpt,
            &gem_logs,
            &zed_db,
            &zed_wal,
            &zed_sqlite,
            &zed_shm,
            &oc_msg_shard,
            &oc_part_shard,
            &oc_config,
            &skipped_venv,
            &skipped_chunks,
        ] {
            assert!(!paths.contains(excluded), "should exclude: {:?}", excluded);
        }
    }
}
