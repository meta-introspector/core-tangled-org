const GLYPH = { success: "✓", failed: "✗", running: "●", pending: "○", blocked: "◇", cancelled: "–" };
const TONE = { success: "g", failed: "x", running: "y", pending: "d", blocked: "y", cancelled: "d" };
const STATE_GLYPH = { open: "○", closed: "●", merged: "⇥" };
const STATE_TONE = { open: "g", closed: "d", merged: "a" };
const BG = /[PESIDJ]/;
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
    const a = [...String(str).replace(/\t/g, "  ")];
    const lim = max == null ? a.length : Math.max(0, Math.min(a.length, max));
    const own = BG.test(st);
    this.erase(x, y, lim, 1);
    for (let i = 0; i < lim; i++) { const xx = x + i; if (xx < 0) continue; if (xx >= this.w) break; this.c[y][xx] = a[i]; this.s[y][xx] = own ? st : st + this.s[y][xx].replace(/[^PESIDJ]/g, ""); }
    return lim;
  }
  fill(x, y, w, h, st = "") { this.erase(x, y, w, h); for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const xx = x + i, yy = y + j; if (xx >= 0 && yy >= 0 && xx < this.w && yy < this.h) { this.c[yy][xx] = " "; this.s[yy][xx] = st; } } }
  tint(x, y, w, h, bg) { for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const xx = x + i, yy = y + j; if (xx >= 0 && yy >= 0 && xx < this.w && yy < this.h) this.s[yy][xx] = this.s[yy][xx].replace(/[PESIDJ]/g, "") + bg; } }
  rbox(x, y, w, h, title, focus, right) {
    const st = focus ? "f" : "l";
    this.put(x, y, "╭" + "─".repeat(w - 2) + "╮", st);
    for (let j = 1; j < h - 1; j++) { this.put(x, y + j, "│", st); this.put(x + w - 1, y + j, "│", st); }
    this.put(x, y + h - 1, "╰" + "─".repeat(w - 2) + "╯", st);
    if (title) { const t = " " + title + " "; this.put(x + w - 2 - t.length, y, t, focus ? "b" : "d"); }
    if (right) { const t = " " + right + " "; this.put(x + w - 2 - t.length, y + h - 1, t, "d"); }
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
        const m = this.imgs.find((m) => m.x === x && m.y === y);
        if (m) { flush(); cur = ""; row += `<span class="av${[...st].map((c) => " s" + c).join("")}">${" ".repeat(m.w)}${avatarSvg(m.who, m.h)}</span>`; x += m.w - 1; continue; }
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
function rsegs(b, x, y, w, parts) { const len = parts.reduce((a, [t]) => a + String(t).length, 0); return segs(b, x + w - len, y, len, parts); }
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
  if (e.ctrlKey || e.metaKey) return n.length === 1 ? "C-" + n.toLowerCase() : "C-" + n;
  return n;
}

const SECTIONS = [
  { id: "issues", name: "Issues", key: "1" },
  { id: "pulls", name: "Pulls", key: "2" },
  { id: "pipelines", name: "Pipelines", key: "3" },
  { id: "notifications", name: "Notifications", key: "4" },
];
const SECTION_OF = { issues: "issues", issue: "issues", pulls: "pulls", review: "pulls", pipelines: "pipelines", log: "pipelines", notifications: "notifications", settings: null };
const VARIANTS = {
  A: "Frameless. One column with generous padding, like opencode. Surfaces are separated by background steps, not frames. The only permanent hint is ctrl+p.",
  B: "Panes. Rounded panes with titles in the border, like Posting. The focused pane has an accent border. Ctrl+O labels every pane and tab.",
  C: "Rail. A narrow section rail on the left, and dense lists grouped under headings. Detail screens use the full width.",
};

