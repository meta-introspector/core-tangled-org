# Editors, workspaces and file managers: interface audit

All programs ran on devbox01 in a tmux session of 120 columns by 36 rows with true colour. Each program ran with HOME and the XDG folders set to a scratch folder, so no real configuration was read or changed.

The test data was a shallow clone (the last 50 commits) of the public repository `tangled.org/@tangled.org/core`, the Tangled monorepo, with about 4,500 files in Go, Rust, TypeScript and Svelte. On top of the clone, the fixture added:

- one unstaged edit at the end of `readme.md`;
- a branch `demo-branch`;
- a stash with one edit to `go.mod`.

The disk usage tools (dua and ncdu) scanned the whole work folder, which holds the clone and the scratch configuration folders, about 54 MiB and 5,700 entries.

Two terms recur in this document. A "key bar" is a line, usually at the bottom of the screen, that lists the keys available now. A "next-key popup" is a window that appears after the first key of a key sequence and lists the keys that can follow.

## Helix

**What ran.** Helix 25.07.1 (`hx`), opened on `cmd/spindle/main.go`. No language server was installed. The capture has 8 frames.

**How the interface is built.** The file fills the screen with line numbers on the left. One status line at the bottom shows the mode (NOR for normal, INS for insert), the path, the selection count and the cursor position. Every other view is an overlay:

- Space opens a next-key popup in the lower right. The popup has the title "Space" and lists each next key with a plain description, for example "f Open file picker".
- Pickers (files, changed files, commands) open as a centred window with a query line, a match count such as 106/4529, a result list and a preview pane on the right.
- The command line (`:`) shows completions in columns and a box above them that documents the best match, with its aliases and flags.

**What works.**

- The next-key popup is the reason users praise Helix, and the praise holds up. The popup names every option in plain words, and the pending key also shows at the bottom right of the screen.
- One picker component serves files, changed files and commands. The changed-file picker is a small table with a change column and a path column, close to the "files changed" list of a pull request.
- Multiple selections are visible and countable. After the user selects nine lines and splits them on the regular expression `Command`, the status line counts "1/9 sels" before Enter is pressed, so the user sees the result of the split in advance.
- The command line documents commands while the user types.

**What does not work.**

- The command palette lays out its three columns badly at 120 columns. After filtering, the description column is squeezed and cut from the left ("…nged file picker"), while wide empty gaps remain between the columns.
- Modal single-key commands carry a risk. During capture, one key sequence did not open the expected overlay, and the following keys deleted and inserted text in the file. Undo fixed the file, but nothing on screen warned that the keys went to the buffer.

**What a forge client could take.** A Tangled client could show a next-key popup after prefix keys, with plain descriptions. It could use one picker component with a match count and a preview for repositories, branches, issues and pull requests. It could present changed files in a pull request as a two-column table of change type and path.

## Zellij

**What ran.** Zellij 0.46.0 with an empty configuration folder, started in the repository. The capture has 6 frames.

**How the interface is built.** A tab bar at the top shows the session name and the tabs. A key bar at the bottom lists the modes with their keys: Ctrl + g LOCK, p PANE, t TAB, n RESIZE, h MOVE, s SEARCH, o SESSION and q QUIT. When the user enters a mode, the bar changes to that mode's actions, for example "n New, x Close, c Rename, f Fullscreen" in pane mode. Panes have frames with a title line, and the focused pane has a coloured frame. Floating panes and built-in dialogs float over the layout.

**What works.**

- The key bar is always visible and always shows the next step. Users praise exactly this, and the praise holds up.
- All built-in dialogs (the welcome dialog, the session manager, the plugin manager) share one frame: a title on the left, a PIN [ ] control on the right, and a key legend inside the frame.
- The session manager has two levels of help. A three-line legend sits at the bottom of the dialog, and F1 replaces the dialog body with the full key list.
- Long pane titles are shortened in the middle with `[..]`, so both the start and the end of a path stay readable.
- The first-start dialog offers to change the keybindings so that they do not collide with editors. This answers a common criticism, although I did not test the option.

