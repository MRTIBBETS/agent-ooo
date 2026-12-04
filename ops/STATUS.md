# Agent OOO Operational Status

**Last updated:** 2026-12-04
**Latest release:** `v0.3.0` (shipped 2026-11-25; Cycle 10 `C3` now landed on `main`)
**Active sprint:** `v0.4.0` Phase C Distribution, CI Gate & Fleet Observability (Next up: Cycle 11 `C4` Checksummed Curl Installer & Linux ARM64 Release Target)
**Overall health:** Green (`87/87` tests passing, `0` clippy warnings, `38.05 ms` full spa latency, `14.47 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 10` / Roadmap `C3`):**
  * **Official MCP Registry Manifest (`server.json`):** Authored `server.json` at repository root (`$schema`: `https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json`, `name`: `io.github.MRTIBBETS/agent-ooo`, `title`: `Agent OOO`, 91-char `description`, `version`: `0.3.0`, GitHub repo ID `1389566574`, `subfolder`: `crates/mcp`, and `packages[0]` targeting `agent-ooo-mcp` on `crates.io` with `stdio` transport) plus visible `mcp-name: io.github.MRTIBBETS/agent-ooo` verification in `README.md`.
  * **Crates.io Workspace & Packaging Readiness (`Cargo.toml` + `crates/*/Cargo.toml`):** Added `documentation`, `readme`, `keywords`, and `categories` across `crates/core`, `crates/cli`, and `crates/mcp`, added versioned `agent-ooo-core` workspace dependency (`version = "0.3.0"`), symlinked `crates/core/schema/session_checkpoint.capnp` (with `crates/core/build.rs` fallback) and `crates/cli/assets/SKILL.md`, and verified `cargo package -p agent-ooo-core --allow-dirty` builds cleanly in isolation (`33 files`, `78.5 KiB` compressed).
  * **Test Coverage & Documentation (`87/87` Passing):** Added `crate_package_metadata_is_populated` (`crates/cli/src/lib.rs`) and `crate_metadata_and_mcp_registry_manifest_are_consistent` (`crates/mcp/src/lib.rs`), synced `README.md`, `llms.txt`, and `CHANGELOG.md`, and added `server.json` to `.github/workflows/ci.yml`'s em-dash gate.
  * **Fresh Scheduled Autonomous Execution:** Cycle 10 ran in a fresh unattended session (`95a5b0b0`) delegating implementation, tests, and docs sync to Flash (`dbd2656d`). Reported `ooo checkin` ledger total was **`$1.9356`** (`$0.9416` subagent + `$0.9940` coordinator at `gemini-4-hydrogen-tiered-high` fallback rate; **`$1.1213`** with subagent at Flash rates).
* **Next queued slice (`Cycle 11` / Roadmap `C4`):**
  * **Checksummed Curl Installer & Linux ARM64 Release Target (`install.sh` + `release.yml` + `Formula/agent-ooo.rb`):** Ship a POSIX `install.sh` (`shasum -a 256` / `sha256sum` verified installer for `agent-ooo`, `ooo`, and `agent-ooo-mcp`) and extend `.github/workflows/release.yml` + `Formula/agent-ooo.rb` to build `aarch64-unknown-linux-gnu` alongside `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Monday, Dec 7, 2026 at 9:00 AM PT**). Phase A (`A0` through `A4`) and Phase B (`B1` through `B3`) are `100%` complete on `main`; Phase C `C1`, `C2`, and `C3` are complete and `C4` through `C5` remain for `v0.4.0`.

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 9`) | Current (`Cycle 10`, 2026-12-04) | Target (`v0.4.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `85` passing | `87` passing (`0` failing) | `60+` passing (Met) |
| **Engine Speed** | `ooo spa` release latency (current session) | `42.35 ms` | `38.05 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `14.56 MB` | `14.47 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses | `7` + Fleet Vitals & FinOps Rollup (`--all [--json]`), GitHub CI & PR Action, Schema Drift Doctor | `7` + MCP Registry (`server.json`) & Crates.io Metadata, Fleet Vitals, GitHub CI & PR Action | `7+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `24` (`4` on `v0.3.0`) | `24` (`4` on `v0.3.0`, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$2.3999` (`$1.0840` with subagent at Flash rates) | `$0.9416` Subagent (`115.3k` in / `20.5k` out, fallback rate) + `$0.9940` Coordinator (`119.8k` in / `19.7k` out) = **`$1.9356`** (**`$1.1213`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
