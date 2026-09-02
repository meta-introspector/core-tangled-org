<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RangeSelector from "$lib/components/ui/RangeSelector.svelte";

	const { Story } = defineMeta({
		title: "UI/RangeSelector",
		component: RangeSelector,
		tags: ["autodocs"],
		args: {
			items: [1, 2, 3, 4, 5, 6, 7, 8],
			minLength: 1,
			muteFullSelection: false,
			mode: "resize"
		},
		argTypes: {
			items: { control: { type: "object" } },
			minLength: { control: { type: "number", min: 1 } },
			mode: {
				control: { type: "select" },
				options: [
					"resize",
					"resize-top",
					"resize-top-push",
					"resize-bottom",
					"resize-bottom-push",
					"select-top",
					"select-bottom"
				]
			},
			range: { control: false },
			row: { control: false }
		}
	});
</script>

<script lang="ts">
	import type { Range, RowActions } from "$lib/components/ui/RangeSelector.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";

	let plain = $state<Range>({ start: 1, end: 3 });
	let long = $state<Range>({ start: 1, end: 3 });
	let full = $state<Range>({ start: 0, end: 5 });
	let byMode = $state<Range>({ start: 1, end: 3 });
</script>

{#snippet row(index: number, item: unknown, actions: RowActions)}
	<div role="none" class="flex w-50 items-stretch justify-between px-3" class:h-20={item === 5}>
		<div class="flex flex-1 items-center">
			<div
				role="none"
				onpointerenter={actions.onpointerenter}
				onpointerleave={actions.onpointerleave}
				class="flex h-10 items-center"
			>
				<Link onclick={actions.onclick}>row {item} (#{index})</Link>
			</div>
		</div>
		<div class="flex items-center">
			<Tag size="regular">meta</Tag>
		</div>
	</div>
{/snippet}

<Story name="RangeSelector" args={{ items: [1, 2, 3, 4, 5] }}>
	{#snippet template(args)}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector {...args} {row} bind:range={plain} />
			<output>{plain.start}..{plain.end}</output>
		</div>
	{/snippet}
</Story>

<Story name="MinLength" args={{ minLength: 3 }}>
	{#snippet template(args)}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector {...args} {row} bind:range={long} />
			<output>{long.start}..{long.end}</output>
		</div>
	{/snippet}
</Story>

<Story name="MuteFullSelection" args={{ items: [1, 2, 3, 4, 5, 6], muteFullSelection: true }}>
	{#snippet template(args)}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector {...args} {row} bind:range={full} />
			<output>{full.start}..{full.end}</output>
		</div>
	{/snippet}
</Story>

<Story name="Select-top Mode" args={{ minLength: 3, mode: "select-top" }}>
	{#snippet template(args)}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector {...args} {row} bind:range={byMode} />
			<output>{byMode.start}..{byMode.end}</output>
		</div>
	{/snippet}
</Story>
