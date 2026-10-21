import { h } from "preact";
import iconNodes from "lucide-static/icon-nodes.json";

interface IconProps {
  size?: number;
  color?: string;
  strokeWidth?: number;
}

type IconNodeEntry = [string, Record<string, string | number>];

function createIcon(name: string) {
  const nodes = (iconNodes as unknown as Record<string, IconNodeEntry[]>)[name];
  if (!nodes) throw new Error(`Icon "${name}" not found`);

  return function Icon({
    size = 24,
    color = "currentColor",
    strokeWidth = 2,
  }: IconProps = {}) {
    return h(
      "svg",
      {
        xmlns: "http://www.w3.org/2000/svg",
        width: size,
        height: size,
        viewBox: "0 0 24 24",
        fill: "none",
        stroke: color,
        strokeWidth,
        strokeLinecap: "round" as const,
        strokeLinejoin: "round" as const,
      },
      nodes.map(([tag, attrs], i) => h(tag, { key: i, ...attrs })),
    );
  };
}

export const Star = createIcon("star");
export const GitPullRequest = createIcon("git-pull-request");
export const GitMerge = createIcon("git-merge");
export const CircleDot = createIcon("circle-dot");
export const Calendar = createIcon("calendar");
export const MessageSquare = createIcon("message-square");
export const Ban = createIcon("ban");
export const FaceSlightlySmilingPlus = createIcon("face-slightly-smiling-plus");
export const FileDiff = createIcon("file-diff");
export const RefreshCw = createIcon("refresh-cw");
export const GitCommitHorizontal = createIcon("git-commit-horizontal");
export const GitBranch = createIcon("git-branch");
export const FileCode = createIcon("file-code");
export const Users = createIcon("users");
export const User = createIcon("user");
export const FolderGit2 = createIcon("folder-git-2");
export const LineSquiggle = createIcon("line-squiggle");
export const Timer = createIcon("timer");
export const CircleCheck = createIcon("circle-check");
export const CircleX = createIcon("circle-x");
export const CircleDashed = createIcon("circle-dashed");
export const Loader = createIcon("loader");
export const Play = createIcon("play");
export const Code = createIcon("code");

export type LucideIcon = typeof Star;
