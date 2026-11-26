const ANSI_CUBE = [0, 95, 135, 175, 215, 255];
const WIDE = /[ᄀ-ᅟ⺀-〾ぁ-㏿㐀-䶿一-鿿ꀀ-꓏가-힣豈-﫿︰-﹏＀-｠￠-￦]|[\u{1F300}-\u{1F64F}\u{1F900}-\u{1F9FF}\u{1FA70}-\u{1FAFF}\u{20000}-\u{3FFFD}]/u;

function ansiColor(n) {
  if (n < 16) return `var(--ansi-${n})`;
  if (n < 232) { const i = n - 16; return `rgb(${ANSI_CUBE[Math.floor(i / 36)]},${ANSI_CUBE[Math.floor(i / 6) % 6]},${ANSI_CUBE[i % 6]})`; }
  const g = 8 + (n - 232) * 10;
  return `rgb(${g},${g},${g})`;
}

function applySgr(st, params) {
  const p = params.length ? params : [0];
  for (let i = 0; i < p.length; i++) {
    const c = p[i];
    if (c === 0) { st.fg = null; st.bg = null; st.bold = st.dim = st.italic = st.under = st.rev = st.strike = false; }
    else if (c === 1) st.bold = true;
    else if (c === 2) st.dim = true;
    else if (c === 3) st.italic = true;
    else if (c === 4) st.under = true;
    else if (c === 7) st.rev = true;
    else if (c === 9) st.strike = true;
    else if (c === 22) st.bold = st.dim = false;
    else if (c === 23) st.italic = false;
    else if (c === 24) st.under = false;
    else if (c === 27) st.rev = false;
    else if (c === 29) st.strike = false;
    else if (c >= 30 && c <= 37) st.fg = ansiColor(c - 30);
    else if (c >= 90 && c <= 97) st.fg = ansiColor(c - 82);
    else if (c === 39) st.fg = null;
    else if (c >= 40 && c <= 47) st.bg = ansiColor(c - 40);
    else if (c >= 100 && c <= 107) st.bg = ansiColor(c - 92);
    else if (c === 49) st.bg = null;
    else if (c === 38 || c === 48 || c === 58) {
      let col = null;
      if (p[i + 1] === 5) { col = ansiColor(p[i + 2] || 0); i += 2; }
      else if (p[i + 1] === 2) { col = `rgb(${p[i + 2] || 0},${p[i + 3] || 0},${p[i + 4] || 0})`; i += 4; }
      if (c === 38) st.fg = col; else if (c === 48) st.bg = col;
    }
  }
}

function cellStyle(st) {
  let fg = st.fg, bg = st.bg;
  if (st.rev) { fg = st.bg || "var(--cap-bg)"; bg = st.fg || "var(--cap-fg)"; }
  const css = [];
  if (fg) css.push("color:" + fg);
  if (bg) css.push("background:" + bg);
  if (st.bold) css.push("font-weight:700");
  if (st.dim) css.push("opacity:.6");
  if (st.italic) css.push("font-style:italic");
  if (st.under || st.strike) css.push("text-decoration:" + [st.under && "underline", st.strike && "line-through"].filter(Boolean).join(" "));
  return css.join(";");
}

const escHtml = (ch) => (ch === "<" ? "&lt;" : ch === ">" ? "&gt;" : ch === "&" ? "&amp;" : ch);

