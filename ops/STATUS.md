# Agent OOO Operational Status

**Last updated:** 2026-12-28
**Latest release:** `v0.5.0` (shipped 2026-12-21; Phase D `100%` complete)
**Active sprint:** `v0.6.0` Phase E Registry Scale, SARIF Governance, & Updater Parity (Next up: Cycle 21 `E4` Historical Fleet Telemetry Snapshot & Regression Gate)
**Overall health:** Green (`142/142` tests passing, `0` clippy warnings, `39.27 ms` full spa latency, `13.69 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 20` / Roadmap `E3`):**
  * **Shared Bounded JSON & Traversal Guards (`crates/core/src/checkin/parser.rs`):** Promoted `MAX_JSON_TRANSCRIPT_BYTES` (`16 MB`), `MAX_OPENCODE_MESSAGES` (`512`), `MAX_OPENCODE_MESSAGE_BYTES` (`1 MB`), `MAX_OPENCODE_PARTS_PER_MESSAGE` (`64`), `read_json_bounded`, `collect_sorted_json_files`, and `find_opencode_storage_dir` to `pub(crate)`, and added `is_safe_single_segment_id` + an upfront `file.metadata()?.len()` check to reject sparse oversized files and path-traversal IDs (`../escape`) in both `parser.rs` and `scrub.rs`.
  * **JSON & OpenCode Split-Storage In-Place Scrubbing (`crates/core/src/detox/scrub.rs`, `crates/core/src/detox/sanitizer.rs`):** Extended `resolve_in_place_targets` to expand directories (both `transcript_full.jsonl` and `transcript.jsonl`) and OpenCode split-storage sessions (`ses_*.json` -> `storage/message/<ses_id>/msg_*.json` -> `storage/part/<msg_id>/prt_*.json`) while leaving `.json` symlinks unfollowed for rejection; expanded `is_structural_key` with OpenCode/Gemini/Zed structural IDs (`session_id`, `sessionID`, `messageID`, `parentID`, `callID`, `modelID`, `providerID`, `projectID`, `toolUseId`); added bounded 16 MB JSON DOM redaction and scanning (`read_bounded_bytes`) that preserves pretty/compact formatting and trailing newlines, creates `blake3`-verified `.bak` backups only on modified files, skips disk writes on clean files/shards, and falls back to `redact_streaming_reader` / `scan_streaming_reader` on malformed `.json`.
  * **Docs & Tests (`142/142` Passing):** Added `6` new tests (`4` in `scrub.rs`, `1` in `sanitizer.rs`, `1` in `cli/lib.rs`) covering Gemini CLI `.json`, Zed AI `.json`, OpenCode single-file and split-storage, `\uXXXX` escapes, path-traversal and `> 16 MB` rejection, symlink rejection, and `--json` / `--format sarif` CLI receipts; synced `README.md`, `llms.txt`, `skills/agent-ooo/SKILL.md`, and `CHANGELOG.md`; verified `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release`, and zero em dashes.
  * **Fresh Scheduled Autonomous Execution:** Cycle 20 ran in a fresh unattended session (`fd95761f`) delegating E3 implementation, multi-harness tests, and docs updates to Flash (`8448b5e2`). Reported `ooo checkin` ledger total was **`$3.2733`** (`$1.9024` subagent fallback rate + `$1.3709` coordinator at `gemini-4-hydrogen-tiered-high`; **`$1.6356`** with subagent at Flash rates).
* **Next queued slice (`Cycle 21` / Roadmap `E4`):**
  * **Historical Fleet Telemetry Snapshot & Regression Gate (`ooo checkin --all --trend`):** Persist compact host fleet vitals snapshots to evaluate Rot Index, loop lock, and token spend trends across sessions with configurable exit thresholds for CI/automation.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Wednesday, Dec 30, 2026 at 9:00 AM PT**). Phase E items `E1`, `E2`, and `E3` are complete on `main`.
  * *Optional founder check on `v0.5.0` publish gates:* Verify GitHub Actions workflow run for `refs/tags/v0.5.0` (add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want tag pushes to auto-publish to crates.io and trigger OIDC publication to the MCP Registry).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 19`) | Current (`Cycle 20`, 2026-12-28) | Target (`v0.6.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `136` passing | `142` passing (`0` failing) | `145+` passing |
| **Engine Speed** | `ooo spa` release latency (current session) | `40.43 ms` | `39.27 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `13.73 MB` | `13.69 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & governance | `10` harnesses + Multi-Binary Updater & Windows CI/Release Target | `10` harnesses + JSON & Split-Storage In-Place Scrubbing | `10+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+0` delta) | `44` (`10` on `v0.5.0`, `10` on `v0.4.0`, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$3.0038` Subagent + `$2.6498` Coordinator = **`$5.6536`** (**`$3.0401`** at Flash rates) | `$1.9024` Subagent (`195.4k` in / `52.0k` out, fallback rate) + `$1.3709` Coordinator (`182.5k` in / `26.2k` out) = **`$3.2733`** (**`$1.6356`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
