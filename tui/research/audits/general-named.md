# Design audit: general programs and the programs the designer named

This audit covers ten terminal programs. Five are general programs: htop, aerc, Chawan, musikcube and superfile. Five are programs that the designer named: btop, opencode, Glow, Gum and Crush. Each program ran on the remote machine devbox01 inside a tmux session of 120 columns by 36 rows with true colour. Each program used a scratch home folder and synthetic data only. The captured frames are in the `inspiration/<id>.json` files next to this research folder.

In this audit, a "frame" is a box drawn around a region with line characters. A "key hint" is text on screen that names a key and its action. A "palette" is a searchable list of commands that opens over the current screen. "Focus" is the region or item that receives the next key press.

## htop 3.5.3 (9 frames)

**What ran.** htop ran against the live process list of devbox01. The capture shows the first screen, a moved selection, the tree view, incremental search, the filter, two pages of the setup screen, the help screen and the Sort by panel.

**How the interface is built.** The top of the screen holds meters: one bar for each CPU core, a memory bar, a swap bar, and a text summary of tasks, load and uptime. A process table fills the rest of the screen. The bottom row is a function-key bar. Each key number is plain text, and each label sits on a cyan background. The table header has a green background. The sorted column header has a cyan background and an arrow. The selected row is a full-width cyan bar with black text. No region has a frame.

**What works.**
- The function-key bar is a permanent key overview. A new user sees the ten main actions without opening help.
- The bottom row changes its meaning with the mode. In search mode it shows `F3 Next`, `S-F3 Prev`, `Esc Cancel` and the typed text. In filter mode it shows `Enter Done`, `Esc Clear` and the typed text. One row carries both the hints and the active prompt.
- Search and filter are two separate actions. Search moves the selection to the next match and keeps all rows. Filter hides the rows that do not match.
- The Sort by list opens as a narrow panel to the left of the table. The table stays visible, so the user sees the data that the choice will reorder.
- The setup screen keeps the live meters at the top. It uses the same arrow keys and Space as the main screen. The Screens page moves columns between an Active list and an Available list.
- The help screen explains the colour code of each meter and lists all keys in two aligned columns, with the function key and the letter alias side by side.

**What does not work well.**
- Long command lines are cut at the right edge. The user must widen the terminal or turn on line wrap to read them.
- The function-key labels assume that the terminal passes function keys. Letter aliases exist, but the bar does not show them.

**What a forge client could take.** A permanent bottom row of key hints that turns into the prompt for search or filter. Separate search and filter actions for lists of pull requests and issues. A side panel for sort choices. A setup page that moves list columns between two lists.

**Praise.** Users praise the information density. The first screen shows eight CPU bars, memory, swap, load and uptime in seven rows, so the praise holds. Users also praise mouse support. This capture did not test the mouse.

## aerc 0.22.0 (6 frames)

**What ran.** aerc ran with one local maildir account in a scratch home folder. The outgoing mail command was `false`, so the program could not send mail. The inbox held five synthetic messages: a meeting note, a reply to that note, a failed CI notice, a patch series cover letter, and a pull request notification that contains a diff stat and a patch. The capture shows the message list, the threaded list, the pull request message, the compose screen, the command completion list and the review screen before sending. No message was sent.

**How the interface is built.** A tab bar runs along the top. The first tab is the account. The left column lists folders with unread counts. One thin vertical rule separates the folders from the message list. The message list has columns for flags, sender, subject and date. A status line at the bottom reports the connection state. The same white-on-blue bar marks the active tab, the current folder and the selected message. No region has a frame.

**What works.**
- One selection style is used everywhere, so the user always knows what has focus.
- Threading (`:toggle-threads`) nests a reply under its parent with a `└─>` marker and hides the repeated subject.
- Opening a message adds a tab. The message view shows the headers in a compact two-column block above a rule.
- The `colorize` filter gives the patch diff colours: red for removed lines, green for added lines and cyan for hunk headers. One line of configuration turned it on.
- Every key maps to a command in a command language. The review screen after editing lists each key next to the exact command it runs, for example `y Send :send<enter>`. Tab on the command line opens a completion list with a one-line description for each command. The interface teaches the command language while it offers shortcuts.
- The compose screen embeds the user's editor as a live terminal below the header fields.

**What does not work well.**
- aerc captures Ctrl+X to open its own command line, even while the embedded editor (nano) has focus. Nano uses Ctrl+X to exit. To leave the editor, the capture had to run `:send-keys <C-x>`. A conflict between application keys and the embedded program's keys is a real cost.
- The status line shows the full maildir path, cut at the left with an ellipsis. The path is long and does not help the user.

