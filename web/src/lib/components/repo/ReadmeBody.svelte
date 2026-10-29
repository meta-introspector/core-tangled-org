<script lang="ts">
	import { mermaidDiagrams } from "#lib/components/ui/mermaidDiagrams.ts";

	interface Props {
		contents: string;
		html?: string | null;
		class?: string;
	}

	let { contents, html = null, class: className }: Props = $props();
</script>

{#if html}
	<div
		data-testid="renderedMarkdownBody"
		class={["markup overflow-x-auto", className]}
		use:mermaidDiagrams={html}
	>
		<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
		{@html html}
	</div>
{:else}
	<div class={["overflow-x-auto", className]}>
		<pre
			class="typography-monospace-small whitespace-pre text-foreground-default">{contents}</pre>
	</div>
{/if}