**What does not work.**

- At 120 columns the key bar does not fit. Both the mode list and the mode actions end in an ellipsis, and nothing tells the user how to see the hidden hints.
- The plugin manager opened with an empty list, and its key legend was cut off at the dialog edge. I observed this but did not capture it as a frame.

**What a forge client could take.** A Tangled client could keep one key bar that changes with the current view or mode. The key bar needs a priority order for narrow terminals and a key that opens the full list. Dialogs could share one frame with an inline legend and a full key list behind F1 or `?`.

## Yazi

**What ran.** Yazi 26.9.1, started in the repository. The capture has 7 frames.

**How the interface is built.** Three columns show the parent folder, the current folder and a preview of the selected item. The path is at the top. A status line at the bottom shows the mode, the size, the permissions and the position, for example 1/74. Inputs (search, filter) open as small titled boxes near the cursor. The help and the confirmation dialogs are centred overlays with rounded corners.

**What works.**

- Previews have syntax colours, so browsing source code is quick.
- The help overlay can be filtered by typing. Typing "search" reduces the list to five keys.
- Search results appear as a virtual folder whose path begins with `search://`. The user moves through the results with the same keys as through any folder.
- The filter adds "(filter: .toml)" to the path line, so the filtered state is visible.
- The delete dialog states the action and the count in its title ("Permanently delete 1 selected file?"), shows the full path, and marks the answer keys in [Y]es and (N)o.

**What does not work.**

- The middle ellipsis keeps file extensions, but in search results it makes different names look identical. Two rows read "MigrationLand….svelte", and a whole preview column reads "knotmirror/crates/knotmirror-db/mig….sql".
- The help overlay has the title "mgr.help", which is an internal identifier.
- File and folder icons are Nerd Font characters in the Unicode private-use area. Without a patched font they show as unknown characters.
- I could not measure the praised speed on this small repository, because every screen drew at once.

**What a forge client could take.** A Tangled client could browse a repository tree with a three-column layout and syntax-coloured previews. It could show search results as an ordinary list that uses the same keys. When it shortens paths, it should keep the part that tells items apart. It should not depend on a patched font.

## micro

**What ran.** micro 2.0.15, opened on `cmd/spindle/main.go`, then split with `readme.md`. The capture has 7 frames.

**How the interface is built.** The file fills the screen. The status line shows the path, the cursor position, the file type and the encoding, and at the right it shows two hints: "Alt-g: bindings, Ctrl-g: help". Alt-g adds two lines with twelve common shortcuts. Prompts use the last line: Find (regex), the command bar (Ctrl-e) and the question before closing a changed file. The `vsplit` command creates a side-by-side split, and each pane has its own status line.

**What works.**

- The keys match graphical editors: Ctrl-s saves, Ctrl-f finds, Ctrl-z undoes and Ctrl-q quits. Users praise this, and the praise holds up.
- The status line names the two keys that reveal everything else, so the screen stays quiet without hiding help.
- The command bar completes with Tab and lists the other candidates in the status line, with an arrow when more exist.
- The question before closing is short and precise: "Save changes to readme.md before closing? (y,n,esc)". A plus sign in the status line marks the unsaved file.

**What does not work.**

- At half width, the right-aligned hint collides with the file details in each pane's status line, as in "utf-8Alt-g: bin".
- Help opens as a read-only Markdown buffer in a split under the focused pane. Long lines are cut at the pane edge instead of wrapped.
- I did not test mouse support, which users also praise.

**What a forge client could take.** A Tangled client could use micro-style keys in the editor for issue bodies and review comments, so that users without vim habits can write at once. It could keep the screen quiet and name, in the status line, the one or two keys that reveal the rest.

## dua-cli

**What ran.** dua 2.46.0, as `dua interactive .` in the work folder. The capture has 7 frames.

