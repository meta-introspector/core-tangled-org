<script lang="ts">
	import Button from "$lib/components/ui/Button.svelte";
	import FileDiff from "$icon/file-diff";
	import ChevronDown from "$icon/chevron-down";
	import ArrowRight from "$icon/arrow-right";
	import RotateCcw from "$icon/rotate-ccw";
	import GitCompareArrows from "$icon/git-compare-arrows";
	import Dropdown from "$lib/components/ui/Dropdown.svelte";
	import RangeSelector, {
		type Range,
		type RowActions
	} from "$lib/components/ui/RangeSelector.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import type { PullSubmission } from "$lib/api";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		versions: PullSubmission[];
		range: Range;
		oncommit?: (range: Range) => void;
	}

	let { versions, range, oncommit }: Props = $props();

	let pending = $state<Range | null>(null);

	const selected = $derived(pending ?? range);
	const isInterdiff = $derived(selected.start !== selected.end);

	const reset = () => {
		const latest = versions.length - 1;
		pending = null;
		oncommit?.({ start: latest, end: latest });
	};

	const compare = () => {
		const next = selected;
		pending = null;
		oncommit?.(next);
	};

	const menuId = $props.id();

	const short = (id: string) => id.slice(0, 8);
</script>

{#snippet versionRow(index: number, version: PullSubmission, actions: RowActions)}
	<button
		class="flex h-10 w-full items-center justify-between pr-2 pl-3 hover:cursor-pointer"
		{...actions}
	>
		<div class="flex items-center gap-1">
			<span class="typography-monospace-regular">v{index}</span>
			<Tag class="py-1 typography-monospace-small">{short(version.head)}</Tag>
		</div>
		<TimeAgo value={version.createdAt} class="text-foreground-muted" />
	</button>
{/snippet}

<Dropdown id={menuId} variant="button" buttonVariant="default" align="right" menuClass="w-fit">
	{#snippet trigger()}
		<FileDiff class="size-4" />
		{#if range.end !== range.start}
			<span>v{range.start}</span>
			<ArrowRight class="size-3" aria-hidden="true" />
		{/if}
		<span>v{range.end}</span>
		<ChevronDown class="size-4" />
	{/snippet}
	<div class="w-72 bg-background-default p-2">
		<RangeSelector
			items={versions}
			row={versionRow}
			mode="select-bottom"
			bind:range={() => selected, (next) => (pending = next)}
		/>
		<div class="flex h-4 items-center">
			<Separator />
		</div>
		<div class="flex gap-2">
			<Button
				icon={RotateCcw}
				onclick={reset}
				popovertarget={menuId}
				popovertargetaction="hide"
			>
				Reset
			</Button>
			<Button
				class="flex-1"
				icon={GitCompareArrows}
				onclick={compare}
				popovertarget={menuId}
				popovertargetaction="hide"
			>
				{isInterdiff ? "Compare versions" : "See version"}
			</Button>
		</div>
	</div>
</Dropdown>
