import type { IndexContent, IndexLanguages } from "#lib/components/repo/RepoIndexPanel.svelte";
import type { GitRepoInfo } from "#lib/components/repo/types.ts";
import { BRANCH_LIMIT, COMMIT_LIMIT, TAG_LIMIT } from "#lib/api/repoIndex.ts";
import type { ReadmeBody } from "#lib/server/repoIndex.ts";

export const skeletonRepo: GitRepoInfo = {
	uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
	rkey: "3jzrepo",
	name: "tangled",
	ownerDid: "did:plc:owner",
	ownerHandle: "alice.test",
	repoDid: "did:plc:repo",
	knot: "knot1.tangled.sh",
	git: { defaultBranch: "main", isEmpty: false }
};

const subjects = [
	"knot/xrpc: time out a spindle push that hangs and cap how many go out at once",
	"appview/pulls: keep the source branch picker open while its refs reload",
	"web/repo: sort tree entries with directories first and files after them"
];

export const skeletonCommits: IndexContent["commits"] = Array.from(
	{ length: COMMIT_LIMIT },
	(_, index) => {
		const prefix = String(index).repeat(8);
		return {
			hash: `${prefix}0123456789abcdef0123456789abcdef`.slice(0, 40),
			shortHash: prefix,
			subject: subjects[index % subjects.length]!,
			body: "",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-07-28T09:00:00Z"
		};
	}
);

const directories = [
	"api",
	"appview",
	"bobbin",
	"cmd",
	"crates",
	"docs",
	"knotserver",
	"lexicons",
	"nix",
	"ogre",
	"spindle",
	"sqlite",
	"types",
	"web"
];
const files: [string, number][] = [
	[".gitignore", 142],
	["AGENTS.md", 1842],
	["Cargo.lock", 96430],
	["Cargo.toml", 1204],
	["LICENSE", 1067],
	["README.md", 4280],
	["buf.yaml", 331],
	["flake.lock", 12048],
	["flake.nix", 5327],
	["go.mod", 1860],
	["go.sum", 41122],
	["rust-toolchain.toml", 208]
];

const branchNames = [
	"main",
	"fix/push-timeouts",
	"web/profile-activity",
	"ci/cache-nix",
	"docs/self-hosting"
];

const skeletonBranches: IndexContent["branches"] = Array.from(
	{ length: BRANCH_LIMIT },
	(_, index) => ({
		name: branchNames[index % branchNames.length]!,
		hash: skeletonCommits[index % skeletonCommits.length]!.hash,
		when: skeletonCommits[0]!.when,
		isDefault: index === 0
	})
);

const skeletonTags: IndexContent["tags"] = Array.from({ length: TAG_LIMIT }, (_, index) => ({
	name: `v1.${20 - index}.0`,
	commitHash: skeletonCommits[index % skeletonCommits.length]!.hash,
	when: skeletonCommits[0]!.when
}));

export const skeletonIndexContent: IndexContent = {
	ref: "main",
	availability: "ok",
	files: [
		...directories.map((name) => ({ name, kind: "directory" as const, size: 0 })),
		...files.map(([name, size]) => ({ name, kind: "file" as const, size }))
	],
	readme: { filename: "README.md" },
	commits: skeletonCommits,
	tagsByCommit: {},
	totalCommits: 42,
	branches: skeletonBranches,
	totalBranches: 128,
	tags: skeletonTags,
	totalTags: 32,
	refs: {
		branches: skeletonBranches.map((branch) => branch.name),
		tags: skeletonTags.map((tag) => tag.name)
	}
};

export const skeletonLanguages: IndexLanguages = [
	{ name: "TypeScript", size: 286720, percentage: 70, share: 70 },
	{ name: "Svelte", size: 122880, percentage: 30, share: 30 }
];

export const skeletonReadme = `
	<h1>Tangled</h1>
	<p>A social-enabled git collaboration platform built on atproto. Tangled connects repositories, issues, pull requests, and continuous integration without giving one forge control of the network.</p>
	<h2>Development</h2>
	<p>The web client, appview, knot, spindle, and bobbin live together so protocol and interface changes can be tested as one system.</p>
`;

export const skeletonReadmeBody: ReadmeBody = { html: skeletonReadme, contents: "" };
