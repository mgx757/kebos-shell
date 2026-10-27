# Rebuild the OLUZA Shell UI — "Ink" design

You are working in the OLUZA Shell repo (Tauri 2 + Vite + React 19 + TypeScript, xterm.js terminals, lucide-react icons). Rebuild the frontend's visual design from scratch following the spec below. This is a **visual redesign only** — every existing feature and behavior must keep working exactly as before.

## 0. Before you change anything

1. Back up the current UI into its own folder inside the repo: copy `src/`, `public/`, `index.html`, `vite.config.ts`, `tsconfig.json`, `package.json` and `src-tauri/tauri.conf.json` to `_backup/ui-before-redesign-<YYYY-MM-DD>/`. If that folder already exists, use a new suffix — never overwrite a backup. Verify with `diff -r src _backup/.../src`.
2. Add `_backup/` to `.gitignore` if it isn't there.
3. Read every file in `src/` and `scripts/smoke-*.mjs` before editing.

## 1. Hard constraints

- **Do not modify** `src/api.ts`, `src/workspace.ts`, `src/types.ts`, or anything in `src-tauri/` except the window `backgroundColor` (see §2).
- **Keep every accessible name the smoke tests use.** These strings must stay exactly as they are, on the same element roles: tab names (`role="tab"`, the session name); buttons `New session menu`, `Close window`, `Close workspace`, `Keep working`, `Create session`, `Create administrator session`, `Single panel`, `Split 2`, `Split 4`, `New PowerShell session`, `Open Command Prompt`, `Terminal`, `Sessions`, `Projects`, `Settings & Security`, `Add project`, `Save changes`, `Remove project`, `Start`, `Stop`, `Logs`, `Open`, `Close dialog`, `Restart <name>`, `Edit <name>`, `Remove <name>`, `Close <name> tab`; the button whose name matches `/Command Prompt Windows command processor/` and the one matching `/Administrator Windows UAC approval required/` (that one must expose `aria-pressed`); form labels `Project name`, `Project directory`, `Launch command`; dialogs `Close your workspace?` and `<project> · Logs`; headings `Sandbox & process isolation`, `/^Projects/`, and each project's name as a heading.
- **Keep these class names**, the tests query them: `.terminal-slot`, `.slot-hidden`, `.terminal-stage`, `.empty-pane`, `.workspace-commandbar`, `.session-table`, `.preview-banner`, `.toast-error`, `.xterm-helper-textarea` (from xterm). Never render `.terminal-page-heading`.
- Keep all keyboard shortcuts (Ctrl+Shift+T/W/C/V), the close-confirmation flow, focus trapping in modals, and Escape handling.
- The Tauri CSP only allows `'self'` for fonts and styles: **no Google Fonts or CDN**. Bundle the font locally (see §2).
- Window minimum width is 860px. Everything must work from 860px up.

## 2. Identity and tokens

The app icon is a striped "OS" monogram in Space Grotesk 700: paper-colored letters cut by horizontal stripes on a dark ink tile, with an amber bar (the cursor) underneath. The UI is built from the same three materials: **ink, paper, amber**.

**Two rules that shape the whole design:**
- **Amber means "this one is current"**: the active tab, the current page in the rail, the focused terminal panel, the primary button, the selected option. Don't use amber for decoration.
- **The icon's stripes are the only decorative device**: striped display numerals at the top of pages, and segmented (striped) meters for CPU and memory. No gradients-as-decoration, no glows.

Put these on `:root` in `src/styles.css`:

```css
--ink-0: #07080b;  /* terminal well */
--ink-1: #0c0f15;  /* brand ink: titlebar, rail, status bar, cards */
--ink-2: #11141b;  /* page surface */
--ink-3: #171b24;  /* popovers, modals, active rail item */
--ink-4: #1f2430;  /* hover, selected segments */
--ink-5: #2a303d;  /* strong borders, unlit meter segments */
--line:   rgba(242,238,230,.075);
--line-2: rgba(242,238,230,.13);
--paper: #f2eee6;  --paper-2: #b9b3a8;  --paper-3: #7f7a71;  --paper-4: #57534d;
--amber: #ffb020;  --amber-hi: #ffc350;  --amber-ink: #241800;
--amber-wash: rgba(255,176,32,.1);  --amber-line: rgba(255,176,32,.38);
--go: #8fd694;   --go-wash: rgba(143,214,148,.11);    /* running */
--stop: #ff7a68; --stop-wash: rgba(255,122,104,.12);  /* stop, danger */
--font-ui: 'Space Grotesk', 'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif;
--font-mono: 'Cascadia Code', 'Cascadia Mono', Consolas, ui-monospace, monospace;
--r-sm: 6px; --r-md: 10px; --r-lg: 14px;
--titlebar: 46px; --rail: 76px; --statusbar: 30px;
```

