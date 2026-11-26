function createTui(opts = {}) {
const SIZES = { "100x30": [100, 30], "120x36": [120, 36], "160x45": [160, 45] };
const LAYOUTS = {
  1: "The section switcher is a column on the left. The current section expands into a tree that shows where you are and the tabs of the current screen. It uses about 24 columns at all times, so diffs and logs get less width.",
  2: "The section switcher is one line at the top, and the tabs of the current screen are on the line below it. Content gets the full terminal width, which suits diffs and logs.",
  3: "The section switcher is a narrow column on the left, and the tabs of the current screen are a bar above the content. The switcher works like a navigation bar.",
};

const ME = "sam.tngl.sh";

function seed() {
  const REPOS = [
    { id: "tangled.org/core", desc: "Tangled: git collaboration on the AT Protocol", stars: 412, rel: "collab", starred: true, local: "~/src/tangled.org/core", branch: "master", branches: ["master", "next", "spindle-ws", "appview-notif-page"], lang: "Go", updated: "2h", knot: "knot1.tangled.sh" },
    { id: "sam.tngl.sh/knot-deploy", desc: "NixOS module and scripts for running a knot", stars: 12, rel: "own", local: "~/src/sam.tngl.sh/knot-deploy", branch: "main", branches: ["main"], lang: "Nix", updated: "1d", knot: "knot.sam.tngl.sh" },
    { id: "sam.tngl.sh/dotfiles", desc: "Shell, editor and terminal configuration", stars: 3, rel: "own", local: null, branch: "main", branches: ["main", "laptop"], lang: "Shell", updated: "6d", knot: "knot.sam.tngl.sh" },
    { id: "sam.tngl.sh/tui-sketches", desc: "Prototypes for the Tangled terminal client", stars: 0, rel: "own", local: "~/src/sam.tngl.sh/tui-sketches", branch: "main", branches: ["main"], lang: "Markdown", updated: "20m", knot: "knot.sam.tngl.sh" },
    { id: "mira.dev/spindle-docker", desc: "Docker engine for spindle CI runners", stars: 58, rel: "other", starred: true, local: null, branch: "main", branches: ["main"], lang: "Go", updated: "3d", knot: "knot1.tangled.sh" },
    { id: "jonas.sh/lexicon-tools", desc: "Validate atproto lexicons and generate code from them", stars: 23, rel: "other", starred: true, local: null, branch: "main", branches: ["main"], lang: "Rust", updated: "1w", knot: "knot.jonas.sh" },
    { id: "kai.tngl.sh/patchwork", desc: "Turn emailed patches into Tangled pull requests", stars: 91, rel: "other", local: null, branch: "main", branches: ["main"], lang: "Go", updated: "4d", knot: "knot1.tangled.sh" },
    { id: "ren.tngl.sh/knot-metrics", desc: "Prometheus exporter for knot servers", stars: 17, rel: "other", local: null, branch: "main", branches: ["main"], lang: "Go", updated: "2w", knot: "knot1.tangled.sh" },
  ];
  const ISSUES = [
    { repo: "tangled.org/core", n: 212, title: "Pipeline logs stop updating after 10k lines", state: "open", author: "mira.dev", labels: ["bug", "spindle"], age: "3h", rel: ["participating", "onmine"],
      body: ["When a workflow prints more than about 10 000 lines, the log view in the", "appview stops receiving new lines. The run itself continues and finishes.", "", "Steps to reproduce:", "1. Push a workflow that runs `seq 1 20000`.", "2. Open the run while it is in progress.", "3. The view stops near line 10 000."],
      thread: [{ author: "jonas.sh", age: "2h", body: ["I see the same on knot-metrics. The spindle side still has the full log."] }, { author: ME, age: "1h", body: ["The appview scanner uses the default buffer size. Pull #341 changes this."] }] },
    { repo: "tangled.org/core", n: 208, title: "Support SSH certificates for knot authentication", state: "open", author: "kai.tngl.sh", labels: ["feature", "knot"], age: "2d", rel: ["onmine"],
      body: ["Teams that already issue SSH certificates want to push to a knot", "without adding every key to their profile."], thread: [] },
    { repo: "tangled.org/core", n: 205, title: "Terminal client: read-only repository browsing", state: "open", author: ME, labels: ["tui"], age: "5d", rel: ["created", "onmine"],
      body: ["Browse files, commits and README of any repository without cloning it.", "Clone on demand from the same screen."], thread: [{ author: "ren.tngl.sh", age: "4d", body: ["Would this use the knot's archive endpoint or plain git fetch?"] }] },
    { repo: "sam.tngl.sh/knot-deploy", n: 14, title: "Module fails when the git user already exists", state: "open", author: "ren.tngl.sh", labels: ["bug"], age: "1d", rel: ["onmine"], body: ["`useradd: user 'git' already exists` on hosts that run gitea."], thread: [] },
    { repo: "mira.dev/spindle-docker", n: 9, title: "Cache nix store between workflow runs", state: "open", author: ME, labels: ["feature"], age: "1w", rel: ["created"], body: ["Each run downloads the full closure. A shared volume would save minutes."], thread: [] },
    { repo: "tangled.org/core", n: 197, title: "Notifications page loads every notification at once", state: "closed", author: "jonas.sh", labels: ["bug", "appview"], age: "2w", rel: ["participating", "onmine"], body: ["The page requests all notifications without a limit."], thread: [] },
  ];
  const DIFF_341 = [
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
    { repo: "tangled.org/core", n: 341, title: "spindle: stream workflow logs over websocket", state: "open", author: "mira.dev", round: 3, ci: "success", target: "master", source: "spindle-ws", age: "1h", rel: ["participating", "onmine"], files: DIFF_341,
      comments: { "spindle/engine/logs.go:20": [{ author: "jonas.sh", body: "Could this use fsnotify instead of polling? 200ms adds up with many runs." }, { author: "mira.dev", body: "fsnotify does not work on the overlay mounts spindle uses. I will add a note." }] },
      body: ["Spindle now streams logs to the appview over a websocket instead of the", "appview polling the whole log file. Fixes #212.", "", "The reader uses a 64 KiB buffer, so long lines no longer stop the stream."],
      timeline: [["round", "mira.dev", "4d", "submitted round 1"], ["comment", "jonas.sh", "3d", "Please split the appview change into its own commit."], ["round", "mira.dev", "2d", "submitted round 2"], ["comment", ME, "1d", "Looks good apart from the polling interval."], ["round", "mira.dev", "1h", "submitted round 3"], ["ci", "spindle", "58m", "pipeline succeeded: build, test, lint"]],
      rounds: [["1", "4d", "3 commits", "+52 −11"], ["2", "2d", "2 commits", "+47 −14"], ["3", "1h", "2 commits", "+43 −14"]] },
    { repo: "tangled.org/core", n: 338, title: "appview: paginate notifications", state: "open", author: ME, round: 1, ci: "failed", target: "master", source: "appview-notif-page", age: "25m", rel: ["created", "onmine"], files: DIFF_341.slice(2), comments: {},
      body: ["Loads 50 notifications at a time. Fixes #197."], timeline: [["round", ME, "25m", "submitted round 1"], ["ci", "spindle", "23m", "pipeline failed: test"]], rounds: [["1", "25m", "1 commit", "+64 −12"]] },
    { repo: "tangled.org/core", n: 333, title: "knotserver: serve git LFS objects", state: "open", author: "ren.tngl.sh", round: 2, ci: "blocked", target: "master", source: "fork: ren.tngl.sh/core", age: "2d", rel: ["onmine"], files: DIFF_341.slice(1, 2), comments: {},
      body: ["Adds the LFS batch API to the knot. Objects live next to the repository."], timeline: [["round", "ren.tngl.sh", "3d", "submitted round 1"], ["round", "ren.tngl.sh", "2d", "submitted round 2"], ["ci", "spindle", "2d", "pipeline waits for approval because the pull comes from a fork"]], rounds: [["1", "3d", "4 commits", "+310 −2"], ["2", "2d", "4 commits", "+298 −2"]] },
    { repo: "sam.tngl.sh/knot-deploy", n: 6, title: "Allow an existing git user", state: "merged", author: "ren.tngl.sh", round: 1, ci: "success", target: "main", source: "fork: ren.tngl.sh/knot-deploy", age: "6h", rel: ["onmine"], files: DIFF_341.slice(0, 1), comments: {},
      body: ["Fixes #14."], timeline: [["round", "ren.tngl.sh", "1d", "submitted round 1"], ["merge", ME, "6h", "merged into main"]], rounds: [["1", "1d", "1 commit", "+8 −3"]] },
  ];
  const RUNS = [
    { id: "c91e0d2", repo: "tangled.org/core", status: "failed", trigger: "pull #338", sha: "c91e0d2", msg: "appview: paginate notifications", dur: "2m 04s", age: "25m",
      workflows: [{ name: "build", status: "success", dur: "1m 12s" }, { name: "test", status: "failed", dur: "52s" }, { name: "lint", status: "success", dur: "18s" }] },
    { id: "7f3a118", repo: "sam.tngl.sh/knot-deploy", status: "running", trigger: "push main", sha: "7f3a118", msg: "module: allow an existing git user", dur: "1m 30s", age: "2m",
      workflows: [{ name: "check", status: "success", dur: "40s" }, { name: "vm-test", status: "running", dur: "50s" }] },
    { id: "3aa77e3", repo: "tangled.org/core", status: "success", trigger: "push master", sha: "3aa77e3", msg: "web/timeline: drop the next-dev blog feed fallback", dur: "3m 12s", age: "2h",
      workflows: [{ name: "build", status: "success", dur: "1m 40s" }, { name: "test", status: "success", dur: "1m 02s" }, { name: "lint", status: "success", dur: "30s" }] },
    { id: "e02b6c4", repo: "tangled.org/core", status: "success", trigger: "pull #341", sha: "e02b6c4", msg: "spindle: stream workflow logs over websocket", dur: "2m 51s", age: "58m",
      workflows: [{ name: "build", status: "success", dur: "1m 31s" }, { name: "test", status: "success", dur: "58s" }, { name: "lint", status: "success", dur: "22s" }] },
    { id: "b41d9a0", repo: "tangled.org/core", status: "blocked", trigger: "pull #333", sha: "b41d9a0", msg: "knotserver: serve git LFS objects", dur: "–", age: "2d",
      workflows: [{ name: "build", status: "blocked", dur: "–" }, { name: "test", status: "blocked", dur: "–" }] },
    { id: "51c07ee", repo: "sam.tngl.sh/dotfiles", status: "cancelled", trigger: "push main", sha: "51c07ee", msg: "nvim: drop unused plugins", dur: "14s", age: "6d",
      workflows: [{ name: "check", status: "cancelled", dur: "14s" }] },
  ];
  const NOTIFS = [
    { unread: true, kind: "comment", who: "jonas.sh", text: "commented on pull #341: spindle: stream workflow logs over websocket", repo: "tangled.org/core", age: "12m", go: { id: "pull", repo: "tangled.org/core", n: 341, tab: 1 } },
    { unread: true, kind: "ci", who: "spindle", text: "pipeline failed on pull #338: appview: paginate notifications", repo: "tangled.org/core", age: "23m", go: { id: "run", run: "c91e0d2", wf: 1 } },
    { unread: true, kind: "new issue", who: "ren.tngl.sh", text: "opened issue #14: Module fails when the git user already exists", repo: "sam.tngl.sh/knot-deploy", age: "1d", go: { id: "issue", repo: "sam.tngl.sh/knot-deploy", n: 14 } },
    { unread: false, kind: "merged", who: ME, text: "merged pull #6: Allow an existing git user", repo: "sam.tngl.sh/knot-deploy", age: "6h", go: { id: "pull", repo: "sam.tngl.sh/knot-deploy", n: 6, tab: 0 } },
    { unread: false, kind: "star", who: "kai.tngl.sh", text: "starred your repository", repo: "sam.tngl.sh/knot-deploy", age: "2d", go: { id: "repo", repo: "sam.tngl.sh/knot-deploy" } },
    { unread: false, kind: "comment", who: "ren.tngl.sh", text: "commented on issue #205: Terminal client: read-only repository browsing", repo: "tangled.org/core", age: "4d", go: { id: "issue", repo: "tangled.org/core", n: 205 } },
    { unread: false, kind: "closed", who: "jonas.sh", text: "closed issue #197: Notifications page loads every notification at once", repo: "tangled.org/core", age: "2w", go: { id: "issue", repo: "tangled.org/core", n: 197 } },
  ];
  const COMMITS = [
    ["3aa77e3", "web/timeline: drop the next-dev blog feed fallback", "eti", "2h"],
    ["9458d9f", "web/timeline: fetch the blog feed over the network, not through the app", "eti", "3h"],
    ["cedad86", "web/pipelines: align pipeline row metadata with the run count", "eti", "5h"],
    ["45a770a", "web/pulls: show each pull's ci status in the pull list", "eti", "1d"],
    ["a197938", "web/repo: dim the commit body toggle when the body only has sign-offs", "eti", "1d"],
    ["0c4e2f1", "spindle: retry engine start once on a cold cache", "mira.dev", "2d"],
    ["d81b3a9", "knotserver: log the push certificate fingerprint", "jonas.sh", "3d"],
    ["6e05c7b", "appview: render labels in the issue list", "kai.tngl.sh", "4d"],
  ];
  return { REPOS, ISSUES, PULLS, RUNS, NOTIFS, COMMITS, drafts: {}, nextIssue: {}, nextPull: {} };
}
let D = seed();

const repoOf = (id) => D.REPOS.find((r) => r.id === id) || stubRepo(id);
function stubRepo(id) {
  const r = { id, desc: "Fetched from the network", stars: 0, rel: "other", local: null, branch: "main", branches: ["main"], lang: "", updated: "now", knot: "knot1.tangled.sh" };
  D.REPOS.push(r);
  return r;
}

function treeFor(repo) {
  const F = (name) => ({ name });
  const Dd = (name, children, open = false) => ({ name, dir: true, open, children });
  if (repo.id === "tangled.org/core") {
    return [Dd("appview", [Dd("pipelines", [F("handler.go"), F("logs.go")]), Dd("notify", [F("notify.go")]), F("server.go")]),
      Dd("knotserver", [F("git.go"), F("routes.go"), F("ssh.go")]), Dd("spindle", [Dd("engine", [F("engine.go"), F("logs.go")]), Dd("server", [F("server.go")])]),
      Dd("web", [F("package.json"), Dd("src", [F("app.html")])]), F(".gitignore"), F("flake.nix"), F("go.mod"), F("LICENSE"), F("README.md")];
  }
  if (repo.lang === "Nix") return [Dd("modules", [F("knot.nix"), F("spindle.nix")]), Dd("tests", [F("vm.nix")]), F("flake.nix"), F("flake.lock"), F("README.md")];
  return [Dd("src", [F("main.go"), F("config.go")]), F("go.mod"), F("LICENSE"), F("README.md")];
}
function fileLines(repo, path) {
  if (path.endsWith("README.md") && repo.id === "tangled.org/core") return ["# Tangled", "", "Tangled is a git collaboration platform built on the AT Protocol.", "", "## Components", "", "- appview: the web application and API", "- knotserver: a git server that you can host yourself", "- spindle: the CI runner", "- web: the frontend", "", "## Development", "", "    nix develop", "    go run ./appview", "", "See docs/ for hosting a knot or a spindle."];
  if (path.endsWith("README.md")) return ["# " + repo.id.split("/")[1], "", repo.desc + ".", "", "## Usage", "", "    nix run ."];
  if (path.endsWith(".nix")) return ["{ config, lib, pkgs, ... }:", "", "let", "  cfg = config.services.tangled.knot;", "in", "{", "  options.services.tangled.knot = {", "    enable = lib.mkEnableOption \"Tangled knot\";", "    hostname = lib.mkOption { type = lib.types.str; };", "  };", "", "  config = lib.mkIf cfg.enable {", "    users.users.git = { isSystemUser = true; group = \"git\"; };", "  };", "}"];
  if (path.endsWith(".go")) { const pkg = path.split("/").slice(-2, -1)[0] || "main"; return ["package " + pkg, "", "import (", "\t\"context\"", "\t\"fmt\"", ")", "", "type Handler struct {", "\tdb  *DB", "\tlog *Logger", "}", "", "func (h *Handler) Run(ctx context.Context) error {", "\tif err := h.db.Ping(ctx); err != nil {", "\t\treturn fmt.Errorf(\"database: %w\", err)", "\t}", "\treturn nil", "}"]; }
  return ["(" + path + ")", "", "Plain text preview."];
}
function stepsFor(run, wf) {
  const ok = (name, dur, log) => ({ name, status: "success", dur, log, open: false });
  const base = [ok("Set up spindle", "3s", ["engine: nixery", "image: nixery.dev/shell/go/git", "pulled in 1.8s"]), ok("Clone " + run.sha, "2s", ["git fetch --depth 1 origin " + run.sha, "HEAD is now at " + run.sha + " " + run.msg])];
  if (wf.status === "failed") return [...base, ok("Download modules", "11s", ["go mod download", "downloaded 84 modules"]),
    { name: "go test ./...", status: "failed", dur: "36s", open: true, log: ["ok   tangled.sh/core/knotserver  1.204s", "ok   tangled.sh/core/spindle/engine  0.881s", "--- FAIL: TestNotificationsPage (0.02s)", "    notify_test.go:58: got 50 notifications, want 51", "    notify_test.go:59: cursor did not advance past the last item", "FAIL", "FAIL tangled.sh/core/appview/notify  0.314s", "ok   tangled.sh/core/appview/pipelines  0.522s", "FAIL", "exit status 1"] }];
  if (wf.status === "running") return [...base, { name: "nixos vm test", status: "running", dur: "", open: true, log: ["building the system configuration...", "starting vm: knot-test", "knot-test # [  0.000000] Linux version 6.12"] }];
  if (wf.status === "blocked") return [{ name: "Waiting for approval", status: "blocked", dur: "", open: true, log: ["This pull request comes from a fork.", "A collaborator on the repository must approve CI before it runs."] }];
  if (wf.status === "cancelled") return [...base.slice(0, 1), { name: "nix flake check", status: "cancelled", dur: "9s", open: true, log: ["evaluating flake...", "cancelled by sam.tngl.sh"] }];
  return [...base, ok("Run " + wf.name, wf.dur, ["running " + wf.name, "done"])];
}
const STREAM = ["knot-test # starting knot on :5555", "knot-test # waiting for unit knot.service", "knot-test # knot.service is active", "machine # creating repository test/hello", "machine # git push over ssh", "knot-test # received pack, 3 objects", "machine # clone over https", "machine # comparing trees: identical", "machine # shutting down vm", "test script finished in 74.2s"];

const GLYPH = { success: "✓", failed: "✗", running: "●", pending: "○", blocked: "◇", cancelled: "–" };
const TONE = { success: "g", failed: "x", running: "y", pending: "d", blocked: "y", cancelled: "d" };

class Buf {
  constructor(w, h, skin = "wire") { this.w = w; this.h = h; this.skin = skin; this.dialog = false; this.c = Array.from({ length: h }, () => Array(w).fill(" ")); this.s = Array.from({ length: h }, () => Array(w).fill("")); }
  get modern() { return this.skin === "modern"; }
  put(x, y, str, st = "", max) {
    if (y < 0 || y >= this.h) return 0;
    const a = [...String(str).replace(/\t/g, "  ")];
    const lim = max == null ? a.length : Math.max(0, Math.min(a.length, max));
    const ownBg = /[PEID]/.test(st);
    for (let i = 0; i < lim; i++) { const xx = x + i; if (xx < 0) continue; if (xx >= this.w) break; this.c[y][xx] = a[i]; this.s[y][xx] = ownBg ? st : st + this.s[y][xx].replace(/[^PEID]/g, ""); }
    return lim;
  }
  fill(x, y, w, h, st = "") { for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const xx = x + i, yy = y + j; if (xx >= 0 && yy >= 0 && xx < this.w && yy < this.h) { this.c[yy][xx] = " "; this.s[yy][xx] = st; } } }
  restyle(x, y, w, f) { for (let i = 0; i < w; i++) { const xx = x + i; if (xx >= 0 && xx < this.w && y >= 0 && y < this.h) this.s[y][xx] = f(this.s[y][xx]); } }
  box(x, y, w, h, title, heavy) {
    if (this.modern && this.dialog) {
      this.fill(x, y - 1, w, h + 2, "P");
      if (title) this.put(x + 2, y, title, "b", w - 9);
      this.put(x + w - 5, y, "esc", "d");
      return { x: x + 2, y: y + 2, w: w - 4, h: h - 2 };
    }
    if (this.modern) {
      this.fill(x, y, w, h, "P");
      if (heavy) for (let j = 0; j < h; j++) this.put(x, y + j, "┃", "f");
      if (title) this.put(x + 2, y, title, heavy ? "b" : "d", w - 4);
      return title ? { x: x + 2, y: y + 2, w: w - 4, h: h - 3 } : { x: x + 2, y: y + 1, w: w - 4, h: h - 2 };
    }
    const [tl, tr, bl, br, hz, vt] = heavy ? ["┏", "┓", "┗", "┛", "━", "┃"] : ["┌", "┐", "└", "┘", "─", "│"];
    const st = heavy ? "" : "d";
    this.fill(x, y, w, h);
    this.put(x, y, tl + hz.repeat(w - 2) + tr, st);
    for (let j = 1; j < h - 1; j++) { this.put(x, y + j, vt, st); this.put(x + w - 1, y + j, vt, st); }
    this.put(x, y + h - 1, bl + hz.repeat(w - 2) + br, st);
    if (title) this.put(x + 2, y, " " + title + " ", "b", w - 4);
    return { x: x + 2, y: y + 1, w: w - 4, h: h - 2 };
  }
  html() {
    const esc = (ch) => (ch === "<" ? "&lt;" : ch === ">" ? "&gt;" : ch === "&" ? "&amp;" : ch);
    const out = [];
    for (let y = 0; y < this.h; y++) {
      let row = "", cur = "", buf = "";
      const flush = () => { if (buf) row += cur ? `<span class="${[...cur].map((c) => "s" + c).join(" ")}">${buf}</span>` : buf; buf = ""; };
      for (let x = 0; x < this.w; x++) {
        const st = this.s[y][x];
        if (st !== cur) { flush(); cur = st; }
        const ch = this.c[y][x];
        buf += ch.charCodeAt(0) > 126 ? `<i>${ch}</i>` : esc(ch);
      }
      flush();
      out.push(row);
    }
    return out.join("\n");
  }
}

