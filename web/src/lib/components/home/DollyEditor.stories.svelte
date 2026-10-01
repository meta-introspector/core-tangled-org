<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import DollyEditor from "$lib/components/home/DollyEditor.svelte";

	const { Story } = defineMeta({
		title: "Home/DollyEditor",
		component: DollyEditor,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" />
