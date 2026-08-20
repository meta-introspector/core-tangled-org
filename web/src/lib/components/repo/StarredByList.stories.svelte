<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StarredBy from "./StarredBy.svelte";

	// skeleton capture spreads short and long handles across the 50-row page
	const handles = [
		"joshka.net",
		"byjp.me",
		"hailey.at",
		"dawn.tngl.sh",
		"sophie.invalid",
		"longer-handle-for-layout.test"
	];

	const starrers = Array.from({ length: 50 }, (_, index) => ({
		did: `did:plc:${String(index).padStart(4, "0")}wgnygau7ed7b7wt5ux7y2`,
		handle: handles[index % handles.length],
		createdAt: new Date(Date.UTC(2026, 7, 19 - index, 9, 0, 0)).toISOString()
	}));

	const { Story } = defineMeta({ title: "Repo/StarredByList" });
</script>

<Story name="Skeleton fixture" asChild>
	<div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
		{#each starrers as starrer (starrer.did)}
			<StarredBy {...starrer} />
		{/each}
	</div>
</Story>
