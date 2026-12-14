import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, Search } from "lucide-react";
import {
    categoryForGroup,
    groupOf,
    isGuess,
    needsHome,
    secondsByApp,
    siblingsOf,
    whySorted,
    type Siblings,
} from "../appsModel";
import { GROUPS, groupLabel, type GroupSlug } from "../budgets";
import { formatDuration, todayKey } from "../format";
import { useWeekDetail } from "../hooks/useWeekDetail";
import type { useLedgerActions } from "../hooks/useLedgerActions";
import { navigate } from "../motion";
import type { AppDto } from "../types/generated/AppDto";
import type { CatalogDto } from "../types/generated/CatalogDto";

type Actions = ReturnType<typeof useLedgerActions>;

interface AppsViewProps {
    catalog: CatalogDto | null;
    actions: Actions;
    /** Start with this in the search box (an app's name, from Today). */
    initialSearch?: string;
    viewedAccount: number | null;
    onBack: () => void;
}

/** Rows of "All apps" shown before "Show more". */
const PAGE = 40;

/** The eight groups as chips; the app's own group is on. */
function GroupChips({
    current,
    label,
    disabled,
    onPick,
}: {
    current: GroupSlug | null;
    label: string;
    disabled: boolean;
    onPick: (group: GroupSlug) => void;
}) {
    return (
        <div className="tt-chips" role="group" aria-label={label}>
            {GROUPS.map((g) => {
                const on = g === current;
                return (
                    <button
                        key={g}
                        type="button"
                        className={`tt-chip tt-chip--sm tt-hue-${g}${on ? " tt-chip--on" : ""}`}
                        aria-pressed={on}
                        disabled={disabled}
                        onClick={() => onPick(g)}
                    >
                        {on && <Check size={12} aria-hidden="true" />}
                        {groupLabel(g)}
                    </button>
                );
            })}
        </div>
    );
}

/**
 * Sorting apps (docs/adr/0007-app-categorization.md, part 4): the apps that
 * need a home first, by time used this week, then every app with how it was
 * sorted. Moving one offers the same move for its publisher's or folder's
 * other apps. Every move needs the PIN when one is set.
 */
