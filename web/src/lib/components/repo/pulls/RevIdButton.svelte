<script lang="ts">
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";

	interface Props {
		id: string;
		kind?: "commit-id" | "change-id";
	}

	let { id, kind = "commit-id" }: Props = $props();

	const short = $derived(id.slice(0, 8));
	const label = $derived(kind === "change-id" ? "Copy change ID" : "Copy commit ID");
</script>

<Tooltip content={label}>
	<CopyButton
		value={id}
		aria-label="{label} {short}"
		class="min-h-0 px-0 typography-monospace-regular! text-foreground-muted"
	>
		{short}
	</CopyButton>
</Tooltip>
