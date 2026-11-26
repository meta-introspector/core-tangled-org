# How the opencode terminal interface looks and behaves

## Sources and how to read the labels

This document describes the full-screen terminal interface ("TUI", text user interface) of opencode, an open-source coding agent. The project lives at github.com/anomalyco/opencode. The old address github.com/sst/opencode redirects there. The opencode docs index (opencode.ai/llms.txt) lists no page that describes the TUI layout or theme in detail, so the source code and the running program are the only detailed sources.

Two versions appear in this document:

- **Source 2.4.1.** The `dev` branch of the repository at commit `66d53a82d0` (2026-11-24). The TUI package `packages/tui` has version 2.4.1.
- **Binary 2.2.5.** The installed program `/run/current-system/sw/bin/opencode`, version 2.2.5. I ran this program in a detached tmux terminal at 120×36 cells (and once at 180×40). I read every cell's foreground and background colour from `tmux capture-pane -e`. To show a chat screen without contacting a model, I imported a hand-written transcript (one user message, a text reply, a grep call, a read call, an edit call with a diff, a shell call and a closing Markdown reply) through the program's own `opencode session import` command.

Every claim carries one of these labels:

- **[observed]** I read the value from the screen of binary 2.2.5.
- **[source]** I read the value in the source 2.4.1. All file paths are relative to `packages/tui/src/` unless they start with `packages/`.
- **[unverified]** I did not check the claim in the source or the running program. The claim comes from general knowledge.

Cell coordinates use `rNN cNNN`, counted from zero at the top-left cell. "fg" means foreground (glyph) colour. "bg" means background colour.

### An important difference between the two versions

The source contains an experiment named `new-designs`. In source 2.4.1 the experiment is on unless the configuration turns it off (`config/index.tsx`, function `useNewDesigns`). In binary 2.2.5 the experiment is off by default. Under the experiment, list selection, dialog headers, footers and the default theme change. This document describes the default look of binary 2.2.5 first, because every colour of that look is observed. Each section then states what the `new-designs` experiment changes. I also ran binary 2.2.5 with `"experimental": {"new-designs": true}` in its configuration file. Those captures are labelled **[observed, new-designs]**.

## 1. Rendering stack

- **Library.** The TUI uses OpenTUI, a terminal UI library. The packages are `@opentui/core`, `@opentui/solid` and `@opentui/keymap`, all pinned at version 0.9.9 (`package.json` at the repository root) [source].
- **Component model.** The UI is written as SolidJS components in TypeScript and TSX. Elements such as `<box>`, `<text>`, `<scrollbox>`, `<code>`, `<markdown>` and `<spinner>` are OpenTUI renderables. Layout is flexbox (properties such as `flexDirection`, `flexGrow`, `padding*`, `gap`, `position="absolute"`, `zIndex`) [source].
- **Runtime.** The program runs on Bun. The TUI package has Bun-specific and Node-specific entry points for a few modules (`packages/tui/package.json`, `imports`) [source]. The installed binary is a compiled Bun program; its stack traces show `/$bunfs/root/…` paths [observed].
- **Client and server.** The TUI is a client. A background server process (`opencode serve --service`) holds sessions and talks to models. The TUI talks to it over HTTP [observed: the process tree showed the TUI process and a child `serve --service` process].
- **Colour.** All colours are 24-bit RGB values. OpenTUI also supports alpha (transparency). The dialog backdrop and fade-in effects blend colours with alpha before the cells reach the terminal [source: `ui/dialog.tsx`, `component/fade-in-text.tsx`; observed: the backdrop darkens every underlying colour by the same factor].
- **A Rust port in progress.** The directory `packages/cli-rs` holds a Rust client ("opencode-native") built on "OpenTUI's Rust crates". Its README says that it "does not ship yet". The Rust TUI implements only the `new-designs` look (`packages/cli-rs/parity/lib/app.ts`) [source].
- **Older versions.** The shallow clone contains no history and no mention of an earlier stack. Early opencode releases (version 0.x, 2025) used a TUI written in Go with the Bubble Tea library [unverified].

## 2. Layout anatomy

### 2.1 Global layout rules

- **Side margin.** The home screen and the session screen pad their content 2 cells from the left and right edges. Below 44 columns the padding becomes 1 cell (`routes/home.tsx`, `routes/session/index.tsx`) [source; observed: content starts at c002 and ends at c117 in a 120-column terminal].
- **Surfaces instead of boxes.** Areas are separated by background colour, not by box-drawing frames. The page uses the darkest colour. Panels (user messages, tool blocks, dialogs, sidebar) use one step lighter. Inputs (the prompt, the autocomplete menu, toasts) use one more step lighter [observed: `#0a0a0a`, `#141414`, `#1e1e1e`].
- **The only border glyphs** are the heavy vertical bar `┃` (U+2503), the heavy-up end `╹` (U+2579) and the upper half block `▀` (U+2580). They come from one helper, `SplitBorder`, in `ui/border.ts`. That helper replaces every border character with an empty string except `vertical: "┃"` [source]. No screen uses corners (`╭ ┌`), horizontal rules (`─`) or double lines.
- **A vertical bar on the left** marks a block. The bar has one of three meanings:
  - the colour of the current agent (on the prompt and on user messages),
  - the page background colour (on tool blocks, where the bar looks like a thin dark notch between the page and the panel),
  - the border role colour or a status colour (on the autocomplete menu and on toasts, which have a bar on both sides).

### 2.2 Home (start) screen

[observed at 120×36, default design]

- The screen has one centred column. Flexible empty space above and below the column centres it vertically (`routes/home.tsx`: a `flexGrow={1}` box above, a 3-row spacer that can shrink, the logo, a 1-row gap, an optional update notice, the prompt, and a `flexGrow={1}` box below) [source].
- **Logo.** 4 rows × 39 columns, at r12–r15, c041–c079. The word "open" (left half, 19 columns) uses `textMuted` `#808080`, not bold. The word "code" (right half, 19 columns) uses `text` `#eeeeee`, bold. One blank column separates the halves [observed]. The glyphs are `█ ▀ ▄`. The inner "counter" of each letter is filled with a background colour, not left empty. That shadow colour is `tint(background, fg, 0.25)`, a 25 % mix of the letter colour into the page colour. The left half gets `#282828` and the right half `#434343` [observed; source: `component/logo.tsx`, `logo.ts`]. In `logo.ts` the characters `_` (shadow-filled space), `^` (`▀` on a shadow background) and `~` (`▀` drawn in the shadow colour) encode these cells. Below 44 columns the logo stacks the two words. Below 22 columns it shows only "go"-style letters. Below 12 rows it disappears [source].
- **Prompt.** Width is 75 cells at most (`maxWidth={75}`), centred: c023–c097 at 120 columns [observed; source: `routes/home.tsx`]. Its rows:
  - r18: `┃` at c023 in the agent colour (`#5c9cf5` for the Build agent), then 74 cells of `#1e1e1e`. This row is top padding.
  - r19: the input line. The text starts at c026 (2 cells of left padding after the bar). The placeholder is `Ask anything… "Fix a TODO in the codebase"` in `textMuted`. The quoted example rotates among three strings (`routes/home.tsx`).
  - r20: blank (padding above the metadata row).
  - r21: the metadata row: `Build` in the agent colour, ` · ` with the dot in `textMuted`, `Big Pickle` (model) in `text`, `OpenCode` (provider) in `textMuted`.
  - r22: the bottom edge: `╹` at c023 in the agent colour, then `▀` × 74 with fg `#1e1e1e` on bg `#0a0a0a`. The upper half of each cell continues the prompt colour, so the prompt seems to end half a row lower. This gives the panel a soft bottom edge without a line.
