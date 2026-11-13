<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import repoReadmeRenderedMarkdown from "#lib/bones/repo-readme--rendered-markdown.bones.json";
	import repoRepoindexviewPanelSkeletonFixture from "#lib/bones/repo-repoindexview--panel-skeleton-fixture.bones.json";
	import type { loadRepoIndex } from "#lib/server/repoIndex.ts";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "alice.test",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		git: { defaultBranch: "main", isEmpty: false }
	};

	const commits = [
		{
			hash: "0123456789abcdef0123456789abcdef01234567",
			shortHash: "01234567",
			subject: "add the repository index",
			body: "",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-07-28T09:00:00Z"
		},
		{
			hash: "89abcdef0123456789abcdef0123456789abcdef",
			shortHash: "89abcdef",
			subject: "sort tree entries with directories first",
			body: "",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-07-27T17:20:00Z"
		},
		{
			hash: "456789abcdef0123456789abcdef0123456789ab",
			shortHash: "456789ab",
			subject: "drop the unused ref cache",
			body: "",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-07-27T11:05:00Z"
		}
	];

	type IndexData = Awaited<ReturnType<typeof loadRepoIndex>>;
	type IndexContent = NonNullable<Awaited<IndexData["content"]>>;

	const content: IndexContent = {
		ref: "main",
		availability: "ok",
		files: [
			{ name: "src", kind: "directory" as const, size: 0 },
			{ name: "README.md", kind: "file" as const, size: 512 }
		],
		readme: { filename: "README.md", contents: "# tangled" },
		commits,
		tagsByCommit: {},
		totalCommits: 42,
		branches: [
			{
				name: "main",
				hash: "0123456789abcdef0123456789abcdef01234567",
				when: "2026-07-28T09:00:00Z",
				isDefault: true
			}
		],
		totalBranches: 1,
		tags: [{ name: "v1.0.0", commitHash: "0123456789abcdef" }],
		totalTags: 1,
		refs: { branches: ["main"], tags: ["v1.0.0"] }
	};

	const indexData = (
		overrides: Partial<IndexContent> = {},
		streamed: Partial<Pick<IndexData, "languages">> = {}
	): IndexData => ({
		ref: "main",
		content: Promise.resolve({ ...content, ...overrides }),
		languages:
			streamed.languages ??
			Promise.resolve([
				{ name: "TypeScript", size: 286720, percentage: 70, share: 70 },
				{ name: "Svelte", size: 122880, percentage: 30, share: 30 }
			]),
		importStatus: Promise.resolve(null)
	});

	const data = indexData();
	// the tree column has to reach the bottom of the commit column, or the grid
	// stretches it and the skeleton shows a hole under the last row
	const skeletonFiles: IndexContent["files"] = [
		...[
			".air",
			".cargo",
			".config",
			".tangled",
			"api",
			"avatar",
			"blog",
			"bobbin",
			"camo",
			"cilogs",
			"cmd",
			"crates",
			"crypto",
			"deliberi",
			"docs",
			"e2e",
			"email-did",
			"filetree",
			"gitclient",
			"gitutil",
			"hostutil",
			"ico",
			"icons",
			"idresolver",
			"jetstream",
			"jobs",
			"knot2",
			"knotfeed",
			"knotmirror",
			"lexicons",
			"nix",
			"spindle",
			"web"
		].map((name) => ({ name, kind: "directory" as const, size: 0 })),
		...[
			".gitignore",
			"Cargo.lock",
			"Cargo.toml",
			"LICENSE",
			"flake.lock",
			"flake.nix",
			"go.mod",
			"readme.md"
		].map((name) => ({ name, kind: "file" as const, size: 1024 }))
	].map((entry, index) => ({
		...entry,
		lastCommitHash: commits[0]!.hash,
		lastCommitMessage: commits[index % commits.length]!.subject,
		lastCommitWhen: ["2026-07-14T09:00:00Z", "2026-05-28T09:00:00Z", "2026-07-27T09:00:00Z"][
			index % 3
		]
	}));
	const skeletonCommits = Array.from({ length: 3 }, (_, index) => {
		const commit = commits[index % commits.length]!;
		const prefix = String(index).repeat(8);
		return { ...commit, hash: `${prefix}${commit.hash}`.slice(0, 40), shortHash: prefix };
	});
	const skeletonBranches: IndexContent["branches"] = [
		{
			name: "master",
			hash: skeletonCommits[0]!.hash,
			when: skeletonCommits[0]!.when,
			isDefault: true
		},
		{
			name: "eti/ticket-events",
			hash: skeletonCommits[1]!.hash,
			when: skeletonCommits[1]!.when,
			isDefault: false
		},
		{
			name: "sl/knot-v1.21",
			hash: skeletonCommits[2]!.hash,
			when: skeletonCommits[2]!.when,
			isDefault: false
		}
	];
	const skeletonTags: IndexContent["tags"] = [
		"v1.20.0",
		"v1.16.1-alpha",
		"v1.16.0-alpha",
		"v1.15.0-alpha",
		"v1.14.1-alpha"
	].map((name, index) => ({ name, commitHash: skeletonCommits[index % 3]!.hash }));
	const skeletonLanguages = [
		["Rust", 38],
		["Go", 25],
		["TypeScript", 16],
		["Svelte", 12],
		["Nix", 7],
		["CSS", 0.6],
		["Shell", 0.4],
		["HTML", 0.3],
		["SQL", 0.3],
		["JavaScript", 0.2],
		["Just", 0.1],
		["Dockerfile", 0.1]
	].map(([name, share]) => ({
		name: name as string,
		size: Math.round((share as number) * 1000),
		percentage: share as number,
		share: share as number
	}));
	const skeletonReadme = `# Tangled

A social-enabled git collaboration platform built on atproto. Tangled connects repositories, issues, pull requests, and continuous integration without giving one forge control of the network.

## Development

The web client, appview, knot, spindle, and bobbin live together so protocol and interface changes can be tested as one system.
`;
	const skeletonContent: Partial<IndexContent> = {
		files: skeletonFiles,
		commits: skeletonCommits,
		branches: skeletonBranches,
		totalBranches: 575,
		tags: skeletonTags,
		totalTags: 32,
		totalCommits: 6500,
		refs: {
			branches: skeletonBranches.map((branch) => branch.name),
			tags: skeletonTags.map((tag) => tag.name)
		}
	};
	const skeletonData = indexData(
		{ ...skeletonContent, readme: { filename: "README.md", contents: skeletonReadme } },
		{ languages: Promise.resolve(skeletonLanguages) }
	);
	const panelSkeletonData = indexData(
		{ ...skeletonContent, readme: null },
		{ languages: Promise.resolve(skeletonLanguages) }
	);
	let releasePanel!: () => void;
	const stableTransitionData: IndexData = {
		...indexData(),
		content: new Promise<IndexContent>((resolve) => {
			releasePanel = () => resolve({ ...content, ...skeletonContent });
		})
	};
	const emptyData = indexData(
		{
			availability: "empty",
			files: [],
			readme: null,
			commits: [],
			tagsByCommit: {},
			totalCommits: 0,
			branches: [],
			totalBranches: 0,
			tags: [],
			totalTags: 0,
			refs: { branches: [], tags: [] }
		},
		{ languages: Promise.resolve([]) }
	);

	const noGitData: IndexData = { ...indexData(), content: Promise.resolve(null) };

	const { Story } = defineMeta({
		title: "Repo/RepoIndexView",
		component: RepoIndexView,
		tags: ["autodocs"],
		args: {
			repo,
			data,
			bobbinUrl: "https://bobbin.example.test",
			pipelineStatuses: Promise.resolve(
				pipelinesByCommitHash(commits.map((commit) => commit.hash))
			)
		}
	});
