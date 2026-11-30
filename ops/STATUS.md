# Agent OOO Operational Status

**Last updated:** 2026-11-30
**Latest release:** `v0.3.0` (shipped 2026-11-25; Cycle 8 `C1` now landed on `main`)
**Active sprint:** `v0.4.0` Phase C Distribution, CI Gate & Fleet Observability (Next up: Cycle 9 `C2` Machine-Wide Fleet Vitals & Token FinOps Rollup)
**Overall health:** Green (`79/79` tests passing, `0` clippy warnings, `40.27 ms` full spa latency, `13.48 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 8` / Roadmap `C1`):**
  * **GitHub Actions CI Workflow (`.github/workflows/ci.yml`):** Automated PR and `main` push CI (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`, em-dash gate, `cargo build --bin ooo --locked`, and self-dogfooding via `uses: ./`).
  * **Reusable PR Canary Gate Action (`action.yml`):** Composite GitHub Action (`Agent OOO Canary Gate`) supporting `version`, `warn-only`, `range`, `path`, and `binary-path` inputs, exporting `outcome` (`PASS`, `WARN`, or `BLOCK`), isolating all inputs via `env:`, auto-resolving PR/push commit ranges via `git cat-file -e`, and posting sanitized summaries to `$GITHUB_STEP_SUMMARY`.
  * **Test Coverage & Documentation (`79/79` Passing):** Added `test_run_hook_check_with_explicit_range` in `crates/cli/src/hook.rs`, synced `README.md`, `llms.txt`, `skills/agent-ooo/SKILL.md`, and `CHANGELOG.md`.
  * **Fresh Scheduled Autonomous Execution:** Cycle 8 ran in a fresh unattended session (`fce92e82`) delegating implementation, unit test, and docs sync to Flash (`af6ab7fa`). Reported `ooo checkin` ledger total was **`$1.2943`** (`$0.4964` subagent + `$0.7979` coordinator at `gemini-4-hydrogen-tiered-high` fallback rate; **`$0.8666`** with subagent at Flash rates, within the `< $1.00` target).
* **Next queued slice (`Cycle 9` / Roadmap `C2`):**
  * **Machine-Wide Fleet Vitals & Token FinOps Rollup (`ooo checkin --all [--json]`):** Aggregate session counts, Guest Condition distribution, average/max Rot Index, model tier mix, and cumulative API token + estimated USD spend across all 7 harnesses on the host in `< 100 ms` (with CLI `--all` / `--json` and MCP `all_sessions: true` parity).
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Wednesday, Dec 2, 2026 at 9:00 AM PT**). Phase A (`A0` through `A4`) and Phase B (`B1` through `B3`) are `100%` complete on `main`; Phase C `C1` is complete and `C2` through `C5` remain for `v0.4.0`.

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 7`) | Current (`Cycle 8`, 2026-11-30) | Target (`v0.4.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `78` passing | `79` passing (`0` failing) | `60+` passing (Met) |
| **Engine Speed** | `ooo spa` release latency (current session) | `38.45 ms` | `40.27 ms` (`45.57 ms` `ooo hook check`) | `< 50 ms` (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `14.56 MB` | `13.48 MB` (`7.44 MB` peak footprint) | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses | `7` + Schema Drift Doctor (`--doctor`), Pre-Push Gate, Vitals Card & In-Place Scrubbing | `7` + GitHub CI & Reusable PR Action (`action.yml`), Schema Drift Doctor, Pre-Push Gate | `7+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `24` (`4` on `v0.3.0`) | `24` (`4` on `v0.3.0`, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$1.9535` (`$1.0069` with subagent at Flash rates) | `$0.4964` Subagent (`68.9k` in / `13.0k` out, fallback rate) + `$0.7979` Coordinator (`101.8k` in / `18.0k` out) = **`$1.2943`** (**`$0.8666`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
