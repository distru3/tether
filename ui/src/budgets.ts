/**
 * Budgets are groups of apps (docs/adr/0008-budgets-as-app-groups.md): the
 * apps in the categories a budget follows, plus apps added by hand, minus
 * apps left out. The agent decides; this mirrors it for display only.
 */
import i18n from "./i18n";
import type { AppDto } from "./types/generated/AppDto";
import type { BudgetMembersDto } from "./types/generated/BudgetMembersDto";
import type { BudgetUseDto } from "./types/generated/BudgetUseDto";
import type { CatalogDto } from "./types/generated/CatalogDto";
import type { CategoryDto } from "./types/generated/CategoryDto";
import type { DaySummaryDto } from "./types/generated/DaySummaryDto";
import type { LimitDto } from "./types/generated/LimitDto";
import type { LimitTargetDto } from "./types/generated/LimitTargetDto";

/** The eight groups a person picks from, in the order they are offered. */
export const GROUPS = ["games", "social", "video", "music", "chat", "work", "browse", "other"] as const;
export type GroupSlug = (typeof GROUPS)[number];

export const NO_MEMBERS: BudgetMembersDto = { categories: [], added: [], left_out: [] };

export function sameTarget(a: LimitTargetDto, b: LimitTargetDto): boolean {
    return a.kind === b.kind && (a.kind === "total" || (b.kind === "group" && a.id === b.id));
}

/** Whether a budget holds an app, as `st_core::limits::Members::holds`. */
export function holds(members: BudgetMembersDto, app: AppDto): boolean {
    if (members.left_out.includes(app.id)) return false;
    if (members.added.includes(app.id)) return true;
    return members.categories.includes(app.primary_category) || app.tags.some((t) => members.categories.includes(t));
}

/** Whether an app is in a budget because of a category it follows. */
export function heldByCategory(members: BudgetMembersDto, app: AppDto): boolean {
    return members.categories.includes(app.primary_category) || app.tags.some((t) => members.categories.includes(t));
}

/** A category a time budget may follow. */
export function limitable(category: CategoryDto): boolean {
    return category.kind === "limitable";
}

/** The limitable categories of one group. */
export function categoriesOf(catalog: CatalogDto | null, group: GroupSlug): CategoryDto[] {
    return (catalog?.categories ?? []).filter((c) => c.group === group && limitable(c));
}

/** The groups whose every limitable category a budget follows. */
export function wholeGroups(catalog: CatalogDto | null, members: BudgetMembersDto): GroupSlug[] {
    return GROUPS.filter((g) => {
        const cats = categoriesOf(catalog, g);
        return cats.length > 0 && cats.every((c) => members.categories.includes(c.id));
    });
}

export function groupLabel(group: GroupSlug): string {
    return group === "other" ? i18n.t("today.everythingElse") : i18n.t(`hue.${group}`);
}

/** A list in the reader's language: "Games", "Games and Chat", "Games, Chat and Music". */
function listOf(items: string[]): string {
    if (items.length <= 1) return items[0] ?? "";
    return i18n.t("budgets.list", { head: items.slice(0, -1).join(i18n.t("budgets.listSeparator")), last: items[items.length - 1] });
}

/**
 * What a budget is called: its own name, else what it holds ("Games",
 * "Games and Chat", "Minecraft", "Games + 2 apps").
 */
export function budgetName(limit: LimitDto, catalog: CatalogDto | null): string {
    if (limit.target.kind === "total") return i18n.t("limitEditor.totalScreenTime");
    if (limit.name) return limit.name;
    return describeMembers(limit.members, catalog);
}

export function describeMembers(members: BudgetMembersDto, catalog: CatalogDto | null): string {
    const groups = wholeGroups(catalog, members);
    const inGroups = new Set(groups.flatMap((g) => categoriesOf(catalog, g).map((c) => c.id)));
    const looseCategories = members.categories
        .filter((id) => !inGroups.has(id))
        .map((id) => catalog?.categories.find((c) => c.id === id)?.name)
        .filter((n): n is string => Boolean(n));
    const kinds = [...groups.map(groupLabel), ...looseCategories];
    const apps = members.added
        .map((id) => catalog?.apps.find((a) => a.id === id)?.display_name)
        .filter((n): n is string => Boolean(n));
    if (kinds.length === 0) {
        if (apps.length <= 2) return listOf(apps) || i18n.t("budgets.empty");
        return i18n.t("budgets.appAndMore", { app: apps[0], count: apps.length - 1 });
    }
    const head = listOf(kinds);
    return apps.length === 0 ? head : i18n.t("budgets.kindsPlusApps", { kinds: head, count: apps.length });
}

/** The colour of a budget: the group it follows, else its first app's group. */
export function budgetGroup(limit: LimitDto, catalog: CatalogDto | null): GroupSlug | "total" {
    if (limit.target.kind === "total") return "total";
    const first = limit.members.categories[0] ?? catalog?.apps.find((a) => a.id === limit.members.added[0])?.primary_category;
    const group = catalog?.categories.find((c) => c.id === first)?.group;
    return (GROUPS as readonly string[]).includes(group ?? "") ? (group as GroupSlug) : "other";
}

/** Every app a budget holds right now, in catalog order. */
export function appsIn(members: BudgetMembersDto, catalog: CatalogDto | null): AppDto[] {
    return (catalog?.apps ?? []).filter((a) => holds(members, a));
}

/** Today's use of a budget, as the agent counts it. */
export function useOf(summary: DaySummaryDto | null, target: LimitTargetDto): BudgetUseDto | null {
    return summary?.budgets.find((b) => sameTarget(b.target, target)) ?? null;
}

/** The limit a target names, if the catalog has it. */
export function limitFor(catalog: CatalogDto | null, target: LimitTargetDto): LimitDto | null {
    return catalog?.limits.find((l) => sameTarget(l.target, target)) ?? null;
}
