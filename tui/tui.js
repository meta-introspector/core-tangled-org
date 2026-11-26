const GLYPH = { success: "✓", failed: "✗", running: "●", pending: "○", blocked: "◇", cancelled: "–" };
const TONE = { success: "g", failed: "x", running: "y", pending: "d", blocked: "y", cancelled: "d" };
const BLOCK_FILL = {"▏": ["right", 12.5], "▎": ["right", 25], "▍": ["right", 37.5], "▌": ["right", 50], "▋": ["right", 62.5], "▊": ["right", 75], "▉": ["right", 87.5], "▁": ["top", 12.5], "▂": ["top", 25], "▃": ["top", 37.5], "▄": ["top", 50], "▅": ["top", 62.5], "▆": ["top", 75], "▇": ["top", 87.5], "█": ["right", 100], "▕": ["left", 12.5], "▐": ["left", 50], "▔": ["bottom", 12.5], "▀": ["bottom", 50]};
const STATE_GLYPH = { open: "○", closed: "●", completed: "✓", merged: "⇥" };
const STATE_TONE = { open: "g", closed: "d", completed: "a", merged: "a" };
const BG = /[PESIDJRKL]/;
const WIDE = /\p{Emoji_Presentation}|\uFE0F/u;
const JUMP_KEYS = "1234567890qwertyuiopasdfghjklzxcvbnm".split("");

class Buf {
  constructor(w, h) { this.w = w; this.h = h; this.c = Array.from({ length: h }, () => Array(w).fill(" ")); this.s = Array.from({ length: h }, () => Array(w).fill("")); this.imgs = []; }
  avatar(x, y, who, w = 2, h = 1) {
    if (x < 0 || y < 0 || x + w > this.w || y + h > this.h) return;
    for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) this.c[y + j][x + i] = " ";
    this.imgs = this.imgs.filter((m) => !(m.x < x + w && x < m.x + m.w && m.y < y + h && y < m.y + m.h));
    this.imgs.push({ x, y, w, h, who });
  }
  erase(x, y, w, h) { if (this.imgs.length) this.imgs = this.imgs.filter((m) => !(m.x < x + w && x < m.x + m.w && m.y < y + h && y < m.y + m.h)); }
  put(x, y, str, st = "", max) {
    if (y < 0 || y >= this.h) return 0;
    const a = String(str).replace(/\t/g, "  ").match(/\p{Extended_Pictographic}\uFE0F?|./gsu) || [];
    const lim = max == null ? a.length : Math.max(0, Math.min(a.length, max));
    const own = BG.test(st);
    this.erase(x, y, lim, 1);
    let xx = x;
    for (let i = 0; i < lim; i++) {
      const cells = WIDE.test(a[i]) ? [a[i], ""] : [a[i]];
      for (const ch of cells) { if (xx >= 0 && xx < this.w) { this.c[y][xx] = ch; this.s[y][xx] = own ? st : st + this.s[y][xx].replace(/[^PESIDJRKL]/g, ""); } xx++; }
    }
    return xx - x;
  }
  fill(x, y, w, h, st = "") { this.erase(x, y, w, h); for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const xx = x + i, yy = y + j; if (xx >= 0 && yy >= 0 && xx < this.w && yy < this.h) { this.c[yy][xx] = " "; this.s[yy][xx] = st; } } }
  tint(x, y, w, h, bg) { for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const xx = x + i, yy = y + j; if (xx >= 0 && yy >= 0 && xx < this.w && yy < this.h) this.s[yy][xx] = this.s[yy][xx].replace(/[PESIDJRKL]/g, "") + bg; } }
  scrollbar(x, y, h, total, top, vis) {
    if (total <= vis || h < 2) return;
    const size = Math.max(1, Math.round((h * vis) / total)), pos = Math.round(((h - size) * clamp(top, 0, total - vis)) / (total - vis));
    for (let j = 0; j < h; j++) this.put(x, y + j, j >= pos && j < pos + size ? "┃" : "│", j >= pos && j < pos + size ? "d" : "l");
  }
  html() {
    const esc = (ch) => (ch === "<" ? "&lt;" : ch === ">" ? "&gt;" : ch === "&" ? "&amp;" : ch);
    const out = [];
    for (let y = 0; y < this.h; y++) {
      let row = "", cur = "", buf = "";
      const flush = () => { if (buf) row += cur ? `<span class="${[...cur].map((c) => "s" + c).join(" ")}">${buf}</span>` : buf; buf = ""; };
      for (let x = 0; x < this.w; x++) {
        const st = this.s[y][x];
        const m = this.imgs.find((m) => m.x === x && m.y === y);
        if (m) { flush(); cur = ""; row += `<span class="av${[...st].map((c) => " s" + c).join("")}">${" ".repeat(m.w)}${avatarSvg(m.who, m.h)}</span>`; x += m.w - 1; continue; }
        if (st !== cur) { flush(); cur = st; }
        const ch = this.c[y][x];
        const blk = BLOCK_FILL[ch];
        buf += blk ? `<i class="blk" style="--to:${blk[0]};--f:${blk[1]}%"></i>` : WIDE.test(ch) ? `<i class="w">${ch}</i>` : ch.charCodeAt(0) > 126 ? `<i>${ch}</i>` : esc(ch);
      }
      flush();
      out.push(row);
    }
    return out.join("\n");
  }
}

