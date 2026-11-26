const PULL_TABS = ["Overview", "Commits", "Files"];

function pullRound(p, v) { return p.rounds.find((x) => x.n === (v.round || p.round)) || p.rounds[p.rounds.length - 1] || { n: p.round, list: [] }; }
function lineNo(row) { return row.n !== "" && row.n != null ? row.n : row.o; }

function pullCards(p) {
  const cards = [{ kind: "body", who: p.author, body: p.body, c: p, verb: " opened this pull request" }];
  (p.discussion || []).forEach((c) => {
    cards.push({ kind: "comment", who: c.author, body: c.body, c });
    (c.replies || []).forEach((r) => cards.push({ kind: "reply", who: r.author, body: r.body, c: r, parent: c }));
  });
  for (const [key, th] of Object.entries(p.comments || {})) {
    th.forEach((c, i) => cards.push({ kind: i ? "reply" : "comment", who: c.author, body: [].concat(c.body), c, parent: i ? th[0] : null, key, verb: i ? " replied" : ` commented on ${c.lines || "this line"}` }));
  }
  return cards;
}

function diffPairs(rows, fi) {
  const pairs = [];
  const fileRows = rows.map((row, i) => ({ row, i })).filter(({ row }) => row.fi === fi && row.kind !== "file" && row.kind !== "gap" && row.kind !== "thread");
  for (let j = 0; j < fileRows.length; j++) {
    const { row } = fileRows[j];
    if (row.kind === "hunk") { pairs.push({ hunk: row }); continue; }
    if (row.kind === "-") {
      const dels = [], adds = [];
      while (fileRows[j]?.row.kind === "-") dels.push(fileRows[j++]);
      while (fileRows[j]?.row.kind === "+") adds.push(fileRows[j++]);
      j--;
      for (let q = 0; q < Math.max(dels.length, adds.length); q++) pairs.push({ l: dels[q]?.row, r: adds[q]?.row, i: (adds[q] || dels[q]).i });
    } else if (row.kind === "+") pairs.push({ r: row, i: fileRows[j].i });
    else pairs.push({ l: row, r: row, i: fileRows[j].i });
  }
  return pairs;
}

function pullDoc(D, p, v, x0, x1, parts) {
  const cards = pullCards(p), rows = diffRows(p), lines = [];
  const cw = x1 - x0 - 8;
  const sidOf = (card) => "c" + cards.indexOf(card);
  const thread = (card, reps, extra) => {
    const has = reps.length > 0, pad = (sid, inset, line) => lines.push({ ...extra, sid, inset, line, pad: true });
    const w = (extra.x1 ?? x1) - (extra.x0 ?? x0) - 8;
    pad(sidOf(card)); lines.push(...cardLines(D, card, w, { ...extra, sid: sidOf(card), line: has })); pad(sidOf(card), false, has);
    if (!has) return;
    pad(null, true, true);
    reps.forEach((rc, i) => { const more = i < reps.length - 1; lines.push(...cardLines(D, rc, w, { ...extra, sid: sidOf(rc), inset: true, line: more })); pad(null, true, more); if (more) pad(null, true, true); });
  };
  const gap = () => { if (lines.length) lines.push({ gap: true }); };
  if (parts.body) { const c = cards[0]; lines.push({ sid: sidOf(c), pad: true }, ...cardLines(D, c, cw, { sid: sidOf(c) }), { sid: sidOf(c), pad: true }); }
  if (parts.discussion) {
    for (const c of p.discussion || []) {
      gap();
      const card = cards.find((x) => x.c === c);
      thread(card, (c.replies || []).map((rp) => cards.find((x) => x.c === rp)), {});
    }
  }
  if (parts.commits) {
    gap();
    const rd = pullRound(p, v);
    lines.push({ panel: true }, { sid: "round", round: rd, total: p.rounds.length }, { panel: true });
    rd.list.forEach((c) => lines.push({ sid: "k" + c.sha, commit: c }));
    lines.push({ panel: true });
  }
  for (const fi of parts.files || []) {
    const f = p.files[fi];
    gap();
    lines.push({ sid: "f" + fi, file: f, fi });
    const mid = x0 + Math.floor((x1 - x0) / 2);
    if (parts.unified) {
      rows.forEach((row, i) => {
        if (row.fi !== fi || row.kind === "file" || row.kind === "gap" || row.kind === "thread") return;
        if (row.kind === "hunk") { lines.push({ hunk: row }); return; }
        lines.push({ sid: "d" + i, uni: row, fi });
        const th = p.comments[row.key];
        if (th) {
          lines.push({ blank: true });
          thread(cards.find((x) => x.c === th[0]), th.slice(1).map((c) => cards.find((x) => x.c === c)), { x0: x0 + 13, x1 });
          lines.push({ blank: true });
        }
      });
      continue;
    }
    for (const pr of diffPairs(rows, fi)) {
      if (pr.hunk) { lines.push({ hunk: pr.hunk }); continue; }
      lines.push({ sid: "d" + pr.i, pair: pr, fi });
      const key = (pr.r || pr.l).key, th = p.comments[key];
      if (th) {
        const first = cards.find((x) => x.c === th[0]);
        lines.push({ blank: true });
        thread(first, th.slice(1).map((c) => cards.find((x) => x.c === c)), { x0: mid + 1, x1 });
        lines.push({ blank: true });
      }
    }
  }
  return { lines, cards, rows };
}

