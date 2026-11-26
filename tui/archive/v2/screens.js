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
function scrollKeys(k, v, max) {
  if (k === "j" || k === "Down") { v.scroll = clamp(v.scroll + 1, 0, max); return true; }
  if (k === "k" || k === "Up") { v.scroll = clamp(v.scroll - 1, 0, max); return true; }
  if (k === "C-d" || k === "PageDown") { v.scroll = clamp(v.scroll + 10, 0, max); return true; }
  if (k === "C-u" || k === "PageUp") { v.scroll = clamp(v.scroll - 10, 0, max); return true; }
  if (k === "g") { v.scroll = 0; return true; }
  if (k === "G") { v.scroll = max; return true; }
  return false;
}
function tabKeys(k, v, n) {
  if (k === "]") { v.tab = (v.tab + 1) % n; v.sel = 0; return true; }
  if (k === "[") { v.tab = (v.tab + n - 1) % n; v.sel = 0; return true; }
  return false;
}

function selRow(b, x, y, w, h, style) {
  if (style === "fill") { b.fill(x, y, w, h, "S"); return; }
  b.fill(x, y, w, h, style === "rail" ? "E" : "P");
  for (let j = 0; j < h; j++) b.put(x, y + j, "┃", "f");
}

function drawList(b, r, v, n, rowH, gap, style, row) {
  if (!n) { b.put(r.x + 2, r.y + 1, v.q ? "Nothing matches the filter." : "Nothing here.", "d"); return; }
  v.sel = clamp(v.sel, 0, n - 1);
  const per = rowH + gap, vis = Math.max(1, Math.floor((r.h + gap) / per));
  if (v.sel < v.top) v.top = v.sel;
  if (v.sel >= v.top + vis) v.top = v.sel - vis + 1;
  v.top = clamp(v.top, 0, Math.max(0, n - vis));
  for (let i = 0; i < vis && v.top + i < n; i++) {
    const idx = v.top + i, y = r.y + i * per, on = idx === v.sel;
    if (on) selRow(b, r.x, y, r.w, rowH, style);
    const inset = style === "fill" ? 1 : 2;
    row(b, r.x + inset, y, r.w - inset * 2, idx, on);
  }
}

function drawGroups(b, r, v, groups, style, row) {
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
    if (it.idx === v.sel) selRow(b, r.x, y, r.w, 1, style);
    row(b, r.x + 2, y, r.w - 4, it.it, it.idx === v.sel);
  }
  return groups.flatMap((g) => g.items);
}

function filterTabsInline(b, x, y, v, tabs, target) {
  let cx = x;
  tabs.forEach(([name, count], i) => {
    target(cx, y + 1, () => { v.tab = i; v.sel = 0; });
    const on = i === v.tab;
    cx += b.put(cx, y, name, on ? "b" : "d");
    cx += b.put(cx + 1, y, String(count), on ? "" : "d") + 1;
    cx += 4;
  });
  return cx;
}
function filterTabsLine(b, x, y, w, v, tabs, target) {
  b.put(x, y + 1, "━".repeat(w), "l");
  let cx = x;
  tabs.forEach(([name, count], i) => {
    const label = `${name} ${count}`;
    target(cx, y + 1, () => { v.tab = i; v.sel = 0; });
    const on = i === v.tab;
    b.put(cx + 1, y, name, on ? "b" : "d");
    b.put(cx + 2 + name.length, y, String(count), "d");
    if (on) b.put(cx, y + 1, "━".repeat(label.length + 2), "f");
    cx += label.length + 3;
  });
}
function filterField(b, x, y, w, v) {
  if (!v.filtering && !v.q) return;
  rsegs(b, x, y, w, [["/ ", "d"], [v.q + (v.filtering ? "▏" : ""), "a"]]);
}
function chips(b, x, y, list) {
  let cx = x;
  for (const [t, st, on] of list) { if (on) b.fill(cx, y, t.length + 2, 1, "E"); b.put(cx + 1, y, t, st || (on ? "b" : "d")); cx += t.length + 3; }
  return cx;
}
function prompt(b, x, y, w, text, meta, focus) {
  b.fill(x, y, w, 4, "E");
  for (let j = 0; j < 4; j++) b.put(x, y + j, "┃", focus ? "f" : "l");
  b.put(x + 3 + (focus && text === "" ? 1 : 0), y + 1, text || "Write a comment", text ? "" : "d", w - 5);
  if (focus && text != null) b.put(x + 3 + Math.min(text.length, w - 6), y + 1, "▏", "f");
  if (meta) b.put(x + 3, y + 2, meta, "d", w - 5);
}
function quote(b, x, y, w, lines, bar = "l") {
  lines.forEach((l, i) => { b.put(x, y + i, "┃", bar); b.put(x + 2, y + i, l, "", w - 2); });
  return lines.length;
}
function rule(b, x, y, w) { b.put(x, y, "─".repeat(w), "l"); }
function labelsSegs(labels) { const out = []; labels.forEach((l, i) => { if (i) out.push([" "]); out.push([`[${l}]`, "a"]); }); return out; }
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

function issueTabs(D) {
  return [["Open", (i) => i.state === "open"], ["Closed", (i) => i.state === "closed"], ["Yours", (i) => i.author === ME || i.assignee === ME]];
}
function issueItems(D, v) {
  const f = issueTabs(D)[v.tab][1];
  return D.ISSUES.filter(f).filter((i) => !v.q || (i.title + " " + i.labels.join(" ")).toLowerCase().includes(v.q.toLowerCase()));
}
SCREENS.issues = {
  title: () => "Issues",
  summary: (v, ctx) => [[`${ctx.D.ISSUES.filter((i) => i.state === "open").length} open issues`, "d"]],
  context: () => REPO.path,
  actions: () => [["n", "New issue", null], ["x", "Close or reopen", null], ["l", "Edit labels", null]],
  key(k, v, ctx) {
    const items = ctx.variant === "C" ? railIssues(ctx.D, v) : issueItems(ctx.D, v);
    if (k === "Enter" && items[v.sel]) { ctx.push("issue", { n: items[v.sel].n }); return true; }
    if (k === "x" && items[v.sel]) { const it = items[v.sel]; it.state = it.state === "open" ? "closed" : "open"; ctx.toast(`${it.state === "open" ? "Reopened" : "Closed"} #${it.n}`); return true; }
    if (k === "n") { ctx.toast("Opens the new issue form"); return true; }
    if (v.focus === 1 && ctx.variant === "B") return scrollKeys(k, v, 30);
    return tabKeys(k, v, 3) || listKeys(k, v, items.length);
  },
  draw: {
    A(b, r, v, ctx, target) {
      const tabs = issueTabs(ctx.D).map(([n, f]) => [n, ctx.D.ISSUES.filter(f).length]);
      filterTabsInline(b, r.x + 2, r.y, v, tabs, target);
      filterField(b, r.x, r.y, r.w - 2, v);
      const items = issueItems(ctx.D, v);
      drawList(b, { x: r.x, y: r.y + 2, w: r.w, h: r.h - 2 }, v, items.length, 2, 1, "bar", (b, x, y, w, i, on) => {
        const it = items[i];
        b.put(x, y, STATE_GLYPH[it.state], STATE_TONE[it.state]);
        b.put(x + 2, y, it.title, on ? "b" : "", w - 10);
        rsegs(b, x, y, w, [[it.age, "d"]]);
        segs(b, x + 2, y + 1, w - 2, [[`#${it.n}  ${it.author}`, "d"], ["   "], ...labelsSegs(it.labels), [it.comments ? `   ${it.comments} comment${it.comments === 1 ? "" : "s"}` : "", "d"]]);
      });
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const lw = 60;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const L = b.rbox(r.x, r.y, lw, r.h, "Issues", v.focus === 0);
      const tabs = issueTabs(ctx.D).map(([n, f]) => [n, ctx.D.ISSUES.filter(f).length]);
      filterTabsLine(b, L.x, L.y, L.w, v, tabs, target);
      filterField(b, L.x, L.y, L.w, v);
      const items = issueItems(ctx.D, v);
      drawList(b, { x: L.x - 1, y: L.y + 3, w: L.w + 2, h: L.h - 3 }, v, items.length, 1, 0, v.focus === 0 ? "fill" : "rail", (b, x, y, w, i, on) => {
        const it = items[i];
        segs(b, x, y, w, [[STATE_GLYPH[it.state], STATE_TONE[it.state]], [" "], [rpad("#" + it.n, 4), "d"], ["  "], [pad(it.title, w - 12), on ? "b" : ""]]);
        rsegs(b, x, y, w, [[it.age, "d"]]);
      });
      const it = items[v.sel];
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h, it ? "#" + it.n : "Preview", v.focus === 1);
      if (!it) return;
      const lines = [];
      wrap(it.title, R.w).forEach((l) => lines.push([[l, "b"]]));
      lines.push([[STATE_GLYPH[it.state] + " " + it.state, STATE_TONE[it.state]], [`  ·  ${it.author} opened ${it.age} ago`, "d"]]);
      lines.push(labelsSegs(it.labels));
      lines.push([]);
      wrap(it.body, R.w).forEach((l) => lines.push([[l]]));
      const last = it.thread.filter((c) => c.body).slice(-1)[0];
      if (last) { lines.push([]); lines.push([[`Latest comment · ${last.author} · ${last.age}`, "d"]]); wrap(last.body, R.w - 2).forEach((l) => lines.push([["┃ ", "l"], [l]])); }
      lines.slice(v.scroll, v.scroll + R.h).forEach((p, i) => segs(b, R.x, R.y + i, R.w, p));
    },
    C(b, r, v, ctx) {
      const items = railIssues(ctx.D, v);
      filterField(b, r.x, r.y - 2, r.w - 2, v);
      drawList(b, r, v, items.length, 1, 0, "rail", (b, x, y, w, i, on) => {
        const it = items[i], mine = it.assignee === ME || it.author === ME;
        const wide = w >= 80, tagsW = w >= 70 ? 22 : 0;
        const ax = x + w - 10 - (wide ? 17 : 2), tx = ax - 2 - tagsW;
        segs(b, x, y, tx - x - 1, [[STATE_GLYPH[it.state], STATE_TONE[it.state]], [" "], [rpad("#" + it.n, 4), "d"], ["  "], [clip(it.title, tx - x - 9 - (mine ? 2 : 0)), on ? "b" : ""], [mine ? " @" : "", "a"]]);
        if (tagsW) segs(b, tx, y, tagsW, labelsSegs(it.labels));
        authorCell(b, ax, y, it.author, wide);
        rsegs(b, x, y, w, [[it.comments ? rpad(it.comments, 3) : "", "d"], [rpad(it.age, 5), "d"]]);
      });
    },
  },
};
function railIssues(D, v) { return D.ISSUES.filter((i) => i.state === "open").filter((i) => !v.q || i.title.toLowerCase().includes(v.q.toLowerCase())); }

