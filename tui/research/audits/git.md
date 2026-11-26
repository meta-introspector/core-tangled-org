# Git and forge tools: interface audit

All programs ran on devbox01 in a tmux session of 120 columns by 36 rows with true colour. Each program ran with HOME and the XDG folders set to a scratch folder, so no real configuration was read or changed.

The test data was a clone of the public repository `sharkdp/hexyl` (a hex viewer written in Rust, about 490 commits, with merges and tags). On top of the clone, the fixture added:

- a branch `feature/ascii-panel` with two commits by a synthetic author, "Ada Example";
- a stash named "try a bigger read buffer";
- one staged edit in `README.md`;
- unstaged edits in `src/lib.rs` and `src/main.rs` (two hunks in `main.rs`);
- one untracked file, `NOTES.txt`.

Each program started from a fresh copy of this fixture. For jjui, a separate copy became a colocated jj repository (a jj repository that shares its storage with git) with three extra changes, two of them on a side branch.

A "hunk" is one contiguous block of changed lines in a diff. "Staging" means choosing which changes go into the next commit.

## jjui

**What ran.** jjui 0.10.13 with jj 0.47.1, on the colocated jj fixture. The capture has 8 frames.

**How the interface is built.** The change graph fills the screen. A one-line bar at the bottom names the current mode (for example "revisions", "details", "rebase", "revset") and lists that mode's keys. The other views appear beside the graph or over it:

- The p key opens a preview pane on the right with the description and diff of the selected change.
- The l key expands the selected change in place to list its files.
- The question mark expands the bottom bar into a grouped key reference, and the graph stays visible above it.
- The g key opens a centred Git Operations menu.
- Shift+L edits the revset at the top of the screen. A revset is jj's query language for selecting changes.

**What works.**

- Rebase is a mode rather than a dialog. The moved change gets a `<< move >>` marker, and j moves an `<< onto >>` marker through the graph. A sentence, "rebase revisions z onto p", states the operation before Enter applies it. Users praise rebase in jjui as intuitive, and this preview of the result explains why.
- Each entry in the Git Operations menu shows the exact jj command and a plain description. The menu teaches the command line while it runs commands.
- The revset editor completes function names and shows a one-line description of each function.

**What does not work.**

- A revset that matched nothing produced a notice in the lower right. The notice stayed on screen after a later query succeeded, so it described a state that no longer applied.
- Each row holds the change id, author, date, bookmarks and hash on one line, which is dense, although it stays readable at 120 columns.

**What a forge client could take.** A Tangled client could keep the list of changes in a pull request on screen while previews and details open beside the list. It could preview stack operations with markers before applying them. Its action menus could show the equivalent command for each action.

## lazygit

**What ran.** lazygit 0.66.3 on the git fixture. The capture has 8 frames.

**How the interface is built.** Five numbered panels sit on the left: status, files, branches, commits and stash. The right side holds the main view, which shows a diff, a patch or a log. A command log sits under the main view. The bottom line shows the five or six most common actions of the focused panel and ends with "Keybindings: ?". The number keys 1 to 5 move focus to a panel, and each panel title shows its number. Dialogs are centred boxes over the panels.

**What works.**

- The Keybindings menu (?) lists every action of the focused panel with its key, and Enter runs the selected action. Typing filters the menu, and a box under the menu explains the selected action in full sentences. This confirms the praise that lazygit has an action menu that also teaches the shortcuts.
- Enter on a file opens its diff, and Space stages the selected hunk. The unstaged and staged diffs sit in two stacked panes, so the result of each key press is visible at once.
- Confirmations name their object, for example "Are you sure you want to revert 6ecc29b9?". While a confirmation is open, the bottom line changes to Confirm and Cancel.
- The commit form counts the characters of the summary.

**What does not work.**

- The commit form covers most of the staged diff, so the user cannot read the change while writing its message.
- On the first run, a welcome and donation message blocks the screen until the user dismisses it.

**What a forge client could take.** A Tangled client could use a stable layout with numbered panels that also act as jump keys. It could offer a filterable action menu per panel that explains each action and runs it. Its confirmations could name the object they act on.

## gitui

**What ran.** gitui 0.28.1 on the git fixture. The capture has 8 frames.

**How the interface is built.** A tab row at the top lists Status [1], Log [2], Files [3], Stashing [4] and Stashes [5]. The Status tab shows unstaged and staged file lists on the left and the diff on the right. A command bar at the bottom names every key for the focused panel in the form "Label [key]". The period key expands the command bar from one line to three. Popups use a heavier border than the panels behind them.

**What works.**

