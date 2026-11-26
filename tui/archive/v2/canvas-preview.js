const terminalPreviews = new Set();
const PASS_THROUGH_KEYS = ["C-c", "C-v", "C-r", "C-l", "C-w"];

function mountTerminalPreview(host, item) {
  const app = createApp({ variant: item.variant, screen: item.screen, keys: item.keys, W: item.W });
  const pre = document.createElement("pre");
  pre.className = "tui-term preview-term";
  pre.tabIndex = 0;
  pre.setAttribute("role", "application");
  pre.setAttribute("aria-label", `${item.name}. Interactive terminal preview; focus it, then use the keyboard. Shift+Escape leaves the preview.`);
  host.appendChild(pre);
  const preview = { app, paint: () => { pre.innerHTML = app.render().html(); } };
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
    if (app.handle(k)) { e.preventDefault(); preview.paint(); }
    else if (k === "Tab" || k === "S-Tab" || k.startsWith("C-")) e.preventDefault();
  });
  preview.paint();
  terminalPreviews.add(preview);
  return preview;
}

function startTerminalTicks() {
  const id = setInterval(() => { for (const p of terminalPreviews) if (p.app.tick()) p.paint(); }, 200);
  return () => clearInterval(id);
}
