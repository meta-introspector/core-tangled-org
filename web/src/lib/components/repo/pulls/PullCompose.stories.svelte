<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import PullCompose from "#lib/components/repo/pulls/PullCompose.svelte";
	import PullComposeRoute from "#routes/[handle]/[repo]/pulls/new/+page.svelte";
	import type { ComponentProps } from "svelte";
	import type { ComposeData } from "#lib/api/pullCompose.ts";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";
	import {
		base,
		bobbinUrl,
		mockPullFetch,
		pullCommits,
		sourceBranch,
		sourceRepoDid,
		targetBranch,
		type PullFetchOptions
	} from "#fixtures/pull.ts";
	import type { Fetch } from "#lib/fetch.ts";

	const branch = (name: string, isDefault = false) => ({
		name,
		hash: "d34db33fd34db33fd34db33fd34db33fd34db33f",
		isDefault,
		when: "2026-08-10T12:00:00Z"
	});

	const compose: ComposeData = {
		commits: pullCommits,
		commitsError: "",
		mergeBase: base,
		sourceHead: "d34db33fd34db33fd34db33fd34db33fd34db33f",
		sourceRepoPath: "alice.tngl.sh/core",
		branches: [{ name: targetBranch, hash: "abc123", isDefault: true }],
		sourceBranches: [branch(sourceBranch)],
		forkBranches: [branch(sourceBranch)],
		forks: [
			{
				uri: "at://did:plc:alice/sh.tangled.repo/3m2k1",
				repoDid: sourceRepoDid,
				owner: "alice.tngl.sh",
				name: "core",
				knot: "knot.example.test"
			}
		],
		source: "fork",
		sourceBranch,
		targetBranch,
		fork: sourceRepoDid,
		patch: "",
		sourceRepoDid,
		sourceKnot: "knot.example.test",
		showDetails: true,
		prefillError: ""
	};

	const repo: GitRepoInfo = {
		uri: "at://did:plc:wshs7t2adsemcrrd4snkeqli/sh.tangled.repo/3abc",
		rkey: "3abc",
		name: "core",
		ownerDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
		ownerHandle: "tangled.org",
		repoDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
		knot: "knot.example.test",
		private: false,
		git: { defaultBranch: "main", isEmpty: false }
	};

	const installFetchMock = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const original = window.fetch;
		window.fetch = mockPullFetch((parameters.pullFetch ?? {}) as PullFetchOptions);
		return () => {
			window.fetch = original;
		};
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCompose",
		component: PullCompose,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			repoDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
			repo,
			bobbinUrl,
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			compose
		},
		beforeEach: installFetchMock
	});

	const pendingRouteData = {
		repo,
		compose: new Promise<ComposeData>(() => {}),
		publicConfig: { bobbinUrl }
	} as unknown as ComponentProps<typeof PullComposeRoute>["data"];
</script>

<Story name="Default" parameters={{ auth: { accounts: 2 } }}>
	{#snippet template(args)}
		<PullCompose {...args} />
	{/snippet}
</Story>

<Story
	name="Pending"
	parameters={{ auth: { accounts: 2 } }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelector(".bone-pulse")).not.toBeNull();
	}}
>
	{#snippet template()}
		<PullComposeRoute data={pendingRouteData} />
	{/snippet}
</Story>

<Story
	name="Diff loading"
	parameters={{ auth: { accounts: 2 }, pullFetch: { diff: "pending" } }}
	play={async ({ canvas, canvasElement }) => {
		await expect(await canvas.findByText(pullCommits[0]!.subject)).toBeVisible();
		await expect(canvasElement.querySelector(".bone-pulse")).not.toBeNull();
	}}
>
	{#snippet template(args)}
		<PullCompose {...args} />
	{/snippet}
</Story>

<Story
	parameters={{ auth: { accounts: 2 } }}
	name="Multiaccount"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const originalFetch = window.fetch;
		window.fetch = (async () => new Response(null, { status: 404 })) as Fetch as typeof fetch;
		try {
			const trigger = canvas.getByRole("button", { name: /open as alice/i });
			await expect(trigger).toBeInTheDocument();
			await userEvent.click(trigger);
			await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
			// the story's bobbin is fake, the diverged refetch fails and the fork
			// lane falls back to its empty state
			await canvas.findByText(/select a fork first/i);
			await expect(canvas.getByText(/pick a source and target/i)).toBeInTheDocument();
		} finally {
			window.fetch = originalFetch;
		}
	}}
>
	{#snippet template(args)}
		<PullCompose {...args} />
	{/snippet}
</Story>