function ansiToHtml(text, cols, rows) {
  const st = { fg: null, bg: null };
  const lines = text.replace(/\n$/, "").split("\n").slice(0, rows);
  const out = [];
  for (const line of lines) {
    let row = "", run = "", runStyle = "", col = 0;
    const flush = () => { if (run) row += runStyle ? `<span style="${runStyle}">${run}</span>` : run; run = ""; };
    const chars = [...line];
    for (let i = 0; i < chars.length; i++) {
      const ch = chars[i];
      if (ch === "\x1b") {
        let j = i + 1;
        if (chars[j] === "[") {
          j++;
          let body = "";
          while (j < chars.length && !/[@-~]/.test(chars[j])) body += chars[j++];
          if (chars[j] === "m") applySgr(st, body.split(/[;:]/).filter((s) => s !== "").map(Number));
          i = j;
        } else if (chars[j] === "]") {
          while (j < chars.length && chars[j] !== "\x07" && !(chars[j] === "\x1b" && chars[j + 1] === "\\")) j++;
          i = chars[j] === "\x1b" ? j + 1 : j;
        } else i = j;
        continue;
      }
      if (ch < " ") continue;
      if (col >= cols) continue;
      const s = cellStyle(st);
      if (s !== runStyle) { flush(); runStyle = s; }
      if (ch.charCodeAt(0) <= 126) { run += escHtml(ch); col++; }
      else if (WIDE.test(ch)) { run += `<i class="w2">${ch}</i>`; col += 2; }
      else { run += `<i>${ch}</i>`; col++; }
    }
    if (col < cols) { if (runStyle !== cellStyle(st)) { flush(); runStyle = cellStyle(st); } run += " ".repeat(cols - col); }
    flush();
    out.push(row);
  }
  while (out.length < rows) out.push(" ".repeat(cols));
  return out.join("\n");
}

function el(tag, cls, text) { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; }

function mountCapturePreview(host, item) {
  const box = el("div", "capture");
  const term = el("pre", "capture-term");
  term.tabIndex = 0;
  term.setAttribute("role", "img");
  const side = el("aside", "capture-side");
  const nav = el("div", "capture-nav");
  const prev = el("button", "capture-btn", "‹ Previous");
  const next = el("button", "capture-btn", "Next ›");
  prev.type = next.type = "button";
  const count = el("span", "capture-count");
  nav.append(prev, count, next);
  const caption = el("p", "capture-caption");
  const keys = el("p", "capture-keys");
  const about = el("div", "capture-about");
  side.append(nav, caption, keys, about);
  box.append(term, side);
  host.appendChild(box);
  const blank = (msg) => { term.textContent = [msg.padEnd(120), ...Array(35).fill(" ".repeat(120))].join("\n"); };
  blank("Loading the capture…");

  let data = null, idx = 0;
  const show = (i) => {
    if (!data) return;
    idx = Math.max(0, Math.min(data.frames.length - 1, i));
    const f = data.frames[idx];
    term.innerHTML = ansiToHtml(f.ansi, data.cols, data.rows);
    term.setAttribute("aria-label", `${data.name}, frame ${idx + 1} of ${data.frames.length}: ${f.caption}. Left and right arrow keys change the frame.`);
    count.textContent = `Frame ${idx + 1} of ${data.frames.length}`;
    caption.textContent = f.caption;
    keys.textContent = f.keys ? "Keys: " + f.keys : "";
    prev.disabled = idx === 0;
    next.disabled = idx === data.frames.length - 1;
  };
  prev.addEventListener("click", () => show(idx - 1));
  next.addEventListener("click", () => show(idx + 1));
  term.addEventListener("keydown", (e) => {
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") { e.preventDefault(); e.stopPropagation(); show(idx + (e.key === "ArrowRight" ? 1 : -1)); }
  });

  fetch(item.capture)
    .then((r) => { if (!r.ok) throw new Error(r.status); return r.json(); })
    .then((d) => {
      data = d;
      about.append(el("p", "capture-summary", d.summary || ""));
      const meta = el("p", "capture-meta");
      meta.append(document.createTextNode(`Version ${d.version || "unknown"} · `));
      if (d.url) { const a = el("a", null, d.url.replace(/^https?:\/\//, "")); a.href = d.url; a.target = "_blank"; a.rel = "noopener noreferrer"; meta.append(a); }
      about.append(meta);
      if (d.notes?.length) {
        about.append(el("h3", null, "Audit"));
        const ul = el("ul");
        for (const n of d.notes) ul.append(el("li", null, n));
        about.append(ul);
      }
      if (d.praise?.length) {
        about.append(el("h3", null, "What people say"));
        for (const q of d.praise) {
          const bq = el("blockquote", null, q.quote);
          if (q.source) { const a = el("a", null, "source"); a.href = q.source; a.target = "_blank"; a.rel = "noopener noreferrer"; bq.append(" ", a); }
          about.append(bq);
        }
      }
      show(0);
    })
    .catch(() => blank("The capture file could not be loaded."));
}