const pad = (s, n) => { s = String(s); if (n <= 0) return ""; return s.length > n ? s.slice(0, n - 1) + "…" : s + " ".repeat(n - s.length); };
const rpad = (s, n) => { s = String(s); return s.length > n ? s.slice(0, n) : " ".repeat(n - s.length) + s; };
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
function cols(w, spec) {
  const fixed = spec.reduce((a, c) => a + (c[1] > 0 ? c[1] : 0), 0) + spec.length - 1;
  const flex = Math.max(4, w - fixed);
  const out = [];
  spec.forEach((c, i) => { const cw = c[1] > 0 ? c[1] : flex; out.push([c[3] === "r" ? rpad(c[0], cw) : pad(c[0], cw), c[2] || ""]); if (i < spec.length - 1) out.push([" ", ""]); });
  return out;
}
function drawSegs(b, x, y, w, segs) { let cx = x; for (const [t, st] of segs) { if (cx >= x + w) break; cx += b.put(cx, y, t, st || "", x + w - cx); } }
const selStyle = (focus) => (s) => (focus ? "r" : "h") + s.replace(/[drh]/g, "");
function selRow(b, x, y, w, focus = true) { b.restyle(x, y, w, selStyle(focus)); if (b.modern && focus) b.put(x - 1, y, "┃", "f"); }
function wrapText(lines, w) {
  const out = [];
  for (const line of lines) {
    if (line.length <= w) { out.push(line); continue; }
    let rest = line;
    while (rest.length > w) { let cut = rest.lastIndexOf(" ", w); if (cut <= 0) cut = w; out.push(rest.slice(0, cut)); rest = rest.slice(cut).replace(/^ /, ""); }
    out.push(rest);
  }
  return out;
}

function drawList(b, r, v, rows, opt = {}) {
  let y = r.y, h = r.h;
  if (opt.header) { drawSegs(b, r.x, y, r.w, opt.header.map(([t]) => [t, "d"])); y++; h--; }
  if (v.filtering || v.q) { b.put(r.x, r.y + r.h - 1, "/" + (v.q || "") + (v.filtering ? "▏" : "") + (v.filtering ? "" : "   Esc clears the filter"), v.filtering ? "b" : "d", r.w); h--; }
  if (!rows.length) { b.put(r.x, y + 1, opt.empty || "Nothing here.", "d", r.w); return; }
  v.sel = clamp(v.sel || 0, 0, rows.length - 1);
  v.top = v.top || 0;
  if (v.sel < v.top) v.top = v.sel;
  if (v.sel >= v.top + h) v.top = v.sel - h + 1;
  for (let i = 0; i < h && v.top + i < rows.length; i++) {
    const idx = v.top + i;
    drawSegs(b, r.x, y + i, r.w, rows[idx]);
    if (idx === v.sel) selRow(b, r.x, y + i, r.w, opt.focus !== false);
  }
  if (rows.length > h) b.put(r.x + r.w - 9, r.y + r.h - 1, rpad(`${v.sel + 1}/${rows.length}`, 9), "d");
}
function applyQ(items, v, text) { if (!v.q) return items; const q = v.q.toLowerCase(); return items.filter((x) => text(x).toLowerCase().includes(q)); }
function listNav(k, v, n, page) {
  const m = { j: 1, Down: 1, k: -1, Up: -1, "C-d": Math.floor(page / 2), "C-u": -Math.floor(page / 2), PageDown: page, PageUp: -page };
  if (k in m) { v.sel = clamp((v.sel || 0) + m[k], 0, Math.max(0, n - 1)); return true; }
  if (k === "g" || k === "Home") { v.sel = 0; return true; }
  if (k === "G" || k === "End") { v.sel = Math.max(0, n - 1); return true; }
  return false;
}
function textEdit(k, value, multiline) {
  if (k === "Backspace") return value.slice(0, -1);
  if (k === "Enter" && multiline) return value + "\n";
  if (k === "Space") return value + " ";
  if (k === "C-u") return "";
  if ([...k].length === 1) return value + k;
  return null;
}

const SECTIONS = [
  { id: "repos", n: 1, name: "Repos", root: () => ({ id: "repoList", tab: 0 }) },
  { id: "issues", n: 2, name: "Issues", root: () => ({ id: "issueList", tab: 0 }) },
  { id: "pulls", n: 3, name: "Pulls", root: () => ({ id: "pullList", tab: 0 }) },
  { id: "pipelines", n: 4, name: "Pipelines", root: () => ({ id: "runList", tab: 0 }) },
  { id: "notifs", n: 5, name: "Notifications", root: () => ({ id: "inbox", tab: 0 }) },
];
let S;
function freshState(keep) {
  const stacks = {};
  for (const s of SECTIONS) stacks[s.id] = [Object.assign({ tab: 0, sel: 0, top: 0 }, s.root())];
  S = { layout: keep?.layout || 1, skin: keep?.skin || "wire", size: keep?.size || "120x36", sec: "repos", stacks, ov: null, toast: null, toastUntil: 0 };
}
freshState();
const stack = () => S.stacks[S.sec];
const cur = () => stack()[stack().length - 1];
function push(v) { stack().push(Object.assign({ tab: 0, sel: 0, top: 0 }, v)); }
function replaceTop(v) { stack().pop(); push(v); }
function pop() { if (stack().length > 1) { stack().pop(); return true; } return false; }
function toast(t) { S.toast = t; S.toastUntil = Date.now() + 2800; }
function goSection(id) { S.sec = id; }
function openTarget(go) {
  const v = Object.assign({}, go);
  if (go.id === "repo") initRepoView(v);
  push(v);
}

const K = (k, label, fn, when) => ({ k, label, fn, when });
const SCR = {};
const repoLabel = (id) => "@" + id;

