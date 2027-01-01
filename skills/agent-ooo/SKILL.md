---
name: agent-ooo
description: Autonomous context rot diagnostics, secret detox, loop severing, state compaction, and workspace drift verification for AI coding agents.
---

# Agent OOO operational skill guide

Agent OOO is a high-performance local day spa, state compaction engine, and verification harness for AI coding agents. It detects context rot, masks leaked credentials, strips ANSI terminal escape noise, severs repetitive error loops, offloads oversized payloads into cold storage, and locks session state into zero-copy Cap'n Proto checkpoints.

All treatments run locally in bounded memory. Source transcripts are never modified unless `--redact-in-place` is explicitly passed. Treatment receipts and artifacts are saved to `.agent-ooo/` in the workspace.

## 1. Operational triggers and treatment menu

Call the appropriate Agent OOO command based on session vitals, lifecycle stage, and risk profile.

### When to call checkin

Run `ooo checkin` (or MCP `checkin`) when:
* Starting a new phase in a long-running session to inspect current context health.
* You suspect context rot, cognitive drift, or high token consumption.
* You want to audit tool call cadence, tool error rates, and API spend ledger without modifying any state.

What it returns:
* **Session ID and harness detection:** Identifies the active session, parent/child subagent links, and host harness across Antigravity, Antigravity IDE, Claude Code, Cursor, Codex CLI, Windsurf, Cline, Gemini CLI, Zed AI, and OpenCode.
* **Guest condition and rot index:** Computes a multi-factor degradation score from 0.0 to 10.0 across 4 wellness tiers (`Elite`, `Fit`, `Fair`, `Fatigued`).
* **Cognitive loop lock detection:** Flags identical consecutive `(tool_name, arguments)` intent signatures repeating 3 or more times.
* **Token and spend ledger:** Reports exact API input, cache read, and output tokens alongside an estimated session cost in USD.
* **Fleet vitals and FinOps rollup (`--all` / MCP `all_sessions: true`):** Aggregates machine-wide Guest Condition distribution, average/max Rot Index, loop lock counts, harness breakdown, model tier mix, parent-child subagent attribution rollups, top spend sessions, highest rot sessions, and cumulative API token + USD spend across all 10 harnesses (pass `--json` on the CLI for machine-readable output).
* **Historical fleet trend and regression gates (`--all --trend` / MCP `all_sessions: true, trend: true`):** Persists bounded `.agent-ooo/fleet_history.jsonl` snapshots (256 snapshots / 1 MB cap), computes delta-vs-previous and rolling 10-snapshot baselines, and enforces optional regression gates (`--max-avg-rot`, `--max-rot`, `--max-rot-delta`, `--max-loop-locks`, `--max-loop-lock-delta`, `--max-spend-usd`, `--max-spend-delta-usd`, `--max-tokens-delta`, plus `--history` and `--no-save` / MCP `save_snapshot: false`).
* **Schema Drift Doctor (`--doctor` / MCP `doctor: true`):** Audits transcript parsing coverage across all 10 harnesses (or a single transcript) to diagnose unrecognized JSONL/JSON schemas, suspected unrecognized tool keys, malformed lines, or missing token/model telemetry.

```bash
# Triage the most recent active session
ooo checkin

# Output machine-readable JSON for the most recent session
ooo checkin --json

# Render a compact, screenshot-ready ANSI terminal vitals card
ooo checkin --card

# Machine-wide fleet vitals, subagent attribution, and token FinOps rollup across all 10 harnesses
ooo checkin --all
ooo checkin --all --json

# Persist fleet telemetry snapshot, compute trend deltas, and gate regressions in CI
ooo checkin --all --trend
ooo checkin --all --trend --no-save --max-avg-rot 5.0 --max-loop-locks 0 --json

# Run Schema Drift Doctor across all 10 harnesses (or a single transcript)
ooo checkin --doctor
ooo checkin /path/to/transcript.jsonl --doctor

# Non-interactive triage (skips interactive picker)
ooo -y checkin

# Triage a specific session transcript
ooo checkin /path/to/transcript.jsonl
```

### When to call detox

Run `ooo detox` (or MCP `detox`) when:
* Inspecting or sanitizing session logs where credentials, secrets, or bearer tokens may have leaked.
* Output logs contain excessive terminal ANSI color or cursor escape noise.
* Tool outputs exceed 512 KB and should be evicted into content-addressed cold storage.
* Conducting a host-wide credential posture audit via `ooo detox --all` (or `ooo detox -a`).
* Scrubbing leaked credentials directly out of historical transcript files with `ooo detox --redact-in-place --backup`.

