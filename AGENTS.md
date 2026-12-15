# AGENTS.md

Guidance and mandatory operational rules for AI agents working in this repository. Updated and verified on **2026-10-11**.

---

## 1. What this is

A high-performance screen-time tracker, limit enforcer, and web filter for Windows (Linux crates are stubs). **Three distinct processes run concurrently at runtime**:

1. `screentime-agent` (`crates/agent`) — privileged daemon (SYSTEM/elevated): SQLite database, limits engine, day rollover, native Windows hosts file enforcer, Cloudflare Family DNS adapter configurator, IPC server on named pipe `\\.\pipe\screentime`.
2. `screentime-session` (`crates/session`) — per-user unprivileged sampling front: tracks foreground window and idle state, reports 1 Hz samples via `ReportUsage` over a persistent pipe connection, draws the native timer HUD (`hud.rs`/`mpo.rs`), and drives the block overlay by sending `Show`/`Hide` to the UI over `\\.\pipe\screentime_overlay_bridge`.
3. `screentime-ui` (`ui/`) — Tauri 2 desktop shell and React 18 dashboard (Today · Limits · Activity · Settings, a first-run setup flow, the block screen and a tray panel): one-shot pipe commands only, plum/orange light and dark themes per `docs/DESIGN_SYSTEM.md`.

The agent alone does NOT track usage (Session-0 isolation). Dev fallback: `SCREENTIME_SELF_SAMPLE=1` re-enables in-agent sampling.

---

## 2. Mandatory Non-Destructive Workspace Rules (STRICTLY ENFORCED)

Violating these rules causes irreversible loss of user work and is strictly prohibited:

1. **NO BLIND ROLLBACKS OR RESETS**:
   - **NEVER** run `git checkout .`, `git restore .`, `git reset --hard`, or `git clean -fd` on a workspace with uncommitted or untracked changes.
   - If a rollback or cleanup is requested, you **MUST first create an explicit safety branch or backup commit**:
     ```powershell
     git branch safety-backup-$(Get-Date -Format 'yyyyMMdd-HHmmss')
     git add -A
     git commit -m "safety snapshot before revert"
     ```
2. **AUDIT UNTRACKED ASSETS BEFORE TOUCHING GIT**:
   - Always inspect untracked files with `git status -u`. Files like `redesign.css`, `categoryColors.ts`, or new component experiments are often untracked. A standard `git checkout .` will not restore them, and `git clean` will permanently destroy them.
3. **ZERO BLIND REWRITING / NO GUESSING**:
   - If an uncommitted file or diff was altered or lost, **NEVER attempt to hallucinate, reconstruct, or blindly guess its contents from old memory or templates**.
   - Stop immediately, state honestly what is known vs. unknown, and ask the user for guidance or clarification.
4. **NO CASCADING PATCH SCRIPTS**:
   - Avoid executing multi-pass ad-hoc string-replacement scripts on core source files. Verify exact line boundaries and file contents before making edits.
5. **MANDATORY DOWNSTREAM IMPACT AUDIT**:
   - Whenever changing a feature, setting, theme, or user-facing identifier in one part of the app, you **MUST systematically locate and update all downstream references** across the entire workspace:
     - Localization bundles (`ui/src/locales/en/translation.json`, `ui/src/locales/ar/translation.json`, etc.)
     - Component fallbacks and labels (`ui/src/App.tsx`, pages, controls)
     - Native platform renderers and fallback palettes (`crates/session/src/hud.rs`, `crates/session/src/mpo.rs`)
     - Styles and CSS tokens (`ui/src/styles/tokens.css`, `redesign.css`, `tether.css`)
     - Documentation (`docs/UI_SPECIFICATION.md`, release notes, user guides)
   - Never leave downstream files stale when introducing or renaming functionality.

---

## 3. Anti-Hallucination Protocol

