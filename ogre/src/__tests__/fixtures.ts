import type {
  RepositoryCardData,
  IssueCardData,
  PullRequestCardData,
  ProfileCardData,
  StringCardData,
  CommitCardData,
  FileCardData,
  TagCardData,
  PipelineCardData,
} from "../validation";

const LONG_TITLE =
  "fix critical memory leak in WebSocket connection handler that causes server crashes under high load conditions in production environments";

export const createRepoData = (avatarUrl: string): RepositoryCardData => ({
  type: "repository",
  repoName: "core",
  ownerHandle: "tangled.org",
  stars: 746,
  pulls: 82,
  issues: 176,
  createdAt: "2026-01-29T00:00:00Z",
  avatarUrl,
  languages: [
    { color: "#00ADD8", percentage: 50 },
    { color: "#e34c26", percentage: 30 },
    { color: "#7e7eff", percentage: 10 },
    { color: "#663399", percentage: 5 },
    { color: "#f1e05a", percentage: 5 },
  ],
});

export const createIssueData = (
  avatarUrl: string,
  overrides?: Partial<IssueCardData>,
): IssueCardData => ({
  type: "issue",
  repoName: "core",
  ownerHandle: "tangled.org",
  authorHandle: "oppi.li",
  avatarUrl,
  authorAvatarUrl: avatarUrl,
  title: "feature request: sync fork button",
  issueNumber: 8,
  status: "open",
  labels: [
    { name: "feature", color: "#4639d6" },
    { name: "help-wanted", color: "#008672" },
    { name: "enhancement", color: "#0052cc" },
  ],
  commentCount: 12,
  reactionCount: 5,
  createdAt: "2026-01-29T00:00:00Z",
  ...overrides,
});

export const createPullRequestData = (
  avatarUrl: string,
  overrides?: Partial<PullRequestCardData>,
): PullRequestCardData => ({
  type: "pullRequest",
  repoName: "core",
  ownerHandle: "tangled.org",
  authorHandle: "oppi.li",
  avatarUrl,
  authorAvatarUrl: avatarUrl,
  title: "add author description to README.md",
  pullRequestNumber: 1,
  status: "open",
  filesChanged: 2,
  additions: 116,
  deletions: 59,
  rounds: 3,
  commentCount: 12,
  reactionCount: 31,
  createdAt: "2026-01-29T00:00:00Z",
  ...overrides,
});

export const createLongTitleIssueData = (
  avatarUrl: string,
  overrides?: Partial<IssueCardData>,
): IssueCardData => ({
  ...createIssueData(avatarUrl),
  title: LONG_TITLE,
  ...overrides,
});

export const createLongTitlePullRequestData = (
  avatarUrl: string,
  overrides?: Partial<PullRequestCardData>,
): PullRequestCardData => ({
  ...createPullRequestData(avatarUrl),
  title: LONG_TITLE,
  ...overrides,
});

export const createProfileData = (
  avatarUrl: string,
  overrides?: Partial<ProfileCardData>,
): ProfileCardData => ({
  type: "profile",
  handle: "oppi.li",
  avatarUrl,
  description:
    "building tangled, a git collaboration platform on atproto. previously: rust, nix, and too many side projects.",
  followers: 1284,
  repos: 42,
  stars: 312,
  activity: [12, 31, 18, 25, 40, 48],
  ...overrides,
});

export const createStringData = (
  avatarUrl: string,
  overrides?: Partial<StringCardData>,
): StringCardData => ({
  type: "string",
  ownerHandle: "oppi.li",
  avatarUrl,
  filename: "mirror.sh",
  description: "mirror a tangled repository to a local bare clone",
  preview: [
    "#!/usr/bin/env bash",
    "set -euo pipefail",
    "",
    'repo="${1:?usage: mirror <repo>}"',
    'remote="git@tangled.org:${repo}"',
    "",
    'git clone --mirror "$remote" "${repo##*/}.git"',
    'cd "${repo##*/}.git"',
    'git remote set-url --push origin "$remote"',
  ],
  lineCount: 10,
  createdAt: "2026-03-14T00:00:00Z",
  ...overrides,
});

export const createCommitData = (
  avatarUrl: string,
  overrides?: Partial<CommitCardData>,
): CommitCardData => ({
  type: "commit",
  repoName: "core",
  ownerHandle: "tangled.org",
  avatarUrl,
  authorHandle: "oppi.li",
  authorAvatarUrl: avatarUrl,
  subject: "appview/pulls: render stacked pull requests in the sidebar",
  shortHash: "4fd9171f",
  filesChanged: 3,
  additions: 128,
  deletions: 41,
  createdAt: "2026-10-18T00:00:00Z",
  ...overrides,
});

export const createFileData = (
  avatarUrl: string,
  overrides?: Partial<FileCardData>,
): FileCardData => ({
  type: "file",
  repoName: "core",
  ownerHandle: "tangled.org",
  avatarUrl,
  path: "appview/pulls/sidebar.go",
  ref: "master",
  lineCount: 214,
  sizeLabel: "6.2 kB",
  ...overrides,
});

export const createTagData = (
  avatarUrl: string,
  overrides?: Partial<TagCardData>,
): TagCardData => ({
  type: "tag",
  repoName: "core",
  ownerHandle: "tangled.org",
  avatarUrl,
  name: "v1.9.0",
  message: "stacked pull requests and faster knots\n\n- render stacked pull requests",
  taggerName: "Anirudh Oppiliappan",
  createdAt: "2026-09-02T00:00:00Z",
  ...overrides,
});

export const createPipelineData = (
  avatarUrl: string,
  overrides?: Partial<PipelineCardData>,
): PipelineCardData => ({
  type: "pipeline",
  repoName: "core",
  ownerHandle: "tangled.org",
  avatarUrl,
  workflow: "build",
  status: "success",
  durationMs: 134000,
  trigger: { kind: "push", ref: "master" },
  shortHash: "4fd9171f",
  createdAt: "2026-10-18T00:00:00Z",
  ...overrides,
});
