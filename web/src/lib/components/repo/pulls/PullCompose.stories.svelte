<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import PullCompose from "$lib/components/repo/pulls/PullCompose.svelte";
	import type { ComposeData } from "$lib/api/pullCompose";

	const branch = (name: string, isDefault = false) => ({
		reference: { name, hash: "d34db33fd34db33fd34db33fd34db33fd34db33f" },
		is_default: isDefault,
		commit: {
			Committer: { Name: "alice", Email: "alice@example.com", When: "2026-08-10T12:00:00Z" }
		}
	});

	const compose: ComposeData = {
		commits: [
			{
				hash: "d34db33fd34db33fd34db33fd34db33fd34db33f",
				shortHash: "d34db33",
				subject: "compose: add account selector to the action row",
				body: "",
				authorName: "alice",
				authorEmail: "alice@example.com",
				when: "2026-08-12T12:00:00Z"
			}
		],
		commitsError: "",
		mergeBase: "abc123abc123abc123abc123abc123abc123abc1",
		sourceRepoPath: "alice.pds.tngl.boltless.dev/core",
		branches: [{ name: "main", hash: "abc123", isDefault: true }],
		sourceBranches: [branch("feature/compose-selector")],
		forkBranches: [branch("feature/compose-selector")],
		forks: [
			{
				uri: "at://did:plc:alice/sh.tangled.repo/3m2k1",
				repoDid: "did:plc:alice",
				name: "core",
				knot: "knot.example.test"
			}
		],
		source: "fork",
		sourceBranch: "feature/compose-selector",
		targetBranch: "main",
		fork: "did:plc:alice",
		patch: "",
		sourceRepoDid: "did:plc:alice",
		sourceKnot: "knot.example.test",
		showDetails: true,
		prefillError: ""
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCompose",
		component: PullCompose,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			repoDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
			repo: {
				uri: "at://did:plc:wshs7t2adsemcrrd4snkeqli/sh.tangled.repo/3abc",
				rkey: "3abc",
				name: "core",
				ownerDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
				ownerHandle: "tangled.org",
				repoDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
				knot: "knot.example.test",
				defaultBranch: Promise.resolve("main")
			},
			bobbinUrl: "https://bobbin.example.test",
			knotMirrorUrl: "https://mirror.example.test",
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			compose
		}
	});
</script>

<Story name="Default" parameters={{ auth: { accounts: 2 } }}>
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
		window.fetch = (async () => new Response(null, { status: 404 })) as typeof fetch;
		try {
			const trigger = canvas.getByRole("button", { name: /open as alice/i });
			await expect(trigger).toBeInTheDocument();
			await userEvent.click(trigger);
			await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
			// the story's bobbin is fake, the diverged refetch fails and the fork
			// lane falls back to its empty state
			await canvas.findByText(/select a fork first/i);
			await expect(canvas.getByRole("button", { name: /open as bob/i })).toBeInTheDocument();
		} finally {
			window.fetch = originalFetch;
		}
	}}
>
	{#snippet template(args)}
		<PullCompose {...args} />
	{/snippet}
</Story>
