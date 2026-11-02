<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StarredBy from "#lib/components/repo/StarredBy.svelte";
	import { skeletonStarrers } from "#lib/components/repo/StarredBy.samples.ts";

	const { Story } = defineMeta({ title: "Repo/StarredBy" });
</script>

<Story name="Skeleton fixture" asChild>
	<div class="grid grid-cols-1 gap-md md:grid-cols-2 lg:grid-cols-3">
		{#each skeletonStarrers as starrer, index (index)}
			<StarredBy {...starrer} />
		{/each}
	</div>
</Story>
