import { useMemo, useState, useRef, useEffect, type CSSProperties, type FormEvent, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { Clock, Calendar, Check, LayoutGrid, Layers, X, Undo2 } from "lucide-react";
import type { WeekdayMinutes } from "../api";
import {
    appsIn,
    budgetName,
    categoriesOf,
    describeMembers,
    GROUPS,
    groupLabel,
    heldByCategory,
    holds,
    limitable,
    NO_MEMBERS,
    type GroupSlug,
} from "../budgets";
import { formatDuration, formatWhen, WEEKDAY_SHORT, weekdayShortNames } from "../format";
import type { EditorDraft } from "../hooks/useLedgerActions";
import { waitsForCooldown } from "../limitRules";
import type { BudgetMembersDto } from "../types/generated/BudgetMembersDto";
import type { CatalogDto } from "../types/generated/CatalogDto";
import type { LimitDto } from "../types/generated/LimitDto";
import { Dialog } from "./Dialog";
import { ChevronDownIcon } from "./icons/Icons";
import { LoadingSpinner } from "./LoadingSpinner";

interface LimitEditorDialogProps {
    catalog: CatalogDto | null;
    /** The budget being edited; null for a new one. */
    limit: LimitDto | null;
    /** What a new budget starts with. */
    preset: BudgetMembersDto | null;
    busy: boolean;
    onSubmit: (draft: EditorDraft) => void;
    onClose: () => void;
    /** Hours a raised limit waits before it applies (status `limit_cooldown_hours`). */
    cooldownHours: number;
}

interface DayOverrideState {
    override: boolean;
    minutes: string;
}

interface PickerOption {
    value: string;
    label: string;
}

function initDayOverrides(limit: LimitDto | null): DayOverrideState[] {
    return WEEKDAY_SHORT.map((_, day) => {
        const value = limit?.weekday_minutes[day] ?? null;
        return value === null ? { override: false, minutes: "" } : { override: true, minutes: String(value) };
    });
}

/** How many of a budget's apps show before "Show all". */
const APPS_SHOWN = 6;

/** The duration slider's linear range (minutes) and its labelled ticks. */
const SLIDER_MIN = 5;
const SLIDER_MAX = 480;
// No 15m tick: next to "1h" the two labels collide.
const SLIDER_TICKS = [60, 120, 240, 360, SLIDER_MAX];

/** Compact per-day budget label, in the app-wide duration style. */
function formatShortDuration(totalMins: number): string {
    return formatDuration(totalMins * 60);
}

// ---------------------------------------------------------------------------
// Searchable App/Category Picker
// ---------------------------------------------------------------------------
interface AppPickerProps {
    options: PickerOption[];
    value: string;
    disabled: boolean;
    placeholder: string;
    onChange: (value: string) => void;
}

function AppPicker({ options, value, disabled, placeholder, onChange }: AppPickerProps) {
    const { t } = useTranslation();
    const selectedLabel = options.find((o) => o.value === value)?.label ?? "";
    const [open, setOpen] = useState(false);
    const [query, setQuery] = useState("");
    const [activeIdx, setActiveIdx] = useState(0);
    const inputRef = useRef<HTMLInputElement>(null);
    const listRef = useRef<HTMLUListElement>(null);
    const containerRef = useRef<HTMLDivElement>(null);

    const filtered = useMemo(() => {
        const q = query.trim().toLowerCase();
        if (!q) return options;
        return options.filter((o) => o.label.toLowerCase().includes(q));
    }, [options, query]);

    useEffect(() => { setActiveIdx(0); }, [query]);

    useEffect(() => {
        if (!open) return;
        const el = listRef.current?.children[activeIdx] as HTMLElement | undefined;
        el?.scrollIntoView({ block: "nearest" });
    }, [activeIdx, open]);

    useEffect(() => {
        if (!open) return;
        const handler = (e: MouseEvent) => {
            if (!containerRef.current?.contains(e.target as Node)) {
                setOpen(false);
                setQuery("");
            }
        };
        document.addEventListener("mousedown", handler);
        return () => document.removeEventListener("mousedown", handler);
    }, [open]);

    const openPicker = () => {
        if (disabled) return;
        setOpen(true);
        setQuery("");
        setActiveIdx(0);
        requestAnimationFrame(() => inputRef.current?.focus());
    };

    const select = (opt: PickerOption) => {
        onChange(opt.value);
        setOpen(false);
        setQuery("");
    };

    const onKeyDown = (e: KeyboardEvent) => {
        if (e.key === "ArrowDown") {
            e.preventDefault();
            setActiveIdx((i) => Math.min(i + 1, filtered.length - 1));
        } else if (e.key === "ArrowUp") {
            e.preventDefault();
            setActiveIdx((i) => Math.max(i - 1, 0));
        } else if (e.key === "Enter") {
            e.preventDefault();
            if (filtered[activeIdx]) select(filtered[activeIdx]);
        } else if (e.key === "Escape") {
            setOpen(false);
            setQuery("");
        }
    };

    return (
        <div className="custom-app-picker" ref={containerRef}>
            <button
                type="button"
                className={`picker-trigger ${open ? "picker-trigger--open" : ""} ${disabled ? "picker-trigger--disabled" : ""}`}
                onClick={open ? () => setOpen(false) : openPicker}
                disabled={disabled}
                aria-haspopup="listbox"
                aria-expanded={open}
            >
                <span className={selectedLabel ? "picker-value" : "picker-placeholder"}>
                    {selectedLabel || placeholder}
                </span>
                <span className="picker-chevron">
                    <ChevronDownIcon size={14} />
                </span>
            </button>

            {open && (
                <div className="picker-popover">
                    <div className="picker-search-wrap">
                        <input
                            ref={inputRef}
                            type="text"
                            className="picker-search-input"
                            value={query}
                            onChange={(e) => setQuery(e.target.value)}
                            onKeyDown={onKeyDown}
                            placeholder={t("limitEditor.searchPlaceholder")}
                        />
                    </div>
                    <ul className="picker-list" ref={listRef} role="listbox">
                        {filtered.length === 0 ? (
                            <li className="picker-empty">{t("limitEditor.noMatches")}</li>
                        ) : (
                            filtered.map((opt, i) => (
                                <li
                                    key={opt.value}
                                    role="option"
                                    aria-selected={opt.value === value}
                                    className={`picker-item ${opt.value === value ? "picker-item--selected" : ""} ${i === activeIdx ? "picker-item--active" : ""}`}
                                    onMouseDown={(e) => {
                                        e.preventDefault();
                                        select(opt);
                                    }}
                                    onMouseEnter={() => setActiveIdx(i)}
                                >
                                    <span className="picker-item-label">{opt.label}</span>
                                    {opt.value === value && <Check size={14} className="picker-item-check" />}
                                </li>
                            ))
                        )}
                    </ul>
                </div>
            )}
        </div>
    );
}

// ---------------------------------------------------------------------------
// LimitEditorDialog Component
// ---------------------------------------------------------------------------
export function LimitEditorDialog({
    catalog,
    limit,
    preset,
    busy,
    onSubmit,
    onClose,
    cooldownHours,
}: LimitEditorDialogProps) {
    const { t } = useTranslation();
    const editing = limit !== null;
    const hasTotal = (catalog?.limits ?? []).some((l) => l.target.kind === "total");

    const [kind, setKind] = useState<"group" | "total">(() => limit?.target.kind ?? "group");
    const [members, setMembers] = useState<BudgetMembersDto>(() => limit?.members ?? preset ?? NO_MEMBERS);
    const [name, setName] = useState(() => limit?.name ?? "");
    const [moreOpen, setMoreOpen] = useState(false);
    const [showAllApps, setShowAllApps] = useState(false);
    const [minutes, setMinutes] = useState(() => String(limit?.default_minutes ?? 60));
    const [enabled, setEnabled] = useState(() => limit?.enabled ?? true);
    const [dayOverrides, setDayOverrides] = useState<DayOverrideState[]>(() => initDayOverrides(limit));
    const [focusedDay, setFocusedDay] = useState<number>(0);
    const [error, setError] = useState<string | null>(null);

    const overrideCount = dayOverrides.filter((day) => day.override).length;
    const update = (next: BudgetMembersDto) => {
        setMembers(next);
        setError(null);
    };

    // -- What the budget covers ------------------------------------------
    const followsGroup = (g: GroupSlug) => {
        const cats = categoriesOf(catalog, g);
        return cats.length > 0 && cats.every((c) => members.categories.includes(c.id));
    };
    const toggleGroup = (g: GroupSlug) => {
        const ids = categoriesOf(catalog, g).map((c) => c.id);
        const categories = followsGroup(g)
            ? members.categories.filter((id) => !ids.includes(id))
            : [...members.categories, ...ids.filter((id) => !members.categories.includes(id))];
        update({ ...members, categories });
    };
    const toggleCategory = (id: number) => {
        const categories = members.categories.includes(id)
            ? members.categories.filter((c) => c !== id)
            : [...members.categories, id];
        update({ ...members, categories });
    };
    const fineCategories = useMemo(() => (catalog?.categories ?? []).filter(limitable), [catalog]);

    // -- Its apps ---------------------------------------------------------
    const held = useMemo(() => appsIn(members, catalog), [members, catalog]);
    const leftOut = (catalog?.apps ?? []).filter((a) => members.left_out.includes(a.id));
    const shownApps = showAllApps ? held : held.slice(0, APPS_SHOWN);
    const takeOut = (appId: number) => {
        const app = catalog?.apps.find((a) => a.id === appId);
        const added = members.added.filter((id) => id !== appId);
        // An app here only because it was added goes; one its categories
        // bring in has to be left out.
        const left_out =
            app && heldByCategory(members, app) ? [...members.left_out, appId] : members.left_out;
        update({ ...members, added, left_out });
    };
    const putBack = (appId: number) => {
        update({ ...members, left_out: members.left_out.filter((id) => id !== appId) });
    };
    const addOptions = useMemo((): PickerOption[] => {
        return (catalog?.apps ?? [])
            .filter((a) => !holds(members, a))
            .map((a) => {
                const cat = catalog?.categories.find((c) => c.id === a.primary_category);
                return { value: String(a.id), label: cat ? `${a.display_name} • ${cat.name}` : a.display_name };
            });
    }, [catalog, members]);
    const addApp = (value: string) => {
        const appId = Number.parseInt(value, 10);
        if (!Number.isFinite(appId)) return;
        if (members.left_out.includes(appId)) putBack(appId);
        else update({ ...members, added: [...members.added, appId] });
    };
    const chosen = members.categories.length > 0 || members.added.length > 0;
    const derivedName = chosen ? describeMembers(members, catalog) : t("budgets.namePlaceholder");

    // Duration dual hours / minutes numeric input math
    const totalMinutesVal = Math.max(0, Math.min(1440, Number.parseInt(minutes, 10) || 0));
    const hoursVal = Math.floor(totalMinutesVal / 60);
    const minsVal = totalMinutesVal % 60;

    const setHours = (h: number) => {
        const clampedH = Math.max(0, Math.min(24, h));
        const newTotal = clampedH * 60 + minsVal;
        setMinutes(String(Math.min(1440, newTotal)));
        setError(null);
    };

    const setMins = (m: number) => {
        const clampedM = Math.max(0, Math.min(59, m));
        const newTotal = hoursVal * 60 + clampedM;
        setMinutes(String(Math.min(1440, newTotal)));
        setError(null);
    };

    const DURATION_PRESETS = [15, 30, 60, 120, 180, 240].map((val) => ({ label: formatShortDuration(val), val }));

    // Weekday schedule quick helpers
    const toggleAllDays = () => {
        const allActive = dayOverrides.every((d) => d.override);
        setDayOverrides((prev) =>
            prev.map((d) => ({
                override: !allActive,
                minutes: !allActive ? (d.minutes || minutes || "60") : "",
            }))
        );
        setError(null);
    };

    const toggleWeekdaysOnly = () => {
        const weekdaysActive = dayOverrides.slice(0, 5).every((d) => d.override);
        setDayOverrides((prev) =>
            prev.map((d, idx) => {
                if (idx < 5) {
                    return {
                        override: !weekdaysActive,
                        minutes: !weekdaysActive ? (d.minutes || minutes || "60") : "",
                    };
                }
                return d;
            })
        );
        setError(null);
    };

    const toggleWeekendsOnly = () => {
        const weekendsActive = dayOverrides.slice(5, 7).every((d) => d.override);
        setDayOverrides((prev) =>
            prev.map((d, idx) => {
                if (idx >= 5) {
                    return {
                        override: !weekendsActive,
                        minutes: !weekendsActive ? (d.minutes || minutes || "60") : "",
                    };
                }
                return d;
            })
        );
        setError(null);
    };

    const toggleSingleDay = (dayIdx: number) => {
        setDayOverrides((prev) =>
            prev.map((d, i) =>
                i === dayIdx
                    ? {
                          override: !d.override,
                          minutes: !d.override ? (d.minutes || minutes || "60") : "",
                      }
                    : d
            )
        );
        setError(null);
    };

    const updateDayMinutes = (dayIdx: number, val: string) => {
        setDayOverrides((prev) =>
            prev.map((d, i) => (i === dayIdx ? { ...d, minutes: val } : d))
        );
        setError(null);
    };

    const submit = (event: FormEvent) => {
        event.preventDefault();
        if (busy) return;
        const parsed = Number.parseInt(minutes, 10);
        if (!Number.isFinite(parsed) || parsed < 0 || parsed > 1440) {
            setError(t("limitEditor.errMinutes"));
            return;
        }
        for (const day of dayOverrides) {
            if (!day.override) continue;
            const dayMinutes = Number.parseInt(day.minutes, 10);
            if (!Number.isFinite(dayMinutes) || dayMinutes < 0 || dayMinutes > 1440) {
                setError(t("limitEditor.errOverrideMinutes"));
                return;
            }
        }
        if (kind === "group" && members.categories.length === 0 && members.added.length === 0) {
            setError(t("budgets.errEmpty"));
            return;
        }
        const weekdayMinutes = dayOverrides.map((day) =>
            day.override ? Number.parseInt(day.minutes, 10) : null,
        ) as WeekdayMinutes;
        onSubmit({
            kind,
            name: kind === "group" && name.trim() ? name.trim() : null,
            members: kind === "group" ? members : NO_MEMBERS,
            minutes: parsed,
            weekdayMinutes,
            enabled,
        });
    };

    // When saving would take effect (docs/DESIGN_SYSTEM.md §2.3): shown before
    // the save button, so the cooldown is a promise rather than a surprise.
    const parsedMinutes = Number.parseInt(minutes, 10);
    const draftWeekdays = dayOverrides.map((day) => (day.override ? Number.parseInt(day.minutes, 10) || 0 : null));
    const waits =
        cooldownHours > 0 &&
        Number.isFinite(parsedMinutes) &&
        waitsForCooldown(limit, parsedMinutes, draftWeekdays, enabled);
    const appliesAt = formatWhen(new Date(Date.now() + cooldownHours * 3600 * 1000));

    // Active focused day inspection math
    const activeFocusedDay = dayOverrides[focusedDay];
    const activeFocusedMins = Number.parseInt(activeFocusedDay?.minutes ?? "", 10) || 0;
    const activeFocusedH = Math.floor(activeFocusedMins / 60);
    const activeFocusedM = activeFocusedMins % 60;

    return (
        <Dialog
            label={editing ? t("limitEditor.editOrder") : t("limitEditor.newOrder")}
            onClose={() => {
                if (!busy) onClose();
            }}
        >
            <form onSubmit={submit} className="limit-editor-form">
                <div className="limit-editor-header">
                    <p className="dialog-eyebrow">
                        {editing ? t("limitEditor.editEyebrow") : t("limitEditor.newEyebrow")}
                    </p>
                    <h2 className="dialog-title">
                        {editing && limit !== null ? budgetName(limit, catalog) : t("limitEditor.chooseTarget")}
                    </h2>
                </div>

                {/* 1. What it covers: kinds of apps, or all screen time */}
                {!editing && !hasTotal && (
                    <div className="limit-form-section">
                        <div className="target-segmented-control">
                            <button
                                type="button"
                                className={`target-segment-btn ${kind === "group" ? "target-segment-btn--active" : ""}`}
                                onClick={() => { setKind("group"); setError(null); }}
                            >
                                <Layers size={14} />
                                <span>{t("budgets.someApps")}</span>
                            </button>
                            <button
                                type="button"
                                className={`target-segment-btn ${kind === "total" ? "target-segment-btn--active" : ""}`}
                                onClick={() => { setKind("total"); setError(null); }}
                            >
                                <LayoutGrid size={14} />
                                <span>{t("limitEditor.totalScreenTime")}</span>
                            </button>
                        </div>
                    </div>
                )}

                {kind === "total" && (
                    <div className="total-device-callout">
                        <LayoutGrid size={18} className="total-device-icon" />
                        <div className="total-device-text">
                            <strong>{t("limitEditor.totalScreenTime")}:</strong> {t("limitEditor.totalHint")}
                        </div>
                    </div>
                )}

                {kind === "group" && (
                    <>
                        <div className="limit-form-section">
                            <div className="limit-section-header">
                                <div className="limit-section-title">
                                    <Layers size={13} className="limit-section-icon" />
                                    <span>{t("budgets.kinds")}</span>
                                </div>
                                <button type="button" className="tt-link" onClick={() => setMoreOpen((v) => !v)} aria-expanded={moreOpen}>
                                    {moreOpen ? t("budgets.fewer") : t("budgets.more")}
                                </button>
                            </div>
                            <div className="tt-chips" role="group" aria-label={t("budgets.kinds")}>
                                {GROUPS.filter((g) => categoriesOf(catalog, g).length > 0).map((g) => {
                                    const on = followsGroup(g);
                                    return (
                                        <button
                                            key={g}
                                            type="button"
                                            className={`tt-chip tt-hue-${g}${on ? " tt-chip--on" : ""}`}
                                            aria-pressed={on}
                                            disabled={busy}
                                            onClick={() => toggleGroup(g)}
                                        >
                                            {on && <Check size={13} aria-hidden="true" />}
                                            {groupLabel(g)}
                                        </button>
                                    );
                                })}
                            </div>
                            {moreOpen && (
                                <div className="tt-chips tt-chips--fine" role="group" aria-label={t("budgets.moreLabel")}>
                                    {fineCategories.map((c) => {
                                        const on = members.categories.includes(c.id);
                                        return (
                                            <button
                                                key={c.id}
                                                type="button"
                                                className={`tt-chip tt-chip--sm${on ? " tt-chip--on" : ""}`}
                                                aria-pressed={on}
                                                disabled={busy}
                                                onClick={() => toggleCategory(c.id)}
                                            >
                                                {on && <Check size={12} aria-hidden="true" />}
                                                {c.name}
                                            </button>
                                        );
                                    })}
                                </div>
                            )}
                        </div>

                        <div className="limit-form-section">
                            <div className="limit-section-header">
                                <div className="limit-section-title">
                                    <span>{chosen ? t("budgets.appsThatCount", { count: held.length }) : t("budgets.apps")}</span>
                                </div>
                            </div>
                            {held.length === 0 ? (
                                <p className="tt-row-detail">{chosen ? t("budgets.noAppsYet") : t("budgets.pickFirst")}</p>
                            ) : (
                                <ul className="tt-budget-apps">
                                    {shownApps.map((a) => (
                                        <li key={a.id}>
                                            <span>{a.display_name}</span>
                                            <button
                                                type="button"
                                                className="tt-icon-btn"
                                                disabled={busy}
                                                onClick={() => takeOut(a.id)}
                                                aria-label={t("budgets.leaveOut", { app: a.display_name })}
                                                title={t("budgets.leaveOut", { app: a.display_name })}
                                            >
                                                <X size={14} aria-hidden="true" />
                                            </button>
                                        </li>
                                    ))}
                                </ul>
                            )}
                            {held.length > APPS_SHOWN && (
                                <button type="button" className="tt-link" onClick={() => setShowAllApps((v) => !v)}>
                                    {showAllApps ? t("budgets.showFewer") : t("budgets.showAll", { count: held.length })}
                                </button>
                            )}
                            <AppPicker
                                options={addOptions}
                                value=""
                                disabled={busy}
                                placeholder={t("budgets.addApp")}
                                onChange={addApp}
                            />
                            {leftOut.length > 0 && (
                                <div className="tt-budget-left-out">
                                    <span className="tt-row-detail">{t("budgets.leftOut")}</span>
                                    <ul className="tt-budget-apps">
                                        {leftOut.map((a) => (
                                            <li key={a.id}>
                                                <span>{a.display_name}</span>
                                                <button
                                                    type="button"
                                                    className="tt-link"
                                                    disabled={busy}
                                                    onClick={() => putBack(a.id)}
                                                >
                                                    <Undo2 size={13} aria-hidden="true" /> {t("budgets.putBack")}
                                                </button>
                                            </li>
                                        ))}
                                    </ul>
                                </div>
                            )}
                            {editing && (
                                <p className="tt-row-detail">{t("budgets.appsApplyNow")}</p>
                            )}
                        </div>

                        <label className="limit-form-section tt-field">
                            <span className="limit-section-title">{t("budgets.name")}</span>
                            <input
                                type="text"
                                className="tt-input"
                                value={name}
                                maxLength={40}
                                placeholder={derivedName}
                                disabled={busy}
                                onChange={(e) => setName(e.target.value)}
                            />
                        </label>
                    </>
                )}

                {/* 2. Duration Controls (Dual Numeric Inputs, Presets, and Slider) */}
                <div className="limit-form-section">
                    <div className="limit-section-header">
                        <div className="limit-section-title">
                            <Clock size={13} className="limit-section-icon" />
                            <span>{t("limitEditor.minutesPerDay")}</span>
                        </div>
                        <div className="duration-dual-inputs">
                            <div className="duration-input-group">
                                <input
                                    type="number"
                                    className="duration-num-input"
                                    aria-label={t("limitEditor.hours")}
                                    min={0}
                                    max={24}
                                    value={hoursVal}
                                    disabled={busy}
                                    onChange={(e) => setHours(Number.parseInt(e.target.value, 10) || 0)}
                                />
                                <span className="duration-unit">{t("time.short.h")}</span>
                            </div>
                            <span className="duration-separator">:</span>
                            <div className="duration-input-group">
                                <input
                                    type="number"
                                    className="duration-num-input"
                                    aria-label={t("limitEditor.minutes")}
                                    min={0}
                                    max={59}
                                    value={minsVal}
                                    disabled={busy}
                                    onChange={(e) => setMins(Number.parseInt(e.target.value, 10) || 0)}
                                />
                                <span className="duration-unit">{t("time.short.m")}</span>
                            </div>
                        </div>
                    </div>

                    {/* Quick Preset Pills */}
                    <div className="duration-presets">
                        {DURATION_PRESETS.map((preset) => (
                            <button
                                key={preset.val}
                                type="button"
                                className={`preset-pill ${totalMinutesVal === preset.val ? "preset-pill--active" : ""}`}
                                onClick={() => { setMinutes(String(preset.val)); setError(null); }}
                            >
                                {preset.label}
                            </button>
                        ))}
                    </div>

                    {/* Smooth Duration Slider */}
                    <div className="duration-slider-wrap">
                        <input
                            type="range"
                            className="duration-slider"
                            aria-label={t("limitEditor.minutesPerDay")}
                            aria-valuetext={formatShortDuration(Math.min(totalMinutesVal, SLIDER_MAX))}
                            min={SLIDER_MIN}
                            max={SLIDER_MAX}
                            step={5}
                            value={Math.min(totalMinutesVal, SLIDER_MAX)}
                            disabled={busy}
                            onChange={(e) => { setMinutes(e.target.value); setError(null); }}
                        />
                        <div className="duration-slider-labels" aria-hidden="true">
                            {SLIDER_TICKS.map((mins) => (
                                <span key={mins} style={{ "--at": (mins - SLIDER_MIN) / (SLIDER_MAX - SLIDER_MIN) } as CSSProperties}>
                                    {formatShortDuration(mins)}{mins === SLIDER_MAX ? "+" : ""}
                                </span>
                            ))}
                        </div>
                    </div>
                </div>

                {/* 3. Interactive Weekday Schedule Selector */}
                <div className="limit-form-section">
                    <div className="limit-section-header">
                        <div className="limit-section-title">
                            <Calendar size={13} className="limit-section-icon" />
                            <span>{t("limitEditor.perDayOverrides")}</span>
                            {overrideCount > 0 && (
                                <span className="weekday-active-count-badge">
                                    {t("limitEditor.customCount", { count: overrideCount })}
                                </span>
                            )}
                        </div>
                        <div className="weekday-helpers">
                            <button type="button" className="weekday-helper-btn" onClick={toggleAllDays}>{t("limitEditor.everyDay")}</button>
                            <button type="button" className="weekday-helper-btn" onClick={toggleWeekdaysOnly}>{t("limitEditor.weekdays")}</button>
                            <button type="button" className="weekday-helper-btn" onClick={toggleWeekendsOnly}>{t("limitEditor.weekends")}</button>
                        </div>
                    </div>

                    {/* 7-Cell Schedule Matrix */}
                    <div className="weekday-pill-bar">
                        {weekdayShortNames().map((dayName, idx) => {
                            const isOverridden = dayOverrides[idx]?.override;
                            const isFocused = focusedDay === idx;
                            const dayMins = Number.parseInt(dayOverrides[idx]?.minutes || "0", 10);
                            return (
                                <button
                                    key={dayName}
                                    type="button"
                                    className={`weekday-day-cell ${isOverridden ? "weekday-day-cell--active" : ""} ${isFocused ? "weekday-day-cell--focused" : ""}`}
                                    onClick={() => {
                                        setFocusedDay(idx);
                                        if (!isOverridden) {
                                            toggleSingleDay(idx);
                                        }
                                    }}
                                    title={`${dayName}: ${isOverridden ? formatShortDuration(dayMins) : t("limitEditor.dailyDefault")}`}
                                >
                                    <span className="day-cell-name">{dayName}</span>
                                    <span className="day-cell-time">
                                        {isOverridden ? formatShortDuration(dayMins) : t("limitEditor.daily")}
                                    </span>
                                </button>
                            );
                        })}
                    </div>

                    {/* Focused Day Inline Adjuster */}
                    <div className="weekday-focus-editor">
                        <div className="weekday-focus-info">
                            <span className="weekday-focus-day">{weekdayShortNames()[focusedDay]}</span>
                            <span className="weekday-focus-status">
                                {activeFocusedDay?.override 
                                    ? t("limitEditor.customOverride") 
                                    : t("limitEditor.usingDaily")}
                            </span>
                        </div>

                        {activeFocusedDay?.override ? (
                            <div className="weekday-focus-controls">
                                <button
                                    type="button"
                                    className="weekday-step-btn"
                                    onClick={() => {
                                        const next = Math.max(0, activeFocusedMins - 15);
                                        updateDayMinutes(focusedDay, String(next));
                                    }}
                                    title={t("limitEditor.minus15")}
                                    aria-label={t("limitEditor.minus15")}
                                >
                                    −{formatShortDuration(15)}
                                </button>

                                <div className="duration-dual-inputs duration-dual-inputs--sm">
                                    <div className="duration-input-group">
                                        <input
                                            type="number"
                                            className="duration-num-input duration-num-input--sm"
                                            aria-label={t("limitEditor.hours")}
                                            min={0}
                                            max={24}
                                            value={activeFocusedH}
                                            onChange={(e) => {
                                                const h = Math.max(0, Math.min(24, Number.parseInt(e.target.value, 10) || 0));
                                                updateDayMinutes(focusedDay, String(h * 60 + activeFocusedM));
                                            }}
                                        />
                                        <span className="duration-unit">{t("time.short.h")}</span>
                                    </div>
                                    <span className="duration-separator">:</span>
                                    <div className="duration-input-group">
                                        <input
                                            type="number"
                                            className="duration-num-input duration-num-input--sm"
                                            aria-label={t("limitEditor.minutes")}
                                            min={0}
                                            max={59}
                                            value={activeFocusedM}
                                            onChange={(e) => {
                                                const m = Math.max(0, Math.min(59, Number.parseInt(e.target.value, 10) || 0));
                                                updateDayMinutes(focusedDay, String(activeFocusedH * 60 + m));
                                            }}
                                        />
                                        <span className="duration-unit">{t("time.short.m")}</span>
                                    </div>
                                </div>

                                <button
                                    type="button"
                                    className="weekday-step-btn"
                                    onClick={() => {
                                        const next = Math.min(1440, activeFocusedMins + 15);
                                        updateDayMinutes(focusedDay, String(next));
                                    }}
                                    title={t("limitEditor.plus15")}
                                    aria-label={t("limitEditor.plus15")}
                                >
                                    +{formatShortDuration(15)}
                                </button>

                                <button
                                    type="button"
                                    className="weekday-action-btn weekday-action-btn--reset"
                                    onClick={() => toggleSingleDay(focusedDay)}
                                    title={t("limitEditor.resetTitle")}
                                >
                                    {t("limitEditor.removeOverride")}
                                </button>

                                {overrideCount > 1 && (
                                    <button
                                        type="button"
                                        className="weekday-action-btn weekday-action-btn--sync"
                                        onClick={() => {
                                            const targetMins = activeFocusedDay.minutes;
                                            setDayOverrides((prev) =>
                                                prev.map((d) => (d.override ? { ...d, minutes: targetMins } : d))
                                            );
                                        }}
                                        title={t("limitEditor.syncTitle")}
                                    >
                                        {t("limitEditor.syncAll")}
                                    </button>
                                )}
                            </div>
                        ) : (
                            <div className="weekday-focus-inactive">
                                <button
                                    type="button"
                                    className="btn btn-secondary btn-xs"
                                    onClick={() => toggleSingleDay(focusedDay)}
                                >
                                    {t("limitEditor.enableForDay", "Customize {{day}}", { day: weekdayShortNames()[focusedDay] })}
                                </button>
                            </div>
                        )}
                    </div>
                </div>

                {/* 4. In Force Checkbox (a new budget starts on) */}
                {editing && <label className="limit-enforce-toggle">
                    <span className="limit-enforce-label">{t("limitEditor.inForce")}</span>
                    <input
                        type="checkbox"
                        role="switch"
                        className="toggle-switch"
                        checked={enabled}
                        disabled={busy}
                        onChange={(event) => setEnabled(event.target.checked)}
                    />
                </label>}

                {waits ? (
                    <div className="tt-note" role="note">
                        <span>
                            <Clock size={18} className="tt-note-icon" aria-hidden="true" />
                            <span>
                                <strong>{t("limitEditor.appliesAt", { when: appliesAt })}</strong>
                                {t("limitEditor.appliesAtWhy", { count: cooldownHours })}
                            </span>
                        </span>
                    </div>
                ) : (
                    <div className="tt-note tt-note--calm" role="note">
                        <span>
                            <Clock size={18} className="tt-note-icon" aria-hidden="true" />
                            <span>{t("limitEditor.appliesNow")}</span>
                        </span>
                    </div>
                )}

                {error !== null && (
                    <div className="dialog-error">
                        {error}
                    </div>
                )}

                {/* 5. Dialog Actions */}
                <div className="dialog-actions">
                    <button
                        type="button"
                        className="btn btn--secondary"
                        onClick={() => { if (!busy) onClose(); }}
                        disabled={busy}
                    >
                        {t("common.cancel")}
                    </button>
                    <button type="submit" className="btn btn--primary" disabled={busy}>
                        {busy && <LoadingSpinner size="xs" />}
                        {busy
                            ? t("limitEditor.setting")
                            : waits
                              ? t("limitEditor.saveLater")
                              : t("limitEditor.saveOrder")}
                    </button>
                </div>
            </form>
        </Dialog>
    );
}