- **Footer under the prompt** (r23): the working directory on the left in `textMuted`, shortened with `…` per path segment (`/…/.…/jobs/1495347d/…`). On the right, key hints: `shift+tab` in `text` then `agents` in `textMuted`, two spaces, `ctrl+p` in `text` then `commands` in `textMuted` [observed].
- **Version** `2.2.5` in `textMuted` at the bottom-right corner (r34, ending at c117, 2 cells from the edge) [observed].
- Nothing else is on the screen. There is no title bar, no status bar and no frame.

### 2.3 Session (chat) screen

[observed at 120×36, default design, with the imported transcript]

Rows from top to bottom:

- **Tab strip** (r00). Each open session is a tab. The tab has 3 cells of left padding and a fixed width (32 cells observed). The active tab has bg `#1e1e1e` and a bold title in `text`. Inactive tabs have no background and a `textMuted` title. A ` + ` button in `textMuted` follows the last tab [observed]. At wide sizes the tabs can move to a vertical rail on the left; that layout appears when the width is at least 42 + 64 columns (`ui/layout.ts`, `sessionTabsFitVertically`) [source]. Unread tabs pulse in colour (`component/tab-pulse.tsx`) [source].
- **Blank row** (r01).
- **Transcript** (a scroll box from r02 to the row above the "Jump to latest" row). Parts are separated by one blank row. Content spans c002–c117.
- **"Jump to latest ↓"** (one row, right-aligned, `textMuted`). It appears only when the view is scrolled away from the bottom. It is clickable [observed; source: `routes/session/index.tsx`].
- **Prompt** (5 rows), the same as on the home screen but full width: `┃` at c002, bg from c003 to c117, bottom edge `╹▀▀▀…` [observed].
- **Footer** (1 row): the full working directory in `textMuted` on the left, key hints on the right [observed]. While the agent works, a scanning spinner replaces the directory (section 4.6) [source].

Transcript part types:

- **User message.** A panel with bg `#141414` from c002 to c117. A `┃` bar at c002 in the agent colour. Padding: 1 row above, 1 row below, 2 cells left (text starts at c005), 2 cells right. The text is `text` `#eeeeee`. Hovering darkens the panel one step; clicking opens a message menu [observed; source: `UserMessage` in `routes/session/index.tsx`]. Attached files and skills show as two-part chips: a bold label such as ` file ` on an accent background, then the name on a darker background [source].
- **Assistant text.** No panel and no bar. The text starts at c005 (3 cells of padding). Markdown is rendered, not shown as source: `**strong**` becomes bold `#f5a742` (`markdownStrong`), `` `code` `` becomes `#7fd88f` (`markdownCode`) with no background, and the list marker `- ` becomes `#fab283` (`markdownListItem`) [observed].
- **Inline tool row.** One line at c005: an icon in a 2-cell column, then a `textMuted` label. Example: `→ Explored: 1 search, 1 read`. Consecutive read-only tool calls (read, grep, glob) collapse into one "Explored" row [observed; source: `routes/session/group-view.tsx`]. Icons [source: `routes/session/index.tsx`]: `→` read, skill and question; `✱` glob and grep; `%` web fetch; `◈` web search and notices; `←` write; `⚙` todo; `✓` / `✗` / `│` / `↳` generic and subagent states. A running call shows a spinner in place of the icon. Permission-pending rows turn the warning colour; failed rows turn the error colour and expand on click [source].
- **Block tool** (edit, shell, write with content, patch). A panel with bg `#141414` from c002 to c117. The `┃` at c002 is drawn in the page colour `#0a0a0a` on the panel colour, so it reads as a thin dark gap [observed]. Padding: 1 row above and below, 2 cells left and right, with 1 row between the header and the body (`BlockTool`, `gap={1}`) [source]. The header is `textMuted`: `← Edit src/auth/session.ts`, or for a shell call the command `$ bun test src/auth` in `text` followed by the output in `textMuted` [observed]. Hovering a clickable block darkens it one step [source].
- **Diff inside an edit block.** The diff starts one cell further in (c006). Columns [observed]:
  - c006: one padding cell.
  - c007–c008: the line number, `#8f8f8f` (`diffLineNumber`).
  - c009–c010: ` -` or ` +`. The sign is `#e26a75` (`diffHighlightRemoved`) or `#b8db87` (`diffHighlightAdded`).
  - c011: one padding cell.
  - c012 onward: the code, with full syntax highlighting.
  - On removed lines, c006–c011 have bg `#2d1f26` (`diffRemovedLineNumberBg`) and the code area from c012 to c114 has bg `#37222c` (`diffRemovedBg`). Added lines use `#1b2b34` and `#20303b`. The colour band stops 3 cells before the panel edge (c115–c117 stay `#141414`). Context lines keep the panel colour `#141414` (`diffContextBg` = `backgroundPanel`).
  - The code keeps its syntax colours on the tinted backgrounds. The diff does not recolour the code red or green.
  - Below 121 columns the diff is unified. Above 120 columns it is split into two side-by-side columns (`ctx.width > 120 ? "split" : "unified"`; configurable with `diffs.view`) [source; observed at 180 columns: two columns of about 60 cells, long lines wrap].
- **Reasoning ("thinking") blocks** indent 3 cells and use a `┃` bar one step darker than the page, with text in `textMuted` [source: `ReasoningPart` in `routes/session/message-parts.tsx`].

### 2.4 Sidebar

[observed at 180×40; source: `routes/session/sidebar.tsx`, `component/session-frame.tsx`, `ui/layout.ts`]

- The sidebar appears automatically when the session area is wider than 120 columns (`wide = width − tabsWidth > 120`). `ctrl+x b` toggles it.
- Width is fixed at 42 cells (`SESSION_SIDEBAR_WIDTH`), at c138–c179 for a 180-column terminal. Two page-colour columns (c136–c137) separate it from the transcript.
- bg `#141414` (`backgroundPanel`). Padding 1 row top and bottom, 2 cells left and right.
- Content: the session title in bold `text`, then a scroll area of plugin slots (context usage, MCP servers, todo list, limits), then a footer slot (the shortened directory in `textMuted`). The scroll bar is one cell wide, overlays the right padding and uses the `borderActive` colour on the panel colour.
- No border separates the sidebar from the transcript; only the colour change does.

### 2.5 Dialogs (command palette, model picker, session list, theme list, help)

[observed; source: `ui/dialog.tsx`, `ui/dialog-select.tsx`]

**Frame.**

