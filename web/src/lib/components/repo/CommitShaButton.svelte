<script lang="ts">
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { shiftKey } from "#lib/shiftKey.svelte.ts";

	interface Props {
		hash: string;
		shortHash: string;
		changeId?: string;
	}

	let { hash, shortHash, changeId }: Props = $props();

	const shortChangeId = $derived(shiftKey.held ? changeId?.slice(0, 8) : undefined);
</script>

<Tooltip content={shortChangeId ? "Copy change ID" : "Copy SHA"}>
	<CopyButton
		value={shortChangeId && changeId ? changeId : hash}
		aria-label={shortChangeId ? `Copy change ID ${shortChangeId}` : `Copy SHA ${shortHash}`}
		class="typography-monospace-small"
	>
		{shortChangeId ?? shortHash}
	</CopyButton>
</Tooltip>
