<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Kbd from "#lib/components/ui/Kbd.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";

	const { Story } = defineMeta({
		title: "UI/Kbd",
		component: Kbd,
		tags: ["autodocs"]
	});
</script>

<Story name="Key">
	{#snippet template()}
		<Kbd>K</Kbd>
	{/snippet}
</Story>

<Story name="Combination">
	{#snippet template()}
		<span class="inline-flex items-center gap-3xs">
			<Kbd>⌘</Kbd>
			<Kbd>⇧</Kbd>
			<Kbd>X</Kbd>
		</span>
	{/snippet}
</Story>

<Story name="Words">
	{#snippet template()}
		<span class="inline-flex items-center gap-3xs">
			<Kbd>Ctrl</Kbd>
			<Kbd>Shift</Kbd>
			<Kbd>Enter</Kbd>
		</span>
	{/snippet}
</Story>

<Story name="In a tooltip">
	{#snippet template()}
		<Tooltip open bubbleClass="pt-1">
			{#snippet content()}
				<span class="flex items-center gap-xs">
					Link
					<span class="flex items-center gap-3xs"
						><Kbd inverted>⌘</Kbd><Kbd inverted>K</Kbd></span
					>
				</span>
			{/snippet}
			<span>Hover target</span>
		</Tooltip>
	{/snippet}
</Story>
