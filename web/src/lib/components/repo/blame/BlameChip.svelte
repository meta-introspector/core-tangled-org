<script lang="ts">
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { formatDateTime } from "#lib/format.ts";
	import type { BlameCommit } from "#lib/components/repo/blame/types.ts";

	interface Props {
		commit: BlameCommit;
		top: number;
		right: number;
		height: number;
		onKeep: () => void;
		onLeave: () => void;
	}

	let { commit, top, right, height, onKeep, onLeave }: Props = $props();

	const author = $derived(commit.author);
	const label = $derived(`${commit.subject}\n${commit.sha} · ${formatDateTime(commit.when)}`);

	let element = $state<HTMLElement>();

	// handlers live here rather than in the markup: a div carrying pointer
	// handlers has no honest aria role, same trade-off Hovercard takes
	$effect(() => {
		const node = element;
		if (!node) return;
		node.addEventListener("pointerenter", onKeep);
		node.addEventListener("pointerleave", onLeave);
		return () => {
			node.removeEventListener("pointerenter", onKeep);
			node.removeEventListener("pointerleave", onLeave);
		};
	});
</script>

<div
	bind:this={element}
	class="chip"
	style="top: {top}px; right: {right}px; height: {height}px"
	title={label}
>
	<span class="who">
		{#if author.did}
			<Avatar did={author.did} handle={author.handle} size="mini" />
		{/if}
		<span>{author.handle ?? author.name}</span>
	</span>
	<span aria-hidden="true">·</span>
	<TimeAgo value={commit.when} variant="full" />
</div>

<style>
	.chip {
		position: absolute;
		display: flex;
		align-items: center;
		gap: 0.375rem;
		padding-left: 3ch;
		font-family: var(--font-mono);
		font-size: var(--diffs-font-size, 0.875rem);
		color: var(--color-foreground-placeholder);
		white-space: nowrap;
		/* the code slides under the chip on a long line */
		background: linear-gradient(
			to right,
			transparent,
			var(--color-background-default) 2ch,
			var(--color-background-default)
		);
	}

	.who {
		display: inline-flex;
		align-items: center;
		gap: 0.375rem;
	}
</style>
