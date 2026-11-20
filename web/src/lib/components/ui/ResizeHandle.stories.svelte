<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import ResizeHandle from "#lib/components/ui/ResizeHandle.svelte";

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
<Story name="Before">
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

<Story
	name="Keyboard"
	play={async ({ canvas, userEvent }) => {
		const handle = canvas.getByRole("separator", { name: "Resize panel" });
		await userEvent.tab();
		await expect(handle).toHaveFocus();
		await userEvent.keyboard("{ArrowRight}");
		await expect(handle).toHaveAttribute("aria-valuenow", "330");
		await userEvent.keyboard("{ArrowLeft}{ArrowLeft}");
		await expect(handle).toHaveAttribute("aria-valuenow", "310");
		await userEvent.keyboard("{Home}");
		await expect(handle).toHaveAttribute("aria-valuenow", "200");
		await userEvent.keyboard("{ArrowLeft}");
		await expect(handle).toHaveAttribute("aria-valuenow", "200");
		await userEvent.keyboard("{End}");
		await expect(handle).toHaveAttribute("aria-valuenow", "560");
		await userEvent.keyboard("{Enter}");
		await expect(handle).toHaveAttribute("aria-valuenow", "320");
	}}
>
	{#snippet template(args)}
		<div class="flex h-40 w-full">
			<div class="flex shrink-0 items-center justify-center bg-background-subtle">Panel</div>
			<ResizeHandle {...args} aria-label="Resize panel" />
			<div class="flex min-w-0 flex-1 items-center justify-center">Content</div>
		</div>
	{/snippet}
</Story>