function issueRows(w, items, withRepo) {
  return items.map((i) => cols(w, [[i.state === "open" ? "○" : "●", 1, i.state === "open" ? "g" : "d"], ["#" + i.n, 5, "d"], ...(withRepo ? [[repoLabel(i.repo), 24, "d"]] : []), [i.title, -1, "b"], [i.labels.join(" "), 16, "d"], [String(i.thread.length), 3, "d", "r"], [i.author, 12, "d"], [i.age, 4, "d", "r"]]));
}
function pullRows(w, items, withRepo) {
  return items.map((p) => cols(w, [[p.state === "merged" ? "⇥" : p.state === "open" ? "○" : "●", 1, p.state === "open" ? "g" : p.state === "merged" ? "a" : "d"], ["#" + p.n, 5, "d"], ...(withRepo ? [[repoLabel(p.repo), 24, "d"]] : []), [p.title, -1, "b"], ["r" + p.round, 3, "d"], [GLYPH[p.ci] + " ci", 4, TONE[p.ci]], [p.source + " → " + p.target, 22, "d"], [p.age, 4, "d", "r"]]));
}
function runRows(w, items, withRepo) {
  return items.map((r) => cols(w, [[GLYPH[r.status], 1, (r.status === "failed" ? "b" : "") + TONE[r.status]], ...(withRepo ? [[repoLabel(r.repo), 24, "d"]] : []), [r.trigger, 12, ""], [r.sha, 7, "d"], [r.msg, -1, "b"], [r.workflows.map((f) => f.name + " " + GLYPH[f.status]).join("  "), 26, "d"], [r.dur, 7, "d", "r"], [r.age, 4, "d", "r"]]));
}
const hdr = (w, spec) => cols(w, spec.map((s) => [s[0], s[1], "d", s[2]]));

SCR.repoList = {
  name: "Repository list",
  tabs: () => ["Yours", "Starred", "On disk", "Explore"],
  crumb: () => "Repositories",
  list: true,
  items(v) {
    const t = v.tab;
    const a = D.REPOS.filter((r) => (t === 0 ? r.rel !== "other" : t === 1 ? r.starred : t === 2 ? !!r.local : r.rel === "other"));
    return applyQ(a, v, (r) => r.id + " " + r.desc);
  },
  draw(b, r, v) {
    let rr = r;
    if (v.tab === 3) { b.put(r.x, r.y, "Press o to open any repository by its address, for example @kai.tngl.sh/patchwork.", "d", r.w); rr = { ...r, y: r.y + 2, h: r.h - 2 }; }
    if (v.tab === 2) { b.put(r.x, r.y, "Clones live under ~/src/<handle>/<repo>. The client reads them from disk.", "d", r.w); rr = { ...r, y: r.y + 2, h: r.h - 2 }; }
    const items = this.items(v);
    const spec = (x) => [[x ? (x.local ? "●" : "○") : " ", 1], [x ? repoLabel(x.id) : "Repository", 30, x ? "b" : ""], [x ? x.desc : "Description", -1], [x ? x.lang : "Lang", 8, "d"], [x ? "★ " + x.stars : "Stars", 6, "d", "r"], [x ? x.updated : "Upd", 4, "d", "r"]];
    drawList(b, rr, v, items.map((x) => cols(rr.w, spec(x))), { header: hdr(rr.w, spec(null).map((s) => [s[0], s[1], s[3]])), empty: "No repositories match." });
  },
  keys: [
    K(["Enter", "l", "Right"], "Open the repository", (v) => { const x = SCR.repoList.items(v)[v.sel]; if (x) { const nv = { id: "repo", repo: x.id }; initRepoView(nv); push(nv); } }),
    K(["c"], "Clone to disk", (v) => { const x = SCR.repoList.items(v)[v.sel]; if (x) openClone(x); }),
    K(["s"], "Star or unstar", (v) => { const x = SCR.repoList.items(v)[v.sel]; if (x) { x.starred = !x.starred; x.stars += x.starred ? 1 : -1; toast((x.starred ? "Starred " : "Unstarred ") + repoLabel(x.id)); } }),
    K(["o"], "Open a repository by address", () => promptOpenRepo()),
    K(["/"], "Filter the list", (v) => { v.filtering = true; v.q = ""; }),
  ],
  notes: {
    purpose: "Pick a repository to work in. The tabs separate your own repositories, starred ones, the ones cloned on this computer, and any other repository on the network.",
    from: "Press 1 or F1 from anywhere. This is also the start screen when you run the client outside a cloned repository.",
    questions: ["Should the client open straight into the current repository when you start it inside a clone, like tig or lazygit do?", "Does the Explore tab need search across the network, or is opening by address enough for a first version?"],
  },
};

function initRepoView(v) { const R = repoOf(v.repo); v.tree = treeFor(R); v.tab = v.tab || 0; v.sel = 0; v.top = 0; if (!R.local) v.fetchUntil = Date.now() + 900; }
function flatTree(nodes, depth = 0, base = "", out = []) {
  for (const n of nodes) { const path = base + n.name; out.push({ n, depth, path }); if (n.dir && n.open) flatTree(n.children, depth + 1, path + "/", out); }
  return out;
}
const repoIssues = (id) => D.ISSUES.filter((i) => i.repo === id);
const repoPulls = (id) => D.PULLS.filter((p) => p.repo === id);
const repoRuns = (id) => D.RUNS.filter((r) => r.repo === id);
SCR.repo = {
  name: "Repository",
  tabs: () => ["Files", "Commits", "Issues", "Pulls", "Pipelines"],
  crumb: (v) => repoLabel(v.repo),
  list: true,
  context: (v) => { const R = repoOf(v.repo); return `${repoLabel(R.id)} · ${R.branch} · ${R.local ? "on disk" : "remote, read-only"}`; },
  items(v) {
    const id = v.repo;
    return [() => flatTree(v.tree), () => (id === "tangled.org/core" ? D.COMMITS : D.COMMITS.slice(5)), () => repoIssues(id), () => repoPulls(id), () => repoRuns(id)][v.tab]();
  },
  draw(b, r, v) {
    const R = repoOf(v.repo);
    b.put(r.x, r.y, repoLabel(R.id), "b");
    b.put(r.x + R.id.length + 3, r.y, `on ${R.knot}   branch ${R.branch} ▾   ★ ${R.stars}${R.starred ? " (starred)" : ""}`, "d", r.w - R.id.length - 3);
    b.put(r.x, r.y + 1, R.local ? `● On disk at ${R.local}. Files open in your editor with e.` : "○ Remote and read-only. Files load from the knot as you open them. Press c to clone.", R.local ? "" : "d", r.w);
    const body = { x: r.x, y: r.y + 3, w: r.w, h: r.h - 3 };
    if (v.fetchUntil && Date.now() < v.fetchUntil) {
      const sp = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"[Math.floor(Date.now() / 90) % 10];
      b.put(body.x, body.y + 1, sp + " Fetching the tree of " + R.branch + " from " + R.knot + "…", "", body.w);
      return;
    }
    if (v.tab === 0) {
      const tw = Math.min(36, Math.floor(body.w * 0.36));
      const left = b.box(body.x, body.y, tw, body.h, "Tree", true);
      const items = this.items(v);
      drawList(b, left, v, items.map((e) => [[" ".repeat(e.depth * 2) + (e.n.dir ? (e.n.open ? "▾ " : "▸ ") + e.n.name + "/" : "  " + e.n.name), e.n.dir ? "b" : ""]]));
      const sel = items[v.sel];
      const right = b.box(body.x + tw + 1, body.y, body.w - tw - 1, body.h, sel && !sel.n.dir ? sel.path : "README.md");
      const lines = sel && !sel.n.dir ? fileLines(R, sel.path) : sel && sel.n.dir ? [`${sel.path}/`, "", ...sel.n.children.map((c) => (c.dir ? "  " + c.name + "/" : "  " + c.name)), "", "Enter opens the folder. l opens it, h closes it."] : fileLines(R, "README.md");
      lines.slice(0, right.h).forEach((l, i) => b.put(right.x, right.y + i, l, sel && sel.n.dir ? (i === 0 ? "b" : "d") : "", right.w));
      return;
    }
    if (v.tab === 1) {
      const spec = (c) => [[c ? c[0] : "Commit", 7, "d"], [c ? c[1] : "Message", -1, c ? "b" : ""], [c ? c[2] : "Author", 12, "d"], [c ? c[3] : "Age", 4, "d", "r"]];
      drawList(b, body, v, this.items(v).map((c) => cols(body.w, spec(c))), { header: hdr(body.w, spec(null).map((s) => [s[0], s[1], s[3]])) });
      return;
    }
    if (v.tab === 2) return drawList(b, body, v, issueRows(body.w, this.items(v), false), { empty: "No issues. Press n to open one." });
    if (v.tab === 3) return drawList(b, body, v, pullRows(body.w, this.items(v), false), { empty: "No pull requests. Press n to open one." });
    if (v.tab === 4) return drawList(b, body, v, runRows(body.w, this.items(v), false), { empty: "No pipeline runs." });
  },
  keys: [
    K(["Enter"], "Open the selected item", (v) => {
      const x = SCR.repo.items(v)[v.sel]; if (!x) return;
      if (v.tab === 0) { if (x.n.dir) x.n.open = !x.n.open; else push({ id: "file", repo: v.repo, path: x.path }); }
      if (v.tab === 1) push({ id: "commit", repo: v.repo, sha: x[0], msg: x[1], author: x[2] });
      if (v.tab === 2) push({ id: "issue", repo: x.repo, n: x.n });
      if (v.tab === 3) push({ id: "pull", repo: x.repo, n: x.n });
      if (v.tab === 4) push({ id: "run", run: x.id, wf: firstBad(x) });
    }),
    K(["l", "Right"], "Open a folder", (v) => { const x = SCR.repo.items(v)[v.sel]; if (x?.n?.dir) x.n.open = true; else if (x?.n) push({ id: "file", repo: v.repo, path: x.path }); }, (v) => v.tab === 0),
    K(["h", "Left"], "Close a folder, or go to its parent", (v) => { const items = SCR.repo.items(v); const x = items[v.sel]; if (x?.n?.dir && x.n.open) { x.n.open = false; return; } for (let i = v.sel - 1; i >= 0; i--) if (items[i].depth < x.depth) { v.sel = i; return; } }, (v) => v.tab === 0),
    K(["c"], "Clone to disk", (v) => { const R = repoOf(v.repo); if (R.local) toast("Already on disk at " + R.local); else openClone(R); }),
    K(["b"], "Switch branch", (v) => { const R = repoOf(v.repo); openPick("Switch branch", R.branches, R.branches.indexOf(R.branch), (i) => { R.branch = R.branches[i]; toast("Showing " + R.branch); }); }),
    K(["n"], "New issue or pull request", (v) => { if (v.tab === 3) push(newPullView(v.repo)); else push(newIssueView(v.repo)); }),
    K(["s"], "Star or unstar", (v) => { const R = repoOf(v.repo); R.starred = !R.starred; R.stars += R.starred ? 1 : -1; toast((R.starred ? "Starred " : "Unstarred ") + repoLabel(R.id)); }),
    K(["y"], "Copy the clone address", (v) => toast("Copied git@" + repoOf(v.repo).knot + ":" + v.repo)),
    K(["o"], "Open in the web browser", (v) => toast("Opened https://tangled.org/@" + v.repo)),
  ],
  notes: {
    purpose: "Read one repository: its files, history, issues, pull requests and pipeline runs. Remote repositories are read-only and load from the knot as you browse. Cloning is one key away.",
    from: "Enter on a repository in the Repos list, a notification about a repository, or the command menu.",
    questions: ["Should the Issues, Pulls and Pipelines tabs here be the same screens as the top-level sections, filtered to this repository? The prototype reuses them.", "When the repository is on disk, should the tree read the working copy (uncommitted changes) or the committed branch?"],
  },
};
const firstBad = (run) => Math.max(0, run.workflows.findIndex((w) => w.status !== "success"));

SCR.file = {
  name: "File",
  crumb: (v) => repoLabel(v.repo) + " › " + v.path,
  context: (v) => `${repoLabel(v.repo)} · ${repoOf(v.repo).branch} · ${v.path}`,
  draw(b, r, v) {
    const R = repoOf(v.repo);
    const lines = fileLines(R, v.path);
    v.sel = clamp(v.sel || 0, 0, lines.length - 1);
    b.put(r.x, r.y, `${v.path}   ${lines.length} lines   ${R.local ? "on disk" : "read-only, from " + R.knot}`, "d", r.w);
    const h = r.h - 2;
    v.top = clamp(v.top || 0, Math.max(0, v.sel - h + 1), v.sel);
    for (let i = 0; i < h && v.top + i < lines.length; i++) {
      const n = v.top + i;
      b.put(r.x, r.y + 2 + i, rpad(n + 1, 4) + " │ ", "d");
      b.put(r.x + 7, r.y + 2 + i, lines[n], "", r.w - 7);
      if (n === v.sel) b.restyle(r.x, r.y + 2 + i, r.w, (s) => "h" + s);
    }
  },
  list: true,
  items: (v) => fileLines(repoOf(v.repo), v.path),
  keys: [
    K(["e"], "Open in $EDITOR", (v) => { const R = repoOf(v.repo); toast(R.local ? "Opened " + R.local + "/" + v.path + " in $EDITOR" : "Clone the repository first to edit. Press c."); }),
    K(["c"], "Clone to disk", (v) => { const R = repoOf(v.repo); if (!R.local) openClone(R); else toast("Already on disk"); }),
    K(["y"], "Copy a link to the selected line", (v) => toast(`Copied https://tangled.org/@${v.repo}/blob/${repoOf(v.repo).branch}/${v.path}#L${v.sel + 1}`)),
    K(["H"], "Show the history of this file", (v) => toast("History of " + v.path + " (not drawn in this prototype)")),
  ],
  notes: {
    purpose: "Read one file with line numbers. Long files scroll; the selected line can be copied as a link for an issue or a review comment.",
    from: "Enter on a file in the repository tree.",
    questions: ["Syntax highlighting: always, never, or follow the terminal's capability? This affects the colour discussion.", "Should Markdown files render (headings, lists) or show as source?"],
  },
};