function docSids(lines) { const out = []; for (const L of lines) if (L.sid != null && out[out.length - 1] !== L.sid && !out.includes(L.sid)) out.push(L.sid); return out; }
function rowOfSid(rows, sid) { return sid && sid[0] === "d" ? rows[+sid.slice(1)] : null; }
function rangeSids(sids, rows, v) {
  if (!v.anchor) return [];
  const a = sids.indexOf(v.anchor), b = sids.indexOf(v.rangeEnd || v.sel);
  if (a < 0 || b < 0) return [];
  const fi = rowOfSid(rows, v.anchor)?.fi;
  return sids.slice(Math.min(a, b), Math.max(a, b) + 1).filter((s) => s[0] === "d" && rowOfSid(rows, s).fi === fi);
}
function lineTargets(p, rows, v, sids) {
  const range = rangeSids(sids, rows, v);
  const row = rowOfSid(rows, v.sel) || rowOfSid(rows, v.anchor);
  const file = "File " + p.files[row?.fi || 0].path.split("/").pop();
  if (range.length > 1) {
    const ns = range.map((s) => lineNo(rowOfSid(rows, s)));
    return [`Lines ${ns[0]}–${ns[ns.length - 1]}`, file];
  }
  return [`Line ${lineNo(row)}`, file];
}

function drawPullHeader(b, x0, right, p, compact) {
  ticketHeader(b, x0, right, compact, { title: p.title, n: p.n, state: p.state, age: p.age, meta: [[p.source, ""], [" → ", "d"], [p.target, ""], ["   "], [GLYPH[p.ci], TONE[p.ci]], [" checks", "d"]] });
}

