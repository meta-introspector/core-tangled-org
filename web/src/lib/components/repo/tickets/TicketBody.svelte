<script lang="ts">
	import { codeblockToolbars } from "#lib/components/ui/codeblockToolbars.ts";
	import { mermaidDiagrams } from "#lib/components/ui/mermaidDiagrams.ts";

	interface Props {
		// raw markdown source, used as a fallback when rendering was skipped
		body: string;
		// sanitised html from $lib/markup, or null if the body was empty/too large
		bodyHtml: string | null;
	}

	let { body, bodyHtml }: Props = $props();
</script>

{#if bodyHtml}
	<article
		data-testid="ticketBody"
		class="markup"
		use:codeblockToolbars={bodyHtml}
		use:mermaidDiagrams={bodyHtml}
	>
		<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
		{@html bodyHtml}
	</article>
{:else if body}
	<article
		data-testid="ticketBody"
		class="wrap-anywhere whitespace-pre-wrap text-foreground-default"
	>
		{body}
	</article>
{/if}
