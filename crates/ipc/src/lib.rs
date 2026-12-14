//! Wire protocol between the UI, the session helper and the privileged agent.
//!
//! Deliberately transport-agnostic: framing works over anything implementing
//! `Read`/`Write`, so the same code serves a Windows named pipe and a Unix
//! domain socket, and tests can use an in-memory buffer.
//!
//! # Security posture
//!
//! The agent is the only component that may touch the database, the hosts file
//! or another process. Everything else asks. That is what makes "just edit the
//! database" not the easiest bypass, so this boundary must stay narrow:
//!
//! * The transport is local only. Never bind a TCP socket.
//! * The agent authenticates the peer at accept time (pipe ACL on Windows,
//!   `SO_PEERCRED` on Linux) and again per privileged request.
//! * Anything that loosens enforcement carries a PIN, which the agent checks
//!   centrally (its `auth` module) before dispatching: limits, overrides,
//!   quitting a blocked app, removing a web block, recategorising an app,
//!   editing/disabling/deleting a schedule, allowlisting, and any
//!   [`Request::SetSetting`] that `st_core::settings::SettingKey::is_loosening`
//!   flags. Repeated wrong credentials trip [`ErrorCode::RateLimited`].

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use st_core::daykey::DayKey;
use st_core::model::AppKey;
use thiserror::Error;
use ts_rs::TS;

pub mod transport;

/// Rejects oversized frames before allocating, so a malformed or hostile length
/// prefix cannot exhaust memory.
pub const MAX_FRAME_BYTES: u32 = 8 * 1024 * 1024;

/// Canonical local endpoint name shared by the agent (server), the session
/// helper and the UI host (clients).
///
/// The transport functions take this *bare* name: on Windows,
/// [`transport::server_accept`] / [`transport::client_connect`] build the full
/// NT path `\\.\pipe\{PIPE_NAME}` from it. A future Unix port would place a
/// socket named after the same constant, so clients keep one source of truth.
/// The duplicates in `agent`/`session`/`src-tauri` are legacy and should be
/// replaced by this constant when those crates are rewired.
pub const PIPE_NAME: &str = "screentime";

/// Named pipe used by the session tracker front to command the UI's block overlay.
pub const OVERLAY_PIPE_NAME: &str = "screentime_overlay_bridge";

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed message: {0}")]
    Codec(#[from] serde_json::Error),
    #[error("frame of {size} bytes exceeds the {MAX_FRAME_BYTES} byte limit")]
    FrameTooLarge { size: u32 },
    #[error("peer closed the connection")]
    Closed,
}

