<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import IssueLabelPanel from "./IssueLabelPanel.svelte";

	const { Story } = defineMeta({
		title: "Repo/Issues/IssueLabelPanel",
		component: IssueLabelPanel,
		tags: ["autodocs"]
	});
</script>

<!-- stub component. it shows placeholder text until it supports labels, area, and assignee -->
<Story name="Default" />