**What a forge client could take.** A notification inbox with the same shape: a sidebar of sources with unread counts, a dense list, and threads for discussions. Diff colours inside a message view. A review screen that lists the final actions with their keys before an irreversible step, such as a merge. A command language with completions that describe each command.

**Praise.** Users praise a simpler setup than mutt. For a local maildir, two short configuration files were enough, so the praise holds for this case. The speed with a remote mail server and the single-key hand-off to a browser were not tested.

## Chawan 0.4.4 (7 frames)

**What ran.** Chawan (binary `cha`) opened a local HTML file. The page had a navigation line, headings, a paragraph with links, a table of four pull requests with coloured status cells, and a form with a text field, a select list, a text area, a checkbox and two buttons. A second local page showed a short patch in a `pre` block. The capture shows the first screen, a link under the cursor, the second page, a search, the select popup, the text field editor and the filled form.

**How the interface is built.** The page fills the screen. The bottom row is a status line with the line position, the percentage, the page title and the URL. Navigation is cursor-based, with vi-style keys such as `j`, `k`, `w` and `/`. Form controls are drawn as bracketed fields in red.

**What works.**
- The CSS from the page is applied. Heading colours, bold and coloured status cells, and table borders all appear. The table is drawn with box-drawing characters and centred header cells.
- When the cursor is on a link, the link is underlined and the status line shows the link target.
- The select field opens a small framed list at the field position. The current option is shown in reverse video.

**What does not work well.**
- A search match gets no highlight. The user must find the terminal cursor to see where the search landed.
- Text fields are not edited in place. Enter opens a `TEXT:` line editor on the bottom row. This keeps the page stable, but the input is far from the field that it fills.
- After the text field was edited, the browser showed an `Open pop-up?` y/n question in the status line with the form URL. The cause of this prompt was not clear in the test.

**What a forge client could take.** Chawan shows that HTML-like content, including tables and forms, can render well in a terminal with a single status line as the only chrome. The small popup list at the field position is a good pattern for choosing a branch or a label.

**Praise.** Users praise customisation, speed and inline images. Rendering was immediate on the local files. Customisation and inline images were not tested.

## musikcube 3.0.5 (7 frames)

**What ran.** musikcube ran with a scratch home folder. The library held twelve silent MP3 files with tags for two artists and three albums. The files were generated with ffmpeg. No audio was played. The capture shows the first-run welcome dialog, the settings screen with the music folder added, the library browser, a change of artist, the track actions menu, the command bar in command mode and the filter screen.

**How the interface is built.** Every list sits in a frame with its title in the top border. The title often carries the key hint for the panel, for example `browse (SPACE to add)` and `music paths (BACKSPACE to remove)`. The focused panel has a red frame, and the other panels have grey frames. Each list keeps a green selection bar even when it does not have focus. Below the lists, a transport area shows the playback state, a volume bar and a position bar. The bottom row is a command bar.

**What works.**
- Key hints in panel titles teach each action where it applies.
- The selection stays visible in every list, so the user can see the artist and the track at the same time.
- The command bar has two states. In normal mode it lists the screen keys. Esc switches to command mode: the bar turns red, every key sits in a yellow chip, and Left and Right move a green chip between screens. This makes keyboard navigation between screens discoverable.
- Alt+Enter on a track opens a framed track actions menu with actions such as "add to play queue" and "jump to artist in library".
- The filter screen narrows three columns (albums, artists, genres) together from one search field.

**What does not work well.**
- The welcome dialog is all lowercase and long for a dialog with one button.
- Key presses sometimes arrived late in the headless test, so a key press did not always change the screen at once.

**What a forge client could take.** Frame colour as the focus signal. A selection that stays visible in panels without focus. Key hints in panel titles. A context menu on a list item. A faceted filter that narrows repositories, labels and authors from one field.

**Praise.** Users praise mouse support with a right-click menu on tracks. The keyboard version of the same menu works well. The right click itself was not tested.

## superfile 1.6.0 (7 frames)

**What ran.** superfile (binary `spf`) ran with a scratch configuration folder in a small synthetic project folder. The folder had a README, two documents, a Go file, a Svelte file and other small files. The capture shows the first-run welcome dialog, the main layout, the preview of the README, the help dialog, two file panels side by side, the sort menu and the create-file dialog. The new file was not created.

**How the interface is built.** Every region has a rounded frame with its title in the border: a sidebar of places, one or more file panels, and three footer panels for processes, metadata and the clipboard. The preview on the right has no frame. The bottom border of each file panel holds small status chips for the sort key, the mode and the position, for example `6/6`. The focused file panel has a bright lavender border, and the other panels have a dim purple-grey border. The interface uses Nerd Font icons.

