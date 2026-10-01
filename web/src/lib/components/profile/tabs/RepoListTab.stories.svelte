<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import type { RepoCardData } from "$lib/components/profile/types";
	import RepoListTab from "$lib/components/profile/tabs/RepoListTab.svelte";

	const repo = (name: string, index: number): RepoCardData => ({
		name,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: "dawn.tngl.boltless.dev",
		description: "A representative repository description that exercises normal wrapping.",
		createdAt: "2026-08-01T00:00:00Z",
		language: index % 2 === 0 ? "Rust" : "TypeScript",
		stars: 10 + index,
		forks: index % 5,
		issues: index % 7,
		pulls: index % 3
	});

	const repos = [
		repo("mittens", 1),
		repo("goggles", 2),
		repo("agv5di3saewnn", 3),
		repo("wetsuit", 4)
	];
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "canvasElement">;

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

	// 41 repos means page 2 only gets 11 skeleton rows
	const pageChangeSkeleton = async ({ canvas, canvasElement }: PlayContext) => {
		let release!: () => void;
		const originalFetch = window.fetch;
		window.fetch = (async () => {
			await new Promise<void>((resolve) => (release = resolve));
			return Response.json({
				output: { items: [], total: 41 },
				data: {}
			});
		}) as typeof fetch;
		try {
			await userEvent.click(canvas.getByRole("button", { name: "Page 2" }));
			await waitFor(() =>
				expect(
					canvasElement.querySelectorAll('[aria-hidden="true"] > .relative')
				).toHaveLength(11)
			);
			await expect(canvas.queryByRole("link", { name: "repo-0" })).toBeNull();
			release();
			await waitFor(() =>
				expect(
					canvasElement.querySelectorAll('[aria-hidden="true"] > .relative')
				).toHaveLength(0)
			);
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

<Story name="Four repositories fit on one page" play={onePage} parameters={{ auth: true }}>
	{#snippet template(args)}
		<RepoListTab {...args} />
	{/snippet}
</Story>

<Story
	parameters={{ auth: true }}
	name="Page two loads in one offset fetch"
	play={pageTwo}
	args={{ initial: manyRepos, total: 31 }}
>
	{#snippet template(args)}
		<RepoListTab {...args} />
	{/snippet}
</Story>

<!-- the profile card is never wider than the page, so the capture stops there too -->
<Story
	name="Skeleton fixture"
	args={{ initial: manyRepos, total: 30 }}
	parameters={{ auth: true, bones: { class: "w-full max-w-[61.875rem]" } }}
>
	{#snippet template(args)}
		<RepoListTab {...args} />
	{/snippet}
</Story>

<Story
	name="Page change paints the incoming page's skeleton"
	play={pageChangeSkeleton}
	args={{ initial: manyRepos, total: 41 }}
	parameters={{ auth: true }}
>
	{#snippet template(args)}
		<RepoListTab {...args} />
	{/snippet}
</Story>
