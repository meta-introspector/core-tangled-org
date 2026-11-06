<script lang="ts">
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import ChangeId from "#lib/components/repo/ChangeId.svelte";

	interface Props {
		id: string;
		kind?: "commit-id" | "change-id";
		/** the change ids listed alongside, which set how much of a change id stands out */
		ids?: string[];
	}

	let { id, kind = "commit-id", ids }: Props = $props();

	const short = $derived(id.slice(0, 8));
	const label = $derived(kind === "change-id" ? "Copy change ID" : "Copy commit ID");
</script>

<Tooltip content={label} group>
	<CopyButton
		value={id}
		aria-label="{label} {short}"
		class="hit-area-x-0.5 overflow-visible typography-monospace-regular! text-foreground-muted"
	>
		{#if kind === "change-id"}
			<ChangeId {id} {ids} />
		{:else}
			{short}
		{/if}
	</CopyButton>
</Tooltip>
