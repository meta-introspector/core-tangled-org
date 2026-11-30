<script lang="ts">
	interface Props {
		html: string;
		medium?: boolean;
	}

	let { html, medium = false }: Props = $props();
</script>

<span
	class={[
		"[&_a]:text-foreground-link-default [&_a]:underline [&_a:hover]:text-foreground-link-hover [&_code]:rounded-sm [&_code]:bg-background-inset [&_code]:px-3xs [&_code]:font-mono [&_code]:text-code [&_code]:font-normal",
		medium ? "font-medium [&_strong]:font-bold" : "[&_strong]:font-semibold"
	]}
>
	<!-- eslint-disable-next-line svelte/no-at-html-tags -- html comes from renderInline, which sanitizes it -->
	{@html html}
</span>
