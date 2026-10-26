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

	const copyChangeId = $derived(shiftKey.held && !!changeId);
</script>

<Tooltip content={copyChangeId ? "Copy change ID" : "Copy SHA"}>
	<CopyButton
		value={copyChangeId && changeId ? changeId : hash}
		aria-label={copyChangeId && changeId
			? `Copy change ID ${changeId.slice(0, 8)}`
			: `Copy SHA ${shortHash}`}
		class="typography-monospace-small"
	>
		{shortHash}
	</CopyButton>
</Tooltip>
