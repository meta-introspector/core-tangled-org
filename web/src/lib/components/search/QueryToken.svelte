<script lang="ts">
	import type { Snippet } from "svelte";

	let { children }: { children: Snippet } = $props();
</script>

<code class="rounded-md bg-background-inset px-2xs font-mono text-code">{@render children()}</code>
