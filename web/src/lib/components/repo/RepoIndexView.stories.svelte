<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import repoReadmeRenderedSanitizedHtml from "#lib/bones/repo-readme--rendered-sanitized-html.bones.json";
	import repoRepoindexviewPanelSkeletonFixture from "#lib/bones/repo-repoindexview--panel-skeleton-fixture.bones.json";
	import { sectionData } from "#lib/api/repoIndex.ts";
	import type { loadRepoIndex } from "#lib/server/repoIndex.ts";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
	import type { BranchSummary, RepoInfo, TreeEntrySummary } from "#lib/components/repo/types.ts";

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "alice.test",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		private: false,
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

	const failed = { status: "failed" } as const;
	const readme = { filename: "README.md", contents: "# tangled" };

	const content: IndexContent = {
		ref: "main",
		availability: "ok",
		files: sectionData({
			entries: [
				{ name: "src", kind: "directory" as const, size: 0 },
				{ name: "README.md", kind: "file" as const, size: 512 }
			],
			readme
		}),
		commits: sectionData(commits),
		tagsByCommit: {},
		totalCommits: 42,
		branches: sectionData([
			{
				name: "main",
				hash: "0123456789abcdef0123456789abcdef01234567",
				when: "2026-07-28T09:00:00Z",
				isDefault: true
			}
		]),
		totalBranches: 1,
		tags: sectionData([{ name: "v1.0.0", commitHash: "0123456789abcdef" }]),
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
	const skeletonFiles: TreeEntrySummary[] = [
		{ name: "api", kind: "directory", size: 0 },
		{ name: "appview", kind: "directory", size: 0 },
		{ name: "bobbin", kind: "directory", size: 0 },
		{ name: "cmd", kind: "directory", size: 0 },
		{ name: "crates", kind: "directory", size: 0 },
		{ name: "docs", kind: "directory", size: 0 },
		{ name: "knotserver", kind: "directory", size: 0 },
		{ name: "lexicons", kind: "directory", size: 0 },
		{ name: "nix", kind: "directory", size: 0 },
		{ name: "ogre", kind: "directory", size: 0 },
		{ name: "spindle", kind: "directory", size: 0 },
		{ name: "sqlite", kind: "directory", size: 0 },
		{ name: "types", kind: "directory", size: 0 },
		{ name: "web", kind: "directory", size: 0 },
		{ name: ".gitignore", kind: "file", size: 142 },
		{ name: "AGENTS.md", kind: "file", size: 1842 },
		{ name: "Cargo.lock", kind: "file", size: 96430 },
		{ name: "Cargo.toml", kind: "file", size: 1204 },
		{ name: "LICENSE", kind: "file", size: 1067 },
		{ name: "README.md", kind: "file", size: 4280 },
		{ name: "buf.yaml", kind: "file", size: 331 },
		{ name: "flake.lock", kind: "file", size: 12048 },
		{ name: "flake.nix", kind: "file", size: 5327 },
		{ name: "go.mod", kind: "file", size: 1860 },
		{ name: "go.sum", kind: "file", size: 41122 },
		{ name: "rust-toolchain.toml", kind: "file", size: 208 }
	];
	const skeletonCommits = Array.from({ length: 10 }, (_, index) => {
		const commit = commits[index % commits.length]!;
		const prefix = String(index).repeat(8);
		return { ...commit, hash: `${prefix}${commit.hash}`.slice(0, 40), shortHash: prefix };
	});
	const skeletonBranches: BranchSummary[] = [
		{
			name: "main",
			hash: skeletonCommits[0]!.hash,
			when: skeletonCommits[0]!.when,
			isDefault: true
		}
	];
	const skeletonReadme = `# Tangled

A social-enabled git collaboration platform built on atproto. Tangled connects repositories, issues, pull requests, and continuous integration without giving one forge control of the network.

## Development

The web client, appview, knot, spindle, and bobbin live together so protocol and interface changes can be tested as one system.
`;
	const skeletonContent: Partial<IndexContent> = {
		files: sectionData({ entries: skeletonFiles, readme }),
		commits: sectionData(skeletonCommits),
		branches: sectionData(skeletonBranches),
		totalBranches: skeletonBranches.length,
		tags: sectionData([]),
		totalTags: 0,
		refs: { branches: ["main"], tags: [] }
	};
	const skeletonData = indexData({
		...skeletonContent,
		files: sectionData({
			entries: skeletonFiles,
			readme: { filename: "README.md", contents: skeletonReadme }
		})
	});
	const panelSkeletonData = indexData({
		...skeletonContent,
		files: sectionData({ entries: skeletonFiles, readme: null })
	});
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
			files: failed,
			commits: failed,
			tagsByCommit: {},
			totalCommits: undefined,
			branches: sectionData([]),
			totalBranches: 0,
			tags: sectionData([]),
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
			pipelineStatuses: pipelinesByCommitHash(commits.map((commit) => commit.hash))
		}
	});