function drawPullLine(b, L, y, on, x0, x1, inRange) {
  const ax = x0 + 2;
  if (L.panel) { b.fill(x0, y, x1 - x0, 1, "P"); return; }
  if (L.blank) return;
  if (L.round) {
    b.fill(x0, y, x1 - x0, 1, on ? "E" : "P");
    segs(b, ax, y, x1 - ax - 2, [["‹ ", "d"], ["Round " + L.round.n, "b"], [" of " + L.total, "d"], [" ›", "d"]]);
    rsegs(b, x0, y, x1 - x0 - 2, [[`${L.round.list.length} commits · `, "d"], ["+" + L.round.add, "g"], [" "], ["−" + L.round.del, "x"], [" · " + L.round.age, "d"]]);
    return;
  }
  if (L.commit) {
    b.fill(x0, y, x1 - x0, 1, on ? "E" : "P");
    segs(b, ax, y, x1 - ax - 8, [[L.commit.sha, "d"], ["  "], [L.commit.msg, on ? "b" : ""]]);
    rsegs(b, x0, y, x1 - x0 - 2, [[L.commit.age, "d"]]);
    return;
  }
  if (L.file) {
    b.fill(x0, y, x1 - x0, 1, on ? "E" : "P");
    b.put(ax, y, L.file.path, "b", x1 - ax - 14);
    rsegs(b, x0, y, x1 - x0 - 2, [["+" + L.file.add, "g"], [" "], ["−" + L.file.del, "x"]]);
    return;
  }
  if (L.hunk) { b.put(x0 + 1, y, L.hunk.text, "d", x1 - x0 - 2); return; }
  if (L.pair) {
    const half = Math.floor((x1 - x0) / 2);
    const side = (row, x, w, which) => {
      if (!row) { b.fill(x, y, w, 1, "E"); return; }
      const bg = row.kind === "-" && which === "l" ? "D" : row.kind === "+" && which === "r" ? "I" : "";
      if (bg) b.fill(x, y, w, 1, bg);
      b.put(x, y, rpad(which === "l" ? row.o : row.n, 4), on ? "b" : "d");
      segs(b, x + 5, y, w - 6, syntaxSegs(row.text));
    };
    side(L.pair.l, x0 + 1, half - 1, "l");
    side(L.pair.r, x0 + half + 1, half - 1, "r");
    if (on && !inRange) { b.tint(x0 + 1, y, 4, 1, "E"); b.tint(x0 + half + 1, y, 4, 1, "E"); }
  }
  if (L.uni) {
    const row = L.uni, bg = row.kind === "-" ? "D" : row.kind === "+" ? "I" : "";
    if (bg) b.fill(x0, y, x1 - x0 - 1, 1, bg);
    b.put(x0 + 1, y, rpad(row.o, 4), on ? "b" : "d");
    b.put(x0 + 6, y, rpad(row.n, 4), on ? "b" : "d");
    segs(b, x0 + 13, y, x1 - x0 - 15, syntaxSegs(row.text));
    if (on && !inRange) b.tint(x0 + 1, y, 9, 1, "E");
  }
  if (inRange) b.tint(x0, y, x1 - x0 - 1, 1, "S");
}

function pullActions(card, D) {
  if (card.kind === "body") return [["React", "react"], null, ["Merge", "merge"], ["Close pull request", "close"], null, ["Edit", "edit"], ["Copy AT URI", "uri"]];
  return cardActions(card, null, D);
}
function lineActions() { return [["Comment on this line", "comment"], ["Select a range from here", "range"], null, ["Open in $EDITOR", "editor"], ["Copy a link to this line", "link"]]; }

function startLineComment(v) { v.composing = "line"; v.draft = ""; v.target = 0; v.replyTo = null; v.replyKey = null; if (v.anchor) v.rangeEnd = v.sel; }
function sendPull(p, rows, sids, v) {
  if (!v.draft) return;
  const c = { author: ME, age: "now", body: [v.draft] };
  if (v.composing === "line") {
    const range = rangeSids(sids, rows, v), targets = lineTargets(p, rows, v, sids);
    const last = rowOfSid(rows, range.length ? range[range.length - 1] : v.sel);
    if (last?.key) { c.lines = targets[v.target || 0].replace(/^L/, "l").replace(/^F/, "f"); (p.comments[last.key] = p.comments[last.key] || []).push(c); }
  } else if (v.replyKey) p.comments[v.replyKey].push(c);
  else if (v.replyTo) (v.replyTo.replies = v.replyTo.replies || []).push(c);
  else (p.discussion = p.discussion || []).push(c);
  v.anchor = null; v.rangeEnd = null;
}