function drawDiff(b, r, files, v, opt = {}) {
  const rows = [];
  for (const f of files) {
    rows.push({ kind: "file", text: `${f.path}  +${f.add} −${f.del}` });
    let o = 0, nn = 0;
    f.lines.forEach((l, i) => {
      if (l.startsWith("@@")) { const m = /-(\d+)(?:,\d+)? \+(\d+)/.exec(l); o = +m[1]; nn = +m[2]; rows.push({ kind: "hunk", text: l }); return; }
      const t = l[0], body = l.slice(1);
      const row = { kind: t, text: body, o: t !== "+" ? o : "", n: t !== "-" ? nn : "", key: f.path + ":" + i };
      if (t !== "+") o++;
      if (t !== "-") nn++;
      rows.push(row);
      const th = opt.comments?.[row.key];
      if (th) th.forEach((c, j) => rows.push({ kind: "comment", author: c.author, text: c.body, first: j === 0, last: j === th.length - 1 }));
    });
  }
  v.cursor = clamp(v.cursor || 0, 0, rows.length - 1);
  const h = r.h;
  v.dtop = clamp(v.dtop || 0, Math.max(0, v.cursor - h + 3), Math.max(0, v.cursor - 2));
  for (let i = 0; i < h && v.dtop + i < rows.length; i++) {
    const idx = v.dtop + i, row = rows[idx], y = r.y + i;
    if (row.kind === "file") b.put(r.x, y, "▾ " + row.text, "bu", r.w);
    else if (row.kind === "hunk") b.put(r.x, y, row.text, "d", r.w);
    else if (row.kind === "comment") { b.put(r.x + 11, y, (row.first ? "┌ " : "│ ") + row.author + ": ", "b"); b.put(r.x + 13 + row.author.length + 2, y, row.text, "", r.w - 15 - row.author.length); }
    else {
      const bg = row.kind === "+" ? "I" : row.kind === "-" ? "D" : "";
      if (bg && b.modern) b.fill(r.x, y, r.w, 1, bg);
      b.put(r.x, y, rpad(row.o, 4) + " " + rpad(row.n, 4) + " ", "d");
      b.put(r.x + 10, y, row.kind === " " ? " " : row.kind, row.kind === "+" ? "bg" : row.kind === "-" ? "x" : "d");
      b.put(r.x + 12, y, row.text, b.modern ? "" : row.kind === "+" ? "b" : row.kind === "-" ? "d" : "", r.w - 12);
    }
    if (idx === v.cursor) selRow(b, r.x, y, r.w, opt.focus !== false);
  }
  return rows;
}

SCR.commit = {
  name: "Commit",
  crumb: (v) => repoLabel(v.repo) + " › " + v.sha,
  context: (v) => `${repoLabel(v.repo)} · commit ${v.sha}`,
  draw(b, r, v) {
    b.put(r.x, r.y, v.msg, "b", r.w);
    b.put(r.x, r.y + 1, `${v.sha} by ${v.author} · 3 files changed, +43 −14 · Signed-off-by: ${v.author}`, "d", r.w);
    v._rows = drawDiff(b, { x: r.x, y: r.y + 3, w: r.w, h: r.h - 3 }, D.PULLS[0].files, v);
  },
  key(k, v) { return diffNav(k, v); },
  keys: [K(["y"], "Copy the commit hash", (v) => toast("Copied " + v.sha)), K(["o"], "Open in the web browser", (v) => toast("Opened the commit on tangled.org"))],
  notes: {
    purpose: "Read one commit: message, trailers and the full diff.",
    from: "Enter on a commit in a repository's Commits tab.",
    questions: ["Split view (old and new side by side) when the terminal is wide enough?"],
  },
};
function diffNav(k, v) {
  const n = v._rows ? v._rows.length : 1;
  if (k === "j" || k === "Down") { v.cursor = (v.cursor || 0) + 1; return true; }
  if (k === "k" || k === "Up") { v.cursor = Math.max(0, (v.cursor || 0) - 1); return true; }
  if (k === "C-d" || k === "PageDown" || k === "Space") { v.cursor = (v.cursor || 0) + 12; return true; }
  if (k === "C-u" || k === "PageUp") { v.cursor = Math.max(0, (v.cursor || 0) - 12); return true; }
  if (k === "g") { v.cursor = 0; return true; }
  if (k === "G") { v.cursor = n - 1; return true; }
  if (k === "}" || k === "J") { const rows = v._rows || []; for (let i = (v.cursor || 0) + 1; i < rows.length; i++) if (rows[i].kind === "file") { v.cursor = i; return true; } return true; }
  if (k === "{" || k === "K") { const rows = v._rows || []; for (let i = (v.cursor || 0) - 1; i >= 0; i--) if (rows[i].kind === "file") { v.cursor = i; return true; } return true; }
  return false;
}

SCR.issueList = {
  name: "Issue list",
  tabs: () => ["Created", "Participating", "On your repos", "Closed"],
  crumb: () => "Issues",
  list: true,
  items(v) {
    const tag = ["created", "participating", "onmine"][v.tab];
    const a = v.tab === 3 ? D.ISSUES.filter((i) => i.state === "closed") : D.ISSUES.filter((i) => i.state === "open" && i.rel.includes(tag));
    return applyQ(a, v, (i) => i.title + " " + i.repo + " " + i.labels.join(" ") + " #" + i.n);
  },
  draw(b, r, v) { drawList(b, r, v, issueRows(r.w, this.items(v), true), { empty: "No issues here. Press n to open one." }); },
  keys: [
    K(["Enter", "l", "Right"], "Open the issue", (v) => { const x = SCR.issueList.items(v)[v.sel]; if (x) push({ id: "issue", repo: x.repo, n: x.n }); }),
    K(["n"], "New issue", (v) => { const x = SCR.issueList.items(v)[v.sel]; push(newIssueView(x ? x.repo : "tangled.org/core")); }),
    K(["x"], "Close or reopen", (v) => { const x = SCR.issueList.items(v)[v.sel]; if (x) toggleIssue(x); }),
    K(["/"], "Filter the list", (v) => { v.filtering = true; v.q = ""; }),
  ],
  notes: {
    purpose: "See every issue that concerns you across all repositories, and open a new one. The tabs follow your relation to the issue, not the repository.",
    from: "Press 2 or F2 from anywhere.",
    questions: ["Are Created, Participating and On your repos the right tabs, or should the tabs be saved filters that each person defines?"],
  },
};
function toggleIssue(x) { x.state = x.state === "open" ? "closed" : "open"; toast((x.state === "open" ? "Reopened" : "Closed") + " issue #" + x.n); }
function issueOf(v) { return D.ISSUES.find((i) => i.repo === v.repo && i.n === v.n); }

function threadLines(w, head, body, thread) {
  const out = [];
  head.forEach((h) => out.push(h));
  out.push(["", ""]);
  wrapText(body, w - 2).forEach((l) => out.push(["  " + l, ""]));
  for (const c of thread) {
    out.push(["", ""]);
    out.push([`┌ ${c.author} · ${c.age}`, "b"]);
    wrapText(c.body, w - 4).forEach((l) => out.push(["│ " + l, ""]));
  }
  return out;
}
function drawScroll(b, r, v, lines) {
  const h = r.h;
  v.scroll = clamp(v.scroll || 0, 0, Math.max(0, lines.length - h));
  for (let i = 0; i < h && v.scroll + i < lines.length; i++) { const [t, st] = lines[v.scroll + i]; b.put(r.x, r.y + i, t, st, r.w); }
  if (lines.length > h) b.put(r.x + r.w - 12, r.y + r.h - 1, rpad(`${Math.round(((v.scroll + h) / lines.length) * 100)}%`, 12), "d");
}
function scrollNav(k, v) {
  const m = { j: 1, Down: 1, k: -1, Up: -1, "C-d": 10, "C-u": -10, Space: 10, PageDown: 20, PageUp: -20 };
  if (k in m) { v.scroll = Math.max(0, (v.scroll || 0) + m[k]); return true; }
  if (k === "g") { v.scroll = 0; return true; }
  if (k === "G") { v.scroll = 9999; return true; }
  return false;
}

SCR.issue = {
  name: "Issue",
  crumb: (v) => repoLabel(v.repo) + " › issue #" + v.n,
  context: (v) => `${repoLabel(v.repo)} · issue #${v.n}`,
  draw(b, r, v) {
    const x = issueOf(v);
    if (!x) { b.put(r.x, r.y, "Issue not found.", "d"); return; }
    const drafts = D.drafts["issue:" + x.repo + "#" + x.n];
    const head = [[x.title, "b"], [`#${x.n} · ${x.state} · opened by ${x.author} ${x.age === "now" ? "just now" : x.age + " ago"} · labels: ${x.labels.join(", ") || "none"}`, "d"]];
    const lines = threadLines(r.w, head, x.body, x.thread);
    lines.push(["", ""]);
    lines.push([drafts ? "Draft comment saved. Press c to continue it." : "Press c to comment, x to " + (x.state === "open" ? "close" : "reopen") + ", L to edit labels.", "d"]);
    drawScroll(b, r, v, lines);
  },
  key(k, v) { return scrollNav(k, v); },
  keys: [
    K(["c"], "Comment", (v) => { const x = issueOf(v); openCompose("Comment on issue #" + x.n, "issue:" + x.repo + "#" + x.n, (t) => { x.thread.push({ author: ME, age: "now", body: t.split("\n") }); v.scroll = 9999; toast("Comment posted on #" + x.n); }); }),
    K(["x"], "Close or reopen", (v) => toggleIssue(issueOf(v))),
    K(["L"], "Edit labels", (v) => { const x = issueOf(v); const all = ["bug", "feature", "docs", "spindle", "knot", "appview", "tui"]; openPick("Labels for #" + x.n, all, 0, (set) => { x.labels = all.filter((_, i) => set.has(i)); toast("Labels updated"); }, new Set(all.map((l, i) => (x.labels.includes(l) ? i : -1)).filter((i) => i >= 0))); }),
    K(["e"], "Edit the description in $EDITOR", () => toast("Opens $EDITOR with the description; saving the file updates the issue")),
    K(["y"], "Copy a link", (v) => toast(`Copied https://tangled.org/@${v.repo}/issues/${v.n}`)),
    K(["o"], "Open in the web browser", () => toast("Opened the issue on tangled.org")),
  ],
  notes: {
    purpose: "Read one issue and its discussion, then act on it: comment, close or reopen, change labels.",
    from: "Enter on an issue in any issue list, a notification, or the command menu.",
    questions: ["Should comments render Markdown, or show it as written?", "Where do reactions fit, if anywhere?"],
  },
};

function newIssueView(repo) {
  return { id: "issueNew", repo, field: 1, fields: [
    { label: "Repository", kind: "pick", value: repo, options: () => D.REPOS.filter((r) => r.rel !== "other" || r.starred).map((r) => r.id) },
    { label: "Title", kind: "text", value: "Clone dialog ignores the configured clone root" },
    { label: "Labels", kind: "pick", value: "bug", multi: true, options: () => ["bug", "feature", "docs", "spindle", "knot", "appview", "tui"] },
    { label: "Description", kind: "area", value: "Cloning from the repository screen always suggests ~/src,\neven when clone_root is set in the config file." },
  ] };
}
function newPullView(repo) {
  const R = repoOf(repo);
  return { id: "pullNew", repo, field: 4, fields: [
    { label: "Repository", kind: "pick", value: repo, options: () => D.REPOS.filter((r) => r.rel !== "other" || r.starred).map((r) => r.id) },
    { label: "Source", kind: "choice", value: "Branch", options: () => ["Branch", "Fork", "Patch file"] },
    { label: "From", kind: "pick", value: "spindle-ws", options: () => repoOf(repo).branches },
    { label: "Into", kind: "pick", value: R.branch, options: () => repoOf(repo).branches },
    { label: "Title", kind: "text", value: "spindle: show queue position for pending runs" },
    { label: "Description", kind: "area", value: "Pending runs now report their place in the queue,\nso the pipeline list can show \"3rd in queue\"." },
  ] };
}
function drawForm(b, r, v, title, extra) {
  b.put(r.x, r.y, title, "b", r.w);
  b.put(r.x, r.y + 1, "Tab moves between fields. Enter opens a list. Ctrl+E edits the description in $EDITOR. Ctrl+S submits. Esc cancels.", "d", r.w);
  let y = r.y + 3;
  v.fields.forEach((f, i) => {
    const on = i === v.field;
    b.put(r.x, y, pad(f.label, 12), on ? "b" : "d");
    const fx = r.x + 13, fw = r.w - 13;
    if (f.kind === "area") {
      const lines = f.value.split("\n");
      const h = Math.max(4, lines.length + 1);
      const inner = b.box(fx, y, fw, h + 2, null, on);
      lines.forEach((l, j) => b.put(inner.x, inner.y + j, l + (on && j === lines.length - 1 ? "▏" : ""), "", inner.w));
      y += h + 3;
    } else {
      const val = f.kind === "choice" ? f.options().map((o) => (o === f.value ? `(•) ${o}` : `( ) ${o}`)).join("   ") : f.kind === "pick" ? `[ ${f.value} ▾ ]` : f.value + (on ? "▏" : "");
      if (b.modern) { b.fill(fx, y, fw, 1, "E"); if (on) b.put(fx, y, "┃", "f"); b.put(fx + 2, y, val, "", fw - 4); }
      else { b.put(fx, y, val, on && f.kind === "text" ? "u" : "", fw); if (on) b.put(r.x - 1, y, "▸", "b"); }
      y += 2;
    }
  });
  if (extra) extra(y);
}
function formKey(k, v, submit) {
  const f = v.fields[v.field];
  if (k === "Tab" || (k === "Down" && f.kind !== "area")) { v.field = (v.field + 1) % v.fields.length; return true; }
  if (k === "S-Tab" || (k === "Up" && f.kind !== "area")) { v.field = (v.field - 1 + v.fields.length) % v.fields.length; return true; }
  if (k === "C-s" || k === "C-Enter") { submit(); return true; }
  if (k === "C-e") { toast("Opens $EDITOR with the description; the form updates when you save and quit"); return true; }
  if (k === "Esc") { openConfirm("Discard this draft?", "Discard", () => pop()); return true; }
  if (f.kind === "choice" && (k === "Left" || k === "Right" || k === "Space")) { const o = f.options(); f.value = o[(o.indexOf(f.value) + (k === "Left" ? -1 : 1) + o.length) % o.length]; return true; }
  if (f.kind === "pick" && (k === "Enter" || k === "Space")) {
    const o = f.options();
    if (f.multi) { const cur = new Set(f.value.split(", ").filter(Boolean).map((x) => o.indexOf(x)).filter((i) => i >= 0)); openPick(f.label, o, 0, (set) => { f.value = o.filter((_, i) => set.has(i)).join(", "); }, cur); }
    else openPick(f.label, o, Math.max(0, o.indexOf(f.value)), (i) => { f.value = o[i]; if (f.label === "Repository") v.repo = o[i]; });
    return true;
  }
  if (f.kind === "text" || f.kind === "area") { const nv = textEdit(k, f.value, f.kind === "area"); if (nv !== null) { f.value = nv; return true; } if (k === "Enter") { v.field = (v.field + 1) % v.fields.length; return true; } }
  return true;
}
SCR.issueNew = {
  name: "New issue",
  crumb: (v) => repoLabel(v.fields[0].value) + " › new issue",
  context: (v) => `${repoLabel(v.fields[0].value)} · new issue`,
  captures: () => true,
  draw(b, r, v) { drawForm(b, r, v, "New issue"); },
  key(k, v) {
    return formKey(k, v, () => {
      const repo = v.fields[0].value, title = v.fields[1].value.trim();
      if (!title) { toast("Add a title before you submit"); return; }
      const n = Math.max(0, ...D.ISSUES.filter((i) => i.repo === repo).map((i) => i.n)) + 1;
      D.ISSUES.unshift({ repo, n, title, state: "open", author: ME, labels: v.fields[2].value.split(", ").filter(Boolean), age: "now", rel: ["created", "participating"], body: v.fields[3].value.split("\n"), thread: [] });
      replaceTop({ id: "issue", repo, n });
      toast(`Created issue #${n} on ${repoLabel(repo)}`);
    });
  },
  keys: [],
  formKeys: [["Tab", "Next field"], ["S-Tab", "Previous field"], ["Enter", "Open a list of choices"], ["C-e", "Write the description in $EDITOR"], ["C-s", "Submit"], ["Esc", "Cancel"]],
  notes: {
    purpose: "Write a new issue. The form starts on the repository you came from; Enter on Repository changes it.",
    from: "n on an issue list or a repository's Issues tab, or New issue in the command menu.",
    questions: ["Inline editor, $EDITOR, or both? The prototype offers both: typing edits inline, Ctrl+E hands the description to $EDITOR.", "While a form is open, number keys type text instead of switching sections. Is Esc then Ctrl+K enough to leave?"],
  },
};

