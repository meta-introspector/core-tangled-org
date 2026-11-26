const SCREENS = {};

function listKeys(k, v, n, page = 10) {
  if (k === "j" || k === "Down") { v.sel = clamp(v.sel + 1, 0, n - 1); return true; }
  if (k === "k" || k === "Up") { v.sel = clamp(v.sel - 1, 0, n - 1); return true; }
  if (k === "g" || k === "Home") { v.sel = 0; return true; }
  if (k === "G" || k === "End") { v.sel = n - 1; return true; }
  if (k === "C-d" || k === "PageDown") { v.sel = clamp(v.sel + page, 0, n - 1); return true; }
  if (k === "C-u" || k === "PageUp") { v.sel = clamp(v.sel - page, 0, n - 1); return true; }
  if (k === "/") { v.filtering = true; v.q = ""; return true; }
  return false;
}

function selRow(b, x, y, w, h) {
  b.fill(x, y, w, h, "E");
}

function drawList(b, r, v, n, rowH, gap, row) {
  if (!n) { b.put(r.x + 2, r.y + 1, v.q ? "Nothing matches the filter." : "Nothing here.", "d"); return; }
  v.sel = clamp(v.sel, 0, n - 1);
  const per = rowH + gap, vis = Math.max(1, Math.floor((r.h + gap) / per));
  if (v.sel < v.top) v.top = v.sel;
  if (v.sel >= v.top + vis) v.top = v.sel - vis + 1;
  v.top = clamp(v.top, 0, Math.max(0, n - vis));
  for (let i = 0; i < vis && v.top + i < n; i++) {
    const idx = v.top + i, y = r.y + i * per, on = idx === v.sel;
    if (on) selRow(b, r.x, y, r.w, rowH);
    row(b, r.x + 2, y, r.w - 4, idx, on);
  }
  b.scrollbar(r.x + r.w - 1, r.y, r.h, n, v.top, vis);
}

function drawGroups(b, r, v, groups, row) {
  const rows = [];
  let n = 0;
  groups.filter((g) => g.items.length).forEach((g, gi) => { if (gi) rows.push(null); rows.push({ head: g.name, count: g.items.length }); g.items.forEach((it) => rows.push({ it, idx: n++ })); });
  if (!n) { b.put(r.x + 2, r.y + 1, v.q ? "Nothing matches the filter." : "Nothing here.", "d"); return []; }
  v.sel = clamp(v.sel, 0, n - 1);
  const selAt = rows.findIndex((x) => x && x.idx === v.sel);
  if (selAt - 1 < v.top) v.top = Math.max(0, selAt - 1);
  if (selAt >= v.top + r.h) v.top = selAt - r.h + 1;
  for (let i = 0; i < r.h && v.top + i < rows.length; i++) {
    const it = rows[v.top + i], y = r.y + i;
    if (!it) continue;
    if (it.head) { segs(b, r.x + 2, y, r.w - 4, [[it.head, "ab"], [" " + it.count, "d"]]); continue; }
    if (it.idx === v.sel) selRow(b, r.x, y, r.w, 1);
    row(b, r.x + 2, y, r.w - 4, it.it, it.idx === v.sel);
  }
  b.scrollbar(r.x + r.w - 1, r.y, r.h, rows.length, v.top, r.h);
  return groups.flatMap((g) => g.items);
}

