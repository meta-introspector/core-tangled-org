<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import { diff, emptyDiff } from "#fixtures/diff.ts";
	import { deps, skeletonDiff } from "#lib/components/repo/DiffView.samples.ts";

	const { Story } = defineMeta({
		title: "Repo/DiffView",
		component: DiffView,
		tags: ["autodocs"],
		args: { deps, diff }
	});
</script>

<Story name="Mixed file kinds" />

<!-- the widest the toolbar gets: the download dropdown only renders with urls -->
<Story name="With downloads" args={{ downloadUrls: { patch: "/patch", diff: "/diff" } }} />

<Story name="No change between two revisions" args={{ diff: emptyDiff }} />

<Story name="Skeleton fixture" args={{ deps, diff: skeletonDiff }} />

<Story name="Skeleton fixture collapsed" args={{ deps, diff: skeletonDiff, treeCollapsed: true }} />

<Story
	name="Failed to load"
	args={{ diff: undefined, error: "Failed to load diff: knotmirror returned 500." }}
/>

<Story name="Loading" args={{ deps, diff: undefined, loading: true }} />
