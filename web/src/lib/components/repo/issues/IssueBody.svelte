<script lang="ts">
	interface Props {
		// raw markdown source, shown when the component skips rendering the html
		body: string;
		// sanitized html from $lib/markup, or null if the body is empty or too large
		bodyHtml: string | null;
	}

	let { body, bodyHtml }: Props = $props();
</script>

{#if bodyHtml}
	<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitized in $lib/markup -->
	<article class="markup mt-4">{@html bodyHtml}</article>
{:else if body}
	<article class="mt-4 whitespace-pre-wrap text-foreground-default">{body}</article>
{/if}