**What works.**
- Two file panels side by side show focus clearly through the border colour.
- The preview shows syntax-highlighted source.
- Dialogs are centred rounded boxes that write out each action with its key, for example `(enter) Create` and `(ctrl+c) Cancel`. The create dialog title shows the full target path and updates as the user types.
- The help dialog groups keys under headings, right-aligns the keys against their descriptions, has its own search field, and shows a `1/47` position counter.

**What does not work well.**
- The preview text runs off the right edge of the screen, and a Markdown table in the preview was misaligned.
- The sort popover drew its border over the panel border below it, which produced broken box characters.
- Without a Nerd Font, the icons show as missing glyphs.
- The many frames leave little room for content on a 120 by 36 screen.

**What a forge client could take.** Status chips in a panel border. Border colour as the focus signal for split panels. Dialogs that write out each action with its key.

**Praise.** The single quote praises the visual style. The colour palette and the framed layout support that praise. The layering defects and the space used by frames weaken it.

## btop 1.4.8 (8 frames)

**What ran.** btop ran with a scratch configuration folder against the live system of devbox01. The capture shows the main view, a selected process, the process detail, the main menu, the options dialog, a live theme change, the help window and the process filter.

**How the interface is built.** Four rounded frames tile the screen: CPU, memory with disks, network, and processes. Each frame title and its toggles are cut into the top border, for example `¹cpu`, `menu`, `preset`, `filter`, `per-core`, `tree`. The superscript digit in each title is the key that hides or shows that box. Graphs use braille characters. A selected process row has a dark red bar.

**What works.**
- Key hints sit on the panel that they affect, in the panel border.
- When a process is selected, the bottom border of the process box shows the actions that now apply (info, terminate, kill, signals, nice) and a position counter such as `3/329`.
- Enter opens the process detail inside the process box above the list. The list and the detail are visible together.
- The options dialog has tabs, a list of settings with arrows around each value, and a description pane. Changing the colour theme repaints the whole interface behind the dialog at once. btop bundles 43 themes.
- Pressing `f` turns the filter label in the border into a text field, and the list narrows as the user types.

**What does not work well.**
- The main menu uses large block-letter word art for three choices: Options, Help and Quit. It looks distinctive but uses much space.
- In the headless test, keys sent in quick succession were dropped, and the first key after Escape was often ignored. A real terminal may behave better; this was not tested.

**What a forge client could take.** Contextual actions in the border of the list for the selected item. A detail panel that opens inside the list area. Live theme preview. Superscript digits as a compact hint for panel toggles.

**Praise.** Users say that btop looks beautiful, and the screens support that. The counterpoint says that watching and killing processes is less simple than in htop. The unreliable input in this test agrees with that counterpoint.

## opencode 2.3.0 (8 frames)

**What ran.** opencode ran in a small synthetic git project with home and XDG folders in a scratch folder. No prompt was submitted. The capture shows the home screen, the command palette, the filtered palette, the model picker, the empty session list, the agent switch, the help dialog and the slash-command menu.

**How the interface is built.** The home screen has a block-letter logo and one prompt box. The prompt box has no full frame. A thick bar on the left and a half-block line at the bottom suggest a card. The current agent and model appear inside the box. One line below the box shows the path, the branch and two key hints. All overlays share one style: a panel with a slightly lighter background and no border, a bold title, an `esc` hint in the top-right corner and a search line. The background behind an overlay darkens.

**What works.**
- The home screen has one obvious action.
- The bar colour of the prompt box shows the current agent: blue for Build and orange for Plan. Shift+Tab switches the agent in place.
- Overlays separate layers by background shade, not by box lines.
- Palette rows show a dim category label and the shortcut on the right, for example `Session · ctrl+x n`. The palette teaches chord shortcuts.
- Typing `/` in the prompt opens a slash-command menu attached to the prompt box, with names and descriptions in two columns.
- The model picker marks the current model with a filled dot and shows a `Free` tag on each row.

**What does not work well.**
- The Help dialog only says to press Ctrl+P. There is no key overview outside the palette.
- The session list empty state is plain text with no next step.

**What a forge client could take.** One overlay style for the palette, pickers and lists. Background shade instead of frames to show layers. Shortcuts and categories in palette rows. A slash-command menu in a comment box.

**Praise.** Users call the interface beautiful and polished. The consistency between overlays supports that praise.

## Glow 3.0.0 (7 frames)

**What ran.** Glow ran in a synthetic project folder with a README, a changelog and two documents. The README had headings, a list, inline code, a code block, a table, a quote, a numbered list, a rule and a link. The capture shows the file browser, a moved selection, the browser help, the find prompt, the README in the pager, the pager help and the end of the document.