- A backdrop covers the whole screen with black at alpha 150/255. Every underlying colour is multiplied by about 0.41: `#0a0a0a` becomes `#040404`, `#141414` becomes `#080808`, `#eeeeee` becomes `#626262` [observed]. The screen behind stays visible but dim.
- The dialog box is horizontally centred. Its top edge sits at one quarter of the terminal height (`paddingTop = height / 4`, r09 for 36 rows). Some dialogs set `centered` and sit in the vertical centre [source].
- Widths: medium 60, large 88, xlarge 116 cells. The width never exceeds the terminal width minus 2 (`dialogWidth`) [source]. The command palette, model picker, theme list and help are medium (c030–c089 at 120 columns). The session list is large (c016–c103) [observed].
- bg `#141414` (`backgroundPanel`). No border, no shadow, no title bar colour. The dialog is a flat panel on a dimmed screen.
- Clicking the backdrop closes the dialog. Clicking inside does not [source].

**Inner layout of a list dialog** (command palette at 120×36):

- r09: top padding row.
- r10: the title in bold `text` at c034, and the close hint `esc` in `textMuted`, right-aligned to end at c085. The content inset is 4 cells (`DIALOG_LIST_INSET` = `DIALOG_INSET` 3 + 1 gutter cell).
- r11: blank.
- r12: the search input. The placeholder `Search` is `textMuted`. Typed text appears in `primary` `#fab283`.
- r13: blank.
- r14 onward: the list. A category header ("Suggested", "Session") is bold in `accent` `#9d7cd8`, with one blank row before every header except the first. Item titles are `text`. Shortcuts are right-aligned in `textMuted` (`ctrl+x m`).
- The list shows at most `floor(height / 2) − 6` rows (12 rows at 36 rows) and scrolls inside that height. No scroll bar is drawn [source: `limit`, `scrollbarOptions={{ visible: false }}`].
- Two blank rows close the dialog (r26–r27): one for padding, one for the missing footer.

**Selection (default design).** The selected row fills c031–c088 with `primary` `#fab283`. The title becomes bold with fg `#0a0a0a` (the page colour), and the shortcut also turns `#0a0a0a` [observed]. The fill leaves one panel-colour cell on each side.

**Current item marker.** The model picker and the theme list mark the active entry with `●` in the gutter cell (c032) [observed].

**Footer hints.** Dialogs with actions show them on the last row after one blank row: the label in `text` and the key in `textMuted`, for example `Connect an integration ctrl+a  Favorite ctrl+f` (model picker) or `delete ctrl+d  rename ctrl+r` on the left and `all projects ctrl+a` on the right (session list) [observed].

**Specific dialogs.**

- *Command palette* (`ctrl+p`): title "Commands", grouped commands with shortcuts. When the filter is not empty, the categories disappear and the list becomes flat. Each row then shows "Category · shortcut" in its right column, for example `Session · ctrl+x n` [observed]. Matching uses the fuzzysort library over the title, the category and extra search text; title matches weigh twice as much [source].
- *Model picker* (`ctrl+x m`): title "Select model", grouped by provider, a right column with the price label ("Free") [observed].
- *Session list* (`ctrl+x l`): title "Sessions for <project>", grouped by day ("Today"). An empty list shows `No sessions available` in `textMuted` [observed].
- *Theme list*: title "Themes", the current theme marked `●` and scrolled to the centre of the list [observed]. Moving the selection previews the theme live [unverified].
- *Help* (palette entry "Help"): an alert with inset 3 (text at c033), close hint `esc/enter`, a `textMuted` body, and an `ok` button at the bottom-right: `ok` with 3 cells of padding on each side, bg `primary`, fg `#0a0a0a` [observed].

**What `new-designs` changes** [observed, new-designs; source: `ui/dialog-select.tsx`]:

- The search input moves into the title row and replaces the title ("Search commands", "Search sessions in scratch").
- Category headers turn `textMuted` bold instead of `accent`.
- The selected row gets a `┃` bar in the gutter column (c030) in addition to the fill. In binary 2.2.5 the fill stays `primary`. In source 2.4.1 the fill is `background.action.primary.focused` and the bar is `text.formfield.focused`. Under the 2.4.1 default theme these are blue `#23344b` and `#7699fe`, and the selected title is not bold.
- The current-item marker becomes `▪` instead of `●` [source].
- Footer actions split into two groups: dialog-level actions on the left and item actions on the right. In 2.4.1 the footer sits on a raised band (`background.raised.high`) [source].
- Long lists end with a `…` row [observed].

### 2.6 Prompt autocomplete (slash commands and @ mentions)

[observed at 120×36]

- Typing `/` or `@` opens a menu directly above the prompt. The menu has the same width as the prompt (c002–c117) and overlays the transcript.
- The menu has a `┃` bar on both sides (c002 and c117) in the `border` colour `#484848`. Its bg is `#1e1e1e` (`backgroundElement`), the same as the prompt [observed].
- Up to 10 rows are visible. The selected row is filled with `primary` with fg `#0a0a0a`.
- `/` rows: the command name padded to 12 cells in `text`, then the description in `textMuted` (`/agents      Switch agent`).
- `@` rows: the name, the description truncated to the row, and a right-aligned kind label (`skill`).

### 2.7 Toasts

[observed; source: `ui/toast.tsx`]

- A toast appears at the top-right: 1 row from the top, 2 cells from the right edge. Its width fits the message, up to min(60, width − 6) cells.
- A `┃` bar on the left and right side in the status colour (`success` `#7fd88f` for "Message copied to clipboard!"; `info`, `warning` or `error` for the other variants).
- bg `#1e1e1e`. Padding 1 row above and below, 2 cells left and right. An optional bold title, then the message in `text`, then a `textMuted` `x` close button on the right.
- A toast closes itself after 5000 ms by default. The timer pauses and resumes [source: `paused`, `remaining` in `ui/toast.tsx`].

### 2.8 Status line and footer

- There is no permanent status bar. The only status lines are the home footer (directory and hints), the session footer (directory or spinner, plugin slots such as subagent counts and cost) and the metadata row inside the prompt (agent · model provider, plus variant and speed when set) [observed; source: `component/prompt/index.tsx`, `feature-plugins/prompt/footer.tsx`].

## 3. Theme system

### 3.1 Two theme formats

- **Version 1 format** (the files in `theme/assets/*.json`, 33 themes): a flat map of named colour roles, each with a `dark` and a `light` value. Values can refer to names in a `defs` table. This is the format that the built-in themes such as dracula, nord, tokyonight and the 2.2.5 "opencode" theme use [source].
- **Version 2 format** (`theme/assets/v2/opencode.json`, `theme/assets/v2/opencode-classic.json`; schema in `packages/theme/src/tui/`): nested semantic tokens that refer to hue scales with nine steps each (`$hue.neutral.700`, `$hue.interactive.400`). Tokens can have state variants (`$hovered`, `$focused`, `$selected`, `$disabled`, `$pressed`) and per-surface overrides (`@dialog`, `@footer`). The program converts every version 1 theme to version 2 at load time (`packages/theme/src/tui/v1-migrate.ts` and `v1-migrate-new-designs.ts`) [source].
- In source 2.4.1 the default theme "opencode" is the version 2 file, and the previous default is offered as "opencode-classic" (`theme/index.ts`). In binary 2.2.5 the default "opencode" theme renders with the version 1 values below [observed: every observed colour matches the version 1 file].
- Users can add theme files in their configuration directories, and a "system" theme derives colours from the terminal's own 16-colour palette (`theme/system.ts`) [source].

