# Agent OOO Operational Status

**Last updated:** 2026-12-07
**Latest release:** `v0.3.0` (shipped 2026-11-25; Cycle 11 `C4` now landed on `main`)
**Active sprint:** `v0.4.0` Phase C Distribution, CI Gate & Fleet Observability (Next up: Cycle 12 `C5` Release Cut `v0.4.0`)
**Overall health:** Green (`90/90` tests passing, `0` clippy warnings, `42.32 ms` full spa latency, `13.25 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 11` / Roadmap `C4`):**
  * **Checksummed POSIX Curl Installer (`install.sh`):** Authored strict POSIX `install.sh` supporting `--version`, `--install-dir`, and `--base-url` (plus `AGENT_OOO_*` env vars), detecting `Darwin/arm64`, `Linux/x86_64`, and `Linux/aarch64`, enforcing fail-closed SHA-256 verification via `sha256sum` or `shasum -a 256` against `<archive>.sha256` or `SHA256SUMS`, and atomically installing `agent-ooo`, `ooo`, and `agent-ooo-mcp`.
  * **Linux ARM64 Release Target & Checksummed Assets (`.github/workflows/release.yml`, `Formula/agent-ooo.rb`, `action.yml`):** Added `ubuntu-24.04-arm` (`aarch64-unknown-linux-gnu`) to the release matrix with `runner.os` Cap'n Proto guards, generated `<archive>.sha256` and combined `SHA256SUMS` assets in `create-release`, replaced nested `sed` formula patching with deterministic `python3` updates across `(on_macos/on_linux, Hardware::CPU.arm?/intel?)`, added `Hardware::CPU.arm?` to `Formula/agent-ooo.rb`, added `Linux:aarch64|Linux:arm64` support to `action.yml`, and added `sh -n install.sh` plus `Formula/` and `install.sh` em-dash checks to `.github/workflows/ci.yml`.
  * **Test Coverage & Documentation (`90/90` Passing):** Added `test_install_sh_syntax_and_help`, `test_install_sh_e2e_checksum_and_fallback`, and `test_release_targets_consistent_across_distribution_files` in `crates/cli/src/lib.rs`, and synced `README.md`, `llms.txt`, and `CHANGELOG.md`.
  * **Fresh Scheduled Autonomous Execution:** Cycle 11 ran in a fresh unattended session (`2d6548e4`) delegating implementation, tests, and docs sync to Flash (`72f6bcde`). Reported `ooo checkin` ledger total was **`$1.6854`** (`$0.8611` subagent + `$0.8243` coordinator at `gemini-4-hydrogen-tiered-high` fallback rate; **`$0.9440`** with subagent at Flash rates).
* **Next queued slice (`Cycle 12` / Roadmap `C5`):**
  * **Release Cut `v0.4.0`:** Bump workspace version (plus `agent-ooo-core` in `[workspace.dependencies]` and `server.json`) to `0.4.0`, roll `CHANGELOG.md` `[Unreleased]` into `[0.4.0]`, verify full release test and throughput benchmarks, push `chore(release): v0.4.0` to `origin/main`, and publish tag `refs/tags/v0.4.0` via `gh api` so GitHub Actions builds all 3 release targets with `.sha256`/`SHA256SUMS` and updates `Formula/agent-ooo.rb`.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Wednesday, Dec 9, 2026 at 9:00 AM PT**). Phase A (`A0` through `A4`) and Phase B (`B1` through `B3`) are `100%` complete on `main`; Phase C `C1` through `C4` are complete and `C5` (`v0.4.0` Release Cut) remains.

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 10`) | Current (`Cycle 11`, 2026-12-07) | Target (`v0.4.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `87` passing | `90` passing (`0` failing) | `60+` passing (Met) |
| **Engine Speed** | `ooo spa` release latency (current session) | `38.05 ms` | `42.32 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `14.47 MB` | `13.25 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses | `7` + MCP Registry (`server.json`) & Crates.io Metadata, Fleet Vitals, GitHub CI & PR Action | `7` + Checksummed `install.sh` & Linux ARM64 Release Pipeline, MCP Registry (`server.json`) | `7+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `24` (`4` on `v0.3.0`) | `24` (`4` on `v0.3.0`, `+0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$1.9356` (`$1.1213` with subagent at Flash rates) | `$0.8611` Subagent (`126.5k` in / `23.4k` out, fallback rate) + `$0.8243` Coordinator (`169.7k` in / `14.7k` out) = **`$1.6854`** (**`$0.9440`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run |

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
