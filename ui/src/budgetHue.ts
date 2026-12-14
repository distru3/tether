import { budgetGroup, GROUPS, limitFor } from "./budgets";
import i18n from "./i18n";
import type { CatalogDto } from "./types/generated/CatalogDto";
import type { LimitTargetDto } from "./types/generated/LimitTargetDto";

/** The category hues of the design system (docs/DESIGN_SYSTEM.md §3). */
export type BudgetHue = "games" | "social" | "video" | "music" | "chat" | "work" | "browse" | "total" | "other";

/** A category's colour: its group (`CategoryDto.group`, from st-core). */
export function hueForCategory(categoryId: number | null | undefined, catalog: CatalogDto | null): BudgetHue {
    const group = catalog?.categories.find((c) => c.id === categoryId)?.group;
    return (GROUPS as readonly string[]).includes(group ?? "") ? (group as BudgetHue) : "other";
}

/** A budget's colour: the group it follows, or its first app's group. */
export function hueFor(target: LimitTargetDto, catalog: CatalogDto | null): BudgetHue {
    if (target.kind === "total") return "total";
    const limit = limitFor(catalog, target);
    return limit ? budgetGroup(limit, catalog) : "other";
}

/** What a hue stands for in chart legends: its kind of app, not a budget. */
export function hueLabel(hue: BudgetHue): string {
    switch (hue) {
        case "total":
            return i18n.t("limitEditor.totalScreenTime");
        case "other":
            return i18n.t("today.everythingElse");
        default:
            return i18n.t(`hue.${hue}`);
    }
}
