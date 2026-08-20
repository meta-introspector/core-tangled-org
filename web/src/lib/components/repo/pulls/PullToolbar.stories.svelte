<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullToolbar from "./PullToolbar.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullToolbar",
		component: PullToolbar,
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			state: "open",
			openCount: 42,
			closedCount: 17,
			mergedCount: 86
		}
	});
</script>

<Story name="Skeleton fixture" />
