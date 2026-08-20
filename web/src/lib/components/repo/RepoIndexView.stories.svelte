<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { loadRepoIndex } from "$lib/api/repoIndex";
	import { pipelinesByCommitHash } from "$fixtures/pipelines";
	import RepoIndexView from "./RepoIndexView.svelte";
	import type { RepoInfo } from "./types";

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "dawn",
		repoDid: "did:plc:repo",
		knot: "knot1.tangled.sh",
		defaultBranch: Promise.resolve("main")
	};

	const commits = [
		{
			hash: "0123456789abcdef0123456789abcdef01234567",
			shortHash: "01234567",
			subject: "add the repository index",
			body: "",
			authorName: "dawn",
			authorEmail: "dawn@example.test",
			when: "2026-07-28T09:00:00Z"
		},
		{
			hash: "89abcdef0123456789abcdef0123456789abcdef",
			shortHash: "89abcdef",
			subject: "sort tree entries with directories first",
			body: "",
			authorName: "dawn",
			authorEmail: "dawn@example.test",
			when: "2026-07-27T17:20:00Z"
		},
		{
			hash: "456789abcdef0123456789abcdef0123456789ab",
			shortHash: "456789ab",
			subject: "drop the unused ref cache",
			body: "",
			authorName: "dawn",
			authorEmail: "dawn@example.test",
			when: "2026-07-27T11:05:00Z"
		}
	];

	type IndexData = Awaited<ReturnType<typeof loadRepoIndex>>;
	type IndexContent = Awaited<IndexData["content"]>;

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
		tags: [{ name: "v1.0.0", hash: "abcdef0123456789", commitHash: "0123456789abcdef" }],
		totalTags: 1,
		refs: { branches: ["main"], tags: ["v1.0.0"], capped: false }
	};

	const indexData = (
		overrides: Partial<IndexContent> = {},
		streamed: Partial<Pick<IndexData, "languages" | "readmeHtml">> = {}
	): IndexData => ({
		ref: "main",
		content: Promise.resolve({ ...content, ...overrides }),
		languages:
			streamed.languages ??
			Promise.resolve([
				{ name: "TypeScript", percentage: 70, share: 70 },
				{ name: "Svelte", percentage: 30, share: 30 }
			]),
		readmeHtml: streamed.readmeHtml ?? Promise.resolve("<h1>tangled</h1>")
	});

	const data = indexData();
	const cappedData = indexData({
		totalBranches: 100,
		totalTags: 100,
		refs: { ...content.refs, capped: true }
	});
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
			refs: { branches: [], tags: [], capped: false }
		},
		{ languages: Promise.resolve([]), readmeHtml: Promise.resolve(null) }
	);

	const { Story } = defineMeta({
		title: "Repo/RepoIndexView",
		component: RepoIndexView,
		tags: ["autodocs"],
		args: {
			repo,
			data,
			bobbinUrl: "https://bobbin.example.test",
			// every third commit is left without a run, so all three cases show
			pipelineStatuses: Promise.resolve(
				pipelinesByCommitHash(commits.map((commit) => commit.hash))
			)
		}
	});
</script>

<Story name="Populated repository" />
<Story name="Reference counts are lower bounds" args={{ data: cappedData }} />
<Story name="Knot needs upgrade" args={{ data: indexData({ availability: "needs-upgrade" }) }} />
<Story name="Knot is unreachable" args={{ data: indexData({ availability: "unreachable" }) }} />
<Story name="Empty repository" asChild parameters={{ auth: false }}>
	<RepoIndexView {repo} data={emptyData} bobbinUrl="https://bobbin.example.test" />
</Story>
