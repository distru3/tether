import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import * as api from "../api";
import { describeMembers } from "../budgets";
import { effectClause, targetLabel } from "../format";
import type { BudgetMembersDto } from "../types/generated/BudgetMembersDto";
import type { CatalogDto } from "../types/generated/CatalogDto";
import type { LimitDto } from "../types/generated/LimitDto";
import type { LimitTargetDto } from "../types/generated/LimitTargetDto";
import type { UsageRowDto } from "../types/generated/UsageRowDto";
import type { ToastKind } from "./useToasts";

interface Deps {
    catalog: CatalogDto | null;
    pinConfigured: boolean;
    notify: (kind: ToastKind, message: string) => void;
    invalidate: () => void;
    refreshStatus?: () => Promise<void>;
}

/** Runs an action that may need the PIN; see `useLedgerActions().guarded`. */
export type Guarded = (label: string, op: (pin?: string) => Promise<void>) => Promise<void>;

export interface GateRequest {
    label: string;
    run: (pin: string) => Promise<void>;
}

/** i18n key for the human name of each setting, used in PIN prompts. */
const SETTING_LABEL_KEYS: Record<string, string> = {
    // The names the Settings page shows, so the prompt says the same thing.
    strict_mode: "settingsPage.strict",
    family_dns: "limitsPage.familyDns",
    limit_cooldown_hours: "settingsPage.cooldown",
    day_start_minutes: "settingsPage.dayStart",
    idle_threshold_secs: "settingsPage.idle",
    show_hud_overlay: "settingsPage.showTimer",
    show_hud_in_fullscreen: "settingsPage.fullscreen",
    hud_peek_hotkey: "settingsPage.peek",
    alert_volume: "settingsPage.chime",
    profile: "settingsPage.profile",
};

export interface EditorRequest {
    /** The budget being edited; null for a new one. */
    limit: LimitDto | null;
    /** What a new budget starts with (e.g. one app, from a suggestion). */
    preset: BudgetMembersDto | null;
}

/** What the budget editor asks to save. */
export interface EditorDraft {
    kind: "group" | "total";
    /** The budget's own name; null to name it from what it holds. */
    name: string | null;
    members: BudgetMembersDto;
    minutes: number;
    weekdayMinutes: api.WeekdayMinutes;
    enabled: boolean;
}

function sameMembers(a: BudgetMembersDto, b: BudgetMembersDto): boolean {
    const same = (x: number[], y: number[]) => x.length === y.length && [...x].sort().every((v, i) => v === [...y].sort()[i]);
    return same(a.categories, b.categories) && same(a.added, b.added) && same(a.left_out, b.left_out);
}

/** How long one PIN entry keeps the window unlocked (docs/adr/0006). */
export const UNLOCK_MS = 10 * 60 * 1000;

