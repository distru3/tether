import type { AccountsDto } from "./types/generated/AccountsDto";
import type { BlockReasonsDto } from "./types/generated/BlockReasonsDto";
import { invoke } from "@tauri-apps/api/core";

import type { ErrorCode } from "./types/generated/ErrorCode";
import type { CatalogDto } from "./types/generated/CatalogDto";
import type { DaySummaryDto } from "./types/generated/DaySummaryDto";
import type { BudgetMembersDto } from "./types/generated/BudgetMembersDto";
import type { LimitTargetDto } from "./types/generated/LimitTargetDto";
import type { StatusDto } from "./types/generated/StatusDto";
import type { WeeklySummaryDto } from "./types/generated/WeeklySummaryDto";
import type { ScheduleDto } from "./types/generated/ScheduleDto";
import type { SchedulesDto } from "./types/generated/SchedulesDto";
import type { AllowlistDto } from "./types/generated/AllowlistDto";
import type { AllowlistItemDto } from "./types/generated/AllowlistItemDto";
import type { OverlayActiveStateDto } from "./types/generated/OverlayActiveStateDto";

export type { ErrorCode, ScheduleDto, SchedulesDto, AllowlistDto, AllowlistItemDto, OverlayActiveStateDto };

export const OVERRIDE_SECONDS = 15 * 60;

/**
 * Monday-first per-day minute overrides, mirroring `LimitDto.weekday_minutes`:
 * null on a day means "fall back to default_minutes that day".
 */
export type WeekdayMinutes = [
    number | null,
    number | null,
    number | null,
    number | null,
    number | null,
    number | null,
    number | null,
];

export function getStatus(): Promise<StatusDto> {
    return invoke("get_status");
}

/**
 * Another Windows account whose history this window shows
 * (docs/adr/0005-per-account-usage.md); `null` is the window's own account.
 * Kept per window: the tray and the block screen always show their own.
 * Day, week, reasons and extra-time calls carry it, with the PIN the agent
 * wants for someone else's history.
 */
let viewed: { accountId: number; pin: string | null } | null = null;

export function setViewedAccount(next: { accountId: number; pin: string | null } | null): void {
    viewed = next;
}

function viewArgs(): { accountId?: number; pin?: string } {
    if (!viewed) return {};
    return viewed.pin ? { accountId: viewed.accountId, pin: viewed.pin } : { accountId: viewed.accountId };
}

export function getDaySummary(day: number): Promise<DaySummaryDto> {
    return invoke("get_day_summary", { day, ...viewArgs() });
}

export function getWeeklySummary(endDay: number): Promise<WeeklySummaryDto> {
    return invoke("get_weekly_summary", { endDay, ...viewArgs() });
}

export function listAccounts(): Promise<AccountsDto> {
    return invoke("list_accounts");
}

/** Watch an account or stop watching it (stopping needs the PIN). */
export function setAccountSupervised(accountId: number, supervised: boolean, pin?: string): Promise<void> {
    return invoke("set_account_supervised", { accountId, supervised, pin });
}

export function getCatalog(): Promise<CatalogDto> {
    return invoke("get_catalog");
}

export interface PinVaultReply {
    recovery_code: string;
}

/** Set or change the PIN. The reply carries the one-time recovery code. */
export function setPin(newPin: string, currentPin: string | null): Promise<PinVaultReply> {
    return invoke("set_pin", { newPin, currentPin });
}

/** Replace a forgotten PIN with its recovery code; a fresh code comes back. */
export function recoverPin(recoveryCode: string, newPin: string): Promise<PinVaultReply> {
    return invoke("recover_pin", { recoveryCode, newPin });
}

/** Check a PIN without changing anything; rejects with `bad_pin` on mismatch. */
export function verifyPin(pin: string): Promise<void> {
    return invoke("verify_pin", { pin });
}

/**
 * Run a tray action that loosens protection (`reset_network`, `stop_all`).
 * The host asks the agent to check the PIN first; `stop_all` exits the app.
 */
export function runTrayAction(action: string, pin?: string): Promise<void> {
    return invoke("run_tray_action", { action, pin });
}

/** The block screen's "What were you about to do?" (`finish`, `bored`, `habit`). */
export function recordBlockReason(appId: number, reason: string): Promise<void> {
    return invoke("record_block_reason", { appId, reason });
}

/** How often each block-screen reason was given between two day keys. */
export function blockReasons(fromDay: number, toDay: number): Promise<BlockReasonsDto> {
    return invoke("block_reasons", { fromDay, toDay, ...viewArgs() });
}

/** Dismantle the vault; the credential may be the PIN or the recovery code. */
export function removePin(credential: string): Promise<void> {
    return invoke("remove_pin", { credential });
}

/**
 * Requests that loosen enforcement take an optional `pin`. Callers normally go
 * through `useLedgerActions().guarded`, which first tries without one and only
 * prompts when the agent answers `bad_pin` — the agent alone decides which
 * changes are loosening.
 */
export function setSetting(key: string, value: string, pin?: string): Promise<void> {
    return invoke("set_setting", { key, value, pin });
}

export function setLimit(
    target: LimitTargetDto,
    defaultMinutes: number,
    weekdayMinutes: (number | null)[],
    enabled: boolean,
    pin: string,
): Promise<string> {
    return invoke("set_limit", {
        target,
        defaultMinutes,
        weekdayMinutes,
        enabled,
        pin,
    });
}

export function deleteLimit(target: LimitTargetDto, pin: string): Promise<string> {
    return invoke("delete_limit", { target, pin });
}

export function cancelPendingLimit(target: LimitTargetDto, pin: string): Promise<string> {
    return invoke("cancel_pending_limit", { target, pin });
}

