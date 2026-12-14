# UI specification

How the screens are built today. The visual and voice contract is
`docs/DESIGN_SYSTEM.md`; this file maps it to code. Current state only:
history is in git. When code and this file disagree, fix one of them in the
same change.

## 1. Foundations

- **Themes**: `light`, `dark`, `system` (labelled "Like Windows"). Palettes in
  `ui/src/styles/redesign.css` (`[data-theme="dark"]`, `[data-theme="light"]`);
  shared scales (fonts, spacing, radii, shadows, motion) in `tokens.css`.
  `useTheme.ts` stores the choice in `localStorage` (`tether_theme`) and via the
  Tauri `set_theme` command (for the native HUD); `index.html` stamps the theme
  before React loads. Retired theme names migrate in three places that must
  agree: `useTheme.ts normalizePref`, the `index.html` script and
  `ui/src-tauri/src/lib.rs normalize_theme`.
- **Components** for the screens: `ui/src/styles/tether.css` (prefix `tt-`,
  loaded last): page head, buttons (`tt-btn` + `--primary/--outline/--ghost/--danger/--sm`,
  `tt-link`, `tt-icon-btn`), cards and rows (`tt-card`, `tt-row*`,
  `tt-list`, `tt-columns`, `tt-col-stack`), budget rows and meters, notes and
  banners, inputs (`tt-input`, `tt-select`, `tt-segmented` with
  `aria-pressed`, `tt-chips`, `tt-day-pill`), tags (`tt-tag`), setup, settings,
  Today, Activity, tray panel, block-screen reasons, the budget editor's
  chips you switch on (`button.tt-chip`, `tt-chip--on`) and app list
  (`tt-budget-apps`). Dialog styles (`.dialog`, `.btn`, `.field`,
  `.pin-input`) are in `app.css`: `Dialog` renders on `<body>` (a portal,
  so no page layer covers it) and a tall dialog scrolls inside itself; the
  rest of the budget editor and the switch (`.toggle-switch`) are in
  `redesign.css`.
- **Category hues**: `tt-hue-{games,social,video,music,chat,work,browse,total,other}`
  sets `--hue`, `--hue-tile`, `--hue-fill`, `--hue-ink` (`ui/src/budgetHue.ts`:
  Games → games; Social Media and Short-Form Video → social; Video & Streaming
  → video; Music & Audio → music; Communication → chat; Productivity,
  Creativity, Education, Finance, AI Assistants and Development → work; Web
  browsing → browse; total → total; everything else (uncategorised apps,
  News, Shopping, Utilities) → other). Stacks follow `STACK_ORDER`
  (`activityModel.ts`), whose neighbours stay apart under colour blindness.
- **Fonts** are bundled (Rubik, Unbounded, JetBrains Mono via fontsource); the
  Tauri CSP blocks remote fonts.
- **Text**: every visible string, `aria-label`, `title` and placeholder goes
  through i18n (`ui/src/locales/{en,ar}/translation.json`, same keys in both).
  Arabic has all plural forms where counts appear; numbers inside Arabic
  sentences are wrapped in U+2068/U+2069. No letter-spacing on Arabic.
- **Numbers and times**: durations are amounts (`formatDuration`: "6h 11m");
  clock times and dates format through `Intl` in the UI language
  (`clockLabel`, `formatDayLabel`); a reset at midnight reads "midnight"
  (`backAtLabel`). "Today" follows the agent's `day_start_minutes`
  (`format.ts setDayStartMinutes`).
- **Copy**: sentence case, plain verbs, the same name for an action through a
  flow; dialogs put the main button last.
- **Accessibility**: one level-1 heading per page; the title bar is a
  labelled "Window" region; icon-only controls have labels; switches use
  `role="switch"`; meters are `role="progressbar"`. axe-core finds nothing on
  any screen (checked with the screenshot scenarios, light, dark, Arabic and
  narrow).

## 2. Shell

```
[Title bar: "Tether", minimize, maximize, hide]                 (TitleBar.tsx)
[mark] Tether [Live] | (Today) (Limits) (Activity) (Settings) | (< Today >)   (Sidebar.tsx)
[page]
```

- The window has no system frame; the title bar is drawn by the app on every
  screen, setup included. Close hides the window (Tether keeps running).
