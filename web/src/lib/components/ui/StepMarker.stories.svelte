<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Plus from "$icon/plus";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";

	const { Story } = defineMeta({
		title: "UI/StepMarker",
		component: StepMarker,
		tags: ["autodocs"]
	});
</script>

<Story name="Number">1</Story>

<Story name="Icon"><Plus class="size-4" aria-hidden="true" /></Story>

<Story name="Steps" asChild>
	<div class="flex flex-col">
		<div class="relative border-l border-border-default pb-3xl pl-xl">
			<StepMarker class="absolute top-0 -left-3">1</StepMarker>
			<p class="typography-paragraph-large font-medium text-foreground-default">Details</p>
		</div>
		<div class="relative border-l border-border-default pb-3xl pl-xl">
			<StepMarker class="absolute top-0 -left-3">2</StepMarker>
			<p class="typography-paragraph-large font-medium text-foreground-default">
				Configuration
			</p>
		</div>
		<div class="relative border-l border-border-default pl-xl">
			<StepMarker class="absolute top-0 -left-3">3</StepMarker>
			<p class="typography-paragraph-large font-medium text-foreground-default">Review</p>
		</div>
	</div>
</Story>
