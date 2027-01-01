# Agent OOO

**Spa retreats for your AI. Reset, refresh, relax.**

Even autonomous agents need an occasional out-of-office day. After hours of grepping codebases, wrestling compiler errors, and accidentally pasting `.env` credentials into their own logs, your agent's session history gets tense.

**Agent OOO** is a fast, local Rust day spa (`agent-ooo`, alias `ooo`) and Model Context Protocol server (`agent-ooo-mcp`) that checks in tired AI agent transcripts between tasks. It scrubs leaked API keys and tokens from session logs, strips terminal ANSI residue, offloads oversized payloads into cold storage, and locks session metadata into a compact Cap'n Proto checkpoint. Everything runs locally on your machine. Nothing leaves the sanctuary.

## Installation

Agent OOO ships prebuilt binaries (`agent-ooo`, `ooo`, and `agent-ooo-mcp`) for macOS (Apple Silicon), Linux (`x86_64` and `aarch64` / ARM64), and Windows (`x86_64-pc-windows-msvc`).

**Curl installer (SHA-256 verified)**

```bash
curl -fsSL https://raw.githubusercontent.com/mrtibbets/agent-ooo/main/install.sh | sh
```

The installer verifies the release archive checksum via `sha256sum` or `shasum -a 256` before installing `agent-ooo`, `ooo`, and `agent-ooo-mcp` (requires `v0.4.0+` releases with published `.sha256` / `SHA256SUMS` assets). Pass optional `--version` or `--install-dir` flags (or set `AGENT_OOO_VERSION` / `AGENT_OOO_INSTALL_DIR`):

```bash
curl -fsSL https://raw.githubusercontent.com/mrtibbets/agent-ooo/main/install.sh | sh -s -- --install-dir ~/.local/bin
```

**Homebrew (macOS Apple Silicon, Linux x86_64, and Linux ARM64)**

The formula lives in this repository, so pass the repository URL when tapping:

```bash
brew tap mrtibbets/agent-ooo https://github.com/mrtibbets/agent-ooo
brew install agent-ooo
```

**Manual download**

