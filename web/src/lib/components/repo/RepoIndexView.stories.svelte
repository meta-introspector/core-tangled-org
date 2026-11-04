<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import type { Settled } from "#lib/api/load.ts";
	import type { loadRepoIndex } from "#lib/server/repoIndex.ts";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import {
		skeletonIndexContent,
		skeletonReadme
	} from "#lib/components/repo/RepoIndexPanel.samples.ts";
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

	type IndexData = Settled<Awaited<ReturnType<typeof loadRepoIndex>>>;
	type IndexContent = NonNullable<Awaited<IndexData["content"]>>;

	const content: IndexContent = {
		ref: "main",
		availability: "ok",
		files: [
			{ name: "src", kind: "directory" as const, size: 0 },
			{ name: "README.md", kind: "file" as const, size: 512 }
		],
		readme: { filename: "README.md" },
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
		streamed: Partial<Pick<IndexData, "languages" | "readmeBody">> = {}
	): IndexData => ({
		ref: "main",
		content: { ...content, ...overrides },
		languages:
			streamed.languages ??
			Promise.resolve([
				{ name: "TypeScript", size: 286720, percentage: 70, share: 70 },
				{ name: "Svelte", size: 122880, percentage: 30, share: 30 }
			]),
		readmeBody:
			streamed.readmeBody ?? Promise.resolve({ html: "<h1>tangled</h1>", contents: "" }),
		importStatus: Promise.resolve(null)
	});

	const data = indexData();
	const skeletonData = indexData(skeletonIndexContent, {
		readmeBody: Promise.resolve({ html: skeletonReadme, contents: "" })
	});
	const panelSkeletonData = indexData(
		{ ...skeletonIndexContent, readme: null },
		{ readmeBody: Promise.resolve({ html: null, contents: "" }) }
	);
	let releasePanel!: () => void;
	const stableTransitionData: IndexData = {
		...indexData({}, { readmeBody: new Promise(() => {}) }),
		content: new Promise<IndexContent>((resolve) => {
			releasePanel = () => resolve(skeletonIndexContent);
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
		{
			languages: Promise.resolve([]),
			readmeBody: Promise.resolve({ html: null, contents: "" })
		}
	);

	const noGitData: IndexData = { ...indexData(), content: null };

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
		const reveals = () => canvasElement.querySelectorAll<HTMLElement>("[skullet-reveal]");
		await waitFor(() => expect(reveals().length).toBe(2));
		const before = canvasElement.getBoundingClientRect().height;
		const readmeBefore = reveals()[1]!.getBoundingClientRect();

		releasePanel();
		const canvas = within(canvasElement);
		await canvas.findByText("Commits");
		await waitFor(() =>
			expect(
				Math.abs(canvasElement.getBoundingClientRect().height - before)
			).toBeLessThanOrEqual(1)
		);
		const readmeAfter = reveals()[reveals().length - 1]!.getBoundingClientRect();
		await expect(Math.abs(readmeAfter.top - readmeBefore.top)).toBeLessThanOrEqual(1);
		await expect(Math.abs(readmeAfter.height - readmeBefore.height)).toBeLessThanOrEqual(1);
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