function pullKey(layout) {
  return (k, v, ctx) => {
    const p = pullOf(ctx.D, v), model = layout.model(ctx.D, v, p, 0, 100), { lines, cards, rows } = model, sids = docSids(lines);
    if (!sids.includes(v.sel)) v.sel = sids[0];
    const idx = sids.indexOf(v.sel), cur = v.sel;
    const card = cur && cur[0] === "c" ? cards[+cur.slice(1)] : null;
    if (v.composing) {
      if (typeaheadKey(k, v, typeahead(v, ctx.D, pullAuthors(p)))) return true;
      if (k === "Esc") { v.composing = false; v.rangeEnd = null; return true; }
      if (k === "Tab" && v.composing === "line") { v.target = ((v.target || 0) + 1) % lineTargets(p, rows, v, sids).length; return true; }
      if (k === "Enter") { sendPull(p, rows, sids, v); v.composing = false; v.draft = ""; return true; }
      return composeKey(k, v);
    }
    if (layout.key && layout.key(k, v, ctx, p, model)) return true;
    const move = (d) => { v.sel = sids[clamp(idx + d, 0, sids.length - 1)]; };
    if (k === "j" || k === "Down") { move(1); return true; }
    if (k === "k" || k === "Up") { move(-1); return true; }
    if (k === "C-d") { move(12); return true; }
    if (k === "C-u") { move(-12); return true; }
    if (k === "g" || k === "Home") { v.sel = sids[0]; return true; }
    if (k === "G" || k === "End") { v.sel = sids[sids.length - 1]; return true; }
    if ((k === "h" || k === "l") && cur === "round") {
      const ns = p.rounds.map((x) => x.n), i = ns.indexOf(pullRound(p, v).n);
      v.round = ns[clamp(i + (k === "l" ? 1 : -1), 0, ns.length - 1)];
      return true;
    }
    if (k === "]" || k === "[") {
      const files = sids.filter((s) => s[0] === "f"), here = files.filter((s) => sids.indexOf(s) <= idx).length - 1;
      const next = files[clamp(here + (k === "]" ? 1 : -1), 0, files.length - 1)];
      if (next) v.sel = next;
      return true;
    }
    if (k === "S-Enter" && cur[0] === "d") {
      if (!v.anchor) { v.anchor = cur; return true; }
      startLineComment(v);
      return true;
    }
    if (k === "Esc" && v.anchor) { v.anchor = null; return true; }
    if (k === "c") { if (cur[0] === "d") startLineComment(v); else { v.composing = "discussion"; v.draft = ""; v.replyTo = null; v.replyKey = null; } return true; }
    if (k === "r" && card && card.kind !== "body") { v.composing = "discussion"; v.draft = ""; if (card.key) { v.replyKey = card.key; v.replyTo = null; } else { v.replyTo = card.parent || card.c; v.replyKey = null; } return true; }
    if (k === "m") { ctx.toast(`Asks before merging #${p.n} into ${p.target}`); return true; }
    if (k === "e") { const row = rowOfSid(rows, cur); ctx.toast(`Opened ${p.files[row?.fi || 0].path}${row ? ":" + lineNo(row) : ""} in ${REPO.editor}`); return true; }
    if (k === "Enter") {
      if (card) {
        const title = card.kind === "body" ? `Pull #${p.n}` : `${card.kind === "reply" ? "Reply" : "Comment"} by ${card.who}`;
        ctx.openMenu(title, pullActions(card, ctx.D).map((a) => a && { label: a[0], run: () => {
          if (a[1] === "react") ctx.openMenu(`React to ${card.kind === "body" ? "pull #" + p.n : card.who + "'s " + card.kind}`, REACTION_KINDS.map((e) => ({ label: `${e}  ${REACTION_NAMES[e]}`, run: () => react(card, e) })));
          else if (a[1] === "refs") ctx.openMenu(`References in ${card.who}'s ${card.kind}`, cardRefs(ctx.D, card).map((x) => ({ label: `#${x.n}  ${x.x.title}`, hint: x.pull ? "Go to pull request" : "Go to issue", run: () => ctx.push(x.pull ? "pull" : "issue", { n: x.n }) })));
          else if (a[1] === "reply") { v.composing = "discussion"; v.draft = ""; if (card.key) { v.replyKey = card.key; v.replyTo = null; } else { v.replyTo = card.parent || card.c; v.replyKey = null; } }
          else if (a[1] === "merge") ctx.toast(`Asks before merging #${p.n} into ${p.target}`);
          else if (a[1] === "close") p.state = "closed";
          else ctx.toast({ edit: `Opened it in ${REPO.editor}`, uri: "Copied the AT URI", report: "Opens the report form", delete: "Asks before deleting" }[a[1]] || "Opens the form");
        } }));
        return true;
      }
      if (cur[0] === "d") {
        const row = rowOfSid(rows, cur);
        ctx.openMenu(`Line ${lineNo(row)} of ${p.files[row.fi].path.split("/").pop()}`, lineActions().map((a) => a && { label: a[0], run: () => {
          if (a[1] === "comment") startLineComment(v);
          else if (a[1] === "range") v.anchor = cur;
          else if (a[1] === "editor") ctx.toast(`Opened ${p.files[row.fi].path}:${lineNo(row)} in ${REPO.editor}`);
          else ctx.toast("Copied a link to this line");
        } }));
        return true;
      }
      if (cur[0] === "k") { ctx.toast(`Shows only the changes in ${cur.slice(1)}`); return true; }
      return true;
    }
    return false;
  };
}

