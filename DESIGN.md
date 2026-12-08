# Design System: Game Daily Hub

> Informed by `google-labs-code/stitch-skills` (`taste-design`, `react-vite-dashboard`) and `google-gemini/demolab` (`gemini-frontend-design`).

## 1. Visual Theme & Atmosphere

A restrained, architectural-studio desktop utility for managing daily game stamina, gacha archives, spending records, event deadlines, and local emulators/launchers.

- **Creativity:** `6` (Opinionated craftsmanship without visual clutter)
- **Density:** `6` (Information-rich desktop cockpit with deliberate breathing room)
- **Variance:** `6` (Asymmetric summary headers and varied data modules rather than identical card rows)
- **Motion Intent:** `5` (Physical cubic-bezier transitions, subtle tactile press states, skeletal shimmers, reduced-motion compliant)

All assets and fonts remain strictly local/system-installed to comply with the desktop WebView Content Security Policy (`default-src 'self'`).

---

## 2. Color Palette & Roles

### Neutral Surfaces & Ink
- **Canvas Mist** (`#F6F7F8`) — Primary workspace background
- **Sidebar Ash** (`#EFEFF2`) — Navigation rail surface with subtle separation
- **Pure Surface** (`#FFFFFF`) — Elevated panels, account cards, tables, and dialogs
- **Subtle Well** (`#F4F4F6`) — Nested metric containers, table headers, segmented tracks
- **Charcoal Ink** (`#18181B`) — Primary headings and high-emphasis data (pure `#000000` is banned)
- **Slate Secondary** (`#52525B`) — Primary labels and body copy
- **Muted Steel** (`#71717A`) — Metadata, timestamps, axis labels
- **Whisper Border** (`rgba(24, 24, 27, 0.08)`) — 1px structural borders
- **Strong Border** (`rgba(24, 24, 27, 0.14)`) — Interactive controls and focus boundaries

### Primary Accent (Single Accent Rule)
- **Studio Blue** (`#245CE0`) — Primary CTAs, active navigation indicators, progress fills, focus rings (saturation < 80%; AI purple/neon gradients are banned)
- **Studio Blue Hover** (`#1D4BC0`) — Hover/pressed primary actions
- **Studio Blue Soft** (`#EEF4FF`) — Active navigation fill, selected list states, subtle badges
- **Studio Ring** (`rgba(36, 92, 224, 0.22)`) — Accessible focus outlines

### Semantic Status
- **Emerald Signal** (`#0F7B58` on `#E7F6F0`) — Synced accounts, running instances, ready assignments
- **Amber Caution** (`#9A5B13` on `#FEF4E2`) — Expiring events (< 24h), stamina near cap (>= 85%), update alerts, pending issues
- **Crimson Alert** (`#B4233C` on `#FDECEF`) — Errors, destructive confirmations

### Game Identity Accents (Low-Saturation Editorial Tints)
- **Genshin Impact** — Teal Slate (`#1D6E7A` / `#E6F3F5`)
- **Honkai: Star Rail** — Deep Navy (`#2B4C8C` / `#EAEFF9`)
- **Arknights** — Industrial Slate (`#2C4752` / `#E8EFF2`)
- **Reverse: 1999** — Terracotta Rust (`#9A4E28` / `#F9EDE6`)

---

## 3. Typography Rules

- **UI Sans:** `"Geist", "Segoe UI Variable", "Segoe UI", "Microsoft YaHei UI", sans-serif`
- **Monospace:** `"JetBrains Mono", "Cascadia Mono", Consolas, monospace`
- **Numeric Discipline:** `font-variant-numeric: tabular-nums` enforced on all counters, stamina meters, countdowns, dates, UIDs, and currency amounts.
- **Scale & Hierarchy:**
  - Page Titles (`h1`): `24px`, weight `700`, tight tracking (`-0.025em`)
  - Section / Panel Headings (`h2`): `15px`, weight `650`
  - Card Titles (`h3`): `16px`, weight `650`
  - Body / Table Cells: `13px`, line-height `1.55`
  - Metadata / Captions: `12px`, muted steel

---

## 4. Component Stylings

- **Buttons:** Flat surface with subtle tactile press (`translateY(1px)` / `scale(0.985)`). No outer neon glows.
- **Cards & Panels:** `12px`–`14px` corner radius, diffused shadow (`0 1px 2px rgba(24, 24, 27, 0.04), 0 8px 24px -12px rgba(24, 24, 27, 0.06)`). Game-specific cards (`.account-card`, `.launch-card`) use a low-saturation tinted surface and `1.5px` full-enclosed border matched to each game's identity color for instant visual separation, with elevated white/translucent inner wells for metrics.
- **Group Containers:** Related launch cards sit inside a subtle neutral full-enclosed group backdrop (`.launch-group-box`) with header count so category boundaries read at a glance.
- **No Nested Card Cages:** Inner rows inside launch cards use flat hairline dividers instead of nested bordered gray boxes.
- **Button Restraint:** At most one primary CTA per group; secondary sub-actions use lightweight icon controls or outlined buttons so the screen avoids button walls.
- **Progress Meters:** Custom `6px` rounded track (`#E8EAF0`) with smooth Studio Blue fill; transitions to Amber Caution when utilization reaches 85%+.
- **Pill Filters & Segmented Controls:** Crisp single-row filter pills and compact segmented tracks for instant view switching.
- **Loaders:** Skeletal shimmer placeholders matching layout geometry rather than raw text banners.
- **Modals:** Centered dialog with translucent backdrop blur (`backdrop-filter: blur(4px)`), crisp header, scrollable content, and aligned footer actions.

---

## 5. Layout Principles

- **Asymmetric Workspace Shell:** Sticky `224px` sidebar rail + fluid main workspace (`max-width: 1440px`, balanced `28px` padding).
- **No 3-Column Equal Summary Rows:** Top summaries use asymmetric strip layouts pairing primary totals with contextual secondary status.
- **Responsive Collapse:** Graceful adaptation at `<= 960px` and `<= 760px` with zero horizontal page overflow.

---

## 6. Anti-Patterns Enforced

- No generic AI purple/violet gradients or neon glows.
- No pure black (`#000000`).
- No fabricated metrics, fake SLA percentages, or placeholder statistics.
- No emojis in UI chrome; crisp Lucide vector icons only.
- No negative-margin layout hacks.
