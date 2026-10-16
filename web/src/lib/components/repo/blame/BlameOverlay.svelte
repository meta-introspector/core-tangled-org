<script lang="ts">
	import BlameChip from "#lib/components/repo/blame/BlameChip.svelte";
	import type { BlameHover } from "#lib/components/repo/blame/hover.svelte.ts";
	import { commitForLine, type Blame } from "#lib/components/repo/blame/types.ts";

	interface Props {
		blame: Blame;
		hover: BlameHover;
	}

	let { blame, hover }: Props = $props();

	const commit = $derived(
		hover.line === undefined ? undefined : commitForLine(blame, hover.line)
	);

	// the chip's position comes from the row it points at, so a scroll that
	// moves the row without moving the pointer has to be followed
	$effect(() => {
		if (hover.line === undefined) return;
		let frame = 0;
		const sync = () => {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => hover.measure());
		};
		window.addEventListener("scroll", sync, { passive: true, capture: true });
		window.addEventListener("resize", sync);
		return () => {
			cancelAnimationFrame(frame);
			window.removeEventListener("scroll", sync, { capture: true });
			window.removeEventListener("resize", sync);
		};
	});
</script>

{#if commit}
	<BlameChip
		{commit}
		top={hover.top}
		right={hover.right}
		height={hover.height}
		onKeep={() => hover.keep()}
		onLeave={() => hover.leave()}
	/>
{/if}