- All commands are visible at all times. This confirms the praise that gitui removes the question "what key do I need again?".
- Stashes have their own tab. This supports the user who said that gitui taught them to use stashes.
- When focus moves to the diff, the diff takes the full width, and a coloured bracket marks the selected hunk. Enter staged the hunk at once.
- The stash confirmation states the consequence in a full sentence: "The stash will be applied and removed from the stash list."

**What does not work.**

- In the default configuration, the j and k keys did nothing in the file list; only the arrow keys moved the selection.
- The log aligns columns by character count. An author name in CJK characters, which take two terminal columns each, pushed the message column out of line.

**What a forge client could take.** A Tangled client could use a command bar that names every key and can expand to show more. It must measure text by display width so that names in any script keep the columns aligned.

## tig

**What ran.** tig 2.6.1 with `--all` on the git fixture. The capture has 7 frames.

**How the interface is built.** tig has no borders or panels. Each view is a list with a status line under it. The status line names the view, the selected object and the position, for example "[main] … commit 1 of 505". Enter opens a detail view in a horizontal split below the list, and q closes the lower view. Single letters switch views: s opens the status view, m the main view, r the refs view, and h the help view.

**What works.**

- The main view with `--all` draws every branch, the stash and the staged, unstaged and untracked changes in one graph. Uncommitted work appears as pseudo-commits in the history.
- Status lines give the next step in words, for example "Press u to stage 'src/main.rs' for commit". A key that does not apply produces a message such as "Please select a change to stage".
- The 1 key stages a single line, and the views redraw at once. This confirms the praise for line-level staging.
- A search reports its position, for example "Line 60 matches 'ascii' (3 of 4)".

**What does not work.**

- The help is a separate full-screen table, not an overlay. Apart from the status-line hints, no keys are visible during normal use.

**What a forge client could take.** tig is a model for a dense, read-mostly history view, such as the commit list of a pull request. Its status lines show how to give a next-step hint without a key bar.

## gitu

**What ran.** gitu 0.44.0 on the git fixture. The capture has 7 frames.

**How the interface is built.** gitu copies Magit. The status view is one scrolling document with folded sections: untracked files, unstaged changes, staged changes, stashes and recent commits. Tab unfolds a file into its hunks in place. A bar at the left edge marks the selected item, whether that item is a section, a file or a hunk. Menus open as a panel at the bottom, under a single horizontal rule, and the document stays visible above the panel.

**What works.**

- The help panel has three columns: movement keys, submenu keys, and actions for the selected item. The third column uses the selected item as its heading, so the user knows what each action will act on.
- Menus follow the Transient design from Magit. Actions sit on the left, and toggleable arguments sit on the right with the git flag in parentheses.
- The checkout picker filters branches, remote branches and tags as the user types, shows a match count, and offers the typed text as a revision.
- Arrow keys and vim keys both work, which confirms the praise.

**What does not work.**

- A toggled argument is shown only as bold red text, which is easy to miss.

**What a forge client could take.** A Tangled client could show a pull request as one document with folded sections for the description, commits, files and comments. A bottom menu could act on the selected section and name that section in its heading.

## Magit

**What ran.** Magit (MELPA snapshot 20261024.1444) in Emacs 31.1, started with `emacs -nw -Q`, then `M-x magit-status`, on the git fixture. The capture has 7 frames. Magit was loaded with `(require 'magit)`, because `-Q` skips package start-up.

**How the interface is built.** The status buffer shows the head, upstream and tag at the top, then collapsible sections. Every menu is a Transient, a popup that lists single-key actions and toggleable arguments. Transients open in a window at the bottom and push the status buffer up. The question mark opens a dispatch menu that lists every sub-menu.

**What works.**

- The commit Transient groups actions by intent: Create, Edit HEAD, Edit, and Edit and rebase. The grouping explains the git model as well as listing keys. This confirms the praise for nested single-key menus.
- The second c opens the commit message buffer above the staged diff. The echo area names the keys to finish (C-c C-c) or cancel (C-c C-k). This confirms the praise for showing "the diff being committed".
- The log aligns the author and age columns correctly for the CJK author name.
- The revision view states the parent, the branches that contain the commit, and the nearest tag before the message.

**What does not work.**

- In a terminal, Emacs chrome (a menu bar and mode lines) takes space, and Transients shrink the status buffer to a few lines.

**What a forge client could take.** A Tangled client could show the diff next to the text box when the user writes a review comment or a pull request description. It could group actions by intent in its menus.

## gh-dash

**What ran.** gh-dash 4.26.3, without a GitHub account and without a token. The capture has 5 frames. No pull request or issue data appears, so every statement below about list rows, previews and actions is unverified.

**How the interface is built.** A tab row at the top lists sections. A section is a named saved search, such as My Pull Requests, Needs My Review or Involved. A search box under the tabs shows the query that defines the current section. A preview area fills the lower half. A footer switches between the PRs and Issues views and ends with "? help". The interface uses Nerd Font icons in column headings.

