<script lang="ts">
	import { enhanceCodeblocks } from "$lib/markup/highlight";
	import { codeblockToolbars } from "$lib/components/ui/codeblockToolbars";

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
		use:enhanceCodeblocks={bodyHtml}
		use:codeblockToolbars={bodyHtml}
	>
		<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
		{@html bodyHtml}
	</article>
{:else if body}
	<article data-testid="ticketBody" class="whitespace-pre-wrap text-foreground-default">
		{body}
	</article>
{/if}