export function useLedgerActions(deps: Deps) {
    const { t } = useTranslation();
    const [busy, setBusy] = useState(false);

    // One grown-up unlock: the PIN, in memory only, until it runs out, the
    // window is hidden, or someone presses Lock. The agent still checks it
    // on every request; this only saves typing it again.
    const unlockRef = useRef<{ pin: string; until: number } | null>(null);
    const [unlockedUntil, setUnlockedUntil] = useState<number | null>(null);
    const lock = useCallback(() => {
        unlockRef.current = null;
        setUnlockedUntil(null);
    }, []);
    const unlockWith = useCallback((pin: string) => {
        if (!pin || !depsRef.current.pinConfigured) return;
        const until = Date.now() + UNLOCK_MS;
        unlockRef.current = { pin, until };
        setUnlockedUntil(until);
    }, []);
    /** The unlocked PIN, if the unlock still holds. */
    const heldPin = useCallback((): string | null => {
        const held = unlockRef.current;
        if (held && held.until > Date.now()) return held.pin;
        if (held) lock();
        return null;
    }, [lock]);
    useEffect(() => {
        if (unlockedUntil === null) return;
        const timer = window.setTimeout(lock, Math.max(0, unlockedUntil - Date.now()));
        return () => window.clearTimeout(timer);
    }, [unlockedUntil, lock]);
    useEffect(() => {
        const onVisibility = () => {
            if (document.visibilityState === "hidden") lock();
        };
        document.addEventListener("visibilitychange", onVisibility);
        return () => document.removeEventListener("visibilitychange", onVisibility);
    }, [lock]);

    const [editor, setEditor] = useState<EditorRequest | null>(null);
    const [gate, setGate] = useState<GateRequest | null>(null);
    const [gateError, setGateError] = useState<string | null>(null);
    const [pinSetupOpen, setPinSetupOpen] = useState(false);

    const busyRef = useRef(false);
    const gateRef = useRef<GateRequest | null>(null);
    const editorRef = useRef<EditorRequest | null>(null);
    const depsRef = useRef<Deps>(deps);
    depsRef.current = deps;

    const routeFailure = useCallback((error: unknown) => {
        const message = api.describeError(error);
        if (gateRef.current !== null) setGateError(message);
        else depsRef.current.notify("error", message);
    }, []);

    const runExclusive = useCallback(
        (op: () => Promise<void>) => {
            if (busyRef.current) return;
            busyRef.current = true;
            setBusy(true);
            void op()
                .catch(routeFailure)
                .finally(() => {
                    busyRef.current = false;
                    setBusy(false);
                });
        },
        [routeFailure],
    );

    const attempt = useCallback(
        (label: string, makeOp: (pin: string) => Promise<void>) => {
            const held = depsRef.current.pinConfigured ? heldPin() : null;
            if (held !== null) {
                runExclusive(() => makeOp(held));
            } else if (depsRef.current.pinConfigured) {
                setGateError(null);
                const request = { label, run: makeOp };
                gateRef.current = request;
                setGate(request);
            } else {
                runExclusive(() => makeOp(""));
            }
        },
        [runExclusive, heldPin],
    );

    /**
     * Run an action that *may* need the PIN. The agent alone decides which
     * changes loosen enforcement, so the action is first tried without a PIN;
     * only a `bad_pin` answer opens the PIN gate, which then retries the same
     * action with the entered PIN. Any other failure propagates to the caller.
     */
    const guarded = useCallback(
        async (label: string, op: (pin?: string) => Promise<void>): Promise<void> => {
            const held = heldPin();
            try {
                await op(held ?? undefined);
            } catch (error) {
                if (api.errorCode(error) !== "bad_pin") throw error;
                // A held PIN that stopped working (changed elsewhere) ends
                // the unlock; ask again.
                if (held !== null) lock();
                setGateError(null);
                const request: GateRequest = { label, run: (pin) => op(pin) };
                gateRef.current = request;
                setGate(request);
            }
        },
        [heldPin, lock],
    );

    const submitGate = useCallback(
        (pin: string) => {
            const request = gateRef.current;
            if (!request || busyRef.current) return;
            runExclusive(async () => {
                await request.run(pin);
                unlockWith(pin);
                gateRef.current = null;
                setGate(null);
                setGateError(null);
            });
        },
        [runExclusive, unlockWith],
    );

    /** Ask for the PIN only to unlock (the child view's Unlock button). */
    const unlock = useCallback(() => {
        attempt(t("pinGate.unlock"), (pin) => (pin ? api.verifyPin(pin) : Promise.resolve()));
    }, [attempt, t]);

    const cancelGate = useCallback(() => {
        if (busyRef.current) return;
        gateRef.current = null;
        setGate(null);
        setGateError(null);
    }, []);

    const openEditor = useCallback((limit: LimitDto | null, preset: BudgetMembersDto | null = null) => {
        const next = { limit, preset };
        editorRef.current = next;
        setEditor(next);
    }, []);

    const startNewOrder = useCallback(() => {
        openEditor(null);
    }, [openEditor]);

    const closeEditor = useCallback(() => {
        editorRef.current = null;
        setEditor(null);
    }, []);

    const submitEditor = useCallback(
        (draft: EditorDraft) => {
            if (busyRef.current) return;
            const existing = editorRef.current?.limit ?? null;
            const catalog = depsRef.current.catalog;
            const label =
                draft.kind === "total"
                    ? t("limitEditor.totalScreenTime")
                    : draft.name ?? describeMembers(draft.members, catalog);
            attempt(t("pinGate.applyOrder", { target: label }), async (pin) => {
                let effective: string;
                if (draft.kind === "total") {
                    effective = await api.setLimit({ kind: "total" }, draft.minutes, draft.weekdayMinutes, draft.enabled, pin);
                } else if (existing === null || existing.target.kind !== "group") {
                    effective = await api.createBudget(draft.name, draft.members, draft.minutes, draft.weekdayMinutes, pin);
                } else {
                    // Which apps it holds applies at once; minutes may wait
                    // for the cooldown, so their answer is the one shown.
                    effective = new Date().toISOString();
                    if (draft.name !== existing.name || !sameMembers(draft.members, existing.members)) {
                        effective = await api.setBudgetApps(existing.target.id, draft.name, draft.members, pin);
                    }
                    const timeChanged =
                        draft.minutes !== existing.default_minutes ||
                        draft.enabled !== existing.enabled ||
                        draft.weekdayMinutes.some((m, i) => m !== existing.weekday_minutes[i]);
                    if (timeChanged) {
                        effective = await api.setLimit(existing.target, draft.minutes, draft.weekdayMinutes, draft.enabled, pin);
                    }
                }
                depsRef.current.notify("success", t("actions.orderRecorded") + effectClause(effective));
                depsRef.current.invalidate();
                closeEditor();
            });
        },
        [attempt, closeEditor, t],
    );

    const toggleLimit = useCallback(
        (limit: LimitDto, next: boolean) => {
            attempt(
                next
                    ? t("pinGate.reinstateOrder", { target: targetLabel(limit.target, depsRef.current.catalog) })
                    : t("pinGate.suspendOrder", { target: targetLabel(limit.target, depsRef.current.catalog) }),
                async (pin) => {
                    // Toggling is a re-issue of the same standing order: the
                    // per-day overrides travel through untouched.
                    const effective = await api.setLimit(
                        limit.target,
                        limit.default_minutes,
                        limit.weekday_minutes,
                        next,
                        pin,
                    );
                    depsRef.current.notify(next ? "success" : "info", (next ? t("actions.orderReinstated") : t("actions.orderSuspended")) + effectClause(effective));
                    depsRef.current.invalidate();
                },
            );
        },
        [attempt, t],
    );

    const removeLimit = useCallback(
        (target: LimitTargetDto) => {
            attempt(t("pinGate.removeOrder", { target: targetLabel(target, depsRef.current.catalog) }), async (pin) => {
                const effective = await api.deleteLimit(target, pin);
                depsRef.current.notify("info", t("actions.orderRemoved") + effectClause(effective));
                depsRef.current.invalidate();
            });
        },
        [attempt],
    );

    const cancelPendingLimit = useCallback(
        (target: LimitTargetDto) => {
            attempt(t("pinGate.cancelPending", { target: targetLabel(target, depsRef.current.catalog) }), async (pin) => {
                await api.cancelPendingLimit(target, pin);
                depsRef.current.notify("info", t("actions.pendingCancelled"));
                depsRef.current.invalidate();
            });
        },
        [attempt],
    );

    const override = useCallback(
        (row: UsageRowDto) => {
            attempt(t("pinGate.grantMinutes", { target: row.label }), async (pin) => {
                await api.extendApp(row.id, api.OVERRIDE_SECONDS, pin);
                depsRef.current.notify("success", t("actions.minutesGranted", { app: row.label }));
            });
        },
        [attempt],
    );

    const openPinSetup = useCallback(() => setPinSetupOpen(true), []);
    const closePinSetup = useCallback(() => setPinSetupOpen(false), []);

    const submitPinSetup = useCallback(async (newPin: string, currentPin: string) => {
        const reply = await api.setPin(newPin, currentPin.length > 0 ? currentPin : null);
        // A held PIN is the old one now.
        lock();
        depsRef.current.notify("success", t("actions.pinSaved"));
        // The dialog stays open to display the one-time recovery code; it
        // closes when the user confirms they wrote the code down.
        return reply;
    }, [lock]);

    const [categorizeTarget, setCategorizeTarget] = useState<{
        appId: number;
        appName: string;
        primaryId: number | null;
        tagIds: number[];
    } | null>(null);

    const openCategorize = useCallback(
        (appId: number, appName: string, primaryId: number | null, tagIds: number[]) => {
            setCategorizeTarget({ appId, appName, primaryId, tagIds });
        },
        [],
    );

    const closeCategorize = useCallback(() => setCategorizeTarget(null), []);

    const submitCategorize = useCallback(
        (primaryId: number, tagIds: number[]) => {
            if (categorizeTarget === null) return;
            const target = categorizeTarget;
            runExclusive(() =>
                guarded(t("pinGate.recategorize", { app: target.appName }), async (pin) => {
                    await api.categorizeApp(target.appId, primaryId, tagIds, pin);
                    depsRef.current.notify("success", t("actions.categorized", { app: target.appName }));
                    depsRef.current.invalidate();
                    setCategorizeTarget(null);
                }),
            );
        },
        [categorizeTarget, runExclusive, guarded],
    );

    const resetCategorize = useCallback(() => {
        if (categorizeTarget === null) return;
        const target = categorizeTarget;
        runExclusive(() =>
            guarded(t("pinGate.recategorize", { app: target.appName }), async (pin) => {
                await api.categorizeApp(target.appId, null, [], pin);
                depsRef.current.notify("info", t("actions.resetAutoDetect", { app: target.appName }));
                depsRef.current.invalidate();
                setCategorizeTarget(null);
            }),
        );
    }, [categorizeTarget, runExclusive, guarded]);

    const setSetting = useCallback(async (key: string, value: string) => {
        const labelKey = SETTING_LABEL_KEYS[key];
        const label = t("pinGate.changeSetting", { setting: labelKey ? t(labelKey) : key });
        try {
            setBusy(true);
            await guarded(label, async (pin) => {
                await api.setSetting(key, value, pin);
                await depsRef.current.refreshStatus?.();
                depsRef.current.invalidate();
                depsRef.current.notify("success", t("actions.settingSaved"));
            });
        } catch (e) {
            depsRef.current.notify("error", api.describeError(e));
            throw e;
        } finally {
            setBusy(false);
        }
    }, [guarded, t]);

    return {
        attempt,
        guarded,
        /** Epoch ms the unlock ends, or null while locked. */
        unlockedUntil,
        unlock,
        lock,
        busy,
        setSetting,
        editor,
        gate,
        gateError,
        pinSetupOpen,
        categorizeTarget,
        openEditor,
        startNewOrder,
        closeEditor,
        submitEditor,
        toggleLimit,
        removeLimit,
        cancelPendingLimit,
        override,
        submitGate,
        cancelGate,
        openPinSetup,
        closePinSetup,
        submitPinSetup,
        openCategorize,
        closeCategorize,
        submitCategorize,
        resetCategorize,
    };
}
