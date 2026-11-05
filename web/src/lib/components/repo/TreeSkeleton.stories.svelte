<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TreeSkeleton from "#lib/components/repo/TreeSkeleton.svelte";

	const { Story } = defineMeta({ title: "Repo/TreeSkeleton", component: TreeSkeleton });
</script>

<Story name="Default" />