**What works.**

- Sections as saved searches give a clear model for a forge inbox.
- The help footer lists pull request actions: approve, comment, diff, checkout, merge, watch checks and update from base. This list confirms what users say: gh-dash manages pull requests, but code review happens in other tools.
- The / key edits the query in place with a completion list and a tip line. Ctrl+S then n adds a section from the keyboard.

**What does not work.**

- Without a token, every section in the pull request view showed "Loading…" with no explanation. The cause, "authentication token not found for host github.com", appeared only after a switch to the Issues view.

**What a forge client could take.** A Tangled client could use sections defined by queries for pull requests and issues. It should report a missing sign-in at once, in the place where the data is missing.

## tuicr

**What ran.** tuicr 0.29.0 on the fixture's staged and unstaged changes. The capture has 6 frames.

**How the interface is built.** The first screen is a selector. It lists unstaged changes, staged changes and commits as items of one list, each with a checkbox. The review screen has a file list with review checkboxes on the left and one scrolling diff column on the right. Unchanged context is folded into expand markers. The bottom line shows the mode name (SELECT, NORMAL, COMMENT or HELP) and that mode's keys, in the style of vim. Status messages appear on the right end of the same line.

**What works.**

- The c key opens a comment box directly under the selected diff line. The box title names the line ("Add L5"), and the box border lists the keys to change the comment type, save, add a newline and cancel. After Enter, the comment stays inline with an "L5" label, and the status line confirms "Comment added to line 5". Users praise line comments in a terminal, and this placement is the best example in this group.
- The r key marks a file as reviewed. The checkbox fills, and the counter changes to "Files · 1/4".
- The help box scrolls and has its own search.

**What does not work.**

- In the selector, Space toggles an item and moves down. During the capture, this behaviour selected a commit that was not intended.
- A reviewed file collapses to its header, which also hides its comments.
- The `:clip` export failed in this headless session with a raw error ("Failed to run tmux"). The error did not mention the `--stdout` option, which exists for this case.
- The border names a key to change the comment type, but no type label was visible after the key press. It is unverified whether the type changed.

**What a forge client could take.** A Tangled client could place review comments inline under the commented line, with the keys in the comment box. It could track per-file review progress with a counter.

## Soft Serve

**What ran.** Soft Serve 0.12.4. The server ran locally with its data folder inside the work folder, and only loopback addresses were used. A throwaway SSH key, generated inside the work folder, was the initial admin key. The fixture's `master` branch, the `feature/ascii-panel` branch and the tags were pushed to a repository named `hexyl`. A second, empty repository named `notes` was created for the list. The interface was opened with `ssh -p 23231` to localhost. The capture has 8 frames. The server was stopped afterwards.

**How the interface is built.** The repository list shows each repository as a three-line entry with name, description, last update and clone command. A bar at the left marks the selected entry. A repository page has a header with name, description and clone command, then a tab row (Readme, Files, Commits, Branches, Tags). A footer shows the repository name, the position, the current branch and "? Help". The question mark expands the one-line key hint into a grouped help block.

**What works.**

- The whole browser runs over a plain ssh command with no client to install. The server identifies the user by the SSH key.
- The structure stays the same on every tab, so the user always knows where they are.
- The readme renders Markdown and replaces images with their links. The file view shows syntax colour and line numbers, with the file path in the footer.
- The clone command appears under each repository, and the c key copies it.

**What does not work.**

- Entries use two or three lines and generous spacing. Only nine commits fit on a screen of 36 rows.
- The commit page wraps long diff lines to the left margin, outside the diff indent, and shows a change count of 0 for binary files.
- Soft Serve has no staging, review or comment features. It is a browser only.

**What a forge client could take.** Soft Serve is a precedent for a forge interface that works over SSH. Its header, tab row and footer are a simple, consistent frame for a repository page. Its diff rendering shows that diffs need more care than lists.

## Patterns across the group

- Every program shows keys somewhere on screen. The best examples show keys for the current mode or panel only, and they offer a way to expand to the full set: gitui's period key, jjui's question mark, and the menus in lazygit and Magit.
- The two best-praised menu designs both teach: lazygit explains each action in sentences, and Magit groups actions by intent.
- Programs that preview the result of an action before applying it (the rebase markers in jjui, the confirmation sentences in gitui and lazygit) make risky actions feel safe.
- Text width matters. gitui misaligned a CJK author name; Magit did not.
- Error states are weak in most programs: gh-dash hid its missing sign-in, jjui kept a stale notice, and tuicr showed a raw error.

## Programs skipped

No program was skipped. gh-dash was captured without an account, so its captures show only the structure, the help and the error state, not real pull request data. Signing in to GitHub was not allowed for this work.