**How the interface is built.** The file browser has no frames. Blank lines separate the items. Each item has a dim second line with its date. A coloured bar in the left margin marks the selection. A single dim line at the bottom lists the keys. The pager has a status bar with a coloured `Glow` badge, the file name, the scroll percentage and `? Help`.

**What works.**
- The screens feel calm: one accent colour, dim secondary text and generous spacing.
- Pressing `?` expands the hint line in place into a small key table. It does not cover the content.
- The find prompt replaces the header and filters the list as the user types.
- The Markdown rendering covers headings, lists, inline code, code blocks, tables with rules and quotes.

**What does not work well.**
- Headings below the top level keep their `##` markers.
- Links render as the link text followed by the target path, which adds noise.

**What a forge client could take.** Markdown rendering for README files, issue bodies and pull request descriptions. A frameless list with a margin bar for selection. A hint line that expands in place.

**Praise.** The quote says that Glow makes the user smile. The calm, polished screens support that.

## Gum 2.0.2 (7 frames)

**What ran.** A shell script ran Gum components one after another with synthetic forge data: `choose` for a pull request state, `filter` for a repository, `input` for a pull request title, `write` for a description, `confirm` for a merge, `spin` for a pipeline run, and `table` for a list of pull requests. Nothing was merged or run; the confirm answer was Cancel.

**How the interface is built.** Every component is a small block without frames: a header in the accent colour, the control, and one dim line of key hints. Focus is shown with colour and one glyph: `>` in choose and input, a bullet in filter, a thick left rule in write, and a filled chip for the focused button in confirm.

**What works.**
- The components share three parts (header, control, hint line), so they feel like one family.
- The confirm buttons use the labels that the script gives (Merge and Cancel), and the hint line repeats those labels with the `y` and `n` shortcuts.
- The spinner is one line with a braille dot animation and a title.

**What does not work well.**
- The interactive table showed only the header row and the hint bar, with no data rows, in three attempts with different options. The static `--print` mode rendered the table correctly with rounded borders, so the frame shows the static mode.

**What a forge client could take.** A small set of prompt components for branch choice, title input, description input, merge confirmation and a running state.

**Praise.** The quote praises Gum for shell scripts. The components were easy to chain in a script.

## Crush 0.101.0 (9 frames)

**What ran.** Crush ran in a small synthetic git project with home and XDG folders in a scratch folder and a clean environment with no keys. The nixpkgs package has a source-available licence (FSL-1.1-MIT) that nixpkgs marks as unfree, so the build used `NIXPKGS_ALLOW_UNFREE=1` for that one command. The first run showed the model choice, the filter, and the API key prompt. No key was entered. To reach the main screen, a project `crush.json` then pointed Crush at a local stand-in endpoint (`http://127.0.0.1:9/v1`) with no key. No prompt was sent, and no model provider was contacted. The capture shows the model list, a moved selection, the filtered list, the key prompt, the project initialisation question (answered Nope), the main screen, the command palette, the model picker and the expanded key help.

**How the interface is built.** A wide band of diagonal hatching with a block-letter logo fills the top. Lists have no frames. The selected row is a full-width violet bar with white text. Provider group headers are dim and run into a rule. Dialogs are rounded frames with a hatched title bar and a key hint row inside the frame. The bottom row lists seven shortcuts.

**What works.**
- The hatching in dialog title bars repeats the logo band and gives the app a recognisable identity.
- Filtering underlines the matched letters, and the selection jumps to the first match.
- The key prompt states which file will store the key.
- The model picker puts radio buttons for the large-task and small-task model into the dialog title bar.
- Ctrl+G expands the bottom hint row into a three-column key table that pushes the content up instead of covering it.
- Ctrl+C opens a quit confirmation dialog with Yep! and Nope buttons and a note that pressing Ctrl+C twice quits at once. This dialog was seen but not captured as a frame.

**What does not work well.**
- The first run is a strict gate. The palette and help keys do nothing until a model has a key.
- The logo letters are stretched to different widths on different launches.
- An update notice takes the bottom row on the initialisation screen.

**What a forge client could take.** A brand element (the hatching) repeated in dialog titles. Controls in a dialog title bar. A hint row that expands in place. A quit confirmation that tells the user how to skip it.

**Praise.** The quote credits Bubble Tea for a better user experience. The consistent lists, dialogs and hint rows support that praise. The first-run gate is the weakest part.

## Programs skipped

No program was skipped. Two programs needed workarounds:

- **Gum**: the interactive `table` component did not show data rows in version 2.0.2, so the capture shows the static `--print` table instead.
- **Crush**: the main screen needs a configured model. The capture used a local stand-in endpoint with no key instead of a real provider account.
