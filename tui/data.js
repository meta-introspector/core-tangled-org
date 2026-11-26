const ME = "sam.tngl.sh";
const REPO = { id: "tangled.org/core", root: "~/src/tangled.org/core", path: "~/src/tangled.org/core", branch: "spindle-ws", editor: "hx" };

function seedData() {
  const ISSUES = [
    { n: 212, title: "Pipeline logs stop updating after 10k lines", state: "open", author: "mira.dev", labels: ["bug", "spindle"], age: "3h", comments: 4, assignee: ME,
      body: ["When a workflow prints more than about 10 000 lines, the log view in the appview stops receiving new lines. The run itself continues and finishes.", "", "Steps to reproduce:", "", "1. Push a workflow that runs `seq 1 20000`.", "2. Open the run while it is in progress.", "3. The view stops near line 10 000."],
      reactions: [["👍", 3], ["👀", 1]],
      thread: [
        { author: "jonas.sh", age: "2h", body: ["I see the same on knot-metrics. The spindle side still has the full log, so the problem is between spindle and the appview."], reactions: [["👍", 1]],
          replies: [
            { author: ME, age: "1h", reactions: [["🎉", 2]], body: ["The appview scanner uses the default buffer size of 64 KiB per line and stops on the first long line. Pull #341 replaces the scanner with a reader and streams over a websocket."] },
            { author: "ren.tngl.sh", age: "50m", body: ["Same on my knot. Every run stops at the same line."] },
          ] },
        { event: "labelled", author: "mira.dev", age: "2h", text: "added the label spindle" },
        { event: "linked", author: ME, age: "1h", text: "linked pull #341 spindle: stream workflow logs over websocket" },
        { author: "mira.dev", age: "40m", body: ["Confirmed: with #341 applied, a run with 50 000 lines streams to the end. Thanks @sam.tngl.sh, this also fixes #206."] },
      ] },
    { n: 210, title: "Show the merge base when a pull request is out of date", state: "open", author: "kai.tngl.sh", labels: ["feature", "appview"], age: "1d", comments: 2, body: ["The pull page should say how many commits the target branch moved since the last round."], thread: [] },
    { n: 208, title: "Support SSH certificates for knot authentication", state: "open", author: "kai.tngl.sh", labels: ["feature", "knot"], age: "2d", comments: 7, body: ["Teams that already issue SSH certificates want to push to a knot without adding every key to their profile."], thread: [] },
    { n: 206, title: "Spindle ignores the timeout set in the workflow file", state: "open", author: "ren.tngl.sh", labels: ["bug", "spindle"], age: "3d", comments: 1, body: ["A workflow with `timeout: 5m` runs for the default hour."], thread: [] },
    { n: 204, title: "Label colours are unreadable in dark mode", state: "open", author: "lou.tngl.sh", labels: ["bug", "web"], age: "4d", comments: 3, body: ["Light label colours have almost no contrast on the dark background."], thread: [] },
    { n: 201, title: "Allow more than one default reviewer per repository", state: "open", author: ME, labels: ["feature"], age: "6d", comments: 0, body: ["Collaborators want a review from either of two maintainers."], thread: [] },
    { n: 199, title: "Knot does not report disk usage per repository", state: "open", author: "ren.tngl.sh", labels: ["knot"], age: "1w", comments: 5, body: ["Operators need per-repository disk usage to plan storage."], thread: [] },
    { n: 197, title: "Notifications page loads every notification at once", state: "completed", author: "jonas.sh", labels: ["bug", "appview"], age: "2w", comments: 6, body: ["The page requests all notifications without a limit."], thread: [] },
    { n: 190, title: "Commit signatures from SSH keys are shown as unverified", state: "closed", author: "mira.dev", labels: ["bug"], age: "3w", comments: 9, body: ["Signatures made with an SSH key that is on the profile show as unverified."], thread: [] },
  ];
  const DIFF = [
    { path: "spindle/engine/logs.go", add: 18, del: 5, lines: [
      "@@ -41,12 +41,25 @@ func (e *Engine) StreamLogs(ctx context.Context, id string) error {",
      " \tf, err := os.Open(e.logPath(id))", " \tif err != nil {", " \t\treturn err", " \t}", " \tdefer f.Close()",
      "-\tscanner := bufio.NewScanner(f)", "-\tfor scanner.Scan() {", "-\t\te.out <- scanner.Text()", "-\t}",
      "+\tr := bufio.NewReaderSize(f, 64*1024)", "+\tfor {", "+\t\tline, err := r.ReadString('\\n')", "+\t\tif len(line) > 0 {", "+\t\t\te.out <- LogLine{ID: id, Text: line}", "+\t\t}", "+\t\tif err == io.EOF {", "+\t\t\tif e.finished(id) {", "+\t\t\t\treturn nil", "+\t\t\t}", "+\t\t\ttime.Sleep(200 * time.Millisecond)", "+\t\t\tcontinue", "+\t\t}", "+\t\tif err != nil {", "+\t\t\treturn err", "+\t\t}", "+\t}",
      "-\treturn scanner.Err()", " }"] },
    { path: "spindle/server/ws.go", add: 21, del: 0, lines: [
      "@@ -0,0 +1,21 @@", "+package server", "+", "+import (", "+\t\"net/http\"", "+", "+\t\"nhooyr.io/websocket\"", "+)", "+",
      "+func (s *Server) logsWS(w http.ResponseWriter, r *http.Request) {", "+\tc, err := websocket.Accept(w, r, nil)", "+\tif err != nil {", "+\t\treturn", "+\t}", "+\tdefer c.CloseNow()", "+", "+\tid := r.PathValue(\"run\")", "+\tfor line := range s.engine.Subscribe(r.Context(), id) {", "+\t\tc.Write(r.Context(), websocket.MessageText, line.JSON())", "+\t}", "+}"] },
    { path: "appview/pipelines/logs.go", add: 4, del: 9, lines: [
      "@@ -88,15 +88,10 @@ func (h *Handler) Logs(w http.ResponseWriter, r *http.Request) {",
      " \trun := h.runFromRequest(r)", "-\tresp, err := http.Get(h.spindleURL(run) + \"/logs\")", "-\tif err != nil {", "-\t\th.error(w, err)", "-\t\treturn", "-\t}", "-\tdefer resp.Body.Close()", "-\tscanner := bufio.NewScanner(resp.Body)", "-\tfor scanner.Scan() {", "-\t\th.send(w, scanner.Text())",
      "+\tws := h.spindleWS(run)", "+\tfor line := range ws.Lines(r.Context()) {", "+\t\th.send(w, line)", "+\t}", " \t}", " }"] },
  ];
  const PULLS = [
    { n: 341, title: "spindle: stream workflow logs over websocket", state: "open", author: "mira.dev", round: 3, ci: "success", target: "master", source: "spindle-ws", age: "1h", comments: 5, add: 43, del: 14, review: "waiting on you",
      body: ["Spindle now streams logs to the appview over a websocket instead of the appview polling the whole log file. Fixes #212.", "", "The reader uses a 64 KiB buffer, so long lines no longer stop the stream."],
      files: DIFF,
      comments: { "spindle/engine/logs.go:20": [{ author: "jonas.sh", age: "3h", body: "Could this use fsnotify instead of polling? 200ms adds up with many runs." }, { author: "mira.dev", age: "2h", body: "fsnotify does not work on the overlay mounts spindle uses. I will add a note in the code." }] },
      rounds: [
        { n: 1, age: "4d", commits: 3, add: 52, del: 11, list: [{ sha: "a1f3c92", msg: "spindle: add a websocket endpoint for logs", age: "4d" }, { sha: "7be20d4", msg: "spindle: stream log lines from the engine", age: "4d" }, { sha: "c05e9a1", msg: "appview: read logs from the websocket", age: "4d" }] },
        { n: 2, age: "2d", commits: 2, add: 47, del: 14, list: [{ sha: "5d81b7e", msg: "spindle: stream workflow logs over websocket", age: "2d" }, { sha: "f29c0a3", msg: "appview: drop the log polling loop", age: "2d" }] },
        { n: 3, age: "1h", commits: 2, add: 43, del: 14, list: [{ sha: "e02b6c4", msg: "spindle: stream workflow logs over websocket", age: "1h" }, { sha: "9a4d1f8", msg: "spindle: read lines with a 64 KiB buffer", age: "1h" }] },
      ],
      discussion: [
        { author: "jonas.sh", age: "50m", body: ["Tested on my knot with a run that prints 80 000 lines. The view follows the whole run now."], reactions: [["🎉", 1]], replies: [{ author: "mira.dev", age: "45m", body: ["Thanks. I will squash the commits before the merge."] }] },
        { author: "ren.tngl.sh", age: "30m", body: ["Can we keep the polling path behind a flag for one release? Some knots still run an old spindle."] },
      ],
      checks: [{ name: "build", status: "success", dur: "1m 31s" }, { name: "test", status: "success", dur: "58s" }, { name: "lint", status: "success", dur: "22s" }] },
    { n: 338, title: "appview: paginate notifications", state: "open", author: ME, round: 1, ci: "failed", target: "master", source: "appview-notif-page", age: "25m", comments: 0, add: 64, del: 12, review: "no review yet", body: ["Loads 50 notifications at a time. Fixes #197."], files: DIFF.slice(2), comments: {}, rounds: [{ n: 1, age: "25m", commits: 1, add: 64, del: 12 }], checks: [{ name: "build", status: "success", dur: "1m 12s" }, { name: "test", status: "failed", dur: "52s" }, { name: "lint", status: "success", dur: "18s" }] },
    { n: 336, title: "web: render label colours with enough contrast", state: "open", author: "lou.tngl.sh", round: 2, ci: "running", target: "master", source: "label-contrast", age: "3h", comments: 3, add: 88, del: 41, review: "changes discussed", body: ["Computes a text colour for each label. Fixes #204."], files: DIFF.slice(0, 1), comments: {}, rounds: [], checks: [] },
    { n: 333, title: "knotserver: serve git LFS objects", state: "open", author: "ren.tngl.sh", round: 2, ci: "blocked", target: "master", source: "fork ren.tngl.sh/core", age: "2d", comments: 8, add: 298, del: 2, review: "CI needs approval", body: ["Adds the LFS batch API to the knot."], files: DIFF.slice(1, 2), comments: {}, rounds: [], checks: [] },
    { n: 329, title: "appview: show the merge base on out-of-date pulls", state: "open", author: "kai.tngl.sh", round: 1, ci: "success", target: "master", source: "merge-base", age: "4d", comments: 1, add: 37, del: 6, review: "approved by jonas.sh", body: ["Fixes #210."], files: DIFF.slice(0, 1), comments: {}, rounds: [], checks: [] },
    { n: 325, title: "spindle: honour the workflow timeout", state: "merged", author: "ren.tngl.sh", round: 2, ci: "success", target: "master", source: "wf-timeout", age: "5d", comments: 4, add: 21, del: 3, review: "merged by mira.dev", body: ["Fixes #206."], files: DIFF.slice(0, 1), comments: {}, rounds: [], checks: [] },
    { n: 321, title: "knotserver: report disk usage per repository", state: "closed", author: "jonas.sh", round: 1, ci: "failed", target: "master", source: "disk-usage", age: "1w", comments: 2, add: 140, del: 9, review: "closed without merge", body: ["Superseded by #330."], files: DIFF.slice(0, 1), comments: {}, rounds: [], checks: [] },
  ];
  const RUNS = [
    { sha: "c91e0d2", status: "failed", trigger: "pull #338", branch: "appview-notif-page", msg: "appview: paginate notifications", dur: "2m 04s", age: "25m", workflows: [{ name: "build", status: "success", dur: "1m 12s" }, { name: "test", status: "failed", dur: "52s" }, { name: "lint", status: "success", dur: "18s" }] },
    { sha: "8d02f7a", status: "running", trigger: "pull #336", branch: "label-contrast", msg: "web: render label colours with enough contrast", dur: "1m 30s", age: "2m", workflows: [{ name: "build", status: "success", dur: "1m 02s" }, { name: "test", status: "running", dur: "28s" }, { name: "lint", status: "pending", dur: "" }] },
    { sha: "e02b6c4", status: "success", trigger: "pull #341", branch: "spindle-ws", msg: "spindle: stream workflow logs over websocket", dur: "2m 51s", age: "58m", workflows: [{ name: "build", status: "success", dur: "1m 31s" }, { name: "test", status: "success", dur: "58s" }, { name: "lint", status: "success", dur: "22s" }] },
    { sha: "3aa77e3", status: "success", trigger: "push", branch: "master", msg: "web/timeline: drop the blog feed fallback", dur: "3m 12s", age: "2h", workflows: [{ name: "build", status: "success", dur: "1m 40s" }, { name: "test", status: "success", dur: "1m 02s" }, { name: "lint", status: "success", dur: "30s" }] },
    { sha: "b41d9a0", status: "blocked", trigger: "pull #333", branch: "fork ren.tngl.sh/core", msg: "knotserver: serve git LFS objects", dur: "", age: "2d", workflows: [{ name: "build", status: "blocked", dur: "" }, { name: "test", status: "blocked", dur: "" }] },
    { sha: "9458d9f", status: "success", trigger: "push", branch: "master", msg: "web/timeline: fetch the blog feed over the network", dur: "3m 05s", age: "3h", workflows: [{ name: "build", status: "success", dur: "1m 38s" }, { name: "test", status: "success", dur: "1m 00s" }, { name: "lint", status: "success", dur: "27s" }] },
    { sha: "0c4e2f1", status: "cancelled", trigger: "push", branch: "spindle-retry", msg: "spindle: retry engine start once on a cold cache", dur: "14s", age: "2d", workflows: [{ name: "build", status: "cancelled", dur: "14s" }] },
    { sha: "cedad86", status: "failed", trigger: "push", branch: "master", msg: "web/pipelines: align pipeline row metadata", dur: "1m 48s", age: "5h", workflows: [{ name: "build", status: "success", dur: "1m 20s" }, { name: "lint", status: "failed", dur: "28s" }] },
  ];
  const LOG = {
    run: RUNS[0], workflow: "test",
    steps: [
      { name: "Set up spindle", status: "success", dur: "3s", lines: ["engine: nixery", "image: nixery.dev/shell/go/git", "pulled in 1.8s"] },
      { name: "Clone c91e0d2", status: "success", dur: "2s", lines: ["git fetch --depth 1 origin c91e0d2", "HEAD is now at c91e0d2 appview: paginate notifications"] },
      { name: "Download modules", status: "success", dur: "11s", lines: ["go mod download", "downloaded 84 modules"] },
      { name: "go test ./...", status: "failed", dur: "36s", open: true, lines: [
        "ok   tangled.org/core/knotserver            1.204s",
        "ok   tangled.org/core/knotserver/git        0.412s",
        "ok   tangled.org/core/spindle/engine        0.881s",
        "ok   tangled.org/core/spindle/server        0.233s",
        "=== RUN   TestNotificationsPage",
        "=== RUN   TestNotificationsPage/first_page",
        "=== RUN   TestNotificationsPage/second_page",
        "    notify_test.go:58: got 50 notifications, want 51",
        "    notify_test.go:59: cursor did not advance past the last item",
        "--- FAIL: TestNotificationsPage (0.02s)",
        "    --- PASS: TestNotificationsPage/first_page (0.01s)",
        "    --- FAIL: TestNotificationsPage/second_page (0.01s)",
        "FAIL",
        "FAIL tangled.org/core/appview/notify        0.314s",
        "ok   tangled.org/core/appview/pipelines     0.522s",
        "ok   tangled.org/core/appview/pulls         0.701s",
        "FAIL",
        "exit status 1"] },
    ],
  };
  const NOTIFS = [
    { unread: true, kind: "comment", who: "jonas.sh", what: "pull #341", title: "spindle: stream workflow logs over websocket", repo: "tangled.org/core", age: "12m", excerpt: "Could this use fsnotify instead of polling? 200ms adds up with many runs.", target: "review" },
    { unread: true, kind: "ci", who: "spindle", what: "pull #338", title: "appview: paginate notifications", repo: "tangled.org/core", age: "23m", excerpt: "test failed: TestNotificationsPage/second_page", target: "log" },
    { unread: true, kind: "review", who: "kai.tngl.sh", what: "pull #338", title: "appview: paginate notifications", repo: "tangled.org/core", age: "40m", excerpt: "", target: "review" },
    { unread: true, kind: "issue", who: "ren.tngl.sh", what: "issue #14", title: "Module fails when the git user already exists", repo: "sam.tngl.sh/knot-deploy", age: "1d", excerpt: "useradd: user 'git' already exists on hosts that run gitea.", target: "issue" },
    { unread: false, kind: "merged", who: "mira.dev", what: "pull #325", title: "spindle: honour the workflow timeout", repo: "tangled.org/core", age: "5h", excerpt: "merged into master", target: "review" },
    { unread: false, kind: "mention", who: "lou.tngl.sh", what: "issue #204", title: "Label colours are unreadable in dark mode", repo: "tangled.org/core", age: "1d", excerpt: "@sam.tngl.sh can you check the contrast ratios?", target: "issue" },
    { unread: false, kind: "star", who: "kai.tngl.sh", what: "knot-deploy", title: "NixOS module and scripts for running a knot", repo: "sam.tngl.sh/knot-deploy", age: "2d", excerpt: "", target: null },
    { unread: false, kind: "comment", who: "ren.tngl.sh", what: "issue #208", title: "Support SSH certificates for knot authentication", repo: "tangled.org/core", age: "3d", excerpt: "The knot could accept any certificate signed by a CA listed in the repository settings.", target: "issue" },
    { unread: false, kind: "closed", who: "jonas.sh", what: "issue #197", title: "Notifications page loads every notification at once", repo: "tangled.org/core", age: "2w", excerpt: "closed as completed", target: "issue" },
  ];
  const FILES = ["README.md", "flake.nix", "go.mod", "appview/server.go", "appview/pipelines/handler.go", "appview/pipelines/logs.go", "appview/notify/notify.go", "appview/notify/notify_test.go", "appview/pulls/pulls.go", "appview/pulls/rounds.go", "knotserver/git.go", "knotserver/routes.go", "knotserver/ssh.go", "spindle/engine/engine.go", "spindle/engine/logs.go", "spindle/server/server.go", "spindle/server/ws.go", "web/src/app.html", "web/src/theme.css", "docs/hosting.md", "docs/spindle.md"];
  const SETTINGS = [
    { group: "Account", items: [
      { key: "account", label: "Signed in as", kind: "info", value: "@" + ME, help: "Sign-in uses your PDS through OAuth. The token is stored in the system keyring." },
      { key: "pds", label: "Server", kind: "info", value: "bsky.social", help: "The PDS that holds your Tangled records." },
    ] },
    { group: "Repository", items: [
      { key: "detect", label: "Detect the repository from the folder", kind: "toggle", value: true, help: "Read the git remote of the folder where the client starts." },
      { key: "remote", label: "Remote to use", kind: "choice", value: "origin", options: ["origin", "upstream", "ask"], help: "Which remote points at the Tangled repository." },
    ] },
    { group: "Editor", items: [
      { key: "editor", label: "Open files with", kind: "text", value: "$EDITOR (hx)", help: "The command that opens a file. {file} and {line} are replaced." },
      { key: "pager", label: "Write long comments in the editor", kind: "toggle", value: false, help: "Open $EDITOR instead of the comment box." },
    ] },
    { group: "Appearance", items: [
      { key: "theme", label: "Theme", kind: "choice", value: "Follow the terminal", options: ["Follow the terminal", "Dark", "Light"], help: "Follow the terminal asks the terminal for its background colour." },
      { key: "avatars", label: "Profile pictures", kind: "choice", value: "Automatic", options: ["Automatic", "Never"], help: "Automatic shows profile pictures in terminals that support the kitty graphics protocol, such as kitty, Ghostty and WezTerm." },
      { key: "pullLayout", label: "Pull request layout", kind: "choice", value: "One page", options: ["One page", "Tabs"], help: "One page shows the description, discussion, commits and changes in one scroll. Tabs shows one of them at a time." },
      { key: "diff", label: "Diff layout", kind: "choice", value: "Automatic", options: ["Automatic", "Unified", "Side by side"], help: "Automatic shows side by side above 160 columns." },
      { key: "dates", label: "Dates", kind: "choice", value: "Relative", options: ["Relative", "Absolute"], help: "Relative shows 3h ago; absolute shows 2026-11-24 14:02." },
      { key: "motion", label: "Animations", kind: "toggle", value: true, help: "Spinners and fades. Turn off for screen readers or slow links." },
    ] },
    { group: "Notifications", items: [
      { key: "n-review", label: "Review requests", kind: "toggle", value: true, help: "" },
      { key: "n-ci", label: "Failed pipelines on my pulls", kind: "toggle", value: true, help: "" },
      { key: "n-comment", label: "Comments on threads I follow", kind: "toggle", value: true, help: "" },
      { key: "n-star", label: "Stars on my repositories", kind: "toggle", value: false, help: "" },
    ] },
  ];
  return { ISSUES, PULLS, RUNS, LOG, NOTIFS, FILES, SETTINGS };
}
