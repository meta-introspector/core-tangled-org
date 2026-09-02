<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import OverviewTab from "$lib/components/profile/tabs/OverviewTab.svelte";
	import type { RepoCardData } from "$lib/components/profile/types";

	const pinned: RepoCardData[] = Array.from({ length: 6 }, (_, index) => ({
		name: `pinned-${index}`,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: "dawn.tngl.sh",
		description: "A representative pinned repository description.",
		createdAt: "2026-08-19T12:00:00Z",
		language: index % 2 === 0 ? "Rust" : "TypeScript",
		stars: 10 + index
	}));
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const { Story } = defineMeta({
		title: "Profile/OverviewTab",
		component: OverviewTab,
		args: { pinned, handle: "wren.tngl.sh" }
	});
</script>

<Story
	name="Skeleton fixture"
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "dawn.tngl.sh/pinned-0" })).toBeVisible();
	}}
/>

<Story
	name="Own profile"
	args={{ handle: "dawn.tngl.sh" }}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "pinned-0" })).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "dawn.tngl.sh/pinned-0" })).toBeNull();
	}}
/>