### 3.2 Version 1 roles and where each role appears

The "applied to" column lists the elements where I saw the colour [observed] or read the role in the source [source]. The values are the dark values of the version 1 "opencode" theme (`theme/assets/opencode.json`).

| Role | Dark value | Applied to |
|---|---|---|
| `background` | `#0a0a0a` | Page; text on a selected (primary-filled) row; the tool-block bar glyph [observed] |
| `backgroundPanel` | `#141414` | User message panel, tool block panel, dialog panel, sidebar, diff context lines [observed] |
| `backgroundElement` | `#1e1e1e` | Prompt input, active tab, autocomplete menu, toast [observed] |
| `backgroundMenu` | (falls back to `backgroundElement`) | Menu surfaces; optional in version 1 [source] |
| `text` | `#eeeeee` | Body text, titles, model name, key names in hints [observed] |
| `textMuted` | `#808080` | Placeholders, hint labels, directory, tool rows, `esc`, version [observed] |
| `primary` | `#fab283` | Selected list row fill, `ok` button, typed filter text, Markdown links and list markers, syntax functions [observed] |
| `secondary` | `#5c9cf5` | Agent colour of Build: prompt bar, user message bar, agent name [observed] |
| `accent` | `#9d7cd8` | Dialog category headers, Markdown headings, syntax keywords [observed] |
| `error` | `#e06c75` | Failed tools, error toasts; syntax variables share this value [source; observed for variables] |
| `warning` | `#f5a742` | Permission-pending tools, interrupt notice; syntax numbers and Markdown strong share this value [source; observed for numbers and strong] |
| `success` | `#7fd88f` | Success toast bars; Markdown inline code and syntax strings share this value [observed] |
| `info` | `#56b6c2` | Info toasts, "Loading session history…"; syntax operators share this value [source; observed for operators] |
| `border` | `#484848` | Autocomplete bars, inactive prompt bar [observed for autocomplete] |
| `borderActive` | `#606060` | Scroll bar thumb [source: migrated to `scrollbar.base`] |
| `borderSubtle` | `#3c3c3c` | Faint separators [source; not seen on screen] |
| `selectedListItemText` | (optional) | Text on a selected row; defaults to `background` [source] |
| `diffAdded` / `diffRemoved` | `#4fd6be` / `#c53b53` | Diff text when no syntax colour applies [source; observed in the plain-text fallback] |
| `diffContext` / `diffHunkHeader` | `#828bb8` / `#828bb8` | Context text, `@@` hunk headers [source] |
| `diffHighlightAdded` / `diffHighlightRemoved` | `#b8db87` / `#e26a75` | `+` and `-` signs [observed] |
| `diffAddedBg` / `diffRemovedBg` | `#20303b` / `#37222c` | Code area of added and removed lines [observed] |
| `diffContextBg` | `#141414` | Context lines [observed] |
| `diffLineNumber` | `#8f8f8f` | Line numbers [observed] |
| `diffAddedLineNumberBg` / `diffRemovedLineNumberBg` | `#1b2b34` / `#2d1f26` | Gutter of added and removed lines [observed] |
| `markdownText` | `#eeeeee` | Assistant prose [observed] |
| `markdownHeading` | `#9d7cd8` | Headings [source] |
| `markdownLink` / `markdownLinkText` | `#fab283` / `#56b6c2` | Links [source] |
| `markdownCode` | `#7fd88f` | Inline code [observed] |
| `markdownBlockQuote` | `#e5c07b` | Block quotes [source] |
| `markdownEmph` / `markdownStrong` | `#e5c07b` / `#f5a742` | Italic / bold [observed for strong] |
| `markdownHorizontalRule` | `#808080` | Rules [source] |
| `markdownListItem` / `markdownListEnumeration` | `#fab283` / `#56b6c2` | Bullet / number markers [observed for bullets] |
| `markdownImage` / `markdownImageText` | `#fab283` / `#56b6c2` | Images [source] |
| `markdownCodeBlock` | `#eeeeee` | Fenced code [source] |
| `syntaxComment` | `#808080` | Comments [source] |
| `syntaxKeyword` | `#9d7cd8` | `import`, `export`; also italic for `const`, `async`, `await`, `return` [observed] |
| `syntaxFunction` | `#fab283` | Function names, properties [observed] |
| `syntaxVariable` | `#e06c75` | Variables, parameters, types such as `string` [observed] |
| `syntaxString` | `#7fd88f` | Strings [observed] |
| `syntaxNumber` | `#f5a742` | Numbers [observed] |
| `syntaxType` | `#e5c07b` | Types [source] |
| `syntaxOperator` | `#56b6c2` | `=`, `:`, `.`, `,` [observed] |
| `syntaxPunctuation` | `#eeeeee` | Brackets, braces [observed] |
| `thinkingOpacity` | (number) | Opacity of reasoning text [source] |

Derived colours that are not roles [observed]:

- **Logo shadow:** 25 % of the letter colour over `background`: `#282828` and `#434343`.
- **Hover:** one step darker than the surface (`theme.decrease(color)`), for example user messages and tool blocks on mouse-over [source].
- **Backdrop:** colours × about 0.41 under a dialog.
- **Agent colours:** each agent takes the next colour from the theme's categorical list. Build showed `#5c9cf5` and Plan showed `#fab283` [observed; source: `context/local.tsx`].

### 3.3 The complete version 1 "opencode" theme

This is the file `packages/tui/src/theme/assets/opencode.json`, reproduced in full. Binary 2.2.5 renders with these dark values.