function drawPullComposer(b, r, v, ctx, p, rows, sids) {
  if (!v.composing) return;
  if (v.composing === "line") {
    commentBox(b, r.x, r.y + r.h - 4, r.w, v, lineTargets(p, rows, v, sids));
    drawTypeahead(b, r.x + 3, r.y + r.h - 4, r.w, v, typeahead(v, ctx.D, pullAuthors(p)));
  } else {
    prompt(b, r.x, r.y + r.h - 3, r.w, 3, v.draft);
    drawTypeahead(b, r.x + 3, r.y + r.h - 3, r.w, v, typeahead(v, ctx.D, pullAuthors(p)));
  }
}

function drawPullDoc(b, r, v, ctx, p, model, x0, x1, tops, header) {
  const { lines, rows } = model, sids = docSids(lines);
  if (!sids.includes(v.sel)) v.sel = sids[0];
  const below = v.composing === "line" ? 5 : v.composing ? 4 : 0;
  const { top, ph, compact } = docPlace(lines, v, r, below, tops);
  if (header) drawPullHeader(b, r.x, r.x + r.w, p, compact);
  const range = new Set(rangeSids(sids, rows, v));
  drawDoc(b, lines, v, x0, x1, top, ph, (L, y, on) => drawPullLine(b, L, y, on, x0, x1, range.has(L.sid)));
  return { sids, top, ph, compact };
}

function pullContext(v, ctx) { const p = pullOf(ctx.D, v); return v.anchor && !v.composing ? "shift+enter ends the range · esc cancels" : `round ${pullRound(p, v).n} of ${p.round} · ${pullCards(p).length - 1} comments`; }
const PULL_ACTIONS = () => [["enter", "Actions for the selected line or comment", null], ["shift+enter", "Select a range of lines", null], ["c", "Comment", null], ["r", "Reply", null], ["m", "Merge", null], ["] [", "Next or previous file", null], ["e", "Open this line in $EDITOR", null]];

