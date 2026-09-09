<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import DetailsFields from "$lib/components/org/DetailsFields.svelte";

	const { Story } = defineMeta({
		title: "Org/DetailsFields",
		component: DetailsFields,
		tags: ["autodocs"],
		args: {
			handle: "",
			description: "",
			website: ""
		}
	});
</script>

<Story name="Empty" asChild>
	<div class="max-w-md">
		<DetailsFields />
	</div>
</Story>

<Story name="Filled" asChild>
	<div class="max-w-md">
		<DetailsFields
			handle="acme-widgets"
			description="We make widgets, tangled-style."
			website="https://acme.example"
		/>
	</div>
</Story>