```json
{
  "$schema": "https://opencode.ai/theme.json",
  "defs": {
    "darkStep1": "#0a0a0a",
    "darkStep2": "#141414",
    "darkStep3": "#1e1e1e",
    "darkStep4": "#282828",
    "darkStep5": "#323232",
    "darkStep6": "#3c3c3c",
    "darkStep7": "#484848",
    "darkStep8": "#606060",
    "darkStep9": "#fab283",
    "darkStep10": "#ffc09f",
    "darkStep11": "#808080",
    "darkStep12": "#eeeeee",
    "darkSecondary": "#5c9cf5",
    "darkAccent": "#9d7cd8",
    "darkRed": "#e06c75",
    "darkOrange": "#f5a742",
    "darkGreen": "#7fd88f",
    "darkCyan": "#56b6c2",
    "darkYellow": "#e5c07b",
    "lightStep1": "#ffffff",
    "lightStep2": "#fafafa",
    "lightStep3": "#f5f5f5",
    "lightStep4": "#ebebeb",
    "lightStep5": "#e1e1e1",
    "lightStep6": "#d4d4d4",
    "lightStep7": "#b8b8b8",
    "lightStep8": "#a0a0a0",
    "lightStep9": "#3b7dd8",
    "lightStep10": "#2968c3",
    "lightStep11": "#8a8a8a",
    "lightStep12": "#1a1a1a",
    "lightSecondary": "#7b5bb6",
    "lightAccent": "#d68c27",
    "lightRed": "#d1383d",
    "lightOrange": "#d68c27",
    "lightGreen": "#3d9a57",
    "lightCyan": "#318795",
    "lightYellow": "#b0851f"
  },
  "theme": {
    "primary": {
      "dark": "darkStep9",
      "light": "lightStep9"
    },
    "secondary": {
      "dark": "darkSecondary",
      "light": "lightSecondary"
    },
    "accent": {
      "dark": "darkAccent",
      "light": "lightAccent"
    },
    "error": {
      "dark": "darkRed",
      "light": "lightRed"
    },
    "warning": {
      "dark": "darkOrange",
      "light": "lightOrange"
    },
    "success": {
      "dark": "darkGreen",
      "light": "lightGreen"
    },
    "info": {
      "dark": "darkCyan",
      "light": "lightCyan"
    },
    "text": {
      "dark": "darkStep12",
      "light": "lightStep12"
    },
    "textMuted": {
      "dark": "darkStep11",
      "light": "lightStep11"
    },
    "background": {
      "dark": "darkStep1",
      "light": "lightStep1"
    },
    "backgroundPanel": {
      "dark": "darkStep2",
      "light": "lightStep2"
    },
    "backgroundElement": {
      "dark": "darkStep3",
      "light": "lightStep3"
    },
    "border": {
      "dark": "darkStep7",
      "light": "lightStep7"
    },
    "borderActive": {
      "dark": "darkStep8",
      "light": "lightStep8"
    },
    "borderSubtle": {
      "dark": "darkStep6",
      "light": "lightStep6"
    },
    "diffAdded": {
      "dark": "#4fd6be",
      "light": "#1e725c"
    },
    "diffRemoved": {
      "dark": "#c53b53",
      "light": "#c53b53"
    },
    "diffContext": {
      "dark": "#828bb8",
      "light": "#7086b5"
    },
    "diffHunkHeader": {
      "dark": "#828bb8",
      "light": "#7086b5"
    },
    "diffHighlightAdded": {
      "dark": "#b8db87",
      "light": "#4db380"
    },
    "diffHighlightRemoved": {
      "dark": "#e26a75",
      "light": "#f52a65"
    },
    "diffAddedBg": {
      "dark": "#20303b",
      "light": "#d5e5d5"
    },
    "diffRemovedBg": {
      "dark": "#37222c",
      "light": "#f7d8db"
    },
    "diffContextBg": {
      "dark": "darkStep2",
      "light": "lightStep2"
    },
    "diffLineNumber": {
      "dark": "#8f8f8f",
      "light": "#595959"
    },
    "diffAddedLineNumberBg": {
      "dark": "#1b2b34",
      "light": "#c5d5c5"
    },
    "diffRemovedLineNumberBg": {
      "dark": "#2d1f26",
      "light": "#e7c8cb"
    },
    "markdownText": {
      "dark": "darkStep12",
      "light": "lightStep12"
    },
    "markdownHeading": {
      "dark": "darkAccent",
      "light": "lightAccent"
    },
    "markdownLink": {
      "dark": "darkStep9",
      "light": "lightStep9"
    },
    "markdownLinkText": {
      "dark": "darkCyan",
      "light": "lightCyan"
    },
    "markdownCode": {
      "dark": "darkGreen",
      "light": "lightGreen"
    },
    "markdownBlockQuote": {
      "dark": "darkYellow",
      "light": "lightYellow"
    },
    "markdownEmph": {
      "dark": "darkYellow",
      "light": "lightYellow"
    },
    "markdownStrong": {
      "dark": "darkOrange",
      "light": "lightOrange"
    },
    "markdownHorizontalRule": {
      "dark": "darkStep11",
      "light": "lightStep11"
    },
    "markdownListItem": {
      "dark": "darkStep9",
      "light": "lightStep9"
    },
    "markdownListEnumeration": {
      "dark": "darkCyan",
      "light": "lightCyan"
    },
    "markdownImage": {
      "dark": "darkStep9",
      "light": "lightStep9"
    },
    "markdownImageText": {
      "dark": "darkCyan",
      "light": "lightCyan"
    },
    "markdownCodeBlock": {
      "dark": "darkStep12",
      "light": "lightStep12"
    },
    "syntaxComment": {
      "dark": "darkStep11",
      "light": "lightStep11"
    },
    "syntaxKeyword": {
      "dark": "darkAccent",
      "light": "lightAccent"
    },
    "syntaxFunction": {
      "dark": "darkStep9",
      "light": "lightStep9"
    },
    "syntaxVariable": {
      "dark": "darkRed",
      "light": "lightRed"
    },
    "syntaxString": {
      "dark": "darkGreen",
      "light": "lightGreen"
    },
    "syntaxNumber": {
      "dark": "darkOrange",
      "light": "lightOrange"
    },
    "syntaxType": {
      "dark": "darkYellow",
      "light": "lightYellow"
    },
    "syntaxOperator": {
      "dark": "darkCyan",
      "light": "lightCyan"
    },
    "syntaxPunctuation": {
      "dark": "darkStep12",
      "light": "lightStep12"
    }
  }
}
```

### 3.4 Version 2 tokens (source 2.4.1 default)

The version 2 "opencode" theme (`theme/assets/v2/opencode.json`) defines these token groups [source]:

- `hue`: nine-step scales (100 = lightest text step in dark mode, 900 = darkest background step) for `gray`, `blue`, `orange`, `purple`, `red`, `green`, plus aliases `accent` → blue, `interactive` → blue, `neutral` → gray. Dark gray steps: 100 `#ffffff`, 200 `#b0b0b0`, 300 `#808080`, 400 `#444444`, 500 `#303030`, 600 `#202020`, 700 `#141414`, 800 `#101010`, 900 `#080808`. Dark blue: 200 `#93a2b7`, 400 `#7699fe`, 500 `#426097`, 600 `#23344b`, 700 `#162333`.
- `categorical`: `blue, purple, green, orange, red`, the agent colour order.
- `text.base` = neutral.100, `text.muted` = neutral.300; `text.action.primary/secondary/destructive` with states; `text.formfield` with states; `text.feedback.error/warning/success/info`.
- `background.base` = neutral.900 (`#080808`); `background.raised.base/high/max` = neutral.700/600/500 (`#141414`, `#202020`, `#303030`); `background.action.primary` (transparent, hovered neutral.700, focused interactive.600); `background.formfield`; `background.feedback.*`.
- `border.base` `#484848`; `scrollbar.base` `#606060`.
- `diff.text.*`, `diff.background.*`, `diff.highlight.*`, `diff.lineNumber.*` with the same values as version 1.
- `syntax.*` and `markdown.*` with the same values as version 1.
- Surface override `@dialog`: dialog background = `background.raised.base`; hovered actions = `background.raised.max`; `@footer` muted text = neutral.200.

The source maps version 1 roles to version 2 tokens as follows (`packages/theme/src/tui/v1-migrate.ts`): `background` → `background.base`, `backgroundPanel` → `background.raised.base`, `backgroundElement`/`backgroundMenu` → `background.raised.high`, `text` → `text.base`, `textMuted` → `text.muted`, `primary` → `hue.interactive` (selection), `border` → `border.base`, `borderActive` → `scrollbar.base`, and each status role → `text.feedback.*`.