Base: `color-scheme: dark`, 14px / 1.5, `body` background `--ink-1`, focus ring `2px solid var(--amber)` with 2px offset, thin scrollbars in `--ink-5`, `prefers-reduced-motion` disables animations.

**Font:** `npm pack @fontsource-variable/space-grotesk`, copy `space-grotesk-latin-wght-normal.woff2` and `space-grotesk-latin-ext-wght-normal.woff2` into `src/fonts/` (plus the OFL license), and declare them with `@font-face` (weight range `300 700`, `font-display: swap`, the standard fontsource unicode-ranges). Don't add the package as a dependency.

**Elsewhere:** set `"backgroundColor": "#0c0f15"` in `src-tauri/tauri.conf.json` and `theme-color` `#0c0f15` in `index.html`. Replace `public/oluza.svg` with the striped monogram from `src-tauri/icons/source/oluza-shell-icon-master.svg`.

## 3. Shared components (`src/components/ui.tsx`)

- `IconButton`: 30×30, radius 7px, `--paper-3`; hover `--ink-4` background and `--paper` text.
- `Badge` with tones `neutral | success | accent | warning | danger`: 22px pill, 11.5px/500. Can contain an `<i>` that renders a 6px dot in `currentColor`.
- `Modal`: same API and focus trap as today. Backdrop `rgba(4,5,8,.66)` + `backdrop-filter: blur(6px)`. Panel `--ink-3`, radius 16px, width 520px (`wide` = 1000×680). Short pop-in animation (opacity + 4px translate, 0.16s).
- `ShellIcon`: 30×30 (small = 20×20) rounded square in `--ink-4`. PowerShell = a `>_` chevron SVG in **amber**. Command Prompt = the mono text `C:\` in paper.
- **New** `BrandMark({ size, striped, tile })`: inline SVG with viewBox 200×200. Draw the "OS" outline path from the icon source SVG (`fill="currentColor"`), optionally on the `#0C0F15` tile (rx 44), with the `#FFB020` cursor bar (x 30.44, y 152.8, w 139.12, h 16). `striped` clips the letters with horizontal gaps (use a `clipPath` with a unique id from `useId`).
- **New** `StripeMeter({ value, segments = 12, label })`: `role="meter"` with `aria-valuenow`. A row of thin vertical bars: unlit `--ink-5`, lit `--paper-2`, the top 20% lit in `--amber`.
- **New** `Kbd`: 18px tall key cap, 1px border `--line-2` with a 2px bottom border, 10.5px text in `--paper-3`.

**Buttons** (`.button`, 36px tall, radius 10px, 13.5px/600, presses down 1px on `:active`):
- `button-primary`: amber background, `--amber-ink` text, hover `--amber-hi`.
- `button-secondary`: `--ink-3` with a `--line-2` border.
- `button-quiet`: transparent, 30px tall.
- `button-start`: `--go` background, dark green text, 30px tall, with a filled play icon.
- `button-stop`: `--stop-wash` background with a `--stop` border and text, and a filled square icon.
- `button-danger`: `--stop` background.
- **`button-hazard`**: diagonal amber stripes (`repeating-linear-gradient(-45deg, amber 0 10px, amber-hi 10px 20px)`). Use it only for creating administrator sessions.
- `.small` variant: 30px tall.

`.segmented`: a pill group in `--ink-1` with a `--line` border. Selected item: `--ink-4` with `box-shadow: inset 0 -2px 0 var(--amber)`. The `.compact` variant is icon-only (30×24).

## 4. App shell (`App.tsx`)

Grid: titlebar 46px / body / status bar 30px. Body: rail 76px / main.

**Titlebar** (`--ink-1`, bottom border `--line`):
- Brand cell 76px wide, divided by a right border, holding only `BrandMark` at 26px (tile style, 1px `--line-2` ring). Keep `data-tauri-drag-region`.
- Session tabs: up to 220px wide, 13px/500 in `--paper-3`. Each has a small ShellIcon, the name, an amber `Shield` icon if the session isn't running as `user`, and a 6px status dot (`--go` when running). The close button appears on hover or when the tab is active.
- **Active tab**: `--paper` text, a faint amber wash from top to bottom, and a 2px amber bar on the bottom edge (inset 10px each side). Tabs visible in other panels get the same bar in `--paper-4`.
- Then the `+ ⌄` button (30px, gets a border on hover or when open), a drag spacer, and window controls at 46px wide each (close turns `#c42b1c` on hover).

