<script lang="ts">
	import { uniquePrefixLength } from "#lib/format.ts";
	import { revIdHighlight } from "#lib/revIdHighlight.svelte.ts";

	interface Props {
		id: string;
		kind: "commit-id" | "change-id";
		/** the ids of the same kind shown alongside, which decide how long a prefix tells `id` apart */
		ids?: string[];
	}

	let { id, kind, ids = [] }: Props = $props();

	const short = $derived(id.slice(0, 8));
	const prefix = $derived(uniquePrefixLength(id, ids));

	// colored like `jj log`: the unique prefix of a change id in indigo and of a
	// commit id in rose, the rest of either a step dimmer than plain text
	const tones = {
		"change-id": "text-indigo-600 dark:text-indigo-400",
		"commit-id": "text-rose-600 dark:text-rose-400"
	};
</script>

{#if revIdHighlight.enabled}
	<span
		><span class="font-[500] {tones[kind]}">{short.slice(0, prefix)}</span><span
			class="text-foreground-subtle">{short.slice(prefix)}</span
		></span
	>
{:else}
	<span class="text-foreground-muted">{short}</span>
{/if}