export function AppsView({ catalog, actions, initialSearch = "", viewedAccount, onBack }: AppsViewProps) {
    const { t } = useTranslation();
    const [query, setQuery] = useState(initialSearch);
    const [shown, setShown] = useState(PAGE);
    const [offer, setOffer] = useState<{ group: GroupSlug; siblings: Siblings } | null>(null);
    const [moreFor, setMoreFor] = useState<number | null>(null);
    const { summaries } = useWeekDetail(todayKey(), true, viewedAccount);
    const week = useMemo(() => secondsByApp(summaries.values()), [summaries]);

    const apps = catalog?.apps ?? [];
    const q = query.trim().toLowerCase();
    const matches = (a: AppDto) =>
        !q || a.display_name.toLowerCase().includes(q) || (a.publisher ?? "").toLowerCase().includes(q);
    const byUse = (a: AppDto, b: AppDto) =>
        (week.get(b.id) ?? 0) - (week.get(a.id) ?? 0) || a.display_name.localeCompare(b.display_name);

    const homeless = apps.filter((a) => needsHome(a, catalog) && matches(a)).sort(byUse);
    const sorted = apps.filter((a) => !needsHome(a, catalog) && matches(a)).sort(byUse);

    const move = (app: AppDto, group: GroupSlug) => {
        const primary = categoryForGroup(app, group, catalog);
        if (primary === null) return;
        actions.sortApps([{ id: app.id, name: app.display_name, primary }], () => {
            const siblings = siblingsOf(app, group, catalog);
            setOffer(siblings ? { group, siblings } : null);
        });
    };
    const moveCategory = (app: AppDto, primary: number | null) => {
        actions.sortApps([{ id: app.id, name: app.display_name, primary }], () => setMoreFor(null));
    };
    const moveSiblings = () => {
        if (!offer) return;
        const { group, siblings } = offer;
        // Each keeps its own category where it already fits the group.
        const moves = siblings.apps.flatMap((a) => {
            const primary = categoryForGroup(a, group, catalog);
            return primary === null ? [] : [{ id: a.id, name: a.display_name, primary }];
        });
        actions.sortApps(moves, () => setOffer(null));
    };

    const fine = (catalog?.categories ?? []).filter((c) => c.kind !== "block_only");

    const row = (app: AppDto, showWhy: boolean) => {
        const used = week.get(app.id) ?? 0;
        return (
            <li key={app.id} className="tt-app-row">
                <div className="tt-app-row-head">
                    <span className="tt-row-text">
                        <span className="tt-row-title">{app.display_name}</span>
                        <span className="tt-row-detail">
                            {showWhy ? whySorted(app) : app.publisher ?? t("apps.unknownPublisher")}
                            {used > 0 && ` · ${t("apps.thisWeek", { time: formatDuration(used) })}`}
                        </span>
                    </span>
                    {showWhy && isGuess(app) && (
                        <button
                            type="button"
                            className="tt-btn tt-btn--outline tt-btn--sm"
                            disabled={actions.busy}
                            onClick={() => moveCategory(app, app.primary_category)}
                        >
                            {t("apps.looksRight")}
                        </button>
                    )}
                </div>
                <GroupChips
                    current={showWhy ? groupOf(app, catalog) : null}
                    label={t("apps.groupFor", { app: app.display_name })}
                    disabled={actions.busy}
                    onPick={(g) => move(app, g)}
                />
                <div className="tt-app-row-more">
                    <button type="button" className="tt-link" onClick={() => setMoreFor(moreFor === app.id ? null : app.id)}>
                        {moreFor === app.id ? t("apps.lessChoice") : t("apps.moreChoice")}
                    </button>
                    {moreFor === app.id && (
                        <span className="tt-app-row-fine">
                            <select
                                className="tt-select"
                                aria-label={t("apps.category", { app: app.display_name })}
                                value={app.primary_category}
                                disabled={actions.busy}
                                onChange={(e) => moveCategory(app, Number(e.target.value))}
                            >
                                {fine.map((c) => (
                                    <option key={c.id} value={c.id}>{c.name}</option>
                                ))}
                            </select>
                            {app.classified_by === "user" && (
                                <button type="button" className="tt-link" disabled={actions.busy} onClick={() => moveCategory(app, null)}>
                                    {t("apps.automatic")}
                                </button>
                            )}
                        </span>
                    )}
                </div>
            </li>
        );
    };

    return (
        <div className="tt-page">
            <button type="button" className="tt-btn tt-btn--outline tt-btn--sm tt-back" onClick={() => navigate("back", onBack)}>
                {t("apps.back")}
            </button>
            <div className="tt-head">
                <div>
                    <h1 className="tt-title">{t("apps.title")}</h1>
                    <p className="tt-sub">{t("apps.subtitle")}</p>
                </div>
            </div>

            <label className="tt-search tt-search--wide">
                <Search size={16} aria-hidden="true" />
                <input
                    type="search"
                    className="tt-input"
                    value={query}
                    placeholder={t("apps.search")}
                    aria-label={t("apps.search")}
                    onChange={(e) => {
                        setQuery(e.target.value);
                        setShown(PAGE);
                    }}
                />
            </label>

            {offer && (
                <div className="tt-banner" role="status">
                    <span>
                        {t("apps.alsoMove", {
                            count: offer.siblings.apps.length,
                            from: offer.siblings.from,
                            group: groupLabel(offer.group),
                        })}
                    </span>
                    <span className="tt-banner-actions">
                        <button type="button" className="tt-btn tt-btn--primary tt-btn--sm" disabled={actions.busy} onClick={moveSiblings}>
                            {t("apps.moveThem")}
                        </button>
                        <button type="button" className="tt-btn tt-btn--outline tt-btn--sm" onClick={() => setOffer(null)}>
                            {t("apps.notThem")}
                        </button>
                    </span>
                </div>
            )}

            {homeless.length > 0 && (
                <section className="tt-card" aria-labelledby="apps-homeless">
                    <h2 id="apps-homeless" className="tt-card-title">
                        {t("apps.needsHome", { count: homeless.length })}
                    </h2>
                    <p className="tt-sub">{t("apps.needsHomeHint")}</p>
                    <ul className="tt-app-list">{homeless.slice(0, PAGE).map((a) => row(a, false))}</ul>
                </section>
            )}

            <section className="tt-card" aria-labelledby="apps-all">
                <h2 id="apps-all" className="tt-card-title">{t("apps.sorted", { count: sorted.length })}</h2>
                {sorted.length === 0 ? (
                    <p className="tt-sub">{q ? t("apps.noMatch") : t("apps.noneYet")}</p>
                ) : (
                    <ul className="tt-app-list">{sorted.slice(0, shown).map((a) => row(a, true))}</ul>
                )}
                {sorted.length > shown && (
                    <button type="button" className="tt-btn tt-btn--outline tt-btn--sm" onClick={() => setShown((n) => n + PAGE)}>
                        {t("apps.showMore", { count: sorted.length - shown })}
                    </button>
                )}
            </section>
        </div>
    );
}