function pullMode(D, v) { return v.mode || (settingRows(D).find((it) => it.key === "pullLayout")?.value === "Tabs" ? "tabs" : "page"); }
const PULL_ONE = {
  model: (D, v, p, x0, x1) => pullDoc(D, p, v, x0, x1, { body: true, discussion: true, commits: true, files: p.files.map((_, i) => i) }),
  draw(b, r, v, ctx, p) {
    const model = PULL_ONE.model(ctx.D, v, p, r.x, r.x + r.w);
    const { sids } = drawPullDoc(b, r, v, ctx, p, model, r.x, r.x + r.w, [5, 4], true);
    drawPullComposer(b, r, v, ctx, p, model.rows, sids);
  },
};
function tabRow(b, x, y, tabs, active, target, pick) {
  let cx = x;
  tabs.forEach(([name, count], i) => {
    const on = i === active;
    if (on) for (let j = -1; j <= 1; j++) b.put(cx, y + j, "┃", "f");
    target(cx + 2, y, () => pick(i));
    const w = segs(b, cx + 2, y, 40, [[name, on ? "b" : "d"], [" " + count, on ? "" : "d"]]);
    cx += w + 6;
  });
}
const PULL_TABBED = {
  model(D, v, p, x0, x1) {
    const t = v.tab || 0;
    return pullDoc(D, p, v, x0, x1, t === 0 ? { body: true, discussion: true } : t === 1 ? { commits: true } : { files: p.files.map((_, i) => i) });
  },
  key(k, v) {
    if (k === "Tab" || k === "S-Tab") { v.tab = ((v.tab || 0) + (k === "Tab" ? 1 : PULL_TABS.length - 1)) % PULL_TABS.length; v.sel = null; v.scroll = 0; return true; }
    return false;
  },
  draw(b, r, v, ctx, p, target) {
    const area = { ...r, y: 9, h: r.y + r.h - 9 };
    const model = PULL_TABBED.model(ctx.D, v, p, r.x, r.x + r.w);
    drawPullHeader(b, r.x, r.x + r.w, p, false);
    const counts = [(p.discussion || []).length, pullRound(p, v).list.length, p.files.length];
    tabRow(b, r.x + 1, 6, PULL_TABS.map((t, i) => [t, counts[i]]), v.tab || 0, target, (i) => { v.tab = i; v.sel = null; v.scroll = 0; });
    const { sids } = drawPullDoc(b, area, v, ctx, p, model, r.x, r.x + r.w, [9, null], false);
    drawPullComposer(b, r, v, ctx, p, model.rows, sids);
  },
};
const PULL_MODES = { page: PULL_ONE, tabs: PULL_TABBED };
const pullModeKey = (k, v, ctx) => {
  const layout = PULL_MODES[pullMode(ctx.D, v)];
  return pullKey(layout)(k, v, ctx);
};
SCREENS.pull = {
  title: (v, ctx) => "Pull #" + pullOf(ctx.D, v).n,
  summary: () => null,
  context: pullContext,
  actions: (v, ctx) => [...(pullMode(ctx.D, v) === "tabs" ? [["tab", "Next tab", null]] : []), ...PULL_ACTIONS()],
  key: pullModeKey,
  draw(b, r, v, ctx, target) { PULL_MODES[pullMode(ctx.D, v)].draw(b, r, v, ctx, pullOf(ctx.D, v), target); },
};

