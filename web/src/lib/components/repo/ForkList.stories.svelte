<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ForkList from "#lib/components/repo/ForkList.svelte";
	import { skeletonForks } from "#lib/components/repo/ForkList.samples.ts";

	const { Story } = defineMeta({
		title: "Repo/ForkList",
		component: ForkList,
		args: { forks: skeletonForks }
	});
</script>

<Story name="Skeleton fixture" />