pub type Result<T> = std::result::Result<T, IpcError>;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Liveness probe. Also how the UI detects that the agent has been stopped.
    Ping,
    /// Dashboard payload for one day.
    DaySummary {
        day: DayKey,
        /// The account to show; `None` is the caller's own. Another account's
        /// data needs the PIN (docs/adr/0005-per-account-usage.md).
        #[serde(default)]
        #[ts(as = "Option<i32>")]
        account_id: Option<i64>,
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    /// Dashboard payload for the 7 days ending at `end_day` (inclusive),
    /// plus the previous week's total for the week-over-week comparison.
    WeeklySummary {
        end_day: DayKey,
        /// The account to show; `None` is the caller's own. Another account's
        /// data needs the PIN (docs/adr/0005-per-account-usage.md).
        #[serde(default)]
        #[ts(as = "Option<i32>")]
        account_id: Option<i64>,
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    /// Enforcement state and which capabilities are actually available, so the
    /// UI can be honest about degraded modes.
    Status,
    /// Reclassify an app. `primary` drives reporting; `tags` only affect limits.
    Categorize {
        #[ts(as = "i32")]
        app_id: i64,
        #[ts(as = "Option<i32>")]
        primary: Option<i64>,
        #[ts(as = "Vec<i32>")]
        tags: Vec<i64>,
        /// Required (once a PIN is configured) when the change loosens
        /// enforcement; see `st_core::settings` and the agent's `auth` module.
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    /// Everything the limit editor needs in one round trip: apps, categories
    /// and current limits.
    Catalog,
    /// Which apps are currently blocked, for the overlay owner (the session
    /// helper). Polled, so the session helper knows when to show/hide its
    /// overlay.
    BlockedApps,
    /// The block screen's "Close" button: end the app's process tree. Only
    /// ever a deliberate choice by the person.
    CloseApps {
        #[ts(as = "i32")]
        app_id: i64,
        pin: String,
    },
    /// Create or update a limit. Tightening applies at once; loosening is
    /// subject to the cooldown, which is why the response carries an effective
    /// time rather than just success.
    SetLimit {
        target: LimitTargetDto,
        default_minutes: u32,
        weekday_minutes: [Option<u32>; 7],
        enabled: bool,
        pin: String,
    },
    /// A new budget for a group of apps. Adding a budget only tightens, so
    /// it applies at once.
    CreateBudget {
        name: Option<String>,
        members: BudgetMembersDto,
        default_minutes: u32,
        weekday_minutes: [Option<u32>; 7],
        pin: String,
    },
    /// Change which apps a budget holds, and its name. Applies at once and
    /// needs the PIN when one is set, whether it adds or leaves out an app
    /// (docs/adr/0008).
    SetBudgetApps {
        #[ts(as = "i32")]
        group_id: i64,
        name: Option<String>,
        members: BudgetMembersDto,
        pin: String,
    },
    /// Remove a limit. Loosening, so always subject to the cooldown.
    DeleteLimit {
        target: LimitTargetDto,
        pin: String,
    },
    /// Abort a pending limit change before it takes effect.
    CancelPendingLimit {
        target: LimitTargetDto,
        pin: String,
    },
    /// "+15 minutes", PIN gated, refused outright in strict mode.
    GrantOverride {
        target: LimitTargetDto,
        #[ts(as = "i32")]
        seconds: i64,
        pin: String,
        /// The account the extra time is for; `None` is the caller's own.
        #[serde(default)]
        #[ts(as = "Option<i32>")]
        account_id: Option<i64>,
    },
    /// "+15 minutes" for one app: extra time on every budget that is
    /// blocking it right now. Same safeguards as `GrantOverride`.
    ExtendApp {
        #[ts(as = "i32")]
        app_id: i64,
        #[ts(as = "i32")]
        seconds: i64,
        pin: String,
        /// The account the extra time is for; `None` is the caller's own.
        #[serde(default)]
        #[ts(as = "Option<i32>")]
        account_id: Option<i64>,
    },
    /// Set or change the PIN. `current_pin` must match the existing PIN once
    /// one is configured; the first set (no PIN yet) can pass `None`. The
    /// reply carries a fresh recovery code (see [`Response::PinVault`]).
    SetPin {
        new_pin: String,
        current_pin: Option<String>,
    },
    /// Replace a forgotten PIN using its recovery code. Rotates both the PIN
    /// and the recovery code; the reply carries the NEW code.
    RecoverPin {
        recovery_code: String,
        new_pin: String,
    },
    /// Dismantle the vault entirely. `credential` may be either the current
    /// PIN or the current recovery code — removing the gate must require the
    /// same proof of ownership as changing it.
    RemovePin {
        credential: String,
    },
    SetSetting {
        key: String,
        value: String,
        /// Required (once a PIN is configured) when the change loosens
        /// enforcement; see `st_core::settings` and the agent's `auth` module.
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    /// Usage reported by the session helper, which is the only component able
    /// to see the focused window. See [`ReportUsageDto`] for the contract.
    ReportUsage {
        report: ReportUsageDto,
    },

    /// List all downtime schedules.
    ListSchedules,
    CreateSchedule {
        name: String,
        weekday_mask: u8,
        start_minute: u32,
        end_minute: u32,
    },
    UpdateSchedule {
        #[ts(as = "i32")]
        id: i64,
        name: String,
        weekday_mask: u8,
        start_minute: u32,
        end_minute: u32,
        /// Required (once a PIN is configured) when the change loosens
        /// enforcement; see `st_core::settings` and the agent's `auth` module.
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    SetScheduleEnabled {
        #[ts(as = "i32")]
        id: i64,
        enabled: bool,
        /// Required (once a PIN is configured) when the change loosens
        /// enforcement; see `st_core::settings` and the agent's `auth` module.
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    DeleteSchedule {
        #[ts(as = "i32")]
        id: i64,
        /// Required (once a PIN is configured) when the change loosens
        /// enforcement; see `st_core::settings` and the agent's `auth` module.
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    ListManualBlocks,
    AddManualBlock {
        domain: String,
    },
    RemoveManualBlock {
        domain: String,
        pin: String,
    },
    /// List all always-allowed subjects for downtime.
    ListAllowlist,
    SetAllowlist {
        subject_type: String,
        #[ts(as = "i32")]
        subject_id: i64,
        allowed: bool,
        /// Required (once a PIN is configured) when the change loosens
        /// enforcement; see `st_core::settings` and the agent's `auth` module.
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    /// Check a PIN without changing anything, for UI-only reveals (e.g. the
    /// hidden adult-domain list). Answers `Accepted` or `bad_pin`, and counts
    /// against the same brute-force throttle as every other credential check.
    VerifyPin {
        pin: String,
    },
    /// Register applications discovered on the local system (proactive app discovery).
    RegisterDiscoveredApps {
        apps: Vec<DiscoveredAppDto>,
    },
    /// The block screen's "What were you about to do?" for a blocked app:
    /// `finish`, `bored` or `habit` (`st_core::reasons::BlockReason`). The
    /// agent files it under its own current day; one answer per app per day.
    /// Never changes enforcement, so it needs no PIN.
    RecordBlockReason {
        #[ts(as = "i32")]
        app_id: i64,
        reason: String,
    },
    /// How often each block-screen reason was given between two days
    /// (inclusive). Answers [`Response::BlockReasons`].
    BlockReasons {
        from_day: DayKey,
        to_day: DayKey,
        /// The account to show; `None` is the caller's own. Another account's
        /// data needs the PIN (docs/adr/0005-per-account-usage.md).
        #[serde(default)]
        #[ts(as = "Option<i32>")]
        account_id: Option<i64>,
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
    /// Every Windows account Tether has met. Answers [`Response::Accounts`].
    ListAccounts,
    /// Watch an account (limits apply) or stop watching it. Stopping loosens
    /// enforcement, so it needs the PIN.
    SetAccountSupervised {
        #[ts(as = "i32")]
        account_id: i64,
        supervised: bool,
        #[serde(default)]
        #[ts(optional)]
        pin: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DiscoveredAppDto {
    pub key: AppKey,
    pub display_name: String,
    pub publisher: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct HudStateDto {
    #[ts(as = "i32")]
    pub remaining_secs: i64,
    pub is_timer: bool,
}

/// Request sent across the overlay bridge from `screentime-session` to `screentime-ui`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverlayBridgeRequest {
    /// Show the overlay covering the specified app and geometry.
    Show {
        #[ts(as = "i32")]
        app_id: i64,
        label: String,
        pin_locked: bool,
        #[ts(as = "Option<i32>")]
        target_hwnd: Option<i64>,
        process_id: u32,
        rect: Option<OverlayRectDto>,
    },
    /// Dismiss the active overlay.
    Hide,
    /// Liveness ping.
    Ping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OverlayRectDto {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Acknowledgement / response sent from `screentime-ui` back to `screentime-session`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverlayBridgeResponse {
    Ack,
    Error { message: String },
}

/// Active overlay state surfaced to the frontend React layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OverlayActiveStateDto {
    #[ts(as = "i32")]
    pub app_id: i64,
    pub label: String,
    pub pin_locked: bool,
    #[ts(as = "i32")]
    pub target_hwnd: i64,
    pub process_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Pong,
    DaySummary(DaySummaryDto),
    WeeklySummary(WeeklySummaryDto),
    Status(StatusDto),
    Catalog(CatalogDto),
    BlockedApps(BlockedAppsDto),
    /// Accepted, with the instant the change actually takes effect. Equal to
    /// "now" for tightening, up to 24 hours out for loosening.
    ///
    /// Also the acknowledgement for [`Request::ReportUsage`], where
    /// `effective_utc` carries the agent's *ingest* instant (RFC 3339) rather
    /// than an enforcement time: the session helper can compare it against its
    /// own send clock to detect and compensate for skew.
    Accepted {
        effective_utc: String,
        hud: Option<HudStateDto>,
    },
    /// Acknowledgement for the PIN vault operations ([`Request::SetPin`] and
    /// [`Request::RecoverPin`]). `recovery_code` is the freshly minted
    /// one-time code: the agent stores only its hash, so this reply is the
    /// ONLY place the plaintext ever appears and the UI must surface it for
    /// the user to write down. Codes rotate on every vault change.
    PinVault {
        recovery_code: String,
    },
    Error {
        code: ErrorCode,
        message: String,
    },

    /// All downtime schedules.
    Schedules(SchedulesDto),
    /// The schedule a [`Request::CreateSchedule`] just inserted.
    ScheduleCreated(ScheduleDto),
    /// All always-allowed subjects for downtime.
    Allowlist(AllowlistDto),
    ManualBlocks {
        domains: Vec<String>,
    },
    /// Counts for [`Request::BlockReasons`], most common first.
    BlockReasons(BlockReasonsDto),
    /// Answer to [`Request::ListAccounts`].
    Accounts(AccountsDto),
}

/// A Windows account Tether knows (docs/adr/0005-per-account-usage.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AccountDto {
    #[ts(as = "i32")]
    pub id: i64,
    /// Full name when the account has one, else its user name.
    pub name: String,
    /// Limits apply to this account.
    pub supervised: bool,
    /// The account of the process that asked.
    pub is_caller: bool,
    pub last_seen_utc: String,
}

/// The payload of `Response::Accounts`, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AccountsDto {
    pub accounts: Vec<AccountDto>,
}

/// One block-screen reason and how often it was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BlockReasonCountDto {
    /// `finish`, `bored` or `habit`.
    pub reason: String,
    pub count: u32,
}

/// The payload of `Response::BlockReasons`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BlockReasonsDto {
    pub counts: Vec<BlockReasonCountDto>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadPin,
    /// Rejected because the anti-impulse cooldown has not elapsed.
    CooldownActive,
    /// Refused because strict mode is on.
    StrictMode,
    /// The category is `never_block`, so it cannot carry a limit.
    NotLimitable,
    NotFound,
    /// The request itself was invalid: a malformed payload, an out-of-range
    /// value or an unknown target id. Callers previously abused [`ErrorCode::
    /// BadPin`] for "unknown target"; use this instead so the UI can say
    /// something honest.
    BadRequest,
    Internal,
    /// Too many wrong PINs or recovery codes in a row: credential checks are
    /// refused until the lockout in the message has elapsed.
    RateLimited,
}

/// A batch of foreground-window observations from the session helper.
///
/// # Contract
///
/// * **Sampling.** The helper samples the focused window locally at ~1 Hz and
///   collapses consecutive identical samples (same app, same idle bucket) into
///   single observations carrying the accumulated seconds, so a two-hour
///   session is one observation rather than 7200. `window_title` is sampled at
///   most once per collapse window; it is advisory (shown in the UI), never
///   part of app identity.
/// * **Batching.** Observations are buffered client-side and flushed as one
///   `ReportUsage` request every few seconds of activity (and once before the
///   helper exits). Batches bound pipe traffic without delaying data much;
///   the agent must not rely on batch boundaries for anything.
/// * **Ordering.** Within a batch, observations are ordered ascending by
///   `observed_at_utc`. Across batches, ordering is only guaranteed per
///   connection; the agent tolerates interleaved helpers (fast user
///   switching) by attributing usage per `app_key` + day.
/// * **Idempotency.** The transport is one-request-per-connection, so a lost
///   response forces a resend that may double-deliver an entire batch. Ingestion
///   must therefore be idempotent: identical `(app_key, observed_at_utc)`
///   pairs collapse, and seconds accumulate additively otherwise.
/// * **Clocks.** `observed_at_utc` uses the helper's wall clock and is trusted
///   for day-bucketing only after the agent sanity-checks it against its own
///   receive time ([`Response::Accepted`]'s `effective_utc` lets the helper
///   measure skew). Large divergence is clamped, not trusted.
///
/// The agent replies with [`Response::Accepted`] on success; any
/// [`Response::Error`] means the whole batch was discarded and should be
/// retried after backoff (it was not partially applied).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ReportUsageDto {
    pub observations: Vec<ObservationDto>,
    #[serde(default)]
    pub focused_key: Option<AppKey>,
}

/// One collapsed foreground-window sample taken by the session helper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ObservationDto {
    /// Identity of the application that had focus, using the canonical
    /// [`AppKey`] form so the agent can join directly against its catalog
    /// without re-parsing strings.
    pub app_key: AppKey,
    /// Foreground window title, when one could be read. Advisory only.
    pub window_title: Option<String>,
    /// Seconds the user had no input at sampling time, so the agent can
    /// discount idle-but-focused time. Saturating: large values mean "idle".
    pub idle_seconds: u32,
    /// RFC 3339 UTC instant this observation ends at (the sampler collapses
    /// backwards from here). See the clock rules in [`ReportUsageDto`].
    pub observed_at_utc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LimitTargetDto {
    /// A budget's group of apps (docs/adr/0008-budgets-as-app-groups.md).
    Group {
        #[ts(as = "i32")]
        id: i64,
    },
    Total,
}

/// The apps a budget holds: those in the categories it follows, plus apps
/// added by hand, minus apps left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BudgetMembersDto {
    #[ts(as = "Vec<i32>")]
    pub categories: Vec<i64>,
    #[ts(as = "Vec<i32>")]
    pub added: Vec<i64>,
    #[ts(as = "Vec<i32>")]
    pub left_out: Vec<i64>,
}

/// Today's use of one enabled budget, so the UI shows exactly what the
/// engine enforces.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct BudgetUseDto {
    pub target: LimitTargetDto,
    /// Seconds counted against it today.
    #[ts(as = "i32")]
    pub used_seconds: i64,
    /// Today's allowance (the weekday's minutes), in seconds.
    #[ts(as = "i32")]
    pub allowed_seconds: i64,
    /// When extra time granted today runs out, if it has not yet.
    pub timer_expires_utc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DaySummaryDto {
    pub day: DayKey,
    #[ts(as = "i32")]
    pub total_seconds: i64,
    /// Per-app usage, already sorted descending by the agent so the UI does no
    /// work on the main thread.
    pub apps: Vec<UsageRowDto>,
    /// Per-primary-category usage. Sums to `total_seconds`; tags are excluded
    /// here precisely so the chart cannot exceed 100%.
    pub categories: Vec<UsageRowDto>,
    /// Today's use of every enabled budget.
    pub budgets: Vec<BudgetUseDto>,
    /// Chronological usage intervals for the true timeline.
    pub intervals: Vec<IntervalDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IntervalDto {
    pub start_utc: String,
    #[ts(as = "i32")]
    pub duration_seconds: i64,
    #[ts(as = "i32")]
    pub app_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UsageRowDto {
    // `as = "i32"`: ts-rs >= 10 renders 64-bit ints as `bigint`, but these
    // values travel as JSON numbers over IPC (all well inside 2^53), so the
    // bindings must say `number`. Same pattern below wherever an i64 crosses.
    #[ts(as = "i32")]
    pub id: i64,
    pub label: String,
    #[ts(as = "i32")]
    pub seconds: i64,
    pub color: Option<String>,
    pub blocked: bool,
}

/// Seven-day trend for the dashboard: one grand total per day plus the
/// previous week's total, so the UI can render a week of bars and a
/// week-over-week delta in a single round trip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct WeeklySummaryDto {
    /// Exactly seven entries covering the 7 days ending at the requested
    /// `end_day` (inclusive), ordered oldest → newest. Days without usage
    /// appear as zero, never as holes — the chart always has seven bars.
    pub days: Vec<DailyTotalDto>,
    /// Total seconds for the 7 days immediately before `days`.
    #[ts(as = "i32")]
    pub previous_week_total: i64,
}

/// One day's grand total inside a [`WeeklySummaryDto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DailyTotalDto {
    pub day: DayKey,
    #[ts(as = "i32")]
    pub total_seconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct StatusDto {
    pub agent_version: String,
    pub tracker_backend: String,
    pub enforcement_backend: String,
    pub filter_backend: String,
    /// False under Wayland, or wherever the tracker cannot see the focused
    /// window. The UI must show a banner rather than an empty dashboard.
    pub tracking_available: bool,
    pub blocks_encrypted_dns: bool,
    pub strict_mode: bool,
    pub pin_configured: bool,
    pub show_hud_overlay: bool,
    #[serde(default)]
    pub show_hud_in_fullscreen: bool,
    #[serde(default = "default_hud_peek_hotkey")]
    pub hud_peek_hotkey: String,
    #[serde(default = "default_alert_volume")]
    #[ts(as = "i32")]
    pub alert_volume: i64,
    #[ts(as = "i32")]
    pub limit_cooldown_hours: i64,
    #[ts(as = "i32")]
    pub day_start_minutes: i64,
    #[ts(as = "i32")]
    pub idle_threshold_secs: i64,
    /// The active filter can enforce wildcard (subdomain) rules. Always false
    /// today: the hosts file blocks exactly the names it is given.
    pub wildcard_domains: bool,
    /// The active filter can block individual URL paths. Always false, since
    /// neither `hosts` nor DNS can see a path; only a browser extension can.
    pub path_level: bool,
    pub family_dns_enabled: bool,
    /// Who Tether is set up for: "self" or "guardian" (first-run choice).
    #[serde(default = "default_profile")]
    pub profile: String,
    /// The Windows account of the process that asked, when it could be told.
    #[serde(default)]
    pub account: Option<AccountDto>,
}

fn default_profile() -> String {
    "self".into()
}

fn default_hud_peek_hotkey() -> String {
    "Ctrl+Alt+T".to_string()
}

fn default_alert_volume() -> i64 {
    80
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PendingLimitDto {
    #[ts(as = "i32")]
    pub id: i64,
    pub target: LimitTargetDto,
    pub action: String, // "update" or "delete"
    pub default_minutes: Option<u32>,
    pub weekday_minutes: Option<[Option<u32>; 7]>,
    pub enabled: Option<bool>,
    pub effective_from_utc: String,
}

/// Everything the limit editor needs, in one round trip.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CatalogDto {
    pub apps: Vec<AppDto>,
    pub categories: Vec<CategoryDto>,
    pub limits: Vec<LimitDto>,
    pub pending_limits: Vec<PendingLimitDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AppDto {
    #[ts(as = "i32")]
    pub id: i64,
    pub key: String,
    pub display_name: String,
    #[ts(as = "i32")]
    pub primary_category: i64,
    #[ts(as = "Vec<i32>")]
    pub tags: Vec<i64>,
    pub user_classified: bool,
    /// Who makes it, from its version info or the uninstall registry.
    pub publisher: Option<String>,
    /// How it was sorted (docs/adr/0007): `user`, `signature` (a known app),
    /// `path` (a game library folder), `publisher`, `keyword` (a guess from
    /// its name) or `none` (not sorted).
    pub classified_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CategoryDto {
    #[ts(as = "i32")]
    pub id: i64,
    pub slug: String,
    pub name: String,
    /// `limitable` | `block_only` | `never_block`.
    pub kind: String,
    pub color: String,
    pub builtin: bool,
    /// One of the eight groups a person picks from (`st_core::category::Group`
    /// slugs: games, social, video, music, chat, work, browse, other).
    pub group: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct LimitDto {
    #[ts(as = "i32")]
    pub id: i64,
    pub target: LimitTargetDto,
    /// The budget's own name; `None` means name it from what it holds.
    pub name: Option<String>,
    /// Empty for the total budget.
    pub members: BudgetMembersDto,
    pub default_minutes: u32,
    pub weekday_minutes: [Option<u32>; 7],
    pub enabled: bool,
    pub timer_expires_utc: Option<String>,
}

/// A currently-blocked app, as reported to the overlay owner.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct BlockedAppDto {
    #[ts(as = "i32")]
    pub app_id: i64,
    pub label: String,
    /// Canonical `kind:value` app key, so the session helper can match the
    /// focused window to the blocked app.
    pub app_key: String,
}

/// The payload of `Response::BlockedApps`. Wrapped in a struct (not a bare
/// `Vec`) because `Response` is internally tagged: Serde cannot tag a newtype
/// variant that is a sequence.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct BlockedAppsDto {
    pub blocked: Vec<BlockedAppDto>,
}

/// One downtime schedule window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ScheduleDto {
    #[ts(as = "i32")]
    pub id: i64,
    pub name: String,
    pub weekday_mask: u8,
    pub start_minute: u32,
    pub end_minute: u32,
    pub enabled: bool,
}

/// The payload of `Response::Schedules`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SchedulesDto {
    pub schedules: Vec<ScheduleDto>,
}

/// One allowlisted subject (app or site).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AllowlistItemDto {
    pub subject_type: String,
    #[ts(as = "i32")]
    pub subject_id: i64,
    pub name: String,
}

/// The payload of `Response::Allowlist`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AllowlistDto {
    pub items: Vec<AllowlistItemDto>,
}

/// Write one length-prefixed JSON frame.
pub fn write_message<W: Write, T: Serialize>(writer: &mut W, message: &T) -> Result<()> {
    let payload = serde_json::to_vec(message)?;
    let size =
        u32::try_from(payload.len()).map_err(|_| IpcError::FrameTooLarge { size: u32::MAX })?;
    if size > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge { size });
    }
    writer.write_all(&size.to_le_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

/// Read one length-prefixed JSON frame.
pub fn read_message<R: Read, T: for<'de> Deserialize<'de>>(reader: &mut R) -> Result<T> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(IpcError::Closed),
        Err(e) => return Err(IpcError::Io(e)),
    }

    let size = u32::from_le_bytes(len_buf);
    if size > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge { size });
    }

    let mut payload = vec![0u8; size as usize];
    reader.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn request_round_trips() {
        let mut buf = Vec::new();
        write_message(
            &mut buf,
            &Request::DaySummary {
                day: DayKey(20260820),
                account_id: None,
                pin: None,
            },
        )
        .expect("write");

        let mut cursor = Cursor::new(buf);
        let decoded: Request = read_message(&mut cursor).expect("read");
        assert!(matches!(
            decoded,
            Request::DaySummary { day, .. } if day == DayKey(20260820)
        ));
    }

    #[test]
    fn multiple_frames_stream_in_order() {
        let mut buf = Vec::new();
        write_message(&mut buf, &Request::Ping).expect("w1");
        write_message(&mut buf, &Request::Status).expect("w2");

        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Ok(Request::Ping)
        ));
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Ok(Request::Status)
        ));
    }

    #[test]
    fn a_clean_close_is_distinguishable_from_an_error() {
        let mut cursor = Cursor::new(Vec::new());
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Err(IpcError::Closed)
        ));
    }

    #[test]
    fn an_absurd_length_prefix_is_rejected_before_allocating() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Err(IpcError::FrameTooLarge { .. })
        ));
    }

    #[test]
    fn truncated_payload_is_an_error_not_a_partial_parse() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&64u32.to_le_bytes());
        buf.extend_from_slice(b"{\"type\":\"ping\"");
        let mut cursor = Cursor::new(buf);
        assert!(read_message::<_, Request>(&mut cursor).is_err());
    }

    #[test]
    fn error_responses_serialise_with_stable_codes() {
        // These strings are wire-visible (the UI and session helper switch on
        // them), so they may only change deliberately.
        let cases: &[(ErrorCode, &str)] = &[
            (ErrorCode::BadPin, "\"bad_pin\""),
            (ErrorCode::CooldownActive, "\"cooldown_active\""),
            (ErrorCode::StrictMode, "\"strict_mode\""),
            (ErrorCode::NotLimitable, "\"not_limitable\""),
            (ErrorCode::NotFound, "\"not_found\""),
            (ErrorCode::BadRequest, "\"bad_request\""),
            (ErrorCode::Internal, "\"internal\""),
            (ErrorCode::RateLimited, "\"rate_limited\""),
        ];
        for (code, expected) in cases {
            let json = serde_json::to_string(&Response::Error {
                code: *code,
                message: "nope".into(),
            })
            .expect("serialise");
            assert!(
                json.contains(expected),
                "expected {expected} in payload for {code:?}: {json}"
            );
        }
    }

    #[test]
    fn loosening_requests_from_older_clients_parse_without_a_pin() {
        // Clients predating the central PIN gate never sent `pin`; their frames
        // must still parse (the agent then treats the PIN as empty).
        let frames = [
            r#"{"type":"set_setting","key":"alert_volume","value":"50"}"#,
            r#"{"type":"categorize","app_id":1,"primary":2,"tags":[]}"#,
            r#"{"type":"set_schedule_enabled","id":1,"enabled":false}"#,
            r#"{"type":"delete_schedule","id":1}"#,
            r#"{"type":"set_allowlist","subject_type":"app","subject_id":1,"allowed":true}"#,
            r#"{"type":"update_schedule","id":1,"name":"n","weekday_mask":1,"start_minute":0,"end_minute":60}"#,
        ];
        for frame in frames {
            let request: Request = serde_json::from_str(frame).expect(frame);
            let json = serde_json::to_value(&request).expect("serialise");
            assert!(
                json.get("pin").is_some(),
                "pin field present after round trip: {json}"
            );
        }
    }

    #[test]
    fn blocked_apps_request_round_trips() {
        let mut buf = Vec::new();
        write_message(&mut buf, &Request::BlockedApps).expect("write");
        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Ok(Request::BlockedApps)
        ));
    }

    #[test]
    fn weekly_summary_request_round_trips() {
        let mut buf = Vec::new();
        write_message(
            &mut buf,
            &Request::WeeklySummary {
                end_day: DayKey(20260823),
                account_id: None,
                pin: None,
            },
        )
        .expect("write");
        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Ok(Request::WeeklySummary { end_day, .. }) if end_day == DayKey(20260823)
        ));
    }

    #[test]
    fn weekly_summary_response_serialises_with_the_type_tag_and_stable_fields() {
        // Wire-visible shape: the UI charts `days` and renders the delta from
        // `previous_week_total`, so both field names are contract.
        let response = Response::WeeklySummary(WeeklySummaryDto {
            days: vec![
                DailyTotalDto {
                    day: DayKey(20260817),
                    total_seconds: 0,
                },
                DailyTotalDto {
                    day: DayKey(20260818),
                    total_seconds: 3600,
                },
            ],
            previous_week_total: 7200,
        });
        let json = serde_json::to_string(&response).expect("serialise");
        assert!(
            json.contains("\"type\":\"weekly_summary\""),
            "tag missing: {json}"
        );
        assert!(json.contains("\"day\":20260817"));
        assert!(json.contains("\"total_seconds\":3600"));
        assert!(json.contains("\"previous_week_total\":7200"));
    }

    #[test]
    fn close_apps_request_round_trips_with_pin() {
        let mut buf = Vec::new();
        write_message(
            &mut buf,
            &Request::CloseApps {
                app_id: 6,
                pin: "1234".into(),
            },
        )
        .expect("write");
        let mut cursor = Cursor::new(buf);
        assert!(matches!(
            read_message::<_, Request>(&mut cursor),
            Ok(Request::CloseApps { app_id: 6, pin }) if pin == "1234"
        ));
    }

    #[test]
    fn blocked_app_dto_serialises_with_stable_fields() {
        let json = serde_json::to_string(&BlockedAppDto {
            app_id: 6,
            label: "Elden Ring".into(),
            app_key: "win-exe:c:\\games\\elden ring\\game\\eldenring.exe".into(),
        })
        .expect("serialise");
        assert!(json.contains("\"app_id\":6"));
        assert!(json.contains("Elden Ring"));
        assert!(json.contains("win-exe:"));
    }

    #[test]
    fn blocked_apps_response_serialises_with_the_type_tag() {
        // Regression: `Response` is internally tagged, so the payload must be a
        // struct (wrapping the Vec), not a bare sequence.
        let response = Response::BlockedApps(BlockedAppsDto {
            blocked: vec![BlockedAppDto {
                app_id: 6,
                label: "Elden Ring".into(),
                app_key: "win-exe:eldenring.exe".into(),
            }],
        });
        let json = serde_json::to_string(&response).expect("serialise");
        assert!(
            json.contains("\"type\":\"blocked_apps\""),
            "tag missing: {json}"
        );
        assert!(json.contains("Elden Ring"));
    }

    /// A representative batch, as the session helper would send it.
    fn sample_report() -> ReportUsageDto {
        ReportUsageDto {
            observations: vec![
                ObservationDto {
                    app_key: AppKey::windows_exe("C:\\Apps\\Game\\game.exe"),
                    window_title: Some("Elden Ring".into()),
                    idle_seconds: 0,
                    observed_at_utc: "2026-08-25T10:00:30Z".into(),
                },
                ObservationDto {
                    app_key: AppKey::WindowsAumid(
                        "Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MSEDGE".into(),
                    ),
                    window_title: None,
                    idle_seconds: 45,
                    observed_at_utc: "2026-08-25T10:01:00Z".into(),
                },
            ],
            focused_key: None,
        }
    }

    #[test]
    fn report_usage_round_trips_through_framing() {
        let mut buf = Vec::new();
        write_message(
            &mut buf,
            &Request::ReportUsage {
                report: sample_report(),
            },
        )
        .expect("write");

        let mut cursor = Cursor::new(buf);
        let decoded: Request = read_message(&mut cursor).expect("read");
        assert!(matches!(
            decoded,
            Request::ReportUsage { report } if report == sample_report()
        ));
    }

    #[test]
    fn report_usage_serialises_with_the_type_tag() {
        let json = serde_json::to_string(&Request::ReportUsage {
            report: sample_report(),
        })
        .expect("serialise");
        assert!(
            json.contains("\"type\":\"report_usage\""),
            "tag missing: {json}"
        );
    }

    #[test]
    fn report_usage_payload_serialises_with_stable_fields() {
        // Wire-visible shape: the agent joins `app_key` against its catalog and
        // buckets on `observed_at_utc`, so field names and the externally
        // tagged `AppKey` form are contract.
        let json = serde_json::to_string(&sample_report()).expect("serialise");
        assert!(json.contains("\"observations\":["));
        assert!(json.contains("\"app_key\":{\"windows_exe\":\"c:\\\\apps\\\\game\\\\game.exe\"}"));
        assert!(json.contains("\"windows_aumid\""));
        assert!(json.contains("\"window_title\":null"));
        assert!(json.contains("\"idle_seconds\":45"));
        assert!(json.contains("\"observed_at_utc\":\"2026-08-25T10:01:00Z\""));

        let ack = serde_json::to_string(&Response::Accepted {
            effective_utc: "2026-08-25T10:01:00Z".into(),
            hud: None,
        })
        .expect("serialise");
        assert!(ack.contains("\"type\":\"accepted\""), "tag missing: {ack}");
        assert!(ack.contains("\"effective_utc\""));
    }

    /// Regenerates the committed TypeScript bindings under
    /// `ui/src/types/generated/`. Run via `cargo test -p st-ipc
    /// export_ts_bindings`. Uses `export_all_to` (not `#[ts(export)]`) so the
    /// output location is pinned to the repo instead of depending on
    /// `TS_RS_EXPORT_DIR` or the working directory.
    #[test]
    fn export_ts_bindings() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/types/generated");
        std::fs::create_dir_all(&dir).expect("create generated dir");
        // Start from empty so a removed DTO cannot leave a stale binding
        // behind; every file in this directory is generated.
        for entry in std::fs::read_dir(&dir)
            .expect("read generated dir")
            .flatten()
        {
            if entry.path().extension().is_some_and(|ext| ext == "ts") {
                std::fs::remove_file(entry.path()).expect("remove stale binding");
            }
        }
        // Export both protocol roots; every consumed DTO (and its transitive
        // dependencies in st-core) is reachable from one of them.
        Response::export_all_to(&dir).expect("export response bindings");
        Request::export_all_to(&dir).expect("export request bindings");
        OverlayBridgeRequest::export_all_to(&dir).expect("export overlay bridge request bindings");
        OverlayBridgeResponse::export_all_to(&dir)
            .expect("export overlay bridge response bindings");
        OverlayActiveStateDto::export_all_to(&dir).expect("export overlay active state bindings");
    }
}
