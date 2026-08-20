<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import OverviewTab from "./OverviewTab.svelte";
	import type { RepoCardData } from "../types";

	const pinned: RepoCardData[] = Array.from({ length: 6 }, (_, index) => ({
		name: `pinned-${index}`,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: "dawn.tngl.sh",
		description: "A representative pinned repository description.",
		createdAt: "2026-08-19T12:00:00Z",
		language: index % 2 === 0 ? "Rust" : "TypeScript",
		stars: 10 + index
	}));
	const { Story } = defineMeta({
		title: "Profile/OverviewTab",
		component: OverviewTab,
		args: { pinned }
	});
</script>

<Story name="Skeleton fixture" />
