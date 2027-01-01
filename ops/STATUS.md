# Agent OOO Operational Status

**Last updated:** 2027-01-01
**Latest release:** `v0.6.0` (shipped 2027-01-01; Phase E `100%` complete)
**Active sprint:** `v0.7.0` Phase F Harness Breadth, Policy-as-Code, & Checkpoint Diffs (Next up: Cycle 23 `F1` Multi-Harness Discovery Expansion)
**Overall health:** Green (`149/149` debug and release tests passing, `0` clippy warnings, `17.23 ms` full spa latency, `12.27 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 22` / Roadmap `E5`):**
  * **Workspace & Registry Release Cut (`Cargo.toml`, `Cargo.lock`, `server.json`):** Bumped workspace package version, `[workspace.dependencies]` `agent-ooo-core`, `Cargo.lock` (`agent-ooo`, `agent-ooo-core`, `agent-ooo-mcp`), and `server.json` (`version` and `packages[0].version`) from `0.5.0` to `0.6.0`.
  * **Changelog Rollout & CI Action Pinning (`CHANGELOG.md`, `README.md`, `skills/agent-ooo/SKILL.md`, `action.yml`, `crates/cli/src/lib.rs`):** Rolled Cycles 18 (`E1`) through 22 (`E5`) out of `[Unreleased]` into `## [0.6.0] - 2027-01-01` in `CHANGELOG.md`, pinned CI action examples to `mrtibbets/agent-ooo@v0.6.0`, updated `v0.6.0` release tag examples, and seeded Phase F (`F1` through `F5`) in `ops/ROADMAP.md` for `v0.7.0`.
  * **Release Benchmarks, Packaging & Tag Publication:** Verified `149/149` debug and release tests passing, release sanitizer throughput (`520.68 MB/s` clean scan / `879.11 MB/s` clean sanitize; `585.31 MB/s` mixed scan / `226.24 MB/s` mixed sanitize), `cargo package -p agent-ooo-core --locked` (`36` files, `123.4 KiB` compressed), `cargo package --list` checks for `agent-ooo` and `agent-ooo-mcp`, `sh -n install.sh`, `ruby -c Formula/agent-ooo.rb`, `./target/release/ooo hook check` (`PASS` in `24.42 ms`), and published tag `refs/tags/v0.6.0` to trigger GitHub Actions release builds (Linux x86_64/ARM64, macOS ARM64, Windows x86_64, Homebrew formula update, and tag-gated crates.io / MCP Registry publish jobs).
  * **Fresh Scheduled Autonomous Execution:** Cycle 22 ran in a fresh unattended session (`7cb9035b`) delegating routine version bumps, changelog rollout, doc updates, and Phase F seeding to Flash (`de17e0e0`). Reported `ooo checkin` ledger total was **`$1.2097`** (`$0.6143` subagent fallback rate + `$0.5954` coordinator at `gemini-4-hydrogen-tiered-high`; **`$0.6746`** with subagent at Flash rates).
* **Next queued slice (`Cycle 23` / Roadmap `F1`):**
  * **Multi-Harness Discovery Expansion (Aider, Continue, Goose) & Coverage Parity:** Expand `checkin::discovery` and `parser.rs` to auto-discover Aider, Continue, and Goose session transcripts (`13` harnesses total) with bounded streaming parsers and Doctor coverage parity.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Monday, Jan 4, 2027 at 9:00 AM PT**). Phase E is `100%` complete and `v0.6.0` is tagged on `origin`.
  * *Optional founder check on `v0.6.0` publish gates:* Verify GitHub Actions workflow run for `refs/tags/v0.6.0` (add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want tag pushes to auto-publish to crates.io and trigger OIDC publication to the MCP Registry).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 21`) | Current (`Cycle 22`, 2027-01-01) | Target (`v0.7.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `149` passing | `149` passing (`0` failing, debug + release) | `155+` passing |
| **Engine Speed** | `ooo spa` release latency (current session) | `36.86 ms` | `17.23 ms` (`520.68 MB/s` scan / `879.11 MB/s` sanitize) | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `13.69 MB` | `12.27 MB` (`7.53 MB` footprint) | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & governance | `10` harnesses + Historical Fleet Trend & Gate (`--all --trend`) | `10` harnesses + `v0.6.0` tagged (SARIF, Updater + Windows, JSON Scrubbing, Fleet Trend) | `13+` harnesses |
| **Distribution** | GitHub release downloads (cumulative across tags) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+0` delta) | `44` (pre-`v0.6.0` workflow completion, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$1.7923` Subagent (`176.0k` in / `51.3k` out, fallback rate) + `$1.2115` Coordinator (`171.7k` in / `19.9k` out) = **`$3.0038`** (**`$1.4625`** with subagent at Flash rates) | `$0.6143` Subagent (`145.8k` in / `7.9k` out, fallback rate) + `$0.5954` Coordinator (`103.7k` in / `8.2k` out) = **`$1.2097`** (**`$0.6746`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run (Met at Flash rates) |

## 3. Model routing & cost governance charter

Authorized by founder on 2026-11-13 to maximize impact per token:

1. **Tier 1: Coordinator & Architecture (`Gemini 4 Carbon` / `pro`):**
   * Reserved strictly for roadmap prioritization, Cap'n Proto schema changes, subtle Rust ownership/streaming invariants, and final adversarial verification before pushing to `main`.
2. **Tier 2: Implementation & Test Workhorse (`Gemini 3.8 Flash` / `flash`):**
   * Default subagent model (`invoke_subagent(..., Model: "flash")`) for CLI flag wiring, multi-harness path discovery, fixture synthesis, unit test authoring, and documentation sync (`README.md`, `llms.txt`, `CHANGELOG.md`). Verified in Cycle 1 at `$0.25` for a full multi-crate feature + 4 unit tests.
3. **Tier 3: High-Volume Inspection & Formatting (`flash_lite`):**
   * Used for bulk log scanning, release checksum checks, and mechanical text verification.
4. **Hard Per-Cycle Budget Guardrail:**
   * Every unattended scheduled cycle starts in a **fresh conversation** (eliminating the `30M`-token historical cache from `a60bb690`), executes **one bounded roadmap item**, logs exact API token counts via `ooo -y checkin` into `ops/runs/YYYY-MM-DD.md`, and targets **`< 400k` uncached input tokens (`< $1.00` estimated spend)** per cycle.