function pullOf(v) { return D.PULLS.find((p) => p.repo === v.repo && p.n === v.n); }
SCR.pullList = {
  name: "Pull request list",
  tabs: () => ["Created", "Participating", "On your repos", "Merged and closed"],
  crumb: () => "Pull requests",
  list: true,
  items(v) {
    const tag = ["created", "participating", "onmine"][v.tab];
    const a = v.tab === 3 ? D.PULLS.filter((p) => p.state !== "open") : D.PULLS.filter((p) => p.state === "open" && p.rel.includes(tag));
    return applyQ(a, v, (p) => p.title + " " + p.repo + " #" + p.n);
  },
  draw(b, r, v) { drawList(b, r, v, pullRows(r.w, this.items(v), true), { empty: "No pull requests here." }); },
  keys: [
    K(["Enter", "l", "Right"], "Open the pull request", (v) => { const x = SCR.pullList.items(v)[v.sel]; if (x) push({ id: "pull", repo: x.repo, n: x.n }); }),
    K(["d"], "Open straight to the diff", (v) => { const x = SCR.pullList.items(v)[v.sel]; if (x) push({ id: "pull", repo: x.repo, n: x.n, tab: 1 }); }),
    K(["n"], "New pull request", (v) => { const x = SCR.pullList.items(v)[v.sel]; push(newPullView(x ? x.repo : "tangled.org/core")); }),
    K(["/"], "Filter the list", (v) => { v.filtering = true; v.q = ""; }),
  ],
  notes: {
    purpose: "See every pull request that concerns you, with its round and CI state, and pick one to review.",
    from: "Press 3 or F3 from anywhere.",
    questions: ["Tangled has no formal review state (approve or request changes) today. Should the list highlight pulls that wait for your comment some other way?"],
  },
};

SCR.pull = {
  name: "Pull request",
  tabs: () => ["Overview", "Files", "Rounds", "Checks"],
  crumb: (v) => repoLabel(v.repo) + " › pull #" + v.n,
  context: (v) => { const p = pullOf(v); return `${repoLabel(v.repo)} · pull #${v.n} · round ${v.round || p.round} of ${p.round}`; },
  list: true,
  items(v) { const p = pullOf(v); if (v.tab === 2) return p.rounds; if (v.tab === 3) return runFor(p)?.workflows || []; return []; },
  draw(b, r, v) {
    const p = pullOf(v);
    const status = p.state === "merged" ? "merged" : p.state;
    b.put(r.x, r.y, p.title, "b", r.w);
    b.put(r.x, r.y + 1, `#${p.n} · ${status} · ${p.author} wants to merge ${p.source} into ${p.target} · round ${p.round} · CI ${GLYPH[p.ci]} ${p.ci}`, "d", r.w);
    const body = { x: r.x, y: r.y + 3, w: r.w, h: r.h - 3 };
    if (v.tab === 0) {
      const lines = [];
      wrapText(p.body, body.w - 2).forEach((l) => lines.push(["  " + l, ""]));
      lines.push(["", ""]);
      lines.push(["Timeline", "b"]);
      for (const [kind, who, age, text] of p.timeline) lines.push([`  ${{ round: "◆", comment: "┌", ci: GLYPH[p.ci], merge: "⇥" }[kind] || "·"} ${who} ${kind === "comment" ? "commented" : ""} ${age === "now" ? "just now" : age + " ago"}`, "d"], ["    " + text, kind === "comment" ? "" : "d"]);
      for (const c of v.extra || []) lines.push([`  ┌ ${ME} commented now`, "d"], ["    " + c, ""]);
      lines.push(["", ""]);
      lines.push([p.state === "open" ? "Press d for the diff, c to comment, m to merge." : "This pull request is " + status + ".", "d"]);
      drawScroll(b, body, v, lines);
      return;
    }
    if (v.tab === 1) {
      const fw = Math.min(34, Math.floor(body.w * 0.3));
      const left = b.box(body.x, body.y, fw, body.h, (v.interdiff ? `Round ${v.interdiff - 1} → ${v.interdiff}` : `Round ${v.round || p.round}`) + " files");
      p.files.forEach((f, i) => { b.put(left.x, left.y + i, pad(f.path.split("/").pop(), left.w - 9) + rpad(`+${f.add} −${f.del}`, 9), i === (v.fileIdx || 0) ? "b" : "d", left.w); });
      b.put(left.x, left.y + p.files.length + 1, `${p.files.length} files`, "d");
      const keys = ["j k  move", "J K  next file", "c    comment", "r    resolve", "m    merge"];
      keys.forEach((t, i) => b.put(left.x, left.y + left.h - keys.length + i, t, "d", left.w));
      const right = b.box(body.x + fw + 1, body.y, body.w - fw - 1, body.h, "Diff", true);
      v._rows = drawDiff(b, right, p.files, v, { comments: p.comments });
      let acc = 0; v.fileIdx = 0;
      v._rows.forEach((row, i) => { if (row.kind === "file" && i <= (v.cursor || 0)) v.fileIdx = acc++; });
      v.fileIdx = Math.max(0, v.fileIdx);
      return;
    }
    if (v.tab === 2) {
      b.put(body.x, body.y, "Each push to the source branch creates a round. Compare rounds to see what changed since your last review.", "d", body.w);
      const rb = { ...body, y: body.y + 2, h: body.h - 2 };
      drawList(b, rb, v, p.rounds.map((x) => cols(rb.w, [["Round " + x[0], 9, "b"], [x[1] + " ago", 8, "d"], [x[2], 10, "d"], [x[3], 10, ""], [+x[0] === p.round ? "latest" : "", -1, "d"]])));
      return;
    }
    if (v.tab === 3) {
      const run = runFor(p);
      if (!run) { b.put(body.x, body.y, "No pipeline ran for this pull request.", "d"); return; }
      b.put(body.x, body.y, `Pipeline ${run.sha} · ${run.status} · ${run.dur} · on spindle ci.tangled.sh`, "d", body.w);
      if (run.status === "blocked") b.put(body.x, body.y + 1, "This pull comes from a fork. Press a to approve CI for this round; review the workflow files first.", "b", body.w);
      const rb = { ...body, y: body.y + 3, h: body.h - 3 };
      drawList(b, rb, v, run.workflows.map((w) => cols(rb.w, [[GLYPH[w.status], 1, TONE[w.status]], [w.name, 20, "b"], [w.status, 10, "d"], [w.dur, 8, "d", "r"], ["", -1]])));
    }
  },
  key(k, v) {
    if (v.tab === 0) return scrollNav(k, v);
    if (v.tab === 1) return diffNav(k, v);
    return false;
  },
  keys: [
    K(["d"], "Go to the diff", (v) => { v.tab = 1; }),
    K(["c"], "Comment on the selected line, or on the pull", (v) => {
      const p = pullOf(v);
      if (v.tab === 1) {
        const row = v._rows?.[v.cursor || 0];
        if (!row || !row.key) { toast("Move to a changed line to comment on it"); return; }
        openCompose(`Comment on ${row.key.split(":")[0]} line ${row.n || row.o}`, "pull:" + p.n + ":" + row.key, (t) => { (p.comments[row.key] ||= []).push({ author: ME, body: t.replace(/\n/g, " ") }); toast("Comment added to the line"); });
      } else openCompose("Comment on pull #" + p.n, "pull:" + p.n, (t) => { (v.extra ||= []).push(t.replace(/\n/g, " ")); v.scroll = 9999; toast("Comment posted on #" + p.n); });
    }),
    K(["m"], "Merge", (v) => { const p = pullOf(v); if (p.state !== "open") { toast("This pull request is " + p.state); return; } if (p.ci === "failed" || p.ci === "blocked") { openConfirm(`CI is ${p.ci}. Merge #${p.n} into ${p.target} anyway?`, "Merge", () => doMerge(p)); return; } openConfirm(`Merge #${p.n} (round ${p.round}) into ${p.target}?`, "Merge", () => doMerge(p)); }),
    K(["x"], "Close", (v) => { const p = pullOf(v); if (p.state !== "open") return; openConfirm(`Close #${p.n} without merging?`, "Close", () => { p.state = "closed"; toast("Closed #" + p.n); }); }),
    K(["Enter"], "Open the selected round or workflow", (v) => {
      const p = pullOf(v);
      if (v.tab === 2) { v.round = +p.rounds[v.sel][0]; v.interdiff = 0; v.tab = 1; v.cursor = 0; }
      if (v.tab === 3) { const run = runFor(p); if (run) push({ id: "run", run: run.id, wf: v.sel }); }
    }, (v) => v.tab >= 2),
    K(["i"], "Compare the selected round with the one before", (v) => { const p = pullOf(v); const n = +p.rounds[v.sel][0]; if (n < 2) { toast("Round 1 has nothing to compare with"); return; } v.interdiff = n; v.tab = 1; v.cursor = 0; }, (v) => v.tab === 2),
    K(["a"], "Approve CI for a pull from a fork", (v) => { const p = pullOf(v); const run = runFor(p); if (run?.status !== "blocked") { toast("CI does not need approval"); return; } openConfirm("Run CI for this round of #" + p.n + "?", "Approve", () => { run.status = "running"; run.workflows.forEach((w) => (w.status = "pending")); run.workflows[0].status = "running"; p.ci = "running"; toast("CI approved; the pipeline starts"); }); }, (v) => v.tab === 3),
    K(["C"], "Check out this round locally", (v) => { const p = pullOf(v); const R = repoOf(p.repo); toast(R.local ? `Fetched round ${p.round} of #${p.n} into branch pull/${p.n} in ${R.local}` : "Clone the repository first. Press c on the repository."); }),
    K(["y"], "Copy a link", (v) => toast(`Copied https://tangled.org/@${v.repo}/pulls/${v.n}`)),
  ],
  notes: {
    purpose: "Review one pull request: read the description and timeline, read the diff of any round, comment on lines, compare rounds, check CI, then merge or close.",
    from: "Enter on a pull in any pull list, a notification, or the command menu. d in a list opens the diff directly.",
    questions: ["Should line comments be sent at once (as now) or collected and sent together as one review?", "Is ‘compare with previous round’ (i on the Rounds tab) the main way people re-review?", "C checks out a round into a local branch. Should that use jj when the clone is a jj repository?"],
  },
};
function runFor(p) { return D.RUNS.find((r) => r.repo === p.repo && r.trigger === "pull #" + p.n); }
function doMerge(p) { p.state = "merged"; p.timeline.push(["merge", ME, "now", "merged into " + p.target]); toast(`Merged #${p.n} into ${p.target}`); }

SCR.pullNew = {
  name: "New pull request",
  crumb: (v) => repoLabel(v.fields[0].value) + " › new pull",
  context: (v) => `${repoLabel(v.fields[0].value)} · new pull request`,
  captures: () => true,
  draw(b, r, v) {
    const src = v.fields[1].value;
    if (src === "Patch file") { v.fields[2].label = "Patch"; v.fields[2].kind = "text"; if (!v.fields[2].value.endsWith(".patch")) v.fields[2].value = "~/patches/0001-spindle-queue-position.patch"; }
    else if (src === "Fork") { v.fields[2].label = "From"; v.fields[2].kind = "pick"; v.fields[2].options = () => [ME + "/core:queue-pos", ME + "/core:main"]; if (!v.fields[2].value.includes(":")) v.fields[2].value = ME + "/core:queue-pos"; }
    else { v.fields[2].label = "From"; v.fields[2].kind = "pick"; v.fields[2].options = () => repoOf(v.fields[0].value).branches; if (!repoOf(v.fields[0].value).branches.includes(v.fields[2].value)) v.fields[2].value = repoOf(v.fields[0].value).branches.slice(-1)[0]; }
    drawForm(b, r, v, "New pull request", (y) => {
      b.put(r.x, y, `Will include 2 commits, +38 −6 in 3 files, compared with ${v.fields[3].value}`, "b", r.w);
      b.put(r.x, y + 1, "  e4b10c2 spindle: track queue position for pending runs", "d", r.w);
      b.put(r.x, y + 2, "  9aa31f0 appview: show queue position in the pipeline list", "d", r.w);
    });
  },
  key(k, v) {
    return formKey(k, v, () => {
      const repo = v.fields[0].value, title = v.fields[4].value.trim();
      if (!title) { toast("Add a title before you submit"); return; }
      const n = Math.max(0, ...D.PULLS.filter((p) => p.repo === repo).map((p) => p.n)) + 1;
      D.PULLS.unshift({ repo, n, title, state: "open", author: ME, round: 1, ci: "pending", target: v.fields[3].value, source: v.fields[2].value, age: "now", rel: ["created", "participating"], files: D.PULLS[0].files.slice(0, 2), comments: {}, body: v.fields[5].value.split("\n"), timeline: [["round", ME, "now", "submitted round 1"]], rounds: [["1", "now", "2 commits", "+38 −6"]] });
      replaceTop({ id: "pull", repo, n });
      toast(`Opened pull #${n} on ${repoLabel(repo)}`);
    });
  },
  keys: [],
  formKeys: [["Tab", "Next field"], ["Left Right", "Change the source kind"], ["Enter", "Open a list of choices"], ["C-e", "Write the description in $EDITOR"], ["C-s", "Submit"], ["Esc", "Cancel"]],
  notes: {
    purpose: "Open a pull request from a branch, a fork, or a patch file. The commits that the pull will include appear below the form before you submit.",
    from: "n on a pull list or a repository's Pulls tab, or New pull request in the command menu. Inside a clone, the current branch fills From.",
    questions: ["The web app does not yet accept patch-based pull requests. Should the terminal client lead on this, since patches are natural in a terminal?", "Should the client offer to push the branch first when From is a local branch that the knot does not have?"],
  },
};

