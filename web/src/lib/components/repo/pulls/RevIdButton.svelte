<script lang="ts">
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import RevId from "#lib/components/repo/RevId.svelte";

	interface Props {
		id: string;
		kind?: "commit-id" | "change-id";
		/** the ids of the same kind listed alongside, which set how much of `id` stands out */
		ids?: string[];
	}

	let { id, kind = "commit-id", ids }: Props = $props();

	const short = $derived(id.slice(0, 8));
	const label = $derived(kind === "change-id" ? "Copy change ID" : "Copy commit ID");
</script>

<Tooltip content={label} group>
	<CopyButton
		value={id}
		{label}
		aria-label="{label} {short}"
		class="hit-area-x-0.5 overflow-visible typography-monospace-regular! text-foreground-muted"
	>
		<RevId {id} {kind} {ids} />
	</CopyButton>
</Tooltip>
