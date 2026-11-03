<script lang="ts">
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { uniquePrefixLength } from "#lib/format.ts";

	interface Props {
		id: string;
		/** every id shown alongside, so the shortest prefix that sets `id` apart gets the accent */
		visibleIds?: string[];
		kind?: "commit-id" | "change-id";
	}

	let { id, visibleIds, kind = "commit-id" }: Props = $props();

	const short = $derived(id.slice(0, 8));
	const label = $derived(kind === "change-id" ? "Copy change ID" : "Copy commit ID");
	const prefix = $derived(visibleIds ? uniquePrefixLength(id, visibleIds) : 0);
</script>

<Tooltip content={label}>
	<CopyButton
		value={id}
		aria-label="{label} {short}"
		class="min-h-0 px-0 typography-monospace-regular! {visibleIds
			? 'text-foreground-placeholder/70'
			: 'text-foreground-muted'}"
	>
		<span
			class={kind === "change-id"
				? "text-pink-600 dark:text-pink-400"
				: "text-blue-600 dark:text-blue-400"}>{short.slice(0, prefix)}</span
		>{short.slice(prefix)}
	</CopyButton>
</Tooltip>
