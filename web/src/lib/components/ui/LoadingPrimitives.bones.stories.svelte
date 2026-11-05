<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";

	const { Story } = defineMeta({
		title: "Bones/LoadingPrimitives",
		parameters: { bones: { class: "w-fit" } }
	});
</script>

<Story name="Count" asChild>
	<span class="inline-block typography-paragraph-small">888</span>
</Story>

<Story name="Short text" asChild>
	<span class="inline-block typography-paragraph-regular">repository label</span>
</Story>
