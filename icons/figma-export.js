const SLICE = [0, 20];
const boards = await Promise.all(
  ["53:2", "53:1375"].map((id) => figma.getNodeByIdAsync(id)),
);
const frames = boards.flatMap((b) =>
  b.findAll((n) => n.type === "FRAME" && n.width === 16 && n.height === 16),
);
const shapes = (n) => ("children" in n ? n.children.flatMap(shapes) : [n]);
function outline(n) {
  const out = [];
  const hasFill =
    Array.isArray(n.fills) && n.fills.some((p) => p.visible !== false);
  if (n.strokes?.length && "outlineStroke" in n) {
    const o = n.outlineStroke();
    if (o) {
      const want = n.absoluteRenderBounds;
      n.parent.insertChild(n.parent.children.indexOf(n), o);
      o.rotation = n.rotation;
      const got = o.absoluteRenderBounds;
      o.x += want.x - got.x;
      o.y += want.y - got.y;
      out.push(o);
    }
  }
  if (hasFill) {
    n.strokes = [];
    out.push(n);
  } else n.remove();
  return out;
}
const result = {};
const errors = {};
const all = frames.map((f) => f.name);
const dupes = all.filter((n, i) => all.indexOf(n) !== i);
for (const src of frames.slice(SLICE[0], SLICE[1])) {
  const name = src.name;
  const c = src.clone();
  figma.currentPage.appendChild(c);
  c.x = -10000;
  c.y = 0;
  c.clipsContent = false;
  try {
    for (const mg of c.findAll(
      (n) => n.type === "GROUP" && n.children.some((x) => x.isMask),
    )) {
      const mask = mg.children.find((x) => x.isMask);
      mask.isMask = false;
      const cutVecs = shapes(mask).filter(
        (v) =>
          Array.isArray(v.fills) &&
          v.fills.some((p) => p.type === "SOLID" && p.color.r < 0.5),
      );
      const content = mg.children
        .filter((x) => x !== mask)
        .flatMap(shapes)
        .flatMap(outline);
      const body = figma.union(content, c);
      if (cutVecs.length) {
        const cut = figma.union(cutVecs.flatMap(outline), c);
        figma.subtract([body, cut], c);
      } else {
        const keep = figma.union(shapes(mask).flatMap(outline), c);
        figma.intersect([body, keep], c);
      }
      if (!mg.removed) mg.remove();
    }
    for (const s of shapes(c).filter(
      (n) => n !== c && n.type !== "BOOLEAN_OPERATION",
    ))
      outline(s);
    const parts = c.children.slice();
    const frame = figma.createRectangle();
    c.appendChild(frame);
    frame.resize(16, 16);
    frame.x = 0;
    frame.y = 0;
    const merged = figma.flatten(
      [figma.intersect([figma.union(parts, c), frame], c)],
      c,
    );
    merged.fills = [{ type: "SOLID", color: { r: 0, g: 0, b: 0 } }];
    merged.strokes = [];
    result[name] = await c.exportAsync({ format: "SVG_STRING" });
  } catch (e) {
    errors[name] = String(e);
  }
  c.remove();
}
return {
  total: frames.length,
  dupes,
  count: Object.keys(result).length,
  errors,
  result,
};
