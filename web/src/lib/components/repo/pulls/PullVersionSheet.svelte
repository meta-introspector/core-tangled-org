<script lang="ts">
	import MessageSquare from "$icon/message-square";
	import RotateCcw from "$icon/rotate-ccw";
	import GitCompareArrows from "$icon/git-compare-arrows";
	import Button from "#lib/components/ui/Button.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import RangeSelector, {
		type Range,
		type RowActions
	} from "#lib/components/ui/RangeSelector.svelte";
	import { groupCommentsByVersion, type CommentView } from "#lib/components/comment/comments.ts";
	import type { PullSubmission } from "#lib/api/index.ts";

	interface Props {
		open?: boolean;
		versions: PullSubmission[];
		comments: CommentView[];
		range: Range;
		oncommit?: (range: Range) => void;
	}

	let { open = $bindable(false), versions, comments, range, oncommit }: Props = $props();

	let picked = $state<Range | null>(null);
	const shown = $derived(picked ?? range);

	const latest = $derived(versions.length - 1);

	const counts = $derived(
		new Map(
			groupCommentsByVersion(comments, versions).map((group) => [
				group.version,
				group.comments.length
			])
		)
	);

	const close = () => {
		open = false;
		picked = null;
	};

	const compare = () => {
		if (shown.start !== range.start || shown.end !== range.end) oncommit?.(shown);
		close();
	};

	const reset = () => {
		if (range.start !== latest || range.end !== latest)
			oncommit?.({ start: latest, end: latest });
		close();
	};
</script>

{#snippet versionRow(index: number, version: PullSubmission, actions: RowActions)}
	<button
		class="flex h-10 w-full cursor-pointer items-center gap-xs pr-xs pl-sm select-none"
		{...actions}
	>
		<span class="flex items-center gap-2xs">
			<span>Version #{index}</span>
			<span class="typography-monospace-regular text-foreground-subtle"
				>#{version.head.slice(0, 7)}</span
			>
		</span>
		<span class="flex items-center gap-xs px-2xs text-foreground-muted">
			{counts.get(index) ?? 0}
			<MessageSquare class="size-4" aria-hidden="true" />
		</span>
	</button>
{/snippet}

<Modal
	drawer
	bind:open={
		() => open,
		(value) => {
			if (value) open = true;
			else close();
		}
	}
>
	<RangeSelector
		items={versions}
		row={versionRow}
		mode="select-bottom"
		bind:range={() => shown, (next) => (picked = next)}
	/>
	<Separator />
	{#snippet footer()}
		<Button icon={RotateCcw} onclick={reset}>Reset</Button>
		<Button icon={GitCompareArrows} class="flex-1" onclick={compare}>Compare versions</Button>
	{/snippet}
</Modal>