function fileTree(files) {
  const out = [], seen = new Set();
  files.forEach((f, fi) => {
    const parts = f.path.split("/");
    parts.slice(0, -1).forEach((d, depth) => { const key = parts.slice(0, depth + 1).join("/"); if (!seen.has(key)) { seen.add(key); out.push({ dir: d + "/", depth }); } });
    out.push({ fi, name: parts[parts.length - 1], depth: parts.length - 1, f });
  });
  return out;
}
function paneItems(p, v) {
  const rd = pullRound(p, v), items = [{ id: "overview", label: "Overview" }, { gap: true }, { id: "round", round: rd }];
  rd.list.forEach((c) => items.push({ id: "k" + c.sha, commit: c }));
  items.push({ gap: true }, { head: "Files " + p.files.length });
  fileTree(p.files).forEach((t) => items.push(t.dir ? { dirRow: t } : { id: "f" + t.fi, fileRow: t }));
  return items;
}
const PULL_PANES = {
  model(D, v, p, x0, x1) {
    const pick = v.pick || "overview";
    return pullDoc(D, p, v, x0, x1, pick === "overview" ? { body: true, discussion: true } : pick[0] === "f" ? { files: [+pick.slice(1)], unified: true } : { files: p.files.map((_, i) => i), unified: true });
  },
  key(k, v, ctx, p) {
    if (k === "Tab" || (v.pane !== 1 && (k === "l" || k === "Right")) || (v.pane === 1 && (k === "h" || k === "Left") && v.sel !== "round")) { v.pane = v.pane === 1 ? 0 : 1; return true; }
    if (v.pane === 1) return false;
    const ids = paneItems(p, v).filter((x) => x.id).map((x) => x.id);
    let i = ids.indexOf(v.lsel || v.pick || "overview");
    if (k === "j" || k === "Down") i = clamp(i + 1, 0, ids.length - 1);
    else if (k === "k" || k === "Up") i = clamp(i - 1, 0, ids.length - 1);
    else if ((k === "h" || k === "l" || k === "Left" || k === "Right") && ids[i] === "round") { const ns = p.rounds.map((x) => x.n), ri = ns.indexOf(pullRound(p, v).n); v.round = ns[clamp(ri + (k === "l" || k === "Right" ? 1 : -1), 0, ns.length - 1)]; return true; }
    else if (k === "Enter") { v.pane = 1; return true; }
    else return false;
    v.pick = ids[i] === "round" ? v.pick : ids[i];
    v.lsel = ids[i];
    v.sel = null; v.scroll = 0;
    return true;
  },
};
SCREENS["pull-panes"] = {
  title: (v, ctx) => "Pull #" + pullOf(ctx.D, v).n,
  summary: () => null,
  context: pullContext,
  actions: () => [["tab", "Move between the panes", null], ...PULL_ACTIONS()],
  key: pullKey(PULL_PANES),
  draw(b, r, v, ctx) {
    const lw = 30, p = pullOf(ctx.D, v);
    const right = { x: r.x + lw + 1, y: 5, w: r.w - lw - 1, h: r.y + r.h - 5 };
    drawPullHeader(b, r.x, r.x + r.w, p, false);
    b.fill(r.x, 5, lw, r.y + r.h - 5, "P");
    const lsel = v.lsel || v.pick || "overview";
    let y = 6;
    for (const it of paneItems(p, v)) {
      if (y >= r.y + r.h - 1) break;
      const on = it.id && it.id === lsel, picked = it.id && it.id === (v.pick || "overview");
      if (on && v.pane !== 1) b.fill(r.x, y, lw, 1, "E");
      if (it.gap) { y++; continue; }
      if (it.head) b.put(r.x + 2, y, it.head, "d");
      else if (it.label) b.put(r.x + 2, y, it.label, picked ? "b" : "");
      else if (it.round) segs(b, r.x + 2, y, lw - 4, [["‹ ", "d"], ["Round " + it.round.n, "b"], [" of " + p.round, "d"], [" ›", "d"]]);
      else if (it.commit) segs(b, r.x + 2, y, lw - 4, [[it.commit.sha, "d"], [" "], [it.commit.msg, picked ? "b" : ""]]);
      else if (it.dirRow) b.put(r.x + 2 + it.dirRow.depth * 2, y, it.dirRow.dir, "d", lw - 4 - it.dirRow.depth * 2);
      else if (it.fileRow) { const t = it.fileRow; b.put(r.x + 2 + t.depth * 2, y, t.name, picked ? "b" : "", lw - 12 - t.depth * 2); rsegs(b, r.x, y, lw - 2, [["+" + t.f.add, "g"], [" "], ["−" + t.f.del, "x"]]); }
      y++;
    }
    const model = PULL_PANES.model(ctx.D, v, p, right.x, right.x + right.w);
    const { sids } = drawPullDoc(b, right, v, ctx, p, model, right.x, right.x + right.w, [5, null], false);
    drawPullComposer(b, r, v, ctx, p, model.rows, sids);
  },
};