## 4. Interaction patterns

### 4.1 Keys

[source: `config/keybind.ts`; observed for the hints shown]

- **Leader key** `ctrl+x`. A leader chord is `ctrl+x` followed by a letter. Pressing the leader shows nothing on screen [observed]. Chords: `n` new session, `l` session list, `m` model list, `a` agent list, `b` toggle sidebar, `e` external editor, `s` status, `x` export, `c` compact, `g` timeline, `u` / `r` undo / redo a message, `y` copy message, `w` close tab, `t` terminal pane, `i` image attachments, `q` quit or queued prompts, `1`–`9` tabs, arrows for panes.
- **Command palette** `ctrl+p`. Every action is reachable from the palette, and the help dialog says so.
- **Other single keys:** `shift+tab` next agent, `ctrl+t` cycle model variant, `f2` / `shift+f2` recent models, `ctrl+o` open recent sessions and projects, `ctrl+tab` / `ctrl+shift+tab` next / previous tab, `ctrl+shift+t` reopen tab, `escape` interrupt the agent, `ctrl+c` clear the prompt or exit, `ctrl+d` exit.
- **Transcript scrolling:** `pageup` / `pagedown`, `ctrl+alt+u` / `ctrl+alt+d` half page, `home` / `end` first / last message, `alt+end` last user message.
- **Prompt editing:** Emacs-style keys (`ctrl+a`, `ctrl+e`, `ctrl+k`, `ctrl+u`, `ctrl+b`, `ctrl+f`), `shift+return` or `ctrl+j` for a new line, `return` to submit.
- **Inside list dialogs:** `ctrl+d` delete, `ctrl+r` rename, `ctrl+a` all projects or providers, `ctrl+f` favourite or pin.
- **Diff viewer:** Vim-style keys (`j`/`k`, `gg`/`G`, `ctrl+d`/`ctrl+u`, `[`/`]` hunks, `n`/`p` files, `v` split or unified, `f` full screen, `?` help).
- Every binding is configurable, and `none` disables a binding.

### 4.2 How hints are displayed

- A hint is the key in `text` followed by the action in `textMuted`, separated by one space. Two spaces separate hints. Examples: `shift+tab agents  ctrl+p commands` under the prompt; `delete ctrl+d  rename ctrl+r` in dialog footers (here the label comes first) [observed].
- Shortcuts are written out in lowercase with `+`, never as symbols such as `⌃` [observed].
- Palette rows show their shortcut right-aligned in `textMuted` [observed].
- Dialogs show their close key (`esc`, `esc/enter`) at the right end of the title row [observed].

### 4.3 Lists and filtering

- The search input of a list dialog has focus as soon as the dialog opens. Typing filters at once [observed].
- An empty filter shows grouped categories. A non-empty filter shows a flat, ranked list with the category in the right column [observed].
- Up and down arrows move the selection. The list scrolls only as far as needed to keep the selection visible. When the filter changes or the dialog opens, the selection scrolls to the centre [source: `scrollToSelection(center)`].
- `No results found` and `No items available` appear in `textMuted` at the list inset [source].

### 4.4 Opening and closing dialogs

- Dialogs open on top of the current screen with the dimmed backdrop. Only one dialog shows at a time; opening another replaces it (`dialog.replace`) [source].
- `escape`, a click on the backdrop or a click on the `esc` label closes the dialog [source].
- There is no open or close animation for dialogs [source: no transition in `ui/dialog.tsx`]. Popover-style animation exists only for fades and shimmers (section 4.6).

### 4.5 Scrolling

- The transcript sticks to the bottom while new output arrives (`stickyScroll`, `stickyStart="bottom"`). Scrolling up releases it and shows "Jump to latest ↓" [source; observed].
- The transcript scroll bar is hidden by default and can be toggled [source].
- The mouse wheel scrolls 3 lines per step by default; an optional macOS-style acceleration exists (`util/scroll.ts`) [source].
- Long transcripts mount rows lazily and reveal older rows as the user scrolls up (`revealOlderRows`) [source].

### 4.6 Animation

- **Working spinner in the session footer:** a "Knight Rider" scanner, 8 cells wide, drawn with `■` for lit cells and `⬝` for unlit cells. The lit cell sweeps left and right with a fading trail (6 trail colours derived from the agent colour; unlit cells at 60 % of the colour, at least 30 % alpha). Each frame lasts 40 ms. The sweep holds for 9 frames at the right end and 30 frames at the left end (`ui/spinner.ts`, `component/prompt/index.tsx`) [source].
- **Inline spinner:** the Braille frames `⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏` at 80 ms per frame before a running tool label (`component/spinner-frames.ts`, `component/spinner.tsx`) [source].
- **Shimmer:** a bright band moves across a text label every 1200 ms (`component/shimmer-text.tsx`). The sidebar title uses a variant that also wipes in a new title over 450 ms when the session is renamed (`component/title-shimmer.tsx`) [source].
- **Fade-ins:** text fades in over 200 ms (`component/fade-in-text.tsx`). The prompt metadata (agent, model, variant) and the prompt bar colour fade in over 160 ms (`util/signal.ts`, `createFadeIn`) [source].
- **Tab pulse:** unread tabs pulse their background with a smootherstep curve (`component/tab-pulse.tsx`) [source].
- Setting `animations: false` replaces every spinner with `⋯` and turns off shimmer and fades [source].

### 4.7 Mouse

- Mouse support is on [source]. Clickable items: tabs, the `+` button, "Jump to latest", user messages (open a message menu), tool rows (expand or show errors), the directory in the footer, the `esc` label, the dialog backdrop, list rows, the toast `x` [source].
- Clickable items change colour on hover: muted text becomes `text`, panels become one step darker [source].
- Selecting text with the mouse copies it (copy on select; `util/selection.ts`) [source].

## 5. Sketches

These sketches are the actual text of the screens captured from binary 2.2.5 (default design unless stated). The first two lines are a column ruler (the tens digit, then the units digit; columns 100 and up restart at 0). Each row starts with its row number. Colours are described in section 2.

