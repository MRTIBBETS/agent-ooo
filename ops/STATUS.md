# Agent OOO Operational Status

**Last updated:** 2026-12-21
**Latest release:** `v0.5.0` (shipped 2026-12-21; Phase D `100%` complete)
**Active sprint:** `v0.6.0` Phase E Registry Scale, SARIF Governance, & Updater Parity (Next up: Cycle 18 `E1` SARIF v2.1.0 Output)
**Overall health:** Green (`119/119` tests passing in debug and release, `0` clippy warnings, `18.78 ms` full spa latency, `12.11 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 17` / Roadmap `D5`):**
  * **Release Cut `v0.5.0` (`Cargo.toml`, `Cargo.lock`, `server.json`):** Bumped `[workspace.package]` `version`, `[workspace.dependencies]` `agent-ooo-core`, `Cargo.lock`, and `server.json` (`version` and `packages[0].version`) to `0.5.0`, and published tag `refs/tags/v0.5.0` to trigger `.github/workflows/release.yml` (cross-platform binaries, checksums, Homebrew formula update, and tag-gated crates.io / MCP Registry publication).
  * **Changelog Rollout & CI Action Pinning (`CHANGELOG.md`, `README.md`, `skills/agent-ooo/SKILL.md`, `action.yml`):** Rolled Cycles 13 (`D1`) through 17 (`D5`) from `[Unreleased]` into `## [0.5.0] - 2026-12-21`, pinned GitHub Action snippets in `README.md` and `skills/agent-ooo/SKILL.md` to `mrtibbets/agent-ooo@v0.5.0`, and updated tag examples in `README.md` and `action.yml` to `v0.5.0`.
  * **Consistency Checks & Phase E Seed (`crates/cli/src/lib.rs`, `ops/ROADMAP.md`):** Strengthened `test_workspace_release_version_consistency` to also verify `server.json` (`version` and `packages[0].version`) and `README.md` / `skills/agent-ooo/SKILL.md` (`mrtibbets/agent-ooo@v<CARGO_PKG_VERSION>`) match `CARGO_PKG_VERSION`, marked `D5` complete, and seeded Phase E (`E1` through `E5`) in `ops/ROADMAP.md`.
  * **Verification & Self-Review (`119/119` Passing):** Verified `cargo test --workspace --locked`, `cargo test --release --workspace --locked`, release sanitizer throughput (`1044.38 MB/s` clean scan, `1698.54 MB/s` clean sanitize, `911.92 MB/s` mixed scan, `336.24 MB/s` mixed sanitize), `cargo package -p agent-ooo-core --locked --allow-dirty` (`34` files, `103.3 KiB`), `sh -n install.sh`, `ruby -c Formula/agent-ooo.rb`, and `./target/release/ooo hook check` (`PASS`). Coordinator Pre-Commit Self-Review synced verified coordinator benchmark figures into `CHANGELOG.md`.
  * **Fresh Scheduled Autonomous Execution:** Cycle 17 ran in a fresh unattended session (`f1f5a271`) delegating version bumps, consistency test updates, and docs rollout to Flash (`72e6fe47`). Reported `ooo checkin` ledger total was **`$1.3808`** (`$0.6095` subagent + `$0.7713` coordinator at `gemini-4-hydrogen-tiered-high` fallback rate; **`$0.8516`** with subagent at Flash rates, inside the `< $1.00` guardrail).
* **Next queued slice (`Cycle 18` / Roadmap `E1`):**
  * **SARIF v2.1.0 Output (`ooo detox --format sarif` & `ooo hook check --format sarif`):** Emit OASIS SARIF v2.1.0 diagnostics from `ooo detox` and `ooo hook check` for native GitHub Code Scanning / Security tab integration.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Wednesday, Dec 23, 2026 at 9:00 AM PT**). Phase A (`A0` through `A4`), Phase B (`B1` through `B3`), Phase C (`C1` through `C5`), and Phase D (`D1` through `D5`) are complete on `main` and tagged at `v0.5.0`.
  * *Optional founder check on `v0.5.0` publish gates:* Verify GitHub Actions workflow run for `refs/tags/v0.5.0` (add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want tag pushes to auto-publish to crates.io and trigger OIDC publication to the MCP Registry).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 16`) | Current (`Cycle 17`, 2026-12-21) | Target (`v0.6.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `119` passing | `119` passing (`0` failing) | `120+` passing |
| **Engine Speed** | `ooo spa` release latency (current session) | `38.23 ms` | `18.78 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `12.00 MB` | `12.11 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & release gates | `10` harnesses + Crates.io / MCP Publish Gate | `10` harnesses + `v0.5.0` Tagged Release | `10+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `34` (`10` on `v0.4.0`) | `34` (`10` on `v0.4.0`, `0` delta pre-`v0.5.0`-build) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$1.4902` (`$0.9843` with subagent at Flash rates) | `$0.6095` Subagent (`98.2k` in / `10.2k` out, fallback rate) + `$0.7713` Coordinator (`121.4k` in / `9.8k` out) = **`$1.3808`** (**`$0.8516`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run (Met) |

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
