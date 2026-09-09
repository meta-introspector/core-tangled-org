<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ResizeHandle from "$lib/components/ui/ResizeHandle.svelte";

	const { Story } = defineMeta({
		title: "UI/ResizeHandle",
		component: ResizeHandle,
		tags: ["autodocs"],
		argTypes: {
			side: { control: { type: "select" }, options: ["before", "after"] }
		},
		args: {
			width: 320,
			min: 200,
			max: 560,
			resetTo: 320,
			side: "before"
		}
	});
</script>

<!-- Drag the line in the canvas; double-click resets to `resetTo`. -->
<Story name="Before" args={{ side: "before" }}>
	{#snippet template(args)}
		<div class="flex h-40 w-full">
			<div
				class="flex shrink-0 items-center justify-center bg-background-subtle"
				style:width="{args.width}px"
			>
				Panel
			</div>
			<ResizeHandle {...args} />
			<div class="flex min-w-0 flex-1 items-center justify-center">Content</div>
		</div>
	{/snippet}
</Story>

<Story
	name="After"
	args={{ width: 400, side: "after", min: 336, max: undefined, resetTo: undefined }}
>
	{#snippet template(args)}
		<div class="flex h-40 w-full">
			<div class="flex min-w-0 flex-1 items-center justify-center">Content</div>
			<ResizeHandle {...args} aria-label="Resize discussion panel" />
			<div
				class="flex shrink-0 items-center justify-center bg-background-subtle"
				style:width="{args.width}px"
			>
				Panel
			</div>
		</div>
	{/snippet}
</Story>
