<script lang="ts">
	import Bot from "$icon/bot";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";

	let { compact = false }: { compact?: boolean } = $props();
</script>

<Tooltip
	content="This is an automated account."
	class="-me-1 shrink-0 align-middle"
	bubbleClass="max-w-[min(24rem,calc(100vw-2rem))] text-balance"
>
	<a
		href="https://docs.tangled.org/guides/bot-accounts/"
		target="_blank"
		rel="noopener noreferrer"
		aria-label="About bot accounts"
		class="inline-flex size-6 items-center justify-center rounded-sm text-foreground-muted transition-colors duration-150 hover:text-foreground-default motion-reduce:transition-none"
	>
		<Bot class={compact ? "size-3.5" : "size-4.5"} aria-hidden="true" />
	</a>
</Tooltip>
