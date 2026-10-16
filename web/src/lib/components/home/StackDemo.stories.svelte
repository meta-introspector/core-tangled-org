<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StackDemo from "#lib/components/home/StackDemo.svelte";
	import { stackRevisions, stackVersions } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/StackDemo",
		component: StackDemo,
		tags: ["autodocs"],
		args: { revisions: stackRevisions, versions: stackVersions, class: "max-w-wide" }
	});
</script>

<Story name="Default" />
<Story name="Quick" args={{ interval: 700 }} />