</script>

<Story name="Populated repository" />
<Story name="Not synced yet" args={{ data: indexData({ availability: "not-synced" }) }} />
<Story name="Failed to load" args={{ data: indexData({ availability: "error" }) }} />
<Story
	name="Importing repository"
	args={{
		repo: { ...repo, importSource: "GitHub" },
		data: emptyData,
		importStatus: { content: "fetching", source: "GitHub" }
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(
				canvas.getByText(
					"This repository is still importing from GitHub. Its content will appear here as it lands."
				)
			).toBeVisible()
		);
		expect(canvas.queryByText("This is an empty repository.")).toBeNull();
	}}
/>
<Story
	name="Import failed"
	args={{
		repo: { ...repo, importSource: "GitHub" },
		data: emptyData,
		importStatus: { content: "failed", source: "GitHub" }
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(canvas.getByText("The import from GitHub failed.")).toBeVisible()
		);
		expect(canvas.getByText("Ask your knot operator for support.")).toBeVisible();
		expect(canvas.queryByText("This is an empty repository.")).toBeNull();
	}}
/>
<Story name="Skeleton fixture" args={{ data: skeletonData }} />
<Story name="Panel skeleton fixture" args={{ data: panelSkeletonData }} />
<Story
	name="Stable skeleton transition"
	args={{ data: stableTransitionData }}
	play={async ({ canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.querySelectorAll(".bone-shimmer").length).toBeGreaterThan(0)
		);
		const expectedHeight =
			repoRepoindexviewPanelSkeletonFixture.breakpoints["1024"].height +
			16 +
			repoReadmeRenderedMarkdown.breakpoints["1024"].height;
		const before = canvasElement.getBoundingClientRect().height;
		const readmeBefore = canvasElement
			.querySelector<HTMLElement>('[aria-hidden="true"].mt-md')
			?.getBoundingClientRect();
		await expect(before).toBe(expectedHeight);
		await expect(readmeBefore).toBeDefined();

		releasePanel();
		const canvas = within(canvasElement);
		await canvas.findByText("Commits");
		await waitFor(() =>
			expect(
				Math.abs(canvasElement.getBoundingClientRect().height - before)
			).toBeLessThanOrEqual(1)
		);
		const readmeAfter = canvasElement
			.querySelector<HTMLElement>('[aria-hidden="true"].mt-md')
			?.getBoundingClientRect();
		await expect(readmeAfter).toBeDefined();
		await expect(Math.abs(readmeAfter!.top - readmeBefore!.top)).toBeLessThanOrEqual(1);
		await expect(Math.abs(readmeAfter!.height - readmeBefore!.height)).toBeLessThanOrEqual(1);
	}}
/>
<Story name="Empty repository" asChild parameters={{ auth: false }}>
	<RepoIndexView {repo} data={emptyData} bobbinUrl="https://bobbin.example.test" />
</Story>
<Story
	name="No git"
	args={{ repo: { ...repo, git: undefined }, data: noGitData }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(
				canvas.getByText(
					"This repository doesn't support git. You can still create issues."
				)
			).toBeVisible()
		);
		expect(canvas.queryByText("Commits")).toBeNull();
	}}
/>