**How the interface is built.** The main pane lists entries by size with a size, a percentage and a bar. The top frame edge shows the folder, the counts and the total. The bottom frame edge shows the key hints for the focused pane, for example "mark-move = d | mark-toggle = <Space> | cleanup = X". The help and the list of marked items open as a second pane on the right. The last line shows the sort mode and the total disk usage.

**What works.**

- Frame edges carry status and hints, so the content area stays free for the list. The hints change when the focus moves between panes.
- The Marked pane collects items before an action and sums their count, size and share of the total in its title ("Marked 754 items (7.21 MiB, 13.23% of 54.46 MiB)"). The user sees the effect of a cleanup before running it.
- With items still marked, the first q shows "Press q again to exit..." instead of quitting. This is a confirmation without a dialog.

**What does not work.**

- Some hints are symbols, such as ". = o", ".. = u" and "⇊ = Ctrl + d". They are compact but hard to read without the help pane.
- The Marked pane offers Ctrl + r to delete without a prompt. A warning line names the risk, but one key combination still deletes without confirmation.
- Text in narrow panes is cut at the edge, both in the help and in the search results. One frame title showed an unexplained "[1]" in place of a path segment.
- The scan finished in 0.01 seconds, before the first screen. I could not observe the background scan that users praise.

**What a forge client could take.** A Tangled client could collect items in a visible "marked" pane before a bulk action, for example closing or labelling several issues, with a count in the pane title. It could use a "press again" confirmation for low-risk actions such as quitting with unsaved selections.

## Midnight Commander

**What ran.** Midnight Commander (mc) 4.8.33 without a subshell (`mc -u`), with the repository in the left panel and its `spindle` folder in the right panel. The capture has 9 frames.

**How the interface is built.** A menu bar sits at the top (Left, File, Command, Options, Right). Two file panels fill the screen, each with a title that shows the path. Below the panels are a hint line, a shell prompt and a key bar of ten numbered F-key actions (1Help, 2Menu, 3View, … 10Quit). The active panel has the cursor bar. Dialogs are centred frames with checkboxes, text fields and buttons.

**What works.**

- The F-key bar is always visible and relabels itself for each context. In help it reads Index and Prev. In the viewer it reads UnWrap, Hex, Goto and Search. Users praise the embedded help and the obvious interface, and the praise holds up.
- The pull-down menus list each action beside its shortcut, so the menus teach the keys.
- All dialogs follow one pattern: a titled frame, checkboxes as [x], text fields with a history button [^], and the default button marked as [< OK >].
- Tagging files updates a summary in the panel separator ("3,914 B in 3 files"). Dialogs then state the count, as in "Copy 3 files" and "Delete 3 files?".
- The delete confirmation uses red warning colours, which separates it from ordinary dialogs.
- The find results window groups matches under folder headings, reports "Found: 18" and "Finished", and offers Panelize, which turns the results into an ordinary panel.

**What does not work.**

- The interface is dense and looks dated. Long paths are cut from the left with "...", and the colours of the default theme are strong.
- The rotating hint line competes for attention with the key bar.

**What a forge client could take.** A Tangled client could keep one key bar whose labels follow the current view. It could offer a menu that shows the key for each action. It could turn search results into an ordinary list, as Panelize does. Bulk actions could state the count of selected items in the dialog title.

## far2l

**What ran.** far2l 2.9.1-beta (nixpkgs build of 2026-10-27) in terminal mode (`far2l --tty`), with the repository in the left panel and its `spindle` folder in the right panel. The capture has 8 frames.

**How the interface is built.** The layout follows Far Manager. Two panels with double-line frames each show two columns of names. A status line under each panel describes the item under the cursor, and the bottom frame edge shows the total size and count. A command prompt and a key bar of twelve numbered F-key actions sit at the bottom. F9 opens a menu bar. Dialogs have double-line frames.

**What works.**

