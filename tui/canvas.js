(() => {
  const STORE_KEY = "tangled-tui-wireframes";
  const STORE_VERSION = 1;
  const STORE_MAX_BYTES = 64 * 1024;
  const Z_MIN = 0.08;
  const Z_MAX = 3;
  const COORD_MAX = 1e6;
  const THEMES = ["dark", "light"];
  const DEFAULT_CAMERA = { x: 40, y: 40, z: 1 };

  const vp = document.getElementById("viewport");
  const world = document.getElementById("world");
  const zoomLabel = document.getElementById("zoom-level");
  const themeSelect = document.getElementById("theme");
  const announcer = document.getElementById("announce");

  const finite = (n, lim) => typeof n === "number" && Number.isFinite(n) && Math.abs(n) <= lim;
  const clampZ = (z) => Math.min(Z_MAX, Math.max(Z_MIN, z));
  const clampC = (n) => Math.min(COORD_MAX, Math.max(-COORD_MAX, n));

  const names = new Set();
  const ids = new Set();
  for (const item of CANVAS_ITEMS) {
    if (ids.has(item.id) || names.has(item.name)) throw new Error("Duplicate canvas item: " + item.id + " / " + item.name);
    ids.add(item.id);
    names.add(item.name);
  }

  const cam = { ...DEFAULT_CAMERA };
  const pos = new Map();
  const nodes = new Map();
  let theme = "dark";
  let savedCamera = false;

  function load() {
    let doc;
    try {
      const raw = localStorage.getItem(STORE_KEY);
      if (!raw || raw.length > STORE_MAX_BYTES) return;
      doc = JSON.parse(raw);
    } catch { return; }
    if (!doc || typeof doc !== "object" || doc.v !== STORE_VERSION) return;
    const c = doc.camera;
    if (c && finite(c.x, COORD_MAX) && finite(c.y, COORD_MAX) && finite(c.z, Z_MAX) && c.z >= Z_MIN) { Object.assign(cam, { x: c.x, y: c.y, z: c.z }); savedCamera = true; }
    if (THEMES.includes(doc.theme)) theme = doc.theme;
    if (doc.pos && typeof doc.pos === "object") {
      for (const [id, p] of Object.entries(doc.pos).slice(0, 1000)) {
        if (ids.has(id) && p && finite(p.x, COORD_MAX) && finite(p.y, COORD_MAX)) pos.set(id, { x: p.x, y: p.y });
      }
    }
  }

  let saveTimer = 0;
  function writeStore() {
    clearTimeout(saveTimer);
    saveTimer = 0;
    const doc = { v: STORE_VERSION, camera: { x: cam.x, y: cam.y, z: cam.z }, theme, pos: Object.fromEntries([...pos].filter(([id]) => ids.has(id))) };
    try { localStorage.setItem(STORE_KEY, JSON.stringify(doc)); } catch {}
  }
  function scheduleSave() { clearTimeout(saveTimer); saveTimer = setTimeout(writeStore, 400); }
  const flushSave = () => { if (saveTimer) writeStore(); };

  let frame = 0, movingTimer = 0;
  const pendingMoves = new Set();
  function scheduleFrame() { if (!frame) frame = requestAnimationFrame(applyFrame); }
  function applyFrame() {
    frame = 0;
    const t = `translate(${cam.x}px, ${cam.y}px) scale(${cam.z})`;
    if (t !== world.style.transform) { world.classList.add("moving"); clearTimeout(movingTimer); movingTimer = setTimeout(() => world.classList.remove("moving"), 180); }
    world.style.transform = t;
    zoomLabel.textContent = Math.round(cam.z * 100) + "%";
    world.style.setProperty("--grid-line", 1 / cam.z + "px");
    for (const id of pendingMoves) { const n = nodes.get(id), p = pos.get(id); n.wrap.style.left = p.x + "px"; n.wrap.style.top = p.y + "px"; }
    pendingMoves.clear();
  }
  function setCamera(x, y, z) { cam.z = clampZ(z); cam.x = clampC(x); cam.y = clampC(y); scheduleFrame(); scheduleSave(); }
  function zoomAt(px, py, factor) {
    const wx = (px - cam.x) / cam.z, wy = (py - cam.y) / cam.z;
    const z = clampZ(cam.z * factor);
    setCamera(px - wx * z, py - wy * z, z);
  }
  function zoomCenter(factor) { zoomAt(vp.clientWidth / 2, vp.clientHeight / 2, factor); }

  function bounds() {
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const [id, n] of nodes) {
      if (!n.w || !n.h) continue;
      const p = pos.get(id);
      minX = Math.min(minX, p.x); minY = Math.min(minY, p.y);
      maxX = Math.max(maxX, p.x + n.w); maxY = Math.max(maxY, p.y + n.h);
    }
    return Number.isFinite(minX) ? { minX, minY, maxX, maxY } : null;
  }
  function fitAll() {
    const b = bounds();
    if (!b) return;
    const pad = 48, controls = 64;
    const vw = vp.clientWidth, vh = vp.clientHeight;
    const z = clampZ(Math.min((vw - pad * 2) / (b.maxX - b.minX), (vh - pad * 2 - controls) / (b.maxY - b.minY)));
    setCamera((vw - (b.maxX - b.minX) * z) / 2 - b.minX * z, pad + (vh - pad * 2 - controls - (b.maxY - b.minY) * z) / 2 - b.minY * z, z);
  }
  function resetCamera() { setCamera(DEFAULT_CAMERA.x, DEFAULT_CAMERA.y, DEFAULT_CAMERA.z); }

  function applyTheme() {
    document.documentElement.dataset.theme = theme;
    themeSelect.value = theme;
  }

  function announce(text) { announcer.textContent = ""; requestAnimationFrame(() => { announcer.textContent = text; }); }

  const sizeObserver = new ResizeObserver((entries) => {
    for (const e of entries) { const n = nodes.get(e.target.dataset.id); if (n) { n.w = e.target.offsetWidth; n.h = e.target.offsetHeight; } }
  });

  function mountItem(item) {
    if (!pos.has(item.id)) pos.set(item.id, { x: item.x, y: item.y });
    const wrap = document.createElement("div");
    wrap.className = "item";
    wrap.dataset.id = item.id;
    const bar = document.createElement("div");
    bar.className = "item-bar";
    const handle = document.createElement("button");
    handle.type = "button";
    handle.className = "handle";
    handle.textContent = "⠿";
    handle.setAttribute("aria-label", "Move " + item.name);
    handle.setAttribute("aria-describedby", "handle-help");
    const label = document.createElement("button");
    label.type = "button";
    label.className = "label";
    label.textContent = item.name;
    label.setAttribute("aria-describedby", "label-help");
    const hint = document.createElement("span");
    hint.className = "hint";
    hint.textContent = "Click to copy the name";
    const status = document.createElement("span");
    status.className = "status";
    status.setAttribute("aria-live", "polite");
    bar.append(handle, label, hint, status);
    const frameEl = document.createElement("div");
    frameEl.className = "frame";
    wrap.append(bar, frameEl);
    world.appendChild(wrap);
    const p = pos.get(item.id);
    wrap.style.left = p.x + "px";
    wrap.style.top = p.y + "px";
    mountTerminalPreview(frameEl, item);
    nodes.set(item.id, { wrap, w: 0, h: 0 });
    sizeObserver.observe(wrap);

    let statusTimer = 0;
    label.addEventListener("click", async () => {
      clearTimeout(statusTimer);
      try {
        if (!navigator.clipboard?.writeText) throw new Error("no clipboard");
        await navigator.clipboard.writeText(item.name);
        status.textContent = "Copied";
        announce("Copied " + item.name);
        statusTimer = setTimeout(() => { status.textContent = ""; }, 1600);
      } catch {
        status.innerHTML = "";
        const sel = document.createElement("span");
        sel.className = "selectable";
        sel.textContent = item.name;
        status.append("Copy failed. Select and copy: ", sel);
        const r = document.createRange();
        r.selectNodeContents(sel);
        const s = getSelection();
        s.removeAllRanges();
        s.addRange(r);
        statusTimer = setTimeout(() => { status.textContent = ""; }, 8000);
      }
    });

    handle.addEventListener("keydown", (e) => {
      const step = e.shiftKey ? 50 : 10;
      const d = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
      if (!d) return;
      e.preventDefault();
      e.stopPropagation();
      const q = pos.get(item.id);
      pos.set(item.id, { x: clampC(q.x + d[0]), y: clampC(q.y + d[1]) });
      pendingMoves.add(item.id);
      scheduleFrame();
      scheduleSave();
      revealItem(item.id);
    });
  }

  function revealItem(id) {
    const n = nodes.get(id), p = pos.get(id);
    if (!n || !n.w) return;
    const sx = p.x * cam.z + cam.x, sy = p.y * cam.z + cam.y, sw = n.w * cam.z, sh = n.h * cam.z;
    const vw = vp.clientWidth, vh = vp.clientHeight, m = 24;
    let dx = 0, dy = 0;
    if (sw > vw - 2 * m || sx < m) dx = m - sx; else if (sx + sw > vw - m) dx = vw - m - (sx + sw);
    if (sh > vh - 2 * m || sy < m) dy = m - sy; else if (sy + sh > vh - m) dy = vh - m - (sy + sh);
    if (dx || dy) setCamera(cam.x + dx, cam.y + dy, cam.z);
  }
  world.addEventListener("focusin", (e) => {
    const wrap = e.target.closest(".item");
    if (wrap && e.target.matches(":focus-visible")) revealItem(wrap.dataset.id);
  });

  let spaceHeld = false;
  const isEditable = (el) => !!el && el !== vp && el !== document.body && el.matches("button, input, textarea, select, a[href], [contenteditable]:not([contenteditable='false']), [tabindex]");
  function setSpace(on) { spaceHeld = on; vp.classList.toggle("space-pan", on); }

  let gesture = null;
  const touches = new Map();
  let suppressClickUntil = 0;

  function vpPoint(e) { const r = vp.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; }
  function capture(el, id) { try { el.setPointerCapture(id); } catch {} }
  function release(el, id) { try { if (el.hasPointerCapture(id)) el.releasePointerCapture(id); } catch {} }

  function startPan(e) {
    gesture = { type: "pan", id: e.pointerId, sx: e.clientX, sy: e.clientY, cx: cam.x, cy: cam.y, moved: false, el: vp };
    capture(vp, e.pointerId);
    vp.classList.add("panning");
  }
  function startMove(e, handleEl) {
    const id = handleEl.closest(".item").dataset.id;
    const p = pos.get(id);
    gesture = { type: "move", id: e.pointerId, item: id, sx: e.clientX, sy: e.clientY, px: p.x, py: p.y, moved: false, el: handleEl };
    capture(handleEl, e.pointerId);
  }
  function startPinch() {
    const [a, b] = [...touches.values()];
    gesture = { type: "pinch", mid: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, dist: Math.hypot(a.x - b.x, a.y - b.y) || 1, cam: { ...cam }, moved: false };
  }
  function endGesture() {
    if (!gesture) return;
    if (gesture.el && gesture.id != null) release(gesture.el, gesture.id);
    if (gesture.moved) suppressClickUntil = performance.now() + 350;
    vp.classList.remove("panning");
    gesture = null;
    scheduleSave();
  }

  vp.addEventListener("pointerdown", (e) => {
    if (e.pointerType === "touch") {
      const r = vp.getBoundingClientRect();
      touches.set(e.pointerId, { x: e.clientX - r.left, y: e.clientY - r.top });
      if (touches.size === 2) { endGesture(); startPinch(); e.preventDefault(); return; }
      if (touches.size > 2) return;
    }
    if (gesture) return;
    if (e.button === 1 || (e.button === 0 && spaceHeld)) { e.preventDefault(); startPan(e); return; }
    if (e.button !== 0) return;
    const handleEl = e.target.closest(".handle");
    if (handleEl) { startMove(e, handleEl); return; }
    if (e.target === vp || e.target === world) startPan(e);
  });
  vp.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
  vp.addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch" && touches.has(e.pointerId)) {
      const r = vp.getBoundingClientRect();
      touches.set(e.pointerId, { x: e.clientX - r.left, y: e.clientY - r.top });
      if (gesture?.type === "pinch" && touches.size === 2) {
        const [a, b] = [...touches.values()];
        const mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
        const z = clampZ(gesture.cam.z * (Math.hypot(a.x - b.x, a.y - b.y) / gesture.dist));
        const wx = (gesture.mid.x - gesture.cam.x) / gesture.cam.z, wy = (gesture.mid.y - gesture.cam.y) / gesture.cam.z;
        gesture.moved = true;
        setCamera(mid.x - wx * z, mid.y - wy * z, z);
        return;
      }
    }
    if (!gesture || gesture.id !== e.pointerId) return;
    const dx = e.clientX - gesture.sx, dy = e.clientY - gesture.sy;
    if (!gesture.moved && Math.hypot(dx, dy) < 3) return;
    gesture.moved = true;
    if (gesture.type === "pan") setCamera(gesture.cx + dx, gesture.cy + dy, cam.z);
    else if (gesture.type === "move") {
      pos.set(gesture.item, { x: clampC(gesture.px + dx / cam.z), y: clampC(gesture.py + dy / cam.z) });
      pendingMoves.add(gesture.item);
      scheduleFrame();
    }
  });
  const onPointerEnd = (e) => {
    if (e.pointerType === "touch") {
      touches.delete(e.pointerId);
      if (gesture?.type === "pinch") { if (touches.size < 2) endGesture(); return; }
    }
    if (gesture && gesture.id === e.pointerId) endGesture();
  };
  vp.addEventListener("pointerup", onPointerEnd);
  vp.addEventListener("pointercancel", onPointerEnd);
  vp.addEventListener("lostpointercapture", onPointerEnd, true);
  const swallow = (e) => { if (performance.now() < suppressClickUntil) { e.preventDefault(); e.stopPropagation(); } };
  vp.addEventListener("click", swallow, true);
  vp.addEventListener("auxclick", swallow, true);

  function canScroll(el, dx, dy) {
    for (let n = el; n && n !== vp; n = n.parentElement) {
      const cs = getComputedStyle(n);
      if (dy && /(auto|scroll)/.test(cs.overflowY) && n.scrollHeight > n.clientHeight) {
        if ((dy < 0 && n.scrollTop > 0) || (dy > 0 && n.scrollTop + n.clientHeight < n.scrollHeight - 1)) return true;
      }
      if (dx && /(auto|scroll)/.test(cs.overflowX) && n.scrollWidth > n.clientWidth) {
        if ((dx < 0 && n.scrollLeft > 0) || (dx > 0 && n.scrollLeft + n.clientWidth < n.scrollWidth - 1)) return true;
      }
    }
    return false;
  }
  vp.addEventListener("wheel", (e) => {
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? vp.clientHeight : 1;
    const dx = e.deltaX * unit, dy = e.deltaY * unit;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const p = vpPoint(e);
      zoomAt(p.x, p.y, Math.exp(-Math.max(-60, Math.min(60, dy)) * 0.006));
      return;
    }
    if (canScroll(e.target, dx, dy)) return;
    e.preventDefault();
    setCamera(cam.x - dx, cam.y - dy, cam.z);
  }, { passive: false });

  vp.addEventListener("keydown", (e) => {
    if (e.target !== vp) return;
    const step = e.shiftKey ? 240 : 80;
    const pan = { ArrowLeft: [step, 0], ArrowRight: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] }[e.key];
    if (pan) { e.preventDefault(); setCamera(cam.x + pan[0], cam.y + pan[1], cam.z); return; }
    if (e.key === "+" || e.key === "=") { e.preventDefault(); zoomCenter(1.2); return; }
    if (e.key === "-" || e.key === "_") { e.preventDefault(); zoomCenter(1 / 1.2); return; }
    if (e.key === "0") { e.preventDefault(); resetCamera(); return; }
    if (e.key === "f") { e.preventDefault(); fitAll(); return; }
    if (e.key === "g") { e.preventDefault(); toggleGrid(); }
  });
  vp.addEventListener("scroll", () => { vp.scrollLeft = 0; vp.scrollTop = 0; });

  const onKeyDown = (e) => {
    if (e.code !== "Space" || e.ctrlKey || e.metaKey || e.altKey) return;
    if (isEditable(document.activeElement)) return;
    e.preventDefault();
    if (!spaceHeld) setSpace(true);
  };
  const onKeyUp = (e) => { if (e.code === "Space") setSpace(false); };
  const clearHeld = () => { setSpace(false); touches.clear(); endGesture(); };
  const onVisibility = () => { if (document.hidden) { clearHeld(); flushSave(); } };
  window.addEventListener("keydown", onKeyDown);
  window.addEventListener("keyup", onKeyUp);
  window.addEventListener("blur", clearHeld);
  document.addEventListener("visibilitychange", onVisibility);
  window.addEventListener("pagehide", flushSave);

  document.getElementById("zoom-in").addEventListener("click", () => zoomCenter(1.2));
  document.getElementById("zoom-out").addEventListener("click", () => zoomCenter(1 / 1.2));
  document.getElementById("fit-all").addEventListener("click", fitAll);
  document.getElementById("reset-camera").addEventListener("click", resetCamera);
  const gridButton = document.getElementById("grid");
  function toggleGrid() {
    const on = gridButton.getAttribute("aria-pressed") !== "true";
    gridButton.setAttribute("aria-pressed", String(on));
    document.documentElement.toggleAttribute("data-grid", on);
  }
  gridButton.addEventListener("click", toggleGrid);
  themeSelect.addEventListener("change", () => { theme = THEMES.includes(themeSelect.value) ? themeSelect.value : "dark"; applyTheme(); scheduleSave(); });

  const root = document.documentElement;
  const prevOverscroll = [root.style.overscrollBehaviorX, document.body.style.overscrollBehaviorX];
  root.style.overscrollBehaviorX = "none";
  document.body.style.overscrollBehaviorX = "none";

  load();
  applyTheme();
  for (const item of CANVAS_ITEMS) mountItem(item);
  const stopTicks = startTerminalTicks();
  scheduleFrame();
  const settle = () => requestAnimationFrame(() => requestAnimationFrame(() => {
    for (const [, n] of nodes) { n.w = n.wrap.offsetWidth; n.h = n.wrap.offsetHeight; }
    if (!savedCamera) fitAll();
    document.body.dataset.ready = "true";
  }));
  (document.fonts?.ready || Promise.resolve()).then(settle);

  window.addEventListener("pagehide", () => {
    stopTicks();
    sizeObserver.disconnect();
    if (frame) cancelAnimationFrame(frame);
    clearTimeout(movingTimer);
    window.removeEventListener("keydown", onKeyDown);
    window.removeEventListener("keyup", onKeyUp);
    window.removeEventListener("blur", clearHeld);
    document.removeEventListener("visibilitychange", onVisibility);
    root.style.overscrollBehaviorX = prevOverscroll[0];
    document.body.style.overscrollBehaviorX = prevOverscroll[1];
    root.removeAttribute("data-grid");
  }, { once: true });

  window.__canvas = { cam, pos, fitAll, resetCamera, bounds };
})();