export function grantOverride(target: LimitTargetDto, seconds: number, pin: string): Promise<void> {
    return invoke("grant_override", { target, seconds, pin, accountId: viewed?.accountId });
}

/** "+15 minutes" for one app: the agent adds it to whatever budget blocks it. */
export function extendApp(appId: number, seconds: number, pin: string): Promise<void> {
    return invoke("extend_app", { appId, seconds, pin, accountId: viewed?.accountId });
}

/** A new budget for a group of apps (docs/adr/0008). */
export function createBudget(
    name: string | null,
    members: BudgetMembersDto,
    defaultMinutes: number,
    weekdayMinutes: (number | null)[],
    pin: string,
): Promise<string> {
    return invoke("create_budget", { name, members, defaultMinutes, weekdayMinutes, pin });
}

/** Change which apps a budget holds, and its name. */
export function setBudgetApps(groupId: number, name: string | null, members: BudgetMembersDto, pin: string): Promise<string> {
    return invoke("set_budget_apps", { groupId, name, members, pin });
}

export function categorizeApp(
    appId: number,
    primaryCategoryId: number | null,
    tagCategoryIds: number[],
    pin?: string,
): Promise<void> {
    return invoke("categorize", { appId, primary: primaryCategoryId, tags: tagCategoryIds, pin });
}

export function listManualBlocks(): Promise<{ domains: string[] }> {
    return invoke("list_manual_blocks");
}

export function addManualBlock(domain: string): Promise<void> {
    return invoke("add_manual_block", { domain });
}

export function removeManualBlock(domain: string, pin: string): Promise<void> {
    return invoke("remove_manual_block", { domain, pin });
}

export function previewAlertSound(volume?: number): Promise<void> {
    return invoke("preview_alert_sound", { volume });
}

// -- Downtime Schedules & Allowlist -----------------------------------------

export function listSchedules(): Promise<SchedulesDto> {
    return invoke("list_schedules");
}

export function createSchedule(
    name: string,
    weekdayMask: number,
    startMinute: number,
    endMinute: number,
): Promise<ScheduleDto> {
    return invoke("create_schedule", { name, weekdayMask, startMinute, endMinute });
}

export function updateSchedule(
    id: number,
    name: string,
    weekdayMask: number,
    startMinute: number,
    endMinute: number,
    pin?: string,
): Promise<void> {
    return invoke("update_schedule", { id, name, weekdayMask, startMinute, endMinute, pin });
}

export function setScheduleEnabled(id: number, enabled: boolean, pin?: string): Promise<void> {
    return invoke("set_schedule_enabled", { id, enabled, pin });
}

export function deleteSchedule(id: number, pin?: string): Promise<void> {
    return invoke("delete_schedule", { id, pin });
}

export function listAllowlist(): Promise<AllowlistDto> {
    return invoke("list_allowlist");
}

export function setAllowlist(
    subjectType: string,
    subjectId: number,
    allowed: boolean,
    pin?: string,
): Promise<void> {
    return invoke("set_allowlist", { subjectType, subjectId, allowed, pin });
}

// -- Block Overlay Bridge -----------------------------------------------------

export function getOverlayState(): Promise<OverlayActiveStateDto | null> {
    return invoke("get_overlay_state");
}

export function overlayExtend(appId: number, pin: string): Promise<boolean> {
    return invoke("overlay_extend", { appId, pin });
}

export function overlayQuit(appId: number, pid: number, targetHwnd: number): Promise<void> {
    return invoke("overlay_quit", { appId, pid, targetHwnd });
}

export function hideOverlayWindow(): Promise<void> {
    return invoke("hide_overlay_window");
}

import i18n from "./i18n";

export function mapErrorCode(code: string, message?: string): string {
    switch (code) {
        case "bad_pin":
            return i18n.t("api.errors.bad_pin");
        case "cooldown_active":
            return i18n.t("api.errors.cooldown_active");
        case "strict_mode":
            return i18n.t("api.errors.strict_mode");
        case "not_limitable":
            return i18n.t("api.errors.not_limitable");
        case "not_found":
            return i18n.t("api.errors.not_found");
        case "bad_request":
            // The agent's validation messages ("alert_volume must be a whole
            // number from 0 to 100") are more useful than a generic line.
            return message !== undefined && message.trim().length > 0
                ? i18n.t("api.errors.bad_request_detail", { detail: message })
                : i18n.t("api.errors.bad_request");
        case "rate_limited": {
            const seconds = message?.match(/(\d+) seconds/)?.[1];
            return seconds !== undefined
                ? i18n.t("api.errors.rate_limited", { seconds })
                : i18n.t("api.errors.rate_limited_generic");
        }
        case "internal":
            return i18n.t("api.errors.internal");
        case "unreachable":
            return i18n.t("api.errors.unreachable");
        case "unexpected_response":
            return message !== undefined && message.trim().length > 0
                ? message
                : i18n.t("api.errors.unexpected_response");
        default:
            return i18n.t("api.errors.unexpected_response");
    }
}

function errorFields(e: unknown): { code: string; message: string } | null {
    if (typeof e !== "object" || e === null) return null;
    const record = e as Record<string, unknown>;
    if (typeof record.code !== "string") return null;
    const message = typeof record.message === "string" ? record.message : "";
    return { code: record.code, message };
}

/** The wire error code of a failed command, or null for transport failures. */
export function errorCode(e: unknown): string | null {
    return errorFields(e)?.code ?? null;
}

export function describeError(e: unknown): string {
    const fields = errorFields(e);
    if (fields !== null) return mapErrorCode(fields.code, fields.message);
    if (typeof e === "string" && e.includes("unreachable")) return mapErrorCode("unreachable");
    return mapErrorCode("unexpected_response");
}