SCR.runList = {
  name: "Pipeline runs",
  tabs: () => ["All", "Failing", "Running", "Waiting for approval"],
  crumb: () => "Pipelines",
  list: true,
  items(v) {
    const f = [() => true, (r) => r.status === "failed", (r) => r.status === "running", (r) => r.status === "blocked"][v.tab];
    return applyQ(D.RUNS.filter(f), v, (r) => r.repo + " " + r.msg + " " + r.trigger);
  },
  draw(b, r, v) { drawList(b, r, v, runRows(r.w, this.items(v), true), { empty: "No runs here." }); },
  keys: [
    K(["Enter", "l", "Right"], "Open the run at its first failing workflow", (v) => { const x = SCR.runList.items(v)[v.sel]; if (x) push({ id: "run", run: x.id, wf: firstBad(x) }); }),
    K(["r"], "Run again", (v) => { const x = SCR.runList.items(v)[v.sel]; if (x) toast("Started a new run of " + x.sha + " on " + repoLabel(x.repo)); }),
    K(["x"], "Cancel a running pipeline", (v) => { const x = SCR.runList.items(v)[v.sel]; if (x?.status === "running") openConfirm("Cancel the pipeline for " + x.sha + "?", "Cancel run", () => { x.status = "cancelled"; x.workflows.forEach((w) => { if (w.status === "running" || w.status === "pending") w.status = "cancelled"; }); toast("Cancelled"); }); else toast("Only running pipelines can be cancelled"); }),
    K(["/"], "Filter the list", (v) => { v.filtering = true; v.q = ""; }),
  ],
  notes: {
    purpose: "See recent CI runs across your repositories and jump to the one that failed. Each row shows every workflow of the run with its result.",
    from: "Press 4 or F4 from anywhere. The section shows a ✗ while one of your runs is failing.",
    questions: ["Should this list include runs of every repository you can see, or only runs that you triggered and runs on your repositories?"],
  },
};

const runOf = (v) => D.RUNS.find((r) => r.id === v.run);
SCR.run = {
  name: "Pipeline run and logs",
  crumb: (v) => repoLabel(runOf(v).repo) + " › pipeline " + v.run,
  context: (v) => { const run = runOf(v); return `${repoLabel(run.repo)} · ${run.trigger} · ${run.sha}${v.follow ? " · following" : ""}`; },
  rows(v) {
    const run = runOf(v);
    const wf = run.workflows[v.wf || 0];
    v.steps ||= {};
    const key = run.id + ":" + (v.wf || 0);
    v.steps[key] ||= stepsFor(run, wf);
    const steps = v.steps[key];
    const out = [];
    steps.forEach((s, si) => {
      out.push({ step: si, text: `${s.open ? "▾" : "▸"} ${GLYPH[s.status]} ${s.name}`, status: s.status, dur: s.dur });
      if (s.open) s.log.forEach((l, li) => { if (!v.q || l.toLowerCase().includes(v.q.toLowerCase())) out.push({ log: true, step: si, n: li + 1, text: l }); });
    });
    return { run, wf, steps, out };
  },
  draw(b, r, v) {
    const { run, out } = this.rows(v);
    b.put(r.x, r.y, run.msg, "b", r.w);
    b.put(r.x, r.y + 1, `${GLYPH[run.status]} ${run.status} · ${run.trigger} · ${run.sha} · ${run.dur} · spindle ci.tangled.sh`, "d", r.w);
    b.put(r.x, r.y + 1, GLYPH[run.status] + " " + run.status, TONE[run.status]);
    const body = { x: r.x, y: r.y + 3, w: r.w, h: r.h - 3 };
    const lw = 24;
    const left = b.box(body.x, body.y, lw, body.h, "Workflows");
    run.workflows.forEach((w, i) => { const on = i === (v.wf || 0); b.put(left.x, left.y + i, `${GLYPH[w.status]} ${pad(w.name, left.w - 10)}${rpad(w.dur, 8)}`, on ? "r" : "", left.w); b.put(left.x, left.y + i, GLYPH[w.status], (on ? "r" : "") + TONE[w.status]); if (on && b.modern) b.put(left.x - 1, left.y + i, "┃", "f"); });
    ["", "← → or J K", "change workflow"].forEach((t, i) => b.put(left.x, left.y + run.workflows.length + i, t, "d", left.w));
    const right = b.box(body.x + lw + 1, body.y, body.w - lw - 1, body.h, run.workflows[v.wf || 0].name + (v.follow ? " · following" : ""), true);
    const h = right.h - (v.filtering || v.q ? 1 : 0);
    if (v.follow) v.sel = out.length - 1;
    v.sel = clamp(v.sel || 0, 0, out.length - 1);
    v.top = clamp(v.top || 0, Math.max(0, v.sel - h + 1), v.sel);
    for (let i = 0; i < h && v.top + i < out.length; i++) {
      const row = out[v.top + i], y = right.y + i;
      if (row.log) { b.put(right.x, y, rpad(row.n, 5) + "  ", "d"); b.put(right.x + 7, y, row.text, /FAIL|error|cancelled/.test(row.text) ? "bx" : /\bok\b|PASS|passed/.test(row.text) ? "g" : "", right.w - 7); }
      else { b.put(right.x, y, row.text, "b", right.w - 10); b.put(right.x + 2, y, GLYPH[row.status], TONE[row.status]); b.put(right.x + right.w - 9, y, rpad(row.dur, 9), "d"); }
      if (v.top + i === v.sel) selRow(b, right.x, y, right.w, true);
    }
    if (v.filtering || v.q) b.put(right.x, right.y + right.h - 1, "/" + (v.q || "") + (v.filtering ? "▏" : "   matches only; Esc clears"), v.filtering ? "b" : "d", right.w);
  },
  key(k, v) {
    const { run, out, steps } = this.rows(v);
    if (k === "Left" || k === "K") { v.wf = Math.max(0, (v.wf || 0) - 1); v.sel = 0; v.top = 0; return true; }
    if (k === "Right" || k === "J") { v.wf = Math.min(run.workflows.length - 1, (v.wf || 0) + 1); v.sel = 0; v.top = 0; return true; }
    if (k === "Enter" || k === "Space" || k === "o") { const row = out[v.sel]; if (row) { steps[row.step].open = !steps[row.step].open; if (row.log) v.sel = out.indexOf(out.find((x) => !x.log && x.step === row.step)); } return true; }
    if (["j", "k", "Down", "Up", "g", "G", "C-d", "C-u", "PageUp", "PageDown"].includes(k)) { v.follow = false; return listNav(k, v, out.length, 20); }
    return false;
  },
  keys: [
    K(["f"], "Follow new log lines", (v) => { v.follow = !v.follow; toast(v.follow ? "Following the log" : "Stopped following"); }),
    K(["/"], "Search the log", (v) => { v.filtering = true; v.q = ""; }),
    K(["r"], "Run this workflow again", (v) => toast("Started workflow " + runOf(v).workflows[v.wf || 0].name + " again")),
    K(["x"], "Cancel the run", (v) => { const run = runOf(v); if (run.status !== "running") { toast("The run is not running"); return; } openConfirm("Cancel the pipeline for " + run.sha + "?", "Cancel run", () => { run.status = "cancelled"; run.workflows.forEach((w) => { if (w.status === "running") w.status = "cancelled"; }); toast("Cancelled"); }); }),
    K(["e"], "Open the full log in $PAGER", (v) => toast("Opened the full log of " + runOf(v).workflows[v.wf || 0].name + " in $PAGER")),
    K(["y"], "Copy the selected log line", () => toast("Copied the log line")),
  ],
  notes: {
    purpose: "Find out why a run failed, or watch one that is running. Workflows are on the left; steps fold open to show their log. A failing step is open when you arrive.",
    from: "Enter on a run in Pipelines, the Checks tab of a pull request, or a CI notification.",
    questions: ["Should the log keep the program's own colours (ANSI codes)? This depends on the colour decision for the whole client.", "Should e open the log in $PAGER, or should the built-in view be good enough to never need it?"],
  },
};

SCR.inbox = {
  name: "Notifications",
  tabs: () => ["Unread", "All"],
  crumb: () => "Notifications",
  list: true,
  items(v) { const a = v.tab === 0 ? D.NOTIFS.filter((n) => n.unread || n._keep) : D.NOTIFS; return applyQ(a, v, (n) => n.who + " " + n.text + " " + n.repo); },
  draw(b, r, v) {
    const spec = (n) => [[n.unread ? "●" : " ", 1, "b"], [n.kind, 9, "d"], [n.who, 12, n.unread ? "b" : ""], [n.text, -1, n.unread ? "" : "d"], [repoLabel(n.repo), 24, "d"], [n.age, 4, "d", "r"]];
    drawList(b, r, v, this.items(v).map((n) => cols(r.w, spec(n))), { empty: "No unread notifications. Tab shows all of them." });
  },
  keys: [
    K(["Enter", "l", "Right"], "Open the subject and mark it read", (v) => { const n = SCR.inbox.items(v)[v.sel]; if (!n) return; if (n.unread) { n.unread = false; n._keep = true; } openTarget(n.go); }),
    K(["m"], "Mark read or unread", (v) => { const n = SCR.inbox.items(v)[v.sel]; if (n) { n.unread = !n.unread; n._keep = true; } }),
    K(["M"], "Mark all read", () => { D.NOTIFS.forEach((n) => { if (n.unread) n._keep = true; n.unread = false; }); toast("Marked all notifications read"); }),
    K(["/"], "Filter the list", (v) => { v.filtering = true; v.q = ""; }),
  ],
  notes: {
    purpose: "Go through what happened since you last looked, one item at a time. Enter opens the subject inside this section, so q brings you back to the next notification.",
    from: "Press 5 or F5 from anywhere. The section shows the unread count.",
    questions: ["Should the client show a desktop or terminal bell notification when something new arrives while it is open?", "Should read items stay in the Unread tab until you leave it (as now), so the list does not jump?"],
  },
};

