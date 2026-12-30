# Agent OOO Operational Status

**Last updated:** 2026-12-30
**Latest release:** `v0.5.0` (shipped 2026-12-21; Phase D `100%` complete)
**Active sprint:** `v0.6.0` Phase E Registry Scale, SARIF Governance, & Updater Parity (Next up: Cycle 22 `E5` Release Cut `v0.6.0`)
**Overall health:** Green (`149/149` tests passing, `0` clippy warnings, `36.86 ms` full spa latency, `13.69 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 21` / Roadmap `E4`):**
  * **Historical Fleet Telemetry Engine (`crates/core/src/checkin/trend.rs`, `crates/core/src/checkin/mod.rs`):** Added compact `FleetSnapshot` (`schema_version = 1`), overflow-safe `i128`-clamped `FleetTrendDelta`, trailing 10-snapshot `FleetRollingWindow`, `TrendThresholds`, `TrendViolation`, `TrendGateResult`, and `FleetTrendReport`. Bounded `.agent-ooo/fleet_history.jsonl` storage enforces symlink/non-regular-file rejection, `MAX_HISTORY_FILE_BYTES` (`1 MB`) streaming via `BufReader` + `File::take`, `MAX_HISTORY_SNAPSHOTS` (`256`) FIFO eviction, malformed-line tolerance, and atomic `NamedTempFile` persistence with `sync_all`.
  * **CLI & MCP Trend + Regression Gate Parity (`crates/cli/src/lib.rs`, `crates/mcp/src/lib.rs`):** Extended `ooo checkin --all` with `--trend`, `--history`, `--no-save`, `--max-avg-rot`, `--max-rot`, `--max-rot-delta`, `--max-loop-locks`, `--max-loop-lock-delta`, `--max-spend-usd`, `--max-spend-delta-usd`, and `--max-tokens-delta` (printing full JSON or text reports before failing with a non-zero exit when `gate.passed == false`), and added full `checkin` MCP schema and `execute_checkin` parity (`trend`, `history_path`, `workspace_dir`, `save_snapshot`, and all 8 threshold arguments).
  * **Docs & Tests (`149/149` Passing):** Added `7` new tests (`5` in `trend.rs`, `1` in `cli/lib.rs`, `1` in `mcp/lib.rs`) covering snapshot creation, exact delta and rolling baseline math, `--no-save`, `256`-snapshot FIFO eviction, malformed lines, symlink and `> 1 MB` rejection, all 8 threshold gates, and CLI/MCP flag validation; removed duplicated blocks in `skills/agent-ooo/SKILL.md` during Self-Review; synced `README.md`, `llms.txt`, `skills/agent-ooo/SKILL.md`, and `CHANGELOG.md`; dogfooded `target/release/ooo -y checkin --all --trend --no-save` across `107` host sessions (`23.2 ms`).
  * **Fresh Scheduled Autonomous Execution:** Cycle 21 ran in a fresh unattended session (`9d46ed31`) delegating E4 implementation, multi-crate tests, and docs updates to Flash (`786ec402`). Reported `ooo checkin` ledger total was **`$3.0038`** (`$1.7923` subagent fallback rate + `$1.2115` coordinator at `gemini-4-hydrogen-tiered-high`; **`$1.4625`** with subagent at Flash rates).
* **Next queued slice (`Cycle 22` / Roadmap `E5`):**
  * **Release Cut `v0.6.0`:** Bump workspace, `agent-ooo-core`, `Cargo.lock`, and `server.json` versions to `0.6.0`, roll `CHANGELOG.md` `[Unreleased]` into `[0.6.0]`, verify release benchmarks and `cargo package --locked` packaging, push to `origin/main`, and publish tag `v0.6.0`.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Friday, Jan 1, 2027 at 9:00 AM PT**). Phase E items `E1`, `E2`, `E3`, and `E4` are complete on `main`.
  * *Optional founder check on `v0.5.0` publish gates:* Verify GitHub Actions workflow run for `refs/tags/v0.5.0` (add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want tag pushes to auto-publish to crates.io and trigger OIDC publication to the MCP Registry).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 20`) | Current (`Cycle 21`, 2026-12-30) | Target (`v0.6.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `142` passing | `149` passing (`0` failing) | `145+` passing (Met) |
| **Engine Speed** | `ooo spa` release latency (current session) | `39.27 ms` | `36.86 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `13.69 MB` | `13.69 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & governance | `10` harnesses + JSON & Split-Storage In-Place Scrubbing | `10` harnesses + Historical Fleet Trend & Regression Gate (`--all --trend`) | `10+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+0` delta) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$1.9024` Subagent (`195.4k` in / `52.0k` out, fallback rate) + `$1.3709` Coordinator (`182.5k` in / `26.2k` out) = **`$3.2733`** (**`$1.6356`** with subagent at Flash rates) | `$1.7923` Subagent (`176.0k` in / `51.3k` out, fallback rate) + `$1.2115` Coordinator (`171.7k` in / `19.9k` out) = **`$3.0038`** (**`$1.4625`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
