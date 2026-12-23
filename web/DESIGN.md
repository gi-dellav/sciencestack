# DESIGN.md — Design System

Imported from [`gi-dellav/svelte-clean-template`](https://github.com/gi-dellav/svelte-clean-template).
`web/src/app.css` is the source of truth for what ships; this file defines the system
agents should reuse and extend.

**Direction:** quiet, precise, fast to scan.

1. **One dark action per view.** Everything else is outlined or text.
2. **Hairlines, not shadows.** Shadows are only for things that float (dialog).
3. **State is always visible.** Hover, focus, disabled, busy and invalid are part of a
   component, not polish.
4. **Density follows the task.** Airy for reading, compact for operating.

## 1. Foundations

- **TailwindCSS 4** via `@import "tailwindcss"`. (The typography plugin is not used: the
  transcript's Markdown goes through `src/lib/markdown.ts`, which emits only the few tags the
  `.md-*` rules below style.)
- **Fonts** (`@theme` in `app.css`, loaded via Fontsource in `src/main.ts`):
  - `--font-sans: "Geist Variable", "Geist", ui-sans-serif, system-ui, …`
  - `--font-mono: "Geist Mono Variable", "Geist Mono", ui-monospace, …`
- **Base:** background `#fff`, text `neutral-900`, antialiased. Selection is neutral-900
  with white text.
- **Palette:** white + Tailwind `neutral-*`. Red for danger and errors only. No brand
  color, no dark mode.

### Color roles

| Role | Value |
|---|---|
| Text | `neutral-900` |
| Secondary text, hints, labels, tool summaries | `neutral-500` (`neutral-600` on `neutral-100`) |
| Placeholder, disabled, decoration | `neutral-400` — never for text people must read |
| Borders | `neutral-200`; `neutral-100` for row dividers |
| Wells and hover | `neutral-50` / `neutral-100` |
| Code and log surface | `neutral-950` (`neutral-200` text, `red-300` for failures) |
| Danger | `red-600`; `red-700` on `red-50` |

### Shape, size, motion

| Aspect | Rule |
|---|---|
| Radius | Pill: buttons, badges. `xl`: form controls. `2xl`: containers, logs. |
| Control height | `--control-h`: 40px, or 32px inside `.compact`. |
| Spacing | 4px grid. 8–16px within a group, 24px between groups. |
| Focus | 2px `neutral-900` outline, 2px offset, via `:focus-visible`. |
| Motion | 150ms color and press transitions. No entrance animations. Respect reduced motion. |
| Numbers | `tabular-nums` wherever values are compared or update live. |

## 2. Layout

| Class | Usage |
|---|---|
| `.shell` | **This app's shell:** full-height (`h-dvh`) row: sidebar, then workbench. Below `md` the two stack. Upstream `.page` (reading shell) is intentionally not carried over. |
| `.sidebar` / `.sidebar-scroll` | Left border menu: projects on top, the current project's sessions under them. `md:w-64`; caps at `45vh` when stacked. |
| `.sidebar-item` / `.sidebar-row` / `.sidebar-heading` / `.sidebar-action` | One row (select button plus its Forget action), the section heading with its action button. `aria-current="true"` marks the project or session on screen. |
| `.workbench` | The main column: `px-6 py-8`, columns scroll internally, the page does not. |
| `.workbench-grid` | The two columns under the shell head: conversation, then the shelf. |
| `.column` / `.column-scroll` | One column and its `overflow-y-auto` body. Every column in this app is one of these. |
| `.shell-head` | Header row: current project root, providers, access. |
| `.compact` | *On demand.* Tightens controls and table rows inside it. |
| `.toolbar` | *On demand.* Filters and actions above data. Primary action last. |
| `.table-wrap` + `.table` | Data lists (Markdown tables in an answer). `.num` right-aligns. |
| `.dialog` / `.dialog-wide` | Native `<dialog>` opened with `showModal()`: the provider settings. |
| `.provider-list` / `.provider-row` | One provider per row in the settings dialog: name, badges, key field. |

## 3. Type

| Class | Usage |
|---|---|
| `.eyebrow` | Mono, xs, uppercase, tracking-widest, neutral-500. Idle/running word in the head. |
| `.h2` | lg, medium, tight. Column and page headings. |
| `.hint` | xs neutral-500. Field labels, counts, ages, file sizes. |
| `.link-inline` | In-text link for a file name or path. |
| `.entry-role` | Transcript: who spoke. `data-tone="danger"` marks an error entry. |
| `.markdown` / `.md-*` | What an answer became: `.md-paragraph`, `.md-heading`, `.md-list`, `.md-quote`, `.md-rule`, `.md-code`, `.md-table`. |
| `.entry-quiet` / `.entry-error` | Running commentary and error prose. |
| `.code` | Bordered inline chip. |

Use mono only for code, IDs, timestamps, paths and file names. Use sentence case
elsewhere. Title sizes (`.title`, `.lede`, `.body`) are not used here — a workbench has
no hero.

## 4. Components

**Core** is what the app ships. **On demand** is added to `app.css` when first used, and
removed with its last usage.

### Core

- **`.btn-primary`** — neutral-900 pill, white text, `active:scale-[0.98]`; the only dark
  action per view (Send, Add project).
- **`.btn-secondary`**, **`.btn-ghost`**, **`.btn-danger`** — outlined, borderless, red
  outline. All four share the height, radius, transition and busy spinner rules.
- **`.input` / `.select` / `.textarea`** — one set of states; 16px on mobile.
  `[aria-invalid="true"]` turns the border red.
- **`.form` / `.field` / `.label` / `.form-error`** — pair `.label` with `for`/`id`; with
  every `.form-error` set `aria-invalid="true"`, `role="alert"` and `aria-describedby`.
- **`.log`** — dark scrollable surface for tool output, script source and logs.
  `.log-danger` marks a failed run; `.tool-log` caps the height inside an entry.
- **`.alert`** — red well for a daemon-level failure; stays until resolved.
- **`.badge`** — status as dot + word. `data-tone="idle"` for a hollow dot,
  `"danger"` for red.
- **`.empty`** — says what is missing and offers the next action.
- **`.skeleton`** — loading placeholder shaped like the content it replaces.
- **`.entries` / `.entry`** — a hairline-divided list; the transcript and the shelf use
  `.artifact` for one object.
- **`.artifact` / `.artifact-name` / `.output-image`** — one shelf item, its `run.py`
  name, and a rendered figure.
- **`.tool-summary`** — the collapsed line of a `<details>`.

### Behavior

- **Data views** handle four states: loading (`.skeleton`), empty (`.empty`), error
  (`.alert` with the server's prose) and ready.
- **Pending actions** set `disabled` and `aria-busy="true"`. The label stays, so the
  button does not jump; the spinner is a `::before`.
- **Destructive actions** name their object: `aria-label="Forget /path"`, never "OK".
- **Errors** say what failed and what to do next. Inline, not in a toast.
- **Color never carries status alone.** Pair it with a word ("running", "error").
- **Icon-only buttons** need an `aria-label`; labels for inputs are real `<label for>`.

## 5. Changing the system

1. **Re-skin** through `@theme` tokens.
2. **Add a component** as a semantic class in `@layer components`. No ad-hoc utility
   dumps in Svelte.
3. **Share styles** with grouped selectors. Tailwind 4 can't `@apply` a custom component
   class.
4. **Prune freely:** `app.css` keeps only classes used by `src/`.
5. **Document** additions in this file.

**Before shipping UI:** check 320px width, keyboard-only use, 200% zoom, long text and all
data states.

## 6. Non-goals

No dark mode, brand palette, success/warning colors, type-scale tokens, syntax
highlighting, a full Markdown/CommonMark implementation (`.md-*` covers what answers use:
headings, lists, quotes, rules, tables, code, emphasis, links) or PWA/SEO (the bundle is
served by a local daemon).