function openClone(R) {
  const name = R.id;
  S.ov = { type: "clone", repo: R.id, dest: "~/src/" + name, proto: 0, field: 0, phase: "form", pct: 0 };
}
function openPick(title, items, sel, onPick, multiSet) { S.ov = { type: "pick", title, items, sel: Math.max(0, sel), onPick, multi: !!multiSet, set: multiSet || null }; }
function openConfirm(text, yes, onYes) { S.ov = { type: "confirm", text, yes, onYes }; }
function openCompose(title, draftKey, onSubmit) { S.ov = { type: "compose", title, draftKey, text: D.drafts[draftKey] || "", onSubmit }; }
function promptOpenRepo() { S.ov = { type: "prompt", title: "Open a repository", label: "Address (@handle/repo or URL)", value: "@kai.tngl.sh/patchwork", onSubmit: (val) => { const id = val.replace(/^https?:\/\/tangled\.org\//, "").replace(/^@/, "").trim(); if (!/^[^/\s]+\/[^/\s]+$/.test(id)) { toast("Use the form @handle/repo"); return; } const nv = { id: "repo", repo: id }; initRepoView(nv); push(nv); } }; }

function paletteItems() {
  const v = cur(), scr = SCR[v.id];
  const items = [];
  for (const e of scr.keys || []) if (!e.when || e.when(v)) items.push({ label: e.label, hint: kLabel(e.k[0]), group: scr.name, run: () => e.fn(v) });
  for (const s of SECTIONS) items.push({ label: "Go to " + s.name, hint: String(s.n), group: "Sections", run: () => goSection(s.id) });
  items.push({ label: "New issue", hint: "n", group: "Create", run: () => { goSection("issues"); push(newIssueView(v.repo || "tangled.org/core")); } });
  items.push({ label: "New pull request", hint: "n", group: "Create", run: () => { goSection("pulls"); push(newPullView(v.repo || "tangled.org/core")); } });
  items.push({ label: "Open a repository by address", hint: "o", group: "Repositories", run: () => { goSection("repos"); promptOpenRepo(); } });
  for (const r of D.REPOS) items.push({ label: "Open " + repoLabel(r.id), hint: r.local ? "on disk" : "", group: "Repositories", run: () => { goSection("repos"); const nv = { id: "repo", repo: r.id }; initRepoView(nv); push(nv); } });
  for (const i of D.ISSUES) items.push({ label: `Issue #${i.n} ${i.title}`, hint: "", group: repoLabel(i.repo), run: () => { goSection("issues"); push({ id: "issue", repo: i.repo, n: i.n }); } });
  for (const p of D.PULLS) items.push({ label: `Pull #${p.n} ${p.title}`, hint: "", group: repoLabel(p.repo), run: () => { goSection("pulls"); push({ id: "pull", repo: p.repo, n: p.n }); } });
  for (const n of [1, 2, 3]) items.push({ label: "Use layout " + n + ": " + ["side switcher", "top switcher", "side switcher and tabs"][n - 1], hint: "", group: "Prototype", run: () => setLayout(n) });
  items.push({ label: "Show keyboard shortcuts", hint: "?", group: "Help", run: () => { S.ov = { type: "help" }; } });
  return items;
}
function filterPalette(items, q) {
  if (!q) return items;
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  return items.filter((it) => { const s = (it.label + " " + it.group).toLowerCase(); return words.every((w) => s.includes(w)); });
}

const OV = {
  palette: {
    draw(b, o, W, H) {
      const w = Math.min(84, W - 8), h = Math.min(20, H - 6), x = Math.floor((W - w) / 2), y = b.modern ? Math.min(Math.floor(H / 4), H - h - 2) : 3;
      const r = b.box(x, y, w, h, "Commands", true);
      if (b.modern) b.put(r.x, r.y, o.q ? o.q + "▏" : "▏Search", o.q ? "a" : "d", r.w);
      else { b.put(r.x, r.y, "› " + o.q + "▏", "b", r.w); b.put(r.x, r.y + 1, "─".repeat(r.w), "d"); }
      const items = filterPalette(paletteItems(), o.q);
      o.sel = clamp(o.sel, 0, Math.max(0, items.length - 1));
      const lh = r.h - 3;
      const top = clamp(o.sel - lh + 1, 0, Math.max(0, items.length - lh));
      for (let i = 0; i < lh && top + i < items.length; i++) {
        const it = items[top + i], yy = r.y + 2 + i;
        drawSegs(b, r.x, yy, r.w, cols(r.w, [[it.label, -1, ""], [it.group, 22, "d"], [it.hint, 8, "b", "r"]]));
        if (top + i === o.sel) selRow(b, r.x, yy, r.w, true);
      }
      if (!items.length) b.put(r.x, r.y + 2, "No command matches. Backspace to widen the search.", "d", r.w);
      if (b.modern) keyHints(b, r.x, r.y + r.h - 1, r.w, [["↑↓", "choose"], ["Enter", "run"], ["right column", "runs it directly next time"]]);
      else b.put(r.x, r.y + r.h - 1, "↑↓ choose · Enter run · Esc close · the key on the right runs it directly next time", "d", r.w);
    },
    key(k, o) {
      const items = filterPalette(paletteItems(), o.q);
      if (k === "Esc" || k === "C-k") { S.ov = null; return true; }
      if (k === "Down" || k === "C-n" || k === "C-j") { o.sel++; return true; }
      if (k === "Up" || k === "C-p") { o.sel = Math.max(0, o.sel - 1); return true; }
      if (k === "Enter") { const it = items[clamp(o.sel, 0, items.length - 1)]; S.ov = null; if (it) it.run(); return true; }
      const nv = textEdit(k, o.q, false); if (nv !== null) { o.q = nv; o.sel = 0; }
      return true;
    },
  },
  help: {
    draw(b, o, W, H) {
      const v = cur(), scr = SCR[v.id];
      const w = Math.min(90, W - 8), h = H - 4, x = Math.floor((W - w) / 2);
      const r = b.box(x, 1, w, h, "Keys · " + scr.name, true);
      const half = Math.floor(r.w / 2) - 1;
      b.put(r.x, r.y, "Everywhere", "b");
      GLOBAL_KEYS.forEach(([k, d], i) => { b.put(r.x, r.y + 1 + i, pad(k, 14), "b"); b.put(r.x + 14, r.y + 1 + i, d, "d", half - 14); });
      b.put(r.x + half + 2, r.y, "On this screen", "b");
      const sk = screenKeys(v);
      sk.forEach(([k, d], i) => { b.put(r.x + half + 2, r.y + 1 + i, pad(k, 14), "b"); b.put(r.x + half + 16, r.y + 1 + i, d, "d", half - 16); });
      b.put(r.x, r.y + r.h - 1, "Esc or ? closes this panel", "d");
    },
    key(k) { if (k === "Esc" || k === "?" || k === "q") S.ov = null; return true; },
  },
  confirm: {
    draw(b, o, W, H) {
      const w = Math.min(Math.max(o.text.length + 8, 60), W - 8), x = Math.floor((W - w) / 2), y = Math.floor(H / 2) - 3;
      const r = b.box(x, y, w, 6, "Confirm", true);
      b.put(r.x, r.y, o.text, "b", r.w);
      b.put(r.x, r.y + 2, `y  ${o.yes}      n  Keep`, "", r.w);
      b.put(r.x, r.y + 3, "Enter also confirms. Esc keeps things as they are.", "d", r.w);
    },
    key(k, o) { if (k === "y" || k === "Enter") { S.ov = null; o.onYes(); } else if (k === "n" || k === "Esc" || k === "q") S.ov = null; return true; },
  },
  pick: {
    draw(b, o, W, H) {
      const w = Math.min(52, W - 8), h = Math.min(o.items.length + 4, H - 6), x = Math.floor((W - w) / 2), y = 4;
      const r = b.box(x, y, w, h, o.title, true);
      const lh = r.h - 1;
      const top = clamp(o.sel - lh + 1, 0, Math.max(0, o.items.length - lh));
      for (let i = 0; i < lh && top + i < o.items.length; i++) {
        const idx = top + i;
        b.put(r.x, r.y + i, (o.multi ? (o.set.has(idx) ? "[x] " : "[ ] ") : "") + o.items[idx], "", r.w);
        if (idx === o.sel) selRow(b, r.x, r.y + i, r.w, true);
      }
      b.put(r.x, r.y + r.h - 1, o.multi ? "Space toggles · Enter done · Esc cancel" : "Enter choose · Esc cancel", "d", r.w);
    },
    key(k, o) {
      if (listNav(k, o, o.items.length, 10)) return true;
      if (k === "Space" && o.multi) { o.set.has(o.sel) ? o.set.delete(o.sel) : o.set.add(o.sel); return true; }
      if (k === "Enter") { S.ov = null; o.onPick(o.multi ? o.set : o.sel); return true; }
      if (k === "Esc" || k === "q") { S.ov = null; return true; }
      return true;
    },
  },
  prompt: {
    draw(b, o, W, H) {
      const w = Math.min(70, W - 8), x = Math.floor((W - w) / 2), y = 5;
      const r = b.box(x, y, w, 7, o.title, true);
      b.put(r.x, r.y, o.label, "d", r.w);
      b.put(r.x, r.y + 2, o.value + "▏", "bu", r.w);
      b.put(r.x, r.y + 4, "Enter fetch and open · Ctrl+U clear · Esc cancel", "d", r.w);
    },
    key(k, o) {
      if (k === "Esc") { S.ov = null; return true; }
      if (k === "Enter") { S.ov = null; o.onSubmit(o.value); return true; }
      const nv = textEdit(k, o.value, false); if (nv !== null) o.value = nv;
      return true;
    },
  },
  compose: {
    draw(b, o, W, H) {
      const w = Math.min(80, W - 8), h = 12, x = Math.floor((W - w) / 2), y = Math.floor(H / 2) - 6;
      const r = b.box(x, y, w, h, o.title, true);
      const lines = wrapText((o.text || "").split("\n"), r.w);
      lines.slice(-(r.h - 2)).forEach((l, i, arr) => b.put(r.x, r.y + i, l + (i === arr.length - 1 ? "▏" : ""), "", r.w));
      if (!o.text) b.put(r.x, r.y, "▏Write your comment. Markdown works.", "d", r.w);
      b.put(r.x, r.y + r.h - 1, "Ctrl+S send · Ctrl+E $EDITOR · Esc keep as draft", "d", r.w);
    },
    key(k, o) {
      if (k === "Esc") { S.ov = null; if (o.text.trim()) { D.drafts[o.draftKey] = o.text; toast("Draft kept. Press c again to continue it."); } return true; }
      if (k === "C-s" || k === "C-Enter") { if (!o.text.trim()) { toast("Write something before you send"); return true; } S.ov = null; delete D.drafts[o.draftKey]; o.onSubmit(o.text.trim()); return true; }
      if (k === "C-e") { toast("Opens $EDITOR with this comment"); return true; }
      const nv = textEdit(k, o.text, true); if (nv !== null) o.text = nv;
      return true;
    },
  },
  clone: {
    draw(b, o, W, H) {
      const w = Math.min(74, W - 8), x = Math.floor((W - w) / 2), y = Math.floor(H / 2) - 6;
      const r = b.box(x, y, w, 11, "Clone " + repoLabel(o.repo), true);
      if (o.phase === "form") {
        b.put(r.x, r.y, pad("Into", 10), o.field === 0 ? "b" : "d"); b.put(r.x + 10, r.y, o.dest + (o.field === 0 ? "▏" : ""), o.field === 0 ? "u" : "", r.w - 10);
        b.put(r.x, r.y + 2, pad("Over", 10), o.field === 1 ? "b" : "d"); b.put(r.x + 10, r.y + 2, ["(•) SSH   ( ) HTTPS", "( ) SSH   (•) HTTPS"][o.proto], "", r.w - 10);
        b.put(r.x, r.y + 4, pad("As", 10), "d"); b.put(r.x + 10, r.y + 4, "jj colocated repository (from your config)", "d", r.w - 10);
        b.put(r.x, r.y + 7, "Tab next field · ← → change · Enter clone · Esc cancel", "d", r.w);
      } else {
        const bw = r.w - 8, fill = Math.round((o.pct / 100) * bw);
        b.put(r.x, r.y, (o.phase === "done" ? "Cloned into " : "Cloning into ") + o.dest, "b", r.w);
        b.put(r.x, r.y + 2, "█".repeat(fill) + "░".repeat(bw - fill) + rpad(Math.round(o.pct) + "%", 6), "", r.w);
        b.put(r.x, r.y + 4, o.pct < 40 ? "Receiving objects…" : o.pct < 90 ? "Resolving deltas…" : "Checking out " + repoOf(o.repo).branch + "…", "d", r.w);
        b.put(r.x, r.y + 7, o.phase === "done" ? "Enter close · e open the folder in $EDITOR" : "Esc cancel", "d", r.w);
      }
    },
    key(k, o) {
      if (o.phase === "form") {
        if (k === "Esc") { S.ov = null; return true; }
        if (k === "Tab" || k === "S-Tab" || k === "Down" || k === "Up") { o.field = 1 - o.field; return true; }
        if (o.field === 1 && (k === "Left" || k === "Right" || k === "Space")) { o.proto = 1 - o.proto; return true; }
        if (k === "Enter") { o.phase = "progress"; o.pct = 0; return true; }
        if (o.field === 0) { const nv = textEdit(k, o.dest, false); if (nv !== null) o.dest = nv; }
        return true;
      }
      if (o.phase === "progress" && k === "Esc") { S.ov = null; toast("Clone cancelled; nothing was written"); return true; }
      if (o.phase === "done" && (k === "Enter" || k === "Esc")) { S.ov = null; return true; }
      if (o.phase === "done" && k === "e") { S.ov = null; toast("Opened " + o.dest + " in $EDITOR"); return true; }
      return true;
    },
  },
};

const GLOBAL_KEYS = [
  ["1–5, F1–F5", "Switch section"],
  ["Ctrl+K, :", "Command menu"],
  ["?", "Keys for this screen"],
  ["Tab, ]", "Next tab"],
  ["Shift+Tab, [", "Previous tab"],
  ["j k, ↓ ↑", "Move down or up"],
  ["g G", "Go to top or bottom"],
  ["Ctrl+D Ctrl+U", "Half a page down or up"],
  ["Enter, l", "Open"],
  ["q, Esc, h", "Back"],
  ["/", "Filter or search"],
];
const SHORT = {
  "Open the repository": "open", "Clone to disk": "clone", "Star or unstar": "star", "Open a repository by address": "address", "Filter the list": "filter",
  "Open the selected item": "open", "Switch branch": "branch", "New issue or pull request": "new", "Open in $EDITOR": "edit", "Copy a link to the selected line": "link",
  "Open the issue": "open", "New issue": "new", "Close or reopen": "close", "Comment": "comment", "Edit labels": "labels",
  "Open the pull request": "open", "Open straight to the diff": "diff", "New pull request": "new", "Go to the diff": "diff", "Comment on the selected line, or on the pull": "comment", "Merge": "merge", "Close": "close",
  "Open the run at its first failing workflow": "open", "Run again": "rerun", "Cancel a running pipeline": "cancel", "Previous or next workflow": "workflow", "Fold or unfold a step": "fold", "Follow new log lines": "follow", "Search the log": "search", "Run this workflow again": "rerun",
  "Open the subject and mark it read": "open", "Mark read or unread": "read", "Mark all read": "all read",
  "Next field": "next field", "Submit": "submit", "Cancel": "cancel", "Write the description in $EDITOR": "$EDITOR", "Change the source kind": "source",
  "Next or previous file": "file", "Copy the commit hash": "copy",
};
const kLabel = (k) => ({ Enter: "Enter", Right: "→", Left: "←", Space: "Space", "C-s": "Ctrl+S", "C-e": "Ctrl+E", "S-Tab": "Shift+Tab" }[k] || k);
function screenKeys(v) {
  const scr = SCR[v.id];
  if (scr.formKeys) return scr.formKeys.map(([k, d]) => [k.replace("C-", "Ctrl+").replace("S-Tab", "Shift+Tab"), d]);
  const extra = { run: [["← → J K", "Previous or next workflow"], ["Enter", "Fold or unfold a step"]], pull: v.tab === 1 ? [["J K", "Next or previous file"]] : [], commit: [["J K", "Next or previous file"]] }[v.id] || [];
  return [...extra, ...(scr.keys || []).filter((e) => !e.when || e.when(v)).map((e) => [e.k.map(kLabel).join(" "), e.label])];
}

function handle(k) {
  if (S.ov) return OV[S.ov.type].key(k, S.ov);
  const v = cur(), scr = SCR[v.id];
  if (k === "C-k") { S.ov = { type: "palette", q: "", sel: 0 }; return true; }
  if (scr.captures?.(v)) return scr.key(k, v);
  if (v.filtering) {
    if (k === "Esc") { v.filtering = false; v.q = ""; return true; }
    if (k === "Enter") { v.filtering = false; return true; }
    if (k === "Down" || k === "Up") { v.filtering = false; return handle(k); }
    const nv = textEdit(k, v.q || "", false); if (nv !== null) { v.q = nv; v.sel = 0; v.top = 0; }
    return true;
  }
  if (k === "Esc" && v.q) { v.q = ""; return true; }
  if (k === ":") { S.ov = { type: "palette", q: "", sel: 0 }; return true; }
  if (scr.key?.(k, v)) return true;
  for (const e of scr.keys || []) if (e.k.includes(k) && (!e.when || e.when(v))) { e.fn(v); return true; }
  if (scr.list && scr.items && listNav(k, v, scr.items(v).length, 20)) return true;
  const tabs = scr.tabs?.(v);
  if (tabs && (k === "Tab" || k === "]")) { v.tab = (v.tab + 1) % tabs.length; v.sel = 0; v.top = 0; v.q = ""; return true; }
  if (tabs && (k === "S-Tab" || k === "[")) { v.tab = (v.tab - 1 + tabs.length) % tabs.length; v.sel = 0; v.top = 0; v.q = ""; return true; }
  if (k === "?") { S.ov = { type: "help" }; return true; }
  const m = /^(?:F)?([1-5])$/.exec(k);
  if (m) { goSection(SECTIONS[+m[1] - 1].id); return true; }
  if (k === "q" || k === "Esc" || k === "h" || k === "Left" || k === "Backspace") { if (pop()) return true; if (k === "q") toast("Press Ctrl+C to quit the client"); return true; }
  return false;
}

function badges() {
  return {
    pulls: D.PULLS.filter((p) => p.state === "open" && p.rel.includes("participating")).length || "",
    pipelines: D.RUNS.some((r) => r.status === "failed") ? "✗" : D.RUNS.some((r) => r.status === "running") ? "●" : "",
    notifs: D.NOTIFS.filter((n) => n.unread).length || "",
  };
}
function crumbs() { return stack().map((v) => SCR[v.id].crumb(v)); }

function render() {
  const [W, H] = SIZES[S.size];
  const b = new Buf(W, H, S.skin);
  const v = cur(), scr = SCR[v.id];
  const tabs = scr.tabs ? scr.tabs(v) : null;
  const bd = badges();
  const secName = SECTIONS.find((s) => s.id === S.sec).name;
  const crumb = crumbs().slice(-3).join(" › ");
  if (b.modern) return renderModern(b, W, H, v, scr, tabs, bd, secName, crumb);
  let content;
  if (S.layout === 1) {
    const sw = 26;
    const sb = b.box(0, 0, sw, H - 1, "tangled");
    let y = sb.y;
    for (const s of SECTIONS) {
      const active = s.id === S.sec;
      b.put(sb.x - 1, y, " " + pad(`${s.n} ${s.name}`, sb.w - 2) + rpad(bd[s.id] || "", 2), active ? "rb" : "", sb.w + 1);
      y++;
      if (active) {
        const st = stack();
        st.slice(1).forEach((sv, i) => { b.put(sb.x + 1 + i, y, "└ " + SCR[sv.id].crumb(sv).split(" › ").pop(), "d", sb.w - 1 - i); y++; });
        if (tabs) {
          const ind = sb.x + 1 + Math.max(0, st.length - 1);
          tabs.forEach((t, i) => { b.put(ind, y, (i === v.tab ? "▸ " : "  ") + t, i === v.tab ? "b" : "d", sb.w - (ind - sb.x)); y++; });
        }
        y++;
      }
    }
    b.put(sb.x, sb.y + sb.h - 2, "Ctrl+K  commands", "d");
    b.put(sb.x, sb.y + sb.h - 1, "?       keys", "d");
    content = b.box(sw, 0, W - sw, H - 1, crumb, true);
  } else if (S.layout === 2) {
    let x = 0;
    x += b.put(x, 0, " tangled ", "b") + 1;
    for (const s of SECTIONS) {
      const t = ` ${s.n} ${s.name}${bd[s.id] ? " " + bd[s.id] : ""} `;
      x += b.put(x, 0, t, s.id === S.sec ? "rb" : "") + 1;
    }
    if (x + 24 <= W) b.put(W - 22, 0, rpad("Ctrl+K commands  ? keys", 22), "d");
    b.put(0, 1, "─".repeat(W), "d");
    let tx = 1;
    tx += b.put(tx, 2, crumb, "b", W - 2) + 3;
    if (tabs) tabs.forEach((t, i) => { tx += b.put(tx, 2, ` ${t} `, i === v.tab ? "r" : "d") + 1; });
    content = b.box(0, 3, W, H - 4, null, true);
  } else {
    const sw = 22;
    const sb = b.box(0, 0, sw, H - 1, "tangled");
    SECTIONS.forEach((s, i) => { b.put(sb.x - 1, sb.y + i * 2, " " + pad(`${s.n} ${s.name}`, sb.w - 2) + rpad(bd[s.id] || "", 2), s.id === S.sec ? "rb" : "", sb.w + 1); });
    b.put(sb.x, sb.y + sb.h - 2, "Ctrl+K cmds", "d");
    b.put(sb.x, sb.y + sb.h - 1, "?      keys", "d");
    let tx = sw + 1;
    if (tabs) { tabs.forEach((t, i) => { tx += b.put(tx, 0, ` ${t} `, i === v.tab ? "rb" : "d"); if (i < tabs.length - 1) tx += b.put(tx, 0, "│", "d"); }); }
    else b.put(tx, 0, " " + scr.name, "d");
    content = b.box(sw, 1, W - sw, H - 2, crumb, true);
  }
  scr.draw(b, content, v);
  const ctx = scr.context ? scr.context(v) : secName;
  let sx = b.put(0, H - 1, " " + secName.toUpperCase() + " ", "rb") + 1;
  sx += b.put(sx, H - 1, ctx, "d", Math.floor(W * 0.45));
  const hintKeys = screenKeys(v).filter(([, d]) => SHORT[d]).slice(0, 5).map(([k, d]) => `${k.split(" ")[0]} ${SHORT[d]}`).join("  ");
  const right = S.toast && Date.now() < S.toastUntil ? S.toast : (hintKeys ? hintKeys + "  " : "") + "? keys";
  const rw = Math.min(right.length, W - sx - 2);
  b.put(W - rw - 1, H - 1, right.length > rw ? right.slice(0, rw - 1) + "…" : right, S.toast && Date.now() < S.toastUntil ? "b" : "d");
  if (S.ov) { dimAll(b); OV[S.ov.type].draw(b, S.ov, W, H); }
  return b;
}
const BADGE_TONE = { pulls: "a", pipelines: "", notifs: "a" };
function badgeTone(id, val) { return id === "pipelines" ? (val === "✗" ? "x" : "y") : BADGE_TONE[id] || ""; }
function sideSection(b, s, y, w, bd) {
  const active = s.id === S.sec;
  if (active) { b.fill(0, y, w, 1, "E"); b.put(0, y, "┃", "f"); }
  b.put(2, y, String(s.n), "d");
  b.put(4, y, s.name, active ? "b" : "", w - 9);
  const val = String(bd[s.id] || "");
  if (val) b.put(w - 2 - val.length, y, val, badgeTone(s.id, val));
}
function chip(b, x, y, text, on) { if (on) b.fill(x, y, text.length + 2, 1, "E"); b.put(x + 1, y, text, on ? "b" : "d"); return text.length + 2; }
function keyHints(b, x, y, w, pairs) {
  const parts = [];
  let used = 0;
  for (const [k, d] of pairs) { const len = k.length + 1 + d.length + (parts.length ? 3 : 0); if (used + len > w) break; parts.push([k, d]); used += len; }
  let cx = x + w - used;
  parts.forEach(([k, d], i) => { if (i) cx += 3; cx += b.put(cx, y, k, ""); cx += b.put(cx, y, " " + d, "d"); });
}
function renderModern(b, W, H, v, scr, tabs, bd, secName, crumb) {
  let content, fx;
  if (S.layout === 1) {
    const sw = 28;
    b.fill(0, 0, sw, H, "P");
    b.put(2, 1, "tangled", "b");
    let y = 3;
    for (const s of SECTIONS) {
      sideSection(b, s, y, sw, bd);
      y++;
      if (s.id === S.sec) {
        const st = stack();
        st.slice(1).forEach((sv, i) => { b.put(4 + i, y, "└ " + SCR[sv.id].crumb(sv).split(" › ").pop(), "d", sw - 6 - i); y++; });
        if (tabs) {
          const ind = 4 + Math.max(0, st.length - 1);
          tabs.forEach((t, i) => { b.put(ind, y, (i === v.tab ? "› " : "  ") + t, i === v.tab ? "b" : "d", sw - 2 - ind); if (i === v.tab) b.put(ind, y, "›", "f"); y++; });
        }
        y++;
      }
    }
    b.put(2, H - 3, "Ctrl+K", ""); b.put(9, H - 3, "commands", "d");
    b.put(2, H - 2, "?", ""); b.put(9, H - 2, "keys", "d");
    fx = sw + 2;
    b.put(fx, 1, crumb, "b", W - fx - 2);
    content = { x: fx, y: 3, w: W - fx - 2, h: H - 5 };
  } else if (S.layout === 2) {
    let x = 2;
    x += b.put(x, 1, "tangled", "b") + 3;
    for (const s of SECTIONS) {
      const on = s.id === S.sec, val = String(bd[s.id] || "");
      const label = `${s.n} ${s.name}` + (val ? "  " + val : "");
      chip(b, x, 1, label, on);
      if (val) b.put(x + 1 + label.length - val.length, 1, val, badgeTone(s.id, val));
      x += label.length + 3;
    }
    if (x + 24 <= W) { b.put(W - 23, 1, "Ctrl+K", ""); b.put(W - 16, 1, "commands", "d"); }
    let tx = 2;
    tx += b.put(tx, 3, crumb, "b", W - 4) + 3;
    if (tabs) tabs.forEach((t, i) => { tx += chip(b, tx, 3, t, i === v.tab) + 1; });
    fx = 2;
    content = { x: 2, y: 5, w: W - 4, h: H - 7 };
  } else {
    const sw = 22;
    b.fill(0, 0, sw, H, "P");
    b.put(2, 1, "tangled", "b");
    SECTIONS.forEach((s, i) => sideSection(b, s, 3 + i * 2, sw, bd));
    b.put(2, H - 3, "Ctrl+K", ""); b.put(9, H - 3, "commands", "d");
    b.put(2, H - 2, "?", ""); b.put(9, H - 2, "keys", "d");
    fx = sw + 2;
    let tx = fx - 1;
    if (tabs) tabs.forEach((t, i) => { tx += chip(b, tx, 1, t, i === v.tab) + 1; });
    else b.put(fx, 1, scr.name, "d");
    b.put(fx, 3, crumb, "b", W - fx - 2);
    content = { x: fx, y: 5, w: W - fx - 2, h: H - 7 };
  }
  scr.draw(b, content, v);
  const ctx = scr.context ? scr.context(v) : secName;
  let sx = fx;
  sx += b.put(sx, H - 1, secName, "a") + 2;
  if (ctx !== secName) sx += b.put(sx, H - 1, ctx, "d", Math.floor((W - fx) * 0.45));
  const pairs = screenKeys(v).filter(([, d]) => SHORT[d]).slice(0, 5).map(([k, d]) => [k.split(" ")[0], SHORT[d]]);
  keyHints(b, sx + 3, H - 1, W - 2 - sx - 3, [...pairs, ["?", "keys"]]);
  if (S.toast && Date.now() < S.toastUntil) {
    const w = Math.min(S.toast.length + 6, 60), x = W - 2 - w;
    b.fill(x, 1, w, 3, "E");
    for (let j = 0; j < 3; j++) { b.put(x, 1 + j, "┃", "g"); b.put(x + w - 1, 1 + j, "┃", "g"); }
    b.put(x + 3, 2, S.toast, "", w - 6);
  }
  if (S.ov) {
    for (let y = 0; y < b.h; y++) for (let x = 0; x < b.w; x++) b.s[y][x] += "z";
    b.dialog = true;
    OV[S.ov.type].draw(b, S.ov, W, H);
  }
  return b;
}
function dimAll(b) { for (let y = 0; y < b.h; y++) for (let x = 0; x < b.w; x++) b.s[y][x] = "d"; }

function tick() {
  let changed = false;
  const o = S.ov;
  if (o?.type === "clone" && o.phase === "progress") {
    o.pct = Math.min(100, o.pct + 7);
    if (o.pct >= 100) { o.phase = "done"; repoOf(o.repo).local = o.dest; toast("Cloned " + repoLabel(o.repo) + " into " + o.dest); }
    changed = true;
  }
  const v = cur();
  if (v.fetchUntil) { changed = true; if (Date.now() >= v.fetchUntil) v.fetchUntil = 0; }
  if (v.id === "run" && !S.ov) {
    const run = runOf(v);
    v._t = (v._t || 0) + 1;
    if (run.status === "running" && v._t % 5 === 0) {
      const wf = run.workflows.findIndex((w) => w.status === "running");
      if (wf >= 0) {
        v.steps ||= {};
        const key = run.id + ":" + wf;
        v.steps[key] ||= stepsFor(run, run.workflows[wf]);
        const step = v.steps[key].find((s) => s.status === "running");
        if (step) {
          const next = STREAM[step.log.length - 3];
          if (next) step.log.push(next);
          else { step.status = "success"; step.dur = "74s"; run.workflows[wf].status = "success"; run.workflows[wf].dur = "1m 21s"; if (run.workflows.every((w) => w.status === "success")) { run.status = "success"; run.dur = "2m 01s"; toast("Pipeline " + run.sha + " succeeded"); } }
          changed = true;
        }
      }
    }
  }
  if (S.toast && Date.now() >= S.toastUntil) { S.toast = null; changed = true; }
  return changed;
}

function setSkin(name) { S.skin = name; if (opts.onLayout) opts.onLayout(S.layout); }
function setLayout(n) { S.layout = n; if (opts.onLayout) opts.onLayout(n); }
function reset() { D = seed(); freshState(S); }
return { handle, render, tick, S: () => S, cur, stack, push, goSection, setLayout, setSkin, reset, screenKeys, SCR, LAYOUTS, SIZES, GLOBAL_KEYS, Buf };
}
function tuiKeyName(e) {
  let k = e.key;
  if (["Shift", "Control", "Alt", "Meta", "CapsLock"].includes(k)) return null;
  const map = { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", Escape: "Esc", " ": "Space" };
  k = map[k] || k;
  if (e.ctrlKey || e.metaKey) return "C-" + (k.length === 1 ? k.toLowerCase() : k);
  if (e.altKey) return null;
  if (k === "Tab" && e.shiftKey) return "S-Tab";
  return k;
}
if (typeof module !== "undefined") module.exports = { createTui, tuiKeyName };