function pullTabs() { return [["Open", (p) => p.state === "open"], ["Yours", (p) => p.author === ME], ["Closed", (p) => p.state !== "open"]]; }
function pullItems(D, v) { const f = pullTabs()[v.tab][1]; return D.PULLS.filter(f).filter((p) => !v.q || p.title.toLowerCase().includes(v.q.toLowerCase())); }
const REVIEW_TONE = (s) => (/waiting on you|requested/.test(s) ? "y" : /approved|merged/.test(s) ? "g" : /needs approval/.test(s) ? "y" : "d");
SCREENS.pulls = {
  title: () => "Pull requests",
  summary: (v, ctx) => [[`${ctx.D.PULLS.filter((p) => p.state === "open").length} open pull requests`, "d"]],
  context: () => REPO.path,
  actions: () => [["n", "New pull request from " + REPO.branch, null], ["m", "Merge", null], ["d", "Open straight to the diff", null]],
  key(k, v, ctx) {
    const items = ctx.variant === "C" ? railPulls(ctx.D, v) : pullItems(ctx.D, v);
    if ((k === "Enter" || k === "d") && items[v.sel]) { ctx.push("review", { n: items[v.sel].n }); return true; }
    if (k === "m" && items[v.sel]) { ctx.toast(`Asks before merging #${items[v.sel].n}`); return true; }
    if (k === "n") { ctx.toast("Opens the new pull request form"); return true; }
    if (v.focus === 1 && ctx.variant === "B") return scrollKeys(k, v, 30);
    return tabKeys(k, v, 3) || listKeys(k, v, items.length);
  },
  draw: {
    A(b, r, v, ctx, target) {
      const tabs = pullTabs().map(([n, f]) => [n, ctx.D.PULLS.filter(f).length]);
      filterTabsInline(b, r.x + 2, r.y, v, tabs, target);
      filterField(b, r.x, r.y, r.w - 2, v);
      const items = pullItems(ctx.D, v);
      drawList(b, { x: r.x, y: r.y + 2, w: r.w, h: r.h - 2 }, v, items.length, 2, 1, "bar", (b, x, y, w, i, on) => {
        const p = items[i];
        b.put(x, y, STATE_GLYPH[p.state], STATE_TONE[p.state]);
        b.put(x + 2, y, p.title, on ? "b" : "", w - 30);
        rsegs(b, x, y, w, [[p.review, REVIEW_TONE(p.review)], ["   "], [GLYPH[p.ci], TONE[p.ci]], [" " + rpad(p.age, 3), "d"]]);
        segs(b, x + 2, y + 1, w - 2, [[`#${p.n}  ${p.author}  ·  ${p.source} → ${p.target}  ·  round ${p.round}  ·  `, "d"], ["+" + p.add, "g"], [" "], ["−" + p.del, "x"]]);
      });
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const lw = 62;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const L = b.rbox(r.x, r.y, lw, r.h, "Pull requests", v.focus === 0);
      filterTabsLine(b, L.x, L.y, L.w, v, pullTabs().map(([n, f]) => [n, ctx.D.PULLS.filter(f).length]), target);
      filterField(b, L.x, L.y, L.w, v);
      const items = pullItems(ctx.D, v);
      drawList(b, { x: L.x - 1, y: L.y + 3, w: L.w + 2, h: L.h - 3 }, v, items.length, 1, 0, v.focus === 0 ? "fill" : "rail", (b, x, y, w, i, on) => {
        const p = items[i];
        segs(b, x, y, w, [[STATE_GLYPH[p.state], STATE_TONE[p.state]], [" "], [rpad("#" + p.n, 4), "d"], ["  "], [pad(p.title, w - 14), on ? "b" : ""]]);
        rsegs(b, x, y, w, [[GLYPH[p.ci], TONE[p.ci]], [" " + rpad(p.age, 3), "d"]]);
      });
      const p = items[v.sel];
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h, p ? "#" + p.n : "Preview", v.focus === 1, p ? `round ${p.round}` : "");
      if (!p) return;
      const lines = [];
      wrap(p.title, R.w).forEach((l) => lines.push([[l, "b"]]));
      const by = [[p.author, ""], [` · ${p.source} → ${p.target}`, "d"]];
      by.av = p.author;
      lines.push(by);
      lines.push([[p.review, REVIEW_TONE(p.review)]]);
      lines.push([]);
      wrap(p.body, R.w).forEach((l) => lines.push([[l]]));
      lines.push([]);
      lines.push([["Checks", "d"]]);
      (p.checks.length ? p.checks : [{ name: "pipeline", status: p.ci, dur: "" }]).forEach((c) => lines.push([[GLYPH[c.status], TONE[c.status]], [" " + pad(c.name, R.w - 12)], [rpad(c.dur, 8), "d"]]));
      lines.push([]);
      lines.push([["Changes", "d"]]);
      lines.push([[`${p.files.length} files  `, ""], ["+" + p.add, "g"], [" "], ["−" + p.del, "x"]]);
      lines.slice(v.scroll, v.scroll + R.h).forEach((s, i) => { segs(b, R.x + (s.av ? 3 : 0), R.y + i, R.w, s); if (s.av) b.avatar(R.x, R.y + i, s.av); });
    },
    C(b, r, v, ctx) {
      const items = railPulls(ctx.D, v);
      filterField(b, r.x, r.y - 2, r.w - 2, v);
      drawList(b, r, v, items.length, 1, 0, "rail", (b, x, y, w, i, on) => {
        const p = items[i], wide = w >= 80;
        const ax = x + w - 19 - (wide ? 17 : 2);
        segs(b, x, y, ax - x - 2, [[STATE_GLYPH[p.state], STATE_TONE[p.state]], [" "], [rpad("#" + p.n, 4), "d"], ["  "], [clip(p.title, ax - x - 10), on ? "b" : ""]]);
        authorCell(b, ax, y, p.author, wide);
        rsegs(b, x, y, w - 9, [["+" + p.add, "g"], [" −" + p.del, "x"]]);
        rsegs(b, x, y, w, [[GLYPH[p.ci], TONE[p.ci]], [rpad(p.age, 5), "d"]]);
      });
    },
  },
};
function railPulls(D, v) { return D.PULLS.filter((p) => !v.q || p.title.toLowerCase().includes(v.q.toLowerCase())); }