What it executes:
* **Secret sanitization:** Masks Anthropic, OpenAI, Google (`AIza`, `AQ.`), GitHub, AWS, JWT (including decoded `role` claims), Bearer, PEM keys, and optional workspace-defined custom rules in `.agent-ooo/rules.toml` (prefix-only or bounded regex rules, max 64 rules / 64 KB). Credentials are masked as `prefix...suffix` and deduplicated with Blake3 digests so raw secrets are never echoed into context.
* **Syntactic cleanse:** Strips ANSI escape sequences and normalizes whitespace in constant memory.
* **CAS spillover:** Offloads payloads over 512 KB into `.agent-ooo/spillover/<blake3>.bin` and records recall handles in `LossManifest`.
* **Machine-wide audit:** Scans every discovered session on the host across all 10 supported agent harnesses when `--all` is supplied.
* **Safe in-place scrubbing:** When `--redact-in-place` is passed, scrubs each resolved target file (`.jsonl`, `.json` for Gemini CLI, Zed AI, and OpenCode, sibling `transcript_full.jsonl`, and OpenCode split-storage `storage/session` + `storage/message` + `storage/part` bounded at 16 MB / 512 messages / 64 parts) into a same-directory temp file, redacts secrets while preserving structural IDs, line endings, clean turns, and clean shards untouched without stripping ANSI sequences, optionally writes and `blake3`-verifies a `.bak` copy (`--backup`) without clobbering existing backups, and atomically replaces only modified files.
* **Machine-readable JSON and SARIF (`--json`, `--format sarif`):** Emits structured JSON reports without the ASCII banner across single-session (`DetoxJsonReport`), fleet (`--all --json`, `DetoxFleetReport`), and in-place (`--redact-in-place --json`, `DetoxInPlaceReport`) modes, or OASIS SARIF v2.1.0 logs (`--format sarif`, `--all --format sarif`, `--redact-in-place --format sarif`) for GitHub Code Scanning and security pipelines.

```bash
# Detox current session
ooo detox

# Output machine-readable JSON or SARIF v2.1.0 for the current session
ooo detox --json
ooo detox --format sarif

# Machine-wide credential scan across all sessions
ooo detox --all
ooo detox --all --json
ooo detox --all --format sarif

# Scrub leaked secrets in place with a verified .bak backup
ooo detox --redact-in-place --backup
ooo detox --redact-in-place --backup --json

# Scrub all discovered sessions in place with verified backups
ooo detox --all --redact-in-place --backup
```

### When to call spa

Run `ooo spa` (or MCP `spa`) when:
* The session Rot Index is 5.0 or higher (`Fair` or `Fatigued`).
* A cognitive loop lock is detected (3 or more consecutive identical tool failures).
* Preparing for a major context reset, turn compaction, or cross-agent handoff.

What it executes:
1. **Checkin:** Parses transcripts in constant memory, calculates guest vitals, and evaluates degradation.
2. **Detox:** Strips ANSI noise, redacts leaked keys, and spills oversized payloads into Blake3 CAS.
3. **Reset:** Correlates tool events into an `EventStream`, severs recursive retry loops within a 6-event sliding window, extracts durable user negative constraints, captures live git environment registers, and serializes state to `.agent-ooo/checkpoint.capnp` and `.agent-ooo/checkpoint.json`.
4. **Discharge:** Runs the 5-check zero-LLM canary suite, computes footprint reduction, and generates `.agent-ooo/spa_report.md` and `.agent-ooo/spa_report.json`.

```bash
# Run full spa treatment on latest session
ooo -y spa

# Run spa treatment on a specific transcript
ooo spa /path/to/transcript.jsonl
```

### When to call discharge

Run `ooo discharge` (or MCP `discharge`) when:
* Performing a pre-commit, pre-push, or pre-PR health check.
* Verifying checkpoint integrity and ensuring no unresolved tool failures linger.
* Detecting unverified late file modifications or accidental stub injections.
* Recalling spilled cold-storage CAS payloads via `--recall <blake3>`.

What it verifies:
* **Checkpoint structural integrity:** Validates `.agent-ooo/checkpoint.capnp` decoding and Blake3 event digests.
* **Unresolved tool failure:** Flags sessions terminating on non-zero tool exit codes or broken test suites.
* **Unverified late edit:** Flags file edits made after the last test or verification command.
* **Stub or conflict injection:** Streams `git diff -U0 HEAD` to detect merge conflict markers or unresolved `todo!` stubs.
* **Environment register freshness:** Checks for live git HEAD or branch drift against the checkpointed state.

```bash
# Run verification exit exam
ooo discharge

# Recall a cold-storage CAS payload (bounded 32 KB slice)
ooo discharge --recall 8a3f9c4b1e2d3...

# Recall with specific offset and byte limit
ooo discharge --recall 8a3f9c4b1e2d3... --offset 1024 --max-bytes 4096
```

### When to call export

Run `ooo export` (or MCP `export`) when:
* Handing off context to another agent, subagent, or human reviewer.
* Feeding scrubbed session transcripts into external security or audit tools.
* Generating a clean, secret-redacted summary of recent conversation turns.

```bash
# Export normalized sanitized JSONL to stdout
ooo export --format normalized

# Export loop-severed handoff markdown for another agent
ooo export --format handoff --max-turns 50 --output handoff.md
```

## 2. Harness integration guides

Agent OOO integrates directly with popular coding agent harnesses and version control.

### Antigravity

Antigravity natively discovers skills located in `skills/` within the workspace or under `~/.gemini/antigravity/skills/`.

