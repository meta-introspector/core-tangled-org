<script lang="ts">
	import { renderInline } from "#lib/markup/inline.ts";
	import InlineMarkup from "#lib/components/ui/InlineMarkup.svelte";

	interface Props {
		text: string;
		links?: boolean;
		medium?: boolean;
	}

	let { text, links = true, medium = false }: Props = $props();
</script>

<InlineMarkup html={renderInline(text, links)} {medium} />
