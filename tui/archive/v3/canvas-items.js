const CANVAS_COL = 1060;
const CANVAS_ROW = 720;
const at = (col, row) => ({ x: col * CANVAS_COL, y: row * CANVAS_ROW });

const CANVAS_ITEMS = [
  { id: "pull-panes", name: "Pull request · two panes", screen: "pull-panes", keys: [], ...at(0, 0) },
  { id: "pull-panes-file", name: "Pull request · two panes, a file", screen: "pull-panes", keys: ["j", "j", "j", "j", "Enter"], ...at(1, 0) },
];
