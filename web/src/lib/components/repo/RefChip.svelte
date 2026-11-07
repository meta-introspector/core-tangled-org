<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const refChip = tv({
		base: "flex w-fit max-w-full min-w-0 items-center justify-center gap-2xs whitespace-nowrap"
	});
</script>

<script lang="ts">
	interface Props {
		ref: string;
		class?: string;
	}

	let { ref, class: className = "" }: Props = $props();

	const isCommit = $derived(/^[0-9a-f]{7,64}$/.test(ref));
	const label = $derived(isCommit ? ref.slice(0, 8) : ref);
</script>

<!-- only says which ref is shown; the repo crumb beside it already opens the tree there -->
<div class={refChip({ class: className })}>
	<span class="shrink-0 text-foreground-muted">at{isCommit ? " commit" : ""}</span>
	<span title={ref} class="min-w-0 truncate text-foreground-default">{label}</span>
</div>