- Dialog buttons name the action, such as { Delete }, { Copy } and { Find }, and braces mark the default button. Action-named buttons are clearer than Yes and No.
- Quick view (Ctrl+Q) turns the other panel into a summary of the folder under the cursor, with counts and sizes by file extension.
- The quit dialog offers a third choice, Background. On the next start, far2l asked whether to revive the earlier session or start a new one.
- The find results dialog is a table of date, size, permissions and name, grouped under folder headings, with a summary line and six action buttons.

**What does not work.**

- The key bar relabels itself for modifier layers. In a plain terminal far2l cannot detect when Ctrl is released, so after a Ctrl shortcut the bar showed the Ctrl layer (Left, Right, Name, Sort) until the next key press.
- On first start, the help opened over the home folder instead of the folder that the user started from.
- The help says that some topics still describe the Windows version, and its copyright line reads "©2016-1980 FAR People".
- The only praise quote is for Far Manager on Windows, and it gives no specific reason. It applies to far2l only indirectly.

**What a forge client could take.** A Tangled client could name the action on confirmation buttons, for example "Delete branch" instead of "Yes". It could use a side panel for a summary of the selected item. It should not show hints that depend on a held modifier key, because terminals do not report modifier release.

## ncdu

**What ran.** ncdu 2.12.0 with `--color dark`, on the work folder. The capture has 6 frames.

**How the interface is built.** One list fills the screen. Each row shows a size, a bar and a name. A dashed rule shows the current path. The top line says "Use the arrow keys to navigate, press ? for help", and the bottom line shows the totals. Help, item information and confirmations are small centred windows.

**What works.**

- One list sorted by size does one job. Users praise this focus, and the praise holds up.
- Extra columns appear on request. The g key cycles the graph between bar, percentage and both, and c adds an item count.
- The help window has numbered tabs in its top border (1:Keys, 2:Format, 3:About). The Format tab explains the one-character flags of the first column, such as ! for a read error and e for an empty folder.
- The delete confirmation names the item, says that its contents go too, and highlights "no" as the default.

**What does not work.**

- Apart from the help hint in the top line, no keys are visible. New users must open help to learn the sort keys, the column keys and delete.

**What a forge client could take.** A Tangled client could keep a simple default list and add columns, such as counts or dates, with one key each. It could provide a legend for compact status symbols in its help. Destructive actions such as deleting a branch could highlight the safe answer by default.

## ranger

**What ran.** ranger 1.9.4 (nixpkgs build of 2026-09-09), started in the repository. No extra previewer, such as `highlight`, was installed. The capture has 7 frames.

**How the interface is built.** Three columns show the parent folder, the current folder and a preview. The top line shows the user, the host and the path of the selected item. The bottom line shows the permissions, the owner, the date, the free space and the position. Commands run from a console on the last line, which opens with `:`.

**What works.**

- The three-column layout replaces several shell commands with a few keys, as users say. The current column shows the entry count of each folder and the size of each file.
- After a prefix key such as g or d, ranger lists every possible next key in the lower half of the screen. This is the same idea as the Helix popup.
- Deleting a group of marked files asks a precise question: "Confirm deletion of 2 items: scratch-example.toml, tailwind.config.js (y/N)".

**What does not work.**

- The next-key list describes each key by its raw internal command, such as "cd -r %f" or "eval fm.cd(ranger.RANGERDIR)", not by a plain label.
- Help starts with a one-line question about four kinds of help, and the key list is a dump of the configuration.
- Without an extra previewer, the preview of a Go file was plain text without colours.
- The filter command uses a regular expression, so the filter ".to" also matched the folders crypto and migrator.
- Deleting a single file has no confirmation by default. During capture, one file in the cloned repository was deleted at once and then restored from git.
- Enter on marked files opened each of them in the editor in turn, which surprised me as a user who expected to open the item under the cursor.

**What a forge client could take.** A next-key list helps only when each entry has a plain label. A filter should match plain text unless the user asks for a pattern. Every destructive action should ask for confirmation, whether it applies to one item or many.

## Skipped programs

No program in this group was skipped. Two praised behaviours could not be observed. The live-updating scan of dua finished before the first screen. The speed of Yazi could not be measured on this small repository.