1. **Inspect Before Asserting**: Always read the target file or search the code before claiming a function, component, or IPC route exists or does not exist. Docs have drifted before (a GDI overlay, an `EnableWindow` input block and a DNS proxy were all documented long after the code was gone), so trust code over prose.
2. **Single Source of Truth**:
   - IPC DTOs: Always verify against `ui/src/types/generated/*.ts` (or `crates/ipc/src/lib.rs`).
   - Tauri Commands: Always check `ui/src-tauri/src/lib.rs` and verify registration in `tauri::generate_handler![]`.
   - UI Design & Classes: Always reference `docs/DESIGN_SYSTEM.md` (the v2 design contract: palette, type, components, voice), `docs/UI_SPECIFICATION.md`, `ui/src/styles/redesign.css` (theme tokens) and `ui/src/styles/tether.css` (`tt-` components of the v2 screens).
3. **Reference On-Demand Documentation**:
   - Architecture & Data Flows: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
   - What is and isn't enforced: [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md)
   - UI Redesign & Component Trees: [`docs/UI_SPECIFICATION.md`](docs/UI_SPECIFICATION.md)
   - Design System (v2): [`docs/DESIGN_SYSTEM.md`](docs/DESIGN_SYSTEM.md)
   - IPC Contracts & Tauri Bridge: [`docs/IPC_CATALOG.md`](docs/IPC_CATALOG.md)

---

## 4. Development Commands

```powershell
# Unified dev runner (starts Agent -> waits for pipe -> starts Session -> starts Tauri UI)
./dev.ps1               # or: npm run dev
./dev.ps1 -Headless     # run backend hidden with no extra console windows
./dev.ps1 -BackendOnly  # run only Agent + Session without the Tauri UI
./dev.ps1 -NoBuild      # fast-boot: skip cargo build check and run debug binaries directly

# Manual dev run order (if running in 3 separate terminals):
$env:SCREENTIME_DATA_DIR = "$PWD\local\data"   # else defaults to C:\ProgramData\screentime
cargo run -p st-agent
cargo run -p st-session
cd ui && npm run tauri dev
```

# Verification gate (CI runs exactly this order)
# On a Linux/cloud machine without Windows, the same gate runs by cross-compiling:
#   clippy:  cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings
#            (needs clang-cl/llvm-lib on PATH as CC/AR for that target, and
#             LIBSQLITE3_SYS_USE_PKG_CONFIG=1 + SQLITE3_LIB_DIR=<empty dir> so the
#             bundled SQLite C build is skipped for a check-only pass; the Tauri
#             crate also needs empty ui/src-tauri/bin/screentime-{agent,session}.exe)
#   tests:   cargo test --workspace --target x86_64-pc-windows-gnu
#            with CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine (apt: wine64 mingw-w64)
#            Wine aborts with "free(): invalid pointer" unless /run/user/$(id -u)
#            exists (mkdir -p it, mode 700). Wine lacks GetApplicationUserModelId,
#            so st-enforce-win's a_packaged_app_that_is_not_running_has_no_processes
#            aborts there (it passes on Windows): add `-- --skip a_packaged_app`.
# The Linux-native build of the agent/session is not maintained (out of scope).
# Everywhere (CI included), the Tauri crate's build script needs
# ui/src-tauri/bin/screentime-{agent,session}.exe to exist (git-ignored);
# CI creates empty placeholders, real builds copy them in (packaging/build-installer.ps1).
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings   # zero-warning policy enforced
cargo test --workspace                                   # ~320 tests

# Single crate / single test
cargo test -p st-agent
cargo test -p st-agent recovery_code        # name substring filter

