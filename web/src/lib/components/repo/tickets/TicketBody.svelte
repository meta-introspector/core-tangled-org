<script lang="ts">
	import Markup from "#lib/components/ui/Markup.svelte";
	import type { MarkupContext } from "#lib/markup/paths.ts";

	interface Props {
		body: string;
		markup: MarkupContext;
	}

	let { body, markup }: Props = $props();
</script>

<Markup
	source={body}
	ctx={markup}
	tag="article"
	data-testid="ticketBody"
	class="markup markup-ticket"
	plainClass="wrap-anywhere whitespace-pre-wrap text-foreground-default"
/>
