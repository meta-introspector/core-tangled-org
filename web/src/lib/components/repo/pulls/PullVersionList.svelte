<script lang="ts">
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import FileDiff from "$icon/file-diff";
	import ChevronDown from "$icon/chevron-down";
	import ArrowRight from "$icon/arrow-right";
	import RotateCcw from "$icon/rotate-ccw";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import RangeSelector, {
		type Range,
		type RowActions
	} from "#lib/components/ui/RangeSelector.svelte";
	import NumberFlip from "#lib/components/ui/NumberFlip.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import type { PullSubmission } from "#lib/api/index.ts";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";

	interface Props {
		versions: PullSubmission[];
		range: Range;
		oncommit?: (range: Range) => void;
	}

	let { versions, range, oncommit }: Props = $props();

	const latest = $derived(versions.length - 1);
	// nothing to go back to while the newest version is what's on screen
	const canReset = $derived(range.start !== latest || range.end !== latest);

	const menuId = $props.id();

	// picking a row, shift-clicking a span or dragging a dot all land straight on the page.
	// the menu stays open so the reader can keep stepping through versions
	const commit = (next: Range) => {
		if (next.start === range.start && next.end === range.end) return;
		oncommit?.(next);
	};

	const reset = () => commit({ start: latest, end: latest });

	const short = (id: string) => id.slice(0, 8);

	const triggerIcon = buttonIcon();
</script>

{#snippet versionRow(index: number, version: PullSubmission, actions: RowActions)}
	<button
		class="flex h-10 w-full cursor-pointer items-center justify-between pr-xs pl-sm select-none"
		{...actions}
	>
		<div class="flex items-center gap-2xs">
			<span class="typography-monospace-regular">v{index}</span>
			<Tag class="py-2xs typography-monospace-small font-normal">{short(version.head)}</Tag>
		</div>
		<TimeAgo value={version.createdAt} class="text-foreground-muted" />
	</button>
{/snippet}

<Dropdown id={menuId} variant="button" buttonVariant="default" align="right" menuClass="w-fit p-0">
	{#snippet trigger()}
		<FileDiff class={triggerIcon} />
		{#if range.end !== range.start}
			<span>v<NumberFlip value={range.start} /></span>
			<ArrowRight class={triggerIcon} aria-hidden="true" />
		{/if}
		<span>v<NumberFlip value={range.end} /></span>
		<ChevronDown class={triggerIcon} />
	{/snippet}
	<div class="w-72 bg-background-default p-xs">
		<!-- the header keeps its height when the reset button is away, so the list never jumps -->
		<div class="mb-xs flex min-h-8 items-center justify-between pl-sm">
			<h3 class="typography-paragraph-small font-medium text-foreground-default">Versions</h3>
			{#if canReset}
				<Button
					variant="ghost"
					size="small"
					icon={RotateCcw}
					title="Back to the latest version"
					onclick={reset}
				>
					Reset
				</Button>
			{/if}
		</div>
		<RangeSelector
			items={versions}
			row={versionRow}
			mode="select-bottom"
			bind:range={() => range, commit}
		/>
	</div>
</Dropdown>
