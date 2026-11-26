const CANVAS_COL = 1060;
const CANVAS_ROW = 720;
const at = (col, row) => ({ x: col * CANVAS_COL, y: row * CANVAS_ROW });
const j = (n) => Array(n).fill("j");
const PULL_DIFF = ["3", "Tab", "Enter", "d", ...j(18)];

const CANVAS_ITEMS = [
  { id: "repos-yours", name: "Repos · yours", layout: 1, size: "120x36", keys: [], ...at(0, 0) },
  { id: "repo-remote-files", name: "Repository · remote files", layout: 1, size: "120x36", keys: ["Tab", "Tab", "Tab", "o", "Enter"], ...at(1, 0) },
  { id: "file-readme", name: "File · README", layout: 1, size: "120x36", keys: ["Enter", "G", "Enter"], ...at(2, 0) },
  { id: "clone-dialog", name: "Clone dialog", layout: 1, size: "120x36", keys: ["j", "j", "c"], ...at(3, 0) },

  { id: "issues-on-your-repos", name: "Issues · on your repos", layout: 1, size: "120x36", keys: ["2", "Tab", "Tab"], ...at(0, 1) },
  { id: "issue-discussion", name: "Issue · discussion", layout: 1, size: "120x36", keys: ["2", "Tab", "Enter"], ...at(1, 1) },
  { id: "issue-new", name: "New issue · form", layout: 1, size: "120x36", keys: ["2", "n"], ...at(2, 1) },
  { id: "commit-diff", name: "Commit · diff", layout: 1, size: "120x36", keys: ["Enter", "Tab", "Enter"], ...at(3, 1) },

  { id: "pulls-participating", name: "Pulls · participating", layout: 1, size: "120x36", keys: ["3", "Tab"], ...at(0, 2) },
  { id: "pull-overview", name: "Pull · overview", layout: 1, size: "120x36", keys: ["3", "Tab", "Enter"], ...at(1, 2) },
  { id: "pull-diff-comment", name: "Pull · diff with line comment", layout: 1, size: "120x36", keys: PULL_DIFF, ...at(2, 2) },
  { id: "pull-checks-blocked", name: "Pull · checks waiting for approval", layout: 1, size: "120x36", keys: ["3", "Tab", "Tab", "j", "j", "Enter", "Tab", "Tab", "Tab"], ...at(3, 2) },
  { id: "pull-new", name: "New pull · form", layout: 1, size: "120x36", keys: ["3", "n"], ...at(4, 2) },

  { id: "pipelines-all", name: "Pipelines · all runs", layout: 1, size: "120x36", keys: ["4"], ...at(0, 3) },
  { id: "pipeline-failing-log", name: "Pipeline · failing log", layout: 1, size: "120x36", keys: ["4", "Enter"], ...at(1, 3) },
  { id: "pipeline-running-log", name: "Pipeline · running log", layout: 1, size: "120x36", keys: ["4", "j", "Enter", "f"], ...at(2, 3) },

  { id: "notifications-unread", name: "Notifications · unread", layout: 1, size: "120x36", keys: ["5"], ...at(0, 4) },
  { id: "command-menu", name: "Command menu", layout: 1, size: "120x36", keys: ["C-k", "p", "u", "l", "l"], ...at(1, 4) },
  { id: "keys-panel", name: "Keys panel · pull diff", layout: 1, size: "120x36", keys: ["3", "Tab", "Enter", "d", "?"], ...at(2, 4) },

  { id: "compare-pull-diff-layout-1", name: "Pull diff · layout 1 side switcher", layout: 1, size: "120x36", keys: PULL_DIFF, ...at(0, 5) },
  { id: "compare-pull-diff-layout-2", name: "Pull diff · layout 2 top switcher", layout: 2, size: "120x36", keys: PULL_DIFF, ...at(1, 5) },
  { id: "compare-pull-diff-layout-3", name: "Pull diff · layout 3 side switcher and tabs", layout: 3, size: "120x36", keys: PULL_DIFF, ...at(2, 5) },

  { id: "modern-repos-yours", name: "Modern · repos", layout: 1, skin: "modern", size: "120x36", keys: [], ...at(0, 6) },
  { id: "modern-pull-overview", name: "Modern · pull overview", layout: 1, skin: "modern", size: "120x36", keys: ["3", "Tab", "Enter"], ...at(1, 6) },
  { id: "modern-pull-diff", name: "Modern · pull diff with line comment", layout: 1, skin: "modern", size: "120x36", keys: PULL_DIFF, ...at(2, 6) },
  { id: "modern-pipeline-failing-log", name: "Modern · pipeline failing log", layout: 1, skin: "modern", size: "120x36", keys: ["4", "Enter"], ...at(3, 6) },
  { id: "modern-command-menu", name: "Modern · command menu", layout: 1, skin: "modern", size: "120x36", keys: ["C-k", "p", "u", "l", "l"], ...at(4, 6) },

  { id: "modern-pull-diff-layout-2", name: "Modern · pull diff · layout 2 top switcher", layout: 2, skin: "modern", size: "120x36", keys: PULL_DIFF, ...at(0, 7) },
  { id: "modern-pull-diff-layout-3", name: "Modern · pull diff · layout 3 side switcher and tabs", layout: 3, skin: "modern", size: "120x36", keys: PULL_DIFF, ...at(1, 7) },
  { id: "modern-notifications", name: "Modern · notifications", layout: 1, skin: "modern", size: "120x36", keys: ["5"], ...at(2, 7) },
  { id: "modern-new-issue", name: "Modern · new issue form", layout: 1, skin: "modern", size: "120x36", keys: ["2", "n"], ...at(3, 7) },
];