function filterField(b, x, y, w, v) {
  if (!v.filtering && !v.q) return;
  rsegs(b, x, y, w, [["/ ", "d"], [v.q + (v.filtering ? "▏" : ""), "a"]]);
}
function prompt(b, x, y, w, h, text, placeholder = "Write a comment", focus = true, bg = "E") {
  b.fill(x, y, w, h, bg);
  b.put(x + 3, y + 1, text || placeholder, text ? "" : "d", w - 6);
  if (focus) b.put(text ? x + 3 + Math.min(text.length, w - 6) : x + 2, y + 1, "▏", "");
}
const TRIGGER = /(?:^|[\s(])([@#])([\w.-]*)$/;
const AGE_UNIT = { m: 1, h: 60, d: 1440, w: 10080 };
function ageMinutes(age) { const m = /^(\d+)([mhdw])$/.exec(age || ""); return m ? +m[1] * AGE_UNIT[m[2]] : 0; }
function pullAuthors(p) { return [p.author, ...(p.comments && typeof p.comments === "object" ? Object.values(p.comments).flat().map((c) => c.author) : [])]; }
function issueAuthors(it) { return [it.author, ...(it.thread || []).flatMap((c) => [c.author, ...(c.replies || []).map((r) => r.author)])]; }
function userItem(handle) { return { kind: "user", handle, insert: `@${handle} ` }; }
function suggestions(D, t, participants) {
  const q = t.query.toLowerCase();
  if (t.char === "#") {
    return [...D.ISSUES.map((x) => ({ x, pull: false })), ...D.PULLS.map((x) => ({ x, pull: true }))]
      .sort((a, b) => ageMinutes(a.x.age) - ageMinutes(b.x.age))
      .filter(({ x }) => String(x.n).startsWith(q) || x.title.toLowerCase().includes(q))
      .slice(0, 8)
      .map(({ x, pull }) => ({ kind: "ticket", pull, n: x.n, title: x.title, state: x.state, insert: `#${x.n} ` }));
  }
  if (!q) return [...new Set(participants)].filter((h) => h !== ME).slice(0, 5).map(userItem);
  const people = [...new Set([...D.ISSUES.flatMap(issueAuthors), ...D.PULLS.flatMap(pullAuthors)])];
  return people.filter((h) => h.toLowerCase().startsWith(q)).slice(0, 8).map(userItem);
}
function typeahead(v, D, participants) {
  const m = TRIGGER.exec(v.draft || "");
  const t = m && { char: m[1], query: m[2], from: v.draft.length - m[2].length - 1 };
  if (!t || t.from !== v.taDismissed) v.taDismissed = -1;
  if (!t || t.from === v.taDismissed) return null;
  const items = suggestions(D, t, participants);
  if (!items.length && !t.query) return null;
  v.taSel = clamp(v.taSel || 0, 0, Math.max(0, items.length - 1));
  return { t, items };
}
function typeaheadKey(k, v, ta) {
  if (!ta) return false;
  const n = ta.items.length;
  if (k === "Down" || k === "Up") { if (!n) return false; v.taSel = (v.taSel + (k === "Down" ? 1 : n - 1)) % n; return true; }
  if (k === "Enter" || k === "Tab") { const it = ta.items[v.taSel]; if (!it) return false; v.draft = v.draft.slice(0, ta.t.from) + it.insert; v.taSel = 0; return true; }
  if (k === "Esc") { v.taDismissed = ta.t.from; return true; }
  return false;
}
function composeKey(k, v) {
  if (k === "Backspace") { v.draft = (v.draft || "").slice(0, -1); v.taSel = 0; return true; }
  if (k === "Space") { v.draft = (v.draft || "") + " "; v.taSel = 0; return true; }
  if (k.length === 1) { v.draft = (v.draft || "") + k; v.taSel = 0; return true; }
  return true;
}
function drawTypeahead(b, x, bottom, maxW, v, ta) {
  if (!ta) return;
  const w = Math.min(56, maxW), h = Math.max(1, ta.items.length) + 2;
  const px = clamp(x + ta.t.from - 2, x - 3, x - 3 + maxW - w), py = bottom - h;
  b.fill(px, py, w, h, "E");
  if (!ta.items.length) { b.put(px + 2, py + 1, "No matches", "d"); return; }
  ta.items.forEach((it, i) => {
    const y = py + 1 + i, on = i === v.taSel;
    if (on) b.fill(px, y, w, 1, "S");
    if (it.kind === "user") { b.avatar(px + 2, y, it.handle); b.put(px + 5, y, it.handle, on ? "b" : "", w - 7); return; }
    const tag = "#" + it.n;
    segs(b, px + 2, y, w - 5 - tag.length, [[STATE_GLYPH[it.state], STATE_TONE[it.state]], [" "], [it.title, on ? "b" : ""]]);
    b.put(px + w - 2 - tag.length, y, tag, "d");
  });
}
function labelsSegs(labels) { return labels.length ? [[labels.join(" "), "d"]] : []; }
function clip(s, n) { return s.length > n ? pad(s, n) : s; }
function authorCell(b, x, y, who, wide) { b.avatar(x, y, who); if (wide) b.put(x + 3, y, pad(who, 14), "d"); }
const GO_WORDS = new Set(["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var", "nil", "true", "false"]);
function syntaxSegs(text) {
  const out = [], re = /(\/\/.*$)|("(?:[^"\\]|\\.)*"?|'(?:[^'\\]|\\.)*'?|`[^`]*`?)|(\b\d[\d_]*\b)|([A-Za-z_]\w*)|(\s+|.)/g;
  let m;
  while ((m = re.exec(text))) {
    if (m[1]) out.push([m[1], "d"]);
    else if (m[2]) out.push([m[2], "y"]);
    else if (m[3]) out.push([m[3], "a"]);
    else if (m[4]) out.push([m[4], GO_WORDS.has(m[4]) ? "f" : ""]);
    else out.push([m[5]]);
  }
  return out;
}

const ISSUE_STATES = [["Open", ["open"]], ["Closed", ["closed"]], ["Completed", ["completed"]], ["All", ["open", "closed", "completed"]]];
const PULL_STATES = [["Open", ["open"]], ["Merged", ["merged"]], ["Closed", ["closed"]], ["All", ["open", "merged", "closed"]]];
function stateItems(list, states, v) {
  const q = (i) => !v.q || i.title.toLowerCase().includes(v.q.toLowerCase());
  return states[v.tab][1].flatMap((st) => list.filter((i) => i.state === st && q(i)));
}
function stateSummary(n, states, tab, noun) {
  const all = tab === states.length - 1, plural = n === 1 ? "" : "s";
  return [[all ? `${n} ${noun}${plural}` : `${n} ${states[tab][0].toLowerCase()} ${noun}${plural}`, "d"]];
}
function stateTabs(list, states) { return states.map(([name], i) => [name, stateItems(list, states, { tab: i }).length]); }
function drawByState(b, r, v, states, items, row) {
  if (v.tab === states.length - 1) drawGroups(b, r, v, states.slice(0, -1).map(([name, [st]]) => ({ name, items: items.filter((i) => i.state === st) })), row);
  else drawList(b, r, v, items.length, 1, 0, (b, x, y, w, i, on) => row(b, x, y, w, items[i], on));
}
function tabKeys(k, v, n) {
  if (k !== "]" && k !== "[") return false;
  v.tab = (v.tab + (k === "]" ? 1 : n - 1)) % n; v.sel = 0; v.top = 0;
  return true;
}
function listHeader(b, r, v, target, summary, tabs) {
  const labelOf = (i, on) => [[tabs[i][0], on ? "b" : "d"], ...(tabs[i][1] == null ? [] : [[" " + tabs[i][1], on ? "d" : "c"]])];
  const tw = tabStripWidth(tabs.length, v.tab, TAB_STYLES.filter, labelOf);
  if (segsWidth(summary) + 4 > r.w - tw - 2) b.fill(r.x + 2, r.head, r.w - tw - 2, 1);
  tabStrip(b, r.x + r.w - tw, r.head, tabs.length, v.tab, TAB_STYLES.filter, labelOf, target, (i) => { v.tab = i; v.sel = 0; v.top = 0; });
  if (v.filtering || v.q) { b.fill(r.x + 2, r.head, r.w - tw - 6, 1); segs(b, r.x + 2, r.head, r.w - tw - 6, [["/ ", "d"], [v.q + (v.filtering ? "▏" : ""), "a"]]); }
}
function railIssues(D, v) { return stateItems(D.ISSUES, ISSUE_STATES, v); }
const COMMENT_ICON = "";
SCREENS.issues = {
  title: () => "Issues",
  summary: (v, ctx) => stateSummary(railIssues(ctx.D, { tab: v.tab }).length, ISSUE_STATES, v.tab, "issue"),
  context: () => REPO.path,
  actions: () => [["n", "New issue", null], ["x", "Close or reopen", null], ["l", "Edit labels", null], ["]", "Next state", null]],
  key(k, v, ctx) {
    const items = railIssues(ctx.D, v);
    if (tabKeys(k, v, ISSUE_STATES.length)) return true;
    if (k === "Enter" && items[v.sel]) { ctx.push("issue", { n: items[v.sel].n }); return true; }
    if (k === "x" && items[v.sel]) { const it = items[v.sel]; it.state = it.state === "open" ? "closed" : "open"; return true; }
    if (k === "n") { ctx.toast("Opens the new issue form"); return true; }
    return listKeys(k, v, items.length);
  },
  draw(b, r, v, ctx, target) {
    const items = railIssues(ctx.D, v);
    listHeader(b, r, v, target, SCREENS.issues.summary(v, ctx), stateTabs(ctx.D.ISSUES, ISSUE_STATES));
    const tagsMax = Math.max(0, ...items.map((it) => it.labels.join(" ").length));
    const row = (b, x, y, w, it, on) => {
      const mine = it.assignee === ME || it.author === ME;
      const names = w >= 85, tagsW = w >= 64 ? tagsMax : 0;
      const ax = x + w - 11 - (names ? 17 : 2), tx = ax - 2 - tagsW;
      segs(b, x, y, tx - x - 1, [[mine ? "@" : " ", "a"], [" "], [STATE_GLYPH[it.state], STATE_TONE[it.state]], [" "], [rpad("#" + it.n, 4), "d"], ["  "], [clip(it.title, tx - x - 11), on ? "b" : ""]]);
      if (tagsW) segs(b, tx, y, tagsW, labelsSegs(it.labels));
      authorCell(b, ax, y, it.author, names);
      rsegs(b, x, y, w, [[it.comments ? `${COMMENT_ICON} ${pad(String(it.comments), 2)}` : "    ", "d"], [rpad(it.age, 5), "d"]]);
    };
    drawByState(b, r, v, ISSUE_STATES, items, row);
  },
};

SCREENS.pulls = {
  title: () => "Pull requests",
  summary: (v, ctx) => stateSummary(railPulls(ctx.D, { tab: v.tab }).length, PULL_STATES, v.tab, "pull request"),
  context: () => REPO.path,
  actions: () => [["n", "New pull request from " + REPO.branch, null], ["m", "Merge", null], ["d", "Open straight to the diff", null], ["]", "Next state", null]],
  key(k, v, ctx) {
    const items = railPulls(ctx.D, v);
    if (tabKeys(k, v, PULL_STATES.length)) return true;
    if ((k === "Enter" || k === "d") && items[v.sel]) { ctx.push("pull", { n: items[v.sel].n }); return true; }
    if (k === "m" && items[v.sel]) { ctx.toast(`Asks before merging #${items[v.sel].n}`); return true; }
    if (k === "n") { ctx.toast("Opens the new pull request form"); return true; }
    return listKeys(k, v, items.length);
  },
  draw(b, r, v, ctx, target) {
    const items = railPulls(ctx.D, v);
    listHeader(b, r, v, target, SCREENS.pulls.summary(v, ctx), stateTabs(ctx.D.PULLS, PULL_STATES));
    drawByState(b, r, v, PULL_STATES, items, (b, x, y, w, p, on) => {
      const wide = w >= 80;
      const ax = x + w - 19 - (wide ? 17 : 2);
      segs(b, x, y, ax - x - 2, [[STATE_GLYPH[p.state], STATE_TONE[p.state]], [" "], [rpad("#" + p.n, 4), "d"], ["  "], [clip(p.title, ax - x - 10), on ? "b" : ""]]);
      authorCell(b, ax, y, p.author, wide);
      rsegs(b, x, y, w - 9, [["+" + p.add, "g"], [" −" + p.del, "x"]]);
      rsegs(b, x, y, w, [[GLYPH[p.ci], TONE[p.ci]], [rpad(p.age, 5), "d"]]);
    });
  },
};
function railPulls(D, v) { return stateItems(D.PULLS, PULL_STATES, v); }

const NOTIF_VERB = { comment: "commented on", ci: "pipeline failed on", review: "requested your review on", issue: "opened", merged: "merged", mention: "mentioned you in", star: "starred", closed: "closed" };
const NOTIF_VIEWS = ["All", "By repository", "By person"];
function notifItems(D, v) { return D.NOTIFS.filter((n) => !v.q || (n.title + n.who + n.excerpt).toLowerCase().includes(v.q.toLowerCase())).sort((a, b) => ageMinutes(a.age) - ageMinutes(b.age)); }
function notifLine(n) { return [[n.who, "b"], [" " + NOTIF_VERB[n.kind] + " ", "d"], [n.what || n.title, n.what ? "" : "d"]]; }
function openNotif(n, ctx) { n.unread = false; if (n.target === "review") ctx.push("pull", { n: +n.what.replace(/\D/g, "") }); else if (n.target === "issue") ctx.push("issue", { n: +n.what.replace(/\D/g, "") }); else if (n.target === "log") ctx.push("log", {}); else ctx.toast("Nothing to open for a star"); }
SCREENS.notifications = {
  title: () => "Notifications",
  summary: (v, ctx) => [[`${ctx.D.NOTIFS.filter((n) => n.unread).length} unread`, "d"]],
  context: (v, ctx) => `${ctx.D.NOTIFS.filter((n) => n.unread).length} unread across all repositories`,
  actions: () => [["r", "Mark read or unread", null], ["R", "Mark all read", null], ["]", "Next view", null]],
  key(k, v, ctx) {
    if (tabKeys(k, v, NOTIF_VIEWS.length)) return true;
    const items = v.flat || notifItems(ctx.D, v);
    const n = items[v.sel];
    if (k === "Enter" && n) { openNotif(n, ctx); return true; }
    if (k === "r" && n) { n.unread = !n.unread; return true; }
    if (k === "R") { ctx.D.NOTIFS.forEach((x) => { x.unread = false; }); return true; }
    return listKeys(k, v, items.length);
  },
  draw(b, r, v, ctx, target) {
    const items = notifItems(ctx.D, v);
    listHeader(b, r, v, target, SCREENS.notifications.summary(v, ctx), NOTIF_VIEWS.map((name) => [name]));
    const row = (b, x, y, w, n, on) => {
      b.put(x, y, n.unread ? "●" : " ", "a");
      segs(b, x + 5, y, w - 53, notifLine(n));
      b.put(x + w - 46, y, pad(n.title, 40), on ? "" : "d");
      rsegs(b, x, y, w, [[rpad(n.age, 4), "d"]]);
      if (n.kind !== "ci") b.avatar(x + 2, y, n.who);
    };
    const by = [null, "repo", "who"][v.tab];
    if (!by) { drawList(b, r, v, items.length, 1, 0, (b, x, y, w, i, on) => row(b, x, y, w, items[i], on)); v.flat = items; return; }
    v.flat = drawGroups(b, r, v, [...new Set(items.map((n) => n[by]))].map((name) => ({ name, items: items.filter((n) => n[by] === name) })), row);
  },
};

function runItems(D, v) { return D.RUNS.filter((r) => !v.q || (r.msg + r.branch + r.trigger).toLowerCase().includes(v.q.toLowerCase())); }
SCREENS.pipelines = {
  title: () => "Pipelines",
  summary: (v, ctx) => { const R = ctx.D.RUNS, f = R.filter((x) => x.status === "failed").length, g = R.filter((x) => x.status === "running").length; return [[`${R.length} runs · ${f} failed · ${g} running`, "d"]]; },
  context: () => REPO.path,
  actions: () => [["r", "Run again", null], ["x", "Cancel a running pipeline", null]],
  key(k, v, ctx) {
    const items = runItems(ctx.D, v);
    if (k === "Enter" && items[v.sel]) { ctx.push("log", { sha: items[v.sel].sha }); return true; }
    if (k === "r" && items[v.sel]) { ctx.toast(`Started ${items[v.sel].sha} again`); return true; }
    return listKeys(k, v, items.length);
  },
  draw(b, r, v, ctx, target) {
    const items = runItems(ctx.D, v);
    filterField(b, r.x, r.head, r.w - 2, v);
    drawList(b, r, v, items.length, 1, 0, (b, x, y, w, i, on) => {
      const run = items[i], sum = wfSummary(run);
      segs(b, x, y, w - 24, [[GLYPH[run.status], TONE[run.status]], [" "], [run.sha, "d"], ["  "], [pad(run.trigger === "push" ? run.branch : run.trigger, 12), "d"], [" "], [run.msg, on ? "b" : ""]]);
      rsegs(b, x, y, w, [sum, [rpad(run.age, 5), "d"]]);
    });
  },
};
function wfSummary(run) {
  const n = run.workflows.length, count = (st) => run.workflows.filter((w) => w.status === st).length;
  if (count("failed")) return [`${count("failed")} of ${n} failed`, "x"];
  if (count("running")) return [`${count("success")} of ${n} done`, "y"];
  if (run.status === "blocked") return ["needs approval", "y"];
  return [n === 1 ? "1 workflow" : `${n} workflows`, "d"];
}

function settingRows(D) { return D.SETTINGS.flatMap((g) => g.items.map((it) => Object.assign(it, { group: g.group }))); }
function settingValue(it) {
  if (it.kind === "toggle") return [it.value ? "On" : "Off", it.value ? "g" : "d"];
  return [it.value, it.kind === "info" ? "d" : ""];
}
function changeSetting(it, ctx) {
  if (it.kind === "toggle") it.value = !it.value;
  else if (it.kind === "choice") it.value = it.options[(it.options.indexOf(it.value) + 1) % it.options.length];
  else if (it.kind === "text") ctx.toast("Edits the command in place");
  else ctx.toast(it.help);
}
SCREENS.settings = {
  title: () => "Settings",
  summary: () => null,
  context: () => "Saved in ~/.config/tangled/config.toml",
  key(k, v, ctx) {
    const D = ctx.D;
    const items = settingRows(D).filter((it) => !v.q || (it.label + it.group).toLowerCase().includes(v.q.toLowerCase()));
    if ((k === "Enter" || k === "Space") && items[v.sel]) { changeSetting(items[v.sel], ctx); return true; }
    return listKeys(k, v, items.length);
  },
  draw(b, r, v, ctx, target) {
    const items = settingRows(ctx.D);
    const shown = items.filter((it) => !v.q || (it.label + " " + it.group).toLowerCase().includes(v.q.toLowerCase()));
    prompt(b, r.x, r.head - 1, r.w, 3, v.q, "Type to filter settings", !v.moved, "P");
    if (v.q) rsegs(b, r.x, r.head, r.w - 2, [[`${shown.length} of ${items.length}`, "d"]]);
    drawList(b, { x: r.x, y: r.y, w: r.w, h: r.h - 2 }, v, shown.length, 1, 0, (b, x, y, w, i, on) => {
      const it = shown[i];
      segs(b, x, y, w - 28, [[pad(it.group, 15), "d"], [it.label, on ? "b" : ""]]);
      rsegs(b, x, y, w, [settingValue(it)]);
    });
    const sel = shown[v.sel];
    if (sel?.help) b.put(r.x + 2, r.y + r.h - 1, sel.help, "d", r.w - 4);
  },
};
SCREENS.settings.key = ((orig) => function (k, v, ctx) {
  if (!v.filtering && k.length === 1 && /[a-zA-Z]/.test(k) && !"jkgG".includes(k)) { v.filtering = true; v.q = k; v.sel = 0; v.moved = false; return true; }
  if (["j", "k", "g", "G", "Up", "Down", "Home", "End", "C-d", "C-u", "PageUp", "PageDown"].includes(k)) v.moved = true;
  return orig.call(this, k, v, ctx);
})(SCREENS.settings.key);

function pullOf(D, v) { return D.PULLS.find((p) => p.n === (v.n || 341)) || D.PULLS[0]; }
function diffRows(p) {
  const rows = [];
  p.files.forEach((f, fi) => {
    rows.push({ kind: "file", f, fi });
    let o = 0, n = 0;
    f.lines.forEach((l, i) => {
      if (l.startsWith("@@")) { const m = /-(\d+)(?:,\d+)? \+(\d+)/.exec(l); o = +m[1]; n = +m[2]; rows.push({ kind: "hunk", text: l, fi }); return; }
      const t = l[0], row = { kind: t, text: l.slice(1), o: t !== "+" ? o : "", n: t !== "-" ? n : "", key: f.path + ":" + i, fi };
      if (t !== "+") o++;
      if (t !== "-") n++;
      rows.push(row);
      const th = p.comments[row.key];
      if (th) rows.push({ kind: "thread", thread: th, key: row.key, fi });
    });
    rows.push({ kind: "gap", fi });
  });
  return rows;
}
function commentBox(b, x, y, w, v, targets) {
  prompt(b, x, y, w, 4, v.draft);
  let cx = x + 3;
  targets.forEach((t, i) => { const on = i === (v.target || 0); cx += b.put(cx, y + 2, on ? "● " : "○ ", on ? "a" : "d") + b.put(cx + 2, y + 2, t, on ? "" : "d") + 3; });
  rsegs(b, x, y + 2, w - 2, [["tab", ""], [" target", "d"]]);
}
function issueOf(D, v) { return D.ISSUES.find((i) => i.n === (v.n || 212)) || D.ISSUES[0]; }
const REACTION_KINDS = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"];
function issueCards(it) {
  const cards = [{ kind: "body", who: it.author, body: it.body, c: it }];
  for (const c of it.thread) {
    if (c.event) { cards.push({ kind: "event", who: c.author, c }); continue; }
    cards.push({ kind: "comment", who: c.author, body: c.body, c });
    (c.replies || []).forEach((r) => cards.push({ kind: "reply", who: r.author, body: r.body, c: r, parent: c }));
  }
  return cards;
}
const REF_TOKEN = /((?:^|(?<=[\s(]))@(?:[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z][a-zA-Z0-9-]*\b|(?:^|(?<=[\s(]))#\d+\b)/;
function refSegs(D, para) {
  const out = [];
  for (const part of para.split(REF_TOKEN)) {
    if (!part) continue;
    if (part[0] === "@" && REF_TOKEN.test(part)) { out.push([part, "b"]); continue; }
    const x = part[0] === "#" && REF_TOKEN.test(part) && (D.PULLS.find((p) => p.n === +part.slice(1)) || D.ISSUES.find((i) => i.n === +part.slice(1)));
    if (x) out.push([STATE_GLYPH[x.state], STATE_TONE[x.state]], [" " + x.title, "b"], [" " + part, "d"]);
    else out.push([part, ""]);
  }
  return out;
}
function wrapSegs(segs, w) {
  const words = [];
  segs.forEach(([t, st]) => t.split(/( )/).forEach((tok) => { if (tok) words.push([tok, st]); }));
  const lines = [[]];
  let len = 0;
  for (const [tok, st] of words) {
    if (tok === " ") { if (len) { lines[lines.length - 1].push([" ", st]); len++; } continue; }
    if (len && len + tok.length > w) { const last = lines[lines.length - 1]; if (last.length && last[last.length - 1][0] === " ") last.pop(); lines.push([]); len = 0; }
    lines[lines.length - 1].push([tok, st]);
    len += tok.length;
  }
  return lines;
}
function bodyLines(D, body, w) { return [].concat(body).flatMap((para) => (para === "" ? [[]] : wrapSegs(refSegs(D, para), w))); }
function cardRefs(D, card) {
  const text = [].concat(card.body || []).join("\n"), seen = new Set(), out = [];
  for (const m of text.matchAll(/(?:^|[\s(])#(\d+)\b/g)) {
    const n = +m[1];
    if (seen.has(n)) continue;
    seen.add(n);
    const pull = D.PULLS.find((p) => p.n === n), issue = D.ISSUES.find((i) => i.n === n);
    if (pull || issue) out.push({ n, pull: !!pull, x: pull || issue });
  }
  return out;
}
const ACT_KEYS = { react: "+", reply: "r", refs: "o", labels: "l", assign: "a", subscribe: "s", close: "x", reopen: "x", complete: "X", edit: "e", uri: "y", report: "!", delete: "D", merge: "m", comment: "c", range: "S-Enter", toggle: "S-Enter", editor: "e", link: "y", path: "y", prevRound: "h", nextRound: "l" };
function keyLabel(k) { return !k ? "" : k === "S-Enter" ? "shift+enter" : /^[A-Z]$/.test(k) ? "shift+" + k.toLowerCase() : k; }
function actionItems(list, run) { return list.map((a) => a && { label: a[0], hint: keyLabel(ACT_KEYS[a[1]]), run: () => run(a[1]) }); }
function actByKey(list, k) { return list.find((a) => a && ACT_KEYS[a[1]] === k); }
function reactionItems(run) { return REACTION_KINDS.map((e, i) => ({ label: `${e}  ${REACTION_NAMES[e]}`, key: String(i + 1), hint: String(i + 1), run: () => run(e) })); }
function refItems(D, card, ctx) { return cardRefs(D, card).map((r, i) => ({ label: `${r.pull ? "Pull" : "Issue"} #${r.n}  ${r.x.title}`, key: String(i + 1), hint: String(i + 1), run: () => ctx.push(r.pull ? "pull" : "issue", { n: r.n }) })); }
function cardActions(card, it, D) {
  const own = card.who === ME, refs = cardRefs(D, card).length > 0;
  if (card.kind === "body") {
    return [
      ["React", "react"], ...(refs ? [["References", "refs"]] : []), ["Edit labels", "labels"], ["Assign", "assign"], [it.subscribed ? "Unsubscribe" : "Subscribe", "subscribe"], null,
      ...(it.state === "open" ? [["Close issue", "close"], ["Close as completed", "complete"]] : [["Reopen issue", "reopen"]]), null,
      ["Edit", "edit"], ["Copy AT URI", "uri"],
      ...(own ? [] : [null, ["Report issue", "report"], ["Report user", "reportUser"]]), null,
      ["Delete", "delete"],
    ];
  }
  const noun = card.kind === "reply" ? "reply" : "comment";
  return [
    ["React", "react"], ["Reply", "reply"], ...(refs ? [["References", "refs"]] : []), null,
    ...(own ? [[`Edit ${noun}`, "edit"], [`Delete ${noun}`, "delete"], null] : []),
    ["Copy AT URI", "uri"],
    ...(own ? [] : [null, [`Report ${noun}`, "report"], ["Report user", "reportUser"]]),
  ];
}
const REACTION_NAMES = { "👍": "Thumbs up", "👎": "Thumbs down", "😆": "Laugh", "🎉": "Hooray", "🫤": "Confused", "❤️": "Heart", "🚀": "Rocket", "👀": "Eyes" };
function cardName(card, it) { return card.kind === "body" ? `issue #${it.n}` : `${card.who}'s ${card.kind}`; }
function openCardMenu(card, it, v, ctx) {
  const title = card.kind === "body" ? `Issue #${it.n}` : `${card.kind === "reply" ? "Reply" : "Comment"} by ${card.who}`;
  ctx.openMenu(title, actionItems(cardActions(card, it, ctx.D), (act) => runCardAction(act, card, it, v, ctx)));
}
function startComment(v, replyTo) { v.composing = true; v.draft = ""; v.replyTo = replyTo || null; }
function runCardAction(act, card, it, v, ctx) {
  if (act === "react") { ctx.openMenu(`React to ${cardName(card, it)}`, reactionItems((e) => react(card, e))); return; }
  if (act === "reply") { startComment(v, card.parent || card.c); return; }
  if (act === "refs") { ctx.openMenu(`References in ${cardName(card, it)}`, refItems(ctx.D, card, ctx)); return; }
  if (act === "close" || act === "complete") { it.state = act === "close" ? "closed" : "completed"; return; }
  if (act === "reopen") { it.state = "open"; return; }
  if (act === "subscribe") { it.subscribed = !it.subscribed; ctx.toast(it.subscribed ? `Subscribed to #${it.n}` : `Unsubscribed from #${it.n}`); return; }
  const toasts = { labels: "Opens the label picker", assign: "Opens the assignee picker", edit: `Opened it in ${REPO.editor}`, uri: "Copied the AT URI", report: "Opens the report form", reportUser: "Opens the report form", delete: "Asks before deleting" };
  ctx.toast(toasts[act]);
}
function react(card, emoji) {
  const list = (card.c.reactions = card.c.reactions || []);
  const hit = list.find(([e]) => e === emoji);
  if (hit) hit[1]++;
  else { list.push([emoji, 1]); list.sort((a, b) => REACTION_KINDS.indexOf(a[0]) - REACTION_KINDS.indexOf(b[0])); }
}
function issueKey(k, v, ctx) {
  const it = issueOf(ctx.D, v), cards = issueCards(it);
  v.sel = clamp(v.sel, 0, cards.length - 1);
  const card = cards[v.sel];
  if (v.composing) {
    if (typeaheadKey(k, v, typeahead(v, ctx.D, issueAuthors(it)))) return true;
    if (k === "Esc") { v.composing = false; return true; }
    if (k === "Enter") {
      if (v.draft) {
        const c = { author: ME, age: "now", body: [v.draft] };
        if (v.replyTo) (v.replyTo.replies = v.replyTo.replies || []).push(c);
        else it.thread.push(c);
        v.sel = issueCards(it).findIndex((x) => x.c === c);
      }
      v.composing = false; v.draft = ""; return true;
    }
    return composeKey(k, v);
  }
  if (k === "j" || k === "Down") { v.sel = clamp(v.sel + 1, 0, cards.length - 1); return true; }
  if (k === "k" || k === "Up") { v.sel = clamp(v.sel - 1, 0, cards.length - 1); return true; }
  if (k === "g" || k === "Home") { v.sel = 0; return true; }
  if (k === "G" || k === "End") { v.sel = cards.length - 1; return true; }
  if (k === "C-d" || k === "PageDown") { v.sel = clamp(v.sel + 5, 0, cards.length - 1); return true; }
  if (k === "C-u" || k === "PageUp") { v.sel = clamp(v.sel - 5, 0, cards.length - 1); return true; }
  if (k === "Enter") {
    if (card.kind !== "event") openCardMenu(card, it, v, ctx);
    else if (card.c.event === "linked") ctx.push("pull", { n: +card.c.text.match(/#(\d+)/)[1] });
    return true;
  }
  const hit = card.kind !== "event" && actByKey(cardActions(card, it, ctx.D), k);
  if (hit) { runCardAction(hit[1], card, it, v, ctx); return true; }
  if (k === "c") { startComment(v, null); return true; }
  if (k === "r") { startComment(v, card.kind === "comment" || card.kind === "reply" ? card.parent || card.c : null); return true; }
  if (k === "x") { runCardAction(it.state === "open" ? "close" : "reopen", card, it, v, ctx); return true; }
  if (k === "l") { ctx.toast("Opens the label picker"); return true; }
  if (k === "e") { ctx.toast(`Opened issue #${it.n} as Markdown in ${REPO.editor}`); return true; }
  return false;
}
function reactionSegs(list) { const out = []; (list || []).forEach(([e, n], i) => { if (i) out.push(["  "]); out.push([e + " ", ""], [String(n), "d"]); }); return out; }
const CARD_VERB = { body: " opened this issue", comment: " commented", reply: " replied" };
function ticketHeader(b, x0, right, compact, t) {
  const ax = x0 + 2, st = [STATE_GLYPH[t.state] + " " + t.state, STATE_TONE[t.state]];
  b.fill(x0, 0, right - x0, compact ? 3 : 4, "P");
  if (compact) { segs(b, ax, 1, right - ax - 2, [st, ["  "], [t.title, "b"], [" #" + t.n, "d"]]); return; }
  segs(b, ax, 1, right - ax - 2, [[t.title, "b"], [" #" + t.n, "d"]]);
  segs(b, ax, 2, right - ax - 20, [st, ["   "], ...t.meta]);
  rsegs(b, x0, 2, right - x0 - 2, [["opened " + t.age + " ago", "d"]]);
}
function cardLines(D, card, cw, base) {
  const out = [{ ...base, head: card }];
  bodyLines(D, card.body, cw).forEach((sg) => out.push({ ...base, segs: sg }));
  if (card.c.reactions?.length) out.push({ ...base, pad: true }, { ...base, segs: reactionSegs(card.c.reactions) });
  return out;
}
function threadLines(lines, D, card, reps, cards, cw, extra = {}) {
  const sid = cards.indexOf(card), has = reps.length > 0;
  const pad = (s, inset, line) => lines.push({ ...extra, sid: s, inset, line, pad: true });
  pad(sid); lines.push(...cardLines(D, card, cw, { ...extra, sid, line: has })); pad(sid, false, has);
  if (!has) return;
  pad(null, true, true);
  reps.forEach((rc, i) => { const more = i < reps.length - 1; lines.push(...cardLines(D, rc, cw, { ...extra, sid: cards.indexOf(rc), inset: true, line: more })); pad(null, true, more); if (more) pad(null, true, true); });
}
function drawCardRow(b, L, y, x0, x1, on) {
  const ax = x0 + 2, tx = ax + 4;
  b.fill(x0, y, x1 - x0, 1, on ? "E" : L.inset ? "R" : "P");
  if (L.line) b.put(ax + 1, y, "│", "l");
  if (L.pad) return;
  if (L.head) {
    b.avatar(ax, y, L.head.who, 3, 1);
    segs(b, tx, y, x1 - tx - 8, [[L.head.who, "b"], [L.head.verb || CARD_VERB[L.head.kind], "d"]]);
    if (L.head.kind !== "body") rsegs(b, x0, y, x1 - x0 - 2, [[L.head.c.age, "d"]]);
  } else segs(b, tx, y, x1 - tx - 2, L.segs);
}
const isOwnPad = (lines, n) => lines[n]?.pad && lines[n].inset && lines[n].sid == null;
function docSelected(lines, v, k) {
  const near = (n) => lines[n]?.inset && lines[n].sid === v.sel;
  return lines[k].sid === v.sel || (isOwnPad(lines, k) && (near(k - 1) || near(k + 1)));
}
function docPlace(lines, v, r, below, tops = [5, 4]) {
  let first = lines.findIndex((L) => L.sid === v.sel), last = lines.length - 1 - [...lines].reverse().findIndex((L) => L.sid === v.sel);
  if (first < 0) { first = 0; last = 0; }
  if (lines[first].inset && isOwnPad(lines, first - 1)) first--;
  if (lines[last].inset && isOwnPad(lines, last + 1)) last++;
  const place = (top) => {
    const ph = r.y + r.h - top - below, margin = Math.min(4, Math.floor(ph / 4));
    let sc = v.scroll;
    if (first - margin < sc) sc = first - margin;
    else if (last + margin >= sc + ph) sc = Math.min(first - margin, last + margin - ph + 1);
    return { top, ph, sc: clamp(sc, 0, Math.max(0, lines.length - ph)) };
  };
  let P = place(tops[0]);
  const compact = tops[1] != null && P.sc > 0;
  if (compact) P = place(tops[1]);
  v.scroll = P.sc;
  return { top: P.top, ph: P.ph, compact };
}
function drawDoc(b, lines, v, x0, x1, top, ph, other) {
  lines.slice(v.scroll, v.scroll + ph).forEach((L, j) => {
    const k = v.scroll + j, y = top + j, on = docSelected(lines, v, k);
    if (L.gap) return;
    if (L.ev) {
      const ax = x0 + 2, tx = ax + 4;
      if (on) b.fill(x0, y, x1 - x0, 1, "E");
      b.put(ax + 1, y, "○", "d");
      b.avatar(tx, y, L.ev.author);
      segs(b, tx + 3, y, x1 - tx - 10, [[L.ev.author, ""], [" " + L.ev.text, "d"]]);
      rsegs(b, x0, y, x1 - x0 - 2, [[L.ev.age, "d"]]);
      return;
    }
    if (L.head || L.segs || L.pad) { drawCardRow(b, L, y, L.x0 ?? x0, L.x1 ?? x1, on); return; }
    other(L, y, on);
  });
  b.scrollbar(x1 - 1, top, ph, lines.length, v.scroll, ph);
}
SCREENS.issue = {
  title: (v, ctx) => "Issue #" + issueOf(ctx.D, v).n,
  summary: () => null,
  context: (v, ctx) => `${issueCards(issueOf(ctx.D, v)).filter((c) => c.kind === "comment" || c.kind === "reply").length} comments`,
  actions: () => [["enter", "Actions for the selected card", null], ["c", "Comment", null], ["r", "Reply to the selected comment", null], ["+", "React to the selected card", null], ["o", "Open a reference in the selected card", null], ["x", "Close or reopen", null], ["shift+x", "Close as completed", null], ["l", "Edit labels", null], ["a", "Assign", null], ["s", "Subscribe or unsubscribe", null], ["e", "Edit in $EDITOR", null], ["y", "Copy the AT URI", null]],
  key: issueKey,
  draw(b, r, v, ctx) {
    const it = issueOf(ctx.D, v), cards = issueCards(it);
    v.sel = clamp(v.sel, 0, cards.length - 1);
    const cx = r.x, right = r.x + r.w, cw = right - cx - 8;
    const lines = [];
    const pushItem = (card, line, inset) => lines.push(...cardLines(ctx.D, card, cw, { sid: cards.indexOf(card), inset, line }));
    const pad = (sid, inset, line) => lines.push({ sid, inset, line, pad: true });
    pad(0); pushItem(cards[0]); pad(0);
    for (const c of it.thread) {
      lines.push({ gap: true });
      const card = cards.find((x) => x.c === c), sid = cards.indexOf(card);
      if (c.event) { lines.push({ sid, ev: c }); continue; }
      threadLines(lines, ctx.D, card, (c.replies || []).map((rp) => cards.find((x) => x.c === rp)), cards, cw);
    }
    const { top, ph, compact } = docPlace(lines, v, r, v.composing ? 4 : 0);
    ticketHeader(b, cx, right, compact, { title: it.title, n: it.n, state: it.state, age: it.age, meta: labelsSegs(it.labels) });
    drawDoc(b, lines, v, cx, right, top, ph, () => {});
    if (v.composing) { prompt(b, r.x, r.y + r.h - 3, r.w, 3, v.draft); drawTypeahead(b, r.x + 3, r.y + r.h - 3, r.w, v, typeahead(v, ctx.D, issueAuthors(it))); }
  },
};

function logOf(D, v) {
  const run = D.RUNS.find((x) => x.sha === (v.sha || "c91e0d2")) || D.RUNS[0];
  if (run.sha === D.LOG.run.sha) return { run, wf: "test", steps: D.LOG.steps };
  const wf = run.workflows.find((w) => w.status !== "success") || run.workflows[0];
  const base = [{ name: "Set up spindle", status: "success", dur: "3s", lines: ["engine: nixery", "pulled in 1.6s"] }, { name: "Clone " + run.sha, status: "success", dur: "2s", lines: ["HEAD is now at " + run.sha + " " + run.msg] }];
  const last = wf.status === "blocked" ? { name: "Waiting for approval", status: "blocked", dur: "", open: true, lines: ["This pull request comes from a fork.", "A collaborator must approve CI before it runs."] } : { name: "Run " + wf.name, status: wf.status, dur: wf.dur, open: true, lines: wf.status === "running" ? ["building…", "running " + wf.name + " (28s)"] : ["running " + wf.name, wf.status === "failed" ? "FAIL" : "done"] };
  return { run, wf: wf.name, steps: wf.status === "blocked" ? [last] : [...base, last] };
}
function logRows(L) {
  const rows = [];
  L.steps.forEach((s, si) => {
    rows.push({ kind: "step", s, si });
    if (s.open) s.lines.forEach((l, i) => rows.push({ kind: "line", text: l, n: i + 1, si, bad: /FAIL|got \d+|did not|exit status [1-9]/.test(l), good: /^ok\b|PASS/.test(l.trim()) }));
  });
  return rows;
}
function logFailed(L) { return L.steps.find((s) => s.status === "failed"); }
function logStart(v, L) { if (!v.started) { v.started = true; if (logFailed(L)) v.cursor = -1; } }
function showFailure(L) { const f = logFailed(L); if (f) f.open = true; }
function logKey(k, v, ctx) {
  const L = logOf(ctx.D, v);
  logStart(v, L);
  if ((k === "e" || k === "E" || (k === "Enter" && v.cursor === -1)) && !logRows(L).some((r) => r.bad)) showFailure(L);
  const rows = logRows(L), lo = logFailed(L) ? -1 : 0;
  v.cursor = clamp(v.cursor, lo, rows.length - 1);
  if (k === "Enter" && v.cursor === -1) { v.cursor = rows.findIndex((r) => r.bad); return true; }
  if (k === "e") { const i = rows.findIndex((r, j) => j > v.cursor && r.bad); if (i >= 0) v.cursor = i; else { const f = rows.findIndex((r) => r.bad); if (f >= 0) v.cursor = f; } return true; }
  if (k === "E") { for (let j = v.cursor - 1; j >= 0; j--) if (rows[j].bad) { v.cursor = j; break; } return true; }
  if (k === "Enter" || k === "Space") { const r = rows[v.cursor]; if (r.kind === "step") { r.s.open = !r.s.open; } return true; }
  if (k === "r") { ctx.toast(`Started ${L.wf} again on ${L.run.sha}`); return true; }
  if (k === "o") { ctx.toast(`Opened appview/notify/notify_test.go:58 in ${REPO.editor}`); return true; }
  if (k === "f") { ctx.toast("Follows new lines as they arrive"); return true; }
  if (k === "/") { v.filtering = true; v.q = ""; return true; }
  if (k === "j" || k === "Down") { v.cursor = clamp(v.cursor + 1, lo, rows.length - 1); return true; }
  if (k === "k" || k === "Up") { v.cursor = clamp(v.cursor - 1, lo, rows.length - 1); return true; }
  if (k === "G" || k === "End") { v.cursor = rows.length - 1; return true; }
  if (k === "g" || k === "Home") { v.cursor = lo; return true; }
  if (k === "C-d" || k === "PageDown") { v.cursor = clamp(v.cursor + 10, lo, rows.length - 1); return true; }
  if (k === "C-u" || k === "PageUp") { v.cursor = clamp(v.cursor - 10, lo, rows.length - 1); return true; }
  return false;
}
function logLine(b, x, y, w, row, on, q) {
  const hidden = q && !row.text.toLowerCase().includes(q.toLowerCase());
  b.put(x, y, rpad(row.n, 4), "d");
  b.put(x + 6, y, row.text, hidden ? "d" : row.bad ? "x" : row.good ? "d" : "", w - 6);
  if (row.good && !hidden && row.text.startsWith("ok")) b.put(x + 6, y, "ok", "g");
  if (on) b.tint(x - 2, y, w + 2, 1, "E");
}
SCREENS.log = {
  title: (v, ctx) => { const L = logOf(ctx.D, v); return `Pipeline ${L.run.sha} › ${L.wf}`; },
  context: (v, ctx) => { const L = logOf(ctx.D, v); return `${L.run.trigger} · ${L.run.branch} · ${L.run.age} ago`; },
  actions: () => [["e", "Next failure", null], ["r", "Run this workflow again", null], ["o", "Open the failing test in $EDITOR", null], ["f", "Follow new lines", null], ["/", "Filter lines", null]],
  key: logKey,
  draw(b, r, v, ctx, target) {
    const L = logOf(ctx.D, v), rows = logRows(L), run = L.run;
    const failed = logFailed(L);
    logStart(v, L);
    const pre = failed ? 9 : 2, total = pre + rows.length, area = { x: r.x + 2, y: r.y, w: r.w - 4, h: r.h };
    v.cursor = clamp(v.cursor, failed ? -1 : 0, rows.length - 1);
    const first = v.cursor === -1 ? 0 : pre + v.cursor, last = v.cursor === -1 ? pre - 2 : first;
    v.scroll = clamp(clamp(v.scroll, last - area.h + 3, first - 2), 0, Math.max(0, total - area.h));
    const head = (d, y) => {
      if (!failed) { if (d === 0) b.put(area.x, y, GLYPH[run.status] + " " + run.status, TONE[run.status] + "b"); return; }
      if (d > 7) return;
      b.fill(r.x, y, r.w, 1, v.cursor === -1 ? "E" : "P");
      b.put(r.x, y, "▎", "x");
      if (d === 1) segs(b, r.x + 3, y, r.w - 6, [["✗ ", "x"], ["TestNotificationsPage/second_page", "b"], ["  failed in " + failed.name, "d"]]);
      if (d === 3) b.put(r.x + 5, y, "notify_test.go:58  got 50 notifications, want 51", "");
      if (d === 4) b.put(r.x + 5, y, "notify_test.go:59  cursor did not advance past the last item", "");
      if (d === 6) segs(b, r.x + 5, y, r.w - 8, [["appview/notify · 0.314s · ", "d"], ["enter", ""], [" shows it in the log · ", "d"], ["o", ""], [" opens the test in " + REPO.editor, "d"]]);
    };
    for (let j = 0; j < area.h && v.scroll + j < total; j++) {
      const d = v.scroll + j, y = area.y + j;
      if (d < pre) { head(d, y); continue; }
      const row = rows[d - pre], on = d - pre === v.cursor;
      if (row.kind === "step") { segs(b, area.x, y, area.w, [[GLYPH[row.s.status], TONE[row.s.status]], [" " + row.s.name, "b"]]); rsegs(b, area.x, y, area.w, [[row.s.dur, "d"]]); }
      else { if (row.bad) b.fill(area.x, y, area.w, 1, "D"); logLine(b, area.x + 2, y, area.w - 2, row, false, v.q); }
      if (on) b.tint(area.x - 2, y, area.w + 4, 1, "E");
    }
    b.scrollbar(r.x + r.w - 1, area.y, area.h, total, v.scroll, area.h);
  },
};