function createApp(opts) {
  const D = seedData();
  const W = opts.W || 120, H = opts.H || 36;
  const variant = opts.variant;
  const S = { stack: [view(opts.screen, opts.view)], ov: null, jump: false, targets: [], toast: null, toastUntil: 0, frame: 0 };

  function view(id, extra) { return Object.assign({ id, sel: 0, top: 0, focus: 0, panes: 1, tab: 0, q: "", filtering: false, scroll: 0, cursor: 0 }, extra); }
  function cur() { return S.stack[S.stack.length - 1]; }
  function push(id, extra) { S.stack.push(view(id, extra)); }
  function goSection(id) { S.stack = [view(id)]; }
  function toast(t) { S.toast = t; S.toastUntil = Date.now() + 2600; }
  const ctx = { D, toast, push, goSection, variant, W, H, cur, openFiles, openPalette };

  function openPalette() { S.ov = { type: "palette", q: "", sel: 0 }; }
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
  function filteredFiles(q) {
    const changed = new Set(D.PULLS[0].files.map((f) => f.path));
    return D.FILES.map((f) => ({ f, m: fuzzy(f, q), changed: changed.has(f) })).filter((x) => x.m).sort((a, b) => (q ? b.m.score - a.m.score : (b.changed - a.changed) || a.f.localeCompare(b.f)));
  }

  function handleOverlay(k) {
    const o = S.ov;
    if (k === "Esc") { S.ov = null; return true; }
    if (o.type === "keys") { if (k === "?" || k === "q") S.ov = null; return true; }
    const list = o.type === "palette" ? filteredPalette(o.q) : filteredFiles(o.q);
    if (k === "Down" || k === "C-n" || k === "C-j") { o.sel = clamp(o.sel + 1, 0, list.length - 1); return true; }
    if (k === "Up" || k === "C-p" && o.type !== "palette" || k === "C-k") { o.sel = clamp(o.sel - 1, 0, list.length - 1); return true; }
    if (k === "C-p" && o.type === "palette") { S.ov = null; return true; }
    if (k === "Enter") {
      const it = list[o.sel];
      S.ov = null;
      if (!it) return true;
      if (o.type === "palette") it.run();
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
      if (k === "Backspace") { v.q = v.q.slice(0, -1); v.sel = 0; return true; }
      if (k.length === 1) { v.q += k; v.sel = 0; return true; }
      if (k === "Space") { v.q += " "; return true; }
    }
    if (k === "C-p") { openPalette(); return true; }
    if (k === "C-o") { S.jump = true; return true; }
    if (k === "C-t") { openFiles(); return true; }
    if (k === "?") { S.ov = { type: "keys" }; return true; }
    if (scr.key && scr.key(k, v, ctx)) return true;
    if (k === "Tab" && v.panes > 1) { v.focus = (v.focus + 1) % v.panes; return true; }
    if (k === "S-Tab" && v.panes > 1) { v.focus = (v.focus + v.panes - 1) % v.panes; return true; }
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
    if (variant === "A") {
      segs(b, 2, 1, 40, [["tangled", "b"], ["  "], [REPO.id, "d"]]);
      const parts = [];
      SECTIONS.forEach((s) => { parts.push([s.name + (s.id === "notifications" && unread ? " " + unread : ""), s]); });
      let len = parts.reduce((a, [t]) => a + t.length, 0) + (parts.length - 1) * 3;
      let x = W - 2 - len;
      for (const [t, s] of parts) {
        const on = s.id === section;
        target(x, 2, () => goSection(s.id));
        if (s.id === "notifications" && unread) { b.put(x, 1, s.name, on ? "b" : "d"); b.put(x + s.name.length + 1, 1, String(unread), "a"); }
        else b.put(x, 1, t, on ? "b" : "d");
        x += t.length + 3;
      }
      footer(b, 2, ctxText);
      return { x: 2, y: 3, w: W - 4, h: H - 5 };
    }
    if (variant === "B") {
      segs(b, 2, 1, 40, [["tangled", "b"], ["  "], [REPO.id, "d"]]);
      rsegs(b, 2, 1, W - 4, [["@" + ME, "d"]]);
      b.avatar(W - 2 - ME.length - 4, 1, ME);
      let x = 2;
      b.put(2, 4, "━".repeat(W - 4), "l");
      for (const s of SECTIONS) {
        const on = s.id === section;
        const label = s.name + (s.id === "notifications" && unread ? " " + unread : "");
        target(x, 4, () => goSection(s.id));
        b.put(x + 1, 3, s.name, on ? "b" : "d");
        if (s.id === "notifications" && unread) b.put(x + 2 + s.name.length, 3, String(unread), "a");
        if (on) b.put(x, 4, "━".repeat(label.length + 2), "f");
        x += label.length + 4;
      }
      footer(b, 2, ctxText);
      return { x: 2, y: 6, w: W - 4, h: H - 8 };
    }
    const rw = 20;
    b.fill(0, 0, rw, H, "P");
    b.put(2, 1, "tangled", "b");
    let y = 3;
    for (const s of [...SECTIONS, { id: "settings", name: "Settings" }]) {
      const on = s.id === section || (s.id === "settings" && v.id === "settings");
      if (s.id === "settings") y = H - 1;
      if (on) { b.fill(0, y, rw, 1, "E"); b.put(0, y, "┃", "f"); }
      b.put(2, y, s.name, on ? "b" : "d");
      if (s.id === "notifications" && unread) b.put(3 + s.name.length, y, String(unread), "a");
      target(rw - 5, y, () => goSection(s.id));
      y += 2;
    }
    const x0 = rw + 3, scr = SCREENS[v.id];
    const top = scr.summary ? scr.summary(v, ctx) : [[scr.title(v, ctx), "b"]];
    if (top) segs(b, x0, 1, W - x0 - 2, top);
    repoFooter(b, x0, (scr.summary && top) || ctxText === REPO.path ? "" : ctxText);
    return { x: rw + 1, y: 3, w: W - rw - 4, h: H - 5 };
  }
  function footer(b, x, text) {
    if (S.jump) { b.put(x, H - 1, "Press a key to jump", "a"); rsegs(b, x, H - 1, W - x - 2, [["esc", ""], [" cancels", "d"]]); return; }
    if (S.toast && Date.now() < S.toastUntil) { b.put(x, H - 1, S.toast, "g", W - x - 20); }
    else if (text) b.put(x, H - 1, text, "d", W - x - 20);
    rsegs(b, x, H - 1, W - x - 2, [["ctrl+p", ""], [" commands", "d"]]);
  }

  function repoFooter(b, x, extra) {
    if (S.jump || (S.toast && Date.now() < S.toastUntil)) { footer(b, x, ""); return; }
    const room = W - x - 2 - 17;
    const repo = [[REPO.id, ""], [" on " + REPO.branch, "d"]];
    const repoLen = REPO.id.length + 4 + REPO.branch.length;
    const path = extra || fitPath(REPO.path, REPO.root, room - repoLen - 2);
    segs(b, x, H - 1, room, path ? [...repo, ["  " + path, "d"]] : repo);
    rsegs(b, x, H - 1, W - x - 2, [["ctrl+p", ""], [" commands", "d"]]);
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
    if (!items.length) b.put(r.x, r.y + 1, "No file matches.", "d");
    segs(b, r.x, r.y + r.h - 1, r.w, [["enter", ""], [` opens in ${REPO.editor}`, "d"], ["   ctrl+enter", ""], [" opens at the changed line", "d"]]);
  }
  function drawKeys(b) {
    const v = cur(), scr = SCREENS[v.id];
    const keys = [...(scr.actions ? scr.actions(v, ctx).map(([k, d]) => [k, d]) : []), ["j k", "Move down or up"], ["enter", "Open"], ["esc", "Back"], ["/", "Filter"], ["tab", "Next pane"], ["1 2 3 4", "Issues, pulls, pipelines, notifications"], [",", "Settings"], ["ctrl+p", "Commands"], ["ctrl+o", "Jump to a pane or tab"], ["ctrl+t", "Open a file in $EDITOR"]];
    const r = dialog(b, 64, keys.length + 6, "Keys");
    keys.forEach(([k, d], i) => { b.put(r.x, r.y + i, k, "b"); b.put(r.x + 12, r.y + i, d, "d", r.w - 12); });
  }

  function render() {
    const b = new Buf(W, H);
    const v = cur();
    S.targets = [];
    const r = chrome(b, v);
    SCREENS[v.id].draw[variant](b, r, v, ctx, target);
    if (S.toast && Date.now() < S.toastUntil && variant !== "A") {
      const w = Math.min(S.toast.length + 6, 60), x = W - 2 - w;
      b.fill(x, 1, w, 3, "E");
      for (let j = 0; j < 3; j++) { b.put(x, 1 + j, "┃", "g"); b.put(x + w - 1, 1 + j, "┃", "g"); }
      b.put(x + 3, 2, S.toast, "", w - 6);
    }
    if (S.jump) S.targets.forEach((t, i) => { t.label = JUMP_KEYS[i]; b.put(t.x, t.y, ` ${t.label} `, "Jb"); });
    if (S.ov) {
      for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) b.s[y][x] += "z";
      if (S.ov.type === "palette") drawPalette(b, S.ov);
      else if (S.ov.type === "files") drawFiles(b, S.ov);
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