const NOTIF_VERB = { comment: "commented on", ci: "pipeline failed on", review: "requested your review on", issue: "opened", merged: "merged", mention: "mentioned you in", star: "starred", closed: "closed" };
function notifItems(D, v) { return D.NOTIFS.filter((n) => (v.tab === 1 ? n.unread : true)).filter((n) => !v.q || (n.title + n.who + n.excerpt).toLowerCase().includes(v.q.toLowerCase())); }
function notifLine(n) { return [[n.who, "b"], [" " + NOTIF_VERB[n.kind] + " ", "d"], [n.what || n.title, n.what ? "" : "d"]]; }
function openNotif(n, ctx) { n.unread = false; if (n.target === "review") ctx.push("review", { n: +n.what.replace(/\D/g, "") }); else if (n.target === "issue") ctx.push("issue", { n: +n.what.replace(/\D/g, "") }); else if (n.target === "log") ctx.push("log", {}); else ctx.toast("Nothing to open for a star"); }
SCREENS.notifications = {
  title: () => "Notifications",
  summary: (v, ctx) => [[`${ctx.D.NOTIFS.filter((n) => n.unread).length} unread`, "d"]],
  context: (v, ctx) => `${ctx.D.NOTIFS.filter((n) => n.unread).length} unread across all repositories`,
  actions: () => [["r", "Mark read or unread", null], ["R", "Mark all read", null]],
  key(k, v, ctx) {
    const items = notifItems(ctx.D, v);
    const n = items[v.sel];
    if (k === "Enter" && n) { openNotif(n, ctx); return true; }
    if (k === "r" && n) { n.unread = !n.unread; return true; }
    if (k === "R") { ctx.D.NOTIFS.forEach((x) => { x.unread = false; }); ctx.toast("Marked all notifications read"); return true; }
    if (v.focus === 1 && ctx.variant === "B") return scrollKeys(k, v, 20);
    return tabKeys(k, v, 2) || listKeys(k, v, items.length);
  },
  draw: {
    A(b, r, v, ctx, target) {
      const D = ctx.D;
      filterTabsInline(b, r.x + 2, r.y, v, [["All", D.NOTIFS.length], ["Unread", D.NOTIFS.filter((n) => n.unread).length]], target);
      filterField(b, r.x, r.y, r.w - 2, v);
      const items = notifItems(D, v);
      const recent = (n) => /m$|h$/.test(n.age);
      const today = items.filter(recent), earlier = items.filter((n) => !recent(n));
      const groups = [{ name: "Today", items: today }, { name: "Earlier", items: earlier }].filter((g) => g.items.length);
      const rows = [];
      let idx = 0;
      groups.forEach((g, gi) => { rows.push({ head: g.name, gap: gi > 0 }); g.items.forEach((n) => rows.push({ n, idx: idx++ })); });
      v.sel = clamp(v.sel, 0, Math.max(0, idx - 1));
      let y = r.y + 2;
      const selRowIdx = rows.findIndex((x) => x.idx === v.sel);
      let start = 0, used = 0;
      for (let i = selRowIdx; i >= 0; i--) { used += rows[i].head ? 2 : 3; if (used > r.h - 2) { start = i + 1; break; } }
      for (const row of rows.slice(start)) {
        if (y >= r.y + r.h) break;
        if (row.head) { if (row.gap) y++; b.put(r.x + 2, y, row.head, "d"); y += 2; continue; }
        const n = row.n, on = row.idx === v.sel;
        if (y + 1 >= r.y + r.h) break;
        if (on) selRow(b, r.x, y, r.w, 2, "bar");
        b.put(r.x + 2, y, n.unread ? "●" : " ", "a");
        segs(b, r.x + 9, y, r.w - 17, notifLine(n));
        rsegs(b, r.x, y, r.w - 2, [[n.age, "d"]]);
        segs(b, r.x + 9, y + 1, r.w - 13, [[n.title, "d"], ...(n.excerpt ? [["  ·  ", "d"], [n.excerpt, ""]] : []), ...(n.repo !== REPO.id ? [["  ·  " + n.repo, "d"]] : [])]);
        if (n.kind !== "ci") b.avatar(r.x + 4, y, n.who, 4, 2);
        y += 3;
      }
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const D = ctx.D, lw = 66;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const L = b.rbox(r.x, r.y, lw, r.h, "Notifications", v.focus === 0);
      filterTabsLine(b, L.x, L.y, L.w, v, [["All", D.NOTIFS.length], ["Unread", D.NOTIFS.filter((n) => n.unread).length]], target);
      const items = notifItems(D, v);
      drawList(b, { x: L.x - 1, y: L.y + 3, w: L.w + 2, h: L.h - 3 }, v, items.length, 1, 0, v.focus === 0 ? "fill" : "rail", (b, x, y, w, i, on) => {
        const n = items[i];
        b.put(x, y, n.unread ? "●" : " ", "a");
        segs(b, x + 5, y, w - 11, notifLine(n));
        rsegs(b, x, y, w, [[n.age, "d"]]);
        if (n.kind !== "ci") b.avatar(x + 2, y, n.who);
      });
      const n = items[v.sel];
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h, n ? n.what || "Star" : "", v.focus === 1, n ? n.repo : "");
      if (!n) return;
      let y = R.y;
      wrap(n.title, R.w).forEach((l) => b.put(R.x, y++, l, "b"));
      segs(b, R.x + 3, y, R.w - 3, [[n.who, ""], [` · ${n.age} ago`, "d"]]);
      if (n.kind !== "ci") b.avatar(R.x, y, n.who);
      y++;
      y++;
      if (n.excerpt) y += quote(b, R.x, y, R.w, wrap(n.excerpt, R.w - 2), n.kind === "ci" ? "x" : "l");
      if (n.kind === "ci") { y++; ctx.D.LOG.steps[3].lines.filter((l) => /FAIL|notify_test/.test(l)).slice(0, 4).forEach((l) => b.put(R.x, y++, l.trim(), /FAIL/.test(l) ? "x" : "", R.w)); }
    },
    C(b, r, v, ctx) {
      const items = notifItems(ctx.D, v);
      const repos = [...new Set(items.map((n) => n.repo))];
      filterField(b, r.x, r.y - 2, r.w, v);
      const flat = drawGroups(b, r, v, repos.map((id) => ({ name: id, items: items.filter((n) => n.repo === id) })), "rail", (b, x, y, w, n, on) => {
        b.put(x, y, n.unread ? "●" : " ", "a");
        segs(b, x + 5, y, w - 53, notifLine(n));
        b.put(x + w - 46, y, pad(n.title, 40), on ? "" : "d");
        rsegs(b, x, y, w, [[rpad(n.age, 4), "d"]]);
        if (n.kind !== "ci") b.avatar(x + 2, y, n.who);
      });
      v.flat = flat;
    },
  },
};
SCREENS.notifications.key = ((orig) => function (k, v, ctx) {
  if (ctx.variant === "C" && v.flat) {
    const n = v.flat[v.sel];
    if (k === "Enter" && n) { openNotif(n, ctx); return true; }
    if (k === "r" && n) { n.unread = !n.unread; return true; }
    if (k !== "R") return listKeys(k, v, v.flat.length);
  }
  return orig.call(this, k, v, ctx);
})(SCREENS.notifications.key);