### 5.1 Home screen (120×36)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
00 |
01 |
02 |
03 |
04 |
05 |
06 |
07 |
08 |
09 |
10 |
11 |
12 |                                                                          ▄
13 |                                         █▀▀█ █▀▀█ █▀▀█ █▀▀▄ █▀▀▀ █▀▀█ █▀▀█ █▀▀█
14 |                                         █  █ █  █ █▀▀▀ █  █ █    █  █ █  █ █▀▀▀
15 |                                         ▀▀▀▀ █▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀
16 |
17 |
18 |                       ┃
19 |                       ┃  Ask anything… "Fix a TODO in the codebase"
20 |                       ┃
21 |                       ┃  Build · Big Pickle OpenCode
22 |                       ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
23 |                       /…/.…/jobs/1495347d/tmp/research/scratch  shift+tab agents  ctrl+p commands
24 |
25 |
26 |
27 |
28 |
29 |
30 |
31 |
32 |
33 |
34 |                                                                                                                 2.2.5
35 |
```

### 5.2 Chat screen with a tool group, an edit diff and a shell block (120×36, scrolled to the top)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
00 |   Fix the login timeout           Raise the login timeout       +
01 |
02 |  ┃
03 |  ┃  The login request times out on slow networks. Can you raise the timeout?
04 |  ┃
05 |
06 |     I will look at how the login timeout is set.
07 |
08 |     → Explored: 1 search, 1 read
09 |
10 |  ┃
11 |  ┃  ← Edit src/auth/session.ts
12 |  ┃
13 |  ┃    10   import { db } from "../db"
14 |  ┃    11
15 |  ┃    12   export async function login(user: string, password: string) {
16 |  ┃    13 -   const timeout = 5_000
17 |  ┃    13 +   const timeout = 30_000
18 |  ┃    14     const session = await db.sessions.create({ user })
19 |  ┃    15 -   await session.verify(password)
20 |  ┃    15 +   await session.verify(password, { timeout })
21 |  ┃    16     return session
22 |  ┃    17   }
23 |  ┃
24 |
25 |  ┃
26 |  ┃  $ bun test src/auth
27 |  ┃
28 |                                                                                                      Jump to latest ↓
29 |  ┃
30 |  ┃
31 |  ┃
32 |  ┃  Build · Big Pickle OpenCode
33 |  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
34 |  /home/eti/.claude/jobs/1495347d/tmp/research/scratch                               shift+tab agents  ctrl+p commands
35 |
```

Cell colours for the chat screen [observed]:

```
r02–r04  c002 ┃ fg #5c9cf5 (agent)   c003–c117 bg #141414    text c005 fg #eeeeee     (user message)
r06      c005 fg #eeeeee bg #0a0a0a                                                (assistant text)
r08      c005 → fg #808080   c007 "Explored: …" fg #808080                         (inline tool row)
r10–r23  c002 ┃ fg #0a0a0a bg #141414   c003–c117 bg #141414                      (edit block)
r11      c005 "← Edit" fg #808080   c012 path fg #808080
r16      c006–c011 bg #2d1f26 ("13 -", "-" fg #e26a75)  c012–c114 bg #37222c  c115–c117 bg #141414
r17      c006–c011 bg #1b2b34 ("13 +", "+" fg #b8db87)  c012–c114 bg #20303b  c115–c117 bg #141414
r25–r27  c002 ┃ fg #0a0a0a bg #141414   r26 c005 "$ bun test src/auth" fg #eeeeee (shell block)
r28      c102–c117 "Jump to latest ↓" fg #808080
r29–r32  c002 ┃ fg #5c9cf5   c003–c117 bg #1e1e1e                               (prompt)
r33      c002 ╹ fg #5c9cf5   c003–c117 ▀ fg #1e1e1e bg #0a0a0a                   (prompt bottom edge)
r34      directory fg #808080 left; "shift+tab" fg #eeeeee "agents" fg #808080 …  (footer)
```

### 5.3 Wide chat screen with split diff and sidebar (180×40)

```
    0         1         2         3         4         5         6         7         8         9         0         1         2         3         4         5         6         7         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
00 |   Fix the login timeout           Raise the login timeout       +
01 |
02 |  ┃                                                                                                                                         Raise the login timeout
03 |  ┃  The login request times out on slow networks. Can you raise the timeout?
04 |  ┃
05 |
06 |     I will look at how the login timeout is set.
07 |
08 |     → Explored: 1 search, 1 read
09 |
10 |  ┃
11 |  ┃  ← Edit src/auth/session.ts
12 |  ┃
13 |  ┃    10   import { db } from "../db"                                 10   import { db } from "../db"
14 |  ┃    11                                                              11
15 |  ┃    12   export async function login(user: string, password:        12   export async function login(user: string, password:
16 |  ┃         string) {                                                       string) {
17 |  ┃    13 -   const timeout = 5_000                                    13 +   const timeout = 30_000
18 |  ┃    14     const session = await db.sessions.create({ user })       14     const session = await db.sessions.create({ user })
19 |  ┃    15 -   await session.verify(password)                           15 +   await session.verify(password, { timeout })
20 |  ┃    16     return session                                           16     return session
21 |  ┃    17   }                                                          17   }
22 |  ┃
23 |
24 |  ┃
25 |  ┃  $ bun test src/auth
26 |  ┃
27 |  ┃  bun test v1.3.0
28 |  ┃
29 |  ┃  src/auth/session.test.ts:
30 |  ┃  ✓ login waits for slow verify [31.02ms]
31 |  ┃  ✓ login rejects a wrong password [2.11ms]
32 |                                                                                                                        Jump to latest ↓
33 |  ┃
34 |  ┃
35 |  ┃
36 |  ┃  Build · Big Pickle OpenCode
37 |  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
38 |  /home/eti/.claude/jobs/1495347d/tmp/research/scratch                                                 shift+tab agents  ctrl+p commands    /…/jobs/1495347d/tmp/research/scratch
39 |
```

### 5.4 Command palette (120×36, default design)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
08 |
09 |
10 |                                  Commands                                         esc
11 |
12 |                                  Search
13 |
14 |                                  Suggested
15 |                                  Switch model                                ctrl+x m
16 |                                  Open settings
17 |
18 |                       ┃          Session
19 |                       ┃  Ask     Switch session                              ctrl+x l
20 |                       ┃          New session                                 ctrl+x n
21 |                       ┃  Buil    Clear session
22 |                       ╹▀▀▀▀▀▀    Open session or project                       ctrl+o    ▀▀▀▀▀▀▀▀
23 |                       /…/.…/j    Close tab                                   ctrl+x w    commands
24 |                                  Reopen closed tab                       ctrl+shift+t
25 |                                  Open editor                                 ctrl+x e
26 |
27 |
28 |
```

Cell colours [observed]: dialog c030–c089 bg `#141414`; backdrop bg `#040404`; r15 selected row c031–c088 bg `#fab283`, text `#0a0a0a` bold; r14 and r18 headers `#9d7cd8` bold; shortcuts `#808080`.

### 5.5 Command palette with the filter "ses" (120×36)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
08 |
09 |
10 |                                  Commands                                         esc
11 |
12 |                                  ses
13 |
14 |                                  New session                       Session · ctrl+x n
15 |                                  Clear session                                Session
16 |                                  Switch session                    Session · ctrl+x l
17 |                                  New session location              Settings · Session
18 |                       ┃          Open session or project             Session · ctrl+o
19 |                       ┃  Ask     Manage workspaces                            Session
20 |                       ┃          Ask a side question One-shot answer from the Session
21 |                       ┃  Buil    Transcript images                 Settings · Session
22 |                       ╹▀▀▀▀▀▀    Close tab                         Session · ctrl+x w    ▀▀▀▀▀▀▀▀
23 |                       /…/.…/j    Reopen closed tab             Session · ctrl+shift+t    commands
24 |                                  Tool grouping                     Settings · Session
25 |                                  TPS                               Settings · Session
26 |
```

### 5.6 Command palette under `new-designs` (binary 2.2.5 with the experiment on)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
08 |
09 |
10 |                                  Search commands                                  esc
11 |
12 |                                  Suggested
13 |                              ┃   Switch session                              ctrl+x l
14 |                                  Switch model                                ctrl+x m
15 |                                  Open settings
16 |
17 |                                  Session
18 |                                  Switch session                              ctrl+x l
19 |                       ┃          New session                                 ctrl+x n
20 |                       ┃  Ask     Clear session
21 |                       ┃          Open session or project                       ctrl+o
22 |                       ┃  Buil    Close tab                                   ctrl+x w
23 |                       ╹▀▀▀▀▀▀    …                                                       ▀▀▀▀▀▀▀▀
24 |                       /…/.…/j                                                            commands
25 |
```

