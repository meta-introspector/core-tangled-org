<script lang="ts">
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { uniquePrefixLength } from "#lib/format.ts";
	import { shiftKey } from "#lib/shiftKey.svelte.ts";

	interface Props {
		hash: string;
		shortHash: string;
		changeId?: string;
		changeIds?: string[];
	}

	let { hash, shortHash, changeId, changeIds = [] }: Props = $props();

	const shortChangeId = $derived(shiftKey.held ? changeId?.slice(0, 8) : undefined);
	const prefix = $derived(changeId ? uniquePrefixLength(changeId, changeIds) : 0);
</script>

<Tooltip content={shortChangeId ? "Copy change ID" : "Copy SHA"}>
	<CopyButton
		value={shortChangeId && changeId ? changeId : hash}
		aria-label={shortChangeId ? `Copy change ID ${shortChangeId}` : `Copy SHA ${shortHash}`}
		class="typography-monospace-small"
	>
		{#if shortChangeId}
			<span class="font-[500] text-foreground-default">{shortChangeId.slice(0, prefix)}</span
			><span class="text-foreground-muted">{shortChangeId.slice(prefix)}</span>
		{:else}
			<span class={[shiftKey.held && "text-foreground-subtle"]}>{shortHash}</span>
		{/if}
	</CopyButton>
</Tooltip>
