<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import IssueLabelPanel from "$lib/components/repo/issues/IssueLabelPanel.svelte";

	const { Story } = defineMeta({
		title: "Repo/Issues/IssueLabelPanel",
		component: IssueLabelPanel,
		tags: ["autodocs"]
	});
</script>

<!-- stub component; renders placeholder text until labels/area/assignee are wired up -->
<Story name="Default" />
