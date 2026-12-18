# Agent OOO Operational Status

**Last updated:** 2026-12-18
**Latest release:** `v0.4.0` (shipped 2026-12-09; Phase C `100%` complete)
**Active sprint:** `v0.5.0` Phase D Ecosystem Integrations, Custom Rules & Publish Automation (`D1`, `D2`, `D3`, and `D4` complete; Next up: Cycle 17 `D5` Release Cut `v0.5.0`)
**Overall health:** Green (`119/119` tests passing in debug, `0` clippy warnings, `38.23 ms` full spa latency, `12.00 MB` peak RSS)

## 1. Executive pulse

* **What just shipped (`Cycle 16` / Roadmap `D4`):**
  * **CI Crate Packaging Verification (`.github/workflows/ci.yml`):** Added a `Verify crate packaging` step running `cargo package -p agent-ooo-core --locked` (isolated tarball + compilation check) alongside `cargo package --list -p agent-ooo --locked` and `cargo package --list -p agent-ooo-mcp --locked` (verifying `README.md` and `assets/SKILL.md` packaging lists before `agent-ooo-core` is published at a new version).
  * **Tag-Gated Crates.io Publication (`.github/workflows/release.yml` `publish-crates`):** Added `publish-crates` (`needs: create-release`), cleanly skipping with a workflow notice when `CARGO_REGISTRY_TOKEN` is unset, validating tag versions against `cargo metadata --no-deps --format-version 1` and `server.json`, and publishing `agent-ooo-core`, `agent-ooo`, and `agent-ooo-mcp` in dependency order with crates.io API visibility polling (`12x10s`) and bounded retries (`5x15s`).
  * **Tag-Gated MCP Registry Publication (`.github/workflows/release.yml` `publish-mcp-registry`):** Added `publish-mcp-registry` (`needs: [create-release, publish-crates]`, least-privilege `permissions: contents: read, id-token: write`), gating on `vars.MCP_REGISTRY_PUBLISH`, `agent-ooo-mcp` crates.io availability, `server.json` version consistency, and OIDC / `MCP_REGISTRY_TOKEN` credentials before verifying `mcp-publisher` `v1.8.37` with `sigstore/cosign-installer@v4.1.4` (`cosign verify-blob`), validating `server.json`, and publishing via `github-oidc` or token auth.
  * **Verification & Self-Review (`119/119` Passing):** Added `test_ci_and_release_publish_gates_configured` in `crates/cli/src/lib.rs`, synced `README.md`, `llms.txt`, and `CHANGELOG.md`, and verified `cargo package -p agent-ooo-core --locked --allow-dirty` (`34` files, `103.3 KiB` compressed). Coordinator Pre-Commit Self-Review replaced `curl ... || echo "000"` in `release.yml` with explicit exit-status branching to avoid duplicate `000000` status codes on transient failures.
  * **Fresh Scheduled Autonomous Execution:** Cycle 16 ran in a fresh unattended session (`0a9c00a1`) delegating implementation, test authoring, and docs sync to Flash (`428ca4b6`). Reported `ooo checkin` ledger total was **`$1.4902`** (`$0.5878` subagent + `$0.9024` coordinator at `gemini-4-hydrogen-tiered-high` fallback rate; **`$0.9843`** with subagent at Flash rates, inside the `< $1.00` guardrail).
* **Next queued slice (`Cycle 17` / Roadmap `D5`):**
  * **Release Cut `v0.5.0`:** Bump workspace version (plus `agent-ooo-core` in `[workspace.dependencies]` and `server.json`) to `0.5.0`, roll `CHANGELOG.md` `[Unreleased]` into `[0.5.0]`, verify release benchmarks, push `chore(release): v0.5.0` to `origin/main`, and publish tag `refs/tags/v0.5.0`.
* **Schedule & founder action item:**
  * Recurring schedule is configured in `agent-ooo-autonomous-sprint` (`Mon / Wed / Fri at 9:00 AM PT`; next window: **Monday, Dec 21, 2026 at 9:00 AM PT**). Phase A (`A0` through `A4`), Phase B (`B1` through `B3`), Phase C (`C1` through `C5`), and Phase D items `D1` through `D4` are complete on `main`; only `D5` (`v0.5.0` release cut) remains in Phase D.
  * *Optional founder setup before `v0.5.0`:* Add `CARGO_REGISTRY_TOKEN` in GitHub Repository Secrets if you want the `v0.5.0` tag push to automatically publish `agent-ooo-core`, `agent-ooo`, and `agent-ooo-mcp` to crates.io and `io.github.MRTIBBETS/agent-ooo` to the MCP Registry (otherwise both jobs skip cleanly with notices).

## 2. Core KPIs, growth & credit ledger

| Category | Metric | Previous (`Cycle 15`) | Current (`Cycle 16`, 2026-12-18) | Target (`v0.5.0`) |
| :--- | :--- | :--- | :--- | :--- |
| **Product Quality** | Workspace unit + integration tests | `118` passing | `119` passing (`0` failing) | `105+` passing (Met) |
| **Engine Speed** | `ooo spa` release latency (current session) | `41.52 ms` | `38.23 ms` | `< 50 ms` spa / `< 100 ms` fleet (Met) |
| **Memory Bound** | Peak RSS (`maximum resident set size`) | `15.52 MB` | `12.00 MB` | `< 24 MB` (Met) |
| **Coverage** | Supported agent harnesses & release gates | `10` harnesses + Subagent Rollup + Custom Rules | `10` harnesses + CI Packaging & Tag-Gated Crates.io / MCP Registry Publish | `10+` (Met) |
| **Distribution** | GitHub release downloads (cumulative across tags) | `34` (`10` on `v0.4.0`) | `34` (`10` on `v0.4.0`, `0` delta) | `100+` |
| **Distribution** | GitHub stars / forks / open issues | `1` / `0` / `0` | `1` / `0` / `0` | Track weekly delta |
| **Ops Credit Spend** | Fresh autonomous cycle token & spend ledger | `$5.7717` (`$2.5647` with subagent at Flash rates) | `$0.5878` Subagent (`77.9k` in / `16.2k` out, fallback rate) + `$0.9024` Coordinator (`111.4k` in / `18.9k` out) = **`$1.4902`** (**`$0.9843`** with subagent at Flash rates) | `< $1.00` / fresh autonomous run (Met) |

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