**Rail** (`<nav>`): Terminal (`SquareTerminal`), Sessions (`Rows3`), Projects (`FolderKanban`). Settings (`Settings`) sits at the bottom. Each item is an icon above a 10.5px label, with radius 10px and 8px side margins.
- Active item: `--ink-3` background plus a 3px amber bar on the rail's left edge.
- Sessions shows a count badge, which turns amber with dark text when active.
- Projects shows a 7px green dot when any project is running.
- Remove the old "+" button and avatar from the rail.

**Status bar** (11.5px `--paper-3`). Left: a status dot with "Local workspace" (or "Browser preview" in amber) and "N shells running". Right: `CPU` + StripeMeter + percent, `RAM` + StripeMeter + used memory, a shield with the permission state (amber if elevated), and the version in `--paper-4`.

**Preview banner** (browser only): an amber wash with an amber bottom border, an amber dot, "**Browser preview** Terminals and project controls work in the desktop app.", and `npm run desktop` in a dark code chip on the right.

**Loading:** `BrandMark` 56px striped, breathing opacity, "Opening your workspace…".

## 5. Terminal page

- **`.workspace-commandbar`** (46px): on the left, **Terminal** and a muted description ("One panel" / "Two panels side by side, typing into <session>" / "Four panels"). On the right, a compact segmented layout switch with `PanelTop` / `Columns2` / `Grid2X2` (aria-labels "Show one panel", "Show two panels", "Show four panels") and a `button-secondary small` reading "+ New session `Ctrl Shift T`" that toggles the menu. Hide the Kbd under 1040px.
- **Stage:** 10px gap, `0 12px 12px` padding.
- **Terminal panel:** background `--ink-0`, border `--line`, radius 14px.
  - The **focused** panel shows a 44×2px amber bar on its top edge, 16px from the left. In split layouts its border also turns amber at about 28% opacity.
  - Elevated panels get an amber-tinted border.
- **Panel bar** (40px, gradient `--ink-1` → `--ink-0`):
  - Left: ShellIcon, then the session `<select>` (transparent, sized to its content with `field-sizing: content`, custom chevron). Elevated sessions add a striped amber tag with the permission name.
  - Right: "Connected" with a green dot and 3px green halo, or "Exited N", followed by Copy and Clear buttons. Add a Close button only when layout > 1 (`closable` prop, aria-label `Close <name> in panel <n>`).
- **Terminal well:** padding `10px 4px 4px 14px`.
- **Panel footer** (28px): the folder path in mono 11px with a FolderOpen icon, plus `PID` and the permission. Hide it in the 4-panel layout.
- **xterm theme:**
  ```
  background #07080B, foreground #E9E4DA, cursor #FFB020 (bar, width 2), selection #4A3A1A
  black #1B1F28, red #FF7A68, green #93D79A, yellow #FFC657, blue #86ACFF, magenta #D6A2FF, cyan #74D4CF, white #E9E4DA
  bright: #77726A #FFA193 #B5E8B9 #FFDB8F #AFC8FF #E6C4FF #A0E8E4 #FFFFFF
  ```
  Use lineHeight 1.35. Make the viewport background transparent, and give the scrollbar slider `rgba(242,238,230,.12)`.
- **Empty pane:**
  - Dashed `--line-2` border on `--ink-0`, with a faint amber radial wash behind the center.
  - Content: striped `BrandMark` (84px, or 52px in the 4-panel layout), a heading ("Start with a command line" for one panel, otherwise "Panel N is free"), one sentence of help, then "New PowerShell session" (primary) and "Open Command Prompt" (secondary).
  - Add the "Move an open session here…" select when unassigned sessions exist.
  - In single layout, add a shortcut row underneath (Ctrl Shift T / W / C+V) using `Kbd`.

## 6. New session menu

Fixed popover, 330px wide, `--ink-3`, radius 14px, deep shadow, 14px padding, groups separated by `--line`. Each group has a 12px `--paper-3` heading (sentence case, not all caps).

- **Shell:** two side-by-side cards (PowerShell / Command Prompt), each with a ShellIcon, name and description. The chosen card gets an amber border, an amber wash, and an amber check circle in its corner. Keep the accessible names "PowerShell Windows PowerShell 5.1" and "Command Prompt Windows command processor".
- **Run as:** rows with an icon, title and sub-line, plus a radio circle that fills with amber when chosen. The Administrator shield is always amber.
- **Layout:** label and three icon buttons on one row. The selected one gets an amber icon, border and wash.
- **Action:** a full-width 40px button: `button-primary` "Create session", or `button-hazard` "Create administrator session". Below it, a hint "`Ctrl Shift T` opens PowerShell directly".

## 7. Pages

