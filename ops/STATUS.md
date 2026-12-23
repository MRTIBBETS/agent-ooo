# Agent OOO Operational Status

**Last updated:** 2026-12-23
**Latest release:** `v0.5.0` (shipped 2026-12-21; Phase D `100%` complete)
**Active sprint:** `v0.6.0` Phase E Registry Scale, SARIF Governance, & Updater Parity (Next up: Cycle 19 `E2` Built-In Updater Multi-Binary Parity & Windows Release Target)
**Overall health:** Green (`128/128` tests passing, `0` clippy warnings, `38.27 ms` full spa latency, `12.75 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 18` / Roadmap `E1`):**
  * **Core OASIS SARIF v2.1.0 Engine (`crates/core/src/sarif.rs`, `crates/core/src/lib.rs`):** Added `SarifLog`, `SarifBuilder`, `normalize_artifact_uri`, `transcript_scans_to_sarif`, `in_place_redactions_to_sarif`, and `gate_report_to_sarif` with deduplicated `tool.driver.rules`, aligned `ruleIndex`, `%SRCROOT%` repo-relative URI normalization, deterministic `blake3` `partialFingerprints` from non-secret metadata only, a bounded `MAX_SARIF_RESULTS = 1000` cap, and zero `.unwrap()` calls in non-test code.
  * **CLI & Hook SARIF Support (`crates/cli/src/lib.rs`, `crates/cli/src/hook.rs`):** Added `--format <text|json|sarif>` (`OutputFormat`) to `ooo detox` (single-session, `--all`, and `--redact-in-place`) and `ooo hook check` (`pre-push`, `--pre-commit`, and `--warn-only`) while preserving existing `--json` and terminal outputs, suppressing the ASCII banner on machine formats, and emitting full SARIF to stdout before returning blocking errors on `GateOutcome::Block`.
  * **Docs, Skill Sync & Tests (`128/128` Passing):** Updated `README.md`, `llms.txt`, and `skills/agent-ooo/SKILL.md` with GitHub Code Scanning (`upload-sarif@v3`) examples, added `7` core SARIF unit tests plus `2` CLI/hook SARIF tests, and verified `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release`, and zero em dashes. Coordinator Pre-Commit Self-Review tightened `handle_detox_in_place` visibility to `#[cfg(test)]`.
  * **Fresh Scheduled Autonomous Execution:** Cycle 18 ran in a fresh unattended session (`d93a905c`) delegating core SARIF, CLI/hook wiring, unit tests, and docs updates to Flash (`0424d676`). Reported `ooo checkin` ledger total was **`$3.3690`** (`$2.2833` subagent fallback rate + `$1.0857` coordinator at `gemini-4-hydrogen-tiered-high`; **`$1.3989`** with subagent at Flash rates).
* **Next queued slice (`Cycle 19` / Roadmap `E2`):**
  * **Built-In Updater Multi-Binary Parity (`agent-ooo update`) & Windows Release Target:** Upgrade `agent-ooo update` to verify `.sha256` digests and atomically update `agent-ooo`, `ooo`, and `agent-ooo-mcp` together, and add `x86_64-pc-windows-msvc` release archives across CI/release workflows.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Friday, Dec 25, 2026 at 9:00 AM PT**). Phase E item `E1` is complete on `main`.
  * *Optional founder check on `v0.5.0` publish gates:* Verify GitHub Actions workflow run for `refs/tags/v0.5.0` (add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want tag pushes to auto-publish to crates.io and trigger OIDC publication to the MCP Registry).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 17`) | Current (`Cycle 18`, 2026-12-23) | Target (`v0.6.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `119` passing | `128` passing (`0` failing) | `130+` passing |
| **Engine Speed** | `ooo spa` release latency (current session) | `18.78 ms` | `38.27 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `12.11 MB` | `12.75 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & governance | `10` harnesses + `v0.5.0` Tagged Release | `10` harnesses + SARIF v2.1.0 Output | `10+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `34` (`10` on `v0.4.0`, pre-`v0.5.0`-build) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+10` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$1.3808` (`$0.8516` with subagent at Flash rates) | `$2.2833` Subagent (`196.9k` in / `56.0k` out, fallback rate) + `$1.0857` Coordinator (`151.0k` in / `19.0k` out) = **`$3.3690`** (**`$1.3989`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