Download the archive for your platform (`aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, or `x86_64-pc-windows-msvc`) and its `.sha256` / `SHA256SUMS` checksum from [GitHub Releases](https://github.com/mrtibbets/agent-ooo/releases), verify the digest, extract it, and place `agent-ooo`, `ooo`, and `agent-ooo-mcp` (`.exe` on Windows) in your `$PATH`.

**From source** (requires Rust and Cap'n Proto):

```bash
cargo install --git https://github.com/mrtibbets/agent-ooo agent-ooo
cargo install --git https://github.com/mrtibbets/agent-ooo agent-ooo-mcp
```

From a local clone:

```bash
cargo install --path crates/cli
cargo install --path crates/mcp
```

All three workspace crates (`agent-ooo-core`, `agent-ooo`, and `agent-ooo-mcp`) include full crates.io package metadata (`repository`, `homepage`, `documentation`, `readme`, `keywords`, and `categories`) for Cargo packaging and distribution.

## The spa package

The signature treatment is `spa`. Run it with no arguments to automatically discover your most recent active session across 10 supported agent harnesses (Antigravity, Antigravity IDE, Claude Code, Cursor, Codex CLI, Windsurf, Cline, Gemini CLI, Zed AI, or OpenCode), or pass a specific `.jsonl` or `.json` transcript path.

```bash
agent-ooo spa
ooo -y spa
ooo checkin --card
ooo checkin --doctor
ooo checkin --all
ooo checkin --all --json
ooo checkin --all --trend
ooo checkin --all --trend --max-avg-rot 5.0 --max-loop-locks 0 --json
ooo checkin --json
ooo spa ~/.claude/projects/<project>/<session>.jsonl
ooo detox --all
ooo detox --json
ooo detox --all --json
ooo detox --format sarif
ooo detox --all --format sarif
ooo detox --redact-in-place --backup
ooo detox --redact-in-place --backup --json
```

Pass `-y` (or `--latest`) to skip the interactive session picker and automatically select the most recent active session. Non-interactive agent shells (`ANTIGRAVITY_AGENT=1`, `CLAUDECODE=1`, `CI=1`, or `TERM=dumb`) automatically select the latest session without blocking.

You can also book individual treatments (`checkin`, `detox`, `reset`, `discharge`, `export`, `hook`, `init-skill`) a la carte. Run `ooo checkin --card` to render a compact, screenshot-ready terminal vitals card (without the ASCII banner), run `ooo checkin --doctor` to run the Schema Drift Doctor across all 10 discovered harnesses (or a single transcript), run `ooo checkin --all` (or `-a`, optionally with `--json`) to aggregate machine-wide fleet vitals, Guest Condition distribution, Rot Index metrics, model tier mix, parent-child subagent attribution rollups, and cumulative API token + USD spend across all 10 harnesses (add `--trend` to persist bounded `.agent-ooo/fleet_history.jsonl` snapshots, compute delta-vs-previous and rolling baselines, and enforce `--max-*` regression gates), or run `ooo detox --all` (or `-a`, optionally with `--json`) to run a machine-wide credential posture scan across every discovered session on the host.

### The 4-step treatment

1. **Checkin (Intake, guest vitals & triage):** Admits the session to the spa, parses the transcript in a constant-memory stream (ignoring sidechain sub-queries), extracts guest vitals (agent harness, model ID, tool cadence and error rate, top tools, thinking ratio, and token pace) plus parent-child subagent attribution, detects identical tool-and-argument loop locks, and assigns a 4-tier wellness condition (`Elite`, `Fit`, `Fair`, `Fatigued`) alongside a multi-factor "Rot Index." Pass `--card` to output a compact, color-coded ANSI terminal vitals card summarizing condition, rot index, top tools, API spend, and leaked secret counts, pass `--doctor` to audit transcript parsing coverage across all 10 harnesses for schema drift, unrecognized tool keys, or missing token/model telemetry, pass `--all` (`-a`) for a machine-wide fleet vitals, subagent attribution, and token FinOps rollup across all 10 harnesses (add `--trend` with optional `--history`, `--no-save`, and `--max-avg-rot`, `--max-rot`, `--max-rot-delta`, `--max-loop-locks`, `--max-loop-lock-delta`, `--max-spend-usd`, `--max-spend-delta-usd`, `--max-tokens-delta` regression gates backed by bounded `.agent-ooo/fleet_history.jsonl` storage), or pass `--json` for machine-readable JSON output.
2. **Detox (Deep-tissue cleanse & credential hygiene):** Uses a fast-path byte-slice pre-filter in `sanitizer.rs` before regex or JSON DOM parsing to strip terminal ANSI escape codes and detect or mask leaked secrets (Anthropic, OpenAI, Google, GitHub, AWS, Bearer tokens, PEM private keys, JWTs including decoded `role` claims such as `service_role`, and optional workspace-defined custom rules from `.agent-ooo/rules.toml`), pins Generation 0 system directives and durable user anchors, and spills payloads over 512 KB into `blake3` content-addressed cold storage while recording CAS recall handles. Pass `--all` (`-a`) to run a machine-wide credential posture audit across all discovered agent sessions, pass `--redact-in-place` (optionally with `--backup` for a `blake3`-verified `.bak` copy) to atomically scrub leaked credentials from source `.jsonl`, `.json` (Gemini CLI, Zed AI, OpenCode), sibling `transcript_full.jsonl`, and OpenCode split-storage (`storage/session`, `storage/message`, `storage/part`, bounded at 16 MB / 512 messages / 64 parts) transcripts while preserving line endings, structural IDs, and clean turns/shards untouched, pass `--json` for machine-readable JSON output across single-session, fleet (`--all --json`), and in-place (`--redact-in-place --json`) modes, or pass `--format sarif` (including `--all --format sarif` and `--redact-in-place --format sarif`) for OASIS SARIF v2.1.0 output.
3. **Reset (Structural alignment & state compaction):** Correlates tool calls and outcomes across turns (`EventStream`), severs recursive intent-hash error loops within a 6-event sliding window, extracts durable user directives (`NegativeConstraint`) across the full session, captures `validIf`-bound host git registers, and locks both session metadata and the refreshed `gen0Arena` + `transientArena` conversation turns into a zero-copy Cap'n Proto checkpoint (`checkpoint.capnp`) alongside a portable JSON copy.
4. **Discharge (Exit exam, cold-storage recall & spa report):** Runs the 5-check zero-LLM canary suite (`checkpoint_structural_integrity`, `unresolved_tool_failure`, `unverified_late_edit`, `stub_or_conflict_injection` via streaming `git diff -U0 HEAD`, and `environment_register_freshness` for git HEAD drift), evaluates exit wellness (`Elite`, `Fit`, `Fair`, `Fatigued`), supports bounded cold-storage payload retrieval (`ooo discharge --recall <blake3>`), and issues `.agent-ooo/spa_report.md` and `spa_report.json`.

### Custom secret pattern rules (`.agent-ooo/rules.toml`)

Define workspace-specific secret prefixes or regex patterns in `.agent-ooo/rules.toml` (up to 64 KB file size, 64 rules, 8 prefixes per rule, and 512-byte regex patterns compiled with a 256 KB DFA/size cap). Custom rules apply automatically across `ooo detox`, `ooo spa`, `ooo reset`, `ooo export`, `ooo checkin --card`, `ooo hook check`, and the `agent-ooo-mcp` server:

```toml
version = 1

[[rules]]
name = "stripe_restricted_key"
prefix = "rk_live_"

[[rules]]
name = "slack_bot_token"
prefix = "xoxb-"
pattern = 'xoxb-[0-9A-Za-z-]{20,}'
```

### Take-home robes (`ooo export`)

When handing a session off to another agent or piping conversation history into an external reviewer (such as `vet --history-loader`), `ooo export` streams a secret-scrubbed, ANSI-stripped transcript in constant memory:

```bash
ooo export --format normalized
ooo export --format handoff --max-turns 50 --output handoff.md
```

When `--output` is omitted, `ooo export` suppresses the ASCII banner and streams directly to `stdout` so it can be piped safely without leaking `.env` keys or multi-megabyte tool payloads.

### Turnkey agent skill & lifecycle hooks (`ooo init-skill`, `ooo hook`)

Generate the turnkey Agent OOO skill bundle (`skills/agent-ooo/SKILL.md`) and manage the pre-push canary and secret hygiene gate for your project:

```bash
# Generate skill bundle in ./skills/agent-ooo
ooo init-skill

# Install pre-push git hook running ooo hook check before git push
ooo hook install

# Install pre-commit secret hygiene hook (.git/hooks/pre-commit)
ooo hook install --pre-commit

# Install in non-blocking warn-only mode (pre-push or pre-commit)
ooo hook install --warn-only
ooo hook install --pre-commit --warn-only

# Inspect hook status, run the gate manually, or remove the hook
ooo hook status
ooo hook status --pre-commit
ooo hook check
ooo hook check --format sarif
ooo hook check --pre-commit
ooo hook check --pre-commit --format sarif
ooo hook uninstall
ooo hook uninstall --pre-commit

# Or install skill bundle + pre-push hook together:
ooo init-skill --hooks
ooo init-hooks

# Target a specific agent harness (antigravity, claude, cursor, codex, git, all)
ooo init-skill -H claude --target .claude/skills/agent-ooo

# Print skill markdown directly to stdout
ooo init-skill --stdout
```

The `ooo hook check` pre-push gate verifies `.agent-ooo/` checkpoint canaries (when present), scans `.agent-ooo/` artifacts, unpushed git commit diffs, staged/unstaged tracked diffs, and bounded untracked files for leaked credentials, and blocks `git push` unless `--warn-only` is active. Passing `--pre-commit` focuses strictly on staged git index diffs (`git diff --cached -U0`) so `git commit` blocks staged secret leaks without failing on stale checkpoints or untracked files. The generated skill teaches agents when to book each treatment (`checkin`, `detox`, `spa`, `discharge`, `export`) and provides harness configuration examples for Antigravity, Claude Code, Cursor, Codex CLI, and Git lifecycle hooks.

### GitHub Actions CI gate

Run the same canary and secret hygiene gate on pull requests and pushes using the composite GitHub Action:

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0 # Needed so PR base..head commit ranges resolve locally
- uses: mrtibbets/agent-ooo@v0.6.0
```

Optional inputs: `warn-only` (`"false"`), `version` (`"latest"` or a release tag such as `"v0.6.0"`), `range` (explicit commit range or SHA), `path` (`"."`), and `binary-path` (skip download when using a prebuilt `ooo` binary). The step exports an `outcome` output (`PASS`, `WARN`, or `BLOCK`) and writes a sanitized summary to `$GITHUB_STEP_SUMMARY`.

To publish findings directly to the GitHub Security tab via GitHub Code Scanning, emit OASIS SARIF v2.1.0 with `ooo hook check --format sarif` (or `ooo hook check --pre-commit --format sarif`) and upload the file with `github/codeql-action/upload-sarif`:

```yaml
- name: Run Agent OOO SARIF gate
  id: ooo_sarif
  continue-on-error: true
  run: ooo hook check --format sarif > agent-ooo.sarif

- name: Upload SARIF to GitHub Code Scanning
  if: always()
  uses: github/codeql-action/upload-sarif@v3
  with:
    sarif_file: agent-ooo.sarif
    category: agent-ooo

- name: Enforce gate outcome
  if: steps.ooo_sarif.outcome == 'failure'
  run: exit 1
```

In blocking mode, `ooo hook check --format sarif` writes the full SARIF v2.1.0 document (with masked previews and deterministic `blake3` `partialFingerprints`, never raw secrets) to stdout before exiting non-zero, so CI uploads still succeed on failed checks.

## Self-care via MCP (`agent-ooo-mcp`)

Agents can also check themselves into the spa. `agent-ooo-mcp` exposes the same 6 commands over standard I/O using the Model Context Protocol (JSON-RPC 2.0), so any MCP-capable agent can audit its own transcripts for leaked credentials, inspect checkpoints, or export sanitized handoffs as a native tool call.

Add `agent-ooo-mcp` to your MCP client configuration (such as Antigravity, Claude Code, or Cursor):

```json
{
  "mcpServers": {
    "agent-ooo": {
      "command": "agent-ooo-mcp",
      "args": []
    }
  }
}
```

### MCP registry manifest (`server.json`)

The repository root includes an official Model Context Protocol Registry manifest ([`server.json`](server.json)) describing the `agent-ooo-mcp` Cargo package (`stdio` transport via `https://crates.io`):

- MCP Registry name: `mcp-name: io.github.MRTIBBETS/agent-ooo`
- CI packaging verification (`.github/workflows/ci.yml`): runs `cargo package -p agent-ooo-core --locked` plus `cargo package --list --locked` checks for `agent-ooo` and `agent-ooo-mcp` on every push and pull request.
- Tag-gated release publication (`.github/workflows/release.yml`): on `v*.*.*` tags, `publish-crates` verifies tag/manifest versions and publishes `agent-ooo-core`, `agent-ooo`, and `agent-ooo-mcp` in dependency order when `CARGO_REGISTRY_TOKEN` is configured; `publish-mcp-registry` then verifies `agent-ooo-mcp` availability on crates.io and `server.json` version consistency before validating and publishing with cosign-verified `mcp-publisher` via GitHub OIDC (or `MCP_REGISTRY_TOKEN`, unless `vars.MCP_REGISTRY_PUBLISH` is `"false"`).

### Treatment menu (MCP tools)

The MCP tool surface mirrors the CLI subcommands 1:1:

* **`spa`:** Runs the full 4-step retreat (`checkin`, `detox`, `reset`, `discharge`) non-interactively and writes checkpoints and `spa_report.md` to `.agent-ooo/`.
* **`checkin`:** Triages a session transcript (Rot Index, token count, tool call repetitions, parent/child subagent links), lists discovered sessions across Antigravity, Antigravity IDE, Claude Code, Cursor, Codex CLI, Windsurf, Cline, Gemini CLI, Zed AI, and OpenCode when `list_sessions: true` is passed, aggregates machine-wide fleet vitals, parent-child subagent attribution, and token FinOps spend across all 10 harnesses when `all_sessions: true` is passed (and when `trend: true` is also set, evaluates historical fleet deltas, rolling baselines, and optional `max_*` regression gates against `history_path` or `workspace_dir/.agent-ooo/fleet_history.jsonl` with `save_snapshot` defaulting to `true`), or runs the Schema Drift Doctor across all 10 harnesses (or a specified `transcript`) when `doctor: true` is passed.
* **`detox`:** Streams a session transcript (or every discovered session on the machine with `all_sessions: true`) in constant memory (or bounded 16 MB / 512 message / 64 part reads for `.json` and OpenCode split-storage sessions across Gemini CLI, Zed AI, and OpenCode). Automatically prefers sibling `transcript_full.jsonl` files for Antigravity sessions so truncated tool outputs are still inspected. Hashes raw tokens with `blake3` and returns only masked previews (`first 7...last 4`), line numbers, and occurrence counts so raw credentials are never echoed back into the agent's context window.
* **`reset`:** Correlates tool events, severs recursive intent-hash loops, extracts user negative constraints and git environment registers, and writes `.agent-ooo/checkpoint.capnp` and `.agent-ooo/checkpoint.json`.
* **`discharge`:** Runs the 5-check Clinical & Behavioral Canary Suite and deserializes `.agent-ooo/checkpoint.capnp` and `.agent-ooo/checkpoint.json`, returning session metadata, `validIf`-bound git environment registers, event stream count, preserved negative constraints, CAS recall handles, persisted arena counts, and structured canary findings (`PASS` / `WARN` / `FAIL`). Pass `recall_handle` (with optional `offset` and `max_bytes`) to retrieve bounded slices of spilled >512 KB cold-storage payloads on demand.
* **`export`:** Streams a secret-scrubbed, ANSI-stripped transcript in `"jsonl"`, `"normalized"`, or `"handoff"` format (rendering `"handoff"` directly from the sanitized, loop-severed `.agent-ooo/checkpoint.capnp` arena when present for the session).

## What gets written to `.agent-ooo/`

Running a treatment leaves your source transcripts untouched (unless `ooo detox --redact-in-place` is explicitly passed) and writes its artifacts to `.agent-ooo/` in the target workspace:

```text
.agent-ooo/
├── rules.toml            # Optional custom secret pattern rules (user-authored)
├── fleet_history.jsonl   # Bounded (256 snapshots / 1 MB) fleet telemetry history
├── checkpoint.capnp      # Packed Cap'n Proto binary checkpoint
├── checkpoint.json       # Portable JSON companion checkpoint
├── spa_report.md         # Clinical verification & detox summary for humans
├── spa_report.json       # Machine-readable telemetry certificate
└── spillover/            # Content-addressed cold storage for payloads > 512 KB
    └── <blake3>.bin
```

## Updating

If you installed with Homebrew, upgrade with Homebrew:

```bash
brew upgrade agent-ooo
```

If you installed manually, the built-in updater verifies SHA-256 release checksums (`<archive>.sha256` or `SHA256SUMS`) and atomically updates all three binaries (`agent-ooo`, `ooo`, and `agent-ooo-mcp`, or their `.exe` counterparts on Windows) from GitHub Releases:

```bash
agent-ooo update
agent-ooo update --check
agent-ooo update --version v0.6.0
ooo -y update
```

`agent-ooo update` streams checksum and archive downloads under strict size bounds, verifies the archive SHA-256 digest (plus any GitHub API asset digest) before extracting, stages binaries on the same filesystem, and rolls back all sibling swaps if any binary replacement fails. Pass `--check` to inspect release and checksum metadata without modifying disk, or `--version <tag>` to target a specific release.

## Architecture

Agent OOO is organized as a three-crate Rust workspace (`crates/core`, `crates/cli`, `crates/mcp`). It uses Cap'n Proto (`schema/session_checkpoint.capnp`) for zero-copy binary checkpoint serialization (persisting `EnvironmentRegister`, `EventStream`, `NegativeConstraint`, `LossManifest`, `gen0Arena`, and loop-severed `transientArena`), `blake3` for content-addressed payload spilling and zero-retention secret deduplication, and a generational memory arena that pins system instructions (Gen 0) and durable user anchors while cycling transient turns through a ring buffer. See [CHANGELOG.md](CHANGELOG.md) for the complete milestone ledger.

For operational guidelines and pre-commit protocols for AI agents working in this repository, see [AGENTS.md](AGENTS.md).
