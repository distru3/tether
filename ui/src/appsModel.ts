/**
 * Sorting apps, for people (docs/adr/0007-app-categorization.md, part 4).
 * Pure helpers for the Apps view and Today's "What is …?" card.
 */
import { GROUPS, type GroupSlug } from "./budgets";
import i18n from "./i18n";
import type { AppDto } from "./types/generated/AppDto";
import type { CatalogDto } from "./types/generated/CatalogDto";
import type { DaySummaryDto } from "./types/generated/DaySummaryDto";

/** The group an app is in, by its primary category. */
export function groupOf(app: AppDto, catalog: CatalogDto | null): GroupSlug {
    const group = catalog?.categories.find((c) => c.id === app.primary_category)?.group;
    return (GROUPS as readonly string[]).includes(group ?? "") ? (group as GroupSlug) : "other";
}

/** An app nobody has sorted and the app list could not place. */
export function needsHome(app: AppDto, catalog: CatalogDto | null): boolean {
    const slug = catalog?.categories.find((c) => c.id === app.primary_category)?.slug;
    return slug === "uncategorized" && app.classified_by !== "user";
}

/** The folder an app runs from, lower case, or null (a Store app). */
export function folderOf(app: AppDto): string | null {
    const [kind, ...rest] = app.key.split(":");
    if (kind !== "win-exe") return null;
    const path = rest.join(":");
    const cut = path.lastIndexOf("\\");
    return cut > 0 ? path.slice(0, cut) : null;
}

/** The folder's last part, for reading ("Ubisoft Game Launcher"). */
export function folderName(folder: string): string {
    return folder.split("\\").filter(Boolean).pop() ?? folder;
}

/** How an app got where it is, in a few words. */
export function whySorted(app: AppDto): string {
    switch (app.classified_by) {
        case "user":
            return i18n.t("apps.why.user");
        case "signature":
            return i18n.t("apps.why.signature");
        case "path":
            return i18n.t("apps.why.path");
        case "publisher":
            return app.publisher ? i18n.t("apps.why.publisher", { publisher: app.publisher }) : i18n.t("apps.why.signature");
        case "keyword":
            return i18n.t("apps.why.keyword");
        default:
            return i18n.t("apps.why.none");
    }
}

/** A guess a person may want to confirm. */
export function isGuess(app: AppDto): boolean {
    return app.classified_by === "keyword";
}

/**
 * The category an app gets when put in `group`: the one it has if that is
 * already in the group (Creativity stays Creativity under Work and school),
 * else the group's home category.
 */
export function categoryForGroup(app: AppDto, group: GroupSlug, catalog: CatalogDto | null): number | null {
    const current = catalog?.categories.find((c) => c.id === app.primary_category);
    if (current && current.group === group && current.slug !== "uncategorized") return current.id;
    const home: Record<GroupSlug, string> = {
        games: "games",
        social: "social-media",
        video: "video-streaming",
        music: "music-audio",
        chat: "communication",
        work: "productivity",
        browse: "browsers",
        other: "uncategorized",
    };
    return catalog?.categories.find((c) => c.slug === home[group])?.id ?? null;
}

/** Seconds each app was used across some days. */
export function secondsByApp(summaries: Iterable<DaySummaryDto>): Map<number, number> {
    const out = new Map<number, number>();
    for (const s of summaries) {
        for (const row of s.apps) out.set(row.id, (out.get(row.id) ?? 0) + row.seconds);
    }
    return out;
}

/** What a correction can teach: the other apps from the same publisher or folder. */
export interface Siblings {
    /** "Ubisoft" or "Ubisoft Game Launcher". */
    from: string;
    apps: AppDto[];
}

/**
 * Apps like `moved` that are not in `group` yet and that nobody sorted by
 * hand: same publisher first, else the same folder.
 */
export function siblingsOf(moved: AppDto, group: GroupSlug, catalog: CatalogDto | null): Siblings | null {
    const others = (catalog?.apps ?? []).filter(
        (a) => a.id !== moved.id && a.classified_by !== "user" && groupOf(a, catalog) !== group,
    );
    if (moved.publisher) {
        const apps = others.filter((a) => a.publisher === moved.publisher);
        if (apps.length > 0) return { from: moved.publisher, apps };
    }
    const folder = folderOf(moved);
    if (folder) {
        const apps = others.filter((a) => folderOf(a) === folder);
        if (apps.length > 0) return { from: folderName(folder), apps };
    }
    return null;
}

/** Apps answered or skipped on Today's "What is …?" card. */
const ASKED_KEY = "tether_apps_asked";

export function askedApps(): Set<number> {
    try {
        const raw = localStorage.getItem(ASKED_KEY);
        return new Set(raw ? (JSON.parse(raw) as number[]) : []);
    } catch {
        return new Set();
    }
}

export function markAsked(appId: number): void {
    try {
        const asked = askedApps();
        asked.add(appId);
        localStorage.setItem(ASKED_KEY, JSON.stringify([...asked]));
    } catch {
        // Storage unavailable: the card just asks again next time.
    }
}

/** At or above this much use in a day, an unsorted app is worth asking about. */
export const ASK_AFTER_SECONDS = 30 * 60;

/** The unsorted app to ask about today, if any: the most used one past 30 minutes. */
export function appToAsk(summary: DaySummaryDto | null, catalog: CatalogDto | null, asked: Set<number>): AppDto | null {
    const rows = [...(summary?.apps ?? [])].sort((a, b) => b.seconds - a.seconds);
    for (const row of rows) {
        if (row.seconds < ASK_AFTER_SECONDS) break;
        const app = catalog?.apps.find((a) => a.id === row.id);
        if (app && needsHome(app, catalog) && !asked.has(app.id)) return app;
    }
    return null;
}
