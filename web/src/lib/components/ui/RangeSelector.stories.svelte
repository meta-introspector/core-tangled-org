<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RangeSelector from "./RangeSelector.svelte";

	const { Story } = defineMeta({
		title: "UI/RangeSelector",
		component: RangeSelector,
		tags: ["autodocs"],
		args: {
			minLength: 1,
			muteFullSelection: false
		},
		argTypes: {
			minLength: { control: { type: "number", min: 1 } }
		}
	});
</script>

<script lang="ts">
	import type { Range, RowActions } from "./RangeSelector.svelte";
	import Link from "./Link.svelte";
	import Tag from "./Tag.svelte";

	let bound = $state<Range>({ start: 1, end: 3 });
</script>

{#snippet row(index: number, item: number, actions: RowActions)}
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

<Story name="RangeSelector">
	{#snippet template()}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector items={[1, 2, 3, 4, 5]} {row} bind:range={bound} />
			<output>{bound.start}..{bound.end}</output>
		</div>
	{/snippet}
</Story>

<Story name="MinLength">
	{#snippet template()}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector items={[1, 2, 3, 4, 5, 6, 7, 8]} {row} minLength={3} />
		</div>
	{/snippet}
</Story>

<Story name="MuteFullSelection" args={{ muteFullSelection: true }}>
	{#snippet template({ muteFullSelection })}
		<div class="flex gap-4 bg-background-default p-4">
			<RangeSelector items={[1, 2, 3, 4, 5, 6]} {row} {muteFullSelection} />
		</div>
	{/snippet}
</Story>