# Frontend typecheck/build (run from ui/)
npx tsc --noEmit
npm run build
```

CLI extras: `screentime-agent --service|--install|--uninstall` (SCM mode; install/uninstall need elevation) and `screentime-session --autostart on|off|status` (HKCU Run). Logs: agent `{data_dir}\logs`, session `%LOCALAPPDATA%\screentime\logs` — check these before stdout when debugging.

---

## 5. Regenerated Code

`ui/src/types/generated/*.ts` is **generated by a test**: `cargo test -p st-ipc` runs `export_ts_bindings` and rewrites those files from the Rust DTOs (ts-rs). Never hand-edit them; after changing any `st-ipc` DTO, rerun that test and commit the new `.ts` output.

---

## 6. Critical Architectural Invariants

- **`st-core` is pure domain logic**: **No OS APIs, no wall-clock reads, no SQL**. Time comes from an injected `Clock` (`TestClock` in tests); OS surface = four traits in `core::platform`.
- **Enforcement is fail-closed across restarts**: Blocks persist end-of-local-day expiries (`DayKey::end_utc`); startup never wipes blocks; expiry thaw happens per tick. The enforcer evaluates only the currently-focused app (fresh ≤30s session reports). The service relaunches a session helper that stops reporting (`agent/src/supervisor.rs`, ADR 0003); keep the helper panic-free, since release builds abort on panic.
- **Anti-impulse cooldown asymmetry**: Loosening *minutes* queues into `pending_limits` (+24h default) in "Me" mode; with `profile = guardian` and a PIN set it applies instantly, the PIN being the safeguard (ADR 0006). **Removing or disabling a limit applies instantly** by owner decision.
- **`ui/src-tauri` is a pure IPC adapter**: It serializes `st-ipc` DTOs verbatim (**snake_case wire format**) and returns structured `{code, message}` errors — no business logic there.
- **One authorization gate**: every IPC request passes `crates/agent/src/ipc_server/auth.rs` before dispatch. Anything that loosens enforcement needs the PIN there (not in individual handlers); `SetSetting` accepts only `st_core::settings::SettingKey` keys. New loosening requests MUST add a rule in `authorize` plus a test.
- **Usage is per Windows account** (ADR 0005): the agent reads each connection's account from the peer's process token, never from the request. Usage, blocks, overrides and block reasons carry an `account_id`; budgets, schedules, websites and settings are shared. Only *watched* accounts are ever blocked; unwatching one and reading another account's history need the PIN.
- **Pipe peers are verified**: `ReportUsage`/`RegisterDiscoveredApps` are only accepted from Tether's own session helper, and the overlay bridge checks both ends (`st_win32::peer_is_trusted`).
- **"Today" is the agent's day**: the UI mirrors `day_start_minutes` (`format.ts` `setDayStartMinutes`) so its day keys match how the agent buckets usage.
- **The block overlay is a Tauri webview window driven by the session helper**: `BlockOverlay.tsx` in an always-on-top `overlay` window, positioned by `ui/src-tauri/src/overlay_bridge.rs`. The session re-sends `Show` every 2 s while a block holds (`crates/session/src/overlay.rs`), so a closed or hidden overlay, or a restarted UI, self-heals; it relaunches the UI if it is not running. Both ends verify the other is a genuine Tether binary (`st_win32::peer_is_trusted`). Quit hides the overlay only once the app actually closed. There is no keyboard hook.
- **Session 1 Hz log quietness**: The session sampling front runs on a 1 Hz cycle. It must **never emit `INFO`-level logs for steady-state periodic flushes** (such as routine usage reports, keepalive ticks, or regular window focus changes). Routine per-second operations belong in `DEBUG`/`TRACE`, reserving `INFO` exclusively for process startup, link disconnects/reconnects, and explicit errors.
- **Web filtering & DNS architecture**: Domain blocking operates via native Windows hosts file enforcement (`st-enforce-win`), mapping blocked domains to `0.0.0.0` without requiring an active proxy listening on port 53. Network-wide adult and security protection is configured via Cloudflare Family DNS (`1.1.1.3` / `1.0.0.3`) at the adapter level with automatic previous DNS restoration on disable/uninstall.

---

## 7. Mandatory Documentation Updates (Context Preservation)

- **Continuous Documentation**: Each new feature, architectural adjustment, styling overhaul, or bugfix **must be recorded in the relevant document in `docs/`** (`docs/ARCHITECTURE.md`, `docs/UI_SPECIFICATION.md`, `docs/IPC_CATALOG.md`, `docs/THREAT_MODEL.md`, `docs/DESIGN_SYSTEM.md`, or a decision record in `docs/adr/`).
- **Docs describe the current state only.** Update or delete what a change makes untrue, in the same change; do not append dated changelog sections ("Phase 2", "polish pass") — history belongs in commit messages and ADRs. Plans and designs that aren't built yet go in an ADR, never in the present tense in ARCHITECTURE or UI_SPECIFICATION. The same goes for code comments: no notes about removed designs or old milestones.
- **Context Preservation**: Agents must never leave the repository's documentation stale after modifying code or UI structures. Every session must leave behind an updated, truthful record of changes made, ensuring zero loss of operational context across agent turns.

