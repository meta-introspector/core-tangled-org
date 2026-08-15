<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { PlayContext } from "$lib/storyContext";
	import { expect, userEvent, waitFor } from "storybook/test";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import type { RepoCardData } from "../types";
	import RepoListTab from "./RepoListTab.svelte";

	const repo = (name: string, index: number): RepoCardData => ({
		name,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: "dawn.tngl.boltless.dev",
		createdAt: "2026-08-01T00:00:00Z"
	});

	const repos = [
		repo("mittens", 1),
		repo("goggles", 2),
		repo("agv5di3saewnn", 3),
		repo("wetsuit", 4)
	];

	const onePage = async ({ canvas }: PlayContext) => {
		for (const { name } of repos) {
			await expect(canvas.getByRole("link", { name })).toBeVisible();
		}
		await expect(canvas.queryByRole("navigation", { name: "Pagination" })).toBeNull();
	};

	const manyRepos = Array.from({ length: 30 }, (_, i) => repo(`repo-${i}`, i));
	const straggler = { name: "straggler", repoDid: "did:plc:repo30" };

	const pageTwo = async ({ canvas }: PlayContext) => {
		const seen: string[] = [];
		const originalFetch = window.fetch;
		// SAFETY: a story-local stub, narrower than the full fetch overload set.
		window.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
			seen.push(String(init?.body ?? input));
			return Response.json({
				output: {
					items: [
						{ uri: "at://did:plc:dawn/sh.tangled.repo/straggler", value: straggler }
					],
					total: 31
				},
				data: {}
			});
		}) as typeof fetch;
		try {
			await userEvent.click(canvas.getByRole("button", { name: "Page 2" }));
			await waitFor(() =>
				expect(canvas.getByRole("link", { name: "straggler" })).toBeVisible()
			);
			await expect(canvas.queryByRole("link", { name: "repo-0" })).toBeNull();
			expect(seen.join(" ")).toContain('"offset":30');
			expect(seen.join(" ")).not.toContain("cursor");
		} finally {
			window.fetch = originalFetch;
		}
	};

	const { Story } = defineMeta({
		title: "Profile/RepoListTab",
		component: RepoListTab,
		tags: ["autodocs"],
		args: {
			initial: repos,
			total: repos.length,
			did: "did:plc:dawn",
			handle: "dawn.tngl.boltless.dev"
		}
	});
</script>

<Story name="Four repositories fit on one page" play={onePage}>
	{#snippet template(args)}
		<MockAuthProvider>
			<RepoListTab {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story
	name="Page two loads in one offset fetch"
	play={pageTwo}
	args={{ initial: manyRepos, total: 31 }}
>
	{#snippet template(args)}
		<MockAuthProvider>
			<RepoListTab {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>
