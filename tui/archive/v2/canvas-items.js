const CANVAS_COL = 1060;
const CANVAS_ROW = 720;
const at = (col, row) => ({ x: col * CANVAS_COL, y: row * CANVAS_ROW });
const VARIANT_NAMES = { A: "A frameless", B: "B panes", C: "C rail" };
const SCREEN_NAMES = [
  ["issues", "Issues"],
  ["pulls", "Pull requests"],
  ["notifications", "Notifications"],
  ["pipelines", "Pipelines"],
  ["settings", "Settings"],
  ["review", "Pull review"],
  ["issue", "Issue thread"],
  ["log", "Pipeline log"],
];

const CANVAS_ITEMS = [
  ...SCREEN_NAMES.flatMap(([screen, label], row) => ["A", "B", "C"].map((variant, col) => ({ id: `${screen}-${variant.toLowerCase()}`, name: `${label} · ${VARIANT_NAMES[variant]}`, screen, variant, keys: [], ...at(col, row) }))),
  { id: "palette-a", name: "Command palette · ctrl+p", screen: "pulls", variant: "A", keys: ["C-p"], ...at(0, 8) },
  { id: "files-a", name: "Open a file · ctrl+t", screen: "review", variant: "A", keys: ["C-t", "n", "o", "t"], ...at(1, 8) },
  { id: "jump-b", name: "Jump mode · ctrl+o", screen: "pulls", variant: "B", keys: ["C-o"], ...at(2, 8) },
  { id: "issues-c-narrow", name: "Issues · C rail · 90 columns", screen: "issues", variant: "C", keys: [], W: 90, ...at(0, 9) },
  { id: "pulls-c-narrow", name: "Pull requests · C rail · 90 columns", screen: "pulls", variant: "C", keys: [], W: 90, ...at(1, 9) },
];