Pages use `.page-container` (max 1160px, padding `34px 36px 48px`; Settings max 880px).

**Page head:** flex row with the title block on the left and the primary action on the right, bottom-aligned. The title is 30px/600 with -0.03em tracking. Under it, one plain sentence in `--paper-3` that states the live counts (e.g. "2 running, 1 exited. Every shell stays alive while you move around the app."). No eyebrow labels, no breadcrumbs, no all-caps.

**Signature — `.display-count`:** On Sessions and Projects, the count (zero-padded, e.g. `03`) sits to the left of the title at 84px/700 (64px under 1040px), with -0.06em tracking and tabular numerals. Its fill is `transparent` with `background: repeating-linear-gradient(to bottom, var(--paper) 0 .075em, transparent .075em .115em)` clipped to the text, so the digits are striped like the icon. Draw an amber underline as `::after`, 0.07em tall at 0.16em below. Mark it `aria-hidden`.

**Sessions:**
- Table in a card (`--ink-1`, radius 14px) with sentence-case headers: Session, Shell, Run as, Uptime, Status, and actions.
- Session cell: ShellIcon, name, and the folder path in mono 11.5px. Shell cell: name with the PID underneath in mono.
- Run as is a badge (warning tone for admin). Uptime comes from `startedAt` (it may be seconds or milliseconds) and is hidden under 1040px.
- Status reads "Running in panel N" when the session is visible, otherwise "Running" or "Exited (code)".
- Actions: "Open ↗" (quiet) and Close.
- Empty state: striped `BrandMark`, "No shells open", and a primary button.

**Projects:**
- **System strip:** one card split into three cells by `--line` dividers: CPU (value + `%`), Memory (used + "of total"), and Processes ("Sampled every 2 seconds"). CPU and Memory each get a full-width `StripeMeter` with 44 segments, 20px tall, bars capped at 4px wide and spread with `justify-content: space-between`.
- **Toolbar:** filter pill group ("All projects", "Running", "Stopped", each with a count that turns amber when active) and a 280px search ("Search by name or folder").
- **Cards:** grid with `minmax(330px, 1fr)`, `--ink-1` background, radius 14px.
  - Head: name (17px/600) with the folder path under it (mono, truncated from the left with `direction: rtl`), and a status badge.
  - Command row: on `--ink-0`, an amber `>` or `$` prefix, the command in mono, and a copy button.
  - Facts row (`<dl>`, 4 columns): Shell, Process/Last run, CPU, Memory.
  - Actions row above a top border: Start or Stop + Restart, Logs, spacer, Edit, Remove.
  - Running cards get a green-tinted border and a faint green wash at the top.
- **Empty state:** a fake prompt chip `> npm run dev` with a blinking amber underscore cursor, "Your first project is one command away", one sentence of help, and a primary button.
- **Add/edit dialog:** labels above inputs. Directory input in mono, with a Browse button beside it. The launch command is a mono textarea inside a `--ink-0` box with an amber `>`/`$` prefix that follows the chosen shell. The shell picker is a full-width segmented control. Focused inputs get an amber border plus a 3px amber-wash ring.
- **Logs dialog:** wide modal holding a read-only TerminalView.

**Settings & Security:**
- **Session permissions:** a list card with three rows (icon tile, title, description, badge): Standard user/inherited admin, Administrator sessions ("Available with UAC", accent badge), and **Sandbox & process isolation** ("Not available"). Below it, a callout with a 3px amber left border on an amber wash, explaining that the working directory doesn't sandbox anything.
- **Local storage:** a card showing the storage path in a mono chip (selectable with `user-select: all`), a note about the 512 KiB output buffer, and `info.storageError` shown as an inline error.
- **About:** a card with the striped `BrandMark` at 64px, "OLUZA Shell / by OLUZA Digital", and a 4-column facts row (Version, Terminal engine, Appearance "Ink", Language).

**Toast:** bottom-right above the status bar, `--ink-4`, with a green check. The error variant is `#2a1512` with a 3px inset `--stop` left edge and keeps the `toast-error` class.

**Copy style:** sentence case everywhere, plain verbs, and no apologetic or marketing filler. Empty states say what to do next.

## 8. Verify before you finish

1. `npx tsc -b` and `npm run build` must pass with no errors.
2. Start `npm run dev` and check every page at 1340×850 and at 860×600, in the browser preview (the banner must show and nothing may overflow horizontally). If Playwright is available, screenshot each page and the session menu and look at them.
3. Grep the new code for each accessible name in §1 to confirm none was renamed.
4. If you're on Windows with Rust installed, run `npm run test:desktop` (and `npm run check`).
5. Finish with a short summary: what changed, the backup folder path, and anything you couldn't verify.