function avatarSvg(who, rows) {
  let h = 2166136261;
  for (const ch of who) h = Math.imul(h ^ ch.charCodeAt(0), 16777619) >>> 0;
  let cells = "";
  for (let y = 0; y < 5; y++) for (let x = 0; x < 3; x++) if ((h >>> (y * 3 + x)) & 1) { cells += `<rect x="${x + 1}" y="${y + 1}" width="1" height="1"/>`; if (x < 2) cells += `<rect x="${5 - x}" y="${y + 1}" width="1" height="1"/>`; }
  return `<svg viewBox="0 0 7 7" style="--r:${rows}"><circle cx="3.5" cy="3.5" r="3.5" class="av-bg"/><g class="av-fg">${cells}</g></svg>`;
}

const pad = (s, n) => { s = String(s); if (n <= 0) return ""; return s.length > n ? s.slice(0, Math.max(0, n - 1)) + "…" : s + " ".repeat(n - s.length); };
const rpad = (s, n) => { s = String(s); return s.length > n ? s.slice(0, n) : " ".repeat(n - s.length) + s; };
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
function wrap(text, w) {
  const out = [];
  for (const para of [].concat(text)) {
    if (para === "") { out.push(""); continue; }
    let line = "";
    for (const word of para.split(" ")) {
      if (line && (line + " " + word).length > w) { out.push(line); line = word; }
      else line = line ? line + " " + word : word;
    }
    out.push(line);
  }
  return out;
}
function segs(b, x, y, w, parts) {
  let cx = x;
  for (const [t, st] of parts) {
    if (cx >= x + w) break;
    const s = String(t), room = x + w - cx;
    cx += s.length > room ? b.put(cx, y, s.slice(0, Math.max(0, room - 1)) + "…", st || "") : b.put(cx, y, s, st || "");
  }
  return cx - x;
}
function fitPath(path, root, room) {
  if (path.length <= room) return path;
  const parts = root.split("/");
  const short = parts.slice(0, -1).map((p) => (p === "~" ? p : [...p][0])).concat(parts.slice(-1)).join("/") + path.slice(root.length);
  return short.length <= room ? short : "";
}
function segsWidth(parts) { return parts.reduce((a, [t]) => a + String(t).length, 0); }
function rsegs(b, x, y, w, parts) { const len = segsWidth(parts); return segs(b, x + w - len, y, len, parts); }
const TAB_STYLES = {
  side: { bar: "left", bg: ["E", ""], gap: 0 },
  page: { bar: "left", bg: ["", ""], gap: 2 },
  filter: { bar: "bottom", bg: ["E", "P"], gap: 0 },
};
function tab(b, x, y, w, label, on, style) {
  const fill = style.bg[on ? 0 : 1];
  if (fill) b.fill(x, y - 1, w, 3, fill);
  if (on && style.bar === "left") for (let j = -1; j <= 1; j++) b.put(x, y + j, "▎", "f");
  if (on && style.bar === "bottom") b.put(x, y + 1, "▁".repeat(w), "f");
  segs(b, x + 2, y, w - 4, label);
}
function tabStripWidth(n, active, style, labelOf) {
  let w = -style.gap;
  for (let i = 0; i < n; i++) w += segsWidth(labelOf(i, i === active)) + 4 + style.gap;
  return w;
}
function tabStrip(b, x, y, n, active, style, labelOf, target, pick) {
  let cx = x;
  for (let i = 0; i < n; i++) {
    const on = i === active, label = labelOf(i, on), w = segsWidth(label) + 4;
    tab(b, cx, y, w, label, on, style);
    target(cx, y, () => pick(i));
    cx += w + style.gap;
  }
}
function fuzzy(text, q) {
  if (!q) return { score: 0, hits: [] };
  const t = text.toLowerCase(), hits = [];
  let i = 0, score = 0, last = -2;
  for (const ch of q.toLowerCase()) {
    const j = t.indexOf(ch, i);
    if (j < 0) return null;
    score += j === last + 1 ? 3 : 1;
    if (j === 0 || "/-_. ".includes(t[j - 1])) score += 2;
    hits.push(j); last = j; i = j + 1;
  }
  return { score: score - text.length / 100, hits };
}
function tuiKeyName(e) {
  const k = e.key;
  if (["Shift", "Control", "Alt", "Meta", "CapsLock"].includes(k)) return null;
  if (e.altKey) return null;
  const map = { ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", Escape: "Esc", " ": "Space" };
  let n = map[k] || k;
  if (n === "Tab" && e.shiftKey) return "S-Tab";
  if (n === "Enter" && e.shiftKey) return "S-Enter";
  if (e.ctrlKey || e.metaKey) return n.length === 1 ? "C-" + n.toLowerCase() : "C-" + n;
  return n;
}

const SECTIONS = [
  { id: "issues", name: "Issues", key: "1" },
  { id: "pulls", name: "Pulls", key: "2" },
  { id: "pipelines", name: "Pipelines", key: "3" },
  { id: "notifications", name: "Notifications", key: "4" },
];
const SECTION_OF = { issues: "issues", issue: "issues", pulls: "pulls", pull: "pulls", pipelines: "pipelines", log: "pipelines", notifications: "notifications", settings: null };

function createApp(opts) {
  const D = seedData();
  const W = opts.W || 120, H = opts.H || 36;
  const S = { stack: [view(opts.screen, opts.view)], ov: null, jump: false, targets: [], toast: null, toastUntil: 0, frame: 0 };

  function view(id, extra) { return Object.assign({ id, sel: 0, top: 0, tab: 0, q: "", filtering: false, scroll: 0, cursor: 0 }, extra); }
  function cur() { return S.stack[S.stack.length - 1]; }
  function push(id, extra) { S.stack.push(view(id, extra)); }
  function goSection(id) { S.stack = [view(id)]; }
  function toast(t) { S.toast = t; S.toastUntil = Date.now() + 2600; }
  const ctx = { D, toast, push, goSection, W, H, cur, openFiles, openPalette, openMenu };

  function openPalette() { S.ov = { type: "palette", q: "", sel: 0 }; }
  function openMenu(title, items) { S.ov = { type: "menu", title, items, q: "", sel: 0 }; }
  function openFiles() { S.ov = { type: "files", q: "", sel: 0 }; }

  function paletteItems() {
    const v = cur(), scr = SCREENS[v.id];
    const items = [];
    for (const a of (scr.actions ? scr.actions(v, ctx) : [])) items.push({ group: "This screen", label: a[1], hint: a[0], run: a[2] });
    for (const s of SECTIONS) items.push({ group: "Go to", label: s.name, hint: s.key, run: () => goSection(s.id) });
    items.push({ group: "Go to", label: "Settings", hint: ",", run: () => goSection("settings") });
    items.push({ group: "Repository", label: "Open a file in $EDITOR…", hint: "ctrl+t", run: openFiles });
    items.push({ group: "Repository", label: "New issue", hint: "", run: () => toast("Opens the new issue form") });
    items.push({ group: "Repository", label: "New pull request from " + REPO.branch, hint: "", run: () => toast("Opens the new pull request form") });
    items.push({ group: "Repository", label: "Switch repository…", hint: "", run: () => toast("Lists your repositories and the ones you starred") });
    items.push({ group: "Interface", label: "Jump to a pane or tab", hint: "ctrl+o", run: () => { S.jump = true; } });
    items.push({ group: "Interface", label: "Show keys for this screen", hint: "?", run: () => { S.ov = { type: "keys" }; } });
    items.push({ group: "Interface", label: "Quit", hint: "ctrl+c", run: () => toast("Quits the client") });
    return items.filter((it, i) => items.findIndex((o) => o.label === it.label) === i);
  }
  function filteredPalette(q) {
    const items = paletteItems();
    if (!q) return items;
    return items.map((it) => ({ it, m: fuzzy(it.label + " " + it.group, q) })).filter((x) => x.m).sort((a, b) => b.m.score - a.m.score).map((x) => x.it);
  }
  function filteredMenu(o) {
    const items = o.items.filter(Boolean);
    if (!o.q) return items;
    return items.map((it) => ({ it, m: fuzzy(it.label, o.q) })).filter((x) => x.m).sort((a, b) => b.m.score - a.m.score).map((x) => x.it);
  }
  function filteredFiles(q) {
    const changed = new Set(D.PULLS[0].files.map((f) => f.path));
    return D.FILES.map((f) => ({ f, m: fuzzy(f, q), changed: changed.has(f) })).filter((x) => x.m).sort((a, b) => (q ? b.m.score - a.m.score : (b.changed - a.changed) || a.f.localeCompare(b.f)));
  }

  function handleOverlay(k) {
    const o = S.ov;
    if (k === "Esc") { S.ov = null; return true; }
    if (o.type === "keys") { if (k === "?" || k === "q") S.ov = null; return true; }
    const list = o.type === "palette" ? filteredPalette(o.q) : o.type === "menu" ? filteredMenu(o) : filteredFiles(o.q);
    if (k === "Down" || k === "C-n" || k === "C-j") { o.sel = clamp(o.sel + 1, 0, list.length - 1); return true; }
    if (k === "Up" || k === "C-p" && o.type !== "palette" || k === "C-k") { o.sel = clamp(o.sel - 1, 0, list.length - 1); return true; }
    if (k === "C-p" && o.type === "palette") { S.ov = null; return true; }
    if (o.type === "menu" && /^[1-9]$/.test(k)) { const it = o.items.find((x) => x && x.key === k); if (it) { S.ov = null; it.run(); return true; } }
    if (k === "PageDown" || k === "PageUp") { o.sel = clamp(o.sel + (k === "PageDown" ? 10 : -10), 0, list.length - 1); return true; }
    if (k === "Home" || k === "End") { o.sel = k === "Home" ? 0 : Math.max(0, list.length - 1); return true; }
    if (k === "Enter") {
      const it = list[o.sel];
      S.ov = null;
      if (!it) return true;
      if (o.type === "palette" || o.type === "menu") it.run();
      else toast(`Opened ${it.f} in ${REPO.editor}`);
      return true;
    }
    if (k === "Backspace") { o.q = o.q.slice(0, -1); o.sel = 0; return true; }
    if (k === "C-u") { o.q = ""; o.sel = 0; return true; }
    if (k.length === 1) { o.q += k; o.sel = 0; return true; }
    if (k === "Space") { o.q += " "; o.sel = 0; return true; }
    return true;
  }

  function handle(k) {
    if (S.jump) {
      S.jump = false;
      const t = S.targets.find((t) => t.label === k);
      if (t) t.run();
      return true;
    }
    if (S.ov) return handleOverlay(k);
    const v = cur(), scr = SCREENS[v.id];
    if (v.filtering) {
      if (k === "Esc") { v.filtering = false; v.q = ""; return true; }
      if (k === "Enter") { v.filtering = false; return true; }
      if (k === "Backspace") { v.q = v.q.slice(0, -1); v.sel = 0; v.moved = false; return true; }
      if (k.length === 1) { v.q += k; v.sel = 0; v.moved = false; return true; }
      if (k === "Space") { v.q += " "; return true; }
    }
    if (k === "C-p") { openPalette(); return true; }
    if (k === "C-o") { S.jump = true; return true; }
    if (k === "C-t") { openFiles(); return true; }
    if (k === "?") { S.ov = { type: "keys" }; return true; }
    if (scr.key && scr.key(k, v, ctx)) return true;
    const sec = SECTIONS.find((s) => s.key === k);
    if (sec) { goSection(sec.id); return true; }
    if (k === ",") { goSection("settings"); return true; }
    if (k === "Esc" || k === "q") { if (v.q) { v.q = ""; return true; } if (S.stack.length > 1) { S.stack.pop(); return true; } return false; }
    return false;
  }

  function target(x, y, run) { S.targets.push({ x, y, run }); }

  function chrome(b, v) {
    const section = SECTION_OF[v.id];
    const unread = D.NOTIFS.filter((n) => n.unread).length;
    const ctxText = SCREENS[v.id].context ? SCREENS[v.id].context(v, ctx) : "";
    const rw = 22;
    b.fill(0, 0, rw, H, "P");
    let y = 1;
    for (const s of [...SECTIONS, { id: "settings", name: "Settings" }]) {
      const on = s.id === section || (s.id === "settings" && v.id === "settings");
      if (s.id === "settings") y = H - 2;
      tab(b, 0, y, rw, [[s.name, on ? "b" : "d"], [s.id === "notifications" && unread ? " " + unread : "", "a"]], on, TAB_STYLES.side);
      target(0, y, () => goSection(s.id));
      y += 3;
    }
    const x0 = rw + 3, scr = SCREENS[v.id];
    const top = scr.summary ? scr.summary(v, ctx) : [[scr.title(v, ctx), "b"]];
    if (top) segs(b, x0, 1, W - x0 - 2, top);
    repoFooter(b, x0, (scr.summary && top) || ctxText === REPO.path ? "" : ctxText);
    return { x: rw + 1, y: 4, w: W - rw - 1, h: H - 7, head: 1 };
  }
  function footer(b, x, text) {
    if (S.jump) { b.put(x, H - 2, "Press a key to jump", "a"); rsegs(b, x, H - 2, W - x - 2, [["esc", ""], [" cancels", "d"]]); return; }
    if (text) b.put(x, H - 2, text, "d", W - x - 20);
    rsegs(b, x, H - 2, W - x - 2, [["ctrl+p", ""], [" commands", "d"]]);
  }

  function repoFooter(b, x, extra) {
    if (S.jump) { footer(b, x, ""); return; }
    const room = W - x - 2 - 17;
    const repo = [[REPO.id, ""], [" on " + REPO.branch, "d"]];
    const repoLen = REPO.id.length + 4 + REPO.branch.length;
    const path = extra || fitPath(REPO.path, REPO.root, room - repoLen - 3);
    segs(b, x, H - 2, room, path ? [...repo, [" · " + path, "d"]] : repo);
    rsegs(b, x, H - 2, W - x - 2, [["ctrl+p", ""], [" commands", "d"]]);
  }

  function dialog(b, w, h, title) {
    const x = Math.floor((W - w) / 2), y = Math.max(1, Math.floor(H / 4) - 1);
    b.fill(x, y, w, h, "P");
    b.put(x + 3, y + 1, title, "b");
    b.put(x + w - 6, y + 1, "esc", "d");
    return { x: x + 3, y: y + 3, w: w - 6, h: h - 4, bx: x, by: y };
  }
  function drawPalette(b, o) {
    const r = dialog(b, 64, Math.min(24, H - 6), "Commands");
    b.put(r.x, r.y - 1, o.q ? o.q + "▏" : "Search", o.q ? "a" : "d", r.w);
    const items = filteredPalette(o.q);
    o.sel = clamp(o.sel, 0, Math.max(0, items.length - 1));
    const rows = [];
    let last = null;
    items.forEach((it, i) => { if (!o.q && it.group !== last) { if (last !== null) rows.push(null); rows.push({ head: it.group }); last = it.group; } rows.push({ it, i }); });
    const lh = r.h - 1;
    const selRow = rows.findIndex((x) => x && x.i === o.sel);
    const top = clamp(selRow - lh + 2, 0, Math.max(0, rows.length - lh));
    for (let j = 0; j < lh && top + j < rows.length; j++) {
      const row = rows[top + j], y = r.y + 1 + j;
      if (!row) continue;
      if (row.head) { if (j < lh - 1) b.put(r.x, y, row.head, "ab"); continue; }
      if (row.i === o.sel) b.fill(r.x - 1, y, r.w + 2, 1, "S");
      b.put(r.x, y, row.it.label, row.i === o.sel ? "b" : "", r.w - 12);
      rsegs(b, r.x, y, r.w, [[o.q ? row.it.group + (row.it.hint ? " · " + row.it.hint : "") : row.it.hint, "d"]]);
    }
    b.scrollbar(r.x + r.w + 1, r.y + 1, lh, rows.length, top, lh);
    if (!items.length) b.put(r.x, r.y + 1, "No command matches.", "d");
  }
  function drawFiles(b, o) {
    const r = dialog(b, 72, Math.min(22, H - 6), "Open a file");
    b.put(r.x, r.y - 1, o.q ? o.q + "▏" : "Type part of a path", o.q ? "a" : "d", r.w);
    const items = filteredFiles(o.q);
    o.sel = clamp(o.sel, 0, Math.max(0, items.length - 1));
    const lh = r.h - 3;
    const top = clamp(o.sel - lh + 1, 0, Math.max(0, items.length - lh));
    for (let j = 0; j < lh && top + j < items.length; j++) {
      const it = items[top + j], y = r.y + 1 + j, on = top + j === o.sel;
      if (on) b.fill(r.x - 1, y, r.w + 2, 1, "S");
      b.put(r.x, y, it.f, on ? "b" : "", r.w - 12);
      for (const h of it.m.hits) b.put(r.x + h, y, it.f[h], "ab");
      if (it.changed) rsegs(b, r.x, y, r.w, [["changed in #341", "y"]]);
    }
    b.scrollbar(r.x + r.w + 1, r.y + 1, lh, items.length, top, lh);
    if (!items.length) b.put(r.x, r.y + 1, "No file matches.", "d");
    segs(b, r.x, r.y + r.h - 1, r.w, [["enter", ""], [` opens in ${REPO.editor}`, "d"], ["   ctrl+enter", ""], [" opens at the changed line", "d"]]);
  }
  function drawMenu(b, o) {
    const items = filteredMenu(o);
    o.sel = clamp(o.sel, 0, Math.max(0, items.length - 1));
    const rows = o.q ? items : o.items;
    const r = dialog(b, 64, Math.min(rows.length + 5, H - 6), o.title);
    b.put(r.x, r.y - 1, o.q ? o.q + "▏" : "Search", o.q ? "a" : "d", r.w);
    const lh = r.h - 1, selRow = rows.indexOf(items[o.sel]);
    const top = clamp(selRow - lh + 1, 0, Math.max(0, rows.length - lh));
    for (let j = 0; j < lh && top + j < rows.length; j++) {
      const it = rows[top + j], y = r.y + 1 + j;
      if (!it) continue;
      const on = it === items[o.sel];
      if (on) b.fill(r.x - 1, y, r.w + 2, 1, "S");
      b.put(r.x, y, it.label, on ? "b" : "", r.w - (it.hint ? it.hint.length + 2 : 0));
      if (it.hint) rsegs(b, r.x, y, r.w, [[it.hint, "d"]]);
    }
    if (!items.length) b.put(r.x, r.y + 1, "No action matches.", "d");
    b.scrollbar(r.x + r.w + 1, r.y + 1, lh, rows.length, top, lh);
  }
  function drawKeys(b) {
    const v = cur(), scr = SCREENS[v.id];
    const keys = [...(scr.actions ? scr.actions(v, ctx).map(([k, d]) => [k, d]) : []), ["j k", "Move down or up"], ["pgup pgdn", "Move one page up or down"], ["home end", "Go to the first or last item"], ["enter", "Open"], ["esc", "Back"], ["/", "Filter"], ["tab", "Next pane"], ["1 2 3 4", "Issues, pulls, pipelines, notifications"], [",", "Settings"], ["ctrl+p", "Commands"], ["ctrl+o", "Jump to a pane or tab"], ["ctrl+t", "Open a file in $EDITOR"]];
    const r = dialog(b, 64, keys.length + 6, "Keys");
    keys.forEach(([k, d], i) => { b.put(r.x, r.y + i, k, "b"); b.put(r.x + 12, r.y + i, d, "d", r.w - 12); });
  }

  function render() {
    const b = new Buf(W, H);
    const v = cur();
    S.targets = [];
    const r = chrome(b, v);
    SCREENS[v.id].draw(b, r, v, ctx, target);
    if (S.toast && Date.now() < S.toastUntil) {
      const w = Math.min(S.toast.length + 6, 60), x = W - 2 - w;
      b.fill(x, 1, w, 3, "E");
      for (let j = 0; j < 3; j++) { b.put(x, 1 + j, "▎", "g"); b.put(x + w - 1, 1 + j, "▕", "g"); }
      b.put(x + 3, 2, S.toast, "", w - 6);
    }
    if (S.jump) S.targets.forEach((t, i) => { t.label = JUMP_KEYS[i]; b.put(t.x, t.y, ` ${t.label} `, "Jb"); });
    if (S.ov) {
      for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) b.s[y][x] += "z";
      if (S.ov.type === "palette") drawPalette(b, S.ov);
      else if (S.ov.type === "files") drawFiles(b, S.ov);
      else if (S.ov.type === "menu") drawMenu(b, S.ov);
      else drawKeys(b);
    }
    return b;
  }
  function tick() {
    let changed = false;
    if (S.toast && Date.now() >= S.toastUntil) { S.toast = null; changed = true; }
    const v = cur();
    if (SCREENS[v.id].tick && SCREENS[v.id].tick(v, ctx)) changed = true;
    return changed;
  }
  for (const k of opts.keys || []) handle(k);
  return { handle, render, tick, S: () => S, cur };
}

if (typeof module !== "undefined") module.exports = { createApp, tuiKeyName, Buf };
