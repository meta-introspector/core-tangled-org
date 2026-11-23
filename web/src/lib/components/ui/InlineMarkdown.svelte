<script lang="ts">
	import { renderInline } from "#lib/markup/inline.ts";

	interface Props {
		text: string;
		links?: boolean;
		medium?: boolean;
	}

	let { text, links = true, medium = false }: Props = $props();
</script>

<span
	class={[
		"[&_a]:text-foreground-link-default [&_a]:underline [&_a:hover]:text-foreground-link-hover [&_code]:rounded-sm [&_code]:bg-background-inset [&_code]:px-3xs [&_code]:font-mono [&_code]:text-code",
		medium ? "font-medium [&_strong]:font-bold" : "[&_strong]:font-semibold"
	]}
>
	<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitized in renderInline -->
	{@html renderInline(text, links)}
</span>