function runItems(D, v) { return D.RUNS.filter((r) => !v.q || (r.msg + r.branch + r.trigger).toLowerCase().includes(v.q.toLowerCase())); }
function wfChips(run) { const out = []; run.workflows.forEach((w, i) => { if (i) out.push(["   "]); out.push([w.name + " ", "d"], [GLYPH[w.status], TONE[w.status]]); }); return out; }
SCREENS.pipelines = {
  title: () => "Pipelines",
  summary: (v, ctx) => { const R = ctx.D.RUNS, f = R.filter((x) => x.status === "failed").length, g = R.filter((x) => x.status === "running").length; return [[`${R.length} runs · ${f} failed · ${g} running`, "d"]]; },
  context: () => REPO.path,
  actions: () => [["r", "Run again", null], ["x", "Cancel a running pipeline", null]],
  key(k, v, ctx) {
    const items = runItems(ctx.D, v);
    if (k === "Enter" && items[v.sel]) { ctx.push("log", { sha: items[v.sel].sha }); return true; }
    if (k === "r" && items[v.sel]) { ctx.toast(`Started ${items[v.sel].sha} again`); return true; }
    if (v.focus === 1 && ctx.variant === "B") return scrollKeys(k, v, 20);
    return listKeys(k, v, items.length);
  },
  draw: {
    A(b, r, v, ctx) {
      const items = runItems(ctx.D, v);
      const failing = items.filter((x) => x.status === "failed").length, running = items.filter((x) => x.status === "running").length;
      segs(b, r.x + 2, r.y, r.w, [[`${items.length} runs`, ""], ["   "], [`${failing} failed`, failing ? "x" : "d"], ["   "], [`${running} running`, running ? "y" : "d"]]);
      filterField(b, r.x, r.y, r.w - 2, v);
      drawList(b, { x: r.x, y: r.y + 2, w: r.w, h: r.h - 2 }, v, items.length, 2, 1, "bar", (b, x, y, w, i, on) => {
        const run = items[i];
        b.put(x, y, GLYPH[run.status], TONE[run.status]);
        b.put(x + 2, y, run.msg, on ? "b" : "", w - 16);
        rsegs(b, x, y, w, [[run.dur || run.status, "d"]]);
        const left = `${run.sha}  ·  ${run.trigger}  ·  ${run.branch}  ·  ${run.age} ago`;
        b.put(x + 2, y + 1, left, "d");
        rsegs(b, x, y + 1, w, wfChips(run));
      });
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const lw = 66;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const items = runItems(ctx.D, v);
      const L = b.rbox(r.x, r.y, lw, r.h, "Runs", v.focus === 0, `${items.length} runs`);
      filterField(b, L.x, L.y - 1, L.w, v);
      drawList(b, { x: L.x - 1, y: L.y + 1, w: L.w + 2, h: L.h - 1 }, v, items.length, 1, 0, v.focus === 0 ? "fill" : "rail", (b, x, y, w, i, on) => {
        const run = items[i];
        segs(b, x, y, w, [[GLYPH[run.status], TONE[run.status]], [" "], [run.sha, "d"], ["  "], [pad(run.msg, w - 22), on ? "b" : ""]]);
        rsegs(b, x, y, w, [[rpad(run.age, 4), "d"]]);
      });
      const run = items[v.sel];
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h, run ? run.sha : "", v.focus === 1, run ? run.trigger : "");
      if (!run) return;
      let y = R.y;
      wrap(run.msg, R.w).forEach((l) => b.put(R.x, y++, l, "b"));
      b.put(R.x, y++, `${run.branch} · ${run.age} ago · ${run.dur || "not started"}`, "d");
      y++;
      b.put(R.x, y++, "Workflows", "d");
      run.workflows.forEach((w) => { segs(b, R.x, y, R.w, [[GLYPH[w.status], TONE[w.status]], [" " + pad(w.name, R.w - 12)], [rpad(w.dur, 8), "d"]]); y++; });
      if (run.status === "failed") {
        y++;
        b.put(R.x, y++, "First failure", "d");
        y += quote(b, R.x, y, R.w, ["TestNotificationsPage/second_page", "notify_test.go:58: got 50, want 51"], "x");
      }
      if (run.status === "blocked") { y++; y += quote(b, R.x, y, R.w, wrap("This pull comes from a fork. A collaborator must approve CI before it runs.", R.w - 2), "y"); }
    },
    C(b, r, v, ctx) {
      const items = runItems(ctx.D, v);
      filterField(b, r.x, r.y - 2, r.w - 2, v);
      drawList(b, r, v, items.length, 1, 0, "rail", (b, x, y, w, i, on) => {
        const run = items[i], sum = wfSummary(run);
        segs(b, x, y, w - 24, [[GLYPH[run.status], TONE[run.status]], [" "], [run.sha, "d"], ["  "], [pad(run.trigger === "push" ? run.branch : run.trigger, 12), "d"], [" "], [run.msg, on ? "b" : ""]]);
        rsegs(b, x, y, w, [sum, [rpad(run.age, 5), "d"]]);
      });
    },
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
  if (it.kind === "toggle") { it.value = !it.value; ctx.toast(`${it.label}: ${it.value ? "on" : "off"}`); }
  else if (it.kind === "choice") { it.value = it.options[(it.options.indexOf(it.value) + 1) % it.options.length]; ctx.toast(`${it.label}: ${it.value}`); }
  else if (it.kind === "text") ctx.toast("Edits the command in place");
  else ctx.toast(it.help);
}
SCREENS.settings = {
  title: () => "Settings",
  summary: () => null,
  context: () => "Saved in ~/.config/tangled/config.toml",
  key(k, v, ctx) {
    const D = ctx.D;
    if (ctx.variant === "B") {
      if (v.focus === 0) {
        if (k === "Enter" || k === "l" || k === "Right") { v.focus = 1; v.sel = 0; return true; }
        if (k === "j" || k === "Down") { v.tab = clamp(v.tab + 1, 0, D.SETTINGS.length - 1); v.sel = 0; return true; }
        if (k === "k" || k === "Up") { v.tab = clamp(v.tab - 1, 0, D.SETTINGS.length - 1); v.sel = 0; return true; }
        return false;
      }
      const items = D.SETTINGS[v.tab].items;
      if (k === "Enter" || k === "Space") { changeSetting(items[v.sel], ctx); return true; }
      if (k === "h" || k === "Left") { v.focus = 0; return true; }
      return listKeys(k, v, items.length);
    }
    const items = settingRows(D).filter((it) => !v.q || (it.label + it.group).toLowerCase().includes(v.q.toLowerCase()));
    if ((k === "Enter" || k === "Space") && items[v.sel]) { changeSetting(items[v.sel], ctx); return true; }
    return listKeys(k, v, items.length);
  },
  draw: {
    A(b, r, v, ctx) {
      const items = settingRows(ctx.D);
      filterField(b, r.x, r.y - 2, r.w, v);
      const shown = items.filter((it) => !v.q || (it.label + it.group).toLowerCase().includes(v.q.toLowerCase()));
      const groups = ctx.D.SETTINGS.map((g) => ({ name: g.group, items: shown.filter((it) => it.group === g.group) }));
      const lw = Math.min(r.w, 84);
      drawGroups(b, { x: r.x, y: r.y, w: lw, h: r.h - 3 }, v, groups, "bar", (b, x, y, w, it, on) => {
        b.put(x, y, it.label, on ? "b" : "", w - 30);
        rsegs(b, x, y, w, [settingValue(it)]);
      });
      const sel = shown[v.sel];
      if (sel?.help) b.put(r.x + 2, r.y + r.h - 1, sel.help, "d", lw - 4);
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const D = ctx.D, lw = 30;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const L = b.rbox(r.x, r.y, lw, r.h, "Settings", v.focus === 0);
      D.SETTINGS.forEach((g, i) => {
        const on = i === v.tab;
        if (on) b.fill(L.x - 1, L.y + i, L.w + 2, 1, v.focus === 0 ? "S" : "E");
        b.put(L.x, L.y + i, g.group, on ? "b" : "");
      });
      const g = D.SETTINGS[v.tab];
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h, g.group, v.focus === 1);
      let y = R.y;
      g.items.forEach((it, i) => {
        const on = v.focus === 1 && i === v.sel;
        b.put(R.x, y, it.label, on ? "b" : "");
        const vx = R.x + 44, vw = R.w - 44;
        if (it.kind === "toggle") segs(b, vx, y, vw, [[it.value ? "▐■ ▌" : "▐ ■▌", it.value ? "g" : "d"], ["  " + (it.value ? "On" : "Off"), "d"]]);
        else if (it.kind === "choice") segs(b, vx, y, vw, [["‹ ", "d"], [it.value, ""], [" ›", "d"]]);
        else if (it.kind === "text") { b.fill(vx, y, vw, 1, "E"); b.put(vx + 1, y, it.value, "", vw - 2); }
        else b.put(vx, y, it.value, "d", vw);
        if (on) b.put(R.x - 2, y, "┃", "f");
        y++;
        if (on && it.help) { wrap(it.help, R.w - 2).forEach((l) => b.put(R.x, y++, l, "d")); }
        y++;
      });
    },
    C(b, r, v, ctx) {
      const items = settingRows(ctx.D);
      const shown = items.filter((it) => !v.q || (it.label + " " + it.group).toLowerCase().includes(v.q.toLowerCase()));
      const sy = r.y - 2;
      b.fill(r.x, sy, r.w, 1, "E");
      b.put(r.x, sy, "┃", v.filtering ? "f" : "l");
      b.put(r.x + 2, sy, v.q ? v.q + (v.filtering ? "▏" : "") : "Search settings", v.q ? "a" : "d");
      rsegs(b, r.x, sy, r.w - 2, [[`${shown.length} of ${items.length}`, "d"]]);
      drawList(b, { x: r.x, y: r.y, w: r.w, h: r.h - 2 }, v, shown.length, 1, 0, "rail", (b, x, y, w, i, on) => {
        const it = shown[i];
        segs(b, x, y, w - 28, [[pad(it.group, 15), "d"], [it.label, on ? "b" : ""]]);
        rsegs(b, x, y, w, [settingValue(it)]);
      });
      const sel = shown[v.sel];
      if (sel?.help) b.put(r.x + 2, r.y + r.h - 1, sel.help, "d", r.w - 4);
    },
  },
};
SCREENS.settings.key = ((orig) => function (k, v, ctx) {
  if (ctx.variant === "C" && !v.filtering && k.length === 1 && /[a-zA-Z]/.test(k) && !"jkgG".includes(k)) { v.filtering = true; v.q = k; v.sel = 0; return true; }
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
function commentTargets(p, rows, i) {
  const row = rows[i] || {};
  let h = i, e = i + 1;
  while (h > 0 && !["hunk", "file"].includes(rows[h].kind)) h--;
  while (e < rows.length && !["hunk", "file", "gap"].includes(rows[e].kind)) e++;
  const ns = rows.slice(h + 1, e).map((r) => r.n).filter((n) => n !== "" && n != null);
  return [`Line ${row.n || row.o || ns[0]}`, `Lines ${ns[0]}–${ns[ns.length - 1]}`, `File ${p.files[row.fi || 0].path.split("/").pop()}`];
}
function commentBox(b, x, y, w, v, targets) {
  prompt(b, x, y, w, v.draft, null, true);
  let cx = x + 3;
  targets.forEach((t, i) => { const on = i === (v.target || 0); cx += b.put(cx, y + 2, on ? "● " : "○ ", on ? "a" : "d") + b.put(cx + 2, y + 2, t, on ? "" : "d") + 3; });
  rsegs(b, x, y + 2, w - 2, [["tab", ""], [" target   ", "d"], ["ctrl+s", ""], [" send", "d"]]);
}
function reviewKey(k, v, ctx) {
  const p = pullOf(ctx.D, v), rows = diffRows(p);
  if (v.composing) {
    if (k === "Esc") { v.composing = false; return true; }
    if (k === "Tab") { v.target = ((v.target || 0) + 1) % 3; return true; }
    if (k === "C-s" || k === "C-Enter") { const row = rows[v.cursor]; if (v.draft && row?.key) { (p.comments[row.key] = p.comments[row.key] || []).push({ author: ME, age: "now", body: v.draft }); ctx.toast("Comment sent on " + commentTargets(p, rows, v.cursor)[v.target || 0].toLowerCase()); } v.composing = false; v.draft = ""; return true; }
    if (k === "Backspace") { v.draft = (v.draft || "").slice(0, -1); return true; }
    if (k === "Space") { v.draft = (v.draft || "") + " "; return true; }
    if (k.length === 1) { v.draft = (v.draft || "") + k; return true; }
    return true;
  }
  const move = (d) => { let c = v.cursor; do { c += d; } while (c > 0 && c < rows.length - 1 && ["gap", "thread"].includes(rows[c].kind)); v.cursor = clamp(c, 0, rows.length - 1); };
  if (ctx.variant === "B" && v.focus === 0) {
    if (k === "j" || k === "Down") { v.tab = clamp(v.tab + 1, 0, p.files.length - 1); v.cursor = rows.findIndex((r) => r.kind === "file" && r.fi === v.tab); return true; }
    if (k === "k" || k === "Up") { v.tab = clamp(v.tab - 1, 0, p.files.length - 1); v.cursor = rows.findIndex((r) => r.kind === "file" && r.fi === v.tab); return true; }
    if (k === "Enter" || k === "l") { v.focus = 1; return true; }
  }
  if (k === "j" || k === "Down") { move(1); return true; }
  if (k === "k" || k === "Up") { move(-1); return true; }
  if (k === "C-d") { for (let i = 0; i < 12; i++) move(1); return true; }
  if (k === "C-u") { for (let i = 0; i < 12; i++) move(-1); return true; }
  if (k === "]" || k === "[") { const cur = rows[v.cursor]?.fi || 0, nf = clamp(cur + (k === "]" ? 1 : -1), 0, p.files.length - 1); v.cursor = rows.findIndex((r) => r.kind === "file" && r.fi === nf); v.tab = nf; return true; }
  if (k === "n") { const i = rows.findIndex((r, j) => j > v.cursor + 1 && r.kind === "thread"); if (i > 0) v.cursor = i - 1; return true; }
  if (k === "c") { v.composing = true; v.draft = ""; v.target = 0; return true; }
  if (k === "m") { ctx.toast(`Asks before merging #${p.n} into ${p.target}`); return true; }
  if (k === "e") { const row = rows[v.cursor]; ctx.toast(`Opened ${p.files[row?.fi || 0].path}${row?.n ? ":" + row.n : ""} in ${REPO.editor}`); return true; }
  return false;
}
function codeRow(b, x, y, w, row, on, numW = 4) {
  const bg = row.kind === "+" ? "I" : row.kind === "-" ? "D" : "";
  if (bg) b.fill(x, y, w, 1, bg);
  b.put(x, y, rpad(row.o, numW) + " " + rpad(row.n, numW), on ? "b" : "d");
  b.put(x + numW * 2 + 2, y, row.kind === " " ? " " : row.kind, row.kind === "+" ? "g" : row.kind === "-" ? "x" : "d");
  segs(b, x + numW * 2 + 4, y, w - numW * 2 - 4, syntaxSegs(row.text));
}
SCREENS.review = {
  title: (v, ctx) => "Pull #" + pullOf(ctx.D, v).n,
  context: (v, ctx) => { const p = pullOf(ctx.D, v); return `${p.source} → ${p.target} · round ${p.round} of ${p.round}`; },
  actions: () => [["c", "Comment on this line", null], ["m", "Merge", null], ["]", "Next file", null], ["n", "Next comment thread", null], ["e", "Open this line in $EDITOR", null]],
  key: reviewKey,
  draw: {
    A(b, r, v, ctx) {
      const p = pullOf(ctx.D, v), rows = diffRows(p);
      b.put(r.x + 2, r.y, p.title, "b", r.w - 30);
      rsegs(b, r.x, r.y, r.w - 2, [[GLYPH[p.ci] + " checks " + (p.ci === "success" ? "passed" : p.ci), TONE[p.ci]]]);
      segs(b, r.x + 2, r.y + 1, r.w - 4, [[`#${p.n} · ${p.author} wants to merge ${p.source} into ${p.target} · round ${p.round} · ${p.files.length} files `, "d"], ["+" + p.add, "g"], [" "], ["−" + p.del, "x"]]);
      const bottom = v.composing ? 6 : 0;
      const area = { x: r.x, y: r.y + 3, w: r.w, h: r.h - 3 - bottom };
      const lines = [];
      rows.forEach((row, i) => {
        if (row.kind === "thread") { row.thread.forEach((c, j) => { lines.push({ t: "chead", c, first: j === 0, i }); wrap(c.body, area.w - 12).forEach((l) => lines.push({ t: "cbody", l, i })); }); lines.push({ t: "cend", i }); }
        else lines.push({ t: "row", row, i });
      });
      const curLine = lines.findIndex((l) => l.i === v.cursor);
      v.scroll = clamp(v.scroll, Math.max(0, curLine - area.h + 4), Math.max(0, curLine - 3));
      for (let j = 0; j < area.h && v.scroll + j < lines.length; j++) {
        const L = lines[v.scroll + j], y = area.y + j;
        if (L.t === "row") {
          const row = L.row, on = L.i === v.cursor;
          if (row.kind === "file") { b.fill(area.x, y, area.w, 1, "E"); b.put(area.x + 2, y, row.f.path, "b"); rsegs(b, area.x, y, area.w - 2, [["+" + row.f.add, "g"], [" "], ["−" + row.f.del, "x"]]); }
          else if (row.kind === "hunk") b.put(area.x + 2, y, row.text, "d", area.w - 4);
          else if (row.kind !== "gap") codeRow(b, area.x + 2, y, area.w - 2, row, on);
          if (on) b.put(area.x, y, "┃", "f");
        } else if (L.t === "chead") { b.fill(area.x + 12, y, area.w - 12, 1, "P"); b.put(area.x + 12, y, "┃", "a"); segs(b, area.x + 18, y, area.w - 19, [[L.c.author, "b"], ["  " + L.c.age, "d"]]); b.avatar(area.x + 15, y, L.c.author); }
        else if (L.t === "cbody") { b.fill(area.x + 12, y, area.w - 12, 1, "P"); b.put(area.x + 12, y, "┃", "a"); b.put(area.x + 15, y, L.l, "", area.w - 16); }
        else if (L.t === "cend") { b.fill(area.x + 12, y, area.w - 12, 1, "P"); b.put(area.x + 12, y, "┃", "a"); }
      }
      if (v.composing) commentBox(b, r.x, r.y + r.h - 5, r.w, v, commentTargets(p, rows, v.cursor));
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const p = pullOf(ctx.D, v), rows = diffRows(p);
      const lw = 34;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const L = b.rbox(r.x, r.y, lw, r.h, "Files", v.focus === 0, `${p.files.length} files`);
      const cf = rows[v.cursor]?.fi || 0;
      p.files.forEach((f, i) => {
        const on = i === cf, y = L.y + i * 2;
        if (on) b.fill(L.x - 1, y, L.w + 2, 2, v.focus === 0 ? "S" : "E");
        b.put(L.x, y, f.path.split("/").pop(), on ? "b" : "");
        segs(b, L.x, y + 1, L.w, [[pad(f.path.split("/").slice(0, -1).join("/") + "/", L.w - 10), "d"], ["+" + f.add, "g"], [" −" + f.del, "x"]]);
      });
      segs(b, L.x, L.y + L.h - 3, L.w, [[p.title, "b"]]);
      segs(b, L.x, L.y + L.h - 2, L.w, [[`${p.author} · round ${p.round}`, "d"]]);
      segs(b, L.x, L.y + L.h - 1, L.w, [[GLYPH[p.ci] + " checks passed", TONE[p.ci]]]);
      const bottom = v.composing ? 5 : 0;
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h - bottom, p.files[cf].path, v.focus === 1, `+${p.files[cf].add} −${p.files[cf].del}`);
      const lines = [];
      rows.forEach((row, i) => {
        if (row.kind === "file" || row.kind === "gap") return;
        if (row.kind === "thread") {
          row.thread.forEach((c, j) => { lines.push({ t: "btop", c, first: j === 0, i }); wrap(c.body, R.w - 18).forEach((l) => lines.push({ t: "bbody", l, i })); });
          lines.push({ t: "bbot", i });
        } else lines.push({ t: "row", row, i });
      });
      const curLine = lines.findIndex((l) => l.i === v.cursor);
      v.scroll = clamp(v.scroll, Math.max(0, curLine - R.h + 3), Math.max(0, curLine - 2));
      const bx = R.x + 10, bw = R.w - 10;
      for (let j = 0; j < R.h && v.scroll + j < lines.length; j++) {
        const Ln = lines[v.scroll + j], y = R.y + j;
        if (Ln.t === "row") {
          const row = Ln.row, on = Ln.i === v.cursor;
          if (row.kind === "hunk") b.put(R.x, y, row.text, "d", R.w);
          else codeRow(b, R.x - 1, y, R.w + 2, row, on);
          if (on && v.focus === 1) b.tint(R.x - 1, y, R.w + 2, 1, "S");
        } else if (Ln.t === "btop") { b.put(bx, y, Ln.first ? "╭─ " : "├─ ", "a"); segs(b, bx + 6, y, bw - 7, [[Ln.c.author, "b"], [" · " + Ln.c.age + " ", "d"], ["─".repeat(Math.max(0, bw - 11 - Ln.c.author.length - Ln.c.age.length)), "a"]]); b.put(bx + bw - 1, y, Ln.first ? "╮" : "┤", "a"); b.avatar(bx + 3, y, Ln.c.author); }
        else if (Ln.t === "bbody") { b.put(bx, y, "│", "a"); b.put(bx + 2, y, Ln.l, "", bw - 4); b.put(bx + bw - 1, y, "│", "a"); }
        else if (Ln.t === "bbot") { b.put(bx, y, "╰" + "─".repeat(bw - 2) + "╯", "a"); b.put(bx + bw - 22, y, " r reply  x resolve ", "d"); }
      }
      if (v.composing) commentBox(b, r.x + lw + 1, r.y + r.h - 5, r.w - lw - 1, v, commentTargets(p, rows, v.cursor));
    },
    C(b, r, v, ctx, target) {
      const p = pullOf(ctx.D, v), rows = diffRows(p);
      const cf = rows[v.cursor]?.fi || 0;
      let cx = r.x + 1;
      p.files.forEach((f, i) => { target(cx, r.y + 1, () => { v.cursor = rows.findIndex((x) => x.kind === "file" && x.fi === i); }); cx = chips(b, cx, r.y, [[f.path.split("/").pop(), i === cf ? "b" : "d", i === cf]]); });
      rsegs(b, r.x, r.y, r.w, [[`+${p.add}`, "g"], [" "], [`−${p.del}`, "x"], ["   round " + p.round, "d"]]);
      const composer = v.composing ? 6 : 0;
      const area = { x: r.x + 1, y: r.y + 2, w: r.w - 1, h: r.h - 2 - composer };
      const half = Math.floor(area.w / 2);
      b.put(area.x + 1, area.y, p.files[cf].path, "b");
      const pairs = [];
      const fileRows = rows.filter((x) => x.fi === cf && x.kind !== "file" && x.kind !== "gap");
      for (let i = 0; i < fileRows.length; i++) {
        const row = fileRows[i];
        if (row.kind === "-") { const dels = [], adds = []; while (fileRows[i]?.kind === "-") dels.push(fileRows[i++]); while (fileRows[i]?.kind === "+") adds.push(fileRows[i++]); i--; for (let j = 0; j < Math.max(dels.length, adds.length); j++) pairs.push({ l: dels[j], r: adds[j] }); }
        else if (row.kind === "+") pairs.push({ r: row });
        else if (row.kind === "thread") pairs.push({ thread: row });
        else pairs.push({ l: row, r: row });
      }
      const curIdx = pairs.findIndex((x) => x.l && rows.indexOf(x.l) === v.cursor || x.r && rows.indexOf(x.r) === v.cursor);
      v.scroll = clamp(v.scroll, Math.max(0, curIdx - area.h + 5), Math.max(0, curIdx - 2));
      let y = area.y + 2;
      for (let j = v.scroll; j < pairs.length && y < area.y + area.h; j++) {
        const pr = pairs[j];
        if (pr.thread) {
          for (const c of pr.thread.thread) {
            const body = wrap(c.body, half - 6);
            if (y + 1 + body.length > area.y + area.h) { y = area.y + area.h; break; }
            b.fill(area.x + half + 1, y, half - 1, 1, "P"); b.put(area.x + half + 1, y, "┃", "a"); segs(b, area.x + half + 7, y, half - 8, [[c.author, "b"], ["  " + c.age, "d"]]); b.avatar(area.x + half + 4, y, c.author); y++;
            for (const l of body) { b.fill(area.x + half + 1, y, half - 1, 1, "P"); b.put(area.x + half + 1, y, "┃", "a"); b.put(area.x + half + 4, y, l); y++; }
          }
          continue;
        }
        const on = j === curIdx;
        if (pr.l && pr.l.kind === "hunk") { b.put(area.x + 1, y, pr.l.text, "d", area.w - 2); y++; continue; }
        const side = (row, x, w, which) => {
          if (!row) { b.fill(x, y, w, 1, "E"); return; }
          if (row.kind === "hunk") { b.put(x, y, row.text, "d", w); return; }
          const bg = row.kind === "-" && which === "l" ? "D" : row.kind === "+" && which === "r" ? "I" : "";
          if (bg) b.fill(x, y, w, 1, bg);
          b.put(x, y, rpad(which === "l" ? row.o : row.n, 4), on ? "b" : "d");
          segs(b, x + 5, y, w - 6, syntaxSegs(row.text));
        };
        side(pr.l, area.x + 1, half - 1, "l");
        side(pr.r, area.x + half + 1, half - 1, "r");
        if (on) b.put(r.x, y, "┃", "f");
        y++;
      }
      if (v.composing) commentBox(b, r.x, r.y + r.h - 4, r.w, v, commentTargets(p, rows, v.cursor));
    },
  },
};

function issueOf(D, v) { return D.ISSUES.find((i) => i.n === (v.n || 212)) || D.ISSUES[0]; }
function issueKey(k, v, ctx) {
  const it = issueOf(ctx.D, v);
  if (v.composing) {
    if (k === "Esc") { v.composing = false; return true; }
    if (k === "C-s" || k === "C-Enter") { if (v.draft) { it.thread.push({ author: ME, age: "now", body: [v.draft] }); ctx.toast("Comment sent"); v.scroll = 999; } v.composing = false; v.draft = ""; return true; }
    if (k === "Backspace") { v.draft = (v.draft || "").slice(0, -1); return true; }
    if (k === "Space") { v.draft = (v.draft || "") + " "; return true; }
    if (k.length === 1) { v.draft = (v.draft || "") + k; return true; }
    return true;
  }
  if (k === "c" || (k === "Enter" && ctx.variant === "A")) { v.composing = true; v.draft = ""; return true; }
  if (k === "x") { it.state = it.state === "open" ? "closed" : "open"; ctx.toast(`${it.state === "open" ? "Reopened" : "Closed"} #${it.n}`); return true; }
  if (k === "l") { ctx.toast("Opens the label picker"); return true; }
  if (k === "e") { ctx.toast(`Opened issue #${it.n} as Markdown in ${REPO.editor}`); return true; }
  if (ctx.variant === "B" && v.focus === 1) return false;
  return scrollKeys(k, v, 200);
}
function threadLines(it, w, style) {
  const out = [];
  out.push({ kind: "body", lines: wrap(it.body, w - 4), author: it.author, age: it.age });
  for (const c of it.thread) {
    if (c.event) out.push({ kind: "event", c });
    else out.push({ kind: "comment", c, lines: wrap(c.body, w - 4) });
  }
  return out;
}
SCREENS.issue = {
  title: (v, ctx) => "Issue #" + issueOf(ctx.D, v).n,
  context: (v, ctx) => `${issueOf(ctx.D, v).thread.filter((c) => c.body).length} comments`,
  actions: () => [["c", "Comment", null], ["x", "Close or reopen", null], ["l", "Edit labels", null], ["e", "Edit in $EDITOR", null]],
  key: issueKey,
  draw: {
    A(b, r, v, ctx) {
      const it = issueOf(ctx.D, v);
      const w = Math.min(r.w, 96), x0 = r.x + Math.floor((r.w - w) / 2);
      const out = [];
      wrap(it.title, w - 4).forEach((l) => out.push({ segs: [[l, "b"]] }));
      out.push({ segs: [[STATE_GLYPH[it.state] + " " + it.state, STATE_TONE[it.state]], [`   ${it.author} opened ${it.age} ago   `, "d"], ...labelsSegs(it.labels), [it.assignee ? `   assigned to ${it.assignee === ME ? "you" : it.assignee}` : "", "d"]] });
      out.push({});
      for (const e of threadLines(it, w)) {
        if (e.kind === "event") { out.push({ segs: [["·  ", "d"], [e.c.author, ""], [" " + e.c.text + " · " + e.c.age, "d"]], indent: 2 }); out.push({}); continue; }
        const mine = e.kind === "comment" && e.c.author === ME;
        const who = e.kind === "body" ? e.author : e.c.author, age = e.kind === "body" ? e.age : e.c.age;
        out.push({ panel: true, bar: mine ? "f" : "l" });
        out.push({ panel: true, bar: mine ? "f" : "l", av: who, segs: [[who, "b"], ["  " + age, "d"]] });
        out.push({ panel: true, bar: mine ? "f" : "l" });
        e.lines.forEach((l) => out.push({ panel: true, bar: mine ? "f" : "l", segs: [[l]] }));
        out.push({ panel: true, bar: mine ? "f" : "l" });
        out.push({});
      }
      const ph = r.h - (v.composing ? 6 : 0);
      v.scroll = clamp(v.scroll, 0, Math.max(0, out.length - ph));
      out.slice(v.scroll, v.scroll + ph).forEach((L, j) => {
        const y = r.y + j;
        if (L.panel) { b.fill(x0, y, w, 1, "P"); b.put(x0, y, "┃", L.bar); if (L.segs) segs(b, x0 + (L.av ? 6 : 3), y, w - (L.av ? 8 : 5), L.segs); if (L.av) b.avatar(x0 + 3, y, L.av); }
        else if (L.segs) segs(b, x0 + (L.indent || 0), y, w, L.segs);
      });
      if (v.composing) prompt(b, x0, r.y + r.h - 5, w, v.draft, "ctrl+s sends   esc keeps a draft", true);
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const it = issueOf(ctx.D, v);
      const sw = 34, lw = r.w - sw - 1;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const bottom = v.composing ? 5 : 0;
      const L = b.rbox(r.x, r.y, lw, r.h - bottom, "#" + it.n, v.focus === 0, `${it.thread.filter((c) => c.body).length} comments`);
      const out = [];
      wrap(it.title, L.w).forEach((l) => out.push([[l, "b"]]));
      const opener = [[it.author, ""], [` · ${it.age} ago`, "d"]];
      opener.av = it.author;
      out.push(opener);
      out.push([]);
      wrap(it.body, L.w).forEach((l) => out.push([[l]]));
      for (const c of it.thread) {
        out.push([]);
        if (c.event) { out.push([["· ", "d"], [c.author], [" " + c.text, "d"], [" · " + c.age, "d"]]); continue; }
        out.push([["─".repeat(L.w), "l"]]);
        const head = [[c.author, "b"], ["  " + c.age, "d"]];
        head.av = c.author;
        out.push(head);
        wrap(c.body, L.w).forEach((l) => out.push([[l]]));
      }
      v.scroll = clamp(v.scroll, 0, Math.max(0, out.length - L.h));
      out.slice(v.scroll, v.scroll + L.h).forEach((s, j) => { segs(b, L.x + (s.av ? 3 : 0), L.y + j, L.w, s); if (s.av) b.avatar(L.x, L.y + j, s.av); });
      const R = b.rbox(r.x + lw + 1, r.y, sw, r.h, "Details", v.focus === 1);
      const field = (y, label, parts) => { b.put(R.x, y, label, "d"); segs(b, R.x, y + 1, R.w, parts); return y + 3; };
      let y = R.y;
      y = field(y, "State", [[STATE_GLYPH[it.state] + " " + it.state, STATE_TONE[it.state]]]);
      y = field(y, "Labels", labelsSegs(it.labels));
      y = field(y, "Assignee", [[it.assignee ? "   " + it.assignee : "nobody", it.assignee ? "" : "d"]]);
      if (it.assignee) b.avatar(R.x, y - 2, it.assignee);
      y = field(y, "Linked pull", [["#341 ", "a"], ["stream workflow logs", ""]]);
      y = field(y, "Participants", [[[...new Set([it.author, ...it.thread.map((c) => c.author)])].join(", "), ""]]);
      if (v.composing) prompt(b, r.x, r.y + r.h - 5, lw, v.draft, "ctrl+s sends", true);
    },
    C(b, r, v, ctx) {
      const it = issueOf(ctx.D, v);
      const out = [];
      out.push({ segs: [[STATE_GLYPH[it.state] + " " + it.state, STATE_TONE[it.state]], ["   "], ...labelsSegs(it.labels)] });
      wrap(it.title, r.w - 4).forEach((l) => out.push({ segs: [[l, "b"]] }));
      out.push({});
      const entries = [{ who: it.author, age: it.age, text: it.body, kind: "opened" }, ...it.thread.map((c) => (c.event ? { who: c.author, age: c.age, text: null, ev: c.text } : { who: c.author, age: c.age, text: c.body }))];
      entries.forEach((e, i) => {
        const last = i === entries.length - 1;
        if (e.ev) { out.push({ dot: "○", dotSt: "d", segs: [[e.who, ""], [" " + e.ev, "d"]], age: e.age }); if (!last) out.push({ line: true }); return; }
        out.push({ dot: "●", av: e.who, segs: [[e.who, "b"], [e.kind ? " opened the issue" : " commented", "d"]], age: e.age });
        wrap(e.text, r.w - 16).forEach((l) => out.push({ line: !last || true, segs: [[l]] }));
        if (!last) out.push({ line: true });
      });
      const ph = r.h;
      v.scroll = clamp(v.scroll, 0, Math.max(0, out.length - ph));
      out.slice(v.scroll, v.scroll + ph).forEach((L, j) => {
        const y = r.y + j, gx = r.x + 2;
        if (L.dot && !L.av) b.put(gx, y, L.dot, L.dotSt);
        else if (L.line) b.put(gx, y, "│", "l");
        if (L.segs) segs(b, L.dot || L.line ? gx + 3 : r.x + 2, y, r.w - 14, L.segs);
        if (L.age) rsegs(b, r.x, y, r.w - 2, [[L.age, "d"]]);
        if (L.av) b.avatar(gx - 1, y, L.av, 3, 1);
      });
    },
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
function logKey(k, v, ctx) {
  const L = logOf(ctx.D, v), rows = logRows(L);
  v.cursor = clamp(v.cursor, 0, rows.length - 1);
  if (k === "e") { const i = rows.findIndex((r, j) => j > v.cursor && r.bad); if (i >= 0) v.cursor = i; else { const f = rows.findIndex((r) => r.bad); if (f >= 0) v.cursor = f; } return true; }
  if (k === "E") { for (let j = v.cursor - 1; j >= 0; j--) if (rows[j].bad) { v.cursor = j; break; } return true; }
  if (k === "Enter" || k === "Space") { const r = rows[v.cursor]; if (r.kind === "step") { r.s.open = !r.s.open; } return true; }
  if (k === "r") { ctx.toast(`Started ${L.wf} again on ${L.run.sha}`); return true; }
  if (k === "o") { ctx.toast(`Opened appview/notify/notify_test.go:58 in ${REPO.editor}`); return true; }
  if (k === "f") { ctx.toast("Follows new lines as they arrive"); return true; }
  if (ctx.variant === "B" && v.focus === 0) return false;
  if (k === "/") { v.filtering = true; v.q = ""; return true; }
  if (k === "j" || k === "Down") { v.cursor = clamp(v.cursor + 1, 0, rows.length - 1); return true; }
  if (k === "k" || k === "Up") { v.cursor = clamp(v.cursor - 1, 0, rows.length - 1); return true; }
  if (k === "G") { v.cursor = rows.length - 1; return true; }
  if (k === "g") { v.cursor = 0; return true; }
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
  draw: {
    A(b, r, v, ctx, target) {
      const L = logOf(ctx.D, v), rows = logRows(L), run = L.run;
      segs(b, r.x + 2, r.y, r.w - 4, [[GLYPH[run.status] + " " + run.status, TONE[run.status] + "b"], ["   " + run.msg, ""]]);
      b.put(r.x + 2, r.y + 1, `${run.sha} · ${run.trigger} · ${run.branch} · ${run.dur || "not started"}`, "d");
      let cx = r.x + 1;
      run.workflows.forEach((w) => { target(cx, r.y + 4, () => ctx.toast("Shows the " + w.name + " workflow")); cx = chips(b, cx, r.y + 3, [[`${w.name} ${GLYPH[w.status]}`, w.name === L.wf ? "b" : "d", w.name === L.wf]]); });
      const area = { x: r.x + 2, y: r.y + 5, w: r.w - 4, h: r.h - 5 };
      v.cursor = clamp(v.cursor, 0, rows.length - 1);
      v.scroll = clamp(v.scroll, Math.max(0, v.cursor - area.h + 3), Math.max(0, v.cursor - 2));
      for (let j = 0; j < area.h && v.scroll + j < rows.length; j++) {
        const row = rows[v.scroll + j], y = area.y + j, on = v.scroll + j === v.cursor;
        if (row.kind === "step") {
          segs(b, area.x, y, area.w, [[row.s.open ? "▾ " : "▸ ", "d"], [GLYPH[row.s.status], TONE[row.s.status]], [" " + row.s.name, row.s.status === "failed" ? "b" : ""]]);
          rsegs(b, area.x, y, area.w, [[row.s.dur, "d"]]);
          if (on) { b.tint(area.x - 2, y, area.w + 4, 1, "P"); b.put(area.x - 2, y, "┃", "f"); }
        } else { logLine(b, area.x + 2, y, area.w - 2, row, false, v.q); if (on) { b.tint(area.x - 2, y, area.w + 4, 1, "P"); b.put(area.x - 2, y, "┃", "f"); } }
      }
      filterField(b, r.x, r.y + 3, r.w - 2, v);
    },
    B(b, r, v, ctx, target) {
      v.panes = 2;
      const L = logOf(ctx.D, v), rows = logRows(L), run = L.run;
      const lw = 32;
      target(r.x + 2, r.y, () => { v.focus = 0; });
      target(r.x + lw + 3, r.y, () => { v.focus = 1; });
      const T = b.rbox(r.x, r.y, lw, r.h, "Workflows", v.focus === 0, run.sha);
      let y = T.y;
      run.workflows.forEach((w) => {
        const on = w.name === L.wf;
        if (on) b.fill(T.x - 1, y, T.w + 2, 1, v.focus === 0 ? "S" : "E");
        segs(b, T.x, y, T.w, [[on ? "▾ " : "▸ ", "d"], [GLYPH[w.status], TONE[w.status]], [" " + w.name, on ? "b" : ""]]);
        rsegs(b, T.x, y, T.w, [[w.dur, "d"]]);
        y++;
        if (on) L.steps.forEach((s) => { segs(b, T.x + 2, y, T.w - 2, [[GLYPH[s.status], TONE[s.status]], [" " + pad(s.name, T.w - 12), s.status === "failed" ? "" : "d"]]); rsegs(b, T.x, y, T.w, [[s.dur, "d"]]); y++; });
      });
      const failures = rows.filter((x) => x.bad).length;
      const R = b.rbox(r.x + lw + 1, r.y, r.w - lw - 1, r.h, `${L.wf} › ${L.steps.find((s) => s.open)?.name || ""}`, v.focus === 1, failures ? `${failures} failure lines` : "");
      const lines = rows.filter((x) => x.kind === "line");
      const ci = clamp(lines.indexOf(rows[v.cursor]), 0, lines.length - 1);
      const h = R.h - (v.filtering || v.q ? 2 : 0);
      v.scroll = clamp(v.scroll, Math.max(0, ci - h + 2), Math.max(0, ci - 1));
      for (let j = 0; j < h && v.scroll + j < lines.length; j++) logLine(b, R.x, R.y + j, R.w, lines[v.scroll + j], lines[v.scroll + j] === rows[v.cursor] && v.focus === 1, v.q);
      if (v.filtering || v.q) {
        const kept = lines.filter((l) => l.text.toLowerCase().includes(v.q.toLowerCase())).length;
        b.put(R.x, R.y + R.h - 1, "/ " + v.q + (v.filtering ? "▏" : ""), "a");
        rsegs(b, R.x, R.y + R.h - 1, R.w, [[`keeps ${kept} of ${lines.length} lines · dim lines will hide`, "d"]]);
      }
    },
    C(b, r, v, ctx) {
      const L = logOf(ctx.D, v), rows = logRows(L), run = L.run;
      const bad = rows.filter((x) => x.bad);
      let top = r.y;
      if (bad.length) {
        const h = 6;
        b.fill(r.x, top, r.w, h, "P");
        for (let j = 0; j < h; j++) b.put(r.x, top + j, "┃", "x");
        segs(b, r.x + 3, top + 1, r.w - 6, [["✗ ", "x"], ["TestNotificationsPage/second_page", "b"], ["  failed in " + L.steps.find((s) => s.status === "failed").name, "d"]]);
        b.put(r.x + 5, top + 2, "notify_test.go:58  got 50 notifications, want 51", "");
        b.put(r.x + 5, top + 3, "notify_test.go:59  cursor did not advance past the last item", "");
        segs(b, r.x + 5, top + 4, r.w - 8, [["appview/notify · 0.314s · ", "d"], ["o", ""], [" opens the test in " + REPO.editor, "d"]]);
        top += h + 1;
      } else {
        b.put(r.x + 2, top, GLYPH[run.status] + " " + run.status, TONE[run.status] + "b");
        top += 2;
      }
      const area = { x: r.x + 2, y: top, w: r.w - 4, h: r.y + r.h - top };
      v.cursor = clamp(v.cursor, 0, rows.length - 1);
      v.scroll = clamp(v.scroll, Math.max(0, v.cursor - area.h + 3), Math.max(0, v.cursor - 2));
      for (let j = 0; j < area.h && v.scroll + j < rows.length; j++) {
        const row = rows[v.scroll + j], y = area.y + j, on = v.scroll + j === v.cursor;
        if (row.kind === "step") { segs(b, area.x, y, area.w, [[GLYPH[row.s.status], TONE[row.s.status]], [" " + row.s.name, "b"]]); rsegs(b, area.x, y, area.w, [[row.s.dur, "d"]]); }
        else { if (row.bad) b.fill(area.x, y, area.w, 1, "D"); logLine(b, area.x + 2, y, area.w - 2, row, false, v.q); }
        if (on) b.put(area.x - 2, y, "┃", "f");
      }
    },
  },
};
