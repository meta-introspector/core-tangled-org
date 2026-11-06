<script lang="ts">
	import { uniquePrefixLength } from "#lib/format.ts";

	interface Props {
		id: string;
		/** the change ids shown alongside, which decide how long a prefix tells `id` apart */
		ids?: string[];
	}

	let { id, ids = [] }: Props = $props();

	const short = $derived(id.slice(0, 8));
	const prefix = $derived(uniquePrefixLength(id, ids));
</script>

<span
	><span class="font-[500] text-foreground-default">{short.slice(0, prefix)}</span><span
		class="text-foreground-muted">{short.slice(prefix)}</span
	></span
>
