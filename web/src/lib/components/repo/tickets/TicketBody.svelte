<script lang="ts">
	import Markup from "#lib/components/ui/Markup.svelte";
	import type { MarkupContext } from "#lib/markup/paths.ts";
	import type { MarkdownMention } from "#lib/markup/mentions.ts";

	interface Props {
		body: string;
		mentions?: MarkdownMention[];
		markup: MarkupContext;
	}

	let { body, mentions, markup }: Props = $props();
</script>

<Markup
	source={body}
	{mentions}
	ctx={markup}
	tag="article"
	data-testid="ticketBody"
	class="markup markup-ticket"
	plainClass="wrap-anywhere whitespace-pre-wrap text-foreground-default"
/>
