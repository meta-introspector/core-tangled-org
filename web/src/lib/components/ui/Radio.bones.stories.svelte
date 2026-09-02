<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Radio from "$lib/components/ui/Radio.svelte";

	const { Story } = defineMeta({
		title: "Bones/Radio",
		parameters: { bones: { class: "w-fit" } }
	});
</script>

<Story name="Loading row" asChild>
	<Radio value="spindle.tangled.sh" group="">spindle.tangled.sh</Radio>
</Story>
