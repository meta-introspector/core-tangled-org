# Visual and interaction references for a Tangled terminal client

## Terms used in this document

- **TUI (terminal user interface):** a full-screen program that draws an interface on the character grid of a terminal, instead of printing lines one after another.
- **Cell:** one position on the character grid. A cell holds one character, one foreground colour, one background colour, and text attributes.
- **True colour:** 24-bit colour, written as a hex value such as `#04B575`. Older terminals support only 256 colours (written as a number from 0 to 255, such as `212`) or 16 colours (the ANSI palette, which the user's terminal theme defines).
- **ANSI 256 index:** a colour written as a number such as `62` or `212`. Charm's code uses these numbers often. The terminal maps each number to a fixed colour, except numbers 0 to 15, which follow the user's terminal theme.
- **Alternate screen:** a separate screen buffer that a TUI uses so that the shell history returns intact when the TUI exits.
- **Faint (dim):** an ANSI text attribute that draws text with lower intensity.
- **Braille graph:** a graph drawn with Unicode Braille characters (U+2800 to U+28FF). Each Braille character has a 2-by-4 grid of dots, so one cell can show two data points at four levels each.
- **Nerd Font:** a font patched with extra icon glyphs in the Unicode Private Use Area. Icons from a Nerd Font appear only if the user installed such a font.
- **OSC 52:** a terminal escape sequence that lets a program write to the system clipboard, also over SSH.

## How the facts were collected

- Charm sources were read from shallow clones of the official GitHub repositories, at their default branches on 24 November 2026: `lipgloss`, `bubbles`, `bubbletea`, `huh`, `soft-serve`, `crush`, and `glow`. All are at `/home/eti/.claude/jobs/1495347d/tmp/research/<name>/`. Lip Gloss, Bubbles, and Bubble Tea are at major version 2 (module paths `charm.land/lipgloss/v2`, `charm.land/bubbles/v2`, `charm.land/bubbletea/v2`).
- btop facts come from its source (`/home/eti/.claude/jobs/1495347d/tmp/research/btop-src/`) and from screen captures of the installed btop 1.4.8, run in a headless tmux session at 120 by 36 cells. The captures are in `btop-main.txt`, `btop-main-ansi.txt` (with colour codes), `btop-menu.txt`, `btop-help.txt`, and `btop-options.txt` in the research directory. The btop process was stopped after the capture.
- Amp facts come from pages on ampcode.com. Amp is closed source. Its public pages describe key bindings and behaviour, but they give almost no textual description of colours or layout. Every visual claim about Amp that is not from those pages is marked **unverified**.
- Gum facts come from its GitHub README, read through a web fetch.

---

## 1. Amp (Sourcegraph's coding agent, terminal client)

### What it is

Amp is an AI coding agent. Its command-line program `amp` opens a full-screen TUI in which the user writes prompts and watches the agent read files, run tools, and edit code. Each conversation is a "thread". Source: https://ampcode.com/docs/markdown/cli.

### Visual techniques

- **Rendering.** Amp's team wrote its own TUI framework. The announcement describes the CLI as "a proper terminal user interface — fullscreen, responsive, fast, and built on our own framework", with "No jarring redraws. No stuttering text" and "smooth scrolling while tool calls stream in". Source: https://ampcode.com/news/look-ma-no-flicker (2 September 2025).
- **Overlays.** The same post names "overlays, popups, and clickable buttons" as parts of the interface. The command palette and the model selector are overlays drawn over the transcript.
- **One fixed look.** Amp removed custom themes in its 2026 rebuild. The post says: "Custom themes made it harder to keep the CLI legible, polished, and recognizably Amp." Source: https://ampcode.com/news/neo (6 May 2026). The design choice is one carefully tuned palette instead of user themes.
- **Collapsed detail.** Thinking blocks and tool-call blocks are collapsed by default. Alt+T expands them. The setting `amp.terminal.detailsExpandedByDefault` changes the default. Source: https://ampcode.com/docs/markdown/cli/settings and https://ampcode.com/docs/markdown/cli/keybindings.
- **Cost display.** The setting `amp.showCosts` (default `true`) shows the cost of each thread in the CLI. Source: https://ampcode.com/docs/markdown/cli/settings.
- **Unverified, from published screenshots that the pages do not describe in text:** the prompt editor sits at the bottom of the screen inside a thin border. A status area near the editor shows the current agent mode or model and the share of the context window in use. Tool calls appear in the transcript as one-line summaries with a status glyph (for example a check mark for success), and the summary expands into the full output. The palette is mostly greys with a small number of accent colours. A small animated indicator shows that the agent is working.

### Interaction techniques

All key bindings below come from https://ampcode.com/docs/markdown/cli/keybindings.

- **Command palette as the main entry point.** Ctrl+O (or Alt+O) opens the palette. Amp replaced its slash-command menu with this palette because the palette "allows you to run commands without editing your prompt" and "is accessible at all times". Typing `/` still opens the palette, so old habits keep working. Source: https://ampcode.com/news/command-palette (28 October 2025). Palette commands have names with a namespace prefix, such as `prompt: paste image from clipboard` and `ide connect`.
- **Pickers with their own keys.** Ctrl+S opens the model selector. Ctrl+R opens the prompt history. `@` opens a file mention picker.
- **Sidebar on demand.** Ctrl+\ shows a sidebar with the threads in the current directory. Source: https://ampcode.com/news/agents-everywhere (4 June 2026).
- **Two-key chords for destructive actions.** Ctrl+C followed by Ctrl+N archives the thread and starts a new one. Ctrl+C then Ctrl+E archives and quits. Ctrl+C twice quits. Esc twice interrupts the agent. The first key of each pair is harmless, so a single stray key press does nothing destructive.
- **Message queue and steering.** Enter while the agent works sends the message to steer the agent after the current step. Up and Down move to queued or earlier messages so the user can edit them. Source: https://ampcode.com/news/neo.
- **Editor escape hatch.** Ctrl+G opens the current prompt in `$EDITOR`.
- **Newlines.** Shift+Enter inserts a newline in terminals that report modified Enter keys (Ghostty, WezTerm, Kitty, iTerm2, tmux with `extended-keys`). Ctrl+J and a backslash before Return work in every terminal.
- **Images.** Ctrl+V pastes an image from the clipboard. Dragging an image file onto the terminal attaches it.
- **Mouse.** The TUI supports "real mouse interactions with the transcript". Selecting text copies the selection by default (`amp.terminal.copyOnSelect`). Shift-drag gives the terminal's own selection. Sources: https://ampcode.com/news/look-ma-no-flicker and https://ampcode.com/docs/markdown/cli/settings.
- **Key map discovery.** `amp config keymap` prints the full key map. The setting `amp.keymap` changes bindings.
- **Notifications.** Amp plays a sound when the agent finishes or waits for input (`amp.notifications.enabled`). Over SSH it sends the terminal bell instead.

### Sketch (unverified layout, based on the behaviour described above)

```
 Thread: fix flaky pipeline test                                    $0.42
 ───────────────────────────────────────────────────────────────────────
  > Why does the pipeline test fail on CI only?

  ✓ Read   spindle/engine/run.go
  ✓ Grep   "timeout" in spindle/            12 matches
  ▸ Thinking                                      (alt+t to expand)

  The test depends on the wall clock. CI runners are slower, so the
  2-second timeout expires before the job finishes.

 ╭─────────────────────────────────────────────────────────────────────╮
 │ Make the timeout configurable and use a fake clock in the test▌     │
 ╰─────────────────────────────────────────────────────────────────────╯
  smart · 38% of context                         ctrl+o commands  esc esc stop
```

---

## 2. Charm: Bubble Tea, Lip Gloss, Bubbles, Huh

### What they are

Charm is a company that publishes Go libraries and programs for terminal interfaces. **Bubble Tea** is the application framework: it runs a loop of messages, state updates, and full-frame redraws, after the Elm architecture. **Lip Gloss** styles and lays out text blocks, with an API similar to CSS. **Bubbles** is a set of ready-made components for Bubble Tea. **Huh** builds forms and prompts from those components. Sources: the README of each repository.

### Bubble Tea: what the framework gives every Charm program

Source: `bubbletea/tea.go` and `bubbletea/screen.go`.

- **A declarative frame.** A program returns a `tea.View` for each frame. The view has fields for `Content`, `AltScreen`, `MouseMode` (`MouseModeCellMotion` reports clicks and drags; `MouseModeAllMotion` also reports hover), `Cursor` (position, shape, blink), `WindowTitle`, `BackgroundColor`, `ForegroundColor`, `ProgressBar` (the terminal's own progress indicator, shown in the tab or taskbar by terminals that support it), `ReportFocus`, and `KeyboardEnhancements`.
- **Resize.** The framework sends a `WindowSizeMsg` with `Width` and `Height` at start and after each resize. Charm programs store the size and recompute every block width from it. No Charm program has a fixed layout.
- **Light or dark detection.** `tea.RequestBackgroundColor` asks the terminal for its background colour. The answer arrives as a `BackgroundColorMsg` with an `IsDark()` method. Charm programs build their styles after this answer. Source: `lipgloss/README.md`, section "Adaptive Colors".
- **Focus events.** With `ReportFocus`, the program receives `FocusMsg` and `BlurMsg` when the terminal window gains or loses focus. Crush uses this to send desktop notifications only when the user looks elsewhere.
- **Keyboard enhancements.** The framework can ask the terminal for the Kitty keyboard protocol, so that keys such as Shift+Enter are distinct from Enter.

### Lip Gloss: style primitives

Source: `lipgloss/README.md` and `lipgloss/borders.go`.

**Colour.**
- Lip Gloss accepts ANSI 16 colours (`lipgloss.Color("5")`), ANSI 256 colours (`lipgloss.Color("212")`), and true colour (`lipgloss.Color("#04B575")`). It also has named constants such as `lipgloss.BrightMagenta`.
- Lip Gloss downsamples colours automatically to the best profile that the terminal supports. In a log file without colour support, it removes colour.
- `lipgloss.LightDark(isDark)` returns a function that picks one of two colours. A style then uses `lightDark(lipgloss.Color("#f1f1f1"), lipgloss.Color("#333333"))`. Version 1 called this `AdaptiveColor{Light, Dark}`, which still exists in the `compat` package.
- `lipgloss.Complete(profile)` picks one of three explicit colours, one for each colour profile (16, 256, true colour). Designers use it when the automatic downsample gives a poor result.
- Colour utilities: `Darken`, `Lighten`, `Complementary`, `Alpha`.
- Gradients: `Blend1D(n, colors...)` returns `n` colours along a line. `Blend2D(width, height, angle, colors...)` returns a grid of colours at an angle. Charm uses these for gradient titles, logos, and progress bars.

**Text attributes.** `Bold`, `Italic`, `Faint`, `Blink`, `Strikethrough`, `Underline`, `Reverse`. Underline has styles: single, double, curly, dotted, and dashed, and it can have its own colour (`UnderlineColor`). Terminals that do not support styled underlines show a plain underline. `Hyperlink(url)` makes clickable links (OSC 8) in terminals that support them.

**Box model.** The box model is like CSS.
- `Padding(...)` and `Margin(...)` take one, two, three, or four values in CSS order: top, right, bottom, left. Each side also has its own method, such as `PaddingLeft(2)`.
- `PaddingChar('·')` and `MarginChar('░')` fill padding and margin with a visible character instead of spaces.
- `Width`, `Height`, `MaxWidth`, `MaxHeight`, and `Align(lipgloss.Left | Center | Right)` control size and alignment.
- `Background` fills padding as well as text, so a padded block with a background looks like a solid panel without a border.

**Borders.** Each border function returns a set of characters. The table shows the corner and edge characters.

| Function | Look | Note |
|---|---|---|
| `NormalBorder()` | `┌─┐ │ └─┘` | Square corners, thin lines. |
| `RoundedBorder()` | `╭─╮ │ ╰─╯` | The most common border in Charm programs. |
| `ThickBorder()` | `┏━┓ ┃ ┗━┛` | Heavy lines. |
| `DoubleBorder()` | `╔═╗ ║ ╚═╝` | Two thin strokes. |
| `BlockBorder()` | `█` on every side | Solid frame. |
| `OuterHalfBlockBorder()` | top `▀`, bottom `▄`, left `▌`, corners `▛ ▙` | Half-block frame outside the content. |
| `InnerHalfBlockBorder()` | top `▄`, bottom `▀`, left `▐`, corners `▗ ▝` | Half-block frame that hugs the content. |
| `HiddenBorder()` | spaces | Keeps the layout size of a border without showing it. Used to swap a visible border on and off without layout shift. |
| `MarkdownBorder()`, `ASCIIBorder()` | `|`, `-`, `+` | For plain output. |

- Each side of a border is separately switchable: `Border(lipgloss.ThickBorder(), true, false)` draws only the top and bottom. A frequent Charm pattern is a **left border only**, which draws a coloured vertical bar beside a selected item.
- `BorderForeground` and `BorderBackground` colour the border. `BorderForegroundBlend(colorA, colorB)` draws the border as a gradient around the box.
- A custom `lipgloss.Border{Left: "┃"}` defines any characters.

**Layout.** `JoinHorizontal(position, blocks...)` and `JoinVertical(position, blocks...)` place blocks side by side or one above another. `Place(width, height, hPos, vPos, block)` centres a block in an area. `Width(block)`, `Height(block)`, and `Size(block)` measure a rendered block. A compositor places layers at x, y, and z positions, which is how overlays and dialogs sit over other content.

**Sub-packages.** `table` draws tables with a style function per row and column. `list` draws nested lists with enumerators (`Bullet`, `Dash`, `Arabic`, `Roman`, `Alphabet`, `Asterisk`). `tree` draws trees with branch lines.

### Bubbles: components and their default look

Source: the `bubbles` repository. Colours are given as light value then dark value where the component adapts.

| Component | Default look | Default keys |
|---|---|---|
| **spinner** | Frame sets: `Line` (`| / - \`), `Dot` (`⣾ ⣽ ⣻ ⢿ ⡿ ⣟ ⣯ ⣷`), `MiniDot` (`⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏`), `Jump`, `Pulse` (`█ ▓ ▒ ░`), `Points` (`∙∙∙ ●∙∙ ∙●∙ ∙∙●`), `Meter`, `Hamburger` (`☱ ☲ ☴`), `Ellipsis`, and emoji sets `Globe`, `Moon`, `Monkey`. Most run at 10 frames per second. | None. |
| **textinput** | Prompt `> ` in colour 7. Placeholder in colour 240 (grey). Blinking block cursor. When blurred, the text turns grey (245 / 7). Supports a password echo mode and inline suggestions in grey. | Standard line-editing keys (Ctrl+A, Ctrl+E, Ctrl+W, and so on). |
| **textarea** | Prompt is the thick left border glyph `┃ `. Line numbers are on by default (249 / 7). The cursor line has a background (255 / 0). Default size is 40 by 6 cells. | Multi-line editing. |
| **list** | A title in a filled label (text colour 230 on background 62, a cream text on violet), with one cell of horizontal padding. Each item has a title line and a grey description line, indented 2 cells. The selected item has a **left border `│`** in pink-violet (`#F793FF` / `#AD58B4`) and title text in `#EE6FF8`. A status line under the title says, for example, `12 items`. Pagination shows dots `•` (active brighter, inactive very dim). A short help line sits at the bottom. Empty list text is `No items.`; an empty filter result says `Nothing matched`. Matched characters in a filter result are underlined. | `↑/k`, `↓/j`, `←/h/pgup` and `→/l/pgdn` for pages, `g/home`, `G/end`, `/` to filter, `esc` to clear, `enter` to apply, `?` for more help, `q` to quit. |
| **table** | Header bold with one cell of padding. Cells with one cell of padding. The selected row is bold in colour 212 (pink). No borders by default. | Up and down keys, page keys. |
| **viewport** | A scrollable region with no decoration. It supports soft wrap or horizontal scroll, mouse wheel scrolling, a left gutter (for example line numbers) that stays fixed during horizontal scroll, and highlight ranges for search results. | `↑/k`, `↓/j`, page and half-page keys. |
| **paginator** | Either `3/10` (`Arabic` type) or dots (`Dots` type) with `•` for the current page and `○` for others. | Left and right keys. |
| **help** | Short mode: one line of `key description` pairs separated by ` • `. Full mode: columns of pairs separated by four spaces. Keys are grey (`#909090` / `#626262`). Descriptions are a lighter or darker grey (`#B2B2B2` / `#4A4A4A`). Separators are very faint. Truncates with `…` if the line is too wide. | Usually `?` toggles short and full mode. |
| **key** | Not visual. A `key.Binding` holds the keys (`WithKeys("k", "up")`) and the help text (`WithHelp("↑/k", "move up")`). A binding can be disabled, which hides it from help. The **help** component reads bindings to build its line, so the visible hints always match the active keys. | Not applicable. |
| **progress** | Filled part in half blocks `▌` (or full blocks `█`), empty part in `░`. Default fill colour is `#7571F9` (violet), empty colour `#606060`. Optional gradient fill. Animated with a spring, so the bar eases to new values. | None. |
| **filepicker, timer, stopwatch, tree, cursor** | Further components for file selection, countdowns, elapsed time, trees, and cursor blink. | Varied. |

### Huh: forms

Source: `huh/theme.go` and `huh/README.md`.

- Field types are `Input` (one line), `Text` (several lines), `Select`, `MultiSelect`, `Confirm`, `Note`, and `FilePicker`. Fields go into groups, and groups go into a form. Each group is one page of the form.
- **Focus is a left bar.** The focused field has a **thick left border** (`┃`) and one cell of left padding. Blurred fields swap the border for `HiddenBorder()`, so the layout does not move when focus changes.
- **The Charm theme** (`ThemeCharm`) uses indigo (`#5A56E0` / `#7571F9`) bold for titles, fuchsia (`#F780E2`) for the selector `> ` and for the focused button background, green (`#02BA84` / `#02BF87`) for selected options with a `✓ ` prefix, and red (`#FF4672` / `#ED567A`) for an error marker ` *` and the error message. Unselected options in a multi-select have a `• ` prefix.
- Select fields can scroll inline with `←` and `→` indicators. Buttons in a confirm field have padding and a solid background. The focused button is cream on fuchsia; the other button is grey on dark grey.
- Other themes: `ThemeBase` (16-colour only), `ThemeDracula`, `ThemeBase16`, `ThemeCatppuccin`.
- Layouts: `LayoutColumns(n)` and `LayoutGrid(rows, columns)` place groups side by side.
- An accessible mode replaces the TUI with plain line prompts for screen readers.
- A help line at the bottom comes from the Bubbles **help** component.

### Sketch of a typical Bubbles list (default styles)

```
   Repositories                    ← cream on violet label
  
  12 items
  
│ tangled.org/core                  ← left bar and pink text: selected
│ The core forge services
  spindle
  CI runner for Tangled
  knot
  Git server daemon
  
  •••○○
  
  ↑/k up • ↓/j down • / filter • q quit • ? more
```

---

## 3. Charm's own programs

### 3.1 Soft Serve (git server with a TUI over SSH)

#### What it is

Soft Serve is a self-hosted git server. Users browse its repositories in a TUI over SSH (`ssh git.charm.sh`), and push and clone over SSH, HTTP, or the git protocol. `soft browse` opens the same TUI on a local repository. Soft Serve is the closest existing product to a Tangled terminal client. Source: `soft-serve/README.md`.

#### Screens

The TUI has two pages. Sources: `soft-serve/pkg/ssh/ui.go` and `soft-serve/pkg/ui/`.

1. **Selection page.** A header shows the server name as a bold label: text colour 229 (light yellow) on background 57 (violet), with one cell of padding. Below the header are two tabs, `Repositories` and `About`. The Repositories tab lists repositories. Each item is three lines high: the repository name in bold with the time of the last update aligned right, the description in grey (243), and the clone command (`git clone ssh://...`) in colour 132. The selected item has a **left bar `┃`** in colour 176 and pink (212) title and date. Pressing `c` copies the clone command over OSC 52, and the command line changes to `(copied to clipboard)` for a moment. The About tab shows the server's README with a scroll indicator `☰ 42%` aligned right.
2. **Repository page.** A header shows the repository name in bold pink (212), the description in grey below it, and the clone command aligned to the right in colour 168. A thin bottom border in colour 236 separates the header from the body. Under the header is a tab row: `Readme │ Files │ Commits │ Branches │ Tags` (and `Stash` for local repositories). The active tab is underlined in colour 36 (teal). Tabs are separated by `│` in colour 238.
   - **Readme tab:** the README rendered as Markdown with Glamour (Charm's Markdown renderer), in a viewport.
   - **Files tab:** a file tree. Each row shows the file mode (for example `-rw-r--r--`) in grey, the size, and the name. Directories are blue (39). The selected row is bold and salmon (210). Enter opens a file with syntax highlighting; line numbers are grey (239) with a dark bar (236). A blame view shows the commit hash in yellow (185), the author faint, and the message.
   - **Commits tab:** each commit is two lines. The first line has the commit title (colour 105) and the short hash aligned right (colour 185). The second line says `alice authored and bob committed on Jan 02` with names emphasised. The selected commit has a left bar `┃` in colour 167 and salmon title. Enter shows the commit: hash bold yellow, author, date, message, then the diff with added and removed line counts in bold green (42) and bold red (203).
   - **Branches and Tags tabs:** rows with a `> ` selector, the name, a faint description, and the hash in bold yellow. Tags are blue (39).
3. **Status bar.** A one-line status bar sits at the bottom of the repository page. It is a row of solid segments with one cell of padding each: a key segment (bold, 228 on 206 pink) with the repository name, a value segment (243 on 235, fills the remaining width), an info segment (230 on 212) with position such as `p. 2/7` or `# 3/40` or `☰ 42%`, a branch segment (230 on 62 violet) with the current branch, and a help segment `? Help` (243 on 237).
4. **Loading, empty, and error states.** Loading shows a `Dot` spinner in colour 205, indented 2 cells, with text such as `loading commit`. An empty repository shows a "Quick Start" Markdown page with the commands to push a first commit. Missing content shows grey text (242). Errors show a bold label `Bummer` (230 on 204) followed by the message.

#### Interaction

- Keys: `↑/k`, `↓/j`, `←/h`, `→/l`, `g/home`, `G/end`, `pgup/b`, `pgdn/f`, `enter` to select, `tab` and `shift+tab` to change tab, `esc` to go back, `c` to copy, `?` for full help, `q` to quit. Source: `soft-serve/pkg/ui/keymap/keymap.go`.
- Help appears as a short line at the bottom (`?` expands it to a full multi-column view), in grey keys (241) and darker descriptions (239), separated by ` • ` in 237.
- Mouse: the program enables cell-motion mouse reporting. It uses the `bubblezone` library to mark clickable regions (list items, the clone URL, the help segment), so a click on these regions works.
- Filtering: `/` filters the repository list. While the filter is active, the tabs hide to give the list more space.
- The whole application has a margin of 1 row and 2 columns.

#### Sketch (repository page, Commits tab)

```
  soft-serve                                   git clone ssh://git.charm.sh/soft-serve
  A tasty, self-hostable Git server for the command line
  ──────────────────────────────────────────────────────────────────────────────────
  Readme │ Files │ Commits │ Branches │ Tags
           ‾‾‾‾‾  (underlined teal)

  ┃ fix(ssh): close session on context cancel                               a1b2c3d
  ┃ alice authored and bob committed on Nov 21
    feat(ui): add stash tab                                                 9f8e7d6
    carol committed on Nov 19
    chore: bump deps                                                        4c5d6e7
    dependabot committed on Nov 18

  ▐ soft-serve ▌▐ fix(ssh): close session on context cancel        ▌▐ p. 1/12 ▌▐ main ▌▐ ? Help ▌
     (pink)          (dark grey, fills width)                        (pink)   (violet) (grey)
```

### 3.2 Crush (Charm's AI coding agent)

#### What it is

Crush is Charm's AI coding agent in the terminal, built with Bubble Tea, Lip Gloss, and Bubbles. Source: https://github.com/charmbracelet/crush.

#### Visual techniques

Sources: `crush/internal/ui/styles/styles.go`, `crush/internal/ui/styles/quickstyle.go`, `crush/internal/ui/anim/anim.go`, `crush/internal/ui/logo/logo.go`.

- **Logo.** A wordmark "Charm™ CRUSH" drawn with custom letterforms, stretched at random, and followed by a field of diagonal lines `╱` filled with a colour gradient.
- **Glyph vocabulary.** Tool status uses `●` (pending), `✓` (success), and `×` (error). Other glyphs are `◇` for the model, `◆` for credits, `→` for arrows and the to-do item in progress, `•` for a pending to-do, `◉` and `○` for radio buttons, `⋯` for a spinner, and `⟳` for loading. The git branch icon is a Powerline/Nerd Font glyph (U+E0A0) that appears only with Nerd Fonts.
- **Two border weights.** `│` is the thin border and `▌` is the thick border. `─` is the section separator.
- **Prompt editor.** The normal prompt prefix is a bold green `  > ` with `::: ` on continuation lines. Each mode has a badge with a solid background: ` ⏸ ` for plan mode, ` ! ` for "yolo" mode (all tools approved), ` ? ` for a question. When the editor loses focus, the badges turn grey.
- **Rounded dialogs.** Dialogs have a rounded border in the primary colour, and their lists have a scrollbar with a thumb in the secondary colour and a track in the separator colour.
- **Animated "thinking" label.** While the agent works, a label shows a row of characters that cycle through random characters (`0-9 a-f A-F ~!@#$£€%^&*()+=_`), coloured with a gradient, at 20 frames per second. The characters settle one by one, followed by an animated ellipsis.
- **Themes.** Built-in themes include Charmtone Pantera (default), Gruvbox Dark, Keanu, Rosé Pine, Rosé Pine Moon, Rosé Pine Dawn, and KITT. Source: https://github.com/charmbracelet/crush (README).

#### Interaction

Source: https://github.com/charmbracelet/crush (README).

- `ctrl+p` opens the command palette. `ctrl+l` opens the model picker.
- The Themes entry in the palette shows a live preview of each theme as the selection moves. `enter` confirms and `esc` reverts. `ctrl+e` edits a theme with live preview.
- Crush asks for permission before each tool call, in a dialog. Settings can pre-approve tools.
- Desktop notifications fire only when the terminal is not focused.
- Several sessions per project; the session picker shows if a session is busy.

#### Sketch

```
 Charm™ CRUSH ╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱╱  ◇ model-name   ~/code/core
 ─────────────────────────────────────────────────────────────────────────────

  ✓ View  web/src/routes/+page.svelte
  ✓ Edit  web/src/routes/+page.svelte   +4 −1
  ● Bash  pnpm test                       (pending)

  a8F~#2c... Thinking                     ← cycling gradient characters

 ──────────────────────────────────────────────────────────────────────────
   > Fix the failing test in the timeline route▌
 ::: 
  ctrl+p commands • ctrl+l models • esc cancel
```

### 3.3 Glow (Markdown reader)

#### What it is

Glow renders Markdown in the terminal. With no arguments it opens a TUI that lists the Markdown files in the current directory or git repository, and a pager to read them. Source: https://github.com/charmbracelet/glow (README).

#### Visual and interaction techniques

Sources: `glow/ui/styles.go`, `glow/ui/stash.go`, `glow/ui/stashitem.go`, `glow/ui/pager.go`.

- **Logo label.** A bold ` Glow ` label in yellow-green `#ECFD65` on fuchsia, at the top left of the list.
- **List items.** Each document is two lines: an icon and the title, then the date. The selected item has a vertical line gutter in dull fuchsia, and its title in fuchsia. Filter matches are underlined. Section headers are separated by ` • ` and ` │ ` in dark grey.
- **Pager status bar.** A one-line bar at the bottom: the Glow label, the file name note (`#656565` / `#7D7D7D` on `#E6E6E6` / `#242424`), the scroll percentage, and ` ? Help `. When a status message appears (for example after a copy), the bar turns green.
- **Loading and empty states.** Loading uses the `Line` spinner with `Loading document...`. An empty filter result says `Nothing found.` in grey.
- **Styles.** `-s dark`, `-s light`, or a JSON style file. Without `-s`, Glow detects the background (`auto`). In non-terminal output, Glow uses the `notty` style. Line numbers are optional (`showLineNumbers`).
- **Keys.** The pager keys follow `less`. `?` lists the keys. `/` filters the list. `e` opens the file in `$EDITOR` (`glow/ui/stash.go`, `glow/ui/pager.go`, `glow/ui/editor.go`).

#### Sketch

```
  Glow                                    ← yellow-green on fuchsia

  3 documents • local

 │ ▪ README.md                            ← fuchsia gutter and title: selected
 │   2 days ago
   ▪ CONTRIBUTING.md
     3 weeks ago
   ▪ docs/spindle.md
     2 months ago

  • ○

  enter open • / find • ? help • q quit
```

### 3.4 Gum (shell-script components)

#### What it is

Gum exposes Bubbles and Lip Gloss as shell commands, so that a shell script can show a styled prompt, list, or spinner. Source: https://github.com/charmbracelet/gum (README).

#### Techniques

- Commands: `choose` (pick from a list, with `--limit` or `--no-limit`), `filter` (fuzzy filter; `tab` or `ctrl+space` selects, `enter` confirms), `input` (one line, `--password`, `--placeholder`), `write` (several lines, `ctrl+d` to finish), `confirm` (yes or no, exit code 0 or 1), `file`, `pager` (viewport with line numbers), `spin` (spinner while a command runs, `--spinner`, `--title`), `style` (borders, padding, margin, colour), `join` (join blocks horizontally or vertically), `table`, `format` (Markdown, code, emoji), `log` (levelled log lines).
- Styling flags follow Lip Gloss: `--foreground 212`, `--border double`, `--border-foreground`, `--padding "1 2"`, `--margin`, `--align`, `--width`.
- Spinner names are the Bubbles sets: line, dot, minidot, jump, pulse, points, globe, moon, monkey, meter, hamburger.

#### Sketch (`gum style --border double --padding "1 2" --border-foreground 212`)

```
╔════════════════════════════╗
║                            ║
║  Pull request #42 merged   ║
║                            ║
╚════════════════════════════╝
```

---

## 4. btop (resource monitor)

### What it is

btop is a terminal resource monitor written in C++. It shows the processor, memory, disks, network, and processes in boxes on one screen. Source: `btop-src/README.md`.

### Visual techniques

Sources: `btop-src/src/btop_draw.cpp`, `btop-src/src/btop_theme.cpp`, and the captures in the research directory.

- **Boxes with titles set into the border line.** Each box has a rounded border (`╭ ╮ ╰ ╯`, setting `rounded_corners`, on by default). The title sits in the top border between the glyphs `┐` and `┌`, for example `╭─┐¹cpu┌──...`. The reversed corners make the title look like a tab cut into the line. Titles in the bottom border use `┘` and `└`.
- **Numbered titles.** The box title starts with a superscript digit: `¹cpu`, `²mem`, `³net`, `⁴proc`. The digit is the key that shows or hides the box. The digit has the highlight colour (`hi_fg`, `#b54040` in the default theme); the title text is near-white (`#eeeeee`), and both are bold.
- **Buttons in the border.** Further controls sit in the border line as small tabs of the same form: `┐menu┌`, `┐preset *┌`, `┐- 2000ms +┌`, `┐filter┌`, `┐per-core┌`, `┐reverse┌`, `┐tree┌`, `┐← cpu lazy →┌`, `┐←b enp7s0 n→┌`. In each button, the letter that is the shortcut key has the highlight colour, for example the `m` of `menu` and the `p` of `preset`. The bottom border of the process box carries the actions for the selected process: `┘↑ select ↓└┘info ↵└┘terminate└┘kill└┘signals└┘Nice└` and the count `┘0/476└`. A clock is centred in the top border of the processor box.
- **Divider lines with inline labels.** Inside the memory box, horizontal dividers carry labels and values: `├─Used:──────────7.36─GiB─┤`. The divider is the label row, so no row is wasted.
- **Nested boxes.** The processor box contains a smaller rounded box with the per-core values, titled with the processor model (`╭─┐Ryzen 5 3600┌───...┐3.9 GHz┌╮`). The network box contains small boxes titled `download` and `upload`.
- **Colour roles.** Each box has its own border colour in the default theme: processor `#556d59` (grey-green), memory `#6c6c4b` (olive), network `#5c588d` (grey-violet), processes `#805252` (grey-red). Divider lines are `#303030`. Main text is `#cccccc` on black. Inactive text is `#404040`. Graph labels are `#606060`. The selected process row has background `#6a2f2f` and text `#eeeeee`. The dim, desaturated borders keep the bright graph colours in front.
- **Gradients.** Every metric has a three-stop gradient (start, middle, end), expanded to 101 steps and indexed by percentage. Processor load goes from green `#77ca9b` through yellow `#cbc06c` to red `#dc4c4c`. Temperature goes from blue `#4897d4` to pink `#ff40b6`. Download goes from dark to light violet, upload from dark to light magenta. Each bar cell and graph column takes the colour of its value, so the colour itself shows the level.
- **Graphs.** Graphs use one of three symbol sets (setting `graph_symbol`, default `braille`):
  - Braille, for example `⣀⣠⣤⣴⣶⣾⣿`: two samples per cell, four levels each.
  - Block, with quarter blocks such as `▗ ▄ ▟ █`.
  - TTY, with shade characters `░ ▒ █`, for terminals without Unicode.
  Graphs grow upward, or downward for upload (the down set mirrors the up set, for example `⠈ ⠉ ⠙ ⠛`). The processor graph fills the left half of the processor box. Each core has a 10-cell Braille history graph and a percentage. The network graph auto-scales and labels its top and bottom (`10K`).
- **Meters.** Bars of `■` show levels such as `CPU ■■■■■■■■ 18%`. Lit squares take gradient colours; unlit squares use `meter_bg` (`#404040`).
- **Scroll indication.** The process list shows `↑` and `↓` at the right edge of the header and the last row, and a `█` thumb in the right column.
- **Themes.** btop ships 49 theme files (for example `dracula`, `nord`, `gruvbox_dark`, `tokyo-night`, `solarized_light`, `flexoki-light`). A theme sets about 50 named roles such as `main_bg`, `hi_fg`, `selected_bg`, `cpu_box`, `div_line`, and the start, middle, and end colours of each gradient. The setting `theme_background` can turn the background off so the terminal's own background shows. A built-in "TTY" theme uses only the 16 ANSI colours.
- **Presets.** A preset is a saved layout: which boxes are visible, where, and with which graph symbols. The default presets are `cpu:1:default,proc:0:default`, `cpu:0:default,mem:0:default,net:0:default`, and `cpu:0:block,net:0:tty`. `p` cycles presets; the title button shows `preset *` or the preset number.

### Interaction techniques

Sources: `btop-help.txt` capture, `btop-src/README.md`.

- **Main menu.** `m` or `Esc` opens a menu drawn over the running screen: the btop logo in large block letters with the version, and three choices `OPTIONS`, `HELP`, `QUIT` drawn in a small box-drawing font. The README calls this "a game inspired menu system". Up and down select a choice.
- **Help overlay.** `F1`, `?`, or `h` opens a rounded box titled `help`, drawn over the centre of the screen. It has two columns, `Key:` and `Description:`, with keys centred in their column, and pages: the bottom border shows `┘↑ page 1/2 ↓└`.
- **Options menu.** `F2` or `o` opens a box with tabs in its top row (`[general]  2cpu  3gpu  4mem  5net  6proc`); `tab` moves between tabs. The box has two columns: on the left, each setting has its name and its value between arrows (`←   Default   →`); on the right, a description of the selected setting. Changes apply at once, so a theme change previews live.
- **Keys.** `1` to `5` toggle boxes. `p` and `Shift+P` cycle presets. `+` and `-` change the update interval. Up, Down, Page Up, Page Down, Home, and End move in the process list. Left and Right change the sort column. `Enter` shows details of the selected process. `Space` folds a process tree node. `f` or `/` starts a filter; the filter text appears in the title button. `t`, `k`, and `s` terminate, kill, or send a signal, with a confirmation box (`btop-src/src/btop_input.cpp`). `b` and `n` change network device. Optional Vim keys (`h j k l g G`) through the `vim_keys` setting.
- **Mouse.** "all buttons with a highlighted key are clickable and mouse scrolling works in process list and menu boxes" (README). A click on a process row selects it.
- **Resize.** btop recalculates every box size on resize. If the terminal is too small for the current boxes, btop shows the message "Terminal size too small" with the needed size (`btop-src/src/btop.cpp`; the message was not captured in this research).

### Sketch (120 by 36, condensed, from the capture)

```
╭─┐¹cpu┌──┐menu┌┐preset *┌───────────────┐16:28:06┌────────────┐BAT▼ 100% ■■■■■■■■■■┌─┐- 2000ms +┌─╮
│                              ⢀  ╭─┐Ryzen 5 3600┌────────────────────────────────┐3.9 GHz┌╮│
│                             ⢠⣿  │CPU ■■■■■■■■■■■■■■■■■■■■■■■■■■■■■  18% ⣀⣀⣀⣀⣀  30°C││
│                            ⣠⣿⣿  │C0  ⣀⣀⣀⣀⣀⣀⣀⣀⢀⣄  27%  30°C│C6  ⣀⣀⣀⣀⣀⣀⣀⣀⢀⣧  36%  30°C││
├──────────total─▲▼─gpu-totals───┤C1  ⣀⣀⣀⣀⣀⣀⣀⣀⢀⢠  31%  30°C│C7  ⣀⣀⣀⣀⣀⣀⣀⣀⢀⣇  27%  30°C││
│ up 10d 02:23                    ╰────────────────────────────────────────────────────╯│
╰───────────────────────────────────────────────────────────────────────────────────────╯
╭─┐²mem┌──────────┬─┐disks┌─────┐io┌─╮╭─┐⁴proc┌┐filter┌──┐per-core┌┐reverse┌┐tree┌┐← cpu lazy →┌─╮
│ Total:  15.5 GiB├─root──────237─GiB┤│    Pid: Program:  Command:         User:   MemB   Cpu% ↑│
├─Used:───7.36─GiB┤ Used: 73% ■■■■■  ││ 1252437 git       git fetch        user    23M ⣀⣀⢀ 4.8 █│
│           ⢠⣤ 47%├─swap─────23.9─GiB┤│ 1091260 firefox   firefox          user   1.0G ⣀⣀⢀ 2.3  │
├─Free:───1.20─GiB┤ Used:  7% ■■■■■  ││ 1089673 labwc     labwc            user   150M ⣀⣀⢀ 0.4  │
╰─────────────────┴──────────────────╯│ 1090201 pipewire  pipewire         user    21M ⣀⣀⣀ 0.0 ↓│
╭─┐³net┌────┐sync┌┐auto┌┐zero┌┐←b enp7s0 n→┌╮│                                                  │
│10K        ⢸╭─┐download┌─────────╮│        │                                                  │
│           ⢸│▼ 43.3 MiB/s        ││        │                                                  │
│10K        ⢸╰─┘upload└───────────╯│        │                                                  │
╰──────────────────────────────────╯╰┘↑ select ↓└┘info ↵└┘terminate└┘kill└┘signals└┘Nice└──┘0/476└╯
```

---

## 5. Techniques a forge client could reuse

Each item names the reference where the technique comes from.

**Layout and framing**

1. **Titles and controls set into the border line.** Put the panel name in the top border (`╭─┐ issues ┌───╮`) and put panel-level controls (filter, sort, state) beside it as small tabs. Put the actions for the selected row in the bottom border (`┘ enter open └┘ c comment └┘ m merge └`). This saves rows and ties each control to its panel. From **btop**.
2. **Numbered panel titles.** Prefix each panel title with the key that focuses it (`¹repos`, `²issues`, `³pulls`, `⁴pipelines`). The key hint then needs no separate help line. From **btop**.
3. **Highlighted shortcut letter inside a label.** Colour the letter that is the shortcut (the `m` in `menu`), and make the label clickable. From **btop**.
4. **Divider lines that carry labels and values.** Use `├─Open:────────12─┤` as a section divider inside a sidebar, for repository statistics. From **btop**.
5. **Repository header with the clone command aligned right**, and a thin rule under the header. From **Soft Serve**.
6. **Tab row for repository sections** (`Readme │ Files │ Commits │ Branches │ Tags`) with the active tab underlined in an accent colour. A forge adds `Issues │ Pulls │ Pipelines`. From **Soft Serve**.
7. **Segmented status bar.** One line of solid colour segments: context (repository), current item (fills the width), position (`p. 2/7`), branch, and `? Help`. From **Soft Serve** and **Glow**.
8. **Panels without borders.** Use a background colour and padding instead of a border for secondary panels, so the screen has fewer lines. From **Lip Gloss** (background fills padding).
9. **Hidden border on blurred panels.** Swap a visible border for a border of spaces when a panel loses focus, so the layout does not move. From **Huh** and **Lip Gloss** (`HiddenBorder`).
10. **Overlays drawn over the running screen** for help, menus, and confirmations, with a rounded border and a title in the border. From **btop**, **Crush**, and **Amp**.

**Focus, selection, and state**

11. **Left bar for the selected list item.** A coloured `┃` or `│` to the left of the selected item, with the title in the accent colour, and no reversed background. From **Bubbles list**, **Soft Serve**, **Glow**, and **Huh**.
12. **Two-line list items.** Title with a right-aligned secondary value (hash, date, or count), and a grey second line with metadata (`alice opened on Nov 21`). From **Soft Serve** commits and repositories.
13. **Status glyph vocabulary.** `●` pending, `✓` success, `×` failure, `→` in progress, `•` queued, `◇` model or entity. A forge can use the same set for pipeline and check states. From **Crush**.
14. **Mode badges in the prompt.** A short label on a solid background before the input (` ⏸ ` plan, ` ! ` all approved), which turns grey when the input loses focus. A forge can use badges for draft, review, or merge modes. From **Crush**.
15. **Copy confirmation in place.** Replace the copied text with `(copied to clipboard)` for a moment, and copy over SSH with OSC 52. From **Soft Serve**.
16. **Filter match underline.** Underline the matched characters in each result. From **Bubbles list**, **Soft Serve**, and **Glow**.
17. **Hide chrome while filtering.** Hide tabs while the filter input is active, to give the results more rows. From **Soft Serve**.

**Colour**

18. **Adaptive light and dark colours.** Ask the terminal for its background colour at start and choose each colour from a light and dark pair. From **Lip Gloss** and **Bubble Tea**.
19. **Explicit colours per profile.** Specify a 16-colour, 256-colour, and true-colour value for key roles when automatic downsampling gives poor results. From **Lip Gloss** (`Complete`).
20. **Dim, desaturated borders with one colour per panel**, so content colour stands in front of the frame. From **btop**.
21. **Value-mapped gradients.** Colour a bar or graph cell by its value (green to yellow to red). A forge can colour pipeline duration or diff size this way. From **btop**.
22. **One tuned palette instead of user themes**, for legibility and brand recognition, or the opposite choice: many themes with a live preview while the selection moves. From **Amp** (one palette) and **Crush** and **btop** (themes with live preview).

**Data display**

23. **Braille sparklines** for activity over time: commits per week, pipeline durations, or contribution history, two samples per cell. From **btop**.
24. **Square meters** (`■■■■■□□□`) for ratios such as checks passed or review approvals. From **btop**.
25. **Diff statistics in bold green and red** (`+12 −3`). From **Soft Serve** and **Crush**.
26. **Markdown rendered in the terminal** for READMEs, issue bodies, and comments, with a dark and light style and a plain style for non-terminal output. From **Glow** and **Soft Serve** (Glamour).
27. **Collapsed detail blocks** that expand on a key (logs, long comments, pipeline steps). From **Amp** (Alt+T).

**Loading, empty, and error states**

28. **Small Braille spinner beside a short label** (`⣾ loading commit`). From **Bubbles spinner** and **Soft Serve**.
29. **Animated "working" label** with cycling characters in a gradient, for long jobs. From **Crush**.
30. **Helpful empty states.** An empty repository shows the commands to push the first commit. An empty list says `No issues.`; an empty filter says `Nothing matched`. From **Soft Serve** and **Bubbles list**.
31. **Error label on a solid background** followed by the message. From **Soft Serve**.

**Interaction**

32. **Command palette as the main entry point**, reachable at all times, with namespaced command names (`issue: close`, `pull: merge`), and `/` as an alias for users who expect slash commands. From **Amp** (Ctrl+O) and **Crush** (Ctrl+P).
33. **Dedicated pickers on their own keys** for frequent choices (repository, branch), like Amp's model selector on Ctrl+S. From **Amp** and **Crush**.
34. **Short help line generated from the key bindings**, with `?` to expand it to a full multi-column help. The visible hints then always match the active keys. From **Bubbles help and key**.
35. **Two-key chords for destructive actions** (for example `ctrl+c` then `ctrl+n`), and a confirmation box for kill-like actions. From **Amp** and **btop**.
36. **Vim keys and arrow keys together** (`↑/k`, `↓/j`, `g/G`), shown together in hints. From **Bubbles list**, **Soft Serve**, and **btop**.
37. **Open in `$EDITOR`** for long text such as comments and pull request descriptions. From **Amp** (Ctrl+G) and **Glow**.
38. **Mouse support for every visible control**: clickable list items, border buttons, tabs, and the clone URL, with wheel scrolling in lists. From **btop**, **Soft Serve** (bubblezone), and **Amp**.
39. **Forms with a focus bar and inline validation** for creating issues and pull requests: thick left border on the focused field, red ` *` and message for errors, `✓` for selected options. From **Huh**.
40. **Options menu with live preview**, a setting name and value on the left and the description on the right. From **btop**.
41. **Notifications only when the terminal is not focused**, using focus events, and the terminal bell over SSH. From **Crush** and **Amp**.
42. **Layout recomputed on every resize**, with every width derived from the terminal size. From **Bubble Tea** (`WindowSizeMsg`) and **btop**.

## Blockers and limits

- Amp is closed source. Its public pages describe keys, settings, and behaviour, but not colours or layout in text. The Amp visual description and the Amp sketch are unverified.
- The shallow clone with `jj git clone --depth 1` failed: jj reported that it does not support partial clones. The repositories were cloned with `git clone --depth 1` instead.
- The btop menu capture was taken during the menu's draw, so the capture shows the menu logo over the running screen. The text `OPTIONS`, `HELP`, `QUIT` is visible in the capture in a small box-drawing font. The filter capture did not open the filter input, so the filter title behaviour comes from the source and the help text, not from a capture.
