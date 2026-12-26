# DESIGN.md — Design System

`web/src/app.css` is the source of truth for what ships; this file defines the system
agents should reuse and extend.

**Direction:** quiet, precise, fast to scan. Professional tools, not a demo.

1. **One accent per view.** Everything else is outlined or text.
2. **Hairlines, not shadows.** Shadows are only for things that float (dialog).
3. **State is always visible.** Hover, focus, disabled, busy and invalid are part of a
   component, not polish.
4. **Density follows the task.** Airy for reading, compact for operating.
5. **Never name a raw colour.** Components use the tokens below, so light and dark are
   one stylesheet.

## 1. Foundations

- **TailwindCSS 4** via `@import "tailwindcss"`. (The typography plugin is not used: the
  transcript's Markdown goes through `src/lib/markdown.ts`, which emits only the few tags the
  `.md-*` rules below style.)
- **Fonts** (`@theme` in `app.css`, loaded via Fontsource in `src/main.ts`):
  `--font-sans` is Geist Variable, `--font-mono` is Geist Mono Variable. Base type is 14px.
- **Palette:** a neutral greyscale plus red for danger. No brand colour, no success/warning.
- **Dark mode:** every colour lives in a `--color-*` token declared once in `@theme`
  (light) and overridden in `:root[data-theme="dark"]` (`@layer base`). Utilities such as
  `bg-well` or `border-line` read the token, so both themes are automatic. The theme is
  resolved before first paint by the inline script in `index.html`
  (`localStorage["sciencestack.theme"]`, else the OS), and toggled from the shell head.
  `lib/theme.ts` holds the pure `resolveTheme`/`opposite` helpers.

### Color roles

| Token | Role |
|---|---|
| `canvas` | Page background |
| `surface` | Cards, inputs, dialog |
| `well` / `well-strong` | Sidebar, table heads, hover / active rows |
| `fg` | Text people read |
| `fg-soft` | Secondary prose, inline code |
| `fg-muted` | Hints, labels, tool summaries, icons |
| `fg-faint` | Placeholders, disabled — never for text people must read |
| `line` / `line-soft` | Borders / row dividers |
| `primary`, `primary-fg`, `primary-hover` | The one accent: primary button |
| `danger`, `danger-bg`, `danger-line` | Errors, destructive actions |
| `code`, `code-fg`, `code-danger` | Log and code surfaces (dark in both themes) |

### Shape, size, motion

| Aspect | Rule |
|---|---|
| Radius | `--radius-control` (8px): buttons, inputs, nav items. `--radius-box` (12px): cards, logs, dialog. Pills are only for badges. |
| Control height | `--control-h`: 36px, or 30px inside `.compact`. |
| Spacing | 4px grid. 8–16px within a group, 20px between groups. |
| Focus | 2px `fg` outline, 2px offset, via `:focus-visible`. |
| Motion | 150ms colour and press transitions. No entrance animations. Respect reduced motion. |
| Numbers | `tabular-nums` wherever values are compared or update live. |

## 2. Layout

| Class | Usage |
|---|---|
| `.shell` | **This app's shell:** full-height (`h-dvh`) row: sidebar, then workbench. Below `md` the two stack. |
| `.sidebar` / `.sidebar-scroll` | Left border menu on a `well` surface: projects on top, the current project's sessions under them. `md:w-60`; caps at `45vh` when stacked. |
| `.sidebar-item` / `.sidebar-row` / `.sidebar-heading` / `.sidebar-action` | One row (select button plus its Forget action), the section heading with its action button. `aria-current="true"` marks the project or session on screen. |
| `.workbench` | The main column: `px-5 py-5`, columns scroll internally, the page does not. |
| `.workbench-grid` | The two panes under the shell head. Sets `--split` inline: the conversation's share of the width. |
| `.pane` / `.pane-chat` / `.pane-shelf` | One pane. Percentage `flex-basis` plus grow, so a pane whose sibling is collapsed fills the row. |
| `.splitter` | The draggable hairline between them: `role="separator"`, `tabindex="0"`, arrows nudge (Shift: coarse), Enter resets, double-click resets, `data-dragging` while dragged. Hidden below `md`, where the panes stack. |
| `.rail` / `.rail-label` | What a collapsed pane leaves behind: a 36px strip (a row when stacked) that reopens it. |
| `.column` / `.column-scroll` | What lives inside a pane and its `overflow-y-auto` body. |
| `.shell-head` | Header row: current project root, theme toggle, explorer, providers, MCP, access. |
| `.compact` | *On demand.* Tightens controls and table rows inside it. |
| `.toolbar` | *On demand.* Filters and actions above data. Primary action last. |
| `.table-wrap` + `.table` | Data lists (Markdown tables in an answer). `.num` right-aligns. |
| `.dialog` / `.dialog-wide` | Native `<dialog>` opened with `showModal()`: the provider settings. |
| `.provider-list` / `.provider-row` | One per row in the settings dialogs: a provider's name, badges and key field, or an MCP server's name, badges, one-phrase summary and a `<details>` holding its command, keys and enable toggle. |