- Pill nav: the active item is a filled plum pill (`aria-current="page"`).
  Labels hide under 980px.
- The day stepper shows only on Today (hidden, keeping its space, elsewhere).
  Arrow keys also step days.
- Switching tabs or subviews scrolls to the top (`scrollTop.ts`).
- The active tab's pill is one element (`.nav-indicator`) that glides to the
  new tab (measured in `Sidebar.tsx`).

## 2b. PIN, unlock and child view (ADR 0006)

- **One unlock**: the first PIN entered in the main window (any prompt)
  keeps it unlocked for 10 minutes (`useLedgerActions`: `unlockedUntil`,
  `lock`, `unlock`). While unlocked, prompts are skipped and the held PIN is
  sent; a rejected held PIN ends the unlock and asks again. The window locks
  on the header pill ("Unlocked · 9 min", click to lock), after 10 minutes,
  or when hidden. Setting a new PIN locks. Viewing another account's screen
  time ends with the unlock.
- **Child view**: profile "Someone I look after", a PIN set, a watched
  account on screen, and locked. Today and Activity stay, without tile Edit
  buttons, the Add a budget button, the suggestion, the "What is …?" card,
  All apps or category changes; Limits and Settings show `components/LockedPage.tsx` ("Limits
  are set by a grown-up", Unlock).

## 2a. Motion (`ui/src/motion.ts`, the Motion section of `tether.css`)

- **Page transitions**: tabs and the Limits subviews change through
  `navigate(direction, update)`, a View Transition on the content area
  (`view-transition-name: page`): the old page fades out drifting back, the
  new one slides in from the side it lies on (`--nav-dx`, mirrored in
  Arabic). The frame (title bar, header) does not animate. Without the API,
  or with reduced motion, the change is instant.
- **Entrances**: cards and rows rise into place in reading order (main
  column first, side column a beat later); setup steps do the same.
- **Amounts grow from zero**: the ring draws, meters and the day strip fill
  from the start edge, bars grow from the baseline in day order, tile fills
  rise. Stepping days on Today redraws the ring and strip.
- **Dialogs** spring up over a fading backdrop; tiles and Today's cards lift
  2px on hover; buttons press to 97 %.
- Everything is off with `prefers-reduced-motion` (app.css, tokens.css).
- While the agent is unreachable: a `role="alert"` banner. While tracking is
  unavailable (no reports for a minute): a notice under the nav.
- **Account bar** (`components/AccountBar.tsx`, Today and Activity only,
  docs/adr/0005-per-account-usage.md): shown when the PC has more than one
  Windows account Tether knows, or when limits don't apply to the account
  on screen. A picker chooses whose screen time to show ("Sam (you)",
  "Maya"); another account's takes the PIN once (`api.setViewedAccount`
  keeps it for this window's day, week, reasons and extra-time calls), turns
  the bar orange ("Showing Maya's screen time") and offers "Back to mine".
  The tray and the block screen always show their own account.

## 3. Today (`pages/TodayPage.tsx`, `todayModel.ts`)

Top to bottom: hero (ring, headline, day strip), blocked apps, budget tiles,
suggestion, schedule and website cards, most used apps, this week.

- **Ring**: time left of the total budget ("Done · all 6h used" when used
  up), else time used.
- **Headline** priority: total used up, a budget done, total low, a budget
  low, else "You're on track today". Past days show the date.
- **Day strip**: the agent's day (day start to +24 h), usage coloured by the
  budget each app counts toward, else by the app's own category hue
  (`todayModel.ts hueForApp`), schedules hatched, an orange "now" line;
  labels at their real positions. The legend names the hue ("Games",
  "Social media", "Video and streaming", "Music", "Chat", "Work and school",
  "Everything else"; `hueLabel`).
- **Blocked apps** (`BlockedBanner`): each blocked app with "Allow 15 more
  minutes" (PIN).
- **Tiles**: one per enabled budget (a group of apps, ADR 0008), named by
  its own name or by what it holds ("Games", "Games + 1 app", `budgets.ts
  budgetName`), time used as the agent counts it (`DaySummaryDto.budgets`);
  the tint fills to the
  share left; status pill (Plenty left, Running low ≤15 min or ≤20 %, Done
  for today, Extra time); "Back at midnight" when done; Edit.
- **Suggestion** ("From last week", `suggestBudget`): the most used app with
  no budget, averaging 45 min a day or more; Add a budget / Not now (hidden
  for 7 days, `localStorage`). Only on today, only when a budget exists.
- **"What is …?"** (`AskCard`, `appsModel.ts appToAsk`): the most used
  app nobody has sorted and the app list could not place, once past 30
  minutes today; the eight groups and Skip. Answered or skipped, it is not
  asked again (`localStorage tether_apps_asked`). Only on today.
- **Schedule card**: the schedule on now, else the next one. **Websites
  card**: sites blocked and Family DNS. Both open Limits.
- **Most used** (`UsageAside`: All apps and each app's category open the
  Apps view, the latter searched to that app) and **This week**
  (`WeeklyChart`: bars open a day; a sentence instead of bars when nothing
  is recorded).

## 4. Limits (`pages/LimitsPage.tsx`)

- Header with the cooldown in words ("Changes made with the PIN apply right
  away." for someone looked after, with a PIN) and **+ New budget**.
- **Waiting** banner (neutral plum) per pending loosening, with Cancel.
- **Budgets**: swatch, name, rule, a meter of time left today ("Used up
  today"), switch, Edit.
- **Schedules** card (side): each schedule with time range, days and switch;
  Manage opens the Schedules subview.
- **Websites** card (side): add a site inline, up to three sites as chips,
  "+N more", the Family DNS switch; Manage opens the Websites subview.

**Schedules subview** (`components/DowntimeSection.tsx`): "Your schedules"
(On now tag, "10 PM – 7 AM (overnight) · Mon–Fri", switch, Edit, delete with
an inline "Delete?" confirm); schedule editor dialog (name, From/Until, an
overnight note, quick picks and day pills); "Always allowed" (a select of
detected apps, Allow, removable chips).

**Websites subview** (`components/WebFilteringPanel.tsx`): "Add sites"
(inline form, Import a list of up to 100, a collapsed AI-prompt helper);
"Blocked sites" (count of visible sites, search, rows with an unblock icon
(PIN), paging, and "N more sites are on the hidden adult list. Show them"
(PIN)).

**Budget editor** (`components/LimitEditorDialog.tsx`, ADR 0008): for a new
budget, Kinds of apps / Total screen time (Total only while there is none).
A budget of apps shows "What counts": the eight group chips (a chip on takes
its group's hue; on = every limitable category of the group) and "More
categories" for the fine ones; the apps that count now (six, then Show all),
each with an × that leaves it out (an app added by hand is simply removed);
Add an app (search); "Left out" with Put back; "Changes to which apps count
apply right away" when editing; an optional name whose placeholder is the
name it would get. Then the daily amount (h/m fields, preset pills, slider ticks from 1h),
"Different limit on some days" (quick picks, day buttons, per-day adjuster),
"Budget is on" switch (when editing; a new budget starts on), then a note
saying when the change applies
(`limitRules.ts waitsForCooldown` and `cooldownHoursFor` mirror the agent:
raising waits for the cooldown in "Me" mode, applies now for a guardian with
a PIN; lowering, adding and switching off apply now), Cancel / Save.

## 5. Activity (`pages/ActivityPage.tsx`, `activityModel.ts`)

A week (stepper, never past today), explored in place:

- Summary sentence, and the daily average beside the chart title.
- **Screen time by day**: bars split by hue as on the day strip, a dashed
  total-budget line, days over budget in danger text. Each day is a
  full-height column button (`aria-pressed`): clicking selects the day
  (plum wash behind the column); arrow keys, Home and End move the
  selection. Hovering or focusing a column shows a card beside it with the
  date, total and the biggest four hues. The legend entries are toggle
  buttons: one hue at a time stays bright and the rest fade, here and in
  the day panel.
- **Day panel** (`DayPanel`): the selected day (today by default): date,
  total, how it compares with the week's daily average, a bar of its hues
  with time and share, then its apps with meters (only the filtered hue's
  apps while a filter is on, with Show all). "Open on Today" opens the day
  on Today.
- Side column: **Most used this week** (rows open into the app's week, a
  bar per day that selects that day, and its busiest day), **Budgets this
  week** (average and days run out, total included), **When time ran out**
  (block-screen answers).

## 6. Settings (`pages/SettingsPage.tsx`)

Groups: **Protection** (who it's for, PIN, strict mode, wait before raising;
its hint says it only applies to "Me" when the PIN is the safeguard),
**Windows accounts** (one switch per account: "Limits apply"; turning one
off takes the PIN and lifts its blocks; "(you)" marks this account),
**Timer on screen** (show timer, in full-screen games, peek shortcut, chime
volume with Play), **Day and tracking** (day start, idle after), **Language
and look**, **Apps** (opens the Apps view), **About and help** (version
and six help topics, collapsible). Changes go through `actions.setSetting`;
the agent decides which need the PIN and the UI asks for it then
(`useLedgerActions.guarded`).

**Apps view** (`components/AppsView.tsx`, `appsModel.ts`; ADR 0007 part
4), a page over the current tab with Back, from Settings → Apps and from
Today: a search, then **"N apps need a home"** (apps nobody sorted that the
app list could not place, most used this week first, by the viewed
account's own week), then **Sorted apps**. Each row: name, publisher or
how it was sorted ("A known app", "In a game library folder", "Published
by Valve", "You chose this", "A guess from its name" with **Looks right**),
time this week, the eight group chips (its group on; a chip keeps the
app's own category when that is already in the group, else the group's
home category), and More choices (every category, and "Sort automatically"
for an app a person sorted). After a move, a banner offers the same move
for the other apps from that publisher, else that folder ("Move the other
2 apps from Ubisoft to Games too?"). Every move goes through
`actions.sortApps` (one PIN prompt for several apps).

## 7. Setup (`components/setup/SetupFlow.tsx`)

First run (`localStorage screentime_first_run_completed`), with the title bar
and a language switch: 1. who it's for (`profile`), 2. starting budgets
(templates: Games, Social, Video as budgets following those groups, Bedtime
schedule, all screen time),
3. PIN and recovery code (skippable only for "Me"), 4. websites (Family DNS).
Choosing "Someone I look after" adds "This is my own account (Sam). Don't
limit it." (checked by default); "Me" keeps this account limited. Other
accounts are limited from their first sign-in.

## 8. Block screen (`components/BlockOverlay.tsx`, `ui/src-tauri/src/overlay_bridge.rs`)

The `overlay` window, always dark, over the blocked app (at least 520×820 with
the PIN pad, DPI-scaled, clamped to the monitor).

- The reason is re-derived in the agent's order (`blockModel.ts`): schedule
  in force, a budget holding the app, total screen time. "Allow 15 more
  minutes" sends `ExtendApp`: the agent adds it to whichever budget blocks
  the app.
- Badge, eyebrow ("TikTok · 20m every day, all used"), title ("Time's up for
  TikTok today" / "Homework time is on"), "TikTok is waiting behind this
  screen, so nothing is lost.", a strip to when it comes back.
- "What were you about to do?" chips (optional, `RecordBlockReason`).
- **Close {app}** (primary). Extra time only when it can work (never during a
  schedule or in strict mode): with a PIN, a link opens the keypad; without,
  "Allow 15 more minutes". Escape only closes the keypad.
- The overlay hides only after the app actually closed; otherwise it shows
  the error and stays.

## 9. Timer HUD (`crates/session/src/mpo.rs`, `hud.rs`, `hud_palette.rs`)

A 92×28 pill over apps with a budget: plum or white by theme (`theme.txt`,
`system` resolved from Windows), an orange dot during extra time, all orange
in the last minute. Draggable (position remembered), never takes focus,
slides in and out. Hidden over full-screen games unless enabled; the peek
shortcut and the chimes show it for 4 s.

## 10. Tray (`ui/src-tauri/src/tray.rs`, `tray_panel.rs`, `components/TrayPanel.tsx`)

- Left click: the tray panel (`tray` window, `?view=tray`), 360px wide and as
  tall as its content (`fit_tray_panel` keeps it against the taskbar):
  ring, time used and next schedule, a row per budget, Open Tether. Hides on
  Escape or focus loss; reloads when shown and every 30 s.
- Right click: the menu. "Reset network settings" and "Stop Tether and its
  service" go through the PIN prompt (`run_tray_action`).
- Only the host shows the tray and overlay windows; `main.tsx` shows its own
  window only for `main`.
