# Tether design system (v2)

Approved 2026-10-03. The source mockups are the "Tether · full set" page of the
design canvas (Today, block screen, Limits, budget editor, PIN prompt, Activity,
Settings, Arabic Today, setup, timer and tray). This file is the written
contract; when code and this file disagree, fix one of them in the same change.

The direction combines three explored options: soft budget tiles that fill with
the time left, a 24-hour strip of the day, and the plum and orange of the app
icon.

## 1. Who and when

Tether serves two people, chosen on first run (`profile` setting):

- **Me** (`self`): someone limiting their own use. PIN optional. The 24-hour
  wait on loosening is the main protection. Copy is first person ("your
  budgets").
- **Someone I look after** (`guardian`): a parent setting limits on a child's
  standard Windows account. PIN required. Copy addresses the child on the
  surfaces the child sees ("A grown-up can add time with the PIN").

Surfaces in order of how often they are seen: timer (HUD) and tray, block
screen, Today, Limits, Activity, Settings. Design the small surfaces first.

## 2. Principles

1. Lead with time **left**, not time spent.
2. One place for rules: budgets, schedules and websites live on **Limits**.
3. Say when a change applies **before** saving: lowering applies now, raising
   waits for the cooldown (`limit_cooldown_hours`, 24 h by default).
4. Start from real use: suggestions come from last week's usage; first run
   offers templates because there is no history yet.
5. Plain words. No "orders", "ledger", "telemetry". A control says what it does.

## 3. Colour

Two themes plus "Like Windows" (follows the OS light/dark setting). Theme names
stored: `light`, `dark`, `system`. Older names migrate (`midnight-cobalt`,
`slate-charcoal` → `dark`; `clean-titanium`, `nordic-frost` → `light`).

| Token (role) | Light | Dark |
|---|---|---|
| Page background | `#F4F1F8` | `#1C1229` |
| Card / surface | `#FFFFFF` | `#26193B` |
| Raised surface, inputs | `#F9F7FC` | `#2E1D45` |
| Border | `#E7E0F0` | `#3A2752` |
| Strong border | `#DDD3EA` | `#4A3266` |
| Text | `#23163A` | `#F4EEFB` |
| Secondary text | `#4E4363` | `#D9CCF2` |
| Muted text (≥4.5:1) | `#6B5F80` | `#B3A3CF` |
| Brand (plum) fill | `#23163A` | `#F4EEFB` (inverted for selected pills) |
| Accent (orange) fill | `#F08A3C` | `#F08A3C` |
| Accent as text | `#A84F0E` | `#FFB27A` |
| Lilac | `#C9B6F2` | `#C9B6F2` |
| Danger text | `#B42318` | `#FFA3B0` |
| Success text | `#176A52` | `#7FD6BE` |

Category hues (tile background / fill level / swatch). They colour budgets
and every chart of use; an app without a budget takes its category's hue.

| Hue | Light tile | Light fill | Light swatch | Dark tile | Dark fill | Dark swatch |
|---|---|---|---|---|---|---|
| Games | `#EEE7FF` | `#D6C9FA` | `#8F6CE6` | `#2D2150` | `#46337A` | `#A88BEA` |
| Social | `#FFE6E0` | `#FFCFC4` | `#E8705C` | `#3A1F2E` | `#57283C` | `#F58A78` |
| Video | `#DDF4EC` | `#B4E6D7` | `#2FA383` | `#18332E` | `#23504A` | `#5CC2A6` |
| Music | `#FBE4F1` | `#F3C3DF` | `#BF3A8E` | `#3A1B36` | `#58264F` | `#E0559F` |
| Chat | `#E3ECFA` | `#C2D5F3` | `#1F5FBF` | `#1B2448` | `#26386E` | `#3A72D8` |
| Work and school | `#FBF3D3` | `#F1E2A0` | `#BB9F00` | `#332B1C` | `#4E4220` | `#D9B92A` |
| Web browsing | `#F6E9E1` | `#EBCDBB` | `#81411D` | `#34221C` | `#553426` | `#B16D49` |
| Everything else | `#EEEAF3` | `#DDD6E7` | `#B9AFC8` | `#2A2238` | `#3A3150` | `#8A7CA6` |

The seven colours were checked with a colour-blindness simulation: neighbours
in a stack (video, browsing, chat, social, games, work, music) stay clearly
apart; copper was the one family still clear of the other six; a few
non-neighbour pairs are close for colour-blind readers, so every chart keeps
its legend and 2px gaps between blocks. Gold is under 3:1 on white, so it
never carries text.

Orange marks "now" and "attention" (running low, the primary action on the
block screen). Do not use it for decoration.

## 4. Type

- **Rubik** (body, UI, Arabic). Covers Latin and Arabic.
- **Unbounded** (display): screen titles and big numbers ("1h 05", "20 min").
  It has no Arabic glyphs, so Arabic headings fall back to Rubik.
- Numbers use tabular figures.
- Scale: 13 (captions), 15 (body), 17 (section titles), 20–21 (card titles),
  28 (page titles), 34–44 (hero numbers).

Both fonts are bundled (fontsource); the Tauri CSP blocks remote fonts.

## 5. Shape and space

- Radii: pills `99px`; cards `22–28px`; tiles `26px`; small squircles `11–17px`.
- Page gutter 40px, card padding 18–24px, gaps 16–22px.
- Cards are flat on light (1px shadow), bordered on dark. No glass or blur.

## 5a. Motion

Motion shows where things come from and how much there is; it never
decorates. Pages slide in the direction of travel (forward to the right
of the nav, back to the left, mirrored in Arabic); content rises into
place in reading order; amounts (ring, meters, bars, the day strip) grow
from zero; the nav pill glides between tabs. Easing is `--ease-out` for
arrivals and `--ease-spring` only for dialogs and the pill. Durations stay
under half a second. With reduced motion everything is instant.
Implementation: `docs/UI_SPECIFICATION.md` §2a.

## 6. Components

- **Ring**: time left of the total budget, orange arc on a tinted track, value
  in Unbounded inside.
- **Day strip**: 4 am–4 am (follows `day_start_minutes`), usage blocks coloured
  by budget, or by the app's category hue when no budget covers it (grey for
  everything else), hatched bedtime, orange "now"
  line. Every mark sits at its real time; labels are positioned, not spaced.