</script>

<Story name="Populated repository" />
<Story name="Not synced yet" args={{ data: indexData({ availability: "not-synced" }) }} />
<Story
	name="Failed to load while syncing"
	args={{ data: indexData({ availability: "error" }), syncing: true }}
	play={async ({ canvasElement }) => {
		await expect(await within(canvasElement).findByRole("alert")).toBeVisible();
	}}
/>
<Story
	name="Files and branches failed to load"
	args={{
		data: indexData({
			files: failed,
			branches: failed,
			totalBranches: undefined,
			refs: { branches: undefined, tags: ["v1.0.0"] }
		})
	}}
	play={async ({ canvas }) => {
		await expect(
			await canvas.findByText("Could not load files. Try again in a moment.")
		).toBeVisible();
		await expect(
			canvas.getByText("Could not load branches. Try again in a moment.")
		).toBeVisible();
		await expect(canvas.getByText(commits[0]!.subject)).toBeVisible();
		await expect(canvas.queryByText("This is an empty repository.")).not.toBeInTheDocument();
	}}
/>
<Story
	name="Commits and tags failed to load"
	args={{
		data: indexData({
			commits: failed,
			tags: failed,
			totalTags: undefined,
			refs: { branches: ["main"], tags: undefined }
		})
	}}
	play={async ({ canvas }) => {
		await expect(
			await canvas.findByText("Could not load commits. Try again in a moment.")
		).toBeVisible();
		await expect(canvas.getByText("Could not load tags. Try again in a moment.")).toBeVisible();
		await expect(canvas.getByRole("link", { name: "README.md" })).toBeVisible();
	}}
/>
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
			expect(canvas.getByText("This repository is still being imported...")).toBeVisible()
		);
		expect(canvas.queryByText("This is an empty repository.")).toBeNull();
	}}
/>
<Story
	name="Private, still syncing"
	args={{ repo: { ...repo, private: true }, syncing: Promise.resolve(true) }}
	play={async ({ canvas }) => {
		await expect(
			await canvas.findByText("This repository is still being synced...")
		).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "README.md" })).toBeNull();
		await expect(canvas.queryByText(commits[0]!.subject)).toBeNull();
	}}
/>
<Story
	name="Private, synced"
	args={{ repo: { ...repo, private: true }, syncing: Promise.resolve(false) }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByRole("link", { name: "README.md" })).toBeVisible();
		await expect(canvas.queryByText(/still being synced/)).toBeNull();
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
<Story
	name="Clamped file tree"
	args={{
		data: indexData({
			files: sectionData({
				entries: Array.from({ length: 100 }, (_, i) => ({
					name: `file-${i}.txt`,
					kind: "file",
					size: 0
				})),
				readme: null
			})
		})
	}}
	play={async ({ canvas, canvasElement, userEvent }) => {
		const summary = await canvas.findByText("Show all", { selector: "summary" });
		const last = "file-99.txt";
		await expect(canvasElement.textContent).not.toContain(last);
		const first = canvas.getByRole("link", { name: "file-0.txt" });
		await userEvent.click(summary);
		await expect(await canvas.findByRole("link", { name: last })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "file-0.txt" })).toBe(first);
	}}
/>
<Story name="Panel skeleton fixture" args={{ data: panelSkeletonData }} />
<Story
	name="Stable skeleton transition"
	args={{ data: stableTransitionData }}
	play={async ({ canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.querySelectorAll(".bone-pulse").length).toBeGreaterThan(0)
		);
		const expectedHeight =
			repoRepoindexviewPanelSkeletonFixture.breakpoints["1024"].height +
			16 +
			repoReadmeRenderedSanitizedHtml.breakpoints["1024"].height;
		const before = canvasElement.getBoundingClientRect().height;
		const readmeBefore = canvasElement
			.querySelector<HTMLElement>('[aria-hidden="true"].mt-md')
			?.getBoundingClientRect();
		await expect(before).toBe(expectedHeight);
		await expect(readmeBefore).toBeDefined();

		releasePanel();
		const canvas = within(canvasElement);
		const panel = await canvas.findByText("Commits");
		let readmeAfter = await canvas.findByTestId("renderedMarkdownBody");
		while (readmeAfter.parentElement && !readmeAfter.parentElement.contains(panel))
			readmeAfter = readmeAfter.parentElement;
		await waitFor(() =>
			expect(
				Math.abs(readmeAfter.getBoundingClientRect().top - readmeBefore!.top)
			).toBeLessThanOrEqual(1)
		);
	}}
/>
<Story name="Empty repository" asChild parameters={{ auth: false }}>
	<RepoIndexView {repo} data={emptyData} bobbinUrl="https://bobbin.example.test" />
</Story>
<Story
	name="Waiting for refs"
	args={{ repo: { ...repo, git: undefined }, data: noGitData }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(await canvas.findByRole("status")).toBeVisible();
	}}
/>