## 3. Type

| Class | Usage |
|---|---|
| `.eyebrow` | Mono, 11px, uppercase, tracking-widest, `fg-muted`. Idle/running word, sidebar sections. |
| `.h2` | 15px, semibold, tight. Column and page headings. |
| `.hint` | 12px `fg-muted`. Field labels, counts, ages, file sizes. |
| `.link-inline` | In-text link for a file name or path. |
| `.entry-role` | Transcript: who spoke. `data-tone="danger"` marks an error entry. |
| `.markdown` / `.md-*` | What an answer became: `.md-paragraph`, `.md-heading`, `.md-list`, `.md-quote`, `.md-rule`, `.md-code`, `.md-table`. |
| `.entry-quiet` / `.entry-error` | Running commentary and error prose. |
| `.code` | Bordered inline chip on `well`. |

Use mono only for code, IDs, timestamps, paths and file names. Use sentence case
elsewhere. Title sizes (`.title`, `.lede`, `.body`) are not used here — a workbench has
no hero.

## 4. Components

**Core** is what the app ships. **On demand** is added to `app.css` when first used, and
removed with its last usage.

### Core

- **`.btn-primary`** — `primary` fill; the only accent action per view (Send, Add project).
- **`.btn-secondary`**, **`.btn-ghost`**, **`.btn-danger`** — outlined, borderless, red
  outline. All four share height, radius, transition and busy spinner rules.
- **`.icon-btn`** — 28px square, borderless glyph button: theme toggle, pane collapse.
  Always labelled with `aria-label`.
- **`.input` / `.select` / `.textarea`** — one set of states; 16px on mobile so iOS does not
  zoom. `[aria-invalid="true"]` turns the border red.
- **`.form` / `.field` / `.label` / `.form-error`** — pair `.label` with `for`/`id`; with
  every `.form-error` set `aria-invalid="true"`, `role="alert"` and `aria-describedby`.
- **`.log`** — dark scrollable surface for tool output, script source and logs.
  `.log-danger` marks a failed run; `.tool-log` caps the height inside an entry.
- **`.alert`** — danger well for a daemon-level failure; stays until resolved.
- **`.badge`** — status as dot + word. `data-tone="idle"` for a hollow dot,
  `"danger"` for red.
- **`.empty`** — says what is missing and offers the next action.
- **`.skeleton`** — loading placeholder shaped like the content it replaces.
- **`.entries` / `.entry`** — a hairline-divided list; the transcript and the shelf use
  `.artifact` for one object.
- **`.artifact` / `.artifact-name` / `.output-image`** — one shelf item, its `run.py`
  name, and a rendered figure.
- **`.tool-summary`** — the collapsed line of a `<details>`.
- **`.composer` / `.composer-input`** — one row at the foot of the conversation: a
  single-line 36px textarea that grows with the `--control-h` button beside it.

### Behavior

- **Data views** handle four states: loading (`.skeleton`), empty (`.empty`), error
  (`.alert` with the server's prose) and ready.
- **Pending actions** set `disabled` and `aria-busy="true"`. The label stays, so the
  button does not jump; the spinner is a `::before`.
- **Destructive actions** name their object: `aria-label="Forget /path"`, never "OK".
- **Errors** say what failed and what to do next. Inline, not in a toast.
- **Color never carries status alone.** Pair it with a word ("running", "error").
- **Icon-only buttons** need an `aria-label`; labels for inputs are real `<label for>`.
- **Splits and panes persist** (`localStorage`: `sciencestack.split`, `sciencestack.theme`),
  and only one pane can be collapsed at a time — the other takes the space.

## 5. Changing the system

1. **Re-skin** through `@theme` tokens, in both themes.
2. **Add a component** as a semantic class in `@layer components`. No ad-hoc utility
   dumps in Svelte.
3. **Share styles** with grouped selectors. Tailwind 4 can't `@apply` a custom component
   class.
4. **Prune freely:** `app.css` keeps only classes used by `src/`.
5. **Document** additions in this file.

**Before shipping UI:** check 320px width, keyboard-only use, 200% zoom, long text and all
data states — in both themes.

## 6. Non-goals

No brand palette, success/warning colours, type-scale tokens, syntax highlighting, a full
Markdown/CommonMark implementation (`.md-*` covers what answers use: headings, lists,
quotes, rules, tables, code, emphasis, links) or PWA/SEO (the bundle is served by a local
daemon).
