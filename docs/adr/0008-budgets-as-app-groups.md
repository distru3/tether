# ADR 0008: Budgets are groups of apps

Date: 2026-12-14
Status: Accepted. The model and agent are built; the Limits screens are
next, then the Apps view of ADR 0007 part 4.

## Context

- A budget limits one app, one of 18 fine categories, or total screen
  time. A person thinks in kinds of things ("games", "social") and in
  exceptions ("…but not Minecraft Education"), and neither fits.
- Category limits are only as good as categories, and fixing a category
  happens in two old-style dialogs (categorize, app directory) that are
  far from the budget it affects.
- Colours already use eight groups of categories (Games, Social, Video,
  Music, Chat, Work and school, Web browsing, Everything else), but only
  in the UI (`budgetHue.ts`).

## Decision

**A budget is a named group of apps** with a daily allowance. Its apps
are:

- every app in the categories it **follows**, plus
- apps **added** by hand, minus
- apps **left out** by hand.

It follows categories rather than holding a fixed list, so a game
installed tomorrow counts toward the Games budget at once (owner's
decision: a fixed list would leave new apps unlimited until someone
acted). The Total budget stays as it is.

**The eight groups move into `st-core`** (`category::Group`), each a set
of fine categories; the catalog sends every category's group so the UI
stops keeping its own map. Choosing "Social" for a budget follows
Social media and Short-form video; the fine categories stay available
under "More".

**Model** (migration 0008):

- `LimitTarget` becomes `Group(GroupId)` or `Total`. A table
  `app_groups` holds a group's optional name (none means it is named
  from what it holds, in the reader's language); `group_categories` the
  categories it follows; `group_apps` the apps added (`included = 1`)
  or left out (`included = 0`).
- Existing limits convert without changing what they limit: a category
  limit becomes a group following that category, an app limit a group
  with that app added. Pending changes convert with them.
- Usage per group is summed live from `usage_daily` through membership,
  so a change to a budget's apps applies to today's time too, like a
  change of category does now.
- `st_core::limits` decides membership (pure); never-blockable apps are
  never blocked, whatever group holds them.

**Safeguards**, the same as today's rules:

- Raising minutes waits the cooldown in "Me" mode and applies at once
  for a guardian with a PIN (ADR 0006).
- Changing which apps a budget holds applies at once and needs the PIN
  when one is set, whether it adds or leaves out an app (owner's
  decision: leaving one out is treated like removing a limit). It is a
  new request, `SetBudgetApps`, with its rule in `auth.rs`.

**Screens:**

- The budget editor picks groups (with "More" for fine categories), then
  shows the apps that will count, each removable, with "Add an app".
- The categorize and app-directory dialogs go; the Apps view of
  ADR 0007 part 4 replaces them.

## Consequences

- Every place that reads a limit target changes: the engine, storage,
  enforcer, dashboard, IPC DTOs, generated TypeScript, and the UI's
  labels and colours.
- A budget's colour is the group of the categories it follows; one
  holding only added apps takes the colour of its first app.
- Two budgets may count the same app; the tightest one decides, as two
  overlapping category limits do now.