Cell colours [observed, new-designs]: r13 c030 `┃` fg `#fab283` on `#141414`; c031–c089 bg `#fab283`; title fg `#0a0a0a` not bold; shortcut fg `#808080`. Headers `#808080` bold.

### 5.7 Slash-command menu (120×36)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
17 |  ┃    13 +   const timeout = 30_000
18 |  ┃    14     const session = await db.sessions.create({ user })
19 |  ┃ /agents      Switch agent                                                                                        ┃
20 |  ┃ /btw         One-shot answer from the session's context without adding to the conversation                       ┃
21 |  ┃ /cd          Change working directory                                                                            ┃
22 |  ┃ /clear       Clear session                                                                                       ┃
23 |  ┃ /compact     Compact session                                                                                     ┃
24 |  ┃ /connect     Connect an integration                                                                              ┃
25 |  ┃ /continue    Switch session                                                                                      ┃
26 |  ┃ /copy        Copy last assistant message                                                                         ┃
27 |  ┃ /debug       View debug info                                                                                     ┃
28 |  ┃ /diff        Open diff viewer                                                                                    ┃
29 |  ┃
30 |  ┃  /
31 |  ┃
32 |  ┃  Build · Big Pickle OpenCode
33 |  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
34 |  /home/eti/.claude/jobs/1495347d/tmp/research/scratch                               shift+tab agents  ctrl+p commands
35 |
```

### 5.8 Toast (120×36, top rows)

```
    0         1         2         3         4         5         6         7         8         9         0         1         
    012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
00 |   Fix the login timeout           Raise the login timeout       +
01 |                                                                                 ┃                                   ┃
02 |  ┃                                                                              ┃  Message copied to clipboard!  x  ┃
03 |  ┃  The login request times out on slow networks. Can you raise the timeout?    ┃                                   ┃
04 |  ┃
05 |
```

## 6. Techniques that make the interface feel modern

Each technique names the file in `packages/tui/src/` that implements it.

1. **Layered background surfaces instead of frames.** Page, panel and element backgrounds (`#0a0a0a`, `#141414`, `#1e1e1e`) separate areas; no box corners or rules appear anywhere. `theme/assets/opencode.json` (roles), `routes/session/index.tsx` (`BlockTool`, `UserMessage`), `routes/session/sidebar.tsx`, `ui/dialog.tsx`.
2. **A single left accent bar `┃` as the block marker**, coloured by meaning (agent, page notch, status). `ui/border.ts` (`SplitBorder`), `routes/session/index.tsx`, `component/prompt/index.tsx`, `ui/toast.tsx`.
3. **Half-block soft edge under the prompt** (`╹` plus a row of `▀` in the prompt colour). `component/prompt/index.tsx` (lines with `vertical: "╹"` and `horizontal: "▀"`).
4. **Logo letters with filled counters** (background-shaded cells inside block letters, two-tone weight). `component/logo.tsx`, `logo.ts`.
5. **Translucent backdrop behind dialogs** (black at alpha 150), so the context stays visible but dim. `ui/dialog.tsx` (`RGBA.fromInts(0, 0, 0, 150)`).
6. **Flat, borderless dialogs at fixed widths (60, 88, 116) placed at one quarter of the height.** `ui/dialog.tsx` (`dialogWidth`, `paddingTop`).
7. **Full-row selection fill** (or, under `new-designs`, a gutter bar plus a tinted fill) instead of a `>` cursor. `ui/dialog-select.tsx` (`DialogSelectRow`).
8. **Search-first lists with fuzzy matching**, grouped when empty and flat when filtered. `ui/dialog-select.tsx` (fuzzysort call, `groupBy`).
9. **Generous, consistent spacing:** 2-cell side margins, 1-row padding inside panels, 1 blank row between parts, inset 3–4 in dialogs. `routes/home.tsx`, `routes/session/index.tsx`, `ui/dialog.tsx` (`DIALOG_INSET`, `DIALOG_LIST_INSET`).
10. **Muted chrome, bright content:** hints and labels in `textMuted`, key names and content in `text`. `feature-plugins/prompt/footer.tsx`, `ui/dialog.tsx` (`DialogHeader`).
11. **Rendered Markdown and syntax-highlighted code**, including inside diffs. `routes/session/message-parts.tsx` (`<markdown>`, `<code>`), `component/patch-diff.tsx`, `routes/session/index.tsx` (`Edit`).
12. **Diff with tinted line backgrounds and a separate gutter tint**, split view above 120 columns. `routes/session/index.tsx` (`Edit`, `view`), `component/patch-diff.tsx`.
13. **Collapsed tool activity** ("Explored: 1 search, 1 read") with one-line inline rows and icons. `routes/session/group-view.tsx`, `routes/session/message-parts.tsx` (`InlineToolRow`).
14. **Responsive breakpoints:** the logo shrinks below 44 columns, the sidebar appears above 120 columns, tabs move to a vertical rail when they fit. `component/logo.tsx`, `component/session-frame.tsx`, `ui/layout.ts`.
15. **Motion used sparingly:** a scanner spinner in the agent colour, Braille spinners, shimmer on working labels and titles, 160–200 ms fades, pulsing unread tabs, and a global switch to turn it all off. `ui/spinner.ts`, `component/spinner.tsx`, `component/shimmer-text.tsx`, `component/title-shimmer.tsx`, `component/fade-in-text.tsx`, `util/signal.ts`, `component/tab-pulse.tsx`.
16. **Toasts in the corner** with status-coloured side bars and auto-dismiss. `ui/toast.tsx`.
17. **Mouse as a first-class input:** hover states, clickable rows and labels, copy on select. `routes/session/index.tsx`, `ui/dialog.tsx`, `util/selection.ts`.
18. **One discoverable entry point:** `ctrl+p` lists every action with its shortcut, plus a leader key for frequent actions. `component/command-palette.tsx`, `config/keybind.ts`.
19. **Semantic theme tokens with state variants and surface overrides**, so every theme (33 built in, plus terminal-palette "system") styles the same elements consistently. `packages/theme/src/tui/`, `theme/index.ts`, `context/theme.tsx`, `theme/system.ts`.
20. **24-bit colour with alpha blending**, used for backdrops, fades and derived shades (`tint`, `decrease`). `theme/component.ts`, `ui/spinner.ts`.

## Limits of this research

- I could not show a running agent, so the spinner, the shimmer, permission prompts, reasoning blocks and the subagent views are described from the source only.
- The sidebar was nearly empty because the imported session had no todo list, MCP servers or context usage.
- The installed binary (2.2.5) is older than the source (2.4.1). Where the two differ, the difference is stated above. Details that I saw only in 2.2.5 may have changed in 2.4.1 if this document does not mention them.
