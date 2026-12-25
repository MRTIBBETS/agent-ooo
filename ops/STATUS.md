# Agent OOO Operational Status

**Last updated:** 2026-12-25
**Latest release:** `v0.5.0` (shipped 2026-12-21; Phase D `100%` complete)
**Active sprint:** `v0.6.0` Phase E Registry Scale, SARIF Governance, & Updater Parity (Next up: Cycle 20 `E3` JSON & Split-Storage In-Place Transcript Scrubbing)
**Overall health:** Green (`136/136` tests passing, `0` clippy warnings, `40.43 ms` full spa latency, `13.73 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 19` / Roadmap `E2`):**
  * **Multi-Binary SHA-256 Updater (`crates/cli/src/updater.rs`, `crates/cli/src/lib.rs`, `crates/core/src/checkin/discovery.rs`):** Upgraded `agent-ooo update` (and `ooo update`) with `--check` and `--version`, bounded download caps (`64 KB` checksum / `128 MB` archive), fail-closed `<archive>.sha256` / `SHA256SUMS` + API `sha256:` digest verification over a fixed 64 KB stack buffer, `.tar.gz` + `.zip` extraction rejecting symlinks and empty files, and atomic same-filesystem staging/swap with full rollback across `agent-ooo`, `ooo`, and `agent-ooo-mcp` (`.exe` + `self_replace` on Windows).
  * **Windows Release Target (`.github/workflows/release.yml`, `.github/workflows/ci.yml`, `action.yml`):** Added `x86_64-pc-windows-msvc` (`windows-latest`, `choco install capnproto -y`, `.zip` packaging, `.sha256` and `SHA256SUMS` coverage for `*.zip`) across release builds, CI workspace testing/builds, and the composite GitHub Action (`ooo.exe`).
  * **Docs & Tests (`136/136` Passing):** Added `7` offline updater tests in `crates/cli/src/updater.rs` plus `test_cli_update_flag_parsing`, updated `test_release_targets_consistent_across_distribution_files`, gated Unix-only `install.sh` tests with `#[cfg(unix)]`, synced `README.md` and `llms.txt`, and verified `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release`, live `./target/release/agent-ooo update --check --version v0.5.0`, and zero em dashes.
  * **Fresh Scheduled Autonomous Execution:** Cycle 19 ran in a fresh unattended session (`2d654f93`) delegating updater implementation, Windows workflow updates, unit tests, and docs updates to Flash (`003a9e2a`). Reported `ooo checkin` ledger total was **`$5.6536`** (`$3.0038` subagent fallback rate + `$2.6498` coordinator at `gemini-4-hydrogen-tiered-high`; **`$3.0401`** with subagent at Flash rates).
* **Next queued slice (`Cycle 20` / Roadmap `E3`):**
  * **JSON & Split-Storage In-Place Transcript Scrubbing (`ooo detox --redact-in-place`):** Extend `scrub.rs` beyond `.jsonl` logs to safely scrub leaked credentials in `.json` and split-storage sessions (Gemini CLI, Zed AI, OpenCode) with `blake3`-verified `.bak` backups.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Monday, Dec 28, 2026 at 9:00 AM PT**). Phase E items `E1` and `E2` are complete on `main`.
  * *Optional founder check on `v0.5.0` publish gates:* Verify GitHub Actions workflow run for `refs/tags/v0.5.0` (add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want tag pushes to auto-publish to crates.io and trigger OIDC publication to the MCP Registry).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 18`) | Current (`Cycle 19`, 2026-12-25) | Target (`v0.6.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `128` passing | `136` passing (`0` failing) | `140+` passing |
| **Engine Speed** | `ooo spa` release latency (current session) | `38.27 ms` | `40.43 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `12.75 MB` | `13.73 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & governance | `10` harnesses + SARIF v2.1.0 Output | `10` harnesses + Multi-Binary Updater & Windows CI/Release Target | `10+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+10` delta) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$3.3690` (`$1.3989` with subagent at Flash rates) | `$3.0038` Subagent (`458.8k` in / `42.7k` out, fallback rate) + `$2.6498` Coordinator (`427.8k` in / `29.2k` out) = **`$5.6536`** (**`$3.0401`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
