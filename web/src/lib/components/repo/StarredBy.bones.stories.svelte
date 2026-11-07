<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StarredBy from "#lib/components/repo/StarredBy.svelte";
	import { listRows } from "#lib/components/ui/ListPanel.svelte";
	import type { Did, Handle } from "@atcute/lexicons/syntax";

	const handles = [
		"erin.tngl.sh",
		"frank.tngl.sh",
		"grace.tngl.sh",
		"alice.tngl.sh",
		"heidi.invalid",
		"longer-handle-for-layout.test"
	] as const;

	const starrers: { did: Did; handle: Handle; createdAt: string }[] = Array.from(
		{ length: 50 },
		(_, index) => ({
			did: `did:plc:${String(index).padStart(4, "0")}wgnygau7ed7b7wt5ux7y2`,
			handle: handles[index % handles.length],
			createdAt: new Date(Date.UTC(2026, 7, 19 - index, 9, 0, 0)).toISOString()
		})
	);

	const { Story } = defineMeta({ title: "Bones/StarredBy" });
</script>

<Story name="Skeleton fixture" asChild>
	<div class={listRows}>
		{#each starrers as starrer (starrer.did)}
			<StarredBy {...starrer} />
		{/each}
	</div>
</Story>