1. Generate the skill bundle at the project root:
   ```bash
   ooo init-skill --target ./skills/agent-ooo
   ```
2. For MCP tool access, register `agent-ooo-mcp` in your Antigravity configuration.
3. Antigravity subagents can trigger `checkin`, `detox`, `spa`, `discharge`, and `export` via native tool calls.

### Claude Code

Claude Code reads project guidelines from `CLAUDE.md` and custom skills from `.claude/skills/`.

1. Install the skill:
   ```bash
   ooo init-skill --target .claude/skills/agent-ooo -H claude
   ```
2. Add reference in `CLAUDE.md`:
   ```markdown
   ## Agent OOO protocols
   Before completing a task, run `ooo discharge` to verify workspace integrity.
   If loop lock occurs or Rot Index exceeds 5.0, execute `ooo spa`.
   ```
3. To enable MCP tools, add `agent-ooo-mcp` to `claude.json`:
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

### Cursor

Cursor uses `.cursor/rules/` for repository-level operational rules.

1. Generate the skill bundle or export rules:
   ```bash
   ooo init-skill --target .cursor/rules/agent-ooo -H cursor
   ```
2. Add `agent-ooo-mcp` in Cursor MCP Server settings (stdio command: `agent-ooo-mcp`).
3. Use `ooo discharge` as the final step before concluding code edits.

### OpenAI Codex CLI

For OpenAI Codex CLI environments:

1. Generate the skill bundle:
   ```bash
   ooo init-skill -H codex
   ```
2. Add instructions to `CODEX.md`:
   ```markdown
   ## Operational guidelines
   Always run `ooo discharge` before reporting task completion.
   Sanitize session credentials with `ooo detox --all` if credentials were exposed.
   ```

### Git lifecycle hooks

Install fast pre-push canary and pre-commit secret hygiene gates that prevent committing or pushing broken, unverified, or credential-leaking code to remotes.

1. Install the pre-push or pre-commit hook (or pass `--warn-only` for non-blocking warnings):
   ```bash
   # Pre-push canary + secret gate (.git/hooks/pre-push)
   ooo hook install
   ooo hook install --warn-only

   # Pre-commit staged secret gate (.git/hooks/pre-commit)
   ooo hook install --pre-commit
   ooo hook install --pre-commit --warn-only

   # Or install alongside the skill bundle:
   ooo init-skill --hooks
   ooo init-hooks
   ```
2. Manage or run the gate manually at any time:
   ```bash
   ooo hook status
   ooo hook status --pre-commit
   ooo hook check
   ooo hook check --format sarif
   ooo hook check --pre-commit
   ooo hook check --pre-commit --format sarif
   ooo hook check --warn-only
   ooo hook uninstall
   ooo hook uninstall --pre-commit
   ```
3. This creates `.git/hooks/pre-push` (or `.git/hooks/pre-commit` when `--pre-commit` is passed) with executable permissions:
   ```bash
   #!/usr/bin/env bash
   # Agent OOO Git Pre-Push Canary Gate
   set -euo pipefail
   if command -v ooo >/dev/null 2>&1; then
       ooo hook check --stdin
   elif command -v agent-ooo >/dev/null 2>&1; then
       agent-ooo hook check --stdin
   else
       exit 0
   fi
   ```
4. Any `git commit` with `--pre-commit` installed scans staged git index diffs (`git diff --cached -U0`) for leaked credentials before committing (without failing on stale checkpoints or untracked files). Any `git push` automatically executes the `.agent-ooo/` canary suite (when a checkpoint exists) and scans unpushed commits, tracked diffs, `.agent-ooo/` artifacts, and untracked files for leaked credentials before pushing.
5. For CI enforcement on pull requests and pushes, add the reusable composite GitHub Action to your workflow (use `fetch-depth: 0` so PR commit ranges resolve locally), or emit SARIF v2.1.0 with `ooo hook check --format sarif` (or `--pre-commit --format sarif`) and upload it to GitHub Code Scanning (Security tab) via `github/codeql-action/upload-sarif@v3`:
   ```yaml
   - uses: actions/checkout@v4
     with:
       fetch-depth: 0
   - uses: mrtibbets/agent-ooo@v0.6.0
     with:
       warn-only: "false"
   ```
   ```yaml
   - name: Run Agent OOO SARIF gate
     continue-on-error: true
     run: ooo hook check --format sarif > agent-ooo.sarif
   - uses: github/codeql-action/upload-sarif@v3
     if: always()
     with:
       sarif_file: agent-ooo.sarif
   ```

## 3. Best practices for autonomous agents

1. **Check vitals early:** On long-running tasks, invoke `checkin` every 15 to 20 turns to monitor token pace and tool friction.
2. **Never push with failing canaries:** If `ooo discharge` reports `WARN` or `FAIL` on late edits or unresolved tool errors, run verification commands (`cargo test`, `npm test`, `pytest`) before finishing.
3. **Respect CAS offloading:** When tool outputs are spilled, reference them by Blake3 handle rather than re-requesting large dumps.
4. **Clean handoffs:** Always generate handoff markdown with `ooo export --format handoff --output handoff.md` when transferring ownership to a secondary agent.
