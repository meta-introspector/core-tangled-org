const terminalPreviews = new Set();
const PASS_THROUGH_KEYS = ["C-c", "C-v", "C-r", "C-l", "C-t", "C-w"];

function mountTerminalPreview(host, item) {
  const t = createTui();
  t.S().layout = item.layout;
  t.S().size = item.size;
  t.S().skin = item.skin || "wire";
  for (const k of item.keys) t.handle(k);
  const pre = document.createElement("pre");
  pre.className = "tui-term preview-term" + (item.skin === "modern" ? " skin-modern" : "");
  pre.tabIndex = 0;
  pre.setAttribute("role", "application");
  pre.setAttribute("aria-label", `${item.name}. Interactive terminal preview; focus it, then use the keyboard. Shift+Escape leaves the preview.`);
  host.appendChild(pre);
  const preview = { t, paint: () => { pre.innerHTML = t.render().html(); } };
  pre.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      host.parentElement.querySelector(".handle")?.focus();
      return;
    }
    const k = tuiKeyName(e);
    if (!k || PASS_THROUGH_KEYS.includes(k)) return;
    e.stopPropagation();
    if (t.handle(k)) { e.preventDefault(); preview.paint(); }
    else if (k === "Tab" || k === "S-Tab" || k === "C-k") e.preventDefault();
  });
  preview.paint();
  terminalPreviews.add(preview);
  return preview;
}

function startTerminalTicks() {
  const id = setInterval(() => { for (const p of terminalPreviews) if (p.t.tick()) p.paint(); }, 160);
  return () => clearInterval(id);
}