- **Budget tile**: tinted card whose lower part fills to the fraction of time
  left. Status pill: "Running low" (orange), "Done for today" (plum), "Plenty
  left" (white). Edit button bottom corner.
- **Budget row** (Limits): swatch squircle, name, schedule and apps, today's
  usage bar, Edit.
- **Pill nav**: Today · Limits · Activity · Settings; selected item is
  a filled plum pill.
- **Switch**: plum track with an orange knob when on; knob moves toward the
  inline end (RTL aware).
- **"Applies when" note**: orange-tinted box with a clock icon, shown in every
  editor that can loosen something, before the save button.
- **Waiting banner**: on Limits, one row per pending loosening, with Cancel.

## 7. Screens

| Screen | Job | Status |
|---|---|---|
| Setup (4 steps) | Who it's for, starting budgets, PIN, websites | Phase 1 |
| Limits | Every rule in one place | Done; Schedules and Websites subviews on v2 since 2026-10-09 |
| Budget editor | Choose which apps count (groups, with exceptions) and for how long, see when it applies | Done; budgets are groups of apps (ADR 0008) |
| Settings | Short groups, About and help | Done |
| Apps | Put each app where it belongs; the unsorted ones first | Done (ADR 0007 part 4) |
| Today | Time left, day strip, budget tiles | Done (Phase 2), with the suggestion from last week |
| Block screen | Pause and choose | Done, with reasons; borrowing waits on a PIN decision |
| Timer and tray | Glance | Done (Phase 2): timer palette, tray panel |
| Activity | The week against the limits | Done, with reasons |
| Installer | Say what gets installed, then hand over to setup | Done: NSIS, plum sidebar, Rubik/Unbounded embedded (`packaging/README.md`) |

## 8. Voice

- Sentence case. Short. Name what people recognise ("Websites", not "DNS
  filter rules").
- Times as people say them ("Back at 4 am", "in 3h 18m").
- The block screen never scolds: "Games are done for today", "nothing is
  lost".
- Arabic is first-class: every string in `locales/ar`, layouts mirror, numbers
  stay Latin digits as elsewhere in the app.
