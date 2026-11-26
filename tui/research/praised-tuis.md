# Terminal programs that users praise for interface and user experience

A TUI (text user interface) is a full-screen interactive program that runs inside a terminal, such as a git client with panes and keyboard shortcuts. A CLI (command-line interface) only takes a command and prints output. This list contains TUIs only.

Every quote below is copied from a public comment that was fetched and read for this research. Quotes are exact; "…" marks a cut. The quotes come from Hacker News (fetched through the public Hacker News search API) and Lobsters. Reddit refused automated access, so this list contains no Reddit quotes (see "Limits of this research" at the end).

The list has 32 new finds in three groups: git and forge tools, developer tools, and general programs. A separate section at the end covers programs that you already named (opencode, Amp, Charm's own apps and libraries, and btop). Third-party programs that are built with the Bubble Tea library, but are not made by Charm, stay in the main list and carry the note "built with Bubble Tea".

## Git and forge tools

### 1. jjui

- **Description:** A TUI for Jujutsu (jj), a version control system that is compatible with git. The TUI shows the commit graph and lets you rebase, squash, split and edit commits from it.
- **Language and library:** Go, built with Bubble Tea.
- **Project:** https://github.com/idursun/jjui
- **Quotes:**
  - "Even moreso if you use jjui, the best TUI ive ever used." (https://news.ycombinator.com/item?id=47772188, 2026-04-14)
  - "I love jjui and just leave it up all the time in a terminal. … Like “amend an old commit”: with jjui you just down-arrow to it, hit `e`, and edit the files. Or if you’re not sure of the changes, hit `n`, make the edits and test, hit `S` `return` to squash, done." (https://lobste.rs/c/wbi4v0, 2025-12-09)
  - "my personal favs are `jj op log` and doing rebase in `jjui`. It feels very intuitive." (https://lobste.rs/c/fxotaj, 2026-04-21)
- **What people praise:** Users praise single-key actions on the selected commit, rebase operations that feel direct, and a view that people keep open all day. Several commenters call it the best TUI that they have used, not only the best TUI for jj.
- **Relevance to a forge client:** High. jjui shows how to make history editing and stacked changes visual and fast. A forge client that shows pull requests as stacks of commits can learn from it.
- **How to try it:** `brew install jjui`, or `go install github.com/idursun/jjui/cmd/jjui@latest`. It needs a jj repository.

### 2. lazygit

- **Description:** A git client with fixed panes for status, files, branches, commits and stash, operated mostly with single keys.
- **Language and library:** Go, with tcell through its own fork of gocui.
- **Project:** https://github.com/jesseduffield/lazygit
- **Quotes:**
  - "lazygit is excellent imo. every ui with keyboard shortcuts needs an action menu showing the keyboard shortcuts. You can execute commands from this menu, but it teaches you the keyboard shortcuts over time too." (https://news.ycombinator.com/item?id=40277225, 2024-05-06)
  - "Lazygit is one of the few tools that does the TUI just right. Super functional UI + Easy discoverability = Chef's kiss." (https://news.ycombinator.com/item?id=37591504, 2023-09-20)
  - "Lazygit, for example, almost always has a certain number of panes, and goes to lengths to make it obvious which pane has focus and what inputs you can use." (https://lobste.rs/c/b8iwuc, 2024-03-11)
- **What people praise:** Users praise discoverability (a menu of actions that also teaches the shortcuts), a stable layout with a clear focused pane, and single-key actions. Other comments praise its "custom patch" feature, which moves single lines between commits.
- **Relevance to a forge client:** High. lazygit is the most mentioned reference point for git TUIs, and many newer tools describe themselves as "lazygit-style".
- **How to try it:** `brew install lazygit` (the project also lists `scoop`, `pacman` and `apt` packages).

### 3. gitui

- **Description:** A fast git client with tabs for status, log, files, stashing and stashes.
- **Language and library:** Rust, Ratatui.
- **Project:** https://github.com/gitui-org/gitui
- **Quotes:**
  - "Adding hunks and single lines is easy, and the various commands are all visible, so it lacks the usual TUI experience of "what key do I need again?"" (https://news.ycombinator.com/item?id=45883460, 2025-11-11)
  - "I didn't know about git stashes before using GitUI, but stashing has a prominent place in the UI so now I use stashing semi-regularly." (https://lobste.rs/c/xjnpq3, 2024-03-11)
  - "Feature wise they're pretty similar but gitui is much faster and I find it easier to use." (https://news.ycombinator.com/item?id=44491821, 2025-07-07, comparing gitui with lazygit)
- **What people praise:** Users praise visible commands at the bottom of the screen, speed on large repositories, and line-level staging. One user learned a git feature because the interface showed it.
- **Relevance to a forge client:** High. gitui shows that a permanently visible command bar removes the need to memorise keys.
- **How to try it:** `brew install gitui`, `winget install gitui`, `scoop install gitui` or `pacman -S gitui`.

### 4. tig

- **Description:** A text-mode interface for git, mainly a history browser with a staging view.
- **Language and library:** C, ncurses.
- **Project:** https://jonas.github.io/tig/ (source: https://github.com/jonas/tig)
- **Quotes:**
  - "tig is the best underrated git frontend out there." (https://news.ycombinator.com/item?id=17012832, 2018-05-07)
  - "I've been using Tig for years. It works, it works well, it is fast and mostly intuitive. Usually people like it and want to use it after they see me using it." (https://news.ycombinator.com/item?id=25444341, 2020-12-16)
  - "I use tig every day and it is easily my favourite git client. I especially love the staging view and ability to stage individual lines." (https://news.ycombinator.com/item?id=14407348, 2017-05-24)
- **What people praise:** Users praise speed, a close mapping to the git command line, the commit graph, and line-level staging.
- **Relevance to a forge client:** High for history and blame views. tig is a model for a fast, read-mostly log browser.
- **How to try it:** The project's install guide gives `make install` from source. Many package managers also carry a package named `tig`.

### 5. gitu

- **Description:** A git client inspired by Magit (the Emacs git interface), for people who do not use Emacs.
- **Language and library:** Rust, Ratatui.
- **Project:** https://github.com/altsem/gitu
- **Quotes:**
  - "Gitu is an amazing alternative that is inspired by magit and works with arrow-keys/vim motions" (https://news.ycombinator.com/item?id=41203856, 2024-08-09)
  - "as a longtime magit devotee, I've really been enjoying using gitu [0] in Zed. gitu doesn't have everything magit does, but there's not much I find myself missing." (https://news.ycombinator.com/item?id=44662614, 2025-07-23)
- **What people praise:** Users praise the Magit interaction model without Emacs, with arrow keys or vim keys.
- **Relevance to a forge client:** High. gitu shows that the Magit model (nested single-key menus, a status buffer that you act on) works as a standalone program.
- **How to try it:** The README points to `docs/installing.md` in the repository and to distribution packages listed on Repology.

### 6. Magit (Emacs package, usable in a terminal)

- **Description:** A git interface inside Emacs. It runs in a terminal when Emacs runs in a terminal (`emacs -nw`). It is not a standalone program, but people compare every git TUI with it.
- **Language and library:** Emacs Lisp. Its menu system is a separate package named Transient.
- **Project:** https://magit.vc
- **Quotes:**
  - "Magit. Best Git UI ever." (https://news.ycombinator.com/item?id=24442678, 2020-09-11)
  - "Takes fewer keypresses - it has a very nice nested menu system based on single keypresses, which has been split out as "transient" and adopted by a number of other packages." (https://news.ycombinator.com/item?id=27770431, 2021-07-08)
  - "when I commit with magit, it opens both a commit message buffer and *the diff being committed* (also if I have not staged anything it asks if I want to stage everything), very useful for reviewing." (https://lobste.rs/c/dbb8aq, 2024-03-12)
- **What people praise:** Users praise nested single-key menus that list the available options, and context that appears at the right moment (the diff next to the commit message).
- **Relevance to a forge client:** High. The Transient menu pattern and "show the diff while you write the message" both apply to commenting on and approving pull requests.
- **How to try it:** Install it inside Emacs from the MELPA package archive, as the Magit manual describes.

### 7. gh-dash

- **Description:** A dashboard for GitHub pull requests and issues, with configurable sections defined by search filters.
- **Language and library:** Go, built with Bubble Tea.
- **Project:** https://github.com/dlvhdr/gh-dash (site: https://gh-dash.dev)
- **Quotes:**
  - "beautiful TUI" (https://news.ycombinator.com/item?id=30882621, 2022-04-01)
  - "I love gh-dash, but like you said it's more in the realm of PR management rather than a fluid PR review tool!" (https://news.ycombinator.com/item?id=46876370, 2026-02-03)
  - "This in conjunction with gh-dash [1] to launch a review can get you a pretty nice TUI review workflow." (https://news.ycombinator.com/item?id=47171257, 2026-02-26)
- **What people praise:** Users praise the look and the overview of pull requests. Users also say that review itself happens in other tools. The praise in the threads is shorter and less specific than the praise for lazygit or jjui.
- **Relevance to a forge client:** Very high. gh-dash is the closest existing program to a forge client: pull request lists, issue lists, filters, and actions on the selected item. Note the gap that users name: it manages pull requests but does not review them.
- **How to try it:** `gh extension install dlvhdr/gh-dash` (it needs the GitHub CLI, `gh`).

### 8. tuicr

- **Description:** A local code review TUI. You read a diff, add comments on lines, and export the comments, for example to a coding agent.
- **Language and library:** Rust, Ratatui.
- **Project:** https://github.com/agavra/tuicr (site: https://tuicr.dev)
- **Quotes:**
  - "The best code review improvement I have done in my workflow with Claude is using tuicr ( https://tuicr.dev ). It runs locally, YOU review all the code locally, and feedback that to Claude." (https://news.ycombinator.com/item?id=48091999, 2026-05-11)
  - "I’ve been using tuicr for agent code reviews and have been enjoying that." (https://news.ycombinator.com/item?id=48322605, 2026-05-29)
  - "tuicr is also quite nice for quick reviews." (https://news.ycombinator.com/item?id=50506992, 2026-11-15)
- **What people praise:** Users praise line comments on a diff in the terminal and a review loop that stays local.
- **Relevance to a forge client:** Very high. tuicr is the clearest example found of review comments in a TUI, which is the feature that gh-dash users say they miss.
- **How to try it:** `brew install tuicr`, `cargo install tuicr`, or `curl -fsSL tuicr.dev/install.sh | sh`.

## Developer tools

### 9. k9s

- **Description:** A TUI for Kubernetes clusters. You browse resources, read logs, open shells and act on the selected resource.
- **Language and library:** Go, tview (its own fork).
- **Project:** https://github.com/derailed/k9s
- **Quotes:**
  - "i love k9s, it iss the best tui I've seen before the AI era" (https://news.ycombinator.com/item?id=48631042, 2026-06-22)
  - "in k9s I love how quick it is switch through panes using commands followed by : or quick to search through /" (https://news.ycombinator.com/item?id=50386918, 2026-11-06)
  - "K9s: replaced my use of kubectl and the K8s dashboard. Lets you go from browse —> action on a resource so much faster than kubectl." (https://news.ycombinator.com/item?id=40292253, 2024-05-07)
- **What people praise:** Users praise a `:` command bar that jumps between resource views, `/` search, and a fast "browse, then act" loop. One user also criticises it: "I really wish the keyboard shortcuts and available commands were better documented, though." (https://news.ycombinator.com/item?id=34070922, 2022-12-20)
- **Relevance to a forge client:** High. The `:repos`, `:pulls` style of navigation and live log views map well to repositories, pipelines and CI logs.
- **How to try it:** `brew install derailed/k9s/k9s`, `winget install k9s` or `pacman -S k9s`.

### 10. lazydocker

- **Description:** A TUI for Docker containers, images and logs, by the author of lazygit.
- **Language and library:** Go, gocui (the author's fork).
- **Project:** https://github.com/jesseduffield/lazydocker
- **Quotes:**
  - "then tried Colima (+ lazydocker, a lightweight, beautiful TUI providing the little overview I need) and haven't looked back for a single second." (https://news.ycombinator.com/item?id=47157802, 2026-02-25)
  - "I've been using LazyDocker everyday for a couple of years now. Absolutely love it." (https://news.ycombinator.com/item?id=36784071, 2023-07-19)
- **What people praise:** Users praise a compact overview and the same pane model as lazygit.
- **Relevance to a forge client:** Medium. lazydocker shows the lazygit layout applied to a list of running things with logs, which is close to a CI runner view.
- **How to try it:** `brew install lazydocker`, `scoop install lazydocker`, or `go install github.com/jesseduffield/lazydocker@latest`.

### 11. lnav (Logfile Navigator)

- **Description:** A log viewer that merges, filters and queries log files, with SQL support.
- **Language and library:** C++, ncurses.
- **Project:** https://lnav.org (source: https://github.com/tstack/lnav)
- **Quotes:**
  - "It has some advanced UX features, like showing previews of operations and displaying context sensitive help. For example, the preview for filtering out logs by regex is to highlight the lines that will be hidden in red." (https://news.ycombinator.com/item?id=40290612, 2024-05-07)
  - "Hands-down the most reliable source of "thank you! I wish I'd known about this tool sooner!" responses, even from v experienced sysadmins / SREs." (https://news.ycombinator.com/item?id=33974648, 2022-12-13)
  - "…love the ability to navigate a log minute by minute, interleave multiple logs within the same timeline, navigate through errors or warnings, and how easy it is to deal with spammy logs by using filter-in and filter-out." (https://news.ycombinator.com/item?id=40719605, 2024-06-18)
- **What people praise:** Users praise live previews of a filter before you apply it, context-sensitive help, and jumps between errors.
- **Relevance to a forge client:** Very high for CI logs. Previewing which lines a filter hides, and jumping to the next error, apply directly to pipeline logs.
- **How to try it:** `brew install lnav`. Other packages are listed on lnav.org.

### 12. VisiData

- **Description:** A terminal spreadsheet for exploring tabular data (CSV, JSON, SQLite and more).
- **Language and library:** Python, curses.
- **Project:** https://www.visidata.org (source: https://github.com/saulpw/visidata)
- **Quotes:**
  - "I absolutely love visidata : https://www.visidata.org It’s a data exploration tool packed with features, but my regular use case is to just pipe some json into it to get a table view" (https://news.ycombinator.com/item?id=40278363, 2024-05-06)
  - "To me it is amazing at exploring data. I wish we had that same interface on every place I'm looking at a table of data." (https://news.ycombinator.com/item?id=32443439, 2022-08-12)
- **What people praise:** Users praise one consistent table interface for every data source.
- **Relevance to a forge client:** Medium. VisiData is a reference for sortable, filterable tables, for example lists of issues or pipeline runs.
- **How to try it:** `pipx install visidata`, `uv tool install visidata` or `brew install visidata`.

### 13. Helix

- **Description:** A modal text editor with built-in language server support.
- **Language and library:** Rust.
- **Project:** https://helix-editor.com (source: https://github.com/helix-editor/helix)
- **Quotes:**
  - "One of the reasons I loved learning Helix is that it shows you the list of possible next keypresses every time you press the first key in a combo. Amazing for discoverability. It even works for user defined shortcuts!" (https://news.ycombinator.com/item?id=49482465, 2026-08-28)
  - "Helix has this small pop up that shows you the keys that you can chord and what command they perform." (https://news.ycombinator.com/item?id=32454325, 2022-08-13)
  - "I love helix because it is very fast, it supports everything it needs to, and the built-in help/which key." (https://news.ycombinator.com/item?id=43780991, 2025-04-24)
- **What people praise:** Users praise a popup that lists the next possible keys after the first key of a sequence (often called "which-key", after the Emacs package), and good defaults.
- **Relevance to a forge client:** General inspiration, but the next-key popup is a direct answer to the discoverability problem of keyboard-driven TUIs.
- **How to try it:** See https://docs.helix-editor.com/install.html.

### 14. Zellij

- **Description:** A terminal workspace (multiplexer) with panes, tabs, floating panes and layouts.
- **Language and library:** Rust.
- **Project:** https://zellij.dev (source: https://github.com/zellij-org/zellij)
- **Quotes:**
  - "My short pitch for it is that it's like tmux but the shortcuts can always be displayed (which I think is the default setup or at least one of the examples) so it's easy to get the hang of it." (https://lobste.rs/c/oxe5kg, 2024-11-01)
  - "I loved Zellij, it was the first time a terminal multiplexer felt like it added significant value without significant work from me." (https://news.ycombinator.com/item?id=41393858, 2024-08-29)
  - "I am in love with the floating panes." (https://news.ycombinator.com/item?id=39265099, 2024-02-05)
- **What people praise:** Users praise an always-visible shortcut bar, useful defaults and floating panes. Several users also criticise that Zellij takes many key combinations that other programs need (for example https://news.ycombinator.com/item?id=39261478).
- **Relevance to a forge client:** General inspiration. The status bar with current-mode shortcuts and the floating pane are both reusable patterns.
- **How to try it:** `cargo install --locked zellij`. Other methods are on zellij.dev.

### 15. fzf

- **Description:** A fuzzy finder. You pipe a list into it, type to filter, and pick an item, with an optional preview window.
- **Language and library:** Go.
- **Project:** https://github.com/junegunn/fzf
- **Quotes:**
  - "I'm constantly impressed by fzf … I greatly enjoy the speed and intuitiveness." (https://news.ycombinator.com/item?id=14401622, 2017-05-23)
  - "thanks to fzf I can declare shortcuts that will do whatever I need to do with the given email" (https://news.ycombinator.com/item?id=40283779, 2024-05-07)
- **What people praise:** Users praise speed, immediate filtering as you type, and the ability to compose it with other programs.
- **Relevance to a forge client:** High. A fuzzy picker for repositories, branches, issues and files is a core navigation pattern.
- **How to try it:** `brew install fzf`, `apt install fzf` or `pacman -S fzf`.

### 16. Atuin

- **Description:** A shell history tool with a full-screen search interface and optional sync between machines.
- **Language and library:** Rust, Ratatui.
- **Project:** https://github.com/atuinsh/atuin
- **Quotes:**
  - "Love atuin - has saved my ass many more times than I can count." (https://news.ycombinator.com/item?id=45432717, 2025-09-30)
  - "Love Atuin. Combined with VS Code tunnels, makes working on multiple machines pretty painless. Up there with ripgrep, fzf and z as one of the first things I install on a new machine." (https://news.ycombinator.com/item?id=38036719, 2023-10-27)
- **What people praise:** Users praise the tool as a whole more than the interface. One user writes "I love atuin but i am not quite as fond of the UI" (https://news.ycombinator.com/item?id=44364989), so treat Atuin as weaker evidence for interface quality.
- **Relevance to a forge client:** Low. General inspiration for search-as-you-type over a long history.
- **How to try it:** `curl --proto '=https' --tlsv1.2 -LsSf https://setup.atuin.sh | sh`.

### 17. Yazi

- **Description:** A file manager with previews, built on asynchronous I/O so that the interface does not freeze.
- **Language and library:** Rust, Ratatui.
- **Project:** https://github.com/sxyazi/yazi
- **Quotes:**
  - "I love yazi! My favorite file manager GUI or TUI. Very fast and scriptable." (https://news.ycombinator.com/item?id=46965614, 2026-02-10)
  - "excellent tui based file manager named Yazi in left pane" (https://news.ycombinator.com/item?id=47374784, 2026-03-14)
- **What people praise:** Users praise speed and scripting.
- **Relevance to a forge client:** Medium. Yazi is a reference for browsing a repository's file tree with previews.
- **How to try it:** See https://yazi-rs.github.io/docs/installation.

### 18. Harlequin

- **Description:** A SQL IDE in the terminal, with a query editor, a data catalogue and a results table.
- **Language and library:** Python, Textual.
- **Project:** https://harlequin.sh (source: https://github.com/tconbeer/harlequin)
- **Quotes:**
  - "We think so too, as an example there is harlequin, a beautiful terminal based SQL IDE." (https://news.ycombinator.com/item?id=40329439, 2024-05-11)
  - "Personally I use Harlequin, the TUI SQL tool, which works best for me." (https://news.ycombinator.com/item?id=45014706, 2025-08-25)
- **What people praise:** Users praise the look. One comment in another thread says that keyboard-only navigation in Harlequin is harder than in lazygit (https://news.ycombinator.com/item?id=46299354).
- **Relevance to a forge client:** General inspiration for a multi-pane layout built with Textual.
- **How to try it:** `uv tool install harlequin`, `pip install harlequin` or `brew install harlequin`.

### 19. Posting

- **Description:** An HTTP client in the terminal (similar to Postman).
- **Language and library:** Posting 3 (in beta) is written in Go with the Terma library. Posting 1 and 2 used Python and Textual. The quote below is about Posting 1.
- **Project:** https://posting.sh (source: https://github.com/darrenburns/posting)
- **Quotes:**
  - "This is great and feels very smooth to use. I really like the UX of it." (https://news.ycombinator.com/item?id=40927359, 2024-07-10)
- **What people praise:** Users praise smooth interaction and themes.
- **Relevance to a forge client:** Low. General inspiration for forms and request and response panes.
- **How to try it:** `brew install darrenburns/homebrew/posting@beta`, or `go install github.com/darrenburns/posting/v3/cmd/posting@latest`.

### 20. micro

- **Description:** A text editor with the keyboard shortcuts of graphical editors (Ctrl-S, Ctrl-C) and mouse support.
- **Language and library:** Go, tcell (its own fork).
- **Project:** https://micro-editor.github.io (source: https://github.com/zyedidia/micro)
- **Quotes:**
  - "The `micro` test editor is fantastic. GUI-standard keyboard shortcuts. Mouse support." (https://news.ycombinator.com/item?id=14401392, 2017-05-23)
  - "micro would have been an even better choice, the UX is impressively close to something like Sublime Text for a TUI, and very comfortable for those not used to modal editors." (https://news.ycombinator.com/item?id=44375036, 2025-06-25)
- **What people praise:** Users praise familiar shortcuts and mouse support, so that people without terminal habits can use it at once.
- **Relevance to a forge client:** General inspiration for users who do not know vim-style keys, for example when writing an issue or a comment.
- **How to try it:** `brew install micro`, `apt install micro` or `pacman -S micro`.

### 21. Grok Build

- **Description:** xAI's terminal coding agent. It is a commercial product and is not open source.
- **Language and library:** A Ratatui maintainer's comment thread states that it uses Ratatui (https://news.ycombinator.com/item?id=49401963). This was not checked against the program.
- **Project:** https://x.ai/cli (documentation: https://docs.x.ai/build/overview)
- **Quotes:**
  - "Grok Build uses your library and it has the best TUI of any app I've ever used. It has a lot of features that we take for granted in GUIs like scrollable regions, buttons, collapsible panes, and text selection." (https://news.ycombinator.com/item?id=49401963, 2026-08-22)
  - "I will say this: Grok Build has a very nice TUI! It even has... mouse rollovers/tooltips??" (https://news.ycombinator.com/item?id=49277198, 2026-08-12)
  - "Grok build already punched above its weight and is the nicest TUI" (https://news.ycombinator.com/item?id=48836377, 2026-07-08)
- **What people praise:** Users praise GUI-like widgets in a terminal: scrollable regions, buttons, collapsible panes, text selection, and mouse hover tooltips.
- **Relevance to a forge client:** Medium. It is the strongest recent example of a TUI that adopts GUI conventions, which is a design direction to compare with keyboard-only TUIs.
- **How to try it:** `curl -fsSL https://x.ai/cli/install.sh | bash` (Windows PowerShell: `irm https://x.ai/cli/install.ps1 | iex`). It needs an xAI account and a subscription.

### 22. dua-cli

- **Description:** A disk usage analyser with an interactive mode to browse and delete large files.
- **Language and library:** Rust.
- **Project:** https://github.com/Byron/dua-cli
- **Quotes:**
  - "Its interactive mode is very useful for cleaning up large swathes of files. It queries the disk in the background, dynamically updating the list of files" (https://lobste.rs/c/5fe0cf, 2024-12-11)
- **What people praise:** Users praise a list that updates while the scan continues in the background, so the user can act before the scan ends.
- **Relevance to a forge client:** General inspiration for lists that fill while data loads (for example a slow API request for issues).
- **How to try it:** `brew install dua-cli`, `cargo install dua-cli`, `scoop install dua` or `winget install Byron.dua-cli`.

## General programs

### 23. Midnight Commander

- **Description:** A two-pane file manager in the tradition of Norton Commander.
- **Language and library:** C.
- **Project:** https://midnight-commander.org
- **Quotes:**
  - "Midnight Commander and its spiritual predecessors going all the way back to Norton Commander and Volkov Commander are marvellous examples of TUI. They're intuitive, interactive, come with embedded help, and use text mode to present a sophisticated, productive interface." (https://news.ycombinator.com/item?id=14401795, 2017-05-23)
  - "I did a theme for midnight commander recently - which is imo the best TUI" (https://news.ycombinator.com/item?id=41324821, 2024-08-22)
- **What people praise:** Users praise built-in help, an interface that new users understand, and the two-pane layout.
- **Relevance to a forge client:** General inspiration. The function-key bar at the bottom of the screen is an early form of visible shortcuts.
- **How to try it:** See https://midnight-commander.org for packages. Most Linux distributions name the package `mc`.

### 24. Far Manager

- **Description:** A two-pane file manager for Windows.
- **Language and library:** C++.
- **Project:** https://www.farmanager.com (source: https://github.com/FarGroup/FarManager)
- **Quotes:**
  - "Far Manager is my favorite TUI and is the primary reason I haven't switched over to Linux yet." (https://news.ycombinator.com/item?id=14401587, 2017-05-23)
- **What people praise:** The quote states strong attachment but gives no specific reason.
- **Relevance to a forge client:** General inspiration.
- **How to try it:** Download from https://www.farmanager.com (Windows only).

### 25. htop

- **Description:** An interactive process viewer.
- **Language and library:** C, ncurses.
- **Project:** https://htop.dev
- **Quotes:**
  - "These certainly aren't forgotten, but I like: * `ranger` file manager … * `ncdu` for visualising disk usage … * `htop` process monitor … I just find them very intuitive, and information-dense while not being overwhelming." (https://news.ycombinator.com/item?id=40277082, 2024-05-06)
  - "Hopefully there is the mouse (and `htop` works wonderfully with the mouse!)." (https://lobste.rs/c/hkh2zi, 2020-04-29)
- **What people praise:** Users praise information density without clutter, and mouse support for users whose keyboard lacks easy function keys.
- **Relevance to a forge client:** General inspiration for dense status displays.
- **How to try it:** See https://htop.dev/downloads.html.

### 26. ncdu

- **Description:** A disk usage viewer that lets you browse directories by size.
- **Language and library:** C (version 1) and Zig (version 2).
- **Project:** https://dev.yorhel.nl/ncdu
- **Quotes:**
  - "`ncdu` is the single best tool I've ever found for tracking down high-disk-usage directories deep in the filesystem." (https://news.ycombinator.com/item?id=40289719, 2024-05-07)
  - The shared quote for htop above also names ncdu.
- **What people praise:** Users praise a single focused job done with a simple list.
- **Relevance to a forge client:** General inspiration.
- **How to try it:** See https://dev.yorhel.nl/ncdu.

### 27. ranger

- **Description:** A file manager with vim-style keys and file previews in columns.
- **Language and library:** Python, curses.
- **Project:** https://ranger.github.io (source: https://github.com/ranger/ranger)
- **Quotes:**
  - "It cuts the whole ls - cat - less - vim - cd workflow to a couple of keypresses and nice customizable previews in the terminal while browsing." (https://news.ycombinator.com/item?id=40295435, 2024-05-08)
  - The shared quote for htop above also names ranger.
- **What people praise:** Users praise column navigation with previews, which replaces several commands with a few keys.
- **Relevance to a forge client:** Medium for file browsing in a repository.
- **How to try it:** `pip install ranger-fm`.

### 28. aerc

- **Description:** An email client. Its documentation also covers patch review workflows that use email, as in projects that send patches by mail.
- **Language and library:** Go.
- **Project:** https://aerc-mail.org
- **Quotes:**
  - "I love aerc but I use it with my own mail server that is on the same LAN, which makes it very fast. For HTML, if the mail is too complicated for the text renderer, you can pipe it to your browser with a single key." (https://news.ycombinator.com/item?id=41327890, 2024-08-23)
  - "For email, I can suggest aerc [1]: lovely piece of software!" (https://news.ycombinator.com/item?id=33212500, 2022-10-15)
  - "I found mutt a bit intimidating to configure, where aerc and meli seem more straightforward." (https://news.ycombinator.com/item?id=32888505, 2022-09-18)
- **What people praise:** Users praise simpler setup than mutt, and single-key escape hatches to other programs.
- **Relevance to a forge client:** Medium. An inbox of notifications and threaded discussions has the same shape as an email client.
- **How to try it:** See https://aerc-mail.org for packages.

### 29. Chawan

- **Description:** A web browser for the terminal, with CSS, inline images and partial JavaScript support.
- **Language and library:** Nim.
- **Project:** https://sr.ht/~bptato/chawan/
- **Quotes:**
  - "It quickly became my favorite TUI browser. I just turned on inline image support … and I'm even more impressed." (https://lobste.rs/c/dxyazp, 2024-11-27)
  - "Chawan is great. Very customizable. Regular updates. Fast." (https://news.ycombinator.com/item?id=45834540, 2025-11-06)
- **What people praise:** Users praise inline images, speed and configuration.
- **Relevance to a forge client:** General inspiration, especially for rendering Markdown and images in a terminal.
- **How to try it:** The project page gives build instructions (it needs the Nim compiler).

### 30. musikcube

- **Description:** A music player and library manager.
- **Language and library:** C++.
- **Project:** https://github.com/clangen/musikcube
- **Quotes:**
  - "Its mouse support is quite excellent, including allowing right clicks … to bring up a menu for actions you can take on a given track." (https://lobste.rs/c/egvuce, 2020-04-29)
- **What people praise:** Users praise mouse support with context menus on right click.
- **Relevance to a forge client:** General inspiration for an optional mouse layer with context menus on list items.
- **How to try it:** `brew install musikcube`. Other packages are on the project's releases page.

### 31. superfile

- **Description:** A file manager with a multi-panel layout and a strong visual style.
- **Language and library:** Go, built with Bubble Tea.
- **Project:** https://github.com/yorukot/superfile
- **Quotes:**
  - "The UI reminds me of Superfile[1], an excellent TUI file manager." (https://news.ycombinator.com/item?id=42907323, 2025-02-02)
- **What people praise:** Users praise the visual design. The evidence is thin (one direct quote).
- **Relevance to a forge client:** General visual inspiration.
- **How to try it:** `bash -c "$(curl -sLo- https://superfile.dev/install.sh)"`, `winget install --id yorukot.superfile` or `scoop install superfile`.

### 32. micasa

- **Description:** A home maintenance tracker in the terminal.
- **Language and library:** Go, built with Bubble Tea.
- **Project:** https://micasa.dev (source: https://github.com/micasa-dev/micasa)
- **Quotes:**
  - "That is a beautiful TUI!" (https://news.ycombinator.com/item?id=47075364, 2026-02-19)
  - "My favourite in this new wave of tui apps is micasa.dev" (https://news.ycombinator.com/item?id=48628329, 2026-06-22)
- **What people praise:** Users praise the look.
- **Relevance to a forge client:** General visual inspiration from a recent Bubble Tea application.
- **How to try it:** `go install github.com/micasa-dev/micasa/cmd/micasa@latest`.

### Smaller mentions

These two programs have only one positive comment each, so they are listed briefly.

- **Bagels**, an expense tracker (Python, Textual; https://github.com/EnhancedJax/Bagels): "You have built a beautiful TUI, hats off." (https://news.ycombinator.com/item?id=42842785, 2025-01-27). Install with `uv tool install --python 3.13 bagels` or `brew install bagels`.
- **nmtui**, the NetworkManager TUI (part of NetworkManager; https://networkmanager.dev): "You can do with `nmcli`, but the TUI is much easier to use." (https://lobste.rs/c/6rngxz, 2024-11-26). It is installed with NetworkManager on many Linux distributions.

## Programs that you already named

### opencode

- **Project:** https://github.com/sst/opencode (site: https://opencode.ai)
- **Quotes:**
  - "been using opencode since it came out … and never felt like i ever had a reason to use anything else. i've tried claude code and pi and stuff but all of them just felt quite unpolished" (https://news.ycombinator.com/item?id=50527409, 2026-11-17)
  - "I am very impressed with how well it works, and the UI is beautiful." (https://news.ycombinator.com/item?id=47597933, 2026-04-01)
  - "I'd like to use Opus with OpenCode right now to combine the best TUI agent app with the best LLM." (https://news.ycombinator.com/item?id=47580728, 2026-03-30)
- **How to try it:** `curl -fsSL https://opencode.ai/v2/install | bash` or `brew install opencode`.

### Amp

No comment that praises Amp's terminal interface was found in the Hacker News or Lobsters searches. The comments that mention Amp discuss its cloud agents, not its TUI.

### Charm (company) and Bubble Tea (library)

- "I typically love things from charm bracelet. They make phenomenally good looking TUIs." (https://news.ycombinator.com/item?id=36758891, 2023-07-17)
- "it's based on the elm architecture, so it's a well thought out separation of concerns. They also consistently make beautiful things with it, so look through their other projects." (https://lobste.rs/c/jhxqyx, 2021-12-29)
- "Really anything from https://charm.land is well-polished and a joy to use." (https://news.ycombinator.com/item?id=48368223, 2026-06-02; the commenter is the author of a Bubble Tea Slack client)

### Crush (Charm's coding agent)

- "I highly recommend Crush which is built with Go The UX is definitely better because it uses the bubble tea library which is probably the best TUI framework ever" (https://news.ycombinator.com/item?id=45422146, 2025-09-30)
- Install: `brew install charmbracelet/tap/crush` or `npm install -g @charmland/crush`.

### Soft Serve (Charm's self-hosted git server with an SSH TUI)

- "All of the https://charm.sh/ tools are beautiful like this." (https://news.ycombinator.com/item?id=35332279, 2023-03-27, in the Soft Serve thread)
- Install: `brew install charmbracelet/tap/soft-serve`.
- Soft Serve is the most forge-relevant Charm app, because it serves a repository browser over SSH.

### Glow and Gum (Charm)

- Glow: "I really enjoy `glow`, it makes me smile when I use it" (https://news.ycombinator.com/item?id=41793003, 2024-10-09)
- Gum: "It's intended to be used from a normal bash script and I've found it really quite pleasant to use." (https://news.ycombinator.com/item?id=40321698, 2024-05-10)

### btop

- "Btop does all that and is available in your package manager. It also looks beautiful." (https://news.ycombinator.com/item?id=39689882, 2024-03-13)
- "btop: it’s like top, but way prettier." (https://news.ycombinator.com/item?id=40292253, 2024-05-07)
- A counterpoint: "It’s pretty, but I’m a die hard htop fan. Watching and killing processes just doesn’t seem as simple in btop." (https://news.ycombinator.com/item?id=45858225, 2025-11-08)

## Recurring themes

The counts below come from the 72 quotes in the main list (sections 1 to 32 and the smaller mentions). The quotes about the programs that you already named are not counted. One quote can count for several qualities. The classification is a judgement made for this document, not a statistical result.

| Quality that users mention | Quotes | Examples |
|---|---|---|
| A general superlative with no specific reason ("best TUI", "love it", "favourite") | 28 | jjui, k9s, tig, Midnight Commander, Far Manager |
| Easy to learn, intuitive, familiar | 12 | jjui, gitui, tig, micro, Zellij, Midnight Commander |
| Discoverability: visible shortcuts, action menus, next-key popups, context help | 12 | lazygit, gitui, Helix, Zellij, lnav, Magit |
| Speed and responsiveness, including lists that load in the background | 10 | gitui, tig, k9s, fzf, Yazi, dua-cli |
| Few keypresses, single-key actions on a selected item | 7 | jjui, k9s, Magit, gitu, ranger, aerc |
| Visual appearance ("beautiful", "pretty") | 6 | gh-dash, lazydocker, Harlequin, micasa, Bagels |
| Review and diff features: line staging, line comments, diff next to the message | 7 | tuicr, tig, Magit, gh-dash |
| Layout: stable panes, clear focus, information density, overview | 5 | lazygit, lazydocker, htop, Zellij |
| Mouse support and GUI-like widgets | 5 | Grok Build, micro, htop, musikcube |

Three observations follow from the quotes.

1. When users give a specific reason, discoverability and ease of learning are the most common reasons (12 quotes each). Users praise lazygit, gitui, Helix and Zellij because these programs show the available keys. Users criticise k9s for the opposite reason.
2. Users who praise git tools for quality almost always name a concrete action that became faster: amend an old commit (jjui), move a line between commits (lazygit), stage a single line (tig, gitui).
3. Users describe review as the missing piece. gh-dash users say that it manages pull requests but does not review them, and tuicr users praise it because it adds line comments.

## Threads and articles worth reading

- **"Ask HN: Interesting TUIs (text user interfaces), maybe forgotten ones?"** (Hacker News, 2024, about 290 comments): https://news.ycombinator.com/item?id=40273177. This is the richest thread found. It mixes modern tools (lazygit, k9s, lnav, VisiData) with older interfaces (IBM ISPF, Turbo Vision, Bloomberg Terminal) and explains what people liked about each.
- **"Ask HN: Good examples of interactive command-line user experience?"** (Hacker News, 2017): https://news.ycombinator.com/item?id=14401057. This thread covers tig, fzf, micro, Midnight Commander and Far Manager, and contains a long debate on why git's own command line has poor usability.
- **"Lazygit Turns 5: Musings on Git, TUIs, and open source"** by Jesse Duffield, the author of lazygit: https://jesseduffield.com/Lazygit-5-Years-On/ (discussion: https://news.ycombinator.com/item?id=37009879). This is a design write-up. Two of its principles: "UIs make things more discoverable so you don’t need to remember as much." and "I’d rather solve the issue of exposing state." The article argues for showing state, available actions and the effect of each action together, and for logging the git commands that the UI runs.
- **"Strace-ui, Bonsai_term, and the TUI renaissance"** (Jane Street blog, 2026): https://blog.janestreet.com/strace-ui-bonsai-term-and-the-tui-renaissance/ (discussion: https://news.ycombinator.com/item?id=48365904). The article argues that good TUIs are fast, keyboard-centric and "optimized for usefulness over flash", and it describes screenshot-style tests for TUIs.
- **"The terminal renaissance: designing beautiful TUIs in the age of AI"** (dev.to): https://dev.to/hyperb1iss/the-terminal-renaissance-designing-beautiful-tuis-in-the-age-of-ai-24do. The article recommends panels that stay in place, keyboard first with optional mouse, progressive disclosure of shortcuts (footer bar, then a `?` overlay, then full documentation), and colour that is "usable at 16 colors, beautiful at true color".
- **"Why TUIs are back"** (2026): https://wiki.alcidesfonseca.com/blog/why-tuis-are-back/ (discussions: https://news.ycombinator.com/item?id=48000028 and https://lobste.rs/s/quulrs/why_tuis_are_back). The article argues that TUIs return because native desktop toolkits declined. The Lobsters comments contain strong criticism of TUI scrolling and text selection.
- **"Stop Making TUIs"** (2026), a counterpoint: https://sockpuppet.org/blog/2026/08/20/stop-making-tuis/ (discussion with about 570 comments: https://news.ycombinator.com/item?id=49384210). The article argues that native GUIs handle scrolling, selection, images and accessibility better. The discussion contains many defences of TUIs, which are useful to understand what users value.
- **"The text mode lie: why modern TUIs are a nightmare for accessibility"** (2026): https://xogium.me/the-text-mode-lie-why-modern-tuis-are-a-nightmare-for-accessibility. A screen reader is a program that reads the screen aloud for blind users. The article explains that frameworks which redraw the whole screen (it names Ink, Bubble Tea and tcell) flood screen readers with updates. It recommends options to hide the cursor and status noise, a single vertical column for the active area, and terminal scrolling regions instead of full repaints.
- **"Ratatui – App Showcase"** (Hacker News, 2025): https://news.ycombinator.com/item?id=45830829, about https://ratatui.rs/showcase/apps/. The discussion includes a useful exchange on discoverability in TUIs compared with GUIs.
- **"gitu: A TUI Git client inspired by Magit"** (Lobsters, 2024): https://lobste.rs/s/wgbvek/gitu_tui_git_client_inspired_by_magit. Users debate whether discoverability or workflow is the main reason to use a git TUI, and compare "fluid" interfaces (Magit) with fixed-pane interfaces (lazygit).
- **"Does anyone use the mouse with terminal applications?"** (Lobsters, 2020): https://lobste.rs/s/brzfq6. The thread covers mouse support in htop, musikcube and other TUIs.
- **Curated lists** that commenters recommend: https://github.com/rothgar/awesome-tuis, https://terminaltrove.com/explore/ and https://github.com/ratatui/awesome-ratatui. These lists were not read for this research.

## Limits of this research

- **Reddit:** Reddit refused automated requests (HTTP 403 for a direct request, and the page-fetch tool also could not read old.reddit.com). The research did not try to get around this block. As a result, the list has no quotes from r/commandline, r/unixporn, r/neovim, r/rust or r/golang.
- **Mastodon and Bluesky:** These sources were not searched.
- **Textual article:** The article "7 things I've learned building a modern TUI framework" by Will McGugan returned "404 Not Found" at both known addresses. Only its Hacker News discussion is available: https://news.ycombinator.com/item?id=32331367.
- **Search bias:** Most quotes come from a keyword search of Hacker News comments. Programs with distinctive names (lazygit, k9s, jjui) are easier to find than programs with common names (tig, broot, bottom, Posting). Some programs, such as Posting and superfile, have thin evidence because of this.
- **Verification of install commands:** Install commands come from each project's README or website as fetched for this research. Where the project gives no single command, the entry points to its install page. No program was installed or run.
